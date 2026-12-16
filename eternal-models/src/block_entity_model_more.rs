//! Eternal: the block-entity models the client never drew: the bell's body,
//! the book of a lectern and an enchanting table, and the conduit's shell,
//! cage, wind and eye. Each is vanilla's layer definition in the literal
//! y-up space the other block entities use (`ModelConvention::BlockYUp`).
//! Read from 26.4's `BellModel`, `BookModel` and `ConduitRenderer`.

use glam::Vec3;

use super::entity_model::{
    BakedEntityModel, EntityPart, FACE_ALL, ModelCube, bake_model_y_up, generate_cube_vertices,
};

fn cube(origin: [f32; 3], size: [f32; 3], tex_offset: (i32, i32)) -> ModelCube {
    ModelCube {
        origin: Vec3::from(origin),
        size: Vec3::from(size),
        tex_offset,
        deformation: 0.0,
        mirror: false,
    }
}

fn part(
    name: &str,
    offset: [f32; 3],
    rotation: [f32; 3],
    cubes: Vec<ModelCube>,
    parent: Option<usize>,
) -> EntityPart {
    EntityPart {
        name: name.into(),
        offset: Vec3::from(offset),
        default_rotation: Vec3::from(rotation),
        cubes,
        parent,
    }
}

/// `BellModel.createBodyLayer`: `bell_body` and, under it, `bell_base`, on
/// the 32x32 `entity/bell/bell_body` texture. Part 0 is the one that swings.
pub fn bake_bell_model() -> BakedEntityModel {
    bake_model_y_up(
        vec![
            part(
                "bell_body",
                [8.0, 12.0, 8.0],
                [0.0; 3],
                vec![cube([-3.0, -6.0, -3.0], [6.0, 7.0, 6.0], (0, 0))],
                None,
            ),
            part(
                "bell_base",
                [-8.0, -12.0, -8.0],
                [0.0; 3],
                vec![cube([4.0, 4.0, 4.0], [8.0, 2.0, 8.0], (0, 13))],
                Some(0),
            ),
        ],
        32,
        32,
    )
}

/// Part indices of [`bake_book_model`].
pub mod book_part {
    pub const LEFT_LID: usize = 0;
    pub const RIGHT_LID: usize = 1;
    #[allow(dead_code)]
    pub const SEAM: usize = 2;
    pub const LEFT_PAGES: usize = 3;
    pub const RIGHT_PAGES: usize = 4;
    pub const FLIP_PAGE_1: usize = 5;
    pub const FLIP_PAGE_2: usize = 6;
}

/// `BookModel.createBodyLayer`, on the 64x32
/// `entity/enchantment/enchanting_table_book` texture.
pub fn bake_book_model() -> BakedEntityModel {
    use std::f32::consts::FRAC_PI_2;

    bake_model_y_up(
        vec![
            part(
                "left_lid",
                [0.0, 0.0, -1.0],
                [0.0; 3],
                vec![cube([-6.0, -5.0, -0.005], [6.0, 10.0, 0.005], (0, 0))],
                None,
            ),
            part(
                "right_lid",
                [0.0, 0.0, 1.0],
                [0.0; 3],
                vec![cube([0.0, -5.0, -0.005], [6.0, 10.0, 0.005], (16, 0))],
                None,
            ),
            part(
                "seam",
                [0.0; 3],
                [0.0, FRAC_PI_2, 0.0],
                vec![cube([-1.0, -5.0, 0.0], [2.0, 10.0, 0.005], (12, 0))],
                None,
            ),
            part(
                "left_pages",
                [0.0; 3],
                [0.0; 3],
                vec![cube([0.0, -4.0, -0.99], [5.0, 8.0, 1.0], (0, 10))],
                None,
            ),
            part(
                "right_pages",
                [0.0; 3],
                [0.0; 3],
                vec![cube([0.0, -4.0, -0.01], [5.0, 8.0, 1.0], (12, 10))],
                None,
            ),
            part(
                "flip_page1",
                [0.0; 3],
                [0.0; 3],
                vec![cube([0.0, -4.0, 0.0], [5.0, 8.0, 0.005], (24, 10))],
                None,
            ),
            part(
                "flip_page2",
                [0.0; 3],
                [0.0; 3],
                vec![cube([0.0, -4.0, 0.0], [5.0, 8.0, 0.005], (24, 10))],
                None,
            ),
        ],
        64,
        32,
    )
}

/// The conduit's models, in the order the texture list gives them: the shell
/// (`base`), the cage, the wind and the eye.
pub mod conduit_part {
    pub const SHELL: u32 = 0;
    pub const CAGE: u32 = 1;
    pub const WIND: u32 = 2;
    pub const WIND_VERTICAL: u32 = 3;
    pub const OPEN_EYE: u32 = 4;
    pub const CLOSED_EYE: u32 = 5;
}

/// One frame of the conduit's wind textures is this many texels tall; the
/// strips hold [`WIND_FRAMES`] of them.
pub const WIND_FRAME_HEIGHT: u32 = 32;
pub const WIND_FRAMES: u32 = 22;

fn single(name: &str, cube: ModelCube, tex: (u32, u32), faces: u8) -> BakedEntityModel {
    let mut vertices = Vec::new();
    generate_cube_vertices(&cube, tex.0, tex.1, faces, false, &mut vertices);
    let count = vertices.len() as u32;
    BakedEntityModel::new(
        vec![part(name, [0.0; 3], [0.0; 3], Vec::new(), None)],
        vertices,
        vec![(0, count)],
    )
    .with_convention(super::entity_model::ModelConvention::BlockYUp)
}

/// `ConduitRenderer.createShellLayer`, `createCageLayer`, `createWindLayer`
/// (twice: each wind texture is its own model, so each draws with its own
/// strip) and `createEyeLayer` (the open then the closed eye).
pub fn bake_conduit_models() -> Vec<BakedEntityModel> {
    let shell = single(
        "shell",
        cube([-3.0; 3], [6.0; 3], (0, 0)),
        (32, 16),
        FACE_ALL,
    );
    let cage = single(
        "shell",
        cube([-4.0; 3], [8.0; 3], (0, 0)),
        (32, 16),
        FACE_ALL,
    );
    // 64x32 frames on a strip of 22: the model's texture is the whole strip,
    // so a frame is a scroll of `32 / 704` in V.
    let wind = || {
        single(
            "wind",
            cube([-8.0; 3], [16.0; 3], (0, 0)),
            (64, WIND_FRAME_HEIGHT * WIND_FRAMES),
            FACE_ALL,
        )
    };
    // A zero-depth box inflated by 0.01: its north and south quads, of which
    // the one facing the camera draws.
    let eye = || {
        single(
            "eye",
            ModelCube {
                deformation: 0.01,
                ..cube([-4.0, -4.0, 0.0], [8.0, 8.0, 0.0], (0, 0))
            },
            (16, 16),
            3,
        )
    };
    vec![shell, cage, wind(), wind(), eye(), eye()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bell_is_a_body_with_its_base_beneath() {
        let bell = bake_bell_model();
        assert_eq!(bell.parts[1].parent, Some(0));
        assert_eq!(bell.part_ranges.len(), 2);
        assert!(bell.part_ranges.iter().all(|&(_, count)| count == 36));
    }

    #[test]
    fn the_book_has_the_seven_parts_the_animation_names() {
        let book = bake_book_model();
        let names: Vec<_> = book.parts.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "left_lid",
                "right_lid",
                "seam",
                "left_pages",
                "right_pages",
                "flip_page1",
                "flip_page2"
            ]
        );
        assert_eq!(names[book_part::FLIP_PAGE_2], "flip_page2");
    }

    #[test]
    fn the_conduit_has_a_model_for_each_texture() {
        assert_eq!(bake_conduit_models().len(), 6);
    }
}
