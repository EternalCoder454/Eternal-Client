//! Eternal: block-face culling, after Sodium's `ModelQuadFacing` grouping.
//!
//! The mesher sorts each section's solid and cutout quads by which way they
//! face: those not aligned to an axis first, then one run per direction
//! (Down, Up, North, South, West, East). The cull shader then skips every run
//! that faces away from the camera across the whole section box, which
//! backface culling would otherwise throw away a triangle at a time after
//! the vertex stage.

/// Quads per direction, in [`GROUPS`] order; what's left of the layer's
/// indices before them is the unaligned group.
pub type FaceQuads = [u16; 6];

/// Each quad is two triangles.
const INDICES_PER_QUAD: usize = 6;

/// How far from axis-aligned a quad's normal may be and still group: a
/// tilted face can be seen from places its plane's axis test would say
/// can't, so only exact faces group.
const ALIGNED: f32 = 1e-4;

/// Sorts `indices` (whole quads over `positions`) into the unaligned group
/// then the six direction groups, stably, and counts each direction's quads.
/// A count that would overflow leaves the layer unsorted, all unaligned.
///
/// A counting sort through per-thread scratch: every section a mesher
/// worker finishes comes through here twice, so it allocates nothing once
/// warm.
pub fn sort(positions: impl Fn(u32) -> [f32; 3], indices: &mut [u32]) -> FaceQuads {
    if !indices.len().is_multiple_of(INDICES_PER_QUAD) {
        return [0; 6];
    }
    thread_local! {
        static SCRATCH: std::cell::RefCell<(Vec<u8>, Vec<u32>)> = Default::default();
    }
    SCRATCH.with_borrow_mut(|(groups, sorted)| {
        groups.clear();
        let mut totals = [0usize; 7];
        for quad in indices.as_chunks::<INDICES_PER_QUAD>().0 {
            let base = *quad.iter().min().expect("a quad has indices");
            let group = facing(positions(base), positions(base + 1), positions(base + 2))
                .map_or(0, |direction| direction + 1);
            totals[group] += 1;
            groups.push(group as u8);
        }
        let mut counts = [0u16; 6];
        for (count, &total) in counts.iter_mut().zip(&totals[1..]) {
            let Ok(quads) = u16::try_from(total) else {
                return [0; 6];
            };
            *count = quads;
        }
        // Already in group order (all unaligned, say): nothing to move.
        if groups.is_sorted() {
            return counts;
        }
        let mut next = [0usize; 7];
        let mut at = 0;
        for (next, total) in next.iter_mut().zip(totals) {
            *next = at;
            at += total * INDICES_PER_QUAD;
        }
        sorted.clear();
        sorted.resize(indices.len(), 0);
        for (quad, &group) in indices
            .as_chunks::<INDICES_PER_QUAD>()
            .0
            .iter()
            .zip(groups.iter())
        {
            let at = &mut next[usize::from(group)];
            sorted[*at..*at + INDICES_PER_QUAD].copy_from_slice(quad);
            *at += INDICES_PER_QUAD;
        }
        indices.copy_from_slice(sorted);
        counts
    })
}

/// The direction (0 Down, 1 Up, 2 North, 3 South, 4 West, 5 East) the
/// triangle `a b c` faces, front being the side the terrain pipelines keep
/// with back-face culling; `None` unless it's exactly axis-aligned.
fn facing(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<usize> {
    let u = glam::Vec3::from(b) - glam::Vec3::from(a);
    let v = glam::Vec3::from(c) - glam::Vec3::from(a);
    // The quads wind counter-clockwise seen from the front (a cube's
    // outside), so the front normal is u × v.
    let n = u.cross(v);
    let len_sq = n.length_squared();
    if len_sq < 1e-24 {
        return None;
    }
    // |n.i| / |n| >= 1 - ALIGNED, squared, so no square root.
    let min_sq = (1.0 - ALIGNED) * (1.0 - ALIGNED) * len_sq;
    let axis = if n.y * n.y >= min_sq {
        if n.y < 0.0 { 0 } else { 1 }
    } else if n.z * n.z >= min_sq {
        if n.z < 0.0 { 2 } else { 3 }
    } else if n.x * n.x >= min_sq {
        if n.x < 0.0 { 4 } else { 5 }
    } else {
        return None;
    };
    Some(axis)
}

/// Packs both layers' counts, two per word, for `ChunkMeta`.
pub fn pack(solid: FaceQuads, cutout: FaceQuads) -> [u32; 6] {
    let count = |i: usize| u32::from(if i < 6 { solid[i] } else { cutout[i - 6] });
    std::array::from_fn(|i| count(2 * i) | count(2 * i + 1) << 16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::chunk::mesher::cube_face_geometry;
    use crate::world::block::model::Direction;

    const DIRECTIONS: [Direction; 6] = [
        Direction::Down,
        Direction::Up,
        Direction::North,
        Direction::South,
        Direction::West,
        Direction::East,
    ];

    #[test]
    fn a_cube_face_groups_under_its_own_direction() {
        for (expected, direction) in DIRECTIONS.into_iter().enumerate() {
            let (p, _) = cube_face_geometry(direction);
            // The mesher indexes a face `base, base+1, base+2` for its first
            // triangle.
            assert_eq!(facing(p[0], p[1], p[2]), Some(expected), "{direction:?}");
        }
    }

    #[test]
    fn sorting_puts_unaligned_quads_first_then_each_direction() {
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        let mut push = |quad: [[f32; 3]; 4]| {
            let base = positions.len() as u32;
            positions.extend(quad);
            indices.extend([base, base + 1, base + 2, base + 2, base + 3, base]);
        };
        let (east, _) = cube_face_geometry(Direction::East);
        let (down, _) = cube_face_geometry(Direction::Down);
        push(east);
        // A cross plant's diagonal quad.
        push([
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 1.0],
            [1.0, 0.0, 1.0],
        ]);
        push(down);
        let counts = sort(|i| positions[i as usize], &mut indices);
        assert_eq!(counts, [1, 0, 0, 0, 0, 1]);
        assert_eq!(&indices[..6], &[4, 5, 6, 6, 7, 4]);
        assert_eq!(&indices[6..12], &[8, 9, 10, 10, 11, 8]);
        assert_eq!(&indices[12..], &[0, 1, 2, 2, 3, 0]);
    }

    #[test]
    fn counts_pack_two_to_a_word() {
        let packed = pack([1, 2, 3, 4, 5, 6], [7, 8, 9, 10, 11, 12]);
        assert_eq!(packed[0], 1 | 2 << 16);
        assert_eq!(packed[5], 11 | 12 << 16);
    }
}
