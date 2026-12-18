//! Eternal: back-to-front translucent terrain, as vanilla draws it.
//!
//! The blended pass doesn't write depth, so whatever draws last lands on
//! top: water meshed after the ice beside it painted over that ice, in a
//! grid that flipped chunk by chunk with the camera's side. Vanilla's
//! `SectionCompiler` sorts each section's translucent quads far to near
//! from the camera, and
//! `SectionRenderDispatcher.RenderSection.resortTransparency` sorts them again
//! once the camera has moved to where that order no longer holds
//! (`TranslucencyPointOfView`). Here the mesher sorts them
//! ([`sort_far_to_near`]) and [`TranslucentSorts`] remeshes the sections
//! the camera has moved around.

use eternal_world::position::ChunkPos;

/// Sorts `indices` (six to a quad) so the quads farthest from `camera` come
/// first, by their centres' distance as vanilla's `VertexSorting.byDistance`
/// sorts them, and returns the box around them; `None` when there are none,
/// or when no camera could see them in another order ([`order_free`]), so
/// the section never needs sorting again.
pub fn sort_far_to_near(
    position: impl Fn(u32) -> [f32; 3],
    indices: &mut Vec<u32>,
    camera: [f32; 3],
) -> Option<[[f32; 3]; 2]> {
    let quads = indices.as_chunks::<6>().0;
    if quads.is_empty() {
        return None;
    }
    let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
    let mut keyed: Vec<(f32, [u32; 6])> = quads
        .iter()
        .map(|quad| {
            let mut centre = [0.0f32; 3];
            for &i in &[quad[0], quad[1], quad[2], quad[4]] {
                let p = position(i);
                for axis in 0..3 {
                    centre[axis] += p[axis] * 0.25;
                    bounds[0][axis] = bounds[0][axis].min(p[axis]);
                    bounds[1][axis] = bounds[1][axis].max(p[axis]);
                }
            }
            let distance = (0..3)
                .map(|axis| (centre[axis] - camera[axis]).powi(2))
                .sum::<f32>();
            (distance, *quad)
        })
        .collect();
    // Stable, so equally far quads keep the mesher's order.
    keyed.sort_by(|a, b| b.0.total_cmp(&a.0));
    indices.clear();
    indices.extend(keyed.iter().flat_map(|(_, quad)| *quad));
    // Eternal: a calm sea's surface is drawn the same in any order.
    if order_free(&position, indices.as_chunks::<6>().0) {
        return None;
    }
    Some(bounds)
}

/// Eternal: whether every order of `quads` draws the same pixels: they all
/// lie in one axis-aligned plane, and none overlaps another except one over
/// the very same rectangle (water's top and its underside). Quads side by
/// side in a plane never cover each other, so the sea's flat surface needs
/// no sorting however the camera moves, where it was sorted again each
/// block the camera moved over it. The coinciding pairs stay in the
/// mesher's order: their centres are the same, so the sort kept them as the
/// mesher made them, and back-face culling draws only one of each pair
/// anyway, except under a shader pack, which draws water both sides.
fn order_free(position: impl Fn(u32) -> [f32; 3], quads: &[[u32; 6]]) -> bool {
    let corners = |quad: &[u32; 6]| [quad[0], quad[1], quad[2], quad[4]].map(&position);
    let Some(first) = quads.first().map(corners) else {
        return true;
    };
    let Some(axis) = (0..3).find(|&axis| first.iter().all(|p| p[axis] == first[0][axis])) else {
        return false;
    };
    let plane = first[0][axis];
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut rects = Vec::with_capacity(quads.len());
    for quad in quads {
        let corners = corners(quad);
        if corners.iter().any(|p| p[axis] != plane) {
            return false;
        }
        let mut rect = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for p in corners {
            rect[0] = rect[0].min(p[u]);
            rect[1] = rect[1].min(p[v]);
            rect[2] = rect[2].max(p[u]);
            rect[3] = rect[3].max(p[v]);
        }
        rects.push(rect);
    }
    rects.sort_by(|a, b| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.total_cmp(b))
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rects.dedup();
    // By left edge, so each rectangle need only be checked against those
    // starting before it ends.
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            if b[0] >= a[2] {
                break;
            }
            if b[1] < a[3] && a[1] < b[3] {
                return false;
            }
        }
    }
    true
}

/// Where the camera sits against a section's translucent box along one
/// axis: past either side, or within it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Below,
    Above,
    /// Within the box; at which block when the section is near enough for
    /// each block the camera moves to reorder what it sees.
    Within(Option<i32>),
}

/// Sections nearer the camera than this, in sections on every axis, sort
/// again whenever the camera moves a block inside their box.
const NEAR_SECTIONS: i32 = 2;
/// Vanilla resorts at most 15 sections a frame, nearest first.
const RESORTS_PER_FRAME: usize = 15;

/// Vanilla `TranslucencyPointOfView`, against the quads' box rather than
/// the whole section, so the sea's sections don't resort while the camera
/// is above them.
type PointOfView = [Side; 3];

fn point_of_view(bounds: &[[f64; 3]; 2], section: [i32; 3], camera: glam::DVec3) -> PointOfView {
    let camera = camera.to_array();
    let camera_section = camera.map(|c| (c.floor() as i32).div_euclid(16));
    let near = (0..3).all(|axis| (camera_section[axis] - section[axis]).abs() <= NEAR_SECTIONS);
    std::array::from_fn(|axis| {
        let c = camera[axis];
        if c < bounds[0][axis] {
            Side::Below
        } else if c > bounds[1][axis] {
            Side::Above
        } else {
            Side::Within(near.then(|| c.floor() as i32))
        }
    })
}

/// Which sections a camera move can have changed the point of view of
/// ([`point_of_view`]).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reach {
    All,
    /// Per axis, the sections the camera's path ran through, a section
    /// either side (a box's side can lie on a section's edge); and the
    /// sections near enough, at either end, for every block to count.
    Path {
        strip: [(i32, i32); 3],
        near: [(i32, i32); 3],
    },
}

impl Reach {
    /// After the camera moved from block `old` to `new`.
    fn between(old: [i32; 3], new: [i32; 3]) -> Self {
        let old = old.map(|c| c.div_euclid(16));
        let new = new.map(|c| c.div_euclid(16));
        if (0..3).any(|axis| (new[axis] - old[axis]).abs() > 2) {
            return Self::All;
        }
        let span =
            |axis: usize, by: i32| (old[axis].min(new[axis]) - by, old[axis].max(new[axis]) + by);
        Self::Path {
            strip: std::array::from_fn(|axis| span(axis, 1)),
            // `NEAR_SECTIONS` around either end, and one more: a section
            // stepping out of that reach changes too.
            near: std::array::from_fn(|axis| span(axis, NEAR_SECTIONS + 1)),
        }
    }

    fn may_change(&self, section: [i32; 3]) -> bool {
        match self {
            Self::All => true,
            Self::Path { strip, near } => {
                let within = |range: &(i32, i32), s: i32| (range.0..=range.1).contains(&s);
                (0..3).any(|axis| within(&strip[axis], section[axis]))
                    || (0..3).all(|axis| within(&near[axis], section[axis]))
            }
        }
    }
}

struct Sorted {
    /// The translucent quads' box, in world space.
    bounds: [[f64; 3]; 2],
    /// Where the camera was against it when its quads were sorted (or a
    /// resort was asked for).
    seen_from: PointOfView,
}

/// Eternal: the sorted sections in flat lists, their section coordinates
/// kept apart: a check reads 12 bytes a section to rule most of them out
/// ([`Reach`]) instead of walking a map of 100-byte entries. `slots` finds
/// a section by its key.
#[derive(Default)]
struct SectionTable {
    slots: eternal_world::light::fast_hash::Map<(ChunkPos, i32), u32>,
    keys: Vec<(ChunkPos, i32)>,
    coords: Vec<[i32; 3]>,
    sorted: Vec<Sorted>,
}

impl SectionTable {
    fn insert(&mut self, key: (ChunkPos, i32), coords: [i32; 3], sorted: Sorted) {
        if let Some(&slot) = self.slots.get(&key) {
            self.coords[slot as usize] = coords;
            self.sorted[slot as usize] = sorted;
            return;
        }
        self.slots.insert(key, self.keys.len() as u32);
        self.keys.push(key);
        self.coords.push(coords);
        self.sorted.push(sorted);
    }

    fn remove(&mut self, key: (ChunkPos, i32)) {
        let Some(slot) = self.slots.remove(&key) else {
            return;
        };
        let slot = slot as usize;
        self.keys.swap_remove(slot);
        self.coords.swap_remove(slot);
        self.sorted.swap_remove(slot);
        if let Some(&moved) = self.keys.get(slot) {
            self.slots.insert(moved, slot as u32);
        }
    }

    /// A teleport leaves the lists at their peak size.
    fn shrink(&mut self) {
        use eternal_core::shrink::ShrinkSparse;
        self.slots.shrink_sparse();
        self.keys.shrink_sparse();
        self.coords.shrink_sparse();
        self.sorted.shrink_sparse();
    }
}

/// The sections that draw translucent quads, and where the camera was for
/// their order.
#[derive(Default)]
pub struct TranslucentSorts {
    sections: SectionTable,
    /// The camera's block when the sections were last checked.
    checked_at: Option<[i32; 3]>,
    /// Some sections were left for a later frame by the per-frame cap.
    behind: bool,
}

impl TranslucentSorts {
    /// Records a column's freshly meshed sections in `replaced`: those of
    /// `sections` with translucent quads, sorted from `camera`.
    pub fn meshed(
        &mut self,
        pos: ChunkPos,
        min_y: i32,
        replaced: std::ops::Range<i32>,
        sections: &[super::mesher::SectionMesh],
        camera: glam::DVec3,
    ) {
        for si in replaced {
            self.sections.remove((pos, si));
        }
        for section in sections {
            let Some(local) = section.translucent_bounds else {
                continue;
            };
            let origin = [pos.x * 16, min_y + section.section_index * 16, pos.z * 16];
            let bounds: [[f64; 3]; 2] = std::array::from_fn(|corner| {
                std::array::from_fn(|axis| f64::from(origin[axis]) + f64::from(local[corner][axis]))
            });
            let section_pos = [pos.x, origin[1].div_euclid(16), pos.z];
            self.sections.insert(
                (pos, section.section_index),
                section_pos,
                Sorted {
                    seen_from: point_of_view(&bounds, section_pos, camera),
                    bounds,
                },
            );
        }
    }

    /// Forgets an unloaded column's `sections`.
    pub fn forget(&mut self, pos: ChunkPos, sections: i32) {
        for si in 0..sections {
            self.sections.remove((pos, si));
        }
        self.sections.shrink();
    }

    /// Forgets every section, for a new level.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The sections the camera has moved around since their quads were
    /// sorted, nearest first and at most [`RESORTS_PER_FRAME`], as
    /// `(column, section index)`; each counts as sorted from here on, so
    /// it's asked for once.
    pub fn due(&mut self, camera: glam::DVec3) -> Vec<(ChunkPos, i32)> {
        let block = camera.floor().as_ivec3().to_array();
        if self.checked_at == Some(block) && !self.behind {
            return Vec::new();
        }
        // Eternal: after a step of a block or two only the sections along
        // the camera's path, or near it, can see it from elsewhere; a
        // first check, a jump or a backlog looks at them all.
        let reach = match self.checked_at {
            Some(old) if !self.behind => Reach::between(old, block),
            _ => Reach::All,
        };
        self.checked_at = Some(block);
        let table = &self.sections;
        let mut due: Vec<(f64, usize, PointOfView)> = table
            .coords
            .iter()
            .enumerate()
            .filter_map(|(slot, &section)| {
                if !reach.may_change(section) {
                    return None;
                }
                let sorted = &table.sorted[slot];
                let now = point_of_view(&sorted.bounds, section, camera);
                (now != sorted.seen_from).then(|| {
                    let centre = glam::DVec3::from_array(std::array::from_fn(|axis| {
                        (sorted.bounds[0][axis] + sorted.bounds[1][axis]) * 0.5
                    }));
                    (centre.distance_squared(camera), slot, now)
                })
            })
            .collect();
        self.behind = due.len() > RESORTS_PER_FRAME;
        if self.behind {
            due.select_nth_unstable_by(RESORTS_PER_FRAME, |a, b| a.0.total_cmp(&b.0));
            due.truncate(RESORTS_PER_FRAME);
        }
        due.into_iter()
            .map(|(_, slot, now)| {
                self.sections.sorted[slot].seen_from = now;
                self.sections.keys[slot]
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit quad at height `y` over the cell at `x`, indexed `a b c c d a`.
    fn quad(vertices: &mut Vec<[f32; 3]>, x: f32, y: f32) -> [u32; 6] {
        let first = vertices.len() as u32;
        vertices.extend([
            [x, y, 0.0],
            [x, y, 1.0],
            [x + 1.0, y, 1.0],
            [x + 1.0, y, 0.0],
        ]);
        [first, first + 1, first + 2, first + 2, first + 3, first]
    }

    #[test]
    fn farthest_quads_draw_first() {
        let mut vertices = Vec::new();
        let ice = quad(&mut vertices, 0.0, 1.0);
        let water = quad(&mut vertices, 0.0, 0.9);
        let far_water = quad(&mut vertices, 5.0, 0.9);
        let mut indices: Vec<u32> = [ice, water, far_water].concat();
        let bounds =
            sort_far_to_near(|i| vertices[i as usize], &mut indices, [0.5, 3.0, 0.5]).unwrap();
        assert_eq!(indices, [far_water, water, ice].concat());
        assert_eq!(bounds, [[0.0, 0.9, 0.0], [6.0, 1.0, 1.0]]);
    }

    /// Eternal: a flat sea's top faces, both ways up, never resort; ice a
    /// block above them, or a quad overlapping another, still do.
    #[test]
    fn a_flat_surface_needs_no_sorting() {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for x in 0..4 {
            let top = quad(&mut vertices, x as f32, 0.875);
            let under = [top[0], top[4], top[2], top[2], top[1], top[0]];
            indices.extend(top);
            indices.extend(under);
        }
        let mut sorted = indices.clone();
        assert_eq!(
            sort_far_to_near(|i| vertices[i as usize], &mut sorted, [0.5, 3.0, 0.5]),
            None
        );
        // Every quad is still there, drawn far to near.
        assert_eq!(sorted.len(), indices.len());
        assert_eq!(&sorted[sorted.len() - 12..], &indices[..12]);

        let mut with_ice = indices.clone();
        with_ice.extend(quad(&mut vertices, 0.0, 1.0));
        assert!(
            sort_far_to_near(|i| vertices[i as usize], &mut with_ice, [0.5, 3.0, 0.5]).is_some()
        );

        let mut overlapping = indices.clone();
        overlapping.extend(quad(&mut vertices, 0.5, 0.875));
        assert!(
            sort_far_to_near(|i| vertices[i as usize], &mut overlapping, [0.5, 3.0, 0.5]).is_some()
        );
    }

    #[test]
    fn no_quads_have_no_bounds() {
        let mut indices = Vec::new();
        assert_eq!(sort_far_to_near(|_| [0.0; 3], &mut indices, [0.0; 3]), None);
    }

    #[test]
    fn moving_above_the_sea_resorts_nothing() {
        let mut sorts = TranslucentSorts::default();
        let pos = ChunkPos::new(0, 0);
        let bounds = [[0.0, 61.0, 0.0], [16.0, 63.0, 16.0]];
        sorts.sections.insert(
            (pos, 4),
            [0, 4, 0],
            Sorted {
                seen_from: point_of_view(&bounds, [0, 3, 0], glam::DVec3::new(-40.0, 70.0, 8.0)),
                bounds,
            },
        );
        // Still west of and above the box: same view.
        assert!(sorts.due(glam::DVec3::new(-39.0, 71.0, 8.0)).is_empty());
        // Crossing into its X span changes it, once.
        assert_eq!(sorts.due(glam::DVec3::new(3.0, 71.0, 8.0)), [(pos, 4)]);
        assert!(sorts.due(glam::DVec3::new(3.5, 71.0, 8.0)).is_empty());
    }

    /// Eternal: looking only along the camera's path finds what looking at
    /// every section finds, step for step, on a wander through boxes of
    /// every size, sides on section edges included.
    #[test]
    fn the_path_finds_what_a_full_check_finds() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let camera = glam::DVec3::new(8.5, 70.2, 8.5);
        let mut path = TranslucentSorts::default();
        let mut full = TranslucentSorts::default();
        for x in -6..6 {
            for z in -6..6 {
                for si in 2..7 {
                    if next(3) != 0 {
                        continue;
                    }
                    let lo: [f64; 3] = std::array::from_fn(|_| next(17) as f64);
                    let hi: [f64; 3] =
                        std::array::from_fn(|axis| (lo[axis] + next(17) as f64).min(16.0));
                    let origin = [x * 16, si * 16, z * 16].map(f64::from);
                    let bounds = [0, 1].map(|c| {
                        let corner = if c == 0 { lo } else { hi };
                        std::array::from_fn(|axis| origin[axis] + corner[axis])
                    });
                    let key = (ChunkPos::new(x, z), si);
                    for sorts in [&mut path, &mut full] {
                        sorts.sections.insert(
                            key,
                            [x, si, z],
                            Sorted {
                                seen_from: point_of_view(&bounds, [x, si, z], camera),
                                bounds,
                            },
                        );
                    }
                }
            }
        }
        let mut camera = camera;
        let mut checked = 0;
        for _ in 0..4000 {
            let axis = next(3) as usize;
            let step = (next(13) as f64 - 6.0) * 0.5;
            camera[axis] = (camera[axis] + step).clamp(-100.0, 100.0);
            // The full check still waits for a new block, as `due` does.
            if full.checked_at != Some(camera.floor().as_ivec3().to_array()) {
                full.checked_at = None;
            }
            let mut a = path.due(camera);
            let mut b = full.due(camera);
            a.sort_unstable_by_key(|&(p, si)| (p.x, p.z, si));
            b.sort_unstable_by_key(|&(p, si)| (p.x, p.z, si));
            assert_eq!(a, b, "at {camera}");
            checked += a.len();
        }
        assert!(checked > 100, "the wander resorted something: {checked}");
    }
}
