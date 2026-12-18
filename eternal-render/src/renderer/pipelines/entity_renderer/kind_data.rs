//! Eternal: the parts of an [`EntityRenderInfo`] only some entities fill,
//! kept out of the record every entity carries. A frame builds and copies
//! one record per entity; at 1,968 bytes a busy lobby's 321 of them were
//! 630 KB copied and walked before any drawing.
//!
//! [`KindData`] holds what one family of mobs adds to its render state
//! (vanilla's per-renderer `extractRenderState` fields), inline but for the
//! two big ones. [`BodyLayers`] holds the base tint, body transform and
//! overlay layers, boxed only when an entity has any. Reads go through
//! accessors on [`EntityRenderInfo`] that give the old defaults for any
//! other entity, so every reader sees what it saw before.

use std::sync::OnceLock;

use super::{ArmorRenderInfo, EntityRenderInfo, LlamaDecor, MAX_OVERLAYS, WHITE_TINT};
use crate::renderer::entity_model;

/// An entity's worn armor, indexed like [`super::ARMOR_SLOTS`].
pub type ArmorSet = [Option<ArmorRenderInfo>; 4];

/// What a mob family's renderer adds to its render state. One family per
/// entity, so one variant; any other entity reads each field's default.
#[derive(Clone, Default)]
pub enum KindData {
    #[default]
    None,
    /// `ArmorStandRenderState`'s pose and flags.
    ArmorStand(entity_model::ArmorStandPose),
    /// `ChickenRenderState.flap` and `flapSpeed`, interpolated; the
    /// phantom's wing clock rides `flap`.
    Flap {
        flap: f32,
        flap_speed: f32,
    },
    /// Vanilla `SlimeRenderState.squish` (the magma cube), interpolated.
    Squish(f32),
    Allay(entity_model::AllayAnims),
    CopperGolem(entity_model::CopperGolemAnims),
    /// The witch's per-entity nose-wobble rate.
    Witch {
        nose_wobble_speed: f32,
    },
    Wolf(WolfData),
    Cat(CatData),
    /// Horses, donkeys, mules and the undead horses.
    Equine(EquineData),
    /// `PolarBear.getStandingAnimationScale`.
    PolarBear {
        stand_anim: f32,
    },
    /// The saddle and body armour of a pig, camel, nautilus or strider.
    Saddled(Tack),
    /// Llama carpet or trader decor.
    Llama(Option<LlamaDecor>),
    /// Squid tentacle stroke angle, interpolated.
    Squid {
        tentacle_angle: f32,
    },
    /// The bat's fly/rest animation clock.
    Bat {
        elapsed_secs: Option<f32>,
    },
    /// The rabbit's hop keyframe clock, seconds since the hop started.
    Rabbit {
        hop_elapsed_secs: Option<f32>,
    },
    /// Iron golem countdowns; the punch one is partial-tick adjusted. The
    /// hoglin's and zoglin's headbutt (`attackAnimationRemainingTicks`) is
    /// the whole-tick punch countdown.
    Golem {
        attack_ticks: f32,
        offer_flower_ticks: u32,
    },
    Armadillo(entity_model::ArmadilloAnims),
    Goat(entity_model::GoatAnims),
    /// `DolphinRenderState.isMoving`.
    Dolphin {
        moving: bool,
    },
    Turtle(entity_model::TurtleAnims),
    Bee(entity_model::BeeAnims),
    Fox(entity_model::FoxAnims),
    /// Axolotl animator factors and baby animation clocks.
    Axolotl(entity_model::AxolotlAnims),
    Panda(entity_model::PandaAnims),
    /// Boxed: its flight history alone is about 400 bytes.
    EnderDragon(Box<DragonData>),
    Warden(entity_model::WardenAnims),
    Creaking(entity_model::CreakingAnims),
    Wither(entity_model::WitherAnims),
    HappyGhast {
        anims: entity_model::HappyGhastAnims,
        /// Vanilla `HappyGhastRenderer`'s `SimpleEquipmentLayer`: the body
        /// item's `happy_ghast_body` layers on the harness model.
        harness: Option<ArmorRenderInfo>,
    },
    Piglin(entity_model::PiglinAnims),
    Illager(entity_model::IllagerAnims),
    Parrot(entity_model::ParrotAnims),
    /// Sniffer search flag + its five animation clocks.
    Sniffer(entity_model::SnifferAnims),
    /// Boxed: three f64 vectors of look and a beam.
    Guardian(Box<entity_model::GuardianAnims>),
    EndCrystal {
        /// `EndCrystalRenderState.showsBottom`.
        shows_bottom: bool,
        beam: Option<(glam::Vec3, glam::Vec3)>,
    },
    /// `ArrowRenderState.shake`: the landing quiver's remaining ticks.
    Arrow {
        shake: f32,
    },
    /// The sheep's grass-eating head dip (`Sheep.getHeadEatPositionScale`
    /// and `getHeadEatAngleScale`).
    Sheep {
        head_y_offset: f32,
        head_x_rot_deg_override: Option<f32>,
    },
}

/// The saddle slot's item, drawn by the strider's, pig's and equines'
/// `SimpleEquipmentLayer`s (adults only), and the body slot's horse, wolf or
/// nautilus armour.
#[derive(Clone, Default)]
pub struct Tack {
    pub saddle: Option<ArmorRenderInfo>,
    pub body_armor: Option<ArmorRenderInfo>,
}

#[derive(Clone, Default)]
pub struct WolfData {
    /// Anger: the angry face texture is picked upstream; this pins the tail.
    pub is_angry: bool,
    /// Vanilla `getTailAngle`, radians.
    pub tail_angle: f32,
    /// Beg head tilt, radians, interpolated.
    pub head_roll_angle: f32,
    /// Wet-shake progress 0..2, interpolated.
    pub shake_anim: f32,
    /// `WolfArmorLayer`'s body armour.
    pub body_armor: Option<ArmorRenderInfo>,
}

/// Cat lie-down / relax springs, interpolated.
#[derive(Clone, Copy, Default)]
pub struct CatData {
    pub lie_down_amount: f32,
    pub lie_down_amount_tail: f32,
    pub relax_state_one_amount: f32,
}

/// Equine grass-eat / rear-up / feeding springs, interpolated, the tail
/// swish (client-local RNG counter) and what it wears.
#[derive(Clone, Default)]
pub struct EquineData {
    pub eat_anim: f32,
    pub stand_anim: f32,
    pub feeding_anim: f32,
    pub animate_tail: bool,
    pub tack: Tack,
}

#[derive(Clone, Default)]
pub struct DragonData {
    pub anims: entity_model::EnderDragonAnims,
    /// The end crystal beam it draws
    /// (`EnderDragonRenderer.submitCrystalBeams`): where it starts,
    /// relative to the entity, and the way to its far end.
    pub crystal_beam: Option<(glam::Vec3, glam::Vec3)>,
}

/// An entity's base tint, body transform and overlay layers.
#[derive(Clone)]
pub struct BodyLayers {
    pub overlay_tints: [Option<[f32; 4]>; MAX_OVERLAYS],
    /// Per-slot overlay texture variant (villager type/profession/level).
    pub overlay_variants: [u32; MAX_OVERLAYS],
    /// Base-model tint (wolf wet-shade grayscale); white for everyone else.
    pub base_tint: [f32; 4],
    /// Extra transform applied after the entity rotation (slime size +
    /// squish), shared by base and overlay draws.
    pub body_transform: Option<glam::Mat4>,
}

impl BodyLayers {
    /// No overlays, a white tint, no transform: what most entities have.
    pub const NONE: Self = Self {
        overlay_tints: [None; MAX_OVERLAYS],
        overlay_variants: [0; MAX_OVERLAYS],
        base_tint: WHITE_TINT,
        body_transform: None,
    };

    /// Boxed for an [`EntityRenderInfo`], or `None` when it's all defaults,
    /// which reads the same and allocates nothing.
    pub fn boxed(self) -> Option<Box<Self>> {
        let plain = self.overlay_tints == Self::NONE.overlay_tints
            && self.overlay_variants == Self::NONE.overlay_variants
            && self.base_tint == WHITE_TINT
            && self.body_transform.is_none();
        (!plain).then(|| Box::new(self))
    }
}

/// The shared default a non-dragon reads.
fn no_dragon() -> &'static entity_model::EnderDragonAnims {
    static DEFAULT: OnceLock<entity_model::EnderDragonAnims> = OnceLock::new();
    DEFAULT.get_or_init(Default::default)
}

/// The shared default a non-guardian reads.
fn no_guardian() -> &'static entity_model::GuardianAnims {
    static DEFAULT: OnceLock<entity_model::GuardianAnims> = OnceLock::new();
    DEFAULT.get_or_init(Default::default)
}

static NO_ARMOR: ArmorSet = [None, None, None, None];
static NO_LAYERS: BodyLayers = BodyLayers::NONE;

/// Each accessor gives the field's value for the family that has it and the
/// old default (the `Default` of the old field) for every other entity.
impl EntityRenderInfo {
    /// Indexed like [`super::ARMOR_SLOTS`].
    pub fn armor(&self) -> &ArmorSet {
        self.armor.as_deref().unwrap_or(&NO_ARMOR)
    }

    fn layers(&self) -> &BodyLayers {
        self.body.as_deref().unwrap_or(&NO_LAYERS)
    }

    pub fn overlay_tints(&self) -> &[Option<[f32; 4]>; MAX_OVERLAYS] {
        &self.layers().overlay_tints
    }

    pub fn overlay_variants(&self) -> &[u32; MAX_OVERLAYS] {
        &self.layers().overlay_variants
    }

    pub fn base_tint(&self) -> [f32; 4] {
        self.layers().base_tint
    }

    pub fn body_transform(&self) -> Option<glam::Mat4> {
        self.layers().body_transform
    }

    pub fn armor_stand(&self) -> entity_model::ArmorStandPose {
        match &self.kind_data {
            KindData::ArmorStand(pose) => *pose,
            _ => Default::default(),
        }
    }

    pub fn flap(&self) -> f32 {
        match &self.kind_data {
            KindData::Flap { flap, .. } => *flap,
            _ => 0.0,
        }
    }

    pub fn flap_speed(&self) -> f32 {
        match &self.kind_data {
            KindData::Flap { flap_speed, .. } => *flap_speed,
            _ => 0.0,
        }
    }

    pub fn squish(&self) -> f32 {
        match &self.kind_data {
            KindData::Squish(squish) => *squish,
            _ => 0.0,
        }
    }

    pub fn allay(&self) -> entity_model::AllayAnims {
        match &self.kind_data {
            KindData::Allay(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn copper_golem(&self) -> entity_model::CopperGolemAnims {
        match &self.kind_data {
            KindData::CopperGolem(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn nose_wobble_speed(&self) -> f32 {
        match &self.kind_data {
            KindData::Witch { nose_wobble_speed } => *nose_wobble_speed,
            _ => 0.0,
        }
    }

    fn wolf(&self) -> Option<&WolfData> {
        match &self.kind_data {
            KindData::Wolf(wolf) => Some(wolf),
            _ => None,
        }
    }

    pub fn is_angry(&self) -> bool {
        self.wolf().is_some_and(|wolf| wolf.is_angry)
    }

    pub fn tail_angle(&self) -> f32 {
        self.wolf().map_or(0.0, |wolf| wolf.tail_angle)
    }

    pub fn head_roll_angle(&self) -> f32 {
        self.wolf().map_or(0.0, |wolf| wolf.head_roll_angle)
    }

    pub fn shake_anim(&self) -> f32 {
        self.wolf().map_or(0.0, |wolf| wolf.shake_anim)
    }

    fn cat(&self) -> CatData {
        match &self.kind_data {
            KindData::Cat(cat) => *cat,
            _ => CatData::default(),
        }
    }

    pub fn lie_down_amount(&self) -> f32 {
        self.cat().lie_down_amount
    }

    pub fn lie_down_amount_tail(&self) -> f32 {
        self.cat().lie_down_amount_tail
    }

    pub fn relax_state_one_amount(&self) -> f32 {
        self.cat().relax_state_one_amount
    }

    fn equine(&self) -> Option<&EquineData> {
        match &self.kind_data {
            KindData::Equine(equine) => Some(equine),
            _ => None,
        }
    }

    pub fn eat_anim(&self) -> f32 {
        self.equine().map_or(0.0, |equine| equine.eat_anim)
    }

    pub fn stand_anim(&self) -> f32 {
        match &self.kind_data {
            KindData::Equine(equine) => equine.stand_anim,
            KindData::PolarBear { stand_anim } => *stand_anim,
            _ => 0.0,
        }
    }

    pub fn feeding_anim(&self) -> f32 {
        self.equine().map_or(0.0, |equine| equine.feeding_anim)
    }

    pub fn animate_tail(&self) -> bool {
        self.equine().is_some_and(|equine| equine.animate_tail)
    }

    /// The saddle slot's item, drawn by the strider's, pig's and equines'
    /// `SimpleEquipmentLayer`s, adults only.
    pub fn saddle(&self) -> Option<&ArmorRenderInfo> {
        match &self.kind_data {
            KindData::Equine(equine) => equine.tack.saddle.as_ref(),
            KindData::Saddled(tack) => tack.saddle.as_ref(),
            _ => None,
        }
    }

    /// The body slot's horse, wolf or nautilus armour.
    pub fn body_armor(&self) -> Option<&ArmorRenderInfo> {
        match &self.kind_data {
            KindData::Equine(equine) => equine.tack.body_armor.as_ref(),
            KindData::Saddled(tack) => tack.body_armor.as_ref(),
            KindData::Wolf(wolf) => wolf.body_armor.as_ref(),
            _ => None,
        }
    }

    pub fn llama_decor(&self) -> Option<&LlamaDecor> {
        match &self.kind_data {
            KindData::Llama(decor) => decor.as_ref(),
            _ => None,
        }
    }

    pub fn tentacle_angle(&self) -> f32 {
        match &self.kind_data {
            KindData::Squid { tentacle_angle } => *tentacle_angle,
            _ => 0.0,
        }
    }

    pub fn bat_elapsed_secs(&self) -> Option<f32> {
        match &self.kind_data {
            KindData::Bat { elapsed_secs } => *elapsed_secs,
            _ => None,
        }
    }

    pub fn hop_elapsed_secs(&self) -> Option<f32> {
        match &self.kind_data {
            KindData::Rabbit { hop_elapsed_secs } => *hop_elapsed_secs,
            _ => None,
        }
    }

    pub fn golem_attack_ticks(&self) -> f32 {
        match &self.kind_data {
            KindData::Golem { attack_ticks, .. } => *attack_ticks,
            _ => 0.0,
        }
    }

    pub fn golem_offer_flower_ticks(&self) -> u32 {
        match &self.kind_data {
            KindData::Golem {
                offer_flower_ticks, ..
            } => *offer_flower_ticks,
            _ => 0,
        }
    }

    pub fn armadillo(&self) -> entity_model::ArmadilloAnims {
        match &self.kind_data {
            KindData::Armadillo(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn goat(&self) -> entity_model::GoatAnims {
        match &self.kind_data {
            KindData::Goat(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn dolphin_moving(&self) -> bool {
        matches!(self.kind_data, KindData::Dolphin { moving: true })
    }

    pub fn turtle(&self) -> entity_model::TurtleAnims {
        match &self.kind_data {
            KindData::Turtle(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn bee(&self) -> entity_model::BeeAnims {
        match &self.kind_data {
            KindData::Bee(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn fox(&self) -> entity_model::FoxAnims {
        match &self.kind_data {
            KindData::Fox(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn axolotl(&self) -> entity_model::AxolotlAnims {
        match &self.kind_data {
            KindData::Axolotl(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn panda(&self) -> entity_model::PandaAnims {
        match &self.kind_data {
            KindData::Panda(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn ender_dragon(&self) -> &entity_model::EnderDragonAnims {
        match &self.kind_data {
            KindData::EnderDragon(dragon) => &dragon.anims,
            _ => no_dragon(),
        }
    }

    pub fn warden(&self) -> entity_model::WardenAnims {
        match &self.kind_data {
            KindData::Warden(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn creaking(&self) -> entity_model::CreakingAnims {
        match &self.kind_data {
            KindData::Creaking(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn wither(&self) -> entity_model::WitherAnims {
        match &self.kind_data {
            KindData::Wither(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn happy_ghast(&self) -> entity_model::HappyGhastAnims {
        match &self.kind_data {
            KindData::HappyGhast { anims, .. } => *anims,
            _ => Default::default(),
        }
    }

    pub fn happy_ghast_harness(&self) -> Option<&ArmorRenderInfo> {
        match &self.kind_data {
            KindData::HappyGhast { harness, .. } => harness.as_ref(),
            _ => None,
        }
    }

    pub fn piglin(&self) -> entity_model::PiglinAnims {
        match &self.kind_data {
            KindData::Piglin(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn illager(&self) -> entity_model::IllagerAnims {
        match &self.kind_data {
            KindData::Illager(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn parrot(&self) -> entity_model::ParrotAnims {
        match &self.kind_data {
            KindData::Parrot(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn sniffer(&self) -> entity_model::SnifferAnims {
        match &self.kind_data {
            KindData::Sniffer(anims) => *anims,
            _ => Default::default(),
        }
    }

    pub fn guardian(&self) -> &entity_model::GuardianAnims {
        match &self.kind_data {
            KindData::Guardian(anims) => &**anims,
            _ => no_guardian(),
        }
    }

    /// `EndCrystalRenderState.showsBottom`; true for anything else, as the
    /// old field's default was.
    pub fn crystal_shows_bottom(&self) -> bool {
        match &self.kind_data {
            KindData::EndCrystal { shows_bottom, .. } => *shows_bottom,
            _ => true,
        }
    }

    /// The end crystal beam it draws
    /// (`EnderDragonRenderer.submitCrystalBeams`): where it starts,
    /// relative to the entity, and the way to its far end.
    pub fn crystal_beam(&self) -> Option<(glam::Vec3, glam::Vec3)> {
        match &self.kind_data {
            KindData::EndCrystal { beam, .. } => *beam,
            KindData::EnderDragon(dragon) => dragon.crystal_beam,
            _ => None,
        }
    }

    pub fn arrow_shake(&self) -> f32 {
        match &self.kind_data {
            KindData::Arrow { shake } => *shake,
            _ => 0.0,
        }
    }

    pub fn head_y_offset(&self) -> f32 {
        match &self.kind_data {
            KindData::Sheep { head_y_offset, .. } => *head_y_offset,
            _ => 0.0,
        }
    }

    pub fn head_x_rot_deg_override(&self) -> Option<f32> {
        match &self.kind_data {
            KindData::Sheep {
                head_x_rot_deg_override,
                ..
            } => *head_x_rot_deg_override,
            _ => None,
        }
    }
}
