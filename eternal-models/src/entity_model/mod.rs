use std::f32::consts::FRAC_PI_6;

#[cfg(test)]
use eternal_core::util::clamped_lerp;
use eternal_core::util::pack_uv;
use eternal_rhi as rhi;
use glam::{Mat4, Vec2, Vec3};

mod animation_utils;
mod armadillo;
mod armor_stand;
mod axolotl;
mod bee;
mod blaze;
#[cfg(test)]
mod copper_golem_anim;
mod creaking;
#[cfg(test)]
mod creaking_anim;
mod cushion;
mod dolphin;
mod elytra;
mod end_crystal;
mod ender_dragon;
mod endermite;
mod fox;
mod ghast;
mod goat;
mod guardian;
mod hoglin;
mod illager;
mod llama;
mod magma_cube;
mod minecart;
mod newer_mobs;
mod panda;
mod parrot;
mod phantom;
mod piglin;
mod polar_bear;
mod projectile;
mod shulker_bullet;
mod silverfish;
#[cfg(test)]
mod sniffer_anim;
mod strider;
mod tadpole; // Eternal
mod turtle;
mod warden;
#[cfg(test)]
mod warden_anim;
mod wither;
pub use animation_utils::ArmedAnims;
pub use armadillo::*;
pub use armor_stand::*;
pub use axolotl::*;
pub use bee::*;
pub use blaze::*;
pub use creaking::*;
pub use cushion::*;
pub use dolphin::*;
pub use elytra::*;
pub use end_crystal::*;
pub use ender_dragon::*;
pub use endermite::*;
pub use fox::*;
pub use ghast::*;
pub use goat::*;
pub use guardian::*;
pub use hoglin::*;
pub use illager::*;
pub use llama::*;
pub use magma_cube::*;
pub use minecart::*;
pub use newer_mobs::*;
pub use panda::*;
pub use parrot::*;
pub use phantom::*;
pub use piglin::*;
pub use polar_bear::*;
pub use projectile::*;
pub use shulker_bullet::*;
pub use silverfish::*;
pub use strider::*;
pub use tadpole::*;
pub use turtle::*;
pub use warden::*;
pub use wither::*;

mod pig_model;
#[allow(unused_imports)]
pub use pig_model::*;
mod humanoid_models;
#[allow(unused_imports)]
pub use humanoid_models::*;
mod dog_cat_models;
#[allow(unused_imports)]
pub use dog_cat_models::*;
mod rabbit_sniffer_models;
#[allow(unused_imports)]
pub use rabbit_sniffer_models::*;
mod horse_models;
#[allow(unused_imports)]
pub use horse_models::*;
mod squid_bat_fish_models;
#[allow(unused_imports)]
pub use squid_bat_fish_models::*;
mod boat_models;
#[allow(unused_imports)]
pub use boat_models::*;
mod golem_models;
#[allow(unused_imports)]
pub use golem_models::*;
mod skeleton_creeper_models;
#[allow(unused_imports)]
pub use skeleton_creeper_models::*;
mod spider_farm_models;
#[allow(unused_imports)]
pub use spider_farm_models::*;
mod villager_models;
#[allow(unused_imports)]
pub use villager_models::*;
mod humanoid_anims;
#[allow(unused_imports)]
pub use humanoid_anims::*;
mod wolf_cat_anims;
#[allow(unused_imports)]
pub use wolf_cat_anims::*;
mod keyframes;
#[allow(unused_imports)]
pub use keyframes::*;
mod mob_anims;
#[allow(unused_imports)]
pub use mob_anims::*;
mod cube_mesh;
#[allow(unused_imports)]
pub use cube_mesh::*;

/// An entity or block-entity model vertex: its position, UV and face normal.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct EntityVertex {
    pub position: [f32; 3],
    pub tex_coords: [u16; 2],
    pub normal: [i8; 4],
}

impl EntityVertex {
    pub const BUFFER: rhi::VertexBufferLayout<'static> =
        rhi::vertex_buffer!(Self, [Float32x3, Unorm16x2, Snorm8x4]);
}

/// A unit normal as `Snorm8x4`, w unused.
pub fn pack_normal(normal: Vec3) -> [i8; 4] {
    let normal = normal.normalize_or_zero();
    [
        (normal.x.clamp(-1.0, 1.0) * 127.0).round() as i8,
        (normal.y.clamp(-1.0, 1.0) * 127.0).round() as i8,
        (normal.z.clamp(-1.0, 1.0) * 127.0).round() as i8,
        0,
    ]
}

/// Vanilla `EntityModel.MODEL_Y_OFFSET` (-1.501) in model pixels: re-bases the
/// y-down ground plane (y=24) onto the y-up origin, with a 0.001-block lift so
/// feet don't z-fight the block top.
pub const MODEL_REBASE_Y: f32 = 24.016;

#[derive(Clone, Copy)]
pub struct ModelCube {
    pub origin: Vec3,
    pub size: Vec3,
    /// Signed: several vanilla fish parts use negative texOffs.
    pub tex_offset: (i32, i32),
    pub deformation: f32,
    pub mirror: bool,
}

fn quadruped_legs(
    leg_x: f32,
    leg_y: f32,
    front_z: f32,
    hind_z: f32,
    right_cube: ModelCube,
    left_cube: ModelCube,
) -> [EntityPart; 4] {
    let leg = |name: &str, x: f32, z: f32, cube: ModelCube| EntityPart {
        name: name.into(),
        offset: Vec3::new(x, leg_y, z),
        default_rotation: Vec3::ZERO,
        cubes: vec![cube],
        parent: None,
    };
    [
        leg("right_hind_leg", -leg_x, hind_z, right_cube),
        leg("left_hind_leg", leg_x, hind_z, left_cube),
        leg("right_front_leg", -leg_x, front_z, right_cube),
        leg("left_front_leg", leg_x, front_z, left_cube),
    ]
}

/// Index of the named part, panicking at bake time if the mesh changed
/// shape — positional indexing into a shared parts builder goes stale
/// silently.
fn part_index(parts: &[EntityPart], name: &str) -> usize {
    find_part(parts, name).unwrap_or_else(|| panic!("mesh has a {name} part"))
}

/// Index of the named part, for parts only some meshes have.
fn find_part(parts: &[EntityPart], name: &str) -> Option<usize> {
    parts.iter().position(|p| p.name == name)
}

/// Mirror a cube's geometry across x=0 WITHOUT flipping UVs (e.g. chicken
/// wings and legs share one un-mirrored texture — vanilla quirk). Pair with
/// `mirror: true` where vanilla's `.mirror()` UV flip is also wanted.
fn mirror_x_geom(c: ModelCube) -> ModelCube {
    ModelCube {
        origin: Vec3::new(-(c.origin.x + c.size.x), c.origin.y, c.origin.z),
        ..c
    }
}

#[derive(Clone)]
pub struct EntityPart {
    pub name: String,
    pub offset: Vec3,
    pub default_rotation: Vec3,
    pub cubes: Vec<ModelCube>,
    pub parent: Option<usize>,
}

/// Coordinate space a model's parts and vertices were authored in.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ModelConvention {
    /// Vanilla entity convention: cube Y negated at bake, root pivots at
    /// `(24.016 - y)/16` (child pivots just negate y), and the X half of
    /// vanilla's `scale(-1,-1,1)` prepended to root transforms — callers'
    /// model matrices need no flip of their own. All mob models use this.
    #[default]
    EntityYDown,
    /// Vanilla block-entity literal space: y-up, coords/16 relative to the
    /// block's min corner, pivots at `offset/16`, vanilla ZYX euler with
    /// unmodified signs. Used by the chest models.
    BlockYUp,
}

#[derive(Clone)]
pub struct BakedEntityModel {
    pub parts: Vec<EntityPart>,
    pub vertices: Vec<EntityVertex>,
    pub part_ranges: Vec<(u32, u32)>,
    pub convention: ModelConvention,
    /// Per-part scale (parallel to `parts`), applied about each part's pivot at
    /// transform time. Scales geometry only, never UVs — used for baby mobs
    /// whose head and body shrink by different factors. Default 1.0 for
    /// every part.
    pub part_scales: Vec<f32>,
}

#[derive(Default, Clone)] // Eternal: Clone
pub struct PartAnim {
    pub rotation: Vec<(usize, Vec3)>,
    pub translation: Vec<(usize, Vec3)>,
    /// Per-axis part scale (vanilla `ModelPart.xScale`..), composed with the
    /// static `part_scales`; inherited by children like vanilla's.
    pub scale: Vec<(usize, Vec3)>,
}

impl PartAnim {
    /// Part `idx`'s emitted rotation, starting from its rest rotation if it
    /// has none yet.
    #[cfg(test)]
    fn rotation_mut(&mut self, model: &BakedEntityModel, idx: usize) -> &mut Vec3 {
        let slot = match self.rotation.iter().position(|&(i, _)| i == idx) {
            Some(slot) => slot,
            None => {
                self.rotation.push((idx, model.parts[idx].default_rotation));
                self.rotation.len() - 1
            }
        };
        &mut self.rotation[slot].1
    }
}

#[cfg(test)]
impl PartAnim {
    /// The named part's rendered rotation: its emitted one, else its rest.
    fn rotation_of(&self, model: &BakedEntityModel, name: &str) -> Vec3 {
        let i = part_index(&model.parts, name);
        self.rotation
            .iter()
            .find(|&&(j, _)| j == i)
            .map_or(model.parts[i].default_rotation, |r| r.1)
    }

    /// The named part's emitted translation, else zero.
    fn translation_of(&self, model: &BakedEntityModel, name: &str) -> Vec3 {
        let i = part_index(&model.parts, name);
        self.translation
            .iter()
            .find(|&&(j, _)| j == i)
            .map_or(Vec3::ZERO, |t| t.1)
    }
}

impl BakedEntityModel {
    /// Assemble baked parts, defaulting every part's scale to 1.0.
    pub fn new(
        parts: Vec<EntityPart>,
        vertices: Vec<EntityVertex>,
        part_ranges: Vec<(u32, u32)>,
    ) -> Self {
        let part_scales = vec![1.0; parts.len()];
        Self {
            parts,
            vertices,
            part_ranges,
            convention: ModelConvention::default(),
            part_scales,
        }
    }

    pub fn with_convention(mut self, convention: ModelConvention) -> Self {
        self.convention = convention;
        self
    }

    /// True when every input to `compute_part_transforms` other than the anim
    /// (part order, pivots, rest rotations, parents, scales, convention)
    /// matches `other`'s, so the two models can share one transform set.
    pub fn same_part_poses(&self, other: &Self) -> bool {
        self.convention == other.convention
            && self.part_scales == other.part_scales
            && self.parts.len() == other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|(a, b)| {
                a.name == b.name
                    && a.offset == b.offset
                    && a.default_rotation == b.default_rotation
                    && a.parent == b.parent
            })
    }

    /// Eternal: for each of this model's parts, the index of the part of
    /// `wearer` that poses exactly as it does: the same name, pivot, rest
    /// rotation, scale and parent. `None` unless every part has one. Armour
    /// takes its wearer's pose this way (vanilla poses the armour model with
    /// the same `setupAnim`), where a player's extra outer-layer parts made
    /// [`Self::same_part_poses`] false and every piece pose afresh.
    pub fn part_map_onto(&self, wearer: &Self) -> Option<Vec<usize>> {
        if self.convention != wearer.convention {
            return None;
        }
        let scale = |m: &Self, i: usize| m.part_scales.get(i).copied().unwrap_or(1.0);
        let mut map: Vec<usize> = Vec::with_capacity(self.parts.len());
        for (j, part) in self.parts.iter().enumerate() {
            let i = wearer.parts.iter().position(|w| w.name == part.name)?;
            let w = &wearer.parts[i];
            let parent = match part.parent {
                // A parent after its child (a CEM root) isn't mapped yet.
                Some(p) if p >= j => return None,
                Some(p) => Some(map[p]),
                None => None,
            };
            if w.offset != part.offset
                || w.default_rotation != part.default_rotation
                || w.parent != parent
                || scale(wearer, i) != scale(self, j)
            {
                return None;
            }
            map.push(i);
        }
        Some(map)
    }

    pub fn compute_part_transforms(&self, anim: &PartAnim) -> Vec<Mat4> {
        let mut transforms = Vec::with_capacity(self.parts.len());
        self.compute_part_transforms_into(anim, &mut transforms);
        transforms
    }

    /// Eternal: [`Self::compute_part_transforms`] into `transforms`, reusing
    /// its allocation (the entity renderer keeps them between frames).
    pub fn compute_part_transforms_into(&self, anim: &PartAnim, transforms: &mut Vec<Mat4>) {
        transforms.clear();
        transforms.reserve(self.parts.len());

        for (i, part) in self.parts.iter().enumerate() {
            let local = self.local_transform(anim, i);
            let transform = if let Some(parent_idx) = part.parent {
                // Eternal: a CEM `root` sits after the parts it parents.
                if parent_idx >= i {
                    self.compute_part_transform(anim, parent_idx) * local
                } else {
                    transforms[parent_idx] * local
                }
            } else {
                self.root_transform(local)
            };

            transforms.push(transform);
        }
    }

    /// Eternal: worn on `wearer`: each part named like one of `wearer`'s
    /// takes that part's transform from `wearer_transforms`, and the rest
    /// are posed by `rest` under their parent. Vanilla's
    /// `HumanoidModel.copyPropertiesTo` copies the head's, body's, arms' and
    /// legs' poses onto armour; with a resource pack's model these are the
    /// pack's animated parts, wherever its pivots put them (as EMF and
    /// OptiFine show armour), which `part_map_onto` can't match. False, and
    /// `out` untouched, when no part is named like one of `wearer`'s.
    pub fn follow_transforms_into(
        &self,
        wearer: &Self,
        wearer_transforms: &[Mat4],
        rest: &PartAnim,
        out: &mut Vec<Mat4>,
    ) -> bool {
        let matched = |part: &EntityPart| {
            wearer
                .parts
                .iter()
                .position(|w| w.name == part.name)
                .filter(|&i| i < wearer_transforms.len())
        };
        if !self.parts.iter().any(|part| matched(part).is_some()) {
            return false;
        }
        out.clear();
        out.reserve(self.parts.len());
        for (j, part) in self.parts.iter().enumerate() {
            let transform = match (matched(part), part.parent) {
                (Some(i), _) => wearer_transforms[i],
                (None, Some(p)) if p < j => out[p] * self.local_transform(rest, j),
                (None, _) => self.compute_part_transform(rest, j),
            };
            out.push(transform);
        }
        true
    }

    /// Eternal: [`Self::compute_part_transforms`]' transform of part `i`
    /// alone, through its parents: the same steps in the same order, so the
    /// same matrix, without posing the rest of the model.
    pub fn compute_part_transform(&self, anim: &PartAnim, i: usize) -> Mat4 {
        let local = self.local_transform(anim, i);
        match self.parts[i].parent {
            Some(parent_idx) => self.compute_part_transform(anim, parent_idx) * local,
            None => self.root_transform(local),
        }
    }

    /// Part `i`'s own pivot, rotation and scale.
    fn local_transform(&self, anim: &PartAnim, i: usize) -> Mat4 {
        let part = &self.parts[i];
        let mut rot = part.default_rotation;
        for &(idx, r) in &anim.rotation {
            if idx == i {
                rot = r;
                break;
            }
        }
        let mut extra_translation = Vec3::ZERO;
        for &(idx, t) in &anim.translation {
            if idx == i {
                extra_translation = t;
                break;
            }
        }
        // Scaled roots (`bake_scaled`) pre-bake `offset * factor`, so an
        // anim translation must scale too; children inherit the scale
        // through the parent matrix instead. No-op at the default 1.0.
        if part.parent.is_none() {
            extra_translation *= self.part_scales.get(i).copied().unwrap_or(1.0);
        }

        let pivot = part.offset + extra_translation;
        let offset = match self.convention {
            ModelConvention::EntityYDown => {
                // Child pivots are relative to their parent (already
                // re-based), so they only mirror.
                let rebase = if part.parent.is_some() {
                    0.0
                } else {
                    MODEL_REBASE_Y
                };
                Vec3::new(pivot.x, rebase - pivot.y, pivot.z)
            }
            ModelConvention::BlockYUp => pivot,
        } / 16.0;

        // Vanilla's `translateAndRotate` ZYX euler product. Only the
        // Y-negate lives inside the part frames (the X flip is prepended
        // outside, below), so the y-down convention conjugates rotations
        // by diag(1,-1,1): x and z angles negate, y keeps its sign,
        // order stays ZYX — matching the pivot's y-only mirror above.
        let rot_mat = match self.convention {
            ModelConvention::EntityYDown => {
                Mat4::from_rotation_z(-rot.z)
                    * Mat4::from_rotation_y(rot.y)
                    * Mat4::from_rotation_x(-rot.x)
            }
            ModelConvention::BlockYUp => {
                Mat4::from_rotation_z(rot.z)
                    * Mat4::from_rotation_y(rot.y)
                    * Mat4::from_rotation_x(rot.x)
            }
        };
        let mut scale = Vec3::splat(self.part_scales.get(i).copied().unwrap_or(1.0));
        if let Some(&(_, s)) = anim.scale.iter().find(|&&(idx, _)| idx == i) {
            scale *= s;
        }

        Mat4::from_translation(offset) * rot_mat * Mat4::from_scale(scale)
    }

    /// A root part's transform from its local one.
    fn root_transform(&self, local: Mat4) -> Mat4 {
        if self.convention == ModelConvention::EntityYDown {
            // The X half of vanilla's `scale(-1,-1,1)` (the bake negates
            // Y); without it every model renders left-right mirrored.
            Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)) * local
        } else {
            local
        }
    }
}

pub fn bake_model(parts: Vec<EntityPart>, tex_w: u32, tex_h: u32) -> BakedEntityModel {
    bake_parts(parts, tex_w, tex_h, true)
}

/// [`bake_model`] in [`ModelConvention::BlockYUp`], for the models a
/// renderer submits without `LivingEntityRenderer`'s flip.
/// Vanilla `PartDefinition.retainExactParts`: the whole rig, with only the
/// `keep` parts keeping their cubes, so a layer mesh poses as its body does.
fn retain_exact_parts(mut parts: Vec<EntityPart>, keep: &[&str]) -> Vec<EntityPart> {
    for part in &mut parts {
        if !keep.contains(&part.name.as_str()) {
            part.cubes.clear();
        }
    }
    parts
}

pub fn bake_model_y_up(parts: Vec<EntityPart>, tex_w: u32, tex_h: u32) -> BakedEntityModel {
    bake_parts(parts, tex_w, tex_h, false).with_convention(ModelConvention::BlockYUp)
}

fn bake_parts(parts: Vec<EntityPart>, tex_w: u32, tex_h: u32, y_down: bool) -> BakedEntityModel {
    let mut vertices = Vec::new();
    let mut part_ranges = Vec::new();

    for part in &parts {
        let start = vertices.len() as u32;
        for cube in &part.cubes {
            generate_cube_vertices(cube, tex_w, tex_h, FACE_ALL, y_down, &mut vertices);
        }
        let count = vertices.len() as u32 - start;
        part_ranges.push((start, count));
    }

    BakedEntityModel::new(parts, vertices, part_ranges)
}

#[cfg(test)]
mod tests;

/// A `DragonFlightHistory.Sample`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlightSample {
    pub y: f64,
    pub y_rot: f32,
}

pub fn is_raft(kind: pomme_registry::builtin::EntityKind) -> bool {
    kind.to_str().ends_with("_raft")
}

pub fn is_chest_boat(kind: pomme_registry::builtin::EntityKind) -> bool {
    let s = kind.to_str();
    s.ends_with("_chest_boat") || s.ends_with("_chest_raft")
}

/// Vanilla `PlayerModelPart`, in mask-bit order.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PlayerModelPart {
    Cape,
    Jacket,
    LeftSleeve,
    RightSleeve,
    LeftPantsLeg,
    RightPantsLeg,
    Hat,
}

impl PlayerModelPart {
    pub fn mask(self) -> u8 {
        1 << self as u8
    }

    /// Whether the mask `parts` shows this part.
    pub fn shown_in(self, parts: u8) -> bool {
        parts & self.mask() != 0
    }
}
