//! The light thread. Vanilla's client runs `LevelLightEngine` on the render
//! thread; here it runs on its own, as vanilla's server engine does
//! (`ThreadedLevelLightEngine`), fed the same calls in the same order and
//! publishing the same sections. A departure for frame time: a burst of
//! chunk loads or unloads lights off the game thread instead of inside one
//! frame. Block edits still light within their frame when the thread is
//! idle, which it is unless such a burst is in progress: the game thread
//! waits a moment for them. Vanilla's per-frame metering of queued light
//! tasks moves to the game side: each run on the thread applies every task
//! queued (see [`LevelLightEngine::run`]), and the game takes the lit
//! columns' remesh work at vanilla's rate (see [`columns_per_poll`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use parking_lot::RwLock;
use pomme_block::BlockState;

use super::world::LightWorld;
use super::{LevelLightEngine, LightDirty, LightPos, LightTask, fast_hash};
use crate::block::BlockStateTable;
use crate::chunk::{Chunk, ChunkLightData, ChunkStore};

/// How long the game thread waits for a block edit's light before it draws
/// the frame without it; the light then lands in the frame it is ready for.
const EDIT_WAIT: Duration = Duration::from_millis(2);

/// The thread only ends early by panicking; the game goes down with it.
const THREAD_GONE: &str = "the light thread panicked";

/// Vanilla `ClientLevel.pollLightUpdates`' metering (a tenth of the queue
/// per frame, at least 10, all of it once 1000 wait), applied to the lit
/// columns the game remeshes per frame. Eternal: vanilla meters the light
/// tasks themselves; here they light on the thread, and what lands in the
/// game's frame is each column's remesh and distant-terrain capture, a few
/// microseconds a column over its 3x3 neighbourhood. A burst of chunk loads
/// lit in one run would otherwise all land in one frame.
pub fn columns_per_poll(queued: usize) -> usize {
    if queued < 1000 {
        queued.min((queued / 10).max(10))
    } else {
        queued
    }
}

/// What a poll hands the game to remesh.
#[derive(Default)]
pub struct LightRemesh {
    /// Columns whose chunk-load light applied: remesh column + neighbours.
    pub columns: Vec<(i32, i32)>,
    /// Eternal: the lit sections, one entry per column with the sections as
    /// mesh bits (bit `i` is block section `i` from the bottom). The thread
    /// groups them, so the game thread does one remesh mark a column, not one
    /// per section: a chunk load dirties each light section and its 26
    /// neighbours, over a thousand sections for a few columns.
    pub sections: Vec<((i32, i32), u32)>,
}

impl LightRemesh {
    /// Groups a run's remesh scope by column. Padding sections (one below
    /// and above the column) and sections past the mesh's 32 have no mesh.
    fn grouped(dirty: LightDirty, min_section_y: i32, section_count: i32) -> Self {
        let mut sections: fast_hash::Map<(i32, i32), u32> = fast_hash::Map::default();
        for key in dirty.sections {
            let si = key.y - min_section_y;
            if (0..section_count.min(32)).contains(&si) {
                *sections.entry(key.column()).or_default() |= 1u32 << si;
            }
        }
        Self {
            columns: dirty.columns,
            sections: sections.into_iter().collect(),
        }
    }
}

/// Eternal: remesh work the thread reported that the game hasn't taken yet.
#[derive(Default)]
struct Backlog {
    /// Columns whose chunk-load light applied, in the order it did.
    columns: VecDeque<(i32, i32)>,
    /// How many queued columns have each column in their 3x3 neighbourhood.
    cover: fast_hash::Map<(i32, i32), u32>,
    /// Lit sections by column, as mesh bits.
    sections: fast_hash::Map<(i32, i32), u32>,
}

/// Counts `column`'s 3x3 neighbourhood as covered once more, or once less.
fn cover(cover: &mut fast_hash::Map<(i32, i32), u32>, (x, z): (i32, i32), add: bool) {
    for dx in -1..=1 {
        for dz in -1..=1 {
            let near = (x + dx, z + dz);
            if add {
                *cover.entry(near).or_default() += 1;
            } else if let Some(count) = cover.get_mut(&near) {
                *count -= 1;
                if *count == 0 {
                    cover.remove(&near);
                }
            }
        }
    }
}

impl Backlog {
    fn take(&mut self, remesh: LightRemesh) {
        for &column in &remesh.columns {
            cover(&mut self.cover, column, true);
        }
        self.columns.extend(remesh.columns);
        for (column, bits) in remesh.sections {
            *self.sections.entry(column).or_default() |= bits;
        }
    }

    /// Hands `out` the next frame's share: [`columns_per_poll`] of the lit
    /// columns, and the sections no column still queued covers. A column
    /// remeshes with its whole 3x3 neighbourhood, so the sections around it
    /// wait to go with it rather than remesh twice; `all_sections` sends
    /// them now anyway, for a player's edit to show its light this frame.
    fn hand_out(&mut self, out: &mut LightRemesh, all_sections: bool) {
        let take = columns_per_poll(self.columns.len());
        for column in self.columns.drain(..take) {
            cover(&mut self.cover, column, false);
            out.columns.push(column);
        }
        if self.sections.is_empty() {
            return;
        }
        if self.columns.is_empty() || all_sections {
            out.sections.extend(self.sections.drain());
            return;
        }
        let covered = &self.cover;
        self.sections.retain(|&column, &mut bits| {
            let wait = covered.contains_key(&column);
            if !wait {
                out.sections.push((column, bits));
            }
            wait
        });
    }

    /// A column unloaded: what is queued for it goes, as a report from
    /// before the unload would.
    fn forget(&mut self, column: (i32, i32)) {
        self.sections.remove(&column);
        let queued = self.columns.len();
        self.columns.retain(|&c| c != column);
        for _ in self.columns.len()..queued {
            cover(&mut self.cover, column, false);
        }
    }

    /// Eternal: a teleport leaves the maps at their peak size.
    fn shrink(&mut self) {
        use eternal_core::shrink::ShrinkSparse;
        self.cover.shrink_sparse();
        self.sections.shrink_sparse();
    }
}

enum Message {
    Task(LightTask),
    ChunkLoaded {
        pos: (i32, i32),
        chunk: Arc<RwLock<Chunk>>,
    },
    ChunkUnloaded((i32, i32)),
    BlockChanged {
        pos: LightPos,
        old: BlockState,
        new: BlockState,
        empty_flip: Option<bool>,
    },
    BlockDirty(LightPos),
}

/// One run's outcome: the columns whose light changed, and what to remesh.
struct Report {
    /// Messages handled so far, so the game thread knows an edit's light is
    /// in.
    handled: u64,
    columns: Vec<((i32, i32), Arc<ChunkLightData>)>,
    remesh: LightRemesh,
    /// Vanilla `setLightEnabled` calls, in order.
    enabled: Vec<((i32, i32), bool)>,
}

/// The thread's columns, and which changed since the last report.
#[derive(Default)]
pub struct LightMap {
    pub columns: super::fast_hash::Map<(i32, i32), Arc<ChunkLightData>>,
    touched: super::fast_hash::Set<(i32, i32)>,
}

impl LightMap {
    pub fn get_mut(&mut self, column: (i32, i32)) -> Option<&mut Arc<ChunkLightData>> {
        let data = self.columns.get_mut(&column)?;
        self.touched.insert(column);
        Some(data)
    }

    pub fn insert(&mut self, column: (i32, i32), data: ChunkLightData) {
        self.columns.insert(column, Arc::new(data));
        self.touched.insert(column);
    }

    pub fn remove(&mut self, column: (i32, i32)) {
        use eternal_core::shrink::ShrinkSparse;
        self.columns.remove(&column);
        self.touched.remove(&column);
        // Eternal: a teleport leaves the maps at their peak size.
        self.columns.shrink_sparse();
        self.touched.shrink_sparse();
    }

    fn take_touched(&mut self) -> Vec<((i32, i32), Arc<ChunkLightData>)> {
        self.touched
            .drain()
            .filter_map(|column| Some((column, Arc::clone(self.columns.get(&column)?))))
            .collect()
    }
}

/// The game thread's handle: what it tells the engine, and what it learnt
/// back.
pub struct LightWorker {
    tx: Sender<Message>,
    rx: Receiver<Report>,
    sent: u64,
    /// The message count an edit's light is waited for up to.
    awaited: Option<u64>,
    /// Columns whose light is on (vanilla `lightOnInColumn`).
    light_on: HashSet<(i32, i32)>,
    /// Each column's last unload, by message count, until a report shows the
    /// thread past it: what an earlier report says of the column is about the
    /// chunk that went, not one loaded there since.
    unloaded: HashMap<(i32, i32), u64>,
    /// Messages the thread had handled as of the last report taken.
    handled: u64,
    /// Eternal: the message count of the last chunk load, unload or light
    /// task. While the thread hasn't handled it, an edit sent now waits
    /// behind that bulk work, often most of a millisecond.
    bulk_sent: u64,
    /// Eternal: the message count of the player's last edit, until a report
    /// shows its light in.
    player_edit: Option<u64>,
    backlog: Backlog,
    has_sky: bool,
    section_count: i32,
}

impl LightWorker {
    pub fn spawn(
        height: u32,
        min_y: i32,
        has_sky: bool,
        block_state_table: BlockStateTable,
    ) -> Self {
        let (tx, messages) = crossbeam_channel::unbounded();
        let (reports, rx) = crossbeam_channel::unbounded();
        let engine = LevelLightEngine::new(height, min_y, has_sky);
        std::thread::Builder::new()
            .name("chunk-light".into())
            .spawn(move || {
                run(
                    engine,
                    LightWorld::new(block_state_table, min_y),
                    &messages,
                    &reports,
                )
            })
            .expect("failed to spawn the light thread");
        Self {
            tx,
            rx,
            sent: 0,
            awaited: None,
            light_on: HashSet::new(),
            unloaded: HashMap::new(),
            handled: 0,
            bulk_sent: 0,
            player_edit: None,
            backlog: Backlog::default(),
            has_sky,
            section_count: (height / 16) as i32,
        }
    }

    /// Whether the dimension has sky light.
    pub fn has_sky(&self) -> bool {
        self.has_sky
    }

    pub fn light_section_count(&self) -> usize {
        (self.section_count + 2) as usize
    }

    /// Vanilla `LevelLightEngine.lightOnInColumn`: the column's light has been
    /// applied, in both layers the dimension has. Vanilla's renderer requires
    /// it of a section's whole 3x3 neighbourhood before the section may first
    /// compile (`SectionUpdateTracker.hasAllNeighbors`).
    pub fn light_on_in_column(&self, column: (i32, i32)) -> bool {
        self.light_on.contains(&column)
    }

    fn send(&mut self, message: Message) {
        self.sent += 1;
        if !matches!(
            message,
            Message::BlockChanged { .. } | Message::BlockDirty(_)
        ) {
            self.bulk_sent = self.sent;
        }
        self.tx.send(message).expect(THREAD_GONE);
    }

    pub fn queue_task(&mut self, task: LightTask) {
        self.send(Message::Task(task));
    }

    /// A chunk column arrived: its blocks for the engine to read, before any
    /// task about it.
    pub fn chunk_loaded(&mut self, pos: (i32, i32), chunk: Arc<RwLock<Chunk>>) {
        self.send(Message::ChunkLoaded { pos, chunk });
    }

    /// Vanilla `queueLightRemoval`, and the sky sources go with the chunk.
    pub fn chunk_unloaded(&mut self, pos: (i32, i32)) {
        self.send(Message::ChunkUnloaded(pos));
        self.unloaded.insert(pos, self.sent);
        self.backlog.forget(pos);
        self.backlog.shrink();
    }

    /// Vanilla `LevelChunk.setBlockState`'s light hooks, with the block
    /// already written to the chunk.
    pub fn block_changed(
        &mut self,
        pos: LightPos,
        old: BlockState,
        new: BlockState,
        empty_flip: Option<bool>,
    ) {
        let message = Message::BlockChanged {
            pos,
            old,
            new,
            empty_flip,
        };
        // Eternal: the server's own changes (fluids flowing, blocks updating
        // around freshly generated chunks) wait for their light only while
        // the thread is idle. Behind a burst of chunk loads the wait is that
        // burst's light; their light lands a frame or two later instead,
        // remeshing the sections then.
        if self.bulk_sent > self.handled {
            self.send(message);
        } else {
            self.send_edit(message);
        }
    }

    /// Relight hook for positions mutated without old-state tracking (the
    /// player-prediction paths, which apply and roll back edits internally).
    /// Always waited for: the player's own edit lights in its frame.
    pub fn block_dirty(&mut self, x: i32, y: i32, z: i32) {
        self.send_edit(Message::BlockDirty(LightPos::new(x, y, z)));
        self.player_edit = Some(self.sent);
    }

    /// An edit's light is waited for, so it lands in the edit's frame.
    fn send_edit(&mut self, message: Message) {
        self.send(message);
        self.awaited = Some(self.sent);
    }

    /// Takes in what the thread lit since the last call: the columns' light
    /// into the store, for the meshers, and the frame's share of the remesh
    /// scope into `out` (see [`Backlog::hand_out`]). Waits briefly for an
    /// edit's light, so it lands in the edit's frame.
    pub fn poll<E: crate::chunk::ColumnExtra>(
        &mut self,
        store: &mut ChunkStore<E>,
        out: &mut LightRemesh,
    ) {
        let mut apply = |this: &mut Self, report: Report| {
            let current = |column: &(i32, i32)| {
                this.unloaded
                    .get(column)
                    .is_none_or(|&seq| report.handled >= seq)
            };
            for (column, data) in report.columns {
                if current(&column) {
                    store.light_data.insert(column, data);
                }
            }
            for (column, on) in report.enabled.into_iter().filter(|(c, _)| current(c)) {
                if on {
                    this.light_on.insert(column);
                } else {
                    this.light_on.remove(&column);
                }
            }
            let mut remesh = report.remesh;
            if !this.unloaded.is_empty() {
                remesh.sections.retain(|(c, _)| current(c));
                remesh.columns.retain(|c| current(c));
            }
            this.backlog.take(remesh);
            this.handled = report.handled;
            this.unloaded.retain(|_, seq| *seq > report.handled);
            // Eternal: a teleport leaves these at their peak size.
            eternal_core::shrink::ShrinkSparse::shrink_sparse(&mut this.unloaded);
            eternal_core::shrink::ShrinkSparse::shrink_sparse(&mut this.light_on);
            if this.awaited.is_some_and(|seq| report.handled >= seq) {
                this.awaited = None;
            }
        };
        while let Some(report) = eternal_core::util::try_recv_live(&self.rx, THREAD_GONE) {
            apply(self, report);
        }
        let deadline = std::time::Instant::now() + EDIT_WAIT;
        while self.awaited.is_some() {
            match self.rx.recv_deadline(deadline) {
                Ok(report) => apply(self, report),
                // Behind a join's chunks the light is frames away, and waiting
                // again would stall every one of them.
                Err(RecvTimeoutError::Timeout) => self.awaited = None,
                Err(RecvTimeoutError::Disconnected) => panic!("{THREAD_GONE}"),
            }
        }
        // Every frame until the edit's light is in, in case it was late.
        let player_edit = self.player_edit.is_some();
        if self.player_edit.is_some_and(|seq| self.handled >= seq) {
            self.player_edit = None;
        }
        self.backlog.hand_out(out, player_edit);
    }
}

/// Ends when the game drops its [`LightWorker`].
fn run(
    mut engine: LevelLightEngine,
    mut world: LightWorld,
    messages: &Receiver<Message>,
    reports: &Sender<Report>,
) {
    let mut light_data = LightMap::default();
    let mut handled = 0u64;
    for first in messages {
        let mut out = LightDirty::default();
        let mut unloaded = false;
        for message in std::iter::once(first).chain(messages.try_iter()) {
            handled += 1;
            match message {
                Message::Task(task) => engine.queue_task(task),
                Message::ChunkLoaded { pos, chunk } => {
                    world.insert(pos, chunk);
                    engine.on_chunk_loaded(&world, pos, &mut light_data);
                }
                Message::ChunkUnloaded(pos) => {
                    unloaded = true;
                    world.remove(pos);
                    light_data.remove(pos);
                    engine.on_chunk_unloaded(pos);
                    engine.queue_task(LightTask::Remove { pos });
                }
                Message::BlockChanged {
                    pos,
                    old,
                    new,
                    empty_flip,
                } => engine.on_block_changed(&world, pos, old, new, empty_flip),
                Message::BlockDirty(pos) => engine.on_block_dirty(&world, pos),
            }
        }
        engine.run(&world, &mut light_data, &mut out);
        let enabled = std::mem::take(&mut out.enabled);
        let remesh = LightRemesh::grouped(out, engine.min_section_y, engine.section_count);
        if unloaded {
            // Eternal: a teleport leaves the engine's maps at their peak.
            engine.shrink();
        }
        let report = Report {
            handled,
            columns: light_data.take_touched(),
            remesh,
            enabled,
        };
        if reports.send(report).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::SectionKey;

    /// A worker with no thread behind it: the test sends its reports.
    fn worker() -> (LightWorker, Receiver<Message>, Sender<Report>) {
        let (tx, messages) = crossbeam_channel::unbounded();
        let (reports, rx) = crossbeam_channel::unbounded();
        let worker = LightWorker {
            tx,
            rx,
            sent: 0,
            awaited: None,
            light_on: HashSet::new(),
            unloaded: HashMap::new(),
            handled: 0,
            bulk_sent: 0,
            player_edit: None,
            backlog: Backlog::default(),
            has_sky: false,
            section_count: 4,
        };
        (worker, messages, reports)
    }

    /// A run's report as the thread sends it, for the test worker's
    /// 4 sections from y 0.
    fn dirty_report(
        handled: u64,
        columns: Vec<(i32, i32)>,
        sections: fast_hash::Set<SectionKey>,
    ) -> Report {
        let dirty = LightDirty {
            sections,
            columns,
            enabled: Vec::new(),
        };
        Report {
            handled,
            columns: Vec::new(),
            remesh: LightRemesh::grouped(dirty, 0, 4),
            enabled: Vec::new(),
        }
    }

    /// Eternal: a burst of chunk loads lit in one run reaches the game over
    /// several frames, at vanilla's rate, and all of it arrives: the same
    /// columns in the same order and the same sections as one poll handing
    /// out everything at once.
    #[test]
    fn a_burst_of_lit_columns_spreads_over_frames_and_arrives_whole() {
        let (mut worker, _messages, reports) = worker();
        let mut store = ChunkStore::<()>::new(2);
        let columns: Vec<(i32, i32)> = (0..300).map(|i| (i % 20, i / 20)).collect();
        let mut sections = fast_hash::Set::default();
        for &(x, z) in &columns {
            for y in -1..=4 {
                sections.extend(SectionKey::new(x, y, z).with_neighbors());
            }
        }
        // A light packet's section away from every column.
        sections.insert(SectionKey::new(100, 2, 100));
        let report = dirty_report(1, columns.clone(), sections);
        let at_once: fast_hash::Map<(i32, i32), u32> =
            report.remesh.sections.iter().copied().collect();
        assert_eq!(at_once[&(100, 100)], 0b100);
        assert_eq!(at_once[&(5, 5)], 0b1111, "padding sections dropped");
        reports.send(report).unwrap();

        let mut handed_columns: Vec<(i32, i32)> = Vec::new();
        let mut handed_sections = fast_hash::Map::default();
        let mut polls = 0;
        loop {
            let mut out = LightRemesh::default();
            worker.poll(&mut store, &mut out);
            polls += 1;
            if polls == 1 {
                assert_eq!(out.columns.len(), 30, "a tenth of the burst");
                assert!(
                    out.sections.contains(&((100, 100), 0b100)),
                    "uncovered sections go at once"
                );
            }
            if out.columns.is_empty() && out.sections.is_empty() {
                break;
            }
            assert!(out.columns.len() <= 30);
            handed_columns.extend(out.columns);
            let queued = &columns[handed_columns.len()..];
            for (column, bits) in out.sections {
                assert!(
                    !queued
                        .iter()
                        .any(|q| (q.0 - column.0).abs() <= 1 && (q.1 - column.1).abs() <= 1),
                    "{column:?} went before the column it remeshes with"
                );
                let twice = handed_sections.insert(column, bits);
                assert!(twice.is_none(), "{column:?} handed out twice");
            }
            assert!(polls < 100, "the backlog drains");
        }
        assert!(polls > 10, "spread over frames, took {polls}");
        assert_eq!(handed_columns, columns);
        assert!(handed_sections == at_once, "every section, once");
        assert!(worker.backlog.cover.is_empty());
    }

    #[test]
    fn vanilla_metering_of_the_lit_columns() {
        assert_eq!(columns_per_poll(0), 0);
        assert_eq!(columns_per_poll(4), 4);
        assert_eq!(columns_per_poll(50), 10);
        assert_eq!(columns_per_poll(300), 30);
        assert_eq!(columns_per_poll(999), 99);
        assert_eq!(columns_per_poll(1000), 1000);
    }

    /// Eternal: the server's edits wait for their light only while the
    /// thread is idle; the player's always do.
    #[test]
    fn a_server_edit_behind_chunk_loads_is_not_awaited() {
        let (mut worker, _messages, reports) = worker();
        let mut store = ChunkStore::<()>::new(2);
        let edit = |worker: &mut LightWorker| {
            worker.block_changed(
                LightPos::new(0, 0, 0),
                BlockState::AIR,
                BlockState::AIR,
                None,
            );
        };
        worker.queue_task(LightTask::Remove { pos: (5, 5) });
        edit(&mut worker);
        assert_eq!(worker.awaited, None, "behind a chunk's light");

        reports.send(report(2, (0, 0))).unwrap();
        worker.poll(&mut store, &mut LightRemesh::default());
        edit(&mut worker);
        assert_eq!(worker.awaited, Some(3), "the thread is idle");

        worker.queue_task(LightTask::Remove { pos: (6, 6) });
        worker.block_dirty(0, 0, 0);
        assert_eq!(worker.awaited, Some(5), "the player's own edit");
    }

    /// Eternal: sections around a column still queued wait to remesh with
    /// it, unless the player edited: then the edit's light shows this frame.
    #[test]
    fn a_player_edit_takes_the_waiting_sections_at_once() {
        let (mut worker, _messages, reports) = worker();
        let mut store = ChunkStore::<()>::new(2);
        let columns: Vec<(i32, i32)> = (0..50).map(|x| (x, 0)).collect();
        let waiting = [SectionKey::new(45, 0, 0)].into_iter().collect();
        reports.send(dirty_report(0, columns, waiting)).unwrap();
        let mut out = LightRemesh::default();
        worker.poll(&mut store, &mut out);
        assert_eq!(out.columns.len(), 10);
        assert!(out.sections.is_empty(), "waits for column 45");

        worker.block_dirty(45, 0, 0);
        reports
            .send(dirty_report(1, Vec::new(), fast_hash::Set::default()))
            .unwrap();
        let mut out = LightRemesh::default();
        worker.poll(&mut store, &mut out);
        assert_eq!(out.sections, [((45, 0), 1)]);
    }

    /// Eternal: an unloaded column's queued remesh goes with it, and the
    /// sections it covered no longer wait for it.
    #[test]
    fn an_unload_drops_the_columns_queued_remesh() {
        let (mut worker, _messages, reports) = worker();
        let mut store = ChunkStore::<()>::new(2);
        let columns: Vec<(i32, i32)> = (0..30).map(|x| (x * 10, 0)).collect();
        let sections = [SectionKey::new(190, 0, 0), SectionKey::new(189, 1, 0)]
            .into_iter()
            .collect();
        reports.send(dirty_report(0, columns, sections)).unwrap();
        let mut out = LightRemesh::default();
        worker.poll(&mut store, &mut out);
        assert_eq!(out.columns.len(), 10);
        assert!(out.sections.is_empty());

        worker.chunk_unloaded((190, 0));
        let mut out = LightRemesh::default();
        worker.poll(&mut store, &mut out);
        assert_eq!(out.columns.len(), 10);
        assert!(!out.columns.contains(&(190, 0)));
        assert_eq!(out.sections, [((189, 0), 0b10)]);

        let mut out = LightRemesh::default();
        worker.poll(&mut store, &mut out);
        assert_eq!(out.columns.len(), 9);
        assert!(out.sections.is_empty());
        assert!(worker.backlog.cover.is_empty());
        assert!(worker.backlog.sections.is_empty());
    }

    fn report(handled: u64, column: (i32, i32)) -> Report {
        let data = ChunkLightData {
            sky_sections: Vec::new(),
            block_sections: Vec::new(),
            min_y: 0,
            has_sky: false,
            sky_top_section: None,
        };
        let mut report = dirty_report(
            handled,
            vec![column],
            [SectionKey::new(column.0, 0, column.1)]
                .into_iter()
                .collect(),
        );
        report.columns = vec![(column, Arc::new(data))];
        report.enabled = vec![(column, true)];
        report
    }

    #[test]
    fn report_from_before_an_unload_skips_the_reloaded_column() {
        let (mut worker, _messages, reports) = worker();
        let mut store = ChunkStore::<()>::new(2);
        let column = (3, 4);
        worker.queue_task(LightTask::Remove { pos: column });
        worker.chunk_unloaded(column);
        // The reload's own messages follow; the thread hasn't seen any yet.
        worker.queue_task(LightTask::Remove { pos: column });

        reports.send(report(1, column)).unwrap();
        let mut out = LightRemesh::default();
        worker.poll(&mut store, &mut out);
        assert!(!store.light_data.contains_key(&column));
        assert!(out.sections.is_empty());
        assert!(out.columns.is_empty());
        assert!(!worker.light_on_in_column(column));

        reports.send(report(3, column)).unwrap();
        worker.poll(&mut store, &mut out);
        assert!(store.light_data.contains_key(&column));
        assert_eq!(out.sections.len(), 1);
        assert_eq!(out.columns, [column]);
        assert!(worker.light_on_in_column(column));
        assert!(worker.unloaded.is_empty());
    }

    #[test]
    #[should_panic(expected = "light thread panicked")]
    fn a_dead_thread_takes_the_game_down() {
        let (mut worker, _messages, reports) = worker();
        drop(reports);
        worker.poll(&mut ChunkStore::<()>::new(2), &mut LightRemesh::default());
    }

    #[test]
    fn an_edit_is_awaited_for_one_frame() {
        let (mut worker, _messages, reports) = worker();
        let mut store = ChunkStore::<()>::new(2);
        let mut out = LightRemesh::default();
        worker.block_dirty(0, 0, 0);
        worker.block_dirty(1, 0, 0);
        assert_eq!(worker.awaited, Some(2));

        reports.send(report(2, (0, 0))).unwrap();
        worker.poll(&mut store, &mut out);
        assert_eq!(worker.awaited, None, "a report covered it");

        worker.block_dirty(2, 0, 0);
        reports.send(report(2, (0, 0))).unwrap();
        worker.poll(&mut store, &mut out);
        assert_eq!(worker.awaited, None, "the wait ran out");
    }
}
