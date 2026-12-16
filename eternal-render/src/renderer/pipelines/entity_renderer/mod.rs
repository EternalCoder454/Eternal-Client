// Eternal: foldhash, not SipHash; these maps are looked up per entity per
// frame.
use std::sync::Arc;

use foldhash::{HashMap, HashMapExt};
use pomme_item::components::Equippable;
use pomme_registry::builtin::{EntityKind, ItemKind};
use serde::Deserialize;

use crate::entity::components::Position;
use crate::entity::minecart::MINECART_KINDS;
// Eternal: in `crate::entity::render_data` (2026-12-15 crate split).
pub use crate::entity::render_data::{
    ARMOR_SLOTS, ArmorRenderInfo, CAT_VARIANT_ORDER, armor_render_info, armor_render_infos,
    entity_bounds, equipment_render_info, standing_eye_height,
};
pub use crate::entity::variants::{CHICKEN_VARIANT_ORDER, COW_VARIANT_ORDER, WOLF_VARIANT_ORDER};
use crate::player::default_skin;
use crate::renderer::camera::CameraUniform;
use crate::renderer::chunk::block_lighter::{LightLevels, UNLIT_LANE};
use crate::renderer::entity_model::{BakedEntityModel, EntityVertex};
use crate::renderer::pipelines::held_item;
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::pipelines::shaderpack::PackGeometry;
use crate::renderer::rhi::{self, VertexFormat};
use crate::renderer::{entity_model, shader, util};
use crate::resources::managers::ResourceManager;
use crate::resources::{ResourceContent, ResourceId, resource_id};
use crate::world::block::BedDirection;

mod equipment;
#[allow(unused_imports)]
pub use equipment::*;
mod mob_defs;
#[allow(unused_imports)]
pub use mob_defs::*;
mod setup;
#[allow(unused_imports)]
pub use setup::*;
mod equipment_draws;
#[allow(unused_imports)]
pub use equipment_draws::*;
mod poses;
#[allow(unused_imports)]
pub use poses::*;
mod draw;
#[allow(unused_imports)]
pub use draw::*;
mod records;
#[allow(unused_imports)]
pub use records::*;
mod loading;
#[allow(unused_imports)]
pub use loading::*;

pub const MAX_OVERLAYS: usize = 5;

// Eternal: random and emissive textures and custom models.
mod book_pose;
mod features;

fn flip_degrees(kind: EntityKind) -> f32 {
    match kind {
        EntityKind::Spider
        | EntityKind::CaveSpider
        | EntityKind::Endermite
        | EntityKind::Silverfish => 180.0,
        _ => 90.0,
    }
}

fn death_fall_degrees(death_time: f32, kind: EntityKind) -> f32 {
    if death_time <= 0.0 || matches!(kind, EntityKind::Squid | EntityKind::GlowSquid) {
        return 0.0;
    }
    (((death_time - 1.0) / 20.0 * 1.6).sqrt()).min(1.0) * flip_degrees(kind)
}

/// Per-frame instance buffer capacity, in (entity, part) draws. Far above any
/// realistic on-screen entity count; excess is dropped with a warning.
const MAX_INSTANCES: usize = 16384;
const MAX_PLAYER_SKINS: usize = 128;

/// Per-instance data for one (entity, part) draw, fed as instance-rate vertex
/// attributes (binding 1) — the four model-matrix columns, tint, overlay, and
/// uv scroll, alpha cutoff and light lane.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct EntityInstance {
    model: [[f32; 4]; 4],
    tint: [f32; 4],
    overlay_color: [f32; 4],
    uv_params: [f32; 4],
}

/// Vanilla `LlamaDecorLayer`: an equipment asset's `llama_body` layers on
/// the decor model, whose chests show with the base model's.
#[derive(Clone, Debug)]
pub struct LlamaDecor {
    pub equipment: ArmorRenderInfo,
    pub has_chest: bool,
}

/// Whether `kind`'s renderer has vanilla's `WingsLayer`: players, armor
/// stands and every `HumanoidMobRenderer`.
fn wears_wings(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Player
            | EntityKind::ArmorStand
            | EntityKind::Zombie
            | EntityKind::Husk
            | EntityKind::Drowned
            | EntityKind::ZombieVillager
            | EntityKind::Skeleton
            | EntityKind::Stray
            | EntityKind::Bogged
            | EntityKind::Parched
            | EntityKind::WitherSkeleton
            | EntityKind::Piglin
            | EntityKind::PiglinBrute
            | EntityKind::ZombifiedPiglin
    )
}

const CHEST_SLOT: usize = 1;
const LEGS_SLOT: usize = 2;
/// Vanilla `HumanoidArmorLayer.submit` order: chest, legs, feet, head.
pub const ARMOR_SUBMIT_ORDER: [usize; 4] = [CHEST_SLOT, LEGS_SLOT, 3, 0];

/// A glider's render state: `AvatarRenderState`'s flight data and
/// `HumanoidRenderState.speedValue`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallFlyingPose {
    /// `fallFlyingTimeInTicks`.
    pub ticks: f32,
    /// `flyingYRot`, radians: from where the glider looks to where it moves,
    /// when both are off vertical.
    pub y_rot: Option<f32>,
    /// What the limbs' swing is divided by.
    pub speed_value: f32,
}

impl FallFlyingPose {
    /// `AvatarRenderer.extractFlightData` and `extractHumanoidRenderState`,
    /// for a glider looking at the interpolated `x_rot_deg`, `y_rot_deg`.
    pub fn new(
        fall_fly_ticks: u32,
        partial_tick: f32,
        (x_rot_deg, y_rot_deg): (f32, f32),
        prev_velocity: glam::DVec3,
        velocity: glam::DVec3,
    ) -> Self {
        let look = crate::physics::movement::view_vector(x_rot_deg, y_rot_deg);
        // `Vec3.lerp`.
        let movement = prev_velocity + (velocity - prev_velocity) * f64::from(partial_tick);
        let horizontal = |v: glam::DVec3| glam::DVec3::new(v.x, 0.0, v.z);
        let min = f64::from(1.0e-5_f32);
        let y_rot = (horizontal(movement).length_squared() > min
            && horizontal(look).length_squared() > min)
            .then(|| {
                let dot = horizontal(movement)
                    .normalize()
                    .dot(horizontal(look).normalize());
                let sign = movement.x * look.z - movement.z * look.x;
                // `Math.signum`, which is 0 for 0.
                let signum = if sign == 0.0 { 0.0 } else { sign.signum() };
                (signum * dot.abs().min(1.0).acos()) as f32
            });
        let speed_value = (velocity.length_squared() as f32) / 0.2;
        Self {
            ticks: fall_fly_ticks as f32 + partial_tick,
            y_rot,
            speed_value: (speed_value * speed_value * speed_value).max(1.0),
        }
    }

    /// `AvatarRenderState.fallFlyingScale`.
    pub fn scale(self) -> f32 {
        (self.ticks * self.ticks / 100.0).clamp(0.0, 1.0)
    }
}

#[derive(Clone)]
pub struct EntityRenderInfo {
    pub position: Position,
    pub head_x_rot_deg: f32,
    pub head_y_rot_deg: f32,
    pub body_y_rot_deg: f32,
    pub is_sleeping: bool,
    /// The bed's facing; `None` when no bed can be resolved.
    pub sleeping_direction: Option<BedDirection>,
    /// Standing-pose eye height used by LivingEntityRenderer's sleeping offset.
    pub sleeping_eye_height: f32,
    pub is_baby: bool,
    /// A player's `PlayerModelPart` mask: which overlay layers draw.
    pub skin_parts: u8,
    pub is_crouching: bool,
    /// Gliding on an elytra (`HumanoidRenderState.isFallFlying`).
    pub fall_flying: Option<FallFlyingPose>,
    /// `HumanoidRenderState.elytraRotX`, `Y` and `Z`.
    pub elytra_rot: glam::Vec3,
    pub walk_anim_pos: f32,
    pub walk_anim_speed: f32,
    pub entity_kind: EntityKind,
    pub player_uuid: Option<uuid::Uuid>,
    /// Indexed like [`ARMOR_SLOTS`].
    pub armor: [Option<ArmorRenderInfo>; 4],
    /// Vanilla `ArmedEntityRenderState`'s right then left hand items.
    pub held_items: [Option<pomme_item::ItemStackData>; 2],
    /// Eternal: `LivingEntityRenderState.headItem` or its worn skull, which
    /// `CustomHeadLayer` draws: a head slot item no armor layer draws.
    pub head_item: Option<pomme_item::ItemStackData>,
    /// Eternal: the arm (0 right, 1 left) holding the rod it fishes with.
    pub fishing_arm: Option<usize>,
    /// The block its block layer draws.
    pub layer_block: Option<pomme_block::BlockState>,
    pub variant_index: u32,
    pub overlay_tints: [Option<[f32; 4]>; MAX_OVERLAYS],
    /// Per-slot overlay texture variant (villager type/profession/level).
    pub overlay_variants: [u32; MAX_OVERLAYS],
    /// Villager head-shake (unhappy counter > 0).
    pub is_unhappy: bool,
    pub head_y_offset: f32,
    pub head_x_rot_deg_override: Option<f32>,
    pub has_red_overlay: bool,
    /// `LivingEntityRenderer.getWhiteOverlayProgress`.
    pub white_overlay_progress: f32,
    pub rowing_time_left: f32,
    pub rowing_time_right: f32,
    pub death_time: f32,
    /// Mob is targeting/attacking — raises zombie/skeleton arms.
    pub aggressive: bool,
    /// Chicken wing-flap phase and 0..1 amplitude, interpolated.
    pub flap: f32,
    pub flap_speed: f32,
    /// Enderman screaming state — raises the head.
    pub is_creepy: bool,
    /// Vanilla `isShaking` (zombie-family conversion, a cold strider):
    /// shakes the whole body.
    pub is_converting: bool,
    /// Vanilla `getMainHandItem()`'s kind.
    pub main_hand: Option<ItemKind>,
    /// Eternal: the local player has a book and quill's screen open.
    pub writing_book: bool,
    /// Witch per-entity nose-wobble rate, resolved from the entity id.
    pub nose_wobble_speed: f32,
    /// Tamable sitting pose (wolf/cat).
    pub is_sitting: bool,
    /// Riding something: humanoids sit (`HumanoidRenderState.isPassenger`).
    pub is_passenger: bool,
    pub is_sprinting: bool,
    /// Wolf anger — angry face texture is picked upstream; this pins the tail.
    pub is_angry: bool,
    /// Wolf tail pitch (vanilla `getTailAngle`), radians.
    pub tail_angle: f32,
    /// Wolf beg head tilt, radians, interpolated.
    pub head_roll_angle: f32,
    /// Wolf wet-shake progress 0..2, interpolated.
    pub shake_anim: f32,
    /// Cat lie-down / relax springs, interpolated.
    pub lie_down_amount: f32,
    pub lie_down_amount_tail: f32,
    pub relax_state_one_amount: f32,
    /// Rabbit hop keyframe clock, seconds since the hop started.
    pub hop_elapsed_secs: Option<f32>,
    /// Equine grass-eat / rear-up / feeding springs, interpolated.
    pub eat_anim: f32,
    pub stand_anim: f32,
    pub feeding_anim: f32,
    /// Equine tail swish (client-local RNG counter).
    pub animate_tail: bool,
    /// Fish flop pose / squid body branch.
    pub is_in_water: bool,
    /// Squid tentacle stroke angle, interpolated.
    pub tentacle_angle: f32,
    /// Vanilla `SlimeRenderState.squish`, interpolated.
    pub squish: f32,
    /// Bat pose flag + its fly/rest animation clock.
    pub bat_resting: bool,
    pub bat_elapsed_secs: Option<f32>,
    /// Sniffer search flag + its five animation clocks.
    pub sniffer: entity_model::SnifferAnims,
    pub allay: entity_model::AllayAnims,
    pub copper_golem: entity_model::CopperGolemAnims,
    /// Llama carpet or trader decor.
    pub llama_decor: Option<LlamaDecor>,
    /// Vanilla `HappyGhastRenderer`'s `SimpleEquipmentLayer`: the body
    /// item's `happy_ghast_body` layers on the harness model.
    pub happy_ghast_harness: Option<ArmorRenderInfo>,
    pub happy_ghast: entity_model::HappyGhastAnims,
    /// Vanilla `StriderRenderer`'s `SimpleEquipmentLayer`: the saddle
    /// item's `strider_saddle` layers, adults only.
    pub saddle: Option<ArmorRenderInfo>,
    /// Vanilla `isVehicle`, `StriderRenderState.isRidden`.
    pub is_ridden: bool,
    pub bee: entity_model::BeeAnims,
    pub fox: entity_model::FoxAnims,
    /// Axolotl animator factors and baby animation clocks.
    pub axolotl: entity_model::AxolotlAnims,
    pub panda: entity_model::PandaAnims,
    pub armadillo: entity_model::ArmadilloAnims,
    pub goat: entity_model::GoatAnims,
    pub ender_dragon: entity_model::EnderDragonAnims,
    pub wither: entity_model::WitherAnims,
    pub parrot: entity_model::ParrotAnims,
    /// `DolphinRenderState.isMoving`.
    pub dolphin_moving: bool,
    pub turtle: entity_model::TurtleAnims,
    pub piglin: entity_model::PiglinAnims,
    pub illager: entity_model::IllagerAnims,
    pub guardian: entity_model::GuardianAnims,
    pub creaking: entity_model::CreakingAnims,
    pub warden: entity_model::WardenAnims,
    /// `ArrowRenderState.shake`: the landing quiver's remaining ticks.
    pub arrow_shake: f32,
    /// `EndCrystalRenderState.showsBottom`.
    pub crystal_shows_bottom: bool,
    /// The end crystal beam it draws
    /// (`EnderDragonRenderer.submitCrystalBeams`): where it starts,
    /// relative to the entity, and the way to its far end.
    pub crystal_beam: Option<(glam::Vec3, glam::Vec3)>,
    pub armor_stand: entity_model::ArmorStandPose,
    /// Iron golem countdowns; the punch one is partial-tick adjusted. The
    /// hoglin's and zoglin's headbutt (`attackAnimationRemainingTicks`) is
    /// the whole-tick punch countdown.
    pub golem_attack_ticks: f32,
    pub golem_offer_flower_ticks: u32,
    /// Base-model tint (wolf wet-shade grayscale); white for everyone else.
    pub base_tint: [f32; 4],
    /// Extra scale applied after the entity rotation (slime size + squish),
    /// shared by base and overlay draws.
    pub body_transform: Option<glam::Mat4>,
    /// Where a GUI box puts the entity, in its pixel space
    /// ([`EntityRenderer::draw_in_gui`]): before everything else.
    pub gui_pose: Option<glam::Mat4>,
    /// Interpolated entity age in ticks; drives the undead idle arm bob.
    pub age_in_ticks: f32,
    /// Arm-swing progress 0..1; drives the zombie attack swing.
    pub attack_time: f32,
    /// Skip frustum/distance culling: the 3rd-person self entity, which sits at
    /// the camera and must never blink out, and the dragon.
    pub skip_cull: bool,
    pub shadow: super::entity_shadow::ShadowCaster,
    /// The glowing outline's colour (vanilla `EntityRenderState.outlineColor`),
    /// when the entity draws one.
    pub outline_color: Option<u32>,
    /// Eternal: every section its box touches is hidden from the camera
    /// (Sodium `RenderSectionManager.isBoxVisible`), so the camera's pass
    /// skips it; shadow passes still draw it.
    pub occluded: bool,
    /// Eternal: the network id raytraced culling caches its answer under;
    /// `None` leaves the entity to the section test alone.
    pub cull_id: Option<i32>,
    pub visibility: Visibility,
    /// Vanilla `EntityRenderState.lightCoords`.
    pub light: LightLevels,
    /// `EntityRenderState.displayFireAnimation`: the box a burning entity's
    /// flames fit.
    pub flame: Option<crate::entity::dimensions::EntityDimensions>,
    pub pack_shadow: PackShadow,
    /// Eternal: the random texture it chose for each of its kind's
    /// randomised textures (`optifine_entity::EntityChoices`).
    pub etf_choices: Option<Arc<[u8]>>,
    /// Eternal: what custom model animations read besides the rest.
    pub cem_live: crate::renderer::optifine_entity::anim::CemLive,
}

/// Everything inert: mob-family animation inputs zeroed, no overlays, white
/// tint. Construction sites spell out only the fields that apply to them.
impl EntityRenderInfo {
    /// `swingAnimation`: `attack_time`, which rests at 1 between swings, as
    /// 0 then.
    fn swing_animation(&self) -> f32 {
        if self.attack_time < 1.0 {
            self.attack_time
        } else {
            0.0
        }
    }
}

impl Default for EntityRenderInfo {
    fn default() -> Self {
        Self {
            position: Position::new(0.0, 0.0, 0.0),
            head_x_rot_deg: 0.0,
            head_y_rot_deg: 0.0,
            body_y_rot_deg: 0.0,
            is_sleeping: false,
            sleeping_direction: None,
            sleeping_eye_height: crate::player::STANDING_EYE_HEIGHT,
            is_baby: false,
            skin_parts: 0,
            is_crouching: false,
            fall_flying: None,
            elytra_rot: glam::Vec3::ZERO,
            walk_anim_pos: 0.0,
            walk_anim_speed: 0.0,
            entity_kind: EntityKind::Player,
            player_uuid: None,
            armor: Default::default(),
            held_items: Default::default(),
            head_item: None,
            fishing_arm: None,
            layer_block: None,
            variant_index: 0,
            overlay_tints: [None; MAX_OVERLAYS],
            overlay_variants: [0; MAX_OVERLAYS],
            is_unhappy: false,
            head_y_offset: 0.0,
            head_x_rot_deg_override: None,
            has_red_overlay: false,
            white_overlay_progress: 0.0,
            rowing_time_left: 0.0,
            rowing_time_right: 0.0,
            death_time: 0.0,
            aggressive: false,
            flap: 0.0,
            flap_speed: 0.0,
            is_creepy: false,
            is_converting: false,
            main_hand: None,
            writing_book: false,
            nose_wobble_speed: 0.0,
            is_sitting: false,
            is_passenger: false,
            is_sprinting: false,
            is_angry: false,
            tail_angle: 0.0,
            head_roll_angle: 0.0,
            shake_anim: 0.0,
            lie_down_amount: 0.0,
            lie_down_amount_tail: 0.0,
            relax_state_one_amount: 0.0,
            hop_elapsed_secs: None,
            eat_anim: 0.0,
            stand_anim: 0.0,
            feeding_anim: 0.0,
            animate_tail: false,
            is_in_water: false,
            tentacle_angle: 0.0,
            squish: 0.0,
            bat_resting: false,
            bat_elapsed_secs: None,
            sniffer: entity_model::SnifferAnims::default(),
            allay: entity_model::AllayAnims::default(),
            copper_golem: entity_model::CopperGolemAnims::default(),
            llama_decor: None,
            happy_ghast_harness: None,
            happy_ghast: entity_model::HappyGhastAnims::default(),
            saddle: None,
            is_ridden: false,
            bee: entity_model::BeeAnims::default(),
            fox: entity_model::FoxAnims::default(),
            axolotl: entity_model::AxolotlAnims::default(),
            panda: entity_model::PandaAnims::default(),
            armadillo: entity_model::ArmadilloAnims::default(),
            goat: entity_model::GoatAnims::default(),
            ender_dragon: entity_model::EnderDragonAnims::default(),
            wither: entity_model::WitherAnims::default(),
            parrot: entity_model::ParrotAnims::default(),
            dolphin_moving: false,
            turtle: entity_model::TurtleAnims::default(),
            piglin: entity_model::PiglinAnims::default(),
            illager: entity_model::IllagerAnims::default(),
            guardian: entity_model::GuardianAnims::default(),
            creaking: entity_model::CreakingAnims::default(),
            warden: entity_model::WardenAnims::default(),
            arrow_shake: 0.0,
            crystal_shows_bottom: true,
            crystal_beam: None,
            armor_stand: Default::default(),
            golem_attack_ticks: 0.0,
            golem_offer_flower_ticks: 0,
            base_tint: WHITE_TINT,
            body_transform: None,
            gui_pose: None,
            age_in_ticks: 0.0,
            attack_time: 0.0,
            skip_cull: false,
            outline_color: None,
            occluded: false,
            cull_id: None,
            visibility: Visibility::Visible,
            shadow: Default::default(),
            light: LightLevels::FULL_BRIGHT,
            flame: None,
            pack_shadow: PackShadow::Entity,
            etf_choices: None,
            cem_live: Default::default(),
        }
    }
}

/// What an entity is to a shader pack's shadow pass (Iris's `ShadowRenderer`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PackShadow {
    /// Cast with the pack's `shadowEntities`.
    #[default]
    Entity,
    /// The local player or its vehicle, cast with `shadowEntities` or
    /// `shadowPlayer`.
    Player,
    /// The local player in first person: a [`Self::Player`] the camera
    /// doesn't draw.
    FirstPersonPlayer,
    /// A spectator player, which casts none.
    Spectator,
}

/// Vanilla `isInvisible` with `isInvisibleToPlayer`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Visible,
    /// Invisible, but the viewer sees through it: a spectator, or a teammate
    /// whose team sees friendly invisibles.
    Seen,
    /// Invisible to the viewer.
    Hidden,
}

/// Where [`EntityRenderer::draw`] draws: for the camera, into a shader
/// pack's shadow map, or in a GUI box.
#[derive(Clone, Copy, PartialEq)]
pub enum DrawTarget {
    Camera,
    Shadow(super::shaderpack::ShadowCasters),
    Gui,
}

/// Vanilla's `0x26` alpha on a `Seen` mob's body.
const SEEN_ALPHA: f32 = 38.0 / 255.0;

/// How an overlay layer is blended. Base/baby variants are always `Opaque`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OverlayKind {
    /// Cutout, depth-writing — sheep wool and all base models.
    Opaque,
    /// `Opaque` with backface culling (vanilla `entityCutoutCull`) — meshes
    /// with coplanar zero-depth quads (bat wings).
    OpaqueCulled,
    /// Translucent, depth-writing — the slime shell (vanilla
    /// `entityTranslucent`; the alpha lives in the texture).
    BodyTranslucent,
    /// Translucent, full-bright, depth-write off — spider glowing eyes.
    EyesTranslucent,
    /// Additive, full-bright, depth-writing, scrolling UV — charged creeper
    /// swirl.
    SwirlAdditive,
    /// Depth only, no colour: a boat's water patch (`RenderTypes.waterMask`),
    /// which keeps water out of its hull.
    WaterMask,
}

pub struct EntityRenderer {
    /// Eternal: the last draw's instance list and part transforms, kept for
    /// their allocations.
    scratch_instances: Instances,
    transform_pool: Vec<Vec<glam::Mat4>>,
    /// Eternal: this frame's mob animations, by `EntityRenderInfo` address,
    /// for the mobs whose held or worn items were posed first
    /// (`part_frames`), so the body's draw doesn't evaluate the rig again.
    /// Cleared by [`Self::begin_frame`].
    anim_memo: std::sync::Mutex<Vec<(usize, entity_model::PartAnim)>>,
    pipeline: rhi::backend::RenderPipeline,
    /// Opaque with backface culling — bat wings.
    culled_pipeline: rhi::backend::RenderPipeline,
    translucent_culled_pipeline: rhi::backend::RenderPipeline,
    /// Translucent, depth-writing — slime shell.
    body_translucent_pipeline: rhi::backend::RenderPipeline,
    /// Translucent, depth-write off — spider eyes.
    eyes_pipeline: rhi::backend::RenderPipeline,
    /// Additive, depth-writing — charged-creeper energy swirl.
    swirl_pipeline: rhi::backend::RenderPipeline,
    /// Depth only — boat water patches.
    water_mask_pipeline: rhi::backend::RenderPipeline,
    /// This frame's water patches, drawn just before translucent terrain.
    water_mask_records: Vec<DrawRecord>,
    /// Glowing outlines into the outline target, unculled then culled.
    outline_pipelines: [rhi::backend::RenderPipeline; 2],
    /// This frame's outline draws, paired with `outline_pipelines`.
    outline_records: [Vec<DrawRecord>; 2],
    /// This frame's [`PackLayer`] draws, kept for their own pack passes.
    pack_layers: [Vec<DrawRecord>; PackLayer::ALL.len()],
    /// The instances this frame's buffer holds.
    instance_count: usize,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    texture_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    camera_buffers: Vec<rhi::backend::Buffer>,
    /// The shared [`Lightmap`]'s group, set 2.
    lightmap_set: rhi::backend::BindGroup,
    /// The shader pack program being drawn through: `gbuffers_entities`
    /// in `draw`, which keeps the [`PackLayer`]s for their own programs, or
    /// a shadow one, which draws every layer. The texture binds at set 3.
    pub pack_binding: Option<super::shaderpack::PackBinding>,
    /// Eternal: the pack program's sampler sets for textures with LabPBR
    /// maps, by normal map; set before a pack layer draws.
    pub pack_pbr_sets: Vec<(rhi::backend::TextureHandle, rhi::backend::BindGroup)>,
    /// Per-instance vertex buffer (bound at binding 1), one per frame in
    /// flight.
    instance_buffers: Vec<rhi::backend::Buffer>,
    /// The same for a shader pack's shadow pass, which draws first.
    shadow_instance_buffers: Vec<rhi::backend::Buffer>,
    /// The camera and instances for an entity drawn in a GUI box
    /// ([`Self::draw_in_gui`]).
    gui_camera_sets: Vec<rhi::backend::BindGroup>,
    gui_camera_buffers: Vec<rhi::backend::Buffer>,
    gui_instance_buffers: Vec<rhi::backend::Buffer>,
    texture_sampler: rhi::backend::Sampler,
    /// REPEAT-wrap sampler for the scrolling swirl overlay.
    texture_sampler_repeat: rhi::backend::Sampler,
    // Eternal: quick-hashed, looked up per drawn entity each frame.
    mobs: crate::world::light::fast_hash::Map<EntityKind, MobEntry>,
    armor_assets: HashMap<String, ArmorAsset>,
    armor_meshes: ArmorMeshes,
    player_skins: crate::world::light::fast_hash::Map<uuid::Uuid, PlayerSkinTexture>,
    /// Eternal: the pack's entity features.
    features: features::FeatureState,
}

#[cfg(test)]
mod tests {
    use pomme_item::ItemStack;
    use pomme_item::components::{DyedColor, EquipmentSlot, Equippable};
    use pomme_registry::builtin::ItemKind;

    use super::{
        ArmorDye, EquipmentClientInfoJson, OverlayKind, Route, Visibility, armor_layer_defs,
        armor_render_info, body_route, layer_route,
    };

    /// `LlamaDecorLayer` takes any equippable asset, whatever its slot.
    #[test]
    fn equipment_render_info_ignores_the_equippable_slot() {
        let carpet = ItemStack::new(ItemKind::LightBlueCarpet, 1);
        let info = super::equipment_render_info(&carpet).expect("carpets have an asset");
        assert_eq!(&*info.asset_id, "minecraft:light_blue_carpet");
        let helmet = ItemStack::new(ItemKind::DiamondHelmet, 1);
        assert_eq!(
            &*super::equipment_render_info(&helmet).unwrap().asset_id,
            "minecraft:diamond"
        );
        assert!(super::equipment_render_info(&ItemStack::new(ItemKind::Stone, 1)).is_none());
    }

    /// The trader llama's decor resolves through its `llama_body` layer
    /// like a carpet's.
    #[test]
    fn llama_body_layers_resolve_their_own_texture_dir() {
        let info: EquipmentClientInfoJson = serde_json::from_str(
            r#"{"layers":{"llama_body":[{"texture":"minecraft:trader_llama"}]}}"#,
        )
        .expect("valid equipment fixture");
        let layers = armor_layer_defs(&info.layers["llama_body"], "llama_body");
        assert_eq!(
            layers[0].texture_key,
            crate::resources::resource_id!(
                "minecraft:textures/entity/equipment/llama_body/trader_llama.png"
            )
        );
        assert_eq!(layers[0].dye, ArmorDye::None);
    }

    fn invisible(visibility: Visibility, glowing: bool) -> EntityRenderInfo {
        EntityRenderInfo {
            visibility,
            outline_color: glowing.then_some(0xFFFFFF),
            ..Default::default()
        }
    }

    #[test]
    fn invisible_bodies_route_like_get_render_type() {
        assert_eq!(
            body_route(&invisible(Visibility::Visible, false)),
            Route::Draw
        );
        assert_eq!(
            body_route(&invisible(Visibility::Seen, true)),
            Route::Translucent
        );
        assert_eq!(
            body_route(&invisible(Visibility::Hidden, true)),
            Route::OutlineOnly
        );
        assert_eq!(
            body_route(&invisible(Visibility::Hidden, false)),
            Route::Skip
        );
    }

    #[test]
    fn invisible_layers_hide_but_eyes_stay_and_wool_outlines() {
        let hidden = invisible(Visibility::Hidden, true);
        let seen = invisible(Visibility::Seen, false);
        assert_eq!(
            layer_route(&hidden, OverlayKind::Opaque, false),
            Route::Skip
        );
        assert_eq!(layer_route(&seen, OverlayKind::Opaque, false), Route::Skip);
        assert_eq!(
            layer_route(&hidden, OverlayKind::EyesTranslucent, false),
            Route::Draw
        );
        assert_eq!(
            layer_route(&hidden, OverlayKind::SwirlAdditive, false),
            Route::Draw
        );
        assert_eq!(
            layer_route(&hidden, OverlayKind::Opaque, true),
            Route::OutlineOnly
        );
        assert_eq!(
            layer_route(&seen, OverlayKind::BodyTranslucent, true),
            Route::Skip
        );
        assert_eq!(
            layer_route(
                &invisible(Visibility::Visible, false),
                OverlayKind::Opaque,
                false
            ),
            Route::Draw
        );
    }

    #[test]
    fn armor_render_info_uses_equippable_slot_asset_and_dye() {
        let diamond = ItemStack::new(ItemKind::DiamondHelmet, 1);
        let diamond_info = armor_render_info(Some(&diamond), EquipmentSlot::Head)
            .expect("diamond helmet should expose its default equippable asset");
        assert_eq!(&*diamond_info.asset_id, "minecraft:diamond");
        assert_eq!(diamond_info.dyed_color, None);
        assert!(armor_render_info(Some(&diamond), EquipmentSlot::Chest).is_none());

        let leather =
            ItemStack::new(ItemKind::LeatherChestplate, 1).with(&DyedColor { rgb: 0x12_34_56 });
        let leather_info = armor_render_info(Some(&leather), EquipmentSlot::Chest)
            .expect("leather chestplate should expose its default equippable asset");
        assert_eq!(&*leather_info.asset_id, "minecraft:leather");
        assert_eq!(leather_info.dyed_color, Some(0x12_34_56));
    }

    #[test]
    fn armor_render_info_respects_explicit_equippable_removal() {
        let stripped = ItemStack::new(ItemKind::DiamondHelmet, 1).without::<Equippable>();
        assert!(armor_render_info(Some(&stripped), EquipmentSlot::Head).is_none());
    }

    #[test]
    fn equipment_layers_preserve_order_dye_defaults_and_resource_ids() {
        let info: EquipmentClientInfoJson = serde_json::from_str(
            r#"{
                "layers": {
                    "humanoid": [
                        {"texture":"minecraft:leather","dyeable":{"color_when_undyed":10511680}},
                        {"texture":"example:overlay"}
                    ]
                }
            }"#,
        )
        .expect("valid equipment fixture");
        let layers = armor_layer_defs(&info.layers["humanoid"], "humanoid");
        assert_eq!(layers.len(), 2);
        assert_eq!(
            layers[0].texture_key,
            crate::resources::resource_id!(
                "minecraft:textures/entity/equipment/humanoid/leather.png"
            )
        );
        assert_eq!(
            layers[0].dye,
            ArmorDye::Dyeable {
                color_when_undyed: Some(0xA0_65_40)
            }
        );
        assert_eq!(
            layers[1].texture_key,
            crate::resources::resource_id!(
                "example:textures/entity/equipment/humanoid/overlay.png"
            )
        );
        assert_eq!(layers[1].dye, ArmorDye::None);
    }

    use pomme_registry::builtin::EntityKind;

    use super::{EntityRenderInfo, EntityRenderer, FallFlyingPose, PLAYER_MODEL_SCALE};

    #[test]
    fn the_overlay_reads_the_hurt_row_then_the_white_row() {
        let info = |hurt| EntityRenderInfo {
            has_red_overlay: hurt,
            ..EntityRenderInfo::default()
        };
        // No white overlay leaves the base colour whole.
        assert_eq!(
            super::overlay_color(&info(false), 0.0),
            [1.0, 1.0, 1.0, 1.0]
        );
        // `OverlayTexture`'s u 15: a quarter of the base colour survives.
        assert_eq!(
            super::overlay_color(&info(false), 1.0),
            [1.0, 1.0, 1.0, 63.0 / 255.0]
        );
        // The hurt row is red whatever the white overlay's progress.
        assert_eq!(super::overlay_color(&info(true), 1.0), super::HURT_OVERLAY);
    }

    #[test]
    fn player_matrix_applies_vanilla_avatar_scale() {
        let player = EntityRenderInfo {
            entity_kind: EntityKind::Player,
            ..Default::default()
        };
        let player_matrix = EntityRenderer::entity_matrix(&player, glam::DVec3::ZERO);
        assert!((player_matrix.x_axis.truncate().length() - PLAYER_MODEL_SCALE).abs() < 1e-6);
        assert!((player_matrix.y_axis.truncate().length() - PLAYER_MODEL_SCALE).abs() < 1e-6);
        assert!((player_matrix.z_axis.truncate().length() - PLAYER_MODEL_SCALE).abs() < 1e-6);

        let zombie = EntityRenderInfo {
            entity_kind: EntityKind::Zombie,
            ..Default::default()
        };
        let zombie_matrix = EntityRenderer::entity_matrix(&zombie, glam::DVec3::ZERO);
        assert!((zombie_matrix.x_axis.truncate().length() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn sleeping_player_matrix_uses_bed_facing_and_standing_eye_offset() {
        use crate::entity::components::Position;
        use crate::world::block::BedDirection;

        let cases = [
            BedDirection::North,
            BedDirection::South,
            BedDirection::West,
            BedDirection::East,
        ];
        for direction in cases {
            let info = EntityRenderInfo {
                position: Position::new(10.0, 64.6875, -4.5),
                is_sleeping: true,
                sleeping_direction: Some(direction),
                sleeping_eye_height: 1.62,
                entity_kind: EntityKind::Player,
                ..Default::default()
            };
            let matrix = EntityRenderer::entity_matrix(&info, glam::DVec3::ZERO);
            let (step_x, step_z) = direction.step();
            let translation = matrix.w_axis.truncate();
            let expected_translation =
                glam::Vec3::new(10.0 - step_x * 1.52, 64.6875, -4.5 - step_z * 1.52);
            assert!(
                translation.abs_diff_eq(expected_translation, 1e-5),
                "sleeping translation mismatch for {direction:?}: {translation:?} != {expected_translation:?}"
            );

            let model_up = matrix.y_axis.truncate().normalize();
            let expected_axis = glam::Vec3::new(step_x, 0.0, step_z);
            assert!(
                model_up.abs_diff_eq(expected_axis, 1e-5),
                "sleeping body axis mismatch for {direction:?}: {model_up:?} != {expected_axis:?}"
            );
        }

        let baby_villager = EntityRenderInfo {
            position: Position::new(0.5, 64.6875, 0.5),
            is_sleeping: true,
            sleeping_direction: Some(BedDirection::South),
            sleeping_eye_height: 0.63,
            entity_kind: EntityKind::Villager,
            is_baby: true,
            ..Default::default()
        };
        let matrix = EntityRenderer::entity_matrix(&baby_villager, glam::DVec3::ZERO);
        assert!(
            matrix
                .w_axis
                .truncate()
                .abs_diff_eq(glam::Vec3::new(0.5, 64.6875, 0.5 - 0.53), 1e-5)
        );
    }

    #[test]
    fn dying_sleeper_takes_the_death_fall_not_the_bed_rotation() {
        use crate::entity::components::Position;
        use crate::world::block::BedDirection;

        let info = EntityRenderInfo {
            position: Position::new(2.0, 3.0, 4.0),
            is_sleeping: true,
            sleeping_direction: Some(BedDirection::North),
            sleeping_eye_height: 1.62,
            death_time: 5.0,
            entity_kind: EntityKind::Player,
            ..Default::default()
        };
        let actual = EntityRenderer::entity_matrix(&info, glam::DVec3::ZERO);
        // The bed offset still applies (`submit`), then only the death fall.
        let expected = glam::Mat4::from_translation(glam::Vec3::new(2.0, 3.0, 4.0 + 1.52))
            * glam::Mat4::from_rotation_z(
                crate::renderer::pipelines::entity_renderer::death_fall_degrees(
                    5.0,
                    EntityKind::Player,
                )
                .to_radians(),
            )
            * glam::Mat4::from_scale(glam::Vec3::splat(PLAYER_MODEL_SCALE));
        for (a, b) in actual
            .to_cols_array()
            .into_iter()
            .zip(expected.to_cols_array())
        {
            assert!((a - b).abs() < 1e-5, "{a} != {b}");
        }
    }

    #[test]
    fn sleeping_matrix_falls_back_to_body_yaw_without_bed_direction() {
        use crate::entity::components::Position;

        let info = EntityRenderInfo {
            position: Position::new(2.0, 3.0, 4.0),
            body_y_rot_deg: 37.0,
            is_sleeping: true,
            sleeping_direction: None,
            entity_kind: EntityKind::Player,
            ..Default::default()
        };
        let actual = EntityRenderer::entity_matrix(&info, glam::DVec3::ZERO);
        let expected = glam::Mat4::from_translation(glam::Vec3::new(2.0, 3.0, 4.0))
            * glam::Mat4::from_rotation_y(37.0_f32.to_radians())
            * glam::Mat4::from_rotation_z(90.0_f32.to_radians())
            * glam::Mat4::from_rotation_y(270.0_f32.to_radians())
            * glam::Mat4::from_scale(glam::Vec3::splat(PLAYER_MODEL_SCALE));
        for (a, b) in actual
            .to_cols_array()
            .into_iter()
            .zip(expected.to_cols_array())
        {
            assert!((a - b).abs() < 1e-5, "{a} != {b}");
        }
    }

    #[test]
    fn death_fall_matches_vanilla_boundaries_and_flip_overrides() {
        use pomme_registry::builtin::EntityKind;

        assert_eq!(super::death_fall_degrees(0.0, EntityKind::Zombie), 0.0);
        assert_eq!(super::death_fall_degrees(1.0, EntityKind::Zombie), 0.0);
        assert!(
            (super::death_fall_degrees(6.0, EntityKind::Zombie) - (0.4_f32.sqrt() * 90.0)).abs()
                < 1e-5
        );
        assert_eq!(super::death_fall_degrees(20.0, EntityKind::Zombie), 90.0);
        assert_eq!(super::death_fall_degrees(200.0, EntityKind::Zombie), 90.0);

        for kind in [
            EntityKind::Spider,
            EntityKind::CaveSpider,
            EntityKind::Endermite,
            EntityKind::Silverfish,
        ] {
            assert_eq!(
                super::death_fall_degrees(20.0, kind),
                180.0,
                "vanilla renderer override must use a 180-degree death flip for {kind:?}"
            );
        }
        for kind in [EntityKind::Squid, EntityKind::GlowSquid] {
            assert_eq!(
                super::death_fall_degrees(20.0, kind),
                0.0,
                "Vanilla SquidRenderer bypasses LivingEntityRenderer.setupRotations for {kind:?}"
            );
        }
    }

    /// Bakes every mob model; `generate_cube_vertices`' UV seam
    /// `debug_assert!` fires for any mesh that straddles its sheet.
    #[test]
    fn all_mob_meshes_bake() {
        super::mob_definitions();
    }

    #[test]
    fn a_glide_ramps_in_over_ten_ticks() {
        let pose = |ticks| {
            FallFlyingPose::new(ticks, 0.0, (0.0, 0.0), glam::DVec3::ZERO, glam::DVec3::ZERO)
        };
        assert_eq!(pose(5).scale(), 0.25);
        assert_eq!(pose(10).scale(), 1.0);
        assert_eq!(pose(40).scale(), 1.0);
    }

    #[test]
    fn a_glider_turns_from_its_look_to_its_motion() {
        let south = glam::DVec3::new(0.0, -0.1, 1.0);
        let east = glam::DVec3::new(1.0, -0.1, 0.0);
        // Looking south (yaw 0): moving south is no turn, `Math.signum(0)`.
        let along = FallFlyingPose::new(0, 0.0, (0.0, 0.0), south, south);
        assert_eq!(along.y_rot, Some(0.0));
        let across = FallFlyingPose::new(0, 0.0, (0.0, 0.0), east, east);
        assert!((across.y_rot.unwrap() - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        // Looking straight down there's no horizontal look to turn from.
        assert_eq!(
            FallFlyingPose::new(0, 0.0, (90.0, 0.0), south, south).y_rot,
            None
        );
        // The motion eases from last tick's.
        let halfway = FallFlyingPose::new(0, 0.5, (0.0, 0.0), south, east);
        assert!((halfway.y_rot.unwrap() - std::f32::consts::FRAC_PI_4).abs() < 1e-3);
    }

    #[test]
    fn a_fast_glider_swings_its_limbs_slower() {
        let pose = |v: glam::DVec3| FallFlyingPose::new(0, 0.0, (0.0, 0.0), v, v).speed_value;
        assert_eq!(pose(glam::DVec3::new(0.0, 0.0, 0.3)), 1.0);
        // (0.4 / 0.2) cubed.
        assert_eq!(pose(glam::DVec3::new(0.0, 0.0, 0.4_f64.sqrt())), 8.0);
    }
}
