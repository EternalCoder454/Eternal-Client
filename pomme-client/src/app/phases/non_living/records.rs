//! Eternal: what each non-living entity drew, kept between frames. A wall of
//! item frames and paintings is static, yet each frame sampled every one's
//! light, resolved its frame and item models and multiplied its poses out
//! again. A record is reused only while everything it was built from is
//! unchanged, the camera's block (the render anchor) included, so it holds
//! the very draws a rebuild would make. Only light may lag, by up to a tick.

use std::sync::Arc;
use std::time::Instant;

use eternal_game::entity::non_living::{Direction, PaintingShape};
use eternal_render::renderer::pipelines::custom_geometry::{CustomQuad, CustomTexture};
use eternal_render::renderer::pipelines::item_entity::ItemRenderInfo;
use eternal_terrain::chunk::block_lighter::LightLevels;
use glam::{DVec3, Mat3, Mat4, Vec3};
use pomme_item::ItemStackData;
use pomme_registry::builtin::EntityKind;

/// How long a sampled light stands, in milliseconds: one game tick.
/// Vanilla samples each frame (`EntityRenderer.getPackedLightCoords`); a
/// light change reaches a static entity here at most a tick late, which no
/// one sees, and a wall of frames at 1,000 fps samples 50 times less.
pub(super) const LIGHT_TICK_MS: u32 = 50;

/// Past this many records for entities gone from the store, they're swept.
const STALE_SLACK: usize = 256;

/// The light window `id` is in at `now_ms`: one tick long, each entity's
/// shifted by its id so a wall of frames doesn't resample in one frame.
pub(super) fn light_window(now_ms: u32, id: i32) -> u32 {
    let phase = (id as u32).wrapping_mul(0x9E37_79B1) % LIGHT_TICK_MS;
    now_ms.wrapping_add(phase) / LIGHT_TICK_MS
}

/// What an entity's light was sampled from: the probe's block, its fire
/// flag and the window it was sampled in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LightKey {
    pub cell: [i32; 3],
    pub on_fire: bool,
    pub window: u32,
}

/// An item frame's pose inputs and the camera block its poses were made
/// relative to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FrameKey {
    pub position: DVec3,
    pub relative: Vec3,
    pub x_rot: f32,
    pub y_rot: f32,
    pub direction: Direction,
    pub frame_rotation: i32,
    pub invisible: bool,
}

/// What a frame shows in it.
pub(super) enum FrameContent {
    /// Nothing, or an item that draws nothing.
    None,
    /// A map whose picture has come, under this pose.
    Map { pose: Mat4, id: i32 },
    /// An item, its light and outline set as it's drawn.
    Item(ItemRenderInfo),
}

/// `ItemFrameRenderer.submit`'s draws for one frame, all but light and
/// outline, which are set each frame.
pub(super) struct FrameRecord {
    /// The draw memo's generation it resolved its models in.
    pub generation: u32,
    pub key: FrameKey,
    pub item: Option<ItemStackData>,
    /// The item's map id, shown or not.
    pub map_id: Option<i32>,
    /// `map_id` when its picture had come.
    pub shown_map: Option<i32>,
    /// The frame model, and the light its block emits.
    pub model: Option<(ItemRenderInfo, LightLevels)>,
    pub content: FrameContent,
}

impl FrameRecord {
    /// Whether this record was built from `key` and `item` in the memo's
    /// `generation`.
    pub fn built_from(
        &self,
        generation: u32,
        key: &FrameKey,
        item: Option<&ItemStackData>,
    ) -> bool {
        self.generation == generation && self.key == *key && self.item.as_ref() == item
    }
}

/// The face a painting quad is on, for More Culling's unseen faces: on
/// `axis`, at `plane`, facing its positive side or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Face {
    pub axis: usize,
    pub outward_positive: bool,
    pub plane: f32,
}

/// Whether a face shows from `local`, the camera in the painting's own
/// axes; with no camera, every face draws. The slab is convex, so a face
/// whose outward side the camera isn't on can't be seen.
pub(super) fn face_seen(local: Option<Vec3>, face: Face) -> bool {
    local.is_none_or(|at| {
        const SLACK: f32 = 0.01;
        if face.outward_positive {
            at[face.axis] > face.plane - SLACK
        } else {
            at[face.axis] < face.plane + SLACK
        }
    })
}

/// A painting's pose inputs, the camera block and its light window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PaintingKey {
    pub position: DVec3,
    pub relative: Vec3,
    pub y_rot: f32,
    pub direction: Direction,
    pub light_window: u32,
    /// Whether the front sprite had loaded.
    pub has_front: bool,
}

/// `PaintingRenderer`'s quads for one painting, every face, each with the
/// face it's on.
pub(super) struct PaintingRecord {
    pub key: PaintingKey,
    pub shape: PaintingShape,
    /// The front sprite, made once rather than a string each frame.
    pub front: CustomTexture,
    /// The painting's turn, inverted.
    pub inverse: Mat3,
    pub quads: Vec<(CustomQuad, Face)>,
}

/// One entity's kept draws.
pub(super) struct Record {
    uuid: uuid::Uuid,
    kind: EntityKind,
    light: Option<(LightKey, LightLevels)>,
    pub frame: Option<FrameRecord>,
    pub painting: Option<PaintingRecord>,
}

impl Record {
    fn new(uuid: uuid::Uuid, kind: EntityKind) -> Self {
        Self {
            uuid,
            kind,
            light: None,
            frame: None,
            painting: None,
        }
    }

    /// The light sampled for `key`, sampling it again with `sample` when
    /// the probe moved block, caught or lost fire, or a tick has passed.
    pub fn light(&mut self, key: LightKey, sample: impl FnOnce() -> LightLevels) -> LightLevels {
        match self.light {
            Some((at, levels)) if at == key => levels,
            _ => {
                let levels = sample();
                self.light = Some((key, levels));
                levels
            }
        }
    }
}

/// `Renderer::box_occluded`'s answers this frame, by the section range a
/// box covers, all it reads: a wall of frames asks about the same few
/// sections over and over, each a column lookup or more.
#[derive(Default)]
pub(super) struct OcclusionMemo {
    entries: [([i32; 6], bool); 16],
    len: usize,
    next: usize,
}

/// The sections `Renderer::box_occluded` reads for a box from `lo` to `hi`,
/// cut as it cuts them.
pub(super) fn section_range(lo: DVec3, hi: DVec3) -> [i32; 6] {
    let section = |v: f64| (v.floor() as i32) >> 4;
    [
        section(lo.x),
        section(lo.y),
        section(lo.z),
        section(hi.x),
        section(hi.y),
        section(hi.z),
    ]
}

impl OcclusionMemo {
    pub fn clear(&mut self) {
        self.len = 0;
        self.next = 0;
    }

    /// The answer for the sections from `lo` to `hi`, asking `occluded`
    /// only for a range not met yet this frame.
    pub fn get_or(&mut self, lo: DVec3, hi: DVec3, occluded: impl FnOnce() -> bool) -> bool {
        let range = section_range(lo, hi);
        if let Some((_, hidden)) = self.entries[..self.len].iter().find(|(at, _)| *at == range) {
            return *hidden;
        }
        let hidden = occluded();
        self.entries[self.next] = (range, hidden);
        self.next = (self.next + 1) % self.entries.len();
        self.len = (self.len + 1).min(self.entries.len());
        hidden
    }
}

/// How long last frame's lists were, so this frame's are made that size
/// once rather than doubled a dozen times.
#[derive(Clone, Copy, Default)]
pub(super) struct Sizes {
    pub entities: usize,
    pub items: usize,
    pub quads: usize,
    pub shadows: usize,
}

/// What every record shares: the frame's clock, the draw memo's stamp and
/// the occlusion answers.
#[derive(Default)]
pub(super) struct Shared {
    /// The item frame model's mesh name when [`Self::memo_generation`] last
    /// moved: another one means the renderer's draw memo was cleared
    /// (resources reloaded), and every model a frame record resolved may
    /// have gone.
    memo_stamp: Option<Arc<str>>,
    memo_generation: u32,
    memo_checked: bool,
    epoch: Option<Instant>,
    now_ms: u32,
    pub occlusion: OcclusionMemo,
}

impl Shared {
    /// Milliseconds since the first frame, at this frame's start.
    pub fn now_ms(&self) -> u32 {
        self.now_ms
    }

    /// The draw memo's generation, moved on when `stamp`, the item frame
    /// model's mesh name (asked once a frame), isn't the one last seen.
    pub fn memo_generation(&mut self, stamp: impl FnOnce() -> Arc<str>) -> u32 {
        if !self.memo_checked {
            self.memo_checked = true;
            let stamp = stamp();
            if !self
                .memo_stamp
                .as_ref()
                .is_some_and(|at| Arc::ptr_eq(at, &stamp))
            {
                self.memo_generation = self.memo_generation.wrapping_add(1);
                self.memo_stamp = Some(stamp);
            }
        }
        self.memo_generation
    }
}

/// Every non-living entity's kept draws, by id.
#[derive(Default)]
pub(super) struct Records {
    by_id: foldhash::HashMap<i32, Record>,
    shared: Shared,
    pub sizes: Sizes,
}

impl Records {
    /// Starts a frame.
    pub fn begin_frame(&mut self) {
        let shared = &mut self.shared;
        let epoch = *shared.epoch.get_or_insert_with(Instant::now);
        shared.now_ms = epoch.elapsed().as_millis() as u32;
        shared.memo_checked = false;
        shared.occlusion.clear();
    }

    /// `id`'s record, a fresh one if the id now names another entity, and
    /// what all records share.
    pub fn entry(
        &mut self,
        id: i32,
        uuid: uuid::Uuid,
        kind: EntityKind,
    ) -> (&mut Record, &mut Shared) {
        let record = self
            .by_id
            .entry(id)
            .or_insert_with(|| Record::new(uuid, kind));
        if record.uuid != uuid || record.kind != kind {
            *record = Record::new(uuid, kind);
        }
        (record, &mut self.shared)
    }

    /// Sweeps the records of entities `alive` no longer holds, once there
    /// are enough of them; `live` is how many entities there are.
    pub fn end_frame(&mut self, live: usize, alive: impl Fn(i32) -> bool) {
        if self.by_id.len() > live + STALE_SLACK {
            self.by_id.retain(|&id, _| alive(id));
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_entity_resamples_once_a_tick_at_its_own_phase() {
        for id in [0, 1, 7, -3, i32::MAX] {
            let windows: Vec<u32> = (0..200).map(|ms| light_window(ms, id)).collect();
            // A new window every 50 ms.
            let changes = windows.windows(2).filter(|w| w[0] != w[1]).count();
            assert!((3..=4).contains(&changes), "{id}: {changes}");
            for (ms, window) in windows.iter().enumerate() {
                assert_eq!(light_window(ms as u32 + LIGHT_TICK_MS, id), window + 1);
            }
        }
        // Not every entity rolls over at once.
        let rolls = |ms: u32| {
            (0..64)
                .filter(|&id| light_window(ms, id) != light_window(ms + 1, id))
                .count()
        };
        assert!((0..LIGHT_TICK_MS).all(|ms| rolls(ms) < 32));
    }

    #[test]
    fn light_is_sampled_again_only_when_its_key_changes() {
        let mut records = Records::default();
        let (record, _) = records.entry(1, uuid::Uuid::nil(), EntityKind::ItemFrame);
        let key = LightKey {
            cell: [1, 2, 3],
            on_fire: false,
            window: 4,
        };
        let mut samples = 0;
        let mut sample = |levels: LightLevels| {
            samples += 1;
            levels
        };
        assert_eq!(
            record.light(key, || sample(LightLevels::new(15, 2))),
            LightLevels::new(15, 2)
        );
        // Kept: the sampler isn't asked.
        assert_eq!(
            record.light(key, || sample(LightLevels::new(0, 0))),
            LightLevels::new(15, 2)
        );
        for key in [
            LightKey { window: 5, ..key },
            LightKey {
                cell: [1, 3, 3],
                ..key
            },
            LightKey {
                on_fire: true,
                ..key
            },
        ] {
            assert_eq!(
                record.light(key, || sample(LightLevels::new(3, 4))),
                LightLevels::new(3, 4)
            );
        }
        assert_eq!(samples, 4);
    }

    #[test]
    fn an_id_reused_by_another_entity_starts_a_fresh_record() {
        let mut records = Records::default();
        let key = LightKey {
            cell: [0; 3],
            on_fire: false,
            window: 0,
        };
        let mut light = |uuid, kind, levels| records.entry(5, uuid, kind).0.light(key, || levels);
        light(
            uuid::Uuid::nil(),
            EntityKind::ItemFrame,
            LightLevels::new(1, 1),
        );
        let other = uuid::Uuid::from_u128(9);
        assert_eq!(
            light(other, EntityKind::ItemFrame, LightLevels::new(7, 7)),
            LightLevels::new(7, 7)
        );
        // Kept for the same entity.
        assert_eq!(
            light(other, EntityKind::ItemFrame, LightLevels::new(0, 0)),
            LightLevels::new(7, 7)
        );
        let light = light(other, EntityKind::Painting, LightLevels::new(2, 2));
        assert_eq!(light, LightLevels::new(2, 2));
    }

    #[test]
    fn records_of_gone_entities_are_swept_past_the_slack() {
        let mut records = Records::default();
        for id in 0..(STALE_SLACK as i32 + 10) {
            records.entry(id, uuid::Uuid::nil(), EntityKind::Painting);
        }
        // Within the slack: kept, no sweep.
        records.end_frame(20, |id| id < 20);
        assert_eq!(records.len(), STALE_SLACK + 10);
        records.end_frame(5, |id| id < 5);
        assert_eq!(records.len(), 5);
    }

    #[test]
    fn a_new_frame_model_moves_the_memo_generation() {
        let mut records = Records::default();
        let stamp: Arc<str> = "item_frame".into();
        let mut generation = |stamp: &Arc<str>| {
            records.begin_frame();
            records
                .entry(1, uuid::Uuid::nil(), EntityKind::ItemFrame)
                .1
                .memo_generation(|| stamp.clone())
        };
        let first = generation(&stamp);
        // The same model: the same generation.
        assert_eq!(generation(&stamp), first);
        // An equal name in a new allocation is a reload.
        let reloaded: Arc<str> = "item_frame".into();
        assert_ne!(generation(&reloaded), first);
    }

    #[test]
    fn the_memo_is_asked_once_a_frame() {
        let mut shared = Shared::default();
        let stamp: Arc<str> = "item_frame".into();
        let first = shared.memo_generation(|| stamp.clone());
        assert_eq!(shared.memo_generation(|| unreachable!()), first);
    }

    #[test]
    fn a_frame_record_matches_only_what_it_was_built_from() {
        let key = FrameKey {
            position: DVec3::new(0.5, 64.5, 0.96875),
            relative: Vec3::new(0.5, 0.5, 0.96875),
            x_rot: 0.0,
            y_rot: 180.0,
            direction: Direction::North,
            frame_rotation: 0,
            invisible: false,
        };
        let stick = ItemStackData::new(pomme_registry::builtin::ItemKind::Stick, 1);
        let record = FrameRecord {
            generation: 3,
            key,
            item: Some(stick.clone()),
            map_id: None,
            shown_map: None,
            model: None,
            content: FrameContent::None,
        };
        assert!(record.built_from(3, &key, Some(&stick)));
        assert!(!record.built_from(4, &key, Some(&stick)));
        assert!(!record.built_from(3, &key, None));
        let two = ItemStackData::new(pomme_registry::builtin::ItemKind::Stick, 2);
        assert!(!record.built_from(3, &key, Some(&two)));
        for moved in [
            FrameKey {
                frame_rotation: 1,
                ..key
            },
            FrameKey {
                relative: key.relative + Vec3::X,
                ..key
            },
            FrameKey {
                invisible: true,
                ..key
            },
        ] {
            assert!(!record.built_from(3, &moved, Some(&stick)));
        }
    }

    #[test]
    fn occlusion_is_asked_once_per_section_range_a_frame() {
        let mut memo = OcclusionMemo::default();
        let asked = std::cell::Cell::new(0);
        let answer = |hidden: bool| {
            asked.set(asked.get() + 1);
            hidden
        };
        let lo = DVec3::new(1.25, 64.0, 4.25);
        let hi = lo + 1.5;
        assert!(memo.get_or(lo, hi, || answer(true)));
        // Another box over the same sections.
        assert!(memo.get_or(lo + 2.0, hi + 2.0, || answer(false)));
        assert_eq!(asked.get(), 1);
        // Across a section line: its own answer.
        assert!(!memo.get_or(lo + 15.0, hi + 15.0, || answer(false)));
        assert_eq!(asked.get(), 2);
        memo.clear();
        assert!(!memo.get_or(lo, hi, || answer(false)));
        assert_eq!(asked.get(), 3);
    }

    #[test]
    fn the_memo_keeps_the_latest_ranges_when_full() {
        let mut memo = OcclusionMemo::default();
        let at = |i: i32| DVec3::new(f64::from(i) * 16.0, 0.0, 0.0);
        for i in 0..40 {
            memo.get_or(at(i), at(i), || i % 2 == 0);
        }
        // The last sixteen are kept; earlier ones are asked again.
        assert!(memo.get_or(at(38), at(38), || unreachable!()));
        assert!(!memo.get_or(at(39), at(39), || unreachable!()));
        assert!(memo.get_or(at(0), at(0), || true));
    }

    #[test]
    fn section_range_cuts_as_box_occluded_does() {
        assert_eq!(
            section_range(DVec3::new(-0.5, 15.9, 16.0), DVec3::new(0.5, 16.0, 31.9)),
            [-1, 0, 1, 0, 1, 1]
        );
    }

    #[test]
    fn a_face_shows_only_from_its_outward_side() {
        let front = Face {
            axis: 2,
            outward_positive: false,
            plane: -0.03125,
        };
        let back = Face {
            axis: 2,
            outward_positive: true,
            plane: 0.03125,
        };
        let before = Some(Vec3::new(0.0, 0.0, -3.0));
        assert!(face_seen(before, front));
        assert!(!face_seen(before, back));
        let behind = Some(Vec3::new(0.0, 0.0, 3.0));
        assert!(!face_seen(behind, front));
        assert!(face_seen(behind, back));
        // No camera: everything.
        assert!(face_seen(None, front) && face_seen(None, back));
    }
}
