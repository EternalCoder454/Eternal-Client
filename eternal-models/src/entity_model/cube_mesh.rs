//! Cube vertex generation for baked models.

#[allow(unused_imports)]
use super::*;

/// The four corner positions of each cube face, ported from vanilla
/// `ModelPart.Cube`: eight shared corners (`t*` on minZ, `l*` on maxZ) with
/// model Y negated for the engine's y-up render space (the entity matrix
/// supplies the X half of vanilla's `scale(-1,-1,1)`). Face order: 0 -Z,
/// 1 +Z, 2 minY (rendered top), 3 maxY (rendered bottom), 4 -X, 5 +X —
/// vanilla NORTH, SOUTH, DOWN, UP, WEST, EAST. `mirror` swaps the minX/maxX
/// corner labels (vanilla's UV-only mirror; `push_face` also reverses the
/// quad).
pub fn cube_face_positions(cube: &ModelCube, y_down: bool) -> [[[f32; 3]; 4]; 6] {
    let inf = cube.deformation;
    let mut x0 = (cube.origin.x - inf) / 16.0;
    let mut x1 = (cube.origin.x + cube.size.x + inf) / 16.0;
    let mut y0 = (cube.origin.y - inf) / 16.0;
    let mut y1 = (cube.origin.y + cube.size.y + inf) / 16.0;
    if y_down {
        y0 = -y0;
        y1 = -y1;
    }
    let z0 = (cube.origin.z - inf) / 16.0;
    let z1 = (cube.origin.z + cube.size.z + inf) / 16.0;
    if cube.mirror {
        std::mem::swap(&mut x0, &mut x1);
    }
    let t0 = [x0, y0, z0];
    let t1 = [x1, y0, z0];
    let t2 = [x1, y1, z0];
    let t3 = [x0, y1, z0];
    let l0 = [x0, y0, z1];
    let l1 = [x1, y0, z1];
    let l2 = [x1, y1, z1];
    let l3 = [x0, y1, z1];
    [
        [t1, t0, t3, t2],
        [l0, l1, l2, l3],
        [l1, l0, t0, t1],
        [t2, t3, l3, l2],
        [t0, l0, l3, t3],
        [l1, t1, t2, l2],
    ]
}

/// Vanilla box-unwrap UV rectangles for [`ModelCube`], in the same face
/// order as [`cube_face_positions`]. The maxY face intentionally reverses V.
pub fn cube_face_uvs(cube: &ModelCube) -> [[f32; 4]; 6] {
    let u = cube.tex_offset.0 as f32;
    let v = cube.tex_offset.1 as f32;
    let w = cube.size.x;
    let h = cube.size.y;
    let d = cube.size.z;
    [
        [u + d, v + d, u + d + w, v + d + h],
        [u + 2.0 * d + w, v + d, u + 2.0 * d + 2.0 * w, v + d + h],
        [u + d, v, u + d + w, v + d],
        [u + d + w, v + d, u + d + 2.0 * w, v],
        [u, v + d, u + d, v + d + h],
        [u + d + w, v + d, u + 2.0 * d + w, v + d + h],
    ]
}

/// The outward normal of [`cube_face_positions`]' face `slot`: its
/// `ModelPart.Polygon` direction, with y negated for `y_down` and x for a
/// mirrored cube, as the positions are.
pub fn cube_face_normal(slot: usize, y_down: bool, mirror: bool) -> [i8; 4] {
    let x = if mirror { -1.0 } else { 1.0 };
    let y = if y_down { -1.0 } else { 1.0 };
    pack_normal(match slot {
        0 => Vec3::NEG_Z,
        1 => Vec3::Z,
        2 => Vec3::new(0.0, -y, 0.0),
        3 => Vec3::new(0.0, y, 0.0),
        4 => Vec3::new(-x, 0.0, 0.0),
        _ => Vec3::new(x, 0.0, 0.0),
    })
}

/// Emit one quad as two triangles with vanilla `ModelPart.Polygon` UV
/// corners: vertex 0 gets `(u1, v0)`, then `(u0, v0)`, `(u0, v1)`,
/// `(u1, v1)` — the `[u0, v0, u1, v1]` rect is used as passed (the box unwrap
/// hands the maxY face a V-reversed rect on purpose). The visible half of
/// vanilla's mirror is the minX/maxX swap in `cube_face_positions`; `mirror`
/// here only reverses the quad to restore vanilla's winding parity.
pub fn push_face(
    positions: &[[f32; 3]; 4],
    [u0, v0, u1, v1]: [f32; 4],
    mirror: bool,
    normal: [i8; 4],
    vertices: &mut Vec<EntityVertex>,
) {
    let mut corners = [
        (positions[0], [u1, v0]),
        (positions[1], [u0, v0]),
        (positions[2], [u0, v1]),
        (positions[3], [u1, v1]),
    ];
    if mirror {
        corners.reverse();
    }
    for &i in &[0usize, 1, 2, 0, 2, 3] {
        let (position, uv) = corners[i];
        vertices.push(EntityVertex {
            position,
            tex_coords: pack_uv(uv[0], uv[1]),
            normal,
        });
    }
}

/// Face-mask bits for the box emitters, by face slot (0 -Z, 1 +Z, 2 minY,
/// 3 maxY, 4 -X, 5 +X); double-chest halves cull their seam face.
pub const FACE_NEG_X: u8 = 1 << 4;
pub const FACE_POS_X: u8 = 1 << 5;
pub const FACE_ALL: u8 = 0x3F;

/// Emits one vanilla `ModelPart.Cube` with the vanilla box unwrap. `y_down`
/// picks the coordinate space: negated Y for entity models, literal y-up for
/// block-entity models (chests).
pub fn generate_cube_vertices(
    cube: &ModelCube,
    tex_w: u32,
    tex_h: u32,
    faces: u8,
    y_down: bool,
    vertices: &mut Vec<EntityVertex>,
) {
    let tw = tex_w as f32;
    let th = tex_h as f32;
    let face_uv = cube_face_uvs(cube);
    let positions = cube_face_positions(cube, y_down);

    // Vanilla samplers REPEAT while pomme's vertex format clamps UVs to the
    // sheet; shift any face rect that lies wholly off-sheet (negative
    // texOffs fins) back into range. A rect still straddling the right seam
    // afterwards is split below; other straddles keep the clamp.
    let wrap = |lo: f32, hi: f32, extent: f32| {
        let shift = -(lo / extent).floor() * extent;
        if shift != 0.0 && hi + shift <= extent {
            (lo + shift, hi + shift)
        } else {
            (lo, hi)
        }
    };

    for (slot, (pos, uv)) in positions.iter().zip(&face_uv).enumerate() {
        if faces & (1 << slot) == 0 {
            continue;
        }
        let normal = cube_face_normal(slot, y_down, cube.mirror);
        let (su, eu) = wrap(uv[0], uv[2], tw);
        // The maxY face's V rect runs reversed; wrap on ordered bounds and
        // restore the orientation.
        let (sv, ev) = if uv[1] <= uv[3] {
            wrap(uv[1], uv[3], th)
        } else {
            let (lo, hi) = wrap(uv[3], uv[1], th);
            (hi, lo)
        };
        if !cube.mirror && su >= 0.0 && su < tw && eu > tw {
            // Still straddles the right sheet seam after the wrap (small
            // tropical fish tail +X, big pufferfish top_back_fin +Z): split at
            // the seam so both halves land in range. U runs from `u0` at
            // corners 1/2 to `u1` at corners 0/3.
            let t = (tw - su) / (eu - su);
            let m10 = mix3(pos[1], pos[0], t);
            let m23 = mix3(pos[2], pos[3], t);
            let quad_a = [m10, pos[1], pos[2], m23];
            let quad_b = [pos[0], m10, m23, pos[3]];
            push_face(
                &quad_a,
                [su / tw, sv / th, 1.0, ev / th],
                false,
                normal,
                vertices,
            );
            push_face(
                &quad_b,
                [0.0, sv / th, (eu - tw) / tw, ev / th],
                false,
                normal,
                vertices,
            );
        } else {
            // Any other straddle would clamp; only zero-area faces may.
            debug_assert!(
                su == eu
                    || sv == ev
                    || (su >= 0.0 && eu <= tw && sv.min(ev) >= 0.0 && sv.max(ev) <= th),
                "cube face UVs ({su},{sv})-({eu},{ev}) straddle the {tw}x{th} sheet"
            );
            push_face(
                pos,
                [su / tw, sv / th, eu / tw, ev / th],
                cube.mirror,
                normal,
                vertices,
            );
        }
    }
}

pub(super) fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
