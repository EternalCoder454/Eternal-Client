//! Eternal: one animated rectangle of a texture: the decoded frames at each
//! mip level the rectangle's alignment allows, and the upload that copies the
//! shown one in.

use eternal_rhi as rhi;

use super::Decoded;
use super::timing::{BLEND_STEPS, Pose, Schedule, frame_list};
use crate::util;

pub struct Target {
    /// Level-0 rectangle in the texture.
    origin: [u32; 2],
    size: [u32; 2],
    /// `tiles[tile][level]`, RGBA.
    tiles: Vec<Vec<Vec<u8>>>,
    schedule: Schedule,
    shown: Option<Pose>,
    staging: Vec<rhi::backend::Buffer>,
    scratch: Vec<u8>,
}

/// Half-size copy of `rgba` (`w` x `h`, both even), averaging 2x2 texels.
fn halve(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let mut out = Vec::with_capacity(w / 2 * (h / 2) * 4);
    for y in 0..h / 2 {
        for x in 0..w / 2 {
            for c in 0..4 {
                let at =
                    |dx: usize, dy: usize| u32::from(rgba[((y * 2 + dy) * w + x * 2 + dx) * 4 + c]);
                out.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8);
            }
        }
    }
    out
}

/// `new` blends `a` toward `b` by `blend`/[`BLEND_STEPS`].
fn mix(a: &[u8], b: &[u8], blend: u8, out: &mut Vec<u8>) {
    let t = f32::from(blend) / f32::from(BLEND_STEPS);
    out.clear();
    out.extend(
        a.iter()
            .zip(b)
            .map(|(&a, &b)| (f32::from(a) * (1.0 - t) + f32::from(b) * t).round() as u8),
    );
}

impl Target {
    /// Animates `decoded` over the rectangle it names in a `tex_w` x
    /// `tex_h` texture whose rectangle is shifted by `shift` (a sprite's
    /// place in an atlas), with up to `max_levels` mip levels. `None` when
    /// nothing can play.
    pub fn new(
        decoded: &Decoded,
        shift: [u32; 2],
        tex_size: [u32; 2],
        max_levels: u32,
    ) -> Option<Self> {
        let props = &decoded.props;
        // The frame cells are as big as the animated rectangle asks, which is
        // the whole texture unless `w` and `h` say otherwise.
        let cell = [
            props.w.unwrap_or(tex_size[0] - props.x.min(tex_size[0])),
            props.h.unwrap_or(tex_size[1] - props.y.min(tex_size[1])),
        ];
        if cell[0] == 0 || cell[1] == 0 || cell[0] > decoded.width || cell[1] > decoded.height {
            return None;
        }
        // Only the part inside the texture is drawn.
        let size = [
            cell[0].min(tex_size[0].saturating_sub(props.x)),
            cell[1].min(tex_size[1].saturating_sub(props.y)),
        ];
        if size[0] == 0 || size[1] == 0 {
            return None;
        }
        let columns = decoded.width / cell[0];
        let tile_count = columns * (decoded.height / cell[1]);
        // Eternal: `w=1 h=1` on a large image made millions of tiles, each
        // walked every tick; explicit `tile.N` keys already stop at 4096.
        if tile_count > 4096 {
            tracing::warn!("Custom animation has {tile_count} tiles; more than 4096 is ignored");
            return None;
        }
        let frames = frame_list(props, tile_count);
        let schedule = Schedule::new(&frames, props)?;

        let origin = [shift[0] + props.x, shift[1] + props.y];
        let mut levels = 1;
        while levels < max_levels {
            let step = 1u32 << levels;
            if [origin[0], origin[1], size[0], size[1]]
                .iter()
                .any(|v| v % step != 0)
            {
                break;
            }
            levels += 1;
        }

        let mut used: Vec<u32> = frames.iter().map(|f| f.0).collect();
        used.sort_unstable();
        used.dedup();
        let mut tiles = vec![Vec::new(); tile_count as usize];
        for tile in used {
            let (cx, cy) = ((tile % columns) * cell[0], (tile / columns) * cell[1]);
            let mut level0 = Vec::with_capacity(util::rgba_len(size[0], size[1]));
            for row in 0..size[1] {
                let start = (((cy + row) * decoded.width + cx) * 4) as usize;
                level0.extend_from_slice(&decoded.rgba[start..start + size[0] as usize * 4]);
            }
            let mut chain = vec![level0];
            for level in 1..levels {
                let previous = chain.last().expect("level 0 exists");
                chain.push(halve(
                    previous,
                    size[0] >> (level - 1),
                    size[1] >> (level - 1),
                ));
            }
            tiles[tile as usize] = chain;
        }
        Some(Self {
            origin,
            size,
            tiles,
            schedule,
            shown: None,
            staging: Vec::new(),
            scratch: Vec::new(),
        })
    }

    fn levels(&self) -> u32 {
        self.tiles
            .iter()
            .find(|chain| !chain.is_empty())
            .map_or(1, |chain| chain.len() as u32)
    }

    /// Makes the host buffers the copies read from.
    pub fn init_gpu(&mut self, device: &rhi::backend::Device) {
        let bytes: usize = (0..self.levels())
            .map(|l| util::rgba_len(self.size[0] >> l, self.size[1] >> l))
            .sum();
        self.staging = util::create_per_frame_staging_buffers(device, bytes as u64, "custom_anim");
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.staging);
    }

    /// Copies the pose `tick` calls for into `texture` (`mips` levels,
    /// read by shaders), if it isn't what's there already.
    pub fn record(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        tick: u64,
        texture: rhi::backend::TextureHandle,
        mips: u32,
    ) {
        let pose = self.schedule.pose(tick);
        if self.shown == Some(pose) {
            return;
        }
        let levels = self.levels().min(mips);
        let Some(staging) = self.staging.get_mut(frame) else {
            return;
        };
        self.shown = Some(pose);
        let mut copies = Vec::new();
        let mut offset = 0;
        for level in 0..levels {
            let current = &self.tiles[pose.tile as usize][level as usize];
            let pixels: &[u8] = if pose.blend == 0 || pose.tile == pose.next_tile {
                current
            } else {
                let next = &self.tiles[pose.next_tile as usize][level as usize];
                mix(current, next, pose.blend, &mut self.scratch);
                &self.scratch
            };
            staging.write_at(offset, pixels);
            copies.push(rhi::TexelCopy {
                buffer_offset: offset as u64,
                mip_level: level,
                layer: 0,
                origin: [self.origin[0] >> level, self.origin[1] >> level],
                width: self.size[0] >> level,
                height: self.size[1] >> level,
            });
            offset += pixels.len();
        }
        let transition = |from, to| rhi::backend::TextureTransition {
            texture,
            range: rhi::TextureRange {
                mips,
                ..rhi::TextureRange::BASE
            },
            from,
            to,
        };
        encoder.transition_textures(&[transition(
            rhi::TextureUse::ShaderRead,
            rhi::TextureUse::CopyDst,
        )]);
        encoder.copy_buffer_to_texture(staging.handle(), texture, &copies);
        encoder.transition_textures(&[transition(
            rhi::TextureUse::CopyDst,
            rhi::TextureUse::ShaderRead,
        )]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::custom_anim::properties::parse;

    fn decoded(props: &str, w: u32, h: u32) -> Decoded {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                // Each 4x4 cell, a shade of its own.
                rgba.extend_from_slice(&[((x / 4 + (y / 4) * 10) * 10) as u8, 0, 0, 255]);
            }
        }
        Decoded {
            props: parse(
                "minecraft",
                "a.properties",
                &format!("from=a\nto=b\n{props}"),
            )
            .unwrap(),
            rgba,
            width: w,
            height: h,
        }
    }

    #[test]
    fn cuts_tiles_and_builds_levels() {
        let d = decoded("w=4\nh=4\nx=4\ny=4", 8, 16);
        // 4x4 cells, two columns, four rows.
        let t = Target::new(&d, [8, 8], [32, 32], 4).unwrap();
        assert_eq!(t.origin, [12, 12]);
        assert_eq!(t.levels(), 3);
        assert_eq!(t.tiles.len(), 8);
        assert_eq!(t.tiles[1][0][0], 10);
        assert_eq!(t.tiles[0][1].len(), 2 * 2 * 4);
    }

    #[test]
    fn unaligned_rectangles_keep_level_zero_only() {
        let d = decoded("w=4\nh=4\nx=1", 4, 8);
        assert_eq!(Target::new(&d, [0, 0], [16, 16], 4).unwrap().levels(), 1);
    }

    #[test]
    fn rejects_a_cell_bigger_than_the_image() {
        assert!(Target::new(&decoded("w=16\nh=4", 8, 8), [0, 0], [32, 32], 1).is_none());
    }

    #[test]
    fn default_size_is_the_target() {
        let d = decoded("", 16, 32);
        let t = Target::new(&d, [0, 0], [16, 16], 1).unwrap();
        assert_eq!(t.size, [16, 16]);
        assert_eq!(t.tiles.len(), 2);
    }

    #[test]
    fn halving_averages() {
        assert_eq!(
            halve(&[0, 0, 0, 0, 4, 4, 4, 4, 8, 8, 8, 8, 4, 4, 4, 4], 2, 2),
            [4; 4]
        );
    }

    #[test]
    fn mixing_blends() {
        let mut out = Vec::new();
        mix(&[0, 100], &[64, 0], 32, &mut out);
        assert_eq!(out, [32, 50]);
    }
}
