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

/// Eternal: `Rz(z) * Ry(y) * Rx(x)` from the three angles' sines and
/// cosines, where three rotation matrices were multiplied (glam's
/// `Mat3::from_euler` isn't inlined, and cost more than the products).
#[inline]
fn zyx_rotation(z: f32, y: f32, x: f32) -> glam::Mat3 {
    let (sz, cz) = z.sin_cos();
    let (sy, cy) = y.sin_cos();
    let (sx, cx) = x.sin_cos();
    glam::Mat3::from_cols(
        Vec3::new(cz * cy, sz * cy, -sy),
        Vec3::new(cz * sx * sy - sz * cx, sz * sx * sy + cz * cx, sx * cy),
        Vec3::new(cz * cx * sy + sz * sx, sz * cx * sy - cz * sx, cx * cy),
    )
}

/// Eternal: below this many (anim entry, part) pairs, scanning each part's
/// entries beats building a lookup table.
const SCAN_LIMIT: usize = 256;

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

/// Eternal: a rig program cached for this model's address goes with it
/// (`rig::forget`).
impl Drop for BakedEntityModel {
    fn drop(&mut self) {
        crate::rig::forget(self);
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
        // Eternal: a list reused from a smaller model is replaced, not
        // grown: growing copies its whole old block, and it is empty anyway.
        if transforms.capacity() < self.parts.len() {
            *transforms = Vec::with_capacity(self.parts.len());
        } else {
            transforms.clear();
        }
        let entries = anim.rotation.len() + anim.translation.len() + anim.scale.len();
        if entries * self.parts.len() <= SCAN_LIMIT {
            for i in 0..self.parts.len() {
                let local = self.local_transform(anim, i);
                let transform = self.under_parent(anim, i, local, transforms);
                transforms.push(transform);
            }
            return;
        }
        // Eternal: each part's anim entries found once, where every part
        // scanned all of them (quadratic on a pack model's hundred parts).
        thread_local! {
            static SLOTS: std::cell::Cell<Vec<[u32; 3]>> = const { std::cell::Cell::new(Vec::new()) };
        }
        let mut slots = SLOTS.take();
        slots.clear();
        slots.resize(self.parts.len(), [u32::MAX; 3]);
        for (kind, entries) in [&anim.rotation, &anim.translation, &anim.scale]
            .into_iter()
            .enumerate()
        {
            for (k, &(idx, _)) in entries.iter().enumerate() {
                // The first entry for a part wins, as the scans did.
                if let Some(slot) = slots.get_mut(idx)
                    && slot[kind] == u32::MAX
                {
                    slot[kind] = k as u32;
                }
            }
        }

        for (i, &[r, t, sc]) in slots.iter().enumerate() {
            let local = self.local_from(
                i,
                anim.rotation.get(r as usize).map(|e| e.1),
                anim.translation.get(t as usize).map(|e| e.1),
                anim.scale.get(sc as usize).map(|e| e.1),
            );
            let transform = self.under_parent(anim, i, local, transforms);
            transforms.push(transform);
        }
        SLOTS.set(slots);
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
    /// Part `i`'s transform from its local one: under its parent, already
    /// in `done` unless a CEM `root` sits after the parts it parents.
    #[inline]
    fn under_parent(&self, anim: &PartAnim, i: usize, local: Mat4, done: &[Mat4]) -> Mat4 {
        match self.parts[i].parent {
            Some(parent_idx) if parent_idx >= i => {
                self.compute_part_transform(anim, parent_idx) * local
            }
            Some(parent_idx) => done[parent_idx] * local,
            None => self.root_transform(local),
        }
    }

    pub fn compute_part_transform(&self, anim: &PartAnim, i: usize) -> Mat4 {
        let local = self.local_transform(anim, i);
        match self.parts[i].parent {
            Some(parent_idx) => self.compute_part_transform(anim, parent_idx) * local,
            None => self.root_transform(local),
        }
    }

    /// Part `i`'s own pivot, rotation and scale.
    fn local_transform(&self, anim: &PartAnim, i: usize) -> Mat4 {
        let find =
            |entries: &[(usize, Vec3)]| entries.iter().find(|&&(idx, _)| idx == i).map(|e| e.1);
        self.local_from(
            i,
            find(&anim.rotation),
            find(&anim.translation),
            find(&anim.scale),
        )
    }

    /// Part `i`'s local transform from its anim entries, if any.
    #[inline]
    fn local_from(
        &self,
        i: usize,
        rotation: Option<Vec3>,
        translation: Option<Vec3>,
        anim_scale: Option<Vec3>,
    ) -> Mat4 {
        let part = &self.parts[i];
        let rot = rotation.unwrap_or(part.default_rotation);
        let mut extra_translation = translation.unwrap_or(Vec3::ZERO);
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
            ModelConvention::EntityYDown => zyx_rotation(-rot.z, rot.y, -rot.x),
            ModelConvention::BlockYUp => zyx_rotation(rot.z, rot.y, rot.x),
        };
        let mut scale = Vec3::splat(self.part_scales.get(i).copied().unwrap_or(1.0));
        if let Some(s) = anim_scale {
            scale *= s;
        }

        // translate * rotate * scale, built directly: the rotation's columns
        // scaled, the pivot as the last column.
        Mat4::from_cols(
            (rot_mat.x_axis * scale.x).extend(0.0),
            (rot_mat.y_axis * scale.y).extend(0.0),
            (rot_mat.z_axis * scale.z).extend(0.0),
            offset.extend(1.0),
        )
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

#[cfg(test)]
mod transform_tests {
    use super::*;

    fn part(offset: Vec3, rot: Vec3, parent: Option<usize>) -> EntityPart {
        EntityPart {
            name: String::new(),
            offset,
            default_rotation: rot,
            cubes: Vec::new(),
            parent,
        }
    }

    /// The `translateAndRotate` product the direct build replaced.
    fn old_local(rot: Vec3, offset: Vec3, scale: Vec3, y_down: bool) -> Mat4 {
        let rot_mat = if y_down {
            Mat4::from_rotation_z(-rot.z)
                * Mat4::from_rotation_y(rot.y)
                * Mat4::from_rotation_x(-rot.x)
        } else {
            Mat4::from_rotation_z(rot.z)
                * Mat4::from_rotation_y(rot.y)
                * Mat4::from_rotation_x(rot.x)
        };
        Mat4::from_translation(offset) * rot_mat * Mat4::from_scale(scale)
    }

    #[test]
    fn direct_local_matches_the_euler_product() {
        for (k, convention) in [ModelConvention::EntityYDown, ModelConvention::BlockYUp]
            .into_iter()
            .enumerate()
        {
            for n in 0..50 {
                let f = n as f32;
                let rot = Vec3::new(
                    (f * 0.37).sin() * 3.0,
                    (f * 0.71).cos() * 3.0,
                    f * 0.13 - 2.0,
                );
                let offset = Vec3::new(f - 7.0, 3.0 - f * 0.5, f * 0.25);
                let scale = Vec3::new(1.0 + f * 0.01, 0.5, 2.0);
                let model = BakedEntityModel::new(
                    vec![part(offset, Vec3::ZERO, Some(0))],
                    Vec::new(),
                    vec![(0, 0)],
                )
                .with_convention(convention);
                let got = model.local_from(0, Some(rot), None, Some(scale));
                let pivot = if k == 0 {
                    Vec3::new(offset.x, -offset.y, offset.z)
                } else {
                    offset
                } / 16.0;
                let want = old_local(rot, pivot, scale, k == 0);
                assert!(got.abs_diff_eq(want, 1e-5), "{k} {rot}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn all_parts_at_once_match_one_by_one() {
        let parts = vec![
            part(Vec3::new(0.0, 24.0, 0.0), Vec3::ZERO, None),
            part(Vec3::new(1.0, -2.0, 0.5), Vec3::new(0.1, 0.0, 0.0), Some(0)),
            part(Vec3::new(-3.0, 4.0, 1.0), Vec3::new(0.0, 0.4, 0.2), Some(1)),
            part(Vec3::new(2.0, 1.0, -1.0), Vec3::ZERO, Some(0)),
        ];
        let model = BakedEntityModel::new(parts, Vec::new(), vec![(0, 0); 4]);
        let anim = PartAnim {
            rotation: vec![(2, Vec3::new(0.3, -0.2, 0.9)), (1, Vec3::X), (2, Vec3::Y)],
            translation: vec![(0, Vec3::new(0.0, 1.0, 0.0)), (3, Vec3::Z)],
            scale: vec![(1, Vec3::splat(1.5)), (1, Vec3::splat(9.0))],
        };
        let mut all = Vec::new();
        model.compute_part_transforms_into(&anim, &mut all);
        for (i, got) in all.iter().enumerate() {
            let want = model.compute_part_transform(&anim, i);
            assert!(got.abs_diff_eq(want, 1e-5), "part {i}: {got} vs {want}");
        }
    }

    /// A pack-sized model, past `SCAN_LIMIT`: its lookup table.
    #[test]
    fn a_big_model_matches_one_by_one() {
        let parts = (0..60)
            .map(|i| {
                let f = i as f32;
                let parent = (i > 0).then(|| (i - 1) / 2);
                part(
                    Vec3::new(f * 0.3, 2.0 - f * 0.1, f * 0.05),
                    Vec3::new(0.0, f * 0.02, 0.0),
                    parent,
                )
            })
            .collect();
        let model = BakedEntityModel::new(parts, Vec::new(), vec![(0, 0); 60]);
        let anim = PartAnim {
            rotation: (0..60)
                .step_by(3)
                .map(|i| (i, Vec3::new(i as f32 * 0.1, 0.2, -0.3)))
                .chain([(3, Vec3::ONE)])
                .collect(),
            translation: (0..60)
                .step_by(7)
                .map(|i| (i, Vec3::Y * i as f32))
                .collect(),
            scale: vec![(5, Vec3::splat(2.0)), (5, Vec3::splat(3.0))],
        };
        assert!(
            (anim.rotation.len() + anim.translation.len() + anim.scale.len()) * 60 > SCAN_LIMIT
        );
        let mut all = Vec::new();
        model.compute_part_transforms_into(&anim, &mut all);
        for (i, got) in all.iter().enumerate() {
            let want = model.compute_part_transform(&anim, i);
            assert!(got.abs_diff_eq(want, 1e-4), "part {i}: {got} vs {want}");
        }
    }
}
