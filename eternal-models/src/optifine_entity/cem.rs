//! OptiFine's custom entity models (`optifine/cem/<entity>.jem`, with
//! `.jpm` part files), as the Entity Model Features mod reads them: each
//! model entry replaces (or, with `attach`, adds to) the vanilla part it
//! names, so vanilla's animation keeps posing every part that keeps its
//! name. The `animations` expressions run in [`super::anim`].
//!
//! Coordinates: after `invertAxis`, a top-level entry's `translate` is the
//! negated pivot measured from the model's feet (y = 24 in vanilla's y-down
//! pixels), and its boxes are measured from the model origin too. Submodels
//! differ, as Fresh Animations' files show: a direct submodel's inverted
//! `translate` is added to the model origin (feet), a deeper one's to its
//! parent's pivot, and its boxes sit on its own pivot. Every part is attached
//! to its parent at the difference of the pivots, so it still moves and turns
//! with the parent. Each part's own `invertAxis` applies to its own
//! `translate` and boxes only. A part keeps its place when the jem moves its
//! parent. Our humanoids draw the hat inside `head`; a jem that names
//! `headwear` gets it split off as its own `hat` part.

use glam::Vec3;
use serde_json::Value;

use crate::entity_model::{
    BakedEntityModel, EntityPart, EntityVertex, ModelConvention, ModelCube, cube_face_normal,
    cube_face_positions, cube_face_uvs, push_face,
};

#[derive(Debug, Clone, PartialEq)]
pub struct JemModel {
    /// The `texture` as written, resolved by the caller.
    pub texture: Option<String>,
    pub texture_size: Option<[f32; 2]>,
    pub parts: Vec<JemPart>,
    /// The `animations` of each entry (and of the file), in file order.
    pub animations: Vec<super::anim::RawAnimations>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JemPart {
    /// The vanilla part it replaces or attaches to.
    pub part: String,
    pub attach: bool,
    pub node: Node,
}

/// One `ModelPart`'s worth: pose, boxes and children, axes already inverted.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub id: Option<String>,
    pub translate: Vec3,
    /// Radians.
    pub rotate: Vec3,
    pub mirror_u: bool,
    pub scale: f32,
    pub texture_size: Option<[f32; 2]>,
    pub boxes: Vec<JemBox>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JemBox {
    pub min: Vec3,
    pub size: Vec3,
    pub add: Vec3,
    pub uv: BoxUv,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoxUv {
    /// Vanilla's box unwrap from `textureOffset`.
    Offset([i32; 2]),
    /// `[u1, v1, u2, v2]` per face, in [`cube_face_positions`]' order
    /// (north, south, down, up, west, east); `None` draws no face.
    Faces([Option<[f32; 4]>; 6]),
}

fn floats<const N: usize>(v: Option<&Value>) -> Option<[f32; N]> {
    let arr = v?.as_array()?;
    if arr.len() < N {
        return None;
    }
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(arr) {
        *o = x.as_f64()? as f32;
    }
    Some(out)
}

/// Parses a `.jem`; `load_jpm` reads a part's `model` file by the name
/// written.
pub fn parse_jem(
    text: &str,
    load_jpm: &dyn Fn(&str) -> Option<String>,
) -> Result<JemModel, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let models = root
        .get("models")
        .and_then(Value::as_array)
        .ok_or("no models")?;
    let mut parts = Vec::new();
    // Animations in part files run first, in the order of the entries.
    let mut animations = Vec::new();
    for m in models {
        let Some(part) = m.get("part").and_then(Value::as_str) else {
            continue;
        };
        // A `.jpm` holds the part's model; keys beside `model` add to it.
        let mut node_json = m.clone();
        if let Some(file) = m.get("model").and_then(Value::as_str) {
            let missing = || {
                let message = format!("CEM: missing part model {file}");
                if super::first_warning(&message) {
                    tracing::warn!("{message}");
                }
            };
            let Some(jpm_text) = load_jpm(file) else {
                missing();
                continue;
            };
            let Some(jpm) = serde_json::from_str::<Value>(&jpm_text).ok() else {
                missing();
                continue;
            };
            // Eternal: read from the text, not from `jpm`: a `Value` object
            // sorts its keys, and the steps must run in the file's order (a
            // Fresh Animations `body.ty = head.ty + ..` reads what `head.ty`
            // wrote just before).
            for mut block in super::anim::read_animations(&jpm_text) {
                block.id = m.get("id").and_then(Value::as_str).map(str::to_owned);
                block.part = Some(part.to_owned());
                animations.push(block);
            }
            if let (Value::Object(base), Value::Object(own)) = (&mut node_json, jpm) {
                for (k, v) in own {
                    base.entry(k).or_insert(v);
                }
            }
        }
        parts.push(JemPart {
            part: part.to_owned(),
            attach: m.get("attach").and_then(Value::as_bool).unwrap_or(false),
            node: parse_node(&node_json, 0),
        });
    }
    animations.extend(super::anim::read_animations(text));
    Ok(JemModel {
        animations,
        texture: root
            .get("texture")
            .and_then(Value::as_str)
            .map(str::to_owned),
        texture_size: floats::<2>(root.get("textureSize")),
        parts,
    })
}

fn parse_node(v: &Value, depth: u32) -> Node {
    let invert = v
        .get("invertAxis")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    let inv = [
        invert.contains('x'),
        invert.contains('y'),
        invert.contains('z'),
    ];
    let sign = |i: usize| if inv[i] { -1.0 } else { 1.0 };
    let t = floats::<3>(v.get("translate")).unwrap_or_default();
    let r = floats::<3>(v.get("rotate")).unwrap_or_default();
    let translate = Vec3::new(t[0] * sign(0), t[1] * sign(1), t[2] * sign(2));
    let rotate = Vec3::new(
        r[0].to_radians() * sign(0),
        r[1].to_radians() * sign(1),
        r[2].to_radians() * sign(2),
    );
    let boxes = v
        .get("boxes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|b| parse_box(b, inv))
        .collect();
    let mut children = Vec::new();
    if depth < 32 {
        if let Some(sub) = v.get("submodel") {
            children.push(parse_node(sub, depth + 1));
        }
        for sub in v
            .get("submodels")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            children.push(parse_node(sub, depth + 1));
        }
    }
    Node {
        id: v.get("id").and_then(Value::as_str).map(str::to_owned),
        translate,
        rotate,
        mirror_u: v
            .get("mirrorTexture")
            .and_then(Value::as_str)
            .is_some_and(|m| m.contains('u')),
        scale: v.get("scale").and_then(Value::as_f64).unwrap_or(1.0) as f32,
        texture_size: floats::<2>(v.get("textureSize")),
        boxes,
        children,
    }
}

fn parse_box(b: &Value, inv: [bool; 3]) -> Option<JemBox> {
    let c = floats::<6>(b.get("coordinates"))?;
    let size = Vec3::new(c[3], c[4], c[5]);
    let mut min = Vec3::new(c[0], c[1], c[2]);
    for i in 0..3 {
        if inv[i] {
            min[i] = -min[i] - size[i];
        }
    }
    let add = match floats::<3>(b.get("sizesAdd")) {
        Some(a) => Vec3::from(a),
        None => Vec3::splat(b.get("sizeAdd").and_then(Value::as_f64).unwrap_or(0.0) as f32),
    };
    let uv = if let Some([u, v]) = floats::<2>(b.get("textureOffset")) {
        BoxUv::Offset([u as i32, v as i32])
    } else {
        let face = |names: &[&str]| names.iter().find_map(|n| floats::<4>(b.get(*n)));
        BoxUv::Faces([
            face(&["uvNorth", "uvFront"]),
            face(&["uvSouth", "uvBack"]),
            face(&["uvDown", "uvBottom"]),
            face(&["uvUp", "uvTop"]),
            face(&["uvWest", "uvLeft"]),
            face(&["uvEast", "uvRight"]),
        ])
    };
    Some(JemBox { min, size, add, uv })
}

/// OptiFine's names for parts vanilla names otherwise.
fn alias(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "headwear" => &["hat"],
        "headwear2" => &["hat_rim"],
        "bodywear" => &["jacket"],
        "bill" => &["beak"],
        "chin" => &["red_thing"],
        "mane" => &["upper_body"],
        "neck" => &["body0", "head_parts"],
        "mouth" => &["upper_mouth"],
        "tail" => &["tail1"],
        "front_right_leg" => &["right_front_leg"],
        "front_left_leg" => &["left_front_leg"],
        "back_right_leg" => &["right_hind_leg"],
        "back_left_leg" => &["left_hind_leg"],
        "chest_right" => &["right_chest"],
        "chest_left" => &["left_chest"],
        "middle_left_leg" => &["left_mid_leg"],
        "middle_right_leg" => &["right_mid_leg"],
        "leg1" => &["right_hind_leg"],
        "leg2" => &["left_hind_leg"],
        "leg3" => &["right_front_leg"],
        "leg4" => &["left_front_leg"],
        "tentacle1" => &["tentacle0"],
        "tentacle2" => &["tentacle1"],
        "tentacle3" => &["tentacle2"],
        "tentacle4" => &["tentacle3"],
        "tentacle5" => &["tentacle4"],
        "tentacle6" => &["tentacle5"],
        "tentacle7" => &["tentacle6"],
        "tentacle8" => &["tentacle7"],
        _ => return None,
    })
}

/// The vanilla part an entry names, by its own name or OptiFine's.
pub fn resolve_part(parts: &[EntityPart], name: &str) -> Option<usize> {
    let find = |n: &str| parts.iter().position(|p| p.name == n);
    if let Some(i) = super::part_names::by_mob(parts, name) {
        return Some(i);
    }
    find(name).or_else(|| alias(name)?.iter().find_map(|a| find(a)))
}

/// Eternal: whether part `i` hangs, at any depth, from part `root`.
fn is_under(parts: &[EntityPart], mut i: usize, root: usize) -> bool {
    while let Some(p) = parts[i].parent {
        if p == root {
            return true;
        }
        i = p;
    }
    false
}

/// A part's rest pivot measured from the model's origin, through its
/// parents (their rotations ignored).
fn absolute_pivot(parts: &[EntityPart], mut i: usize) -> Vec3 {
    let mut p = Vec3::ZERO;
    loop {
        p += parts[i].offset;
        match parts[i].parent {
            Some(parent) => i = parent,
            None => return p,
        }
    }
}

/// Our humanoid models draw the hat layer inside `head`. OptiFine exposes it
/// as its own `headwear` part (Fresh Animations puts the whole head in it and
/// empties `head`), so give it a part: the head's second cube, as a child.
fn split_hat(vanilla: &BakedEntityModel) -> Option<BakedEntityModel> {
    if vanilla.parts.iter().any(|p| p.name == "hat") {
        return None;
    }
    let head = vanilla.parts.iter().position(|p| p.name == "head")?;
    let (start, count) = vanilla.part_ranges[head];
    let cubes = &vanilla.parts[head].cubes;
    if cubes.len() != 2 || count % 2 != 0 || cubes[1].deformation <= 0.0 {
        // Eternal: a head with no hat drawn (a piglin's) still has vanilla's
        // empty one, where Fresh Animations builds the piglin's head.
        let mut m = vanilla.clone();
        m.parts.push(EntityPart {
            name: "hat".into(),
            offset: Vec3::ZERO,
            default_rotation: Vec3::ZERO,
            cubes: Vec::new(),
            parent: Some(head),
        });
        m.part_ranges.push((0, 0));
        m.part_scales.push(1.0);
        return Some(m);
    }
    let half = count / 2;
    let mut m = vanilla.clone();
    m.parts[head].cubes.truncate(1);
    m.part_ranges[head] = (start, half);
    m.parts.push(EntityPart {
        name: "hat".into(),
        offset: Vec3::ZERO,
        default_rotation: Vec3::ZERO,
        cubes: vec![cubes[1]],
        parent: Some(head),
    });
    m.part_ranges.push((start + half, half));
    m.part_scales.push(1.0);
    Some(m)
}

/// `vanilla` with `jem` applied: vanilla's parts keep their places in the
/// list (so its animation finds them), new ones follow. `None` when the model
/// isn't one a jem can change or no entry names one of its parts.
pub fn apply(jem: &JemModel, vanilla: &BakedEntityModel) -> Option<BakedEntityModel> {
    if vanilla.convention != ModelConvention::EntityYDown {
        return None;
    }
    let split;
    let vanilla = if jem.parts.iter().any(|p| p.part == "headwear") {
        match split_hat(vanilla) {
            Some(m) => {
                split = m;
                &split
            }
            None => vanilla,
        }
    } else {
        vanilla
    };
    let n = vanilla.parts.len();
    let mut parts = vanilla.parts.clone();
    let mut scales = vanilla.part_scales.clone();
    let mut keep = vec![true; n];
    let mut custom: Vec<Vec<EntityVertex>> = vec![Vec::new(); n];
    let tex = jem.texture_size.unwrap_or([64.0, 32.0]);
    let mut applied = false;
    // Where each part ends up, from the model's origin: replaced ones where
    // their entry puts them, the rest where vanilla has them. Offsets are
    // settled from these at the end, so a part keeps its place whichever of
    // it and its parent the jem moves.
    let mut place: Vec<Vec3> = (0..n).map(|i| absolute_pivot(&vanilla.parts, i)).collect();
    // Eternal: a vanilla `root` that scales the model about the feet (a cave
    // spider's, a donkey's) sits off the origin, and its parts are placed in
    // its own space, as an entry's pivot is: measure places from it, so the
    // pack's parts don't sink by its offset.
    let scaled_root = (0..n)
        .find(|&i| vanilla.parts[i].name == "root" && vanilla.parts[i].parent.is_none())
        .map(|r| (r, place[r]));
    if let Some((r, base)) = scaled_root {
        for (i, p) in place.iter_mut().enumerate() {
            if i == r || is_under(&vanilla.parts, i, r) {
                *p -= base;
            }
        }
    }
    let mut attached: Vec<(usize, usize, Vec3)> = Vec::new();
    // Eternal: parts replaced by an entry with nothing in it.
    let mut emptied: Vec<usize> = Vec::new();

    for jp in &jem.parts {
        let Some(target) = resolve_part(&parts[..n], &jp.part) else {
            // Eternal: an entry with a model in it is a lost part of the mob.
            if jp.node.boxes.is_empty() && jp.node.children.is_empty() {
                tracing::debug!("CEM: no part {} to replace", jp.part);
            } else {
                let message = format!("CEM: no vanilla part {} for its model", jp.part);
                if super::first_warning(&message) {
                    tracing::warn!("{message}");
                }
            }
            // A part holding only animation state (Fresh Animations' `root`):
            // keep it so expressions can read and write it.
            if let (Some(id), true) = (
                &jp.node.id,
                jp.node.boxes.is_empty() && jp.node.children.is_empty(),
            ) {
                parts.push(EntityPart {
                    name: id.clone(),
                    offset: child_pivot(jp.node.translate),
                    default_rotation: jp.node.rotate,
                    cubes: Vec::new(),
                    parent: None,
                });
                scales.push(1.0);
                custom.push(Vec::new());
            }
            continue;
        };
        applied = true;
        let node = &jp.node;
        let tex = node.texture_size.unwrap_or(tex);
        let t = node.translate;
        // The entry's pivot, from the feet up, as vanilla's y-down pixels.
        let pivot = child_pivot(t);
        // Its boxes, relative to that pivot.
        let shift = t;
        let host = if jp.attach {
            // A new part under the vanilla one, which keeps its own.
            attached.push((parts.len(), target, pivot));
            parts.push(EntityPart {
                name: node
                    .id
                    .clone()
                    .unwrap_or_else(|| format!("{}_cem", jp.part)),
                offset: Vec3::ZERO,
                default_rotation: node.rotate,
                cubes: Vec::new(),
                parent: Some(target),
            });
            scales.push(node.scale);
            custom.push(Vec::new());
            parts.len() - 1
        } else {
            keep[target] = false;
            if node.boxes.is_empty() && node.children.is_empty() {
                emptied.push(target);
            }
            // Eternal: an empty entry only stands for the vanilla part, to
            // hide it or to hold animation state, so the part keeps
            // vanilla's pivot. A horse's `root` stays at the origin (where a
            // pack's own `root` sits, `root::adopt_into_root`) instead of
            // dropping the horse 24 pixels into the ground, and Fresh
            // Animations, which reads `neck.ty` above vanilla's 4 as
            // grazing, keeps the head up.
            let bare = node.boxes.is_empty() && node.children.is_empty();
            let part = &mut parts[target];
            part.cubes.clear();
            part.default_rotation = node.rotate;
            if !bare {
                place[target] = pivot;
            }
            scales[target] = node.scale;
            target
        };
        emit_boxes(node, shift, tex, &mut custom[host]);
        for child in &node.children {
            add_child(
                child,
                host,
                pivot,
                Vec3::new(0.0, 24.0, 0.0),
                tex,
                &mut parts,
                &mut scales,
                &mut custom,
            );
        }
    }
    if !applied {
        return None;
    }
    // Eternal: an empty entry hides the whole part, the vanilla parts under
    // it the jem doesn't name too: Fresh Animations' witch empties
    // `headwear` to hide vanilla's hat, tiers and all, and builds its own.
    for i in 0..n {
        let mut up = vanilla.parts[i].parent;
        while let Some(p) = up {
            if emptied.contains(&p) && keep[i] {
                keep[i] = false;
                break;
            }
            up = vanilla.parts[p].parent;
        }
    }
    for i in 0..n {
        parts[i].offset = match parts[i].parent {
            Some(parent) => place[i] - place[parent],
            None => place[i],
        };
    }
    for (i, target, pivot) in attached {
        parts[i].offset = pivot - place[target];
    }
    if let Some((r, base)) = scaled_root {
        parts[r].offset += base;
    }
    // Eternal: a Fresh Animations `root` moves the whole model.
    super::root::adopt_into_root(&mut parts, n);

    let mut vertices = Vec::new();
    let mut ranges = Vec::with_capacity(parts.len());
    for (i, extra) in custom.iter().enumerate() {
        let start = vertices.len() as u32;
        if i < n && keep[i] {
            let (s, c) = vanilla.part_ranges[i];
            vertices.extend_from_slice(&vanilla.vertices[s as usize..(s + c) as usize]);
        }
        vertices.extend_from_slice(extra);
        ranges.push((start, vertices.len() as u32 - start));
    }
    let mut model = BakedEntityModel::new(parts, vertices, ranges);
    model.part_scales = scales;
    Some(model)
}

/// Adds `node` under part `parent`, whose pivot is `parent_pivot`. Its own
/// pivot is its inverted `translate` from `base`: the model origin (feet, 24)
/// for a part's direct submodels, the parent's pivot for deeper ones.
#[allow(clippy::too_many_arguments)]
fn add_child(
    node: &Node,
    parent: usize,
    parent_pivot: Vec3,
    base: Vec3,
    tex: [f32; 2],
    parts: &mut Vec<EntityPart>,
    scales: &mut Vec<f32>,
    custom: &mut Vec<Vec<EntityVertex>>,
) {
    let tex = node.texture_size.unwrap_or(tex);
    let t = node.translate;
    let pivot = base + t;
    parts.push(EntityPart {
        name: node
            .id
            .clone()
            .unwrap_or_else(|| format!("cem_{}", parts.len())),
        offset: pivot - parent_pivot,
        default_rotation: node.rotate,
        cubes: Vec::new(),
        parent: Some(parent),
    });
    scales.push(node.scale);
    let mut verts = Vec::new();
    emit_boxes(node, Vec3::ZERO, tex, &mut verts);
    custom.push(verts);
    let me = parts.len() - 1;
    for child in &node.children {
        add_child(child, me, pivot, pivot, tex, parts, scales, custom);
    }
}

/// A part's pivot in vanilla's y-down pixels from its inverted `translate`.
fn child_pivot(t: Vec3) -> Vec3 {
    Vec3::new(-t.x, 24.0 - t.y, -t.z)
}

/// The node's boxes, moved by `shift`, as vanilla `ModelPart.Cube`s are
/// drawn (y-down; `mirror_u` swaps the x faces' sides of the texture).
fn emit_boxes(node: &Node, shift: Vec3, [tw, th]: [f32; 2], out: &mut Vec<EntityVertex>) {
    for b in &node.boxes {
        let origin = b.min + shift;
        let mirror = node.mirror_u;
        let shape = ModelCube {
            origin: origin - b.add,
            size: b.size + 2.0 * b.add,
            tex_offset: (0, 0),
            deformation: 0.0,
            mirror,
        };
        let positions = cube_face_positions(&shape, true);
        let uvs: [Option<[f32; 4]>; 6] = match b.uv {
            BoxUv::Offset([u, v]) => cube_face_uvs(&ModelCube {
                origin,
                size: b.size,
                tex_offset: (u, v),
                deformation: 0.0,
                mirror,
            })
            .map(Some),
            BoxUv::Faces(faces) => faces,
        };
        for (slot, (pos, uv)) in positions.iter().zip(uvs).enumerate() {
            let Some([u0, v0, u1, v1]) = uv else {
                continue;
            };
            push_face(
                pos,
                [u0 / tw, v0 / th, u1 / tw, v1 / th],
                mirror,
                cube_face_normal(slot, true, mirror),
                out,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity_model::bake_pig_model;

    const PIG: &str = r#"{
        "texture": "textures/entity/pig/fancy_pig.png",
        "textureSize": [64, 32],
        "models": [
            {"part": "head", "id": "head", "invertAxis": "xy", "translate": [0, -12, 6],
             "boxes": [{"textureOffset": [0, 0], "coordinates": [-4, 8, -14, 8, 8, 8]}],
             "submodels": [{"id": "horn", "invertAxis": "xy", "translate": [0, 14, -6], "rotate": [0, 0, 45],
                 "boxes": [{"uvNorth": [0, 0, 1, 1], "uvUp": [1, 1, 2, 2],
                            "coordinates": [0, 0, 0, 1, 1, 1], "sizeAdd": 0.5}]}]},
            {"part": "leg1", "model": "leg.jpm"},
            {"part": "body", "attach": true, "translate": [0, -13, -2],
             "boxes": [{"textureOffset": [28, 8], "coordinates": [-1, 0, 0, 2, 2, 2]}]},
            {"part": "nonexistent", "boxes": []}
        ]
    }"#;

    const LEG: &str = r#"{"invertAxis": "xy", "translate": [-3, -6, -7],
        "boxes": [{"textureOffset": [0, 16], "coordinates": [1, 0, 5, 4, 6, 4]}]}"#;

    fn jem() -> JemModel {
        parse_jem(PIG, &|name| (name == "leg.jpm").then(|| LEG.to_owned())).unwrap()
    }

    #[test]
    fn parses_parts_boxes_jpm_and_inverted_axes() {
        let j = jem();
        assert_eq!(
            j.texture.as_deref(),
            Some("textures/entity/pig/fancy_pig.png")
        );
        assert_eq!(j.texture_size, Some([64.0, 32.0]));
        assert_eq!(j.parts.len(), 4);
        let head = &j.parts[0];
        assert_eq!(head.part, "head");
        assert!(!head.attach);
        assert_eq!(head.node.translate, Vec3::new(0.0, 12.0, 6.0));
        assert_eq!(head.node.boxes[0].min, Vec3::new(-4.0, -16.0, -14.0));
        let horn = &head.node.children[0];
        assert!((horn.rotate.z - 45f32.to_radians()).abs() < 1e-6);
        assert_eq!(horn.boxes[0].add, Vec3::splat(0.5));
        match &horn.boxes[0].uv {
            BoxUv::Faces(f) => {
                assert_eq!(f[0], Some([0.0, 0.0, 1.0, 1.0]));
                assert_eq!(f[3], Some([1.0, 1.0, 2.0, 2.0]));
                assert_eq!(f[1], None);
            }
            uv => panic!("{uv:?}"),
        }
        assert_eq!(j.parts[1].node.translate, Vec3::new(3.0, 6.0, -7.0));
        assert!(j.parts[2].attach);
    }

    #[test]
    fn a_template_part_lands_where_vanilla_has_it() {
        let vanilla = bake_pig_model();
        let model = apply(&jem(), &vanilla).unwrap();
        // Vanilla's parts keep their slots, so its animation still finds them.
        for (i, p) in vanilla.parts.iter().enumerate() {
            assert_eq!(model.parts[i].name, p.name);
        }
        let head = resolve_part(&model.parts, "head").unwrap();
        let v_head = resolve_part(&vanilla.parts, "head").unwrap();
        // The template head is vanilla's: same pivot, same vertices.
        assert_eq!(model.parts[head].offset, vanilla.parts[v_head].offset);
        let (s, c) = model.part_ranges[head];
        let (vs, vc) = vanilla.part_ranges[v_head];
        // Vanilla's head also has its snout; the template only the skull.
        assert_eq!(c, 36);
        let ours: Vec<[f32; 3]> = model.vertices[s as usize..(s + c) as usize]
            .iter()
            .map(|v| v.position)
            .collect();
        let theirs: Vec<[f32; 3]> = vanilla.vertices[vs as usize..(vs + vc) as usize]
            .iter()
            .map(|v| v.position)
            .take(36)
            .collect();
        assert_eq!(ours, theirs);
        // leg1 is vanilla's right hind leg, from the .jpm.
        let leg = resolve_part(&model.parts, "leg1").unwrap();
        assert_eq!(model.parts[leg].name, "right_hind_leg");
        assert_eq!(model.parts[leg].offset, vanilla.parts[leg].offset);
    }

    #[test]
    fn submodels_and_attachments_follow_their_parents() {
        let vanilla = bake_pig_model();
        let model = apply(&jem(), &vanilla).unwrap();
        let n = vanilla.parts.len();
        assert_eq!(model.parts.len(), n + 2);
        let head = resolve_part(&model.parts, "head").unwrap();
        let horn = model.parts.iter().position(|p| p.name == "horn").unwrap();
        assert_eq!(model.parts[horn].parent, Some(head));
        // Two faces of a 2x2x2 (1 + 0.5 each side) box.
        assert_eq!(model.part_ranges[horn].1, 12);
        // The attached box sits under the kept body.
        let body = resolve_part(&model.parts, "body").unwrap();
        let extra = model
            .parts
            .iter()
            .position(|p| p.parent == Some(body))
            .unwrap();
        assert!(extra >= n);
        assert_eq!(
            model.part_ranges[body].1, vanilla.part_ranges[body].1,
            "attach keeps vanilla's body"
        );
        assert_eq!(model.part_ranges[extra].1, 36);
    }

    /// A part's direct submodels put their inverted `translate` from the
    /// model origin (feet, 24 in vanilla's y-down pixels), deeper ones from
    /// their parent's pivot, and their boxes sit on that pivot without the
    /// part's own shift.
    #[test]
    fn submodel_translate_follows_the_fresh_animations_convention() {
        let vanilla = bake_pig_model();
        let model = apply(&jem(), &vanilla).unwrap();
        let head = resolve_part(&model.parts, "head").unwrap();
        let horn = model.parts.iter().position(|p| p.name == "horn").unwrap();
        // The head's pivot is (0, 12, -6); the horn's is (0, 24 - 14, -6).
        assert_eq!(model.parts[head].offset, Vec3::new(0.0, 12.0, -6.0));
        assert_eq!(model.parts[horn].offset, Vec3::new(0.0, -2.0, 0.0));
        // Its box is 1 + 2 * 0.5 tall, at the pivot.
        let (s, c) = model.part_ranges[horn];
        assert_eq!(c, 12);
        let ys: Vec<f32> = model.vertices[s as usize..(s + c) as usize]
            .iter()
            .map(|v| v.position[1])
            .collect();
        let (lo, hi) = ys
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), &y| (l.min(y), h.max(y)));
        assert!((hi - lo - 2.0 / 16.0).abs() < 1e-5, "{lo} {hi}");
        assert!((lo + 0.5 / 16.0).abs() < 1e-5, "{lo}");
        // A grandchild is relative to its parent, whatever the head does.
        let nested = parse_jem(
            r#"{"models": [{"part": "head", "invertAxis": "xy", "translate": [0, -12, 6],
                "submodels": [{"id": "a", "invertAxis": "xy", "translate": [0, 14, -6],
                  "submodels": [{"id": "b", "invertAxis": "xy", "translate": [-3, -2, -4]}]}]}]}"#,
            &|_| None,
        )
        .unwrap();
        let m = apply(&nested, &vanilla).unwrap();
        let a = m.parts.iter().position(|p| p.name == "a").unwrap();
        let b = m.parts.iter().position(|p| p.name == "b").unwrap();
        assert_eq!(m.parts[a].offset, Vec3::new(0.0, -2.0, 0.0));
        assert_eq!(m.parts[b].offset, Vec3::new(3.0, 2.0, -4.0));
    }

    /// Moving a part's pivot doesn't move vanilla parts under it (or the
    /// parts of it the jem replaces): they keep their place.
    #[test]
    fn children_of_a_moved_part_keep_their_place() {
        let vanilla = bake_pig_model();
        // Replace the body with a box at the origin: the legs stay put.
        let moved = parse_jem(
            r#"{"models": [{"part": "body", "invertAxis": "xy", "translate": [0, 0, 0],
                "boxes": [{"coordinates": [-1, 0, -1, 2, 2, 2], "textureOffset": [0, 0]}]}]}"#,
            &|_| None,
        )
        .unwrap();
        let m = apply(&moved, &vanilla).unwrap();
        let abs = |m: &BakedEntityModel, mut i: usize| {
            let mut p = Vec3::ZERO;
            loop {
                p += m.parts[i].offset;
                match m.parts[i].parent {
                    Some(q) => i = q,
                    None => return p,
                }
            }
        };
        for i in 0..vanilla.parts.len() {
            if m.parts[i].name == "body" {
                assert_eq!(abs(&m, i), Vec3::new(0.0, 24.0, 0.0));
            } else {
                assert_eq!(abs(&m, i), abs(&vanilla, i), "{}", m.parts[i].name);
            }
        }
    }

    /// Eternal: an empty entry keeps vanilla's pivot: Fresh Animations
    /// empties the horse's `root` and `neck` and reads `neck.ty` as vanilla
    /// sets it.
    #[test]
    fn an_empty_entry_keeps_the_vanilla_pivot() {
        let vanilla = crate::entity_model::bake_donkey_model(1.0, false);
        let jem = parse_jem(
            r#"{"models": [
                {"part": "root", "id": "root", "invertAxis": "xy", "translate": [0, 0, 0]},
                {"part": "neck", "id": "neck", "invertAxis": "xy", "translate": [0, 0, 0]}]}"#,
            &|_| None,
        )
        .unwrap();
        let m = apply(&jem, &vanilla).unwrap();
        for name in ["root", "head_parts", "body"] {
            let i = m.parts.iter().position(|p| p.name == name).unwrap();
            assert_eq!(m.parts[i].offset, vanilla.parts[i].offset, "{name}");
        }
    }

    /// Fresh Animations puts the whole head in `headwear` and empties `head`:
    /// a humanoid whose hat is drawn inside `head` needs it as its own part.
    #[test]
    fn headwear_splits_off_a_humanoids_hat() {
        use crate::entity_model::bake_zombie_model;
        let vanilla = bake_zombie_model();
        assert!(vanilla.parts.iter().all(|p| p.name != "hat"));
        let j = parse_jem(
            r#"{"models": [{"part": "head", "invertAxis": "xy", "translate": [0, 0, 0]},
                {"part": "headwear", "invertAxis": "xy", "translate": [0, -24, 0],
                 "boxes": [{"textureOffset": [0, 0], "coordinates": [-4, 24, -4, 8, 8, 8]}]}]}"#,
            &|_| None,
        )
        .unwrap();
        let m = apply(&j, &vanilla).unwrap();
        let hat = m.parts.iter().position(|p| p.name == "hat").unwrap();
        let head = resolve_part(&m.parts, "head").unwrap();
        assert_eq!(m.parts[hat].parent, Some(head));
        // The jem's box replaced the hat layer; the empty head dropped its own.
        assert_eq!(m.part_ranges[hat].1, 36);
        assert_eq!(m.part_ranges[head].1, 0);
    }

    /// Animations in a `.jpm` come with the entry that names it, before the
    /// file's own; a part holding only animation state is kept.
    #[test]
    fn part_files_bring_their_animations_and_state_parts() {
        let j = parse_jem(
            r#"{"models": [{"part": "root", "id": "root", "model": "r.jpm"},
                {"part": "head", "id": "head"}],
                "animations": [{"var.b": "1"}]}"#,
            &|_| Some(r#"{"animations": [{"root.ry": "0.5"}]}"#.to_owned()),
        )
        .unwrap();
        assert_eq!(j.animations.len(), 2);
        assert_eq!(j.animations[0].id.as_deref(), Some("root"));
        assert_eq!(j.animations[0].entries[0].0, "root.ry");
        let m = apply(&j, &bake_pig_model()).unwrap();
        assert!(m.parts.iter().any(|p| p.name == "root"));
    }

    #[test]
    fn a_jem_naming_no_part_changes_nothing() {
        let j = parse_jem(r#"{"models": [{"part": "wing"}]}"#, &|_| None).unwrap();
        assert!(apply(&j, &bake_pig_model()).is_none());
        assert!(parse_jem("not json", &|_| None).is_err());
    }

    /// A part file's animations run in the file's order, not sorted by key:
    /// Fresh Animations' `body.ty = head.ty + ..` reads what `head.ty` wrote
    /// a line before, though `body` sorts before `head`.
    #[test]
    fn part_file_animations_keep_file_order() {
        let jem = parse_jem(
            r#"{"models": [{"part": "root", "id": "root", "model": "a.jpm"}]}"#,
            &|_| {
                Some(
                    r#"{"animations": [{"var.z": "1", "head.ty": "2", "body.ty": "head.ty",
                        "arms.ty": "body.ty"}]}"#
                        .to_owned(),
                )
            },
        )
        .unwrap();
        let keys: Vec<_> = jem.animations[0]
            .entries
            .iter()
            .map(|e| e.0.as_str())
            .collect();
        assert_eq!(keys, ["var.z", "head.ty", "body.ty", "arms.ty"]);
    }

    /// Eternal: an empty entry hides its part's vanilla children too (Fresh
    /// Animations' witch hides vanilla's hat tiers by emptying `headwear`).
    #[test]
    fn an_empty_entry_hides_the_parts_under_it() {
        const WITCH: &str = r#"{"textureSize": [64, 128], "models": [
            {"part": "headwear", "id": "headwear", "invertAxis": "xy", "translate": [0, 0, 0]}
        ]}"#;
        let jem = parse_jem(WITCH, &|_| None).unwrap();
        let vanilla = crate::entity_model::bake_witch_model();
        let m = apply(&jem, &vanilla).unwrap();
        for name in ["hat", "hat2", "hat3", "hat4"] {
            let i = m.parts.iter().position(|p| p.name == name).unwrap();
            assert_eq!(m.part_ranges[i].1, 0, "{name} still drawn");
        }
        let head = m.parts.iter().position(|p| p.name == "head").unwrap();
        assert!(m.part_ranges[head].1 > 0);
    }
}
