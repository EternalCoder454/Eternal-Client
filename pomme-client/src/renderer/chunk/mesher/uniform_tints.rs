//! Eternal: the single-biome fast path for tints. A column whose biome cells
//! (the meshed span plus everything the Biome Blend kernel reads around it)
//! are all one biome tints every block alike, so the 25-sample (at the
//! default radius) blend per face collapses to four colours worked out once.

use super::{
    BiomeClimate, ChunkPos, ChunkStoreSnapshot, GrassColorModifier, blend_color_with_radius,
    foliage_color, grass_color,
};

/// The colours every tint of a one-biome column resolves to, already blended.
pub(super) struct UniformTints {
    /// `None` where the colour varies by position (swamp grass).
    pub grass: Option<[f32; 3]>,
    pub foliage: [f32; 3],
    pub dry_foliage: [f32; 3],
    pub water: [f32; 3],
}

impl UniformTints {
    /// The tints for `pos`'s meshed span `ys` at Biome Blend `radius`, or
    /// `None` if the cells they read hold more than one biome.
    pub(super) fn of_column(
        snapshot: &ChunkStoreSnapshot,
        pos: ChunkPos,
        ys: std::ops::Range<i32>,
        radius: i32,
    ) -> Option<Self> {
        let biome = uniform_biome(snapshot, pos, ys, radius)?;
        let climate = snapshot.biome_climate_of(biome);
        Some(Self::of_climate(snapshot, &climate, radius))
    }

    fn of_climate(snapshot: &ChunkStoreSnapshot, climate: &BiomeClimate, radius: i32) -> Self {
        // Blending identical samples still round-trips them through bytes.
        let blend = |color: [f32; 3]| blend_color_with_radius(0, 0, radius, |_, _| color);
        Self {
            grass: (!matches!(climate.grass_color_modifier, GrassColorModifier::Swamp))
                .then(|| blend(grass_color(climate, &snapshot.grass_colormap, 0, 0))),
            foliage: blend(foliage_color(climate, &snapshot.foliage_colormap)),
            dry_foliage: blend(super::dry_foliage_color(
                climate,
                &snapshot.dry_foliage_colormap,
            )),
            water: blend(climate.water_color),
        }
    }
}

/// The one biome id in every cell a tint in the column can read: blocks up
/// to one outside the column, `radius` further in X/Z, and a block's Y or
/// one off it. A cell outside the loaded columns reads as biome 0, as
/// `get_biome` does.
fn uniform_biome(
    snapshot: &ChunkStoreSnapshot,
    pos: ChunkPos,
    ys: std::ops::Range<i32>,
    radius: i32,
) -> Option<u32> {
    let reach = 1 + radius;
    let (x0, x1) = (pos.x * 16 - reach, pos.x * 16 + 15 + reach);
    let (z0, z1) = (pos.z * 16 - reach, pos.z * 16 + 15 + reach);
    let mut seen: Option<u32> = None;
    let mut same = |biome: u32| *seen.get_or_insert(biome) == biome;
    for cz in z0.div_euclid(16)..=z1.div_euclid(16) {
        for cx in x0.div_euclid(16)..=x1.div_euclid(16) {
            let chunk = snapshot
                .chunks
                .iter()
                .find(|(p, _)| *p == ChunkPos::new(cx, cz))
                .and_then(|(_, c)| c.as_ref());
            // Biome cells are 4x4 blocks in X/Z and Y.
            let cells = |lo: i32, hi: i32, base: i32| {
                let first = lo.max(base).div_euclid(4) * 4;
                let last = hi.min(base + 15);
                (first..=last).step_by(4)
            };
            let Some(chunk) = chunk else {
                if !same(0) {
                    return None;
                }
                continue;
            };
            let chunk = chunk.read();
            for z in cells(z0, z1, cz * 16) {
                for x in cells(x0, x1, cx * 16) {
                    // `ys.start - 4 ..= ys.end` is every Y cell from two
                    // blocks under the span to one over it.
                    for y in (ys.start - 4..=ys.end).step_by(4) {
                        // Above or below the world nothing is meshed to tint.
                        let Some(biome) = chunk.biome(x, y, z, snapshot.min_y) else {
                            continue;
                        };
                        if !same(biome) {
                            return None;
                        }
                    }
                }
            }
        }
    }
    // An empty world (nothing loaded at all) reads as biome 0.
    Some(seen.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blending_one_colour_is_its_byte_round_trip() {
        let color = [0.4745098, 0.7529412, 0.3490196];
        for radius in [0_i32, 2, 7] {
            let blended = blend_color_with_radius(5, -3, radius, |_, _| color);
            assert_eq!(blended, blend_color_with_radius(0, 0, 0, |_, _| color));
        }
    }
}

#[cfg(test)]
mod edge_tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use super::super::{ChunkStoreSnapshot, Colormap};
    use super::*;
    use crate::world::block::BlockStateTable;
    use crate::world::block::model::CardinalLighting;
    use crate::world::chunk::Chunk;

    /// The Biome Blend is a process-wide setting these tests each set.
    static BLEND: std::sync::Mutex<()> = std::sync::Mutex::new(());

    const MIN_Y: i32 = 0;
    const SECTIONS: usize = 4;
    /// The meshed span: the two middle sections.
    const YS: std::ops::Range<i32> = 16..48;

    fn climate(level: f32) -> BiomeClimate {
        BiomeClimate {
            grass_color_override: Some([level; 3]),
            foliage_color_override: Some([level; 3]),
            dry_foliage_color_override: Some([level; 3]),
            water_color: [level; 3],
            ..BiomeClimate::default()
        }
    }

    /// Every column of the 3x3 around (0, 0) is biome 0 (colour 0.0).
    fn snapshot() -> ChunkStoreSnapshot {
        let chunks = (-1..=1)
            .flat_map(|x| (-1..=1).map(move |z| ChunkPos::new(x, z)))
            .map(|p| {
                let chunk = Chunk::empty(SECTIONS);
                (p, Some(Arc::new(parking_lot::RwLock::new(chunk))))
            })
            .collect();
        let map = || Arc::new(Colormap::from_pixels(vec![[10, 20, 30]; 256 * 256]));
        ChunkStoreSnapshot {
            block_state_table: BlockStateTable::native(),
            block_tags: Arc::default(),
            chunks,
            light: HashMap::new(),
            grass_colormap: map(),
            foliage_colormap: map(),
            dry_foliage_colormap: map(),
            biome_climate: Arc::new(HashMap::from([(0, climate(0.0)), (1, climate(1.0))])),
            cardinal_lighting: CardinalLighting::DEFAULT,
            pack: None,
            min_y: MIN_Y,
            height: SECTIONS as u32 * 16,
            blocks: None,
            climates: None,
            light_levels: None,
            tint_biome: None,
            uniform_tints: None,
            camera: glam::DVec3::ZERO,
            leaf_culling: Default::default(),
        }
    }

    /// Sets the biome of the cell holding block `(x, y, z)` to 1.
    fn set_cell(snapshot: &ChunkStoreSnapshot, x: i32, y: i32, z: i32) {
        let pos = ChunkPos::new(x.div_euclid(16), z.div_euclid(16));
        let chunk = snapshot
            .chunks
            .iter()
            .find(|(p, _)| *p == pos)
            .and_then(|(_, c)| c.as_ref())
            .expect("in the 3x3");
        let mut chunk = chunk.write();
        let section = &mut chunk.sections[((y - MIN_Y) / 16) as usize];
        section.biomes.get_and_set(
            (x.rem_euclid(16) / 4) as u32,
            ((y - MIN_Y).rem_euclid(16) / 4) as u32,
            (z.rem_euclid(16) / 4) as u32,
            1,
            8,
        );
    }

    fn tints(s: &ChunkStoreSnapshot, x: i32, y: i32, z: i32) -> [[f32; 3]; 4] {
        [
            s.grass_tint(x, y, z),
            s.foliage_tint(x, y, z),
            s.dry_foliage_tint(x, y, z),
            s.water_tint(x, y, z),
        ]
    }

    /// Every tint a block of the column (or one block outside it) can ask
    /// for, with the fast path and without.
    fn all_tints(s: &mut ChunkStoreSnapshot, radius: i32) -> (Vec<[[f32; 3]; 4]>, bool) {
        let _guard = BLEND.lock().unwrap_or_else(|e| e.into_inner());
        let uniform = UniformTints::of_column(s, ChunkPos::new(0, 0), YS, radius);
        let is_uniform = uniform.is_some();
        let out = |s: &ChunkStoreSnapshot| {
            let mut all = Vec::new();
            for x in -1..=16 {
                for z in -1..=16 {
                    for y in YS.start - 1..=YS.end {
                        all.push(tints(s, x, y, z));
                    }
                }
            }
            all
        };
        crate::renderer::chunk::mesh_options::set(true, false, radius);
        s.uniform_tints = None;
        let slow = out(s);
        s.uniform_tints = uniform;
        let fast = out(s);
        s.uniform_tints = None;
        assert_eq!(slow, fast, "radius {radius}: fast path differs");
        crate::renderer::chunk::mesh_options::set(true, false, 2);
        (slow, is_uniform)
    }

    #[test]
    fn one_cell_at_the_edge_of_the_kernel_breaks_uniformity() {
        for radius in [0_i32, 2, 7] {
            let reach = 1 + radius;
            // Outermost X/Z and Y cells the kernel reads, at each corner.
            let xs = [-reach, 16 + radius];
            let zs = xs;
            let ys = [YS.start - 4, YS.end];
            let mid_y = 32;
            let mut cases = Vec::new();
            for &x in &xs {
                for &z in &zs {
                    for &y in &ys {
                        cases.push((x, y, z));
                    }
                    cases.push((x, mid_y, z));
                }
            }
            for &y in &ys {
                cases.push((8, y, 8));
            }
            for (x, y, z) in cases {
                let mut s = snapshot();
                // The blocks one outside the column read `reach` around them.
                set_cell(&s, x, y, z);
                let (_, uniform) = all_tints(&mut s, radius);
                assert!(!uniform, "radius {radius}: cell ({x},{y},{z}) was missed");
            }
        }
    }

    #[test]
    fn a_cell_past_the_kernels_reach_leaves_the_fast_path_on() {
        for radius in [0_i32, 2, 7] {
            let reach = 1 + radius;
            // Cells whose every block lies outside [-reach, 16 + reach], or
            // outside the Y cells of `YS.start - 4 ..= YS.end`.
            let outside_x = [
                (-reach).div_euclid(4) * 4 - 4,
                (16 + radius).div_euclid(4) * 4 + 4,
            ];
            let mut cases = Vec::new();
            for &x in &outside_x {
                cases.push((x, 32, 8));
                cases.push((8, 32, x));
            }
            cases.push((8, YS.start - 8, 8));
            cases.push((8, YS.end + 4, 8));
            for (x, y, z) in cases {
                let mut s = snapshot();
                set_cell(&s, x, y, z);
                let (_, uniform) = all_tints(&mut s, radius);
                assert!(uniform, "radius {radius}: cell ({x},{y},{z}) was outside");
            }
        }
    }

    #[test]
    fn a_kernel_edge_cell_changes_the_slow_path_tints() {
        // Proves the edge tests above bite: the far cell does show up in a
        // corner block's blended colour.
        let mut s = snapshot();
        set_cell(&s, -8, 32, -8);
        let (slow, uniform) = all_tints(&mut s, 7);
        assert!(!uniform);
        assert!(slow.iter().any(|t| t[3] != [0.0; 3]));
    }
}
