//! Eternal: the `minecraft:special` item renderers upstream Pomme never drew:
//! shulker boxes (`ShulkerBoxSpecialRenderer`), banners
//! (`BannerSpecialRenderer`), the conduit (`ConduitSpecialRenderer`) and copper
//! golem statues (`CopperGolemStatueSpecialRenderer`). Each is vanilla's
//! entity-model geometry baked into an item mesh under the definition's own
//! `transformation`, in the texture its `special` node names, so these items
//! draw in the inventory, the hotbar, in hand and on the ground. Chests,
//! skulls, the shield and the pot are baked in `model.rs`.
//!
//! A banner's `banner_patterns` layers draw as a variant of its mesh
//! (`banner_items`).
//!
//! TODO: a held trident's special model, and a statue's `block_state` pose
//! (the item always stands).

use eternal_models::block_entity_model::{BANNER_FLAG, bake_banner_models};
use eternal_models::block_entity_model_more::bake_conduit_models;
use eternal_models::entity_model::{
    BakedEntityModel, EntityPart, MODEL_REBASE_Y, ModelCube, PartAnim, bake_copper_golem_model,
    bake_model_y_up,
};
use eternal_world::block::entity_kinds::{DYE_COLOR_NAMES, dye_color_tint};
use glam::{Mat3, Mat4, Vec3};
use serde_json::Value;

use crate::model::{
    BakedModel, BakedQuad, DisplayTransform, GuiLight, TextureId, TintIndex, gui_lights,
    lambert_shade, pack_shade, parse_item_transformation, transform_gui_normal,
};
use crate::render_assets::Tint;

/// One textured piece of a special item's model.
pub struct Layer {
    model: BakedEntityModel,
    /// The model's space into the item's: the definition's `transformation`.
    item: Mat4,
    anim: PartAnim,
    /// The parts to draw, or every one.
    parts: Option<Vec<usize>>,
    /// The atlas key.
    texture: String,
    /// The item tint index the layer's quads take, if it is dyed.
    tint_index: Option<u32>,
}

/// An item whose definition draws with a special model of ours.
pub struct SpecialItem {
    pub name: String,
    /// The special node's `base` model, which gives the display transforms.
    pub base: String,
    layers: Vec<Layer>,
    /// The item tint palette (`0xAARRGGBB`) the layers' tint indices read.
    pub tints: Vec<u32>,
}

/// The special model `definition` of item `name` draws, if it is one of
/// ours. A definition with several (the statue's poses) takes its standing
/// one, or else the first.
pub fn special_item(name: &str, definition: &Value) -> Option<SpecialItem> {
    let mut found = Vec::new();
    collect(definition, None, &mut found);
    let standing = |(node, _): &&(&Value, Option<Mat4>)| {
        node.get("model")
            .and_then(|model| model.get("pose"))
            .and_then(Value::as_str)
            .is_none_or(|pose| pose == "standing")
    };
    found
        .iter()
        .filter(standing)
        .chain(found.iter())
        .find_map(|(node, transform)| from_node(name, node, *transform))
}

/// Every `special` node under `node`, with the transformation it inherits.
fn collect<'a>(node: &'a Value, parent: Option<Mat4>, out: &mut Vec<(&'a Value, Option<Mat4>)>) {
    match node {
        Value::Object(map) => {
            let own = map
                .get("transformation")
                .and_then(parse_item_transformation);
            let transform = match (parent, own) {
                (Some(parent), Some(own)) => Some(parent * own),
                (parent, own) => parent.or(own),
            };
            if map.get("type").and_then(Value::as_str).map(strip_minecraft) == Some("special") {
                out.push((node, transform));
                return;
            }
            map.values()
                .for_each(|child| collect(child, transform, out));
        }
        Value::Array(items) => items.iter().for_each(|child| collect(child, parent, out)),
        _ => {}
    }
}

fn from_node(name: &str, node: &Value, transform: Option<Mat4>) -> Option<SpecialItem> {
    let model = node.get("model")?;
    let base = strip_minecraft(node.get("base")?.as_str()?).to_owned();
    let item = transform.unwrap_or(Mat4::IDENTITY);
    let text = |key: &str| model.get(key).and_then(Value::as_str);
    let (layers, tints) = match strip_minecraft(model.get("type")?.as_str()?) {
        "shulker_box" => {
            let openness = model.get("openness").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            let texture = text("texture").unwrap_or("minecraft:shulker");
            let layer = Layer {
                model: shulker_model(openness.clamp(0.0, 1.0)),
                item,
                anim: PartAnim::default(),
                parts: None,
                texture: sprite_key("entity/shulker/", texture),
                tint_index: None,
            };
            (vec![layer], Vec::new())
        }
        "banner" => {
            let color = DYE_COLOR_NAMES
                .iter()
                .position(|&dye| Some(dye) == text("color").map(strip_minecraft))?;
            let [standing, _wall] = bake_banner_models();
            let flag = standing
                .parts
                .iter()
                .position(|part| part.name == BANNER_FLAG)?;
            let rest: Vec<usize> = (0..standing.parts.len()).filter(|&i| i != flag).collect();
            // `BannerFlagModel.setupAnim` at phase 0.
            let mut anim = PartAnim::default();
            anim.rotation.push((
                flag,
                Vec3::new((-0.0125 + 0.01) * std::f32::consts::PI, 0.0, 0.0),
            ));
            let layer = |parts, texture: &str, tint_index| Layer {
                model: standing.clone(),
                item,
                anim: anim.clone(),
                parts: Some(parts),
                texture: texture.to_owned(),
                tint_index,
            };
            // The pole and bar in the banner's own texture, the cloth as
            // `BannerRenderer` draws the base layer: white, in its dye.
            let layers = vec![
                layer(rest, "entity/banner/banner_base", None),
                layer(vec![flag], "entity/banner/base", Some(0)),
            ];
            let [r, g, b, _] = dye_color_tint(color as u8);
            let rgb = [r, g, b].map(|channel| (channel * 255.0).round() as u32);
            (
                layers,
                vec![0xFF00_0000 | rgb[0] << 16 | rgb[1] << 8 | rgb[2]],
            )
        }
        "conduit" => {
            let shell = bake_conduit_models().swap_remove(0);
            let layer = Layer {
                model: shell,
                item,
                anim: PartAnim::default(),
                parts: None,
                texture: "entity/conduit/base".to_owned(),
                tint_index: None,
            };
            (vec![layer], Vec::new())
        }
        "copper_golem_statue" => {
            let texture = text("texture")?;
            // The model is baked for living entities, which flip it
            // (`scale(-1, -1, 1)`, then down 1.501); the statue's
            // transformation is written for the literal model, so undo it.
            let undo = Mat4::from_translation(Vec3::new(0.0, MODEL_REBASE_Y / 16.0, 0.0))
                * Mat4::from_scale(Vec3::new(-1.0, -1.0, 1.0));
            let layer = Layer {
                model: bake_copper_golem_model(),
                item: item * undo,
                anim: PartAnim::default(),
                parts: None,
                texture: texture_key(texture),
                tint_index: None,
            };
            (vec![layer], Vec::new())
        }
        _ => return None,
    };
    Some(SpecialItem {
        name: name.to_owned(),
        base,
        layers,
        tints,
    })
}

/// `ShulkerModel.createShellMesh` in literal space, the lid opened
/// `openness` of the way (`setupAnim`: up by half a block, turned 270
/// degrees).
fn shulker_model(openness: f32) -> BakedEntityModel {
    let part = |name: &str, offset: Vec3, y_rot: f32, origin: Vec3, size: Vec3, uv| EntityPart {
        name: name.into(),
        offset,
        default_rotation: Vec3::new(0.0, y_rot, 0.0),
        cubes: vec![ModelCube {
            origin,
            size,
            tex_offset: uv,
            deformation: 0.0,
            mirror: false,
        }],
        parent: None,
    };
    bake_model_y_up(
        vec![
            part(
                "lid",
                Vec3::new(0.0, 24.0 - openness * 8.0, 0.0),
                (270.0 * openness).to_radians(),
                Vec3::new(-8.0, -16.0, -8.0),
                Vec3::new(16.0, 12.0, 16.0),
                (0, 0),
            ),
            part(
                "base",
                Vec3::new(0.0, 24.0, 0.0),
                0.0,
                Vec3::new(-8.0, -8.0, -8.0),
                Vec3::new(16.0, 8.0, 16.0),
                (0, 28),
            ),
        ],
        64,
        64,
    )
}

fn strip_minecraft(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// A sprite id in a sheet folder as an atlas key: `minecraft:shulker_red` in
/// `entity/shulker/` is `entity/shulker/shulker_red`; another namespace keeps
/// its prefix.
fn sprite_key(folder: &str, id: &str) -> String {
    match id.split_once(':') {
        None | Some(("minecraft", _)) => format!("{folder}{}", strip_minecraft(id)),
        Some((namespace, path)) => format!("{namespace}:{folder}{path}"),
    }
}

/// An atlas key for a texture path such as
/// `minecraft:textures/entity/copper_golem/copper_golem.png`.
fn texture_key(path: &str) -> String {
    let (namespace, path) = path.split_once(':').unwrap_or(("minecraft", path));
    let path = path.strip_prefix("textures/").unwrap_or(path);
    let path = path.strip_suffix(".png").unwrap_or(path);
    if namespace == "minecraft" {
        path.to_owned()
    } else {
        format!("{namespace}:{path}")
    }
}

/// The item mesh of `item`, lit as the GUI lights it from `gui`.
pub fn bake(item: &SpecialItem, gui: DisplayTransform, gui_light: GuiLight) -> BakedModel {
    let (l0, l1) = gui_lights(gui_light);
    let mut quads = Vec::new();
    for layer in &item.layers {
        let transforms = layer.model.compute_part_transforms(&layer.anim);
        let texture = TextureId::intern(&layer.texture);
        for (i, &(start, count)) in layer.model.part_ranges.iter().enumerate() {
            if layer
                .parts
                .as_ref()
                .is_some_and(|parts| !parts.contains(&i))
            {
                continue;
            }
            let to_item = layer.item * transforms[i];
            let normals = Mat3::from_mat4(to_item).inverse().transpose();
            let vertices = &layer.model.vertices[start as usize..(start + count) as usize];
            // Each face is two triangles of the quad's corners 0, 1, 2, 0, 2,
            // 3.
            for face in vertices.as_chunks::<6>().0 {
                let corners = [face[0], face[1], face[2], face[5]];
                let mut positions =
                    corners.map(|v| to_item.transform_point3(Vec3::from(v.position)));
                let mut uvs = corners.map(|v| v.tex_coords.map(|c| f32::from(c) / 65535.0));
                let [nx, ny, nz, _] = face[0].normal;
                let outward = normals * Vec3::new(nx as f32, ny as f32, nz as f32);
                let mut normal = (positions[1] - positions[0]).cross(positions[2] - positions[0]);
                // Item meshes cull back faces, so wind each face outward.
                if normal.dot(outward) < 0.0 {
                    positions.reverse();
                    uvs.reverse();
                    normal = -normal;
                }
                let n_gui = transform_gui_normal(normal.normalize_or_zero().to_array(), gui);
                quads.push(BakedQuad {
                    positions: positions.map(|p| p.to_array()),
                    uvs,
                    texture,
                    cullface: None,
                    tint: Tint::None,
                    tint_index: TintIndex::new(layer.tint_index),
                    shade_light: pack_shade(lambert_shade(n_gui, l0, l1)),
                    shade_face: None,
                    emission: 0,
                    ambient_occlusion: true,
                });
            }
        }
    }
    BakedModel {
        quads,
        is_full_cube: false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn shulker(texture: &str) -> Value {
        json!({"model": {
            "type": "minecraft:special",
            "base": "minecraft:item/red_shulker_box",
            "model": {"type": "minecraft:shulker_box", "texture": texture},
            "transformation": {
                "left_rotation": [1.0, 0.0, 0.0, 0.0],
                "right_rotation": [-0.0, -0.0, -0.0, 1.0],
                "scale": [0.9995, 0.9995, 0.9995],
                "translation": [0.5, 1.4995, 0.5]
            }
        }})
    }

    fn lit(item: &SpecialItem) -> BakedModel {
        bake(item, DisplayTransform::IDENTITY, GuiLight::default())
    }

    fn bounds(model: &BakedModel) -> (Vec3, Vec3) {
        let points = model
            .quads
            .iter()
            .flat_map(|quad| quad.positions.iter().map(|p| Vec3::from(*p)));
        (
            points.clone().fold(Vec3::splat(f32::MAX), Vec3::min),
            points.fold(Vec3::splat(f32::MIN), Vec3::max),
        )
    }

    #[test]
    fn a_dyed_shulker_takes_its_sheet_texture_and_fills_the_block() {
        let item = special_item("red_shulker_box", &shulker("minecraft:shulker_red")).unwrap();
        assert_eq!(item.base, "item/red_shulker_box");
        let model = lit(&item);
        assert_eq!(model.quads.len(), 12);
        assert!(
            model
                .quads
                .iter()
                .all(|quad| quad.texture.name() == "entity/shulker/shulker_red")
        );
        let (min, max) = bounds(&model);
        assert!(
            min.min_element() > -0.001 && max.max_element() < 1.001,
            "{min} {max}"
        );
        // Lid on top of the base: 16 pixels tall, the box upright.
        assert!((max.y - min.y - 0.9995).abs() < 0.01, "{min} {max}");
        assert!(min.y < 0.01);
    }

    #[test]
    fn every_dye_texture_resolves_and_plain_shulker_uses_the_default() {
        for dye in DYE_COLOR_NAMES {
            let id = format!("minecraft:shulker_{dye}");
            let item = special_item("x", &shulker(&id)).unwrap();
            assert_eq!(
                item.layers[0].texture,
                format!("entity/shulker/shulker_{dye}")
            );
        }
        let plain = special_item("shulker_box", &shulker("minecraft:shulker")).unwrap();
        assert_eq!(plain.layers[0].texture, "entity/shulker/shulker");
    }

    #[test]
    fn an_open_shulker_lifts_its_lid() {
        let open = json!({"model": {
            "type": "minecraft:special",
            "base": "minecraft:item/shulker_box",
            "model": {"type": "minecraft:shulker_box", "openness": 1.0}
        }});
        let closed = json!({"model": {
            "type": "minecraft:special",
            "base": "minecraft:item/shulker_box",
            "model": {"type": "minecraft:shulker_box"}
        }});
        let height = |definition| {
            let (min, max) = bounds(&lit(&special_item("s", &definition).unwrap()));
            max.y - min.y
        };
        assert!((height(open) - height(closed) - 0.5).abs() < 0.001);
    }

    #[test]
    fn a_banner_draws_its_pole_and_a_dyed_flag() {
        let banner = json!({"model": {
            "type": "minecraft:special",
            "base": "minecraft:item/template_banner",
            "model": {"type": "minecraft:banner", "color": "red"},
            "transformation": {
                "left_rotation": [0.0, -0.0, 0.0, 1.0],
                "right_rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [0.6666667, -0.6666667, -0.6666667],
                "translation": [0.5, 0.0, 0.5]
            }
        }});
        let item = special_item("red_banner", &banner).unwrap();
        assert_eq!(item.tints, [0xFFB0_2E26]);
        let model = lit(&item);
        let flag: Vec<_> = model
            .quads
            .iter()
            .filter(|q| q.tint_index.get() == Some(0))
            .collect();
        assert_eq!(flag.len(), 6);
        assert!(
            flag.iter()
                .all(|quad| quad.texture.name() == "entity/banner/base")
        );
        assert!(
            model
                .quads
                .iter()
                .any(|quad| quad.texture.name() == "entity/banner/banner_base")
        );
        // The pole stands on the floor and the flag hangs from 44 pixels up.
        let (min, max) = bounds(&model);
        assert!(min.y.abs() < 0.02, "{min} {max}");
        assert!(
            (max.y - 44.0 * 0.6666667 / 16.0).abs() < 0.03,
            "{min} {max}"
        );
    }

    #[test]
    fn a_conduit_is_its_shell_around_the_block_centre() {
        let conduit = json!({"model": {
            "type": "minecraft:special",
            "base": "minecraft:item/conduit",
            "model": {"type": "minecraft:conduit"},
            "transformation": {"translation": [0.5, 0.5, 0.5]}
        }});
        let model = lit(&special_item("conduit", &conduit).unwrap());
        assert_eq!(model.quads.len(), 6);
        let (min, max) = bounds(&model);
        assert!((min - Vec3::splat(0.5 - 3.0 / 16.0)).abs().max_element() < 0.001);
        assert!((max - Vec3::splat(0.5 + 3.0 / 16.0)).abs().max_element() < 0.001);
    }

    #[test]
    fn a_statue_stands_on_the_floor_inside_the_block() {
        let statue = |pose: &str| {
            json!({"model": {
                "type": "minecraft:select",
                "property": "minecraft:block_state",
                "block_state_property": "copper_golem_pose",
                "cases": [{"when": "sitting", "model": {
                    "type": "minecraft:special",
                    "base": "minecraft:item/template_copper_golem_statue",
                    "model": {"type": "minecraft:copper_golem_statue", "pose": "sitting",
                        "texture": "minecraft:textures/entity/copper_golem/copper_golem.png"}
                }}],
                "fallback": {
                    "type": "minecraft:special",
                    "base": "minecraft:item/template_copper_golem_statue",
                    "model": {"type": "minecraft:copper_golem_statue", "pose": pose,
                        "texture": "minecraft:textures/entity/copper_golem/copper_golem_weathered.png"}
                },
                "transformation": {
                    "left_rotation": [0.0, 0.0, 0.0, 1.0],
                    "right_rotation": [0.0, 0.0, 0.0, 1.0],
                    "scale": [1.0, -1.0, -1.0],
                    "translation": [0.5, 1.5, 0.5]
                }
            }})
        };
        let item = special_item("weathered_copper_golem_statue", &statue("standing")).unwrap();
        let model = lit(&item);
        assert!(!model.quads.is_empty());
        assert!(
            model
                .quads
                .iter()
                .all(|quad| quad.texture.name() == "entity/copper_golem/copper_golem_weathered")
        );
        let (min, max) = bounds(&model);
        assert!(min.y.abs() < 0.01 && max.y < 1.6, "{min} {max}");
        assert!(
            min.x > 0.0 && max.x < 1.0 && min.z > 0.0 && max.z < 1.0,
            "{min} {max}"
        );
    }

    #[test]
    fn other_definitions_are_not_ours() {
        let chest = json!({"model": {
            "type": "minecraft:special",
            "base": "minecraft:item/chest",
            "model": {"type": "minecraft:chest", "texture": "minecraft:normal"}
        }});
        let unknown = json!({"model": {
            "type": "minecraft:special",
            "base": "minecraft:item/x",
            "model": {"type": "minecraft:future_thing"}
        }});
        let plain = json!({"model": {"type": "minecraft:model", "model": "minecraft:item/stone"}});
        for definition in [chest, unknown, plain] {
            assert!(special_item("x", &definition).is_none());
        }
    }
}
