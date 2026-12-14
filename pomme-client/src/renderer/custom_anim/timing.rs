//! Eternal: which frame a custom animation shows at a tick.

use super::properties::AnimProps;

/// What an animation shows: a tile, and for interpolation the next one and
/// how far toward it (in 64ths).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pose {
    pub tile: u32,
    pub next_tile: u32,
    pub blend: u8,
}

pub const BLEND_STEPS: u8 = 64;

pub struct Schedule {
    /// `(tile, ticks shown)` in play order.
    frames: Vec<(u32, f64)>,
    total: f64,
    interpolate: bool,
    skip: u64,
    speed: f64,
}

/// The `(tile, duration)` list `props` plays over an image of `tile_count`
/// tiles; tiles past the image are dropped.
pub fn frame_list(props: &AnimProps, tile_count: u32) -> Vec<(u32, u32)> {
    if props.frames.is_empty() {
        return (0..tile_count)
            .map(|tile| (tile, props.default_duration))
            .collect();
    }
    props
        .frames
        .iter()
        .filter(|frame| frame.tile < tile_count)
        .map(|frame| (frame.tile, frame.duration.unwrap_or(props.default_duration)))
        .collect()
}

impl Schedule {
    /// `None` without a frame.
    pub fn new(frames: &[(u32, u32)], props: &AnimProps) -> Option<Self> {
        if frames.is_empty() {
            return None;
        }
        let frames: Vec<(u32, f64)> = frames
            .iter()
            .map(|&(tile, ticks)| (tile, f64::from(ticks.max(1))))
            .collect();
        let total = frames.iter().map(|f| f.1).sum();
        Some(Self {
            frames,
            total,
            interpolate: props.interpolate,
            skip: u64::from(props.skip),
            speed: f64::from(props.speed),
        })
    }

    /// The pose after `tick` ticks.
    pub fn pose(&self, tick: u64) -> Pose {
        // With interpolation `skip` holds the blend for that many extra ticks.
        let tick = if self.interpolate {
            tick - tick % (self.skip + 1)
        } else {
            tick
        };
        let mut position = (tick as f64 * self.speed) % self.total;
        let mut index = 0;
        for (i, &(_, ticks)) in self.frames.iter().enumerate() {
            index = i;
            if position < ticks {
                break;
            }
            position -= ticks;
        }
        let (tile, ticks) = self.frames[index];
        if !self.interpolate {
            return Pose {
                tile,
                next_tile: tile,
                blend: 0,
            };
        }
        Pose {
            tile,
            next_tile: self.frames[(index + 1) % self.frames.len()].0,
            blend: ((position / ticks) * f64::from(BLEND_STEPS)) as u8,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::properties::parse;
    use super::*;

    fn props(extra: &str) -> AnimProps {
        parse(
            "minecraft",
            "a.properties",
            &format!("from=a\nto=b\n{extra}"),
        )
        .unwrap()
    }

    fn tiles(schedule: &Schedule, ticks: std::ops::Range<u64>) -> Vec<u32> {
        ticks.map(|t| schedule.pose(t).tile).collect()
    }

    #[test]
    fn default_frames_are_every_tile_one_tick_each() {
        let p = props("");
        let frames = frame_list(&p, 3);
        assert_eq!(frames, [(0, 1), (1, 1), (2, 1)]);
        let s = Schedule::new(&frames, &p).unwrap();
        assert_eq!(tiles(&s, 0..7), [0, 1, 2, 0, 1, 2, 0]);
    }

    #[test]
    fn durations_hold_frames() {
        let p = props("duration=2\ntile.0=0\ntile.1=1\nduration.1=3");
        let s = Schedule::new(&frame_list(&p, 2), &p).unwrap();
        assert_eq!(tiles(&s, 0..11), [0, 0, 1, 1, 1, 0, 0, 1, 1, 1, 0]);
    }

    #[test]
    fn tiles_past_the_image_are_dropped() {
        let p = props("tile.0=0\ntile.1=9\ntile.2=1");
        assert_eq!(frame_list(&p, 2), [(0, 1), (1, 1)]);
        assert!(Schedule::new(&frame_list(&p, 0), &p).is_none());
    }

    #[test]
    fn speed_scales_time() {
        let p = props("speed=2\nduration=2");
        let s = Schedule::new(&frame_list(&p, 3), &p).unwrap();
        assert_eq!(tiles(&s, 0..6), [0, 1, 2, 0, 1, 2]);
    }

    #[test]
    fn interpolation_blends_toward_the_next_tile() {
        let p = props("interpolate=true\nduration=4");
        let s = Schedule::new(&frame_list(&p, 2), &p).unwrap();
        let at = |t| s.pose(t);
        assert_eq!(
            at(0),
            Pose {
                tile: 0,
                next_tile: 1,
                blend: 0
            }
        );
        assert_eq!(at(2).blend, BLEND_STEPS / 2);
        assert_eq!((at(4).tile, at(4).next_tile, at(4).blend), (1, 0, 0));
        assert_eq!(at(8).tile, 0);
    }

    #[test]
    fn skip_holds_the_blend() {
        let p = props("interpolate=true\nduration=8\nskip=1");
        let s = Schedule::new(&frame_list(&p, 2), &p).unwrap();
        assert_eq!(s.pose(2), s.pose(3));
        assert_ne!(s.pose(3), s.pose(4));
    }
}
