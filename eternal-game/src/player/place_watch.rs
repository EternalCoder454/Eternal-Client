//! Eternal: place sounds for placements the client can't predict.
//!
//! Vanilla's `BlockItem.place` plays the sound for the placer on the client
//! and the server sends it only to the others. `predict_place` plays it for
//! the blocks it can predict; for the rest (stairs, slabs, logs, doors, beds,
//! replaced grass, items named apart from their block, ...) a watch follows
//! the server's block updates for the cells the click can have changed, and
//! plays the new block's place sound for the first one to go from air or a
//! replaceable block to something solid.

use eternal_world::position::BlockPos;

/// Ticks a watch outlives its `BlockChangedAck`, for servers that send the
/// update after the ack.
const GRACE_TICKS: u32 = 10;
/// Ticks a watch lives with no ack at all.
const MAX_TICKS: u32 = 100;

pub struct PlaceWatch {
    seq: u32,
    cells: Vec<BlockPos>,
    acked: bool,
    ticks: u32,
}

impl PlaceWatch {
    /// A watch for a use-item-on with sequence `seq` at `target`, against
    /// `placed` (the cell next to the clicked face). Tied to the target (a
    /// replaced plant), the placed cell, the cell above each (the top of a
    /// door or tall plant) and the placed cell's horizontal neighbours (the
    /// other half of a bed).
    pub fn new(seq: u32, target: BlockPos, placed: BlockPos) -> Self {
        let up = |p: BlockPos| BlockPos::new(p.x, p.y + 1, p.z);
        let mut cells = vec![target, placed, up(target), up(placed)];
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            cells.push(BlockPos::new(placed.x + dx, placed.y, placed.z + dz));
        }
        cells.dedup();
        Self {
            seq,
            cells,
            acked: false,
            ticks: 0,
        }
    }

    pub fn ack(&mut self, seq: u32) {
        if seq >= self.seq {
            self.acked = true;
            self.ticks = 0;
        }
    }

    /// Advances one tick; false once the watch has run out.
    pub fn tick(&mut self) -> bool {
        self.ticks += 1;
        self.ticks <= if self.acked { GRACE_TICKS } else { MAX_TICKS }
    }

    /// Whether a server change of `pos` is this placement's: a watched cell
    /// that was air or replaceable and is now something else the place sound
    /// applies to.
    pub fn matches(&self, pos: BlockPos, was_free: bool, now_places: bool) -> bool {
        was_free && now_places && self.cells.contains(&pos)
    }
}

/// The watches the use-item-on clicks left open.
#[derive(Default)]
pub struct PlaceWatches(Vec<PlaceWatch>);

impl PlaceWatches {
    pub fn push(&mut self, watch: PlaceWatch) {
        self.0.push(watch);
    }

    /// Drops the newest watch, for a click whose prediction played the sound.
    pub fn pop(&mut self) {
        self.0.pop();
    }

    pub fn ack(&mut self, seq: u32) {
        for watch in &mut self.0 {
            watch.ack(seq);
        }
    }

    pub fn tick(&mut self) {
        self.0.retain_mut(PlaceWatch::tick);
    }

    /// Settles a server change of `pos`: true when it is the first change of
    /// some open watch's cells, which closes that watch (one sound a
    /// placement).
    pub fn take_match(&mut self, pos: BlockPos, was_free: bool, now_places: bool) -> bool {
        match self
            .0
            .iter()
            .position(|w| w.matches(pos, was_free, now_places))
        {
            Some(i) => {
                self.0.remove(i);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i32, y: i32, z: i32) -> BlockPos {
        BlockPos::new(x, y, z)
    }

    #[test]
    fn plays_once_for_the_placed_cell() {
        let mut w = PlaceWatches::default();
        w.push(PlaceWatch::new(1, p(0, 0, 0), p(0, 1, 0)));
        assert!(w.take_match(p(0, 1, 0), true, true));
        assert!(
            !w.take_match(p(0, 2, 0), true, true),
            "door top is a second change"
        );
    }

    #[test]
    fn replaced_target_and_second_half_count() {
        let mut w = PlaceWatches::default();
        w.push(PlaceWatch::new(1, p(0, 0, 0), p(0, 1, 0)));
        assert!(w.take_match(p(0, 0, 0), true, true));
        let mut w = PlaceWatches::default();
        w.push(PlaceWatch::new(1, p(0, 0, 0), p(0, 1, 0)));
        assert!(w.take_match(p(1, 1, 0), true, true), "bed head");
    }

    #[test]
    fn ignores_unrelated_changes() {
        let mut w = PlaceWatches::default();
        w.push(PlaceWatch::new(1, p(0, 0, 0), p(0, 1, 0)));
        assert!(!w.take_match(p(5, 1, 0), true, true), "far cell");
        assert!(!w.take_match(p(0, 1, 0), false, true), "solid to solid");
        assert!(!w.take_match(p(0, 1, 0), true, false), "to air or fluid");
        assert!(w.take_match(p(0, 1, 0), true, true));
    }

    #[test]
    fn window_closes_after_ack() {
        let mut w = PlaceWatches::default();
        w.push(PlaceWatch::new(4, p(0, 0, 0), p(0, 1, 0)));
        w.ack(3);
        for _ in 0..GRACE_TICKS + 5 {
            w.tick();
        }
        assert_eq!(w.0.len(), 1, "an older ack leaves it open");
        w.ack(4);
        for _ in 0..GRACE_TICKS {
            w.tick();
        }
        assert!(w.take_match(p(0, 1, 0), true, true), "still open in grace");
        w.push(PlaceWatch::new(5, p(0, 0, 0), p(0, 1, 0)));
        w.ack(5);
        for _ in 0..=GRACE_TICKS {
            w.tick();
        }
        assert!(!w.take_match(p(0, 1, 0), true, true), "closed");
    }

    #[test]
    fn two_placements_each_play_once() {
        let mut w = PlaceWatches::default();
        w.push(PlaceWatch::new(1, p(0, 0, 0), p(0, 1, 0)));
        w.push(PlaceWatch::new(2, p(0, 1, 0), p(0, 2, 0)));
        assert!(w.take_match(p(0, 1, 0), true, true));
        assert!(w.take_match(p(0, 2, 0), true, true));
        assert!(!w.take_match(p(0, 2, 0), true, true));
    }
}
