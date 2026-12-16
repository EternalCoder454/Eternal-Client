//! Vanilla `BeaconRenderer.submitBeaconBeam`, which the end gateway draws its
//! beam with.

use eternal_render::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};
use glam::{Quat, Vec3};

/// `submitBeaconBeam`'s arguments.
pub struct BeaconBeam {
    pub texture: CustomTexture,
    pub scale: f32,
    pub animation_time: f32,
    pub start: i32,
    pub height: i32,
    /// The core draws it opaque, the glow at alpha 32.
    pub color: [u8; 3],
    pub solid_radius: f32,
    pub glow_radius: f32,
}

impl BeaconBeam {
    /// Pushes the beam of the block whose corner sits at `origin`: the solid
    /// core turning with the animation, then the glow around it, both their
    /// textures scrolling along it.
    #[cfg(test)]
    pub fn push(&self, quads: &mut Vec<CustomQuad>, origin: Vec3) {
        self.push_culled(quads, origin, &|_, _| true);
    }

    /// [`Self::push`] drawing only the runs of [`SEGMENT`]-block segments
    /// `visible(start, end)` keeps, the heights relative to the block.
    /// Eternal: More Culling's beam culling.
    pub fn push_culled(
        &self,
        quads: &mut Vec<CustomQuad>,
        origin: Vec3,
        visible: &dyn Fn(i32, i32) -> bool,
    ) {
        let runs = visible_runs(self.start, self.start + self.height, visible);
        let centre = origin + Vec3::new(0.5, 0.0, 0.5);
        let time = self.animation_time;
        let scroll = if self.height < 0 { time } else { -time };
        let shifted = scroll * 0.2 - (scroll * 0.1).floor();
        let v2 = -1.0 + (shifted - shifted.floor());
        let length = self.height as f32 * self.scale;
        let [red, green, blue] = self.color;

        let r = self.solid_radius;
        let turn = Quat::from_rotation_y((time * 2.25 - 45.0).to_radians());
        self.push_part(
            quads,
            CustomRender::BeamOpaque,
            [red, green, blue, 255],
            |point| centre + turn * point,
            [(0.0, r), (r, 0.0), (-r, 0.0), (0.0, -r)],
            [length * (0.5 / r) + v2, v2],
            &runs,
        );
        let g = self.glow_radius;
        self.push_part(
            quads,
            CustomRender::BeamTranslucent,
            [red, green, blue, 32],
            |point| centre + point,
            [(-g, -g), (g, -g), (-g, g), (g, g)],
            [length + v2, v2],
            &runs,
        );
    }

    /// `renderPart`: the four sides between the `[wn, en, ws, es]` corners,
    /// `v` running from the beam's end to its start.
    #[allow(clippy::too_many_arguments)]
    fn push_part(
        &self,
        quads: &mut Vec<CustomQuad>,
        render: CustomRender,
        color: [u8; 4],
        place: impl Fn(Vec3) -> Vec3,
        [wn, en, ws, es]: [(f32, f32); 4],
        [v1, v2]: [f32; 2],
        runs: &[(i32, i32)],
    ) {
        let (full_start, full_end) = (self.start as f32, (self.start + self.height) as f32);
        // The texture's v runs linearly from `v2` at the start to `v1` at
        // the end, so a run takes the matching slice of it.
        let v_at = |y: f32| v2 + (y - full_start) / (full_end - full_start) * (v1 - v2);
        let vertex = |y, (x, z): (f32, f32), u, v| CustomVertex {
            position: place(Vec3::new(x, y, z)).to_array(),
            uv: [u, v],
            color,
            normal: [0; 4],
            light: 0.0,
        };
        for &(run_start, run_end) in runs {
            let whole = run_start == self.start && run_end == self.start + self.height;
            let (start, end) = (run_start as f32, run_end as f32);
            let (v1, v2) = if whole {
                (v1, v2)
            } else {
                (v_at(end), v_at(start))
            };
            for (a, b) in [(wn, en), (es, ws), (en, es), (ws, wn)] {
                quads.push(CustomQuad {
                    texture: self.texture.clone(),
                    render,
                    corners: [
                        vertex(end, a, 1.0, v1),
                        vertex(start, a, 1.0, v2),
                        vertex(start, b, 0.0, v2),
                        vertex(end, b, 0.0, v1),
                    ],
                });
            }
        }
    }
}

/// `BeaconRenderer.MAX_RENDER_Y`: how tall the top section draws.
const MAX_RENDER_Y: i32 = 2048;

/// Vanilla `BeaconRenderer.submit`: a beacon's beam sections in turn up from
/// the block at `origin`, the top one [`MAX_RENDER_Y`] tall, wider the
/// farther the eye is (`horizontal_distance` / 96, at least 1) unless the
/// player looks through a spyglass.
#[allow(clippy::too_many_arguments)]
pub fn push_beacon(
    quads: &mut Vec<CustomQuad>,
    sections: &[eternal_game::world::block_entity_client::BeamSection],
    origin: Vec3,
    horizontal_distance: f32,
    scoping: bool,
    partial_tick: f32,
    game_time: u64,
    visible: &dyn Fn(i32, i32) -> bool,
) {
    let widen = if scoping {
        1.0
    } else {
        (horizontal_distance / 96.0).max(1.0)
    };
    let mut start = 0;
    for (i, section) in sections.iter().enumerate() {
        let height = if i + 1 == sections.len() {
            MAX_RENDER_Y
        } else {
            section.height
        };
        let [_, r, g, b] = section.color.to_be_bytes();
        BeaconBeam {
            texture: CustomTexture::BeaconBeam,
            scale: 1.0,
            animation_time: (game_time % 40) as f32 + partial_tick,
            start,
            height,
            color: [r, g, b],
            solid_radius: 0.2 * widen,
            glow_radius: 0.25 * widen,
        }
        .push_culled(quads, origin, visible);
        start += section.height;
    }
}

/// Blocks per segment the culling keeps or drops.
pub const SEGMENT: i32 = 16;

/// The runs of `start..end`, cut in [`SEGMENT`]s on multiples of it, that
/// `visible` keeps, neighbouring kept segments joined into one.
fn visible_runs(start: i32, end: i32, visible: &dyn Fn(i32, i32) -> bool) -> Vec<(i32, i32)> {
    let mut runs: Vec<(i32, i32)> = Vec::new();
    let mut at = start;
    while at < end {
        let next = ((at.div_euclid(SEGMENT) + 1) * SEGMENT).min(end);
        if visible(at, next) {
            match runs.last_mut() {
                Some(run) if run.1 == at => run.1 = next,
                _ => runs.push((at, next)),
            }
        }
        at = next;
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_join_neighbouring_segments() {
        let all = visible_runs(-5, 40, &|_, _| true);
        assert_eq!(all, [(-5, 40)]);
        let gap = visible_runs(-5, 40, &|a, _| a != 16);
        assert_eq!(gap, [(-5, 16), (32, 40)]);
        assert!(visible_runs(0, 64, &|_, _| false).is_empty());
    }

    #[test]
    fn culled_beam_keeps_the_texture_where_it_is() {
        let beam = BeaconBeam {
            texture: CustomTexture::EndGatewayBeam,
            scale: 1.0,
            animation_time: 3.0,
            start: 0,
            height: 64,
            color: [255; 3],
            solid_radius: 0.15,
            glow_radius: 0.175,
        };
        let (mut whole, mut cut) = (Vec::new(), Vec::new());
        beam.push(&mut whole, Vec3::ZERO);
        beam.push_culled(&mut cut, Vec3::ZERO, &|a, _| a == 16);
        // Four sides, in the core and the glow, for the one segment.
        assert_eq!(cut.len(), 8);
        let at = |quads: &[CustomQuad], y: f32| {
            quads[0]
                .corners
                .iter()
                .find(|c| (c.position[1] - y).abs() < 1e-4)
                .map(|c| c.uv[1])
                .unwrap()
        };
        // v runs linearly along the whole beam; the segment's ends match.
        let (v0, v64) = (at(&whole, 0.0), at(&whole, 64.0));
        for y in [16.0, 32.0] {
            let expected = v0 + (v64 - v0) * y / 64.0;
            assert!((at(&cut, y) - expected).abs() < 1e-3, "{y}");
        }
    }

    /// The core's four sides and the glow's four, spanning the beam's
    /// height, the glow at alpha 32 and its texture repeating once a block.
    #[test]
    fn beam_spans_its_height() {
        let mut quads = Vec::new();
        BeaconBeam {
            texture: CustomTexture::EndGatewayBeam,
            scale: 1.0,
            animation_time: 0.0,
            start: -10,
            height: 20,
            color: [1, 2, 3],
            solid_radius: 0.15,
            glow_radius: 0.175,
        }
        .push(&mut quads, Vec3::ZERO);
        assert_eq!(quads.len(), 8);
        let glow = &quads[4];
        assert_eq!(glow.render, CustomRender::BeamTranslucent);
        assert_eq!(glow.corners[0].color, [1, 2, 3, 32]);
        assert_eq!(glow.corners[0].position[1], 10.0);
        assert_eq!(glow.corners[1].position[1], -10.0);
        assert_eq!(glow.corners[0].uv[1] - glow.corners[1].uv[1], 20.0);
    }
}
