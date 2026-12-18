//! Eternal: the `animations` of OptiFine custom entity models, as the EMF mod
//! runs them: each is `"<target>.<property>": "<expression>"`, evaluated in
//! file order every frame for every entity drawn with the model.
//!
//! Expressions are compiled once, when the pack loads, to a postfix program
//! over `f32`s (booleans are 0 and 1); drawing only runs the programs, on a
//! fixed stack, so a frame allocates nothing. A model without `animations`
//! has no [`Animations`] at all, and the renderer does nothing for it.
//!
//! Units follow OptiFine's: `rx ry rz` in radians, `tx ty tz` in pixels (a
//! part's own pivot, as vanilla's `ModelPart.x/y/z`), `sx sy sz` factors,
//! `head_yaw` and `head_pitch` in degrees. `visible` hides the part and its
//! submodels (through a zero scale, as the player's hidden layers do);
//! `visible_boxes` reads as `visible` and ignores writes; `render.*` is
//! parsed and ignored. `var.<name>` and `varb.<name>` persist per entity.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use glam::Vec3;
use serde::Deserialize;
use serde::de::{MapAccess, Visitor};

use super::cem::{self, JemModel};
use crate::entity_model::{BakedEntityModel, PartAnim};

/// One `animations` block's entries, in file order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RawAnimations {
    /// The entry's `id` and `part`: what `this` and `part` mean in it.
    pub id: Option<String>,
    pub part: Option<String>,
    pub entries: Vec<(String, String)>,
}

/// A JSON object read as its entries in order (serde_json's own map sorts
/// them, and a later expression may read an earlier one's variable).
struct Ordered(Vec<(String, String)>);

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered, A::Error> {
                let mut out = Vec::new();
                while let Some((k, v)) = map.next_entry::<String, serde_json::Value>()? {
                    let v = match v {
                        serde_json::Value::String(s) => s,
                        other => other.to_string(),
                    };
                    out.push((k, v));
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_map(V)
    }
}

#[derive(Deserialize)]
struct FileJson {
    #[serde(default)]
    models: Vec<ModelJson>,
    #[serde(default)]
    animations: Vec<Ordered>,
}

#[derive(Deserialize)]
struct ModelJson {
    id: Option<String>,
    part: Option<String>,
    #[serde(default)]
    animations: Vec<Ordered>,
}

/// The animations a `.jem` holds, each model's then the file's own.
pub fn read_animations(text: &str) -> Vec<RawAnimations> {
    let Ok(file) = serde_json::from_str::<FileJson>(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for m in file.models {
        let entries: Vec<_> = m.animations.into_iter().flat_map(|o| o.0).collect();
        if !entries.is_empty() {
            out.push(RawAnimations {
                id: m.id,
                part: m.part,
                entries,
            });
        }
    }
    let entries: Vec<_> = file.animations.into_iter().flat_map(|o| o.0).collect();
    if !entries.is_empty() {
        out.push(RawAnimations {
            entries,
            ..Default::default()
        });
    }
    out
}

// ---------------------------------------------------------------------
// Language

/// An entity's numbers an expression can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Param {
    LimbSwing,
    LimbSpeed,
    Age,
    HeadYaw,
    HeadPitch,
    Time,
    Health,
    MaxHealth,
    HurtTime,
    DeathTime,
    SwingProgress,
    Id,
    IsHurt,
    IsInWater,
    IsOnGround,
    IsChild,
    IsAlive,
    IsSneaking,
    IsSprinting,
    IsAggressive,
    IsSitting,
    IsRiding,
    IsRidden,
    /// The entity's body yaw, degrees.
    RotY,
    /// Its pitch, degrees (the head's).
    RotX,
    /// Which `.properties` model rule picked the model (not tracked: 0).
    RuleIndex,
    PosX,
    PosY,
    PosZ,
    FrameTime,
    FrameCounter,
    IsInLava,
    IsOnShoulder,
    IsTamed,
    PlayerPosX,
    PlayerPosY,
    PlayerPosZ,
    /// Eternal: player state, read as OptiFine's `is_paused`.
    IsPaused,
    /// Eternal: player state, read as OptiFine's `is_jumping`.
    IsJumping,
    /// Eternal: player state, read as OptiFine's `move_forward`.
    MoveForward,
    /// Eternal: player state, read as OptiFine's `move_strafing`.
    MoveStrafing,
    /// Eternal: player state, read as OptiFine's `is_holding_item_left`.
    IsHoldingItemLeft,
    /// Eternal: player state, read as OptiFine's `is_holding_item_right`.
    IsHoldingItemRight,
    /// Eternal: player state, read as OptiFine's `is_right_handed`.
    IsRightHanded,
    /// Eternal: player state, read as OptiFine's `is_blocking`.
    IsBlocking,
    /// Eternal: player state, read as OptiFine's `is_using_item`.
    IsUsingItem,
    /// Eternal: player state, read as OptiFine's `is_swinging_left_arm`.
    IsSwingingLeftArm,
    /// Eternal: player state, read as OptiFine's `is_swinging_right_arm`.
    IsSwingingRightArm,
    /// Eternal: player state, read as OptiFine's `is_climbing`.
    IsClimbing,
    /// Eternal: player state, read as OptiFine's `is_crawling`.
    IsCrawling,
    /// Eternal: player state, read as OptiFine's `is_gliding`.
    IsGliding,
    /// Eternal: player state, read as OptiFine's `is_swimming`.
    IsSwimming,
    /// Eternal: player state, read as OptiFine's `is_in_gui`.
    IsInGui,
    /// Eternal: player state, read as OptiFine's `fluid_depth_up`.
    FluidDepthUp,
    /// Eternal: player state, read as OptiFine's `is_first_person_hand`.
    IsFirstPersonHand,
    /// Eternal: player state, read as OptiFine's `nbt_flying`.
    NbtFlying,
    /// Eternal: player state, read as OptiFine's `nbt_sleeping`.
    NbtSleeping,
    /// Eternal: player state, read as OptiFine's `nbt_main_shield`.
    MainShield,
    /// Eternal: player state, read as OptiFine's `nbt_main_spear`.
    MainSpear,
    /// Eternal: player state, read as OptiFine's `nbt_main_map`.
    MainMap,
    /// Eternal: player state, read as OptiFine's `nbt_off_shield`.
    OffShield,
    /// Eternal: player state, read as OptiFine's `nbt_off_spear`.
    OffSpear,
    /// Eternal: player state, read as OptiFine's `nbt_off_map`.
    OffMap,
    /// Eternal, rigs only: the head pitch vanilla's model uses (degrees),
    /// which an eating sheep or a gliding player overrides.
    RigHeadPitch,
    /// Eternal, rigs only: how far vanilla lowers the head (a grazing
    /// sheep), in model units.
    RigHeadYOffset,
    /// Eternal, rigs only: a chicken's wing flap and its speed.
    RigFlap,
    RigFlapSpeed,
    /// Eternal, rigs only: a squid's tentacle stroke angle.
    RigTentacleAngle,
    /// Eternal, rigs only: a magma cube's squish.
    RigSquish,
    /// Eternal, rigs only: a happy ghast wears a body item; is ridden.
    RigBodyItem,
    RigRidden,
    /// Eternal, rigs only: the walk swing's speed as the model uses it (a
    /// gliding player's is scaled down).
    RigLimbSpeed,
    /// Eternal, rigs only: crouching.
    RigCrouching,
    /// Eternal, rigs only: riding something.
    RigPassenger,
    /// Eternal, rigs only: aggressive.
    RigAggressive,
    /// Eternal, rigs only: a zombie's arms raised (an adult, or a baby with an
    /// empty hand).
    RigRaiseArms,
    /// Eternal, rigs only: the attack swing, 0 to 1.
    RigAttack,
    /// Eternal, rigs only: holding a bow.
    RigHoldingBow,
    /// Eternal, rigs only: an unhappy villager (shaking its head).
    RigUnhappy,
    /// Eternal, rigs only: an angry enderman.
    RigCreepy,
    /// Eternal, rigs only: an enderman carrying a block.
    RigCarrying,
    /// Eternal, rigs only: an iron golem's punch ticks left.
    RigAttackTicks,
    /// Eternal, rigs only: an iron golem's flower-offer ticks left.
    RigOfferFlower,
    /// Eternal, rigs only: a dolphin swimming.
    RigMoving,
    /// Eternal, rigs only: a pufferfish.
    RigPufferfish,
    /// Eternal, rigs only: a wither's right head pitch, degrees.
    RigSidePitchRight,
    /// Eternal, rigs only: its yaw from the body, degrees.
    RigSideYawRight,
    /// Eternal, rigs only: a wither's left head pitch, degrees.
    RigSidePitchLeft,
    /// Eternal, rigs only: its yaw from the body, degrees.
    RigSideYawLeft,
    /// Eternal, rigs only: a ramming goat's head pitch, radians (0 when not).
    RigRam,
    /// Eternal, rigs only: a goat has its left horn.
    RigLeftHorn,
    /// Eternal, rigs only: its right horn.
    RigRightHorn,
    /// Eternal, rigs only: a polar bear's standing-up progress.
    RigStand,
    /// Eternal, rigs only: a witch's nose wobble speed.
    RigNoseSpeed,
    /// Eternal, rigs only: a witch holding something (drinking).
    RigHolding,
    /// Eternal, rigs only: an arrow's shake after it hit.
    RigShake,
    /// Eternal, rigs only: an allay dancing.
    RigDancing,
    /// Eternal, rigs only: an allay spinning.
    RigSpinning,
    /// Eternal, rigs only: its spin progress.
    RigSpinProgress,
    /// Eternal, rigs only: an allay's item-holding progress.
    RigHoldingProgress,
    /// Eternal, rigs only: a boat's left paddle timer.
    RigRowLeft,
    /// Eternal, rigs only: its right paddle timer.
    RigRowRight,
    /// Eternal, rigs only: a parrot's pose: 0 flying, 1 standing, 2 sitting, 3
    /// party.
    RigParrotPose,
    /// Eternal, rigs only: a parrot's flap angle.
    RigFlapAngle,
    /// Eternal, rigs only: a bee resting on the ground.
    RigOnGround,
    /// Eternal, rigs only: an angry bee.
    RigAngry,
    /// Eternal, rigs only: a bee's roll-over amount.
    RigRoll,
    /// Eternal, rigs only: a bee still has its stinger.
    RigStinger,
    /// Eternal, rigs only: a turtle on land.
    RigOnLand,
    /// Eternal, rigs only: a turtle laying an egg.
    RigLayingEgg,
    /// Eternal, rigs only: a turtle carrying an egg.
    RigHasEgg,
    /// Eternal, rigs only: an armor stand's head pose, x, degrees.
    RigPoseHeadX,
    /// Eternal, rigs only: an armor stand's head pose, y, degrees.
    RigPoseHeadY,
    /// Eternal, rigs only: an armor stand's head pose, z, degrees.
    RigPoseHeadZ,
    /// Eternal, rigs only: an armor stand's body pose, x, degrees.
    RigPoseBodyX,
    /// Eternal, rigs only: an armor stand's body pose, y, degrees.
    RigPoseBodyY,
    /// Eternal, rigs only: an armor stand's body pose, z, degrees.
    RigPoseBodyZ,
    /// Eternal, rigs only: an armor stand's left arm pose, x, degrees.
    RigPoseLeftArmX,
    /// Eternal, rigs only: an armor stand's left arm pose, y, degrees.
    RigPoseLeftArmY,
    /// Eternal, rigs only: an armor stand's left arm pose, z, degrees.
    RigPoseLeftArmZ,
    /// Eternal, rigs only: an armor stand's right arm pose, x, degrees.
    RigPoseRightArmX,
    /// Eternal, rigs only: an armor stand's right arm pose, y, degrees.
    RigPoseRightArmY,
    /// Eternal, rigs only: an armor stand's right arm pose, z, degrees.
    RigPoseRightArmZ,
    /// Eternal, rigs only: an armor stand's left leg pose, x, degrees.
    RigPoseLeftLegX,
    /// Eternal, rigs only: an armor stand's left leg pose, y, degrees.
    RigPoseLeftLegY,
    /// Eternal, rigs only: an armor stand's left leg pose, z, degrees.
    RigPoseLeftLegZ,
    /// Eternal, rigs only: an armor stand's right leg pose, x, degrees.
    RigPoseRightLegX,
    /// Eternal, rigs only: an armor stand's right leg pose, y, degrees.
    RigPoseRightLegY,
    /// Eternal, rigs only: an armor stand's right leg pose, z, degrees.
    RigPoseRightLegZ,
    /// Eternal, rigs only: an armor stand's yaw, which its base plate cancels.
    RigStandYaw,
    /// Eternal, rigs only: an armor stand shows its arms.
    RigShowArms,
    /// Eternal, rigs only: an armor stand shows its base plate.
    RigShowBasePlate,
    /// Eternal, rigs only: a wolf's tail angle, radians.
    RigTailAngle,
    /// Eternal, rigs only: a begging wolf's head tilt, radians.
    RigHeadRoll,
    /// Eternal, rigs only: a wet wolf's shake progress, 0 to 2.
    RigWetShake,
    /// Eternal, rigs only: an angry wolf (its tail stops wagging).
    RigWolfAngry,
    /// Eternal, rigs only: a cat lying down, 0 to 1.
    RigLieDown,
    /// Eternal, rigs only: its tail's lie-down amount.
    RigLieDownTail,
    /// Eternal, rigs only: a cat's relax (head down) amount.
    RigRelax,
    /// Eternal, rigs only: an end crystal shows its base.
    RigShowsBottom,
    /// Eternal, rigs only: a guardian's spikes out, 0 to 1.
    RigSpikes,
    /// Eternal, rigs only: a guardian's tail animation.
    RigGuardianTail,
    /// Eternal, rigs only: a guardian has something to look at.
    RigLooking,
    /// Eternal, rigs only: what it watches is above its eye.
    RigEyeUp,
    /// Eternal, rigs only: how far to the side it watches (a dot product, -1 to
    /// 1).
    RigEyeSide,
    /// Eternal, rigs only: an illager's arm pose (0 crossed, 1 attacking, 2
    /// spellcasting, 3 bow, 4 crossbow hold, 5 crossbow charge, 6 celebrating,
    /// 7 neutral).
    RigIllagerPose,
    /// Eternal, rigs only: a piglin's arm pose (0 melee attack, 1 crossbow
    /// hold, 2 crossbow charge, 3 admiring, 4 dancing, 5 default).
    RigPiglinPose,
    /// Eternal, rigs only: its main arm is the left.
    RigLeftHanded,
    /// Eternal, rigs only: ticks spent using its item.
    RigTicksUsing,
    /// Eternal, rigs only: something in its main hand.
    RigHasItem,
    /// Eternal, rigs only: the attack swing, 0 once it ends.
    RigSwing,
    /// Eternal, rigs only: the walk swing's divisor while fall flying (1
    /// otherwise).
    RigSpeedValue,
    /// Eternal, rigs only: fall flying (elytra).
    RigFallFlying,
    /// Eternal, rigs only: a zombified piglin.
    RigZombified,
    /// Eternal, rigs only: an unhappy panda.
    RigPandaUnhappy,
    /// Eternal, rigs only: a sneezing panda.
    RigSneezing,
    /// Eternal, rigs only: its sneeze ticks.
    RigSneezeTime,
    /// Eternal, rigs only: a panda eating.
    RigEating,
    /// Eternal, rigs only: a scared panda.
    RigScared,
    /// Eternal, rigs only: a panda's sit amount.
    RigSit,
    /// Eternal, rigs only: its lie-on-back amount.
    RigLieOnBack,
    /// Eternal, rigs only: its roll amount.
    RigRollAmount,
    /// Eternal, rigs only: a horse's model (0 adult, 1 baby horse, 2 baby
    /// donkey or mule).
    RigEquineKind,
    /// Eternal, rigs only: a horse's grass-eating amount.
    RigEat,
    /// Eternal, rigs only: a horse's rearing amount.
    RigStandAnim,
    /// Eternal, rigs only: a horse's feeding mouth sway.
    RigFeeding,
    /// Eternal, rigs only: a horse swishing its tail.
    RigTailSwish,
    /// Eternal, rigs only: an elytra's left wing rotation, radians.
    RigWingX,
    RigWingY,
    RigWingZ,
    /// Eternal, rigs only: an ender dragon's flight history, yaw at each
    /// delay (degrees), then height relative to delay 0.
    RigHistYRot0,
    RigHistYRot1,
    RigHistYRot2,
    RigHistYRot3,
    RigHistYRot4,
    RigHistYRot5,
    RigHistYRot6,
    RigHistYRot7,
    RigHistYRot8,
    RigHistYRot9,
    RigHistYRot10,
    RigHistYRot11,
    RigHistYRot12,
    RigHistYRot13,
    RigHistYRot14,
    RigHistYRot15,
    RigHistYRot16,
    RigHistYRot17,
    RigHistYRot18,
    RigHistYRot19,
    RigHistYRot20,
    RigHistYRot21,
    RigHistYRot22,
    RigHistYRot23,
    RigHistY0,
    RigHistY1,
    RigHistY2,
    RigHistY3,
    RigHistY4,
    RigHistY5,
    RigHistY6,
    RigHistY7,
    RigHistY8,
    RigHistY9,
    RigHistY10,
    RigHistY11,
    RigHistY12,
    RigHistY13,
    RigHistY14,
    RigHistY15,
    RigHistY16,
    RigHistY17,
    RigHistY18,
    RigHistY19,
    RigHistY20,
    RigHistY21,
    RigHistY22,
    RigHistY23,
    /// Eternal, rigs only: an ender dragon landing or taking off.
    RigDragonLanding,
    /// Eternal, rigs only: its squared distance to the exit portal's podium.
    RigEggDistance,
}

const PARAMS: [(&str, Param); 220] = [
    ("limb_swing", Param::LimbSwing),
    ("limb_speed", Param::LimbSpeed),
    ("age", Param::Age),
    ("head_yaw", Param::HeadYaw),
    ("head_pitch", Param::HeadPitch),
    ("time", Param::Time),
    ("health", Param::Health),
    ("max_health", Param::MaxHealth),
    ("hurt_time", Param::HurtTime),
    ("death_time", Param::DeathTime),
    ("swing_progress", Param::SwingProgress),
    ("id", Param::Id),
    ("is_hurt", Param::IsHurt),
    ("is_in_water", Param::IsInWater),
    ("is_on_ground", Param::IsOnGround),
    ("is_child", Param::IsChild),
    ("is_alive", Param::IsAlive),
    ("is_sneaking", Param::IsSneaking),
    ("is_sprinting", Param::IsSprinting),
    ("is_aggressive", Param::IsAggressive),
    ("is_sitting", Param::IsSitting),
    ("is_riding", Param::IsRiding),
    ("is_ridden", Param::IsRidden),
    ("rot_y", Param::RotY),
    ("rot_x", Param::RotX),
    ("rule_index", Param::RuleIndex),
    ("pos_x", Param::PosX),
    ("pos_y", Param::PosY),
    ("pos_z", Param::PosZ),
    ("frame_time", Param::FrameTime),
    ("frame_counter", Param::FrameCounter),
    ("is_in_lava", Param::IsInLava),
    ("is_on_shoulder", Param::IsOnShoulder),
    ("is_tamed", Param::IsTamed),
    ("player_pos_x", Param::PlayerPosX),
    ("player_pos_y", Param::PlayerPosY),
    ("player_pos_z", Param::PlayerPosZ),
    ("is_paused", Param::IsPaused),
    ("is_jumping", Param::IsJumping),
    ("move_forward", Param::MoveForward),
    ("move_strafing", Param::MoveStrafing),
    ("is_holding_item_left", Param::IsHoldingItemLeft),
    ("is_holding_item_right", Param::IsHoldingItemRight),
    ("is_right_handed", Param::IsRightHanded),
    ("is_blocking", Param::IsBlocking),
    ("is_using_item", Param::IsUsingItem),
    ("is_swinging_left_arm", Param::IsSwingingLeftArm),
    ("is_swinging_right_arm", Param::IsSwingingRightArm),
    ("is_climbing", Param::IsClimbing),
    ("is_crawling", Param::IsCrawling),
    ("is_gliding", Param::IsGliding),
    ("is_swimming", Param::IsSwimming),
    ("is_in_gui", Param::IsInGui),
    ("fluid_depth_up", Param::FluidDepthUp),
    ("is_first_person_hand", Param::IsFirstPersonHand),
    ("nbt_flying", Param::NbtFlying),
    ("nbt_sleeping", Param::NbtSleeping),
    ("nbt_main_shield", Param::MainShield),
    ("nbt_main_spear", Param::MainSpear),
    ("nbt_main_map", Param::MainMap),
    ("nbt_off_shield", Param::OffShield),
    ("nbt_off_spear", Param::OffSpear),
    ("nbt_off_map", Param::OffMap),
    ("rig_head_pitch", Param::RigHeadPitch),
    ("rig_head_y_offset", Param::RigHeadYOffset),
    ("rig_flap", Param::RigFlap),
    ("rig_flap_speed", Param::RigFlapSpeed),
    ("rig_tentacle_angle", Param::RigTentacleAngle),
    ("rig_squish", Param::RigSquish),
    ("rig_body_item", Param::RigBodyItem),
    ("rig_ridden", Param::RigRidden),
    ("rig_limb_speed", Param::RigLimbSpeed),
    ("rig_crouching", Param::RigCrouching),
    ("rig_passenger", Param::RigPassenger),
    ("rig_aggressive", Param::RigAggressive),
    ("rig_raise_arms", Param::RigRaiseArms),
    ("rig_attack", Param::RigAttack),
    ("rig_holding_bow", Param::RigHoldingBow),
    ("rig_unhappy", Param::RigUnhappy),
    ("rig_creepy", Param::RigCreepy),
    ("rig_carrying", Param::RigCarrying),
    ("rig_attack_ticks", Param::RigAttackTicks),
    ("rig_offer_flower", Param::RigOfferFlower),
    ("rig_moving", Param::RigMoving),
    ("rig_pufferfish", Param::RigPufferfish),
    ("rig_side_pitch_right", Param::RigSidePitchRight),
    ("rig_side_yaw_right", Param::RigSideYawRight),
    ("rig_side_pitch_left", Param::RigSidePitchLeft),
    ("rig_side_yaw_left", Param::RigSideYawLeft),
    ("rig_ram", Param::RigRam),
    ("rig_left_horn", Param::RigLeftHorn),
    ("rig_right_horn", Param::RigRightHorn),
    ("rig_stand", Param::RigStand),
    ("rig_nose_speed", Param::RigNoseSpeed),
    ("rig_holding", Param::RigHolding),
    ("rig_shake", Param::RigShake),
    ("rig_dancing", Param::RigDancing),
    ("rig_spinning", Param::RigSpinning),
    ("rig_spin_progress", Param::RigSpinProgress),
    ("rig_holding_progress", Param::RigHoldingProgress),
    ("rig_row_left", Param::RigRowLeft),
    ("rig_row_right", Param::RigRowRight),
    ("rig_parrot_pose", Param::RigParrotPose),
    ("rig_flap_angle", Param::RigFlapAngle),
    ("rig_on_ground", Param::RigOnGround),
    ("rig_angry", Param::RigAngry),
    ("rig_roll", Param::RigRoll),
    ("rig_stinger", Param::RigStinger),
    ("rig_on_land", Param::RigOnLand),
    ("rig_laying_egg", Param::RigLayingEgg),
    ("rig_has_egg", Param::RigHasEgg),
    ("rig_pose_head_x", Param::RigPoseHeadX),
    ("rig_pose_head_y", Param::RigPoseHeadY),
    ("rig_pose_head_z", Param::RigPoseHeadZ),
    ("rig_pose_body_x", Param::RigPoseBodyX),
    ("rig_pose_body_y", Param::RigPoseBodyY),
    ("rig_pose_body_z", Param::RigPoseBodyZ),
    ("rig_pose_left_arm_x", Param::RigPoseLeftArmX),
    ("rig_pose_left_arm_y", Param::RigPoseLeftArmY),
    ("rig_pose_left_arm_z", Param::RigPoseLeftArmZ),
    ("rig_pose_right_arm_x", Param::RigPoseRightArmX),
    ("rig_pose_right_arm_y", Param::RigPoseRightArmY),
    ("rig_pose_right_arm_z", Param::RigPoseRightArmZ),
    ("rig_pose_left_leg_x", Param::RigPoseLeftLegX),
    ("rig_pose_left_leg_y", Param::RigPoseLeftLegY),
    ("rig_pose_left_leg_z", Param::RigPoseLeftLegZ),
    ("rig_pose_right_leg_x", Param::RigPoseRightLegX),
    ("rig_pose_right_leg_y", Param::RigPoseRightLegY),
    ("rig_pose_right_leg_z", Param::RigPoseRightLegZ),
    ("rig_stand_yaw", Param::RigStandYaw),
    ("rig_show_arms", Param::RigShowArms),
    ("rig_show_base_plate", Param::RigShowBasePlate),
    ("rig_tail_angle", Param::RigTailAngle),
    ("rig_head_roll", Param::RigHeadRoll),
    ("rig_wet_shake", Param::RigWetShake),
    ("rig_wolf_angry", Param::RigWolfAngry),
    ("rig_lie_down", Param::RigLieDown),
    ("rig_lie_down_tail", Param::RigLieDownTail),
    ("rig_relax", Param::RigRelax),
    ("rig_shows_bottom", Param::RigShowsBottom),
    ("rig_spikes", Param::RigSpikes),
    ("rig_guardian_tail", Param::RigGuardianTail),
    ("rig_looking", Param::RigLooking),
    ("rig_eye_up", Param::RigEyeUp),
    ("rig_eye_side", Param::RigEyeSide),
    ("rig_illager_pose", Param::RigIllagerPose),
    ("rig_piglin_pose", Param::RigPiglinPose),
    ("rig_left_handed", Param::RigLeftHanded),
    ("rig_ticks_using", Param::RigTicksUsing),
    ("rig_has_item", Param::RigHasItem),
    ("rig_swing", Param::RigSwing),
    ("rig_speed_value", Param::RigSpeedValue),
    ("rig_fall_flying", Param::RigFallFlying),
    ("rig_zombified", Param::RigZombified),
    ("rig_panda_unhappy", Param::RigPandaUnhappy),
    ("rig_sneezing", Param::RigSneezing),
    ("rig_sneeze_time", Param::RigSneezeTime),
    ("rig_eating", Param::RigEating),
    ("rig_scared", Param::RigScared),
    ("rig_sit", Param::RigSit),
    ("rig_lie_on_back", Param::RigLieOnBack),
    ("rig_roll_amount", Param::RigRollAmount),
    ("rig_equine_kind", Param::RigEquineKind),
    ("rig_eat", Param::RigEat),
    ("rig_stand_anim", Param::RigStandAnim),
    ("rig_feeding", Param::RigFeeding),
    ("rig_tail_swish", Param::RigTailSwish),
    ("rig_wing_x", Param::RigWingX),
    ("rig_wing_y", Param::RigWingY),
    ("rig_wing_z", Param::RigWingZ),
    ("rig_hist_yrot_0", Param::RigHistYRot0),
    ("rig_hist_yrot_1", Param::RigHistYRot1),
    ("rig_hist_yrot_2", Param::RigHistYRot2),
    ("rig_hist_yrot_3", Param::RigHistYRot3),
    ("rig_hist_yrot_4", Param::RigHistYRot4),
    ("rig_hist_yrot_5", Param::RigHistYRot5),
    ("rig_hist_yrot_6", Param::RigHistYRot6),
    ("rig_hist_yrot_7", Param::RigHistYRot7),
    ("rig_hist_yrot_8", Param::RigHistYRot8),
    ("rig_hist_yrot_9", Param::RigHistYRot9),
    ("rig_hist_yrot_10", Param::RigHistYRot10),
    ("rig_hist_yrot_11", Param::RigHistYRot11),
    ("rig_hist_yrot_12", Param::RigHistYRot12),
    ("rig_hist_yrot_13", Param::RigHistYRot13),
    ("rig_hist_yrot_14", Param::RigHistYRot14),
    ("rig_hist_yrot_15", Param::RigHistYRot15),
    ("rig_hist_yrot_16", Param::RigHistYRot16),
    ("rig_hist_yrot_17", Param::RigHistYRot17),
    ("rig_hist_yrot_18", Param::RigHistYRot18),
    ("rig_hist_yrot_19", Param::RigHistYRot19),
    ("rig_hist_yrot_20", Param::RigHistYRot20),
    ("rig_hist_yrot_21", Param::RigHistYRot21),
    ("rig_hist_yrot_22", Param::RigHistYRot22),
    ("rig_hist_yrot_23", Param::RigHistYRot23),
    ("rig_hist_y_0", Param::RigHistY0),
    ("rig_hist_y_1", Param::RigHistY1),
    ("rig_hist_y_2", Param::RigHistY2),
    ("rig_hist_y_3", Param::RigHistY3),
    ("rig_hist_y_4", Param::RigHistY4),
    ("rig_hist_y_5", Param::RigHistY5),
    ("rig_hist_y_6", Param::RigHistY6),
    ("rig_hist_y_7", Param::RigHistY7),
    ("rig_hist_y_8", Param::RigHistY8),
    ("rig_hist_y_9", Param::RigHistY9),
    ("rig_hist_y_10", Param::RigHistY10),
    ("rig_hist_y_11", Param::RigHistY11),
    ("rig_hist_y_12", Param::RigHistY12),
    ("rig_hist_y_13", Param::RigHistY13),
    ("rig_hist_y_14", Param::RigHistY14),
    ("rig_hist_y_15", Param::RigHistY15),
    ("rig_hist_y_16", Param::RigHistY16),
    ("rig_hist_y_17", Param::RigHistY17),
    ("rig_hist_y_18", Param::RigHistY18),
    ("rig_hist_y_19", Param::RigHistY19),
    ("rig_hist_y_20", Param::RigHistY20),
    ("rig_hist_y_21", Param::RigHistY21),
    ("rig_hist_y_22", Param::RigHistY22),
    ("rig_hist_y_23", Param::RigHistY23),
    ("rig_dragon_landing", Param::RigDragonLanding),
    ("rig_egg_distance", Param::RigEggDistance),
];

/// The living entity's numbers the renderer info doesn't already carry.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CemLive {
    pub health: f32,
    pub max_health: f32,
    pub hurt_time: u8,
    pub on_ground: bool,
    /// Eternal: a player's own state, which Fresh Animations' player reads.
    pub player: Option<PlayerLive>,
}

/// What a player model's expressions read of the player.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PlayerLive {
    pub age: f32,
    pub sprinting: bool,
    pub in_water: bool,
    pub jumping: bool,
    pub move_forward: f32,
    pub move_strafe: f32,
    pub using_item: bool,
    pub blocking: bool,
    /// Swing progress 0..1, and whether the right arm swings.
    pub swing: f32,
    pub swing_right: bool,
    pub right_handed: bool,
    pub climbing: bool,
    pub crawling: bool,
    pub gliding: bool,
    pub swimming: bool,
    pub flying: bool,
    pub sleeping: bool,
    pub fluid_depth: f32,
}

/// The values of every [`Param`] for one entity this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inputs(pub [f32; PARAMS.len()]);

impl Default for Inputs {
    fn default() -> Self {
        Self([0.0; PARAMS.len()])
    }
}

impl Inputs {
    pub fn set(&mut self, p: Param, v: f32) {
        self.0[p as usize] = v;
    }

    pub fn set_bool(&mut self, p: Param, v: bool) {
        self.set(p, f32::from(u8::from(v)));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prop {
    Rx,
    Ry,
    Rz,
    Tx,
    Ty,
    Tz,
    Sx,
    Sy,
    Sz,
    Visible,
    VisibleBoxes,
}

fn prop(name: &str) -> Option<Prop> {
    Some(match name {
        "rx" => Prop::Rx,
        "ry" => Prop::Ry,
        "rz" => Prop::Rz,
        "tx" => Prop::Tx,
        "ty" => Prop::Ty,
        "tz" => Prop::Tz,
        "sx" => Prop::Sx,
        "sy" => Prop::Sy,
        "sz" => Prop::Sz,
        "visible" => Prop::Visible,
        "visible_boxes" => Prop::VisibleBoxes,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Func {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    ToRad,
    ToDeg,
    Min,
    Max,
    Clamp,
    Abs,
    Floor,
    Ceil,
    Round,
    Signum,
    Sqrt,
    Exp,
    Log,
    Pow,
    Frac,
    WrapRad,
    WrapDeg,
    Fmod,
    Lerp,
    Random,
    If,
    Between,
    Equals,
    In,
    MthSin,
    MthCos,
    Rem,
}

/// Name, function, fewest and most arguments.
const FUNCS: [(&str, Func, usize, usize); 35] = [
    ("sin", Func::Sin, 1, 1),
    ("cos", Func::Cos, 1, 1),
    ("tan", Func::Tan, 1, 1),
    ("asin", Func::Asin, 1, 1),
    ("acos", Func::Acos, 1, 1),
    ("atan", Func::Atan, 1, 1),
    ("atan2", Func::Atan2, 2, 2),
    ("torad", Func::ToRad, 1, 1),
    ("todeg", Func::ToDeg, 1, 1),
    ("min", Func::Min, 1, 16),
    ("max", Func::Max, 1, 16),
    ("clamp", Func::Clamp, 3, 3),
    ("abs", Func::Abs, 1, 1),
    ("floor", Func::Floor, 1, 1),
    ("ceil", Func::Ceil, 1, 1),
    ("round", Func::Round, 1, 1),
    ("signum", Func::Signum, 1, 1),
    ("sqrt", Func::Sqrt, 1, 1),
    ("exp", Func::Exp, 1, 1),
    ("log", Func::Log, 1, 1),
    ("pow", Func::Pow, 2, 2),
    ("frac", Func::Frac, 1, 1),
    ("wraprad", Func::WrapRad, 1, 1),
    ("wrapdeg", Func::WrapDeg, 1, 1),
    ("fmod", Func::Fmod, 2, 2),
    ("lerp", Func::Lerp, 3, 3),
    ("random", Func::Random, 0, 1),
    ("if", Func::If, 3, 15),
    ("ifb", Func::If, 3, 15),
    ("between", Func::Between, 3, 3),
    ("equals", Func::Equals, 3, 3),
    ("in", Func::In, 2, 16),
    // Eternal: Mojang's table sine and cosine (`Mth.sin`), for rigs.
    ("mth_sin", Func::MthSin, 1, 1),
    ("mth_cos", Func::MthCos, 1, 1),
    // Eternal: Java's truncating `%` (fmod floors), for Mth.triangleWave.
    ("rem", Func::Rem, 2, 2),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Const(f32),
    Param(Param),
    /// An entity variable's slot.
    Var(u16),
    /// A touched part's slot and property.
    Part(u16, Prop),
    Neg,
    Not,
    Bin(Bin),
    /// Eternal: `Const(k)` then `Bin(op)` in one: the top `op` k, as most
    /// of a pack's operations have a constant right side.
    BinK(Bin, f32),
    Call(Func, u8),
    /// Eternal: the commonest operations with their right side named in
    /// the op, a constant (`K`), an entity variable (`V`) or an input
    /// (`P`), so a frame spends one dispatch on what took two or three.
    AddK(f32),
    SubK(f32),
    MulK(f32),
    DivK(f32),
    AddV(u16),
    SubV(u16),
    MulV(u16),
    DivV(u16),
    AddP(Param),
    SubP(Param),
    MulP(Param),
    DivP(Param),
    Add,
    Sub,
    Mul,
    Div,
    Sin,
    Cos,
    /// `clamp(x, lo, hi)` with constant bounds, as two steps.
    MaxK(f32),
    MinK(f32),
    /// Eternal: pops the top, and goes to the op at the index when it's 0
    /// (`if`'s and `&&`'s lazy branches).
    JumpIfZero(u32),
    /// Pops the top, and goes to the op at the index when it isn't 0 (`||`).
    JumpIfNonZero(u32),
    /// Goes to the op at the index.
    Jump(u32),
    /// The top as a boolean, 1 or 0.
    Bool,
}

/// The deepest an expression's stack may get.
const STACK: usize = 48;

/// What a name means while compiling.
struct Scope<'a> {
    /// A part's name (or `this`, `part`) to its index in the model.
    resolve: &'a dyn Fn(&str) -> Option<usize>,
    /// Touched parts, by slot.
    touched: &'a mut Vec<usize>,
    vars: &'a mut HashMap<String, usize>,
}

impl Scope<'_> {
    fn slot(&mut self, part: usize) -> usize {
        match self.touched.iter().position(|&p| p == part) {
            Some(s) => s,
            None => {
                self.touched.push(part);
                self.touched.len() - 1
            }
        }
    }

    fn var(&mut self, name: &str) -> usize {
        let next = self.vars.len();
        *self.vars.entry(name.to_owned()).or_insert(next)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f32),
    Id(String),
    Sym(&'static str),
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || c == '.' && b.get(i + 1).is_some_and(char::is_ascii_digit) {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.') {
                i += 1;
            }
            if i < b.len() && (b[i] == 'e' || b[i] == 'E') {
                let mut j = i + 1;
                if j < b.len() && (b[j] == '-' || b[j] == '+') {
                    j += 1;
                }
                if j < b.len() && b[j].is_ascii_digit() {
                    while j < b.len() && b[j].is_ascii_digit() {
                        j += 1;
                    }
                    i = j;
                }
            }
            let text: String = b[start..i].iter().collect();
            // A trailing `f` (Java style) is allowed.
            if i < b.len() && (b[i] == 'f' || b[i] == 'F') {
                i += 1;
            }
            out.push(Tok::Num(
                text.parse().map_err(|_| format!("number {text}"))?,
            ));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_alphanumeric() || matches!(b[i], '_' | '.' | ':')) {
                i += 1;
            }
            out.push(Tok::Id(b[start..i].iter().collect()));
        } else {
            let two: String = b[i..(i + 2).min(b.len())].iter().collect();
            let sym = match two.as_str() {
                "&&" => "&&",
                "||" => "||",
                "==" => "==",
                "!=" => "!=",
                "<=" => "<=",
                ">=" => ">=",
                _ => "",
            };
            if !sym.is_empty() {
                out.push(Tok::Sym(sym));
                i += 2;
                continue;
            }
            let sym = match c {
                '+' => "+",
                '-' => "-",
                '*' => "*",
                '/' => "/",
                '%' => "%",
                '!' => "!",
                '<' => "<",
                '>' => ">",
                '(' => "(",
                ')' => ")",
                ',' => ",",
                _ => return Err(format!("unexpected {c:?}")),
            };
            out.push(Tok::Sym(sym));
            i += 1;
        }
    }
    Ok(out)
}

struct Parser<'a, 'b> {
    toks: Vec<Tok>,
    at: usize,
    code: Vec<Op>,
    depth: usize,
    max_depth: usize,
    scope: &'a mut Scope<'b>,
    /// Eternal: the first op a fold may take in; a jump lands at or past
    /// it, so a fold must not reach back over where one lands.
    fold_floor: usize,
    /// Eternal: how deep the recursive descent is, capped at `MAX_NESTING`
    /// so a pack's runaway parentheses are refused rather than overflowing
    /// the thread's stack (which ends the process).
    nesting: usize,
}

/// Eternal: far past any real pack (Fresh Animations nests about 15).
const MAX_NESTING: usize = 100;

impl Parser<'_, '_> {
    fn peek_sym(&self) -> Option<&'static str> {
        match self.toks.get(self.at) {
            Some(Tok::Sym(s)) => Some(s),
            _ => None,
        }
    }

    fn eat(&mut self, sym: &str) -> bool {
        if self.peek_sym() == Some(sym) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn push(&mut self, op: Op, grows: bool) {
        self.code.push(op);
        if grows {
            self.depth += 1;
            self.max_depth = self.max_depth.max(self.depth);
        }
    }

    fn binary(&mut self, op: Bin) {
        if !self.fold(2, |a| bin(op, a[0], a[1])) {
            let len = self.code.len();
            // The right side's op becomes part of this one, unless a jump
            // lands between them.
            let last = self
                .code
                .last()
                .copied()
                .filter(|_| len - 1 >= self.fold_floor);
            let fused = match (op, last) {
                (Bin::Add, Some(Op::Const(k))) => Some(Op::AddK(k)),
                (Bin::Sub, Some(Op::Const(k))) => Some(Op::SubK(k)),
                (Bin::Mul, Some(Op::Const(k))) => Some(Op::MulK(k)),
                (Bin::Div, Some(Op::Const(k))) => Some(Op::DivK(k)),
                (_, Some(Op::Const(k))) => Some(Op::BinK(op, k)),
                (Bin::Add, Some(Op::Var(i))) => Some(Op::AddV(i)),
                (Bin::Sub, Some(Op::Var(i))) => Some(Op::SubV(i)),
                (Bin::Mul, Some(Op::Var(i))) => Some(Op::MulV(i)),
                (Bin::Div, Some(Op::Var(i))) => Some(Op::DivV(i)),
                (Bin::Add, Some(Op::Param(p))) => Some(Op::AddP(p)),
                (Bin::Sub, Some(Op::Param(p))) => Some(Op::SubP(p)),
                (Bin::Mul, Some(Op::Param(p))) => Some(Op::MulP(p)),
                (Bin::Div, Some(Op::Param(p))) => Some(Op::DivP(p)),
                _ => None,
            };
            match fused {
                Some(op) => self.code[len - 1] = op,
                None => self.code.push(match op {
                    Bin::Add => Op::Add,
                    Bin::Sub => Op::Sub,
                    Bin::Mul => Op::Mul,
                    Bin::Div => Op::Div,
                    op => Op::Bin(op),
                }),
            }
        }
        self.depth -= 1;
    }

    /// Eternal: when the last `n` ops are constants no jump lands among,
    /// replaces them with `f` of them, so a frame doesn't work out
    /// `torad(20)` or `pi / 5` again for every mob.
    fn fold(&mut self, n: usize, f: impl FnOnce(&[f32]) -> f32) -> bool {
        let len = self.code.len();
        if n == 0 || len < n || len - n < self.fold_floor {
            return false;
        }
        let mut args = [0.0f32; 16];
        for (i, op) in self.code[len - n..].iter().enumerate() {
            match op {
                Op::Const(c) if i < args.len() => args[i] = *c,
                _ => return false,
            }
        }
        let v = f(&args[..n]);
        self.code.truncate(len - n);
        self.code.push(Op::Const(v));
        true
    }

    /// Eternal: marks the end of the code as where a jump lands.
    fn land(&mut self) -> u32 {
        self.fold_floor = self.code.len();
        self.code.len() as u32
    }

    /// One precedence level: `ops` joins `next`s, left to right.
    fn level(
        &mut self,
        ops: &[(&str, Bin)],
        next: fn(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        next(self)?;
        'more: loop {
            for &(sym, op) in ops {
                if self.eat(sym) {
                    next(self)?;
                    self.binary(op);
                    continue 'more;
                }
            }
            return Ok(());
        }
    }

    /// OptiFine's `||` and `&&` are Java's: the right side runs only when
    /// the left doesn't decide it.
    fn or(&mut self) -> Result<(), String> {
        self.short_circuit("||", Self::and)
    }
    fn and(&mut self) -> Result<(), String> {
        self.short_circuit("&&", Self::equality)
    }

    /// Eternal: `l || r` as `l; JumpIfNonZero(T); r; Bool; Jump(E); T:
    /// Const(1); E:`, and `&&` likewise with 0, so a decided left side skips
    /// the right.
    fn short_circuit(
        &mut self,
        sym: &str,
        next: fn(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        next(self)?;
        while self.eat(sym) {
            let or = sym == "||";
            let decided = self.code.len();
            self.code.push(Op::Jump(0));
            self.depth -= 1;
            next(self)?;
            self.code.push(Op::Bool);
            let end = self.code.len();
            self.code.push(Op::Jump(0));
            let short = self.land();
            self.code[decided] = if or {
                Op::JumpIfNonZero(short)
            } else {
                Op::JumpIfZero(short)
            };
            // Only one of the two pushes runs.
            self.depth -= 1;
            self.push(Op::Const(if or { 1.0 } else { 0.0 }), true);
            self.code[end] = Op::Jump(self.land());
        }
        Ok(())
    }
    fn equality(&mut self) -> Result<(), String> {
        self.level(&[("==", Bin::Eq), ("!=", Bin::Ne)], Self::compare)
    }
    fn compare(&mut self) -> Result<(), String> {
        self.level(
            &[
                ("<=", Bin::Le),
                (">=", Bin::Ge),
                ("<", Bin::Lt),
                (">", Bin::Gt),
            ],
            Self::additive,
        )
    }
    fn additive(&mut self) -> Result<(), String> {
        self.level(&[("+", Bin::Add), ("-", Bin::Sub)], Self::multiplicative)
    }
    fn multiplicative(&mut self) -> Result<(), String> {
        self.level(
            &[("*", Bin::Mul), ("/", Bin::Div), ("%", Bin::Rem)],
            Self::unary,
        )
    }

    fn unary(&mut self) -> Result<(), String> {
        if self.nesting >= MAX_NESTING {
            return Err("nested too deep".into());
        }
        self.nesting += 1;
        let parsed = self.unary_inner();
        self.nesting -= 1;
        parsed
    }

    fn unary_inner(&mut self) -> Result<(), String> {
        if self.eat("-") {
            self.unary()?;
            if !self.fold(1, |a| -a[0]) {
                self.code.push(Op::Neg);
            }
            Ok(())
        } else if self.eat("!") {
            self.unary()?;
            if !self.fold(1, |a| b(a[0] == 0.0)) {
                self.code.push(Op::Not);
            }
            Ok(())
        } else if self.eat("+") {
            self.unary()
        } else {
            self.primary()
        }
    }

    fn primary(&mut self) -> Result<(), String> {
        let tok = self.toks.get(self.at).cloned().ok_or("unexpected end")?;
        self.at += 1;
        match tok {
            Tok::Num(n) => self.push(Op::Const(n), true),
            Tok::Sym("(") => {
                self.or()?;
                if !self.eat(")") {
                    return Err("missing )".into());
                }
            }
            Tok::Sym(s) => return Err(format!("unexpected {s}")),
            Tok::Id(name) => {
                if self.peek_sym() == Some("(") {
                    self.at += 1;
                    self.call(&name)?;
                } else {
                    self.name(&name)?;
                }
            }
        }
        Ok(())
    }

    fn call(&mut self, name: &str) -> Result<(), String> {
        let &(_, func, min, max) = FUNCS
            .iter()
            .find(|f| f.0 == name)
            .ok_or_else(|| format!("no function {name}"))?;
        if func == Func::If {
            return self.lazy_if(name);
        }
        let mut argc = 0;
        if !self.eat(")") {
            loop {
                self.or()?;
                argc += 1;
                if self.eat(")") {
                    break;
                }
                if !self.eat(",") {
                    return Err(format!("bad arguments to {name}"));
                }
            }
        }
        if argc < min || argc > max || func == Func::If && argc % 2 == 0 {
            return Err(format!("{argc} arguments to {name}"));
        }
        // `random()` with no seed differs each call; every other function
        // of constants is a constant.
        let pure = !(func == Func::Random && argc == 0);
        if !(pure && self.fold(argc, |a| call(func, a, &mut 0))) {
            let len = self.code.len();
            let tail = |n: usize| len >= n && len - n >= self.fold_floor;
            match (func, argc) {
                (Func::Sin, 1) => self.code.push(Op::Sin),
                (Func::Cos, 1) => self.code.push(Op::Cos),
                // `to_radians` is this multiplication.
                (Func::ToRad, 1) => self.code.push(Op::MulK(std::f32::consts::PI / 180.0)),
                (Func::Clamp, 3) if tail(2) => match self.code[len - 2..] {
                    [Op::Const(lo), Op::Const(hi)] => {
                        self.code.truncate(len - 2);
                        self.code.push(Op::MaxK(lo));
                        self.code.push(Op::MinK(hi));
                    }
                    _ => self.code.push(Op::Call(func, argc as u8)),
                },
                _ => self.code.push(Op::Call(func, argc as u8)),
            }
        }
        self.depth = self.depth + 1 - argc;
        self.max_depth = self.max_depth.max(self.depth);
        Ok(())
    }

    /// Eternal: `if(c1, v1, c2, v2, ..., else)` with only the value taken
    /// run, as OptiFine's `IF` does: each condition jumps past its value
    /// when false, each value jumps to the end.
    fn lazy_if(&mut self, name: &str) -> Result<(), String> {
        let start_depth = self.depth;
        let mut args = 0;
        let mut pending: Option<usize> = None;
        let mut ends = Vec::new();
        loop {
            if args > 0 && args % 2 == 0 {
                // The last value ends its branch, and its false condition
                // comes here, to the next condition or the else.
                ends.push(self.code.len());
                self.code.push(Op::Jump(0));
                self.depth = start_depth;
                if let Some(at) = pending.take() {
                    self.code[at] = Op::JumpIfZero(self.land());
                }
            }
            self.or()?;
            args += 1;
            if args % 2 == 1 && self.peek_sym() == Some(",") {
                // A condition: false skips its value.
                pending = Some(self.code.len());
                self.code.push(Op::JumpIfZero(0));
                self.depth -= 1;
            }
            if self.eat(")") {
                break;
            }
            if !self.eat(",") {
                return Err(format!("bad arguments to {name}"));
            }
        }
        if args < 3 || args > 15 || args % 2 == 0 {
            return Err(format!("{args} arguments to {name}"));
        }
        let end = self.land();
        for at in ends {
            self.code[at] = Op::Jump(end);
        }
        self.depth = start_depth + 1;
        Ok(())
    }

    fn name(&mut self, name: &str) -> Result<(), String> {
        match name {
            "pi" => self.push(Op::Const(std::f32::consts::PI), true),
            "true" => self.push(Op::Const(1.0), true),
            "false" => self.push(Op::Const(0.0), true),
            _ => {
                if let Some(&(_, p)) = PARAMS.iter().find(|p| p.0 == name) {
                    self.push(Op::Param(p), true);
                } else if name.starts_with("var.") || name.starts_with("varb.") {
                    let slot = self.scope.var(name);
                    let slot = u16::try_from(slot).map_err(|_| "too many variables")?;
                    self.push(Op::Var(slot), true);
                } else if name.starts_with("render.") {
                    self.push(Op::Const(0.0), true);
                } else if let Some((target, p)) = name.rsplit_once('.')
                    && let Some(p) = prop(p)
                {
                    let part =
                        (self.scope.resolve)(target).ok_or_else(|| format!("no part {target}"))?;
                    let slot = self.scope.slot(part);
                    let slot = u16::try_from(slot).map_err(|_| "too many parts")?;
                    self.push(Op::Part(slot, p), true);
                } else {
                    return Err(format!("unknown name {name}"));
                }
            }
        }
        Ok(())
    }
}

/// Rewrites OptiFine's `nbt(path, test)` calls to the entity values we have:
/// the held items by name, `abilities.flying`, and whether it sleeps. Others
/// read false.
fn rewrite_nbt(src: &str) -> std::borrow::Cow<'_, str> {
    if !src.contains("nbt(") && !src.contains("nbt (") {
        return src.into();
    }
    let mut out = String::new();
    let mut rest = src;
    while let Some(at) = rest.find("nbt(") {
        out.push_str(&rest[..at]);
        let body = &rest[at + 4..];
        let mut depth = 1;
        let end = body
            .char_indices()
            .find(|&(_, c)| {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                depth == 0
            })
            .map_or(body.len(), |(i, _)| i);
        let call = body[..end].to_lowercase();
        let item = ["shield", "spear", "filled_map"]
            .iter()
            .find(|k| call.contains(*k))
            .map(|k| k.trim_start_matches("filled_"));
        let repl = if call.contains("abilities.flying") {
            let want = call.rsplit(',').next().unwrap_or("1").trim().to_owned();
            format!("(nbt_flying == {want})")
        } else if call.contains("sleepingx") || call.contains("sleeping_pos") {
            "nbt_sleeping".to_owned()
        } else if let Some(item) = item {
            let hand = if call.contains("slot:-106b") || call.contains("offhand") {
                "off"
            } else {
                "main"
            };
            format!("nbt_{hand}_{item}")
        } else {
            "false".to_owned()
        };
        out.push_str(&repl);
        rest = body.get(end + 1..).unwrap_or("");
    }
    out.push_str(rest);
    out.into()
}

fn compile_expr(src: &str, scope: &mut Scope) -> Result<Vec<Op>, String> {
    let src = rewrite_nbt(src);
    let toks = lex(&src)?;
    let mut p = Parser {
        toks,
        at: 0,
        code: Vec::new(),
        depth: 0,
        max_depth: 0,
        scope,
        fold_floor: 0,
        nesting: 0,
    };
    p.or()?;
    if p.at != p.toks.len() {
        return Err("trailing input".into());
    }
    if p.max_depth > STACK {
        return Err("too deep".into());
    }
    Ok(p.code)
}

// ---------------------------------------------------------------------
// Program

#[derive(Debug)]
enum Target {
    Part(usize, Prop),
    Var(usize),
    /// `render.*`: evaluated for nothing.
    Ignore,
}

#[derive(Debug)]
struct Step {
    target: Target,
    code: Vec<Op>,
}

/// Per-entity variables, by the entity's id.
#[derive(Default)]
struct Store {
    map: HashMap<i32, (Vec<f32>, Instant)>,
}

/// Eternal: part `i`'s pivot from the model's origin.
fn absolute_pivot(parts: &[crate::entity_model::EntityPart], mut i: usize) -> Vec3 {
    let mut p = Vec3::ZERO;
    loop {
        p += parts[i].offset;
        match parts[i].parent {
            Some(parent) => i = parent,
            None => return p,
        }
    }
}

/// Eternal: vanilla part `i`'s pivot as the jem measures it: before
/// `bake_scaled` scaled the root parts about the feet.
fn unscaled_pivot(model: &BakedEntityModel, mut i: usize) -> Vec3 {
    let mut p = Vec3::ZERO;
    loop {
        let part = &model.parts[i];
        match part.parent {
            Some(parent) => {
                p += part.offset;
                i = parent;
            }
            None => {
                let k = model.part_scales.get(i).copied().unwrap_or(1.0);
                let rebase = Vec3::new(0.0, crate::entity_model::MODEL_REBASE_Y * (1.0 - k), 0.0);
                let offset = if k == 0.0 {
                    part.offset
                } else {
                    (part.offset - rebase) / k
                };
                return p + offset;
            }
        }
    }
}

/// The space a part's `tx ty tz` are in, as Fresh Animations writes them:
/// a jem-level entry's is its pivot measured from the model's origin, a
/// direct submodel's the same with 24 taken off y (its `translate` read from
/// the feet) while its parent is at rest, and it rides on the parent as that
/// moves (Fresh Animations' iron golem lifts `right_leg` 24 and puts its
/// legs back with `right_leg2.ty = 24`); a deeper one's the offset from its
/// parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    Top,
    Child,
    Deep,
}

/// A custom model's compiled animations.
pub struct Animations {
    steps: Vec<Step>,
    /// The model parts any step reads or writes, by slot.
    touched: Vec<usize>,
    /// Eternal: jem entries no step moves, under another entry that steps
    /// do move (by its slot), with how far the jem put that parent from
    /// where vanilla has it. Steps place the parent from vanilla's frame, so
    /// the child is taken back by that much and rides on it: Fresh
    /// Animations' villager hat under the `head` the jem puts at the feet
    /// and its steps lift to the neck.
    keep_place: Vec<(usize, usize, Vec3)>,
    /// How each touched part's `tx ty tz` are read, as [`Frame`].
    frames: Vec<Frame>,
    vars: usize,
    store: Mutex<Store>,
}

impl std::fmt::Debug for Animations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Animations({} steps)", self.steps.len())
    }
}

/// A touched part's pose while the steps run.
#[derive(Clone, Copy)]
struct PartState {
    rot: Vec3,
    pos: Vec3,
    scale: Vec3,
    visible: bool,
    /// Which of rotation, translation, scale and visibility a step wrote.
    dirty: u8,
}

const D_ROT: u8 = 1;
const D_POS: u8 = 2;
const D_SCALE: u8 = 4;

/// Compiles the animations of `jem`, whose parts are now in `model`. `None`
/// when there are none, or none that compile.
#[cfg(test)] // Eternal: the renderer uses `compile_over`.
pub fn compile(jem: &JemModel, model: &BakedEntityModel) -> Option<std::sync::Arc<Animations>> {
    compile_over(jem, model, None)
}

/// Eternal: [`compile`] for `model`, made from `vanilla` by the jem.
pub fn compile_over(
    jem: &JemModel,
    model: &BakedEntityModel,
    vanilla: Option<&BakedEntityModel>,
) -> Option<std::sync::Arc<Animations>> {
    if jem.animations.is_empty() {
        return None;
    }
    // Ids of top-level entries, which may differ from the part they replace.
    let mut ids: HashMap<&str, usize> = HashMap::new();
    for jp in &jem.parts {
        let Some(id) = jp.node.id.as_deref() else {
            continue;
        };
        let idx = if jp.attach {
            let fallback = format!("{}_cem", jp.part);
            model
                .parts
                .iter()
                .position(|p| p.name == id || p.name == fallback)
        } else {
            cem::resolve_part(&model.parts, &jp.part)
        };
        if let Some(idx) = idx {
            ids.entry(id).or_insert(idx);
        }
    }
    let by_name = |name: &str| -> Option<usize> {
        let name = name.rsplit(':').next().unwrap_or(name);
        ids.get(name)
            .copied()
            .or_else(|| model.parts.iter().position(|p| p.name == name))
            .or_else(|| cem::resolve_part(&model.parts, name))
    };

    let mut steps = Vec::new();
    let mut touched = Vec::new();
    let mut vars = HashMap::new();
    for block in &jem.animations {
        let own = block.id.as_deref().and_then(by_name);
        let part = block
            .part
            .as_deref()
            .and_then(|p| cem::resolve_part(&model.parts, p));
        let resolve = |name: &str| match name {
            "this" => own.or(part),
            "part" => part,
            other => by_name(other),
        };
        for (key, src) in &block.entries {
            let mut scope = Scope {
                resolve: &resolve,
                touched: &mut touched,
                vars: &mut vars,
            };
            let compiled = (|| {
                let (name, p) = key.rsplit_once('.').ok_or("no property")?;
                let code = compile_expr(src, &mut scope)?;
                let target = if name == "var" || name == "varb" {
                    Target::Var(scope.var(key))
                } else if name == "render" {
                    Target::Ignore
                } else {
                    let part = (scope.resolve)(name).ok_or_else(|| format!("no part {name}"))?;
                    let p = prop(p).ok_or_else(|| format!("no property {p}"))?;
                    Target::Part(scope.slot(part), p)
                };
                Ok::<_, String>(Step { target, code })
            })();
            match compiled {
                Ok(step) => steps.push(step),
                Err(e) => {
                    let message = format!("CEM animation {key} = {src}: {e}");
                    if super::first_warning(&message) {
                        tracing::warn!("{message}");
                    }
                }
            }
        }
    }
    if steps.is_empty() {
        return None;
    }
    let mut top: Vec<usize> = Vec::new();
    for jp in &jem.parts {
        let idx = if jp.attach {
            let id = jp.node.id.as_deref().unwrap_or("");
            let fallback = format!("{}_cem", jp.part);
            model
                .parts
                .iter()
                .position(|p| p.name == id || p.name == fallback)
        } else {
            cem::resolve_part(&model.parts, &jp.part).or_else(|| {
                model
                    .parts
                    .iter()
                    .position(|p| Some(&p.name) == jp.node.id.as_ref())
            })
        };
        top.extend(idx);
    }
    // Eternal: parts hung from the pseudo `root` are still top-level ones.
    let is_top = |i: usize| {
        top.contains(&i)
            || model.parts[i]
                .parent
                .is_none_or(|p| model.parts[p].parent.is_none() && model.parts[p].name == "root")
    };
    let frames = touched
        .iter()
        .map(|&i| match model.parts[i].parent {
            _ if is_top(i) => Frame::Top,
            Some(p) if is_top(p) => Frame::Child,
            _ => Frame::Deep,
        })
        .collect();
    let moves = |i: usize| {
        steps.iter().any(|s| {
            matches!(s.target, Target::Part(slot, Prop::Tx | Prop::Ty | Prop::Tz)
                if touched[slot] == i)
        })
    };
    let keep_place = vanilla.map_or_else(Vec::new, |vanilla| {
        top.iter()
            .filter(|&&i| !moves(i))
            .filter_map(|&i| {
                let p = model.parts[i].parent?;
                let slot = touched.iter().position(|&t| t == p)?;
                // A `root` carries the whole model; what hangs from it follows.
                let root = model.parts[p].parent.is_none() && model.parts[p].name == "root";
                if !top.contains(&p) || root || !moves(p) || p >= vanilla.parts.len() {
                    return None;
                }
                let shift = absolute_pivot(&model.parts, p) - unscaled_pivot(vanilla, p);
                (shift.length() > 1e-3).then_some((i, slot, shift))
            })
            .collect()
    });
    Some(std::sync::Arc::new(Animations {
        steps,
        touched,
        keep_place,
        frames,
        vars: vars.len(),
        store: Mutex::new(Store::default()),
    }))
}

impl Animations {
    /// Part `i`'s pivot from the model's origin, with the translations the
    /// steps have written so far (in their frames) or vanilla's pose.
    fn abs_of(
        &self,
        model: &BakedEntityModel,
        anim: &PartAnim,
        state: &[PartState],
        i: usize,
    ) -> Vec3 {
        let part = &model.parts[i];
        let parent = |this: &Self| {
            part.parent
                .map_or(Vec3::ZERO, |p| this.abs_of(model, anim, state, p))
        };
        if let Some(slot) = self.touched.iter().position(|&p| p == i)
            && state[slot].dirty & D_POS != 0
        {
            let w = state[slot].pos;
            return match self.frames[slot] {
                Frame::Top => w + top_base(model, i),
                // Eternal: from where its parent rests, riding on the parent.
                Frame::Child => {
                    let p = part.parent.unwrap_or(i);
                    // Eternal: in the space of a scaled vanilla `root`.
                    parent(self) - absolute_pivot(&model.parts, p)
                        + w
                        + Vec3::new(0.0, 24.0, 0.0)
                        + top_base(model, p)
                }
                Frame::Deep => parent(self) + w,
            };
        }
        let rel = part.offset
            + anim
                .translation
                .iter()
                .find(|t| t.0 == i)
                .map_or(Vec3::ZERO, |t| t.1);
        parent(self) + rel
    }

    /// Runs the steps for one entity over `anim` (vanilla's pose of `model`),
    /// leaving the parts they wrote in it.
    pub fn apply(&self, model: &BakedEntityModel, anim: &mut PartAnim, inputs: &Inputs) {
        let mut stack = [0.0f32; STACK];
        let mut state = [PartState {
            rot: Vec3::ZERO,
            pos: Vec3::ZERO,
            scale: Vec3::ONE,
            visible: true,
            dirty: 0,
        }; 16];
        let mut heap;
        let state: &mut [PartState] = if self.touched.len() <= state.len() {
            &mut state[..self.touched.len()]
        } else {
            heap = vec![state[0]; self.touched.len()];
            &mut heap
        };
        for slot in 0..self.touched.len() {
            let i = self.touched[slot];
            let part = &model.parts[i];
            let rel = part.offset
                + anim
                    .translation
                    .iter()
                    .find(|t| t.0 == i)
                    .map_or(Vec3::ZERO, |t| t.1);
            let pos = match self.frames[slot] {
                Frame::Top => self.abs_of(model, anim, state, i) - top_base(model, i),
                Frame::Child => {
                    let p = part.parent.unwrap_or(i);
                    self.abs_of(model, anim, state, i) - self.abs_of(model, anim, state, p)
                        + absolute_pivot(&model.parts, p)
                        - Vec3::new(0.0, 24.0, 0.0)
                        - top_base(model, p)
                }
                Frame::Deep => rel,
            };
            let s = &mut state[slot];
            s.pos = pos;
            s.rot = anim
                .rotation
                .iter()
                .find(|r| r.0 == i)
                .map_or(part.default_rotation, |r| r.1);
            if let Some(sc) = anim.scale.iter().find(|x| x.0 == i) {
                s.visible = sc.1 != Vec3::ZERO;
                s.scale = if s.visible { sc.1 } else { Vec3::ONE };
            }
        }

        let id = inputs.0[Param::Id as usize] as i32;
        // Eternal: the mob's variables are taken out of the store and put
        // back after, so mobs can be animated on several threads at once
        // without waiting on each other.
        let (mut vars, idle) = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            if store.map.len() > 256 {
                store
                    .map
                    .retain(|_, (_, used)| used.elapsed() < Duration::from_secs(20));
            }
            let now = Instant::now();
            let entry = store.map.entry(id).or_insert_with(|| (Vec::new(), now));
            // How long its variables have sat unused, for `settle`; none yet
            // for a mob first seen.
            let idle = (!entry.0.is_empty()).then(|| entry.1.elapsed());
            entry.1 = now;
            let mut vars = std::mem::take(&mut entry.0);
            if vars.len() != self.vars {
                vars = vec![0.0; self.vars];
            }
            (vars, idle)
        };
        let mut rng =
            (id as u32).wrapping_mul(0x9E37_79B9) ^ inputs.0[Param::Age as usize].to_bits();
        // Eternal: catch the smoothed variables up before the first frame.
        if super::settle::needed(idle, inputs.0[Param::Age as usize]) {
            let rest = state.to_vec();
            let mut quiet = *inputs;
            quiet.set(Param::FrameTime, super::settle::STEP);
            let now = inputs.0[Param::FrameCounter as usize];
            let mut scratch = rest.clone();
            for pass in 0..super::settle::PASSES {
                quiet.set(
                    Param::FrameCounter,
                    now - (super::settle::PASSES - pass) as f32,
                );
                scratch.copy_from_slice(&rest);
                for step in &self.steps {
                    let v = run(&step.code, &quiet, &vars, &scratch, &mut rng, &mut stack);
                    match step.target {
                        Target::Var(slot) => vars[slot] = v,
                        Target::Ignore => {}
                        Target::Part(slot, p) => write(&mut scratch[slot], p, v),
                    }
                }
            }
        }

        for step in &self.steps {
            let v = run(&step.code, inputs, &vars, state, &mut rng, &mut stack);
            match step.target {
                Target::Var(slot) => vars[slot] = v,
                Target::Ignore => {}
                Target::Part(slot, p) => write(&mut state[slot], p, v),
            }
        }
        if let Some(entry) = self
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map
            .get_mut(&id)
        {
            entry.0 = vars;
        }

        for (slot, &i) in self.touched.iter().enumerate() {
            let s = &state[slot];
            if s.dirty & D_ROT != 0 {
                match anim.rotation.iter_mut().find(|r| r.0 == i) {
                    Some(r) => r.1 = s.rot,
                    None => anim.rotation.push((i, s.rot)),
                }
            }
            if s.dirty & D_POS != 0 {
                let part = &model.parts[i];
                let abs = self.abs_of(model, anim, state, i);
                // Eternal: a top-level part's translation is from the model
                // origin, whether or not a `root` carries it.
                let parent = if self.frames[slot] == Frame::Top {
                    top_base(model, i)
                } else {
                    part.parent
                        .map_or(Vec3::ZERO, |p| self.abs_of(model, anim, state, p))
                };
                let mut extra = abs - parent - part.offset;
                if part.parent.is_none() {
                    // The model scales a root's translation by its scale.
                    let k = model.part_scales.get(i).copied().unwrap_or(1.0);
                    if k != 0.0 {
                        extra /= k;
                    }
                }
                match anim.translation.iter_mut().find(|t| t.0 == i) {
                    Some(t) => t.1 = extra,
                    None => anim.translation.push((i, extra)),
                }
            }
            if s.dirty & D_SCALE != 0 {
                let sc = if s.visible { s.scale } else { Vec3::ZERO };
                match anim.scale.iter_mut().find(|x| x.0 == i) {
                    Some(x) => x.1 = sc,
                    None => anim.scale.push((i, sc)),
                }
            }
        }
        for &(child, slot, shift) in &self.keep_place {
            if state[slot].dirty & D_POS == 0 {
                continue;
            }
            // In the parent's own frame, where the child's offset is.
            match anim.translation.iter_mut().find(|t| t.0 == child) {
                Some(t) => t.1 += shift,
                None => anim.translation.push((child, shift)),
            }
        }
    }
}

/// Eternal: a vanilla pose as data (`crate::rig`): `part.prop = expression`
/// entries, compiled against `model`'s part names. Parts a model lacks are
/// skipped, as vanilla's models skip them.
pub fn compile_rig(
    entries: &[(String, String)],
    model: &BakedEntityModel,
) -> Option<std::sync::Arc<Animations>> {
    let kept = entries
        .iter()
        .filter(|(key, _)| {
            let part = key.rsplit_once('.').map_or("", |(part, _)| part);
            part == "var" || model.parts.iter().any(|p| p.name == part)
        })
        .cloned()
        .collect();
    let jem = JemModel {
        texture: None,
        texture_size: None,
        parts: Vec::new(),
        animations: vec![RawAnimations {
            id: None,
            part: None,
            entries: kept,
        }],
    };
    compile_over(&jem, model, None)
}

impl Animations {
    /// Eternal: how many lines compiled.
    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    /// Eternal: runs a rig's steps over `anim`, each part's `rx ry rz` its
    /// rotation, `tx ty tz` its own offset from its rest pivot (as
    /// [`PartAnim::translation`]), `sx sy sz` and `visible` its scale.
    /// Reading a part gives its rest, or what an earlier step wrote.
    pub fn apply_local(&self, model: &BakedEntityModel, anim: &mut PartAnim, inputs: &Inputs) {
        let mut stack = [0.0f32; STACK];
        // Eternal: this thread's scratch from the last call, as every mob
        // runs this each frame: two new lists apiece were 2% of a busy hub's
        // frame. Taken, not borrowed, so a nested call only allocates.
        let (mut state, mut vars) = SCRATCH.with(|scratch| scratch.take());
        state.clear();
        state.extend(self.touched.iter().map(|&i| {
            let rot = anim
                .rotation
                .iter()
                .find(|r| r.0 == i)
                .map_or(model.parts[i].default_rotation, |r| r.1);
            let pos = anim
                .translation
                .iter()
                .find(|t| t.0 == i)
                .map_or(Vec3::ZERO, |t| t.1);
            let scale = anim.scale.iter().find(|x| x.0 == i).map(|x| x.1);
            PartState {
                rot,
                pos,
                scale: scale.filter(|s| *s != Vec3::ZERO).unwrap_or(Vec3::ONE),
                visible: scale != Some(Vec3::ZERO),
                dirty: 0,
            }
        }));
        vars.clear();
        vars.resize(self.vars, 0.0);
        // At most one entry a touched part, written below.
        let room = self.touched.len();
        anim.rotation.reserve(room);
        anim.translation.reserve(room);
        anim.scale.reserve(room);
        let mut rng = (inputs.0[Param::Id as usize] as i32 as u32).wrapping_mul(0x9E37_79B9);
        for step in &self.steps {
            let v = run(&step.code, inputs, &vars, &state, &mut rng, &mut stack);
            match step.target {
                Target::Var(slot) => vars[slot] = v,
                Target::Ignore => {}
                Target::Part(slot, p) => write(&mut state[slot], p, v),
            }
        }
        for (slot, &i) in self.touched.iter().enumerate() {
            let s = &state[slot];
            if s.dirty & D_ROT != 0 {
                match anim.rotation.iter_mut().find(|r| r.0 == i) {
                    Some(r) => r.1 = s.rot,
                    None => anim.rotation.push((i, s.rot)),
                }
            }
            if s.dirty & D_POS != 0 {
                match anim.translation.iter_mut().find(|t| t.0 == i) {
                    Some(t) => t.1 = s.pos,
                    None => anim.translation.push((i, s.pos)),
                }
            }
            if s.dirty & D_SCALE != 0 {
                let sc = if s.visible { s.scale } else { Vec3::ZERO };
                match anim.scale.iter_mut().find(|x| x.0 == i) {
                    Some(x) => x.1 = sc,
                    None => anim.scale.push((i, sc)),
                }
            }
        }
        SCRATCH.with(|scratch| scratch.set((state, vars)));
    }
}

thread_local! {
    /// Eternal: [`Animations::apply_local`]'s part states and variables,
    /// kept between calls.
    static SCRATCH: std::cell::Cell<(Vec<PartState>, Vec<f32>)> =
        const { std::cell::Cell::new((Vec::new(), Vec::new())) };
}

/// Eternal: where a top-level part's `tx ty tz` are measured from: the
/// model origin, or the place of the `root` it hangs from. A horse's,
/// donkey's or mule's vanilla `root` sits off the origin to scale the model
/// about the feet, and vanilla's `neck.ty` (4 at rest, which Fresh Animations
/// compares against to tell grazing) is from there.
fn top_base(model: &BakedEntityModel, i: usize) -> Vec3 {
    model.parts[i]
        .parent
        .map(|p| &model.parts[p])
        .filter(|root| root.parent.is_none() && root.name == "root")
        .map_or(Vec3::ZERO, |root| root.offset)
}

fn write(s: &mut PartState, p: Prop, v: f32) {
    match p {
        Prop::Rx => (s.rot.x, s.dirty) = (v, s.dirty | D_ROT),
        Prop::Ry => (s.rot.y, s.dirty) = (v, s.dirty | D_ROT),
        Prop::Rz => (s.rot.z, s.dirty) = (v, s.dirty | D_ROT),
        Prop::Tx => (s.pos.x, s.dirty) = (v, s.dirty | D_POS),
        Prop::Ty => (s.pos.y, s.dirty) = (v, s.dirty | D_POS),
        Prop::Tz => (s.pos.z, s.dirty) = (v, s.dirty | D_POS),
        Prop::Sx => (s.scale.x, s.dirty) = (v, s.dirty | D_SCALE),
        Prop::Sy => (s.scale.y, s.dirty) = (v, s.dirty | D_SCALE),
        Prop::Sz => (s.scale.z, s.dirty) = (v, s.dirty | D_SCALE),
        Prop::Visible => (s.visible, s.dirty) = (v != 0.0, s.dirty | D_SCALE),
        Prop::VisibleBoxes => {}
    }
}

fn read(s: &PartState, p: Prop) -> f32 {
    match p {
        Prop::Rx => s.rot.x,
        Prop::Ry => s.rot.y,
        Prop::Rz => s.rot.z,
        Prop::Tx => s.pos.x,
        Prop::Ty => s.pos.y,
        Prop::Tz => s.pos.z,
        Prop::Sx => s.scale.x,
        Prop::Sy => s.scale.y,
        Prop::Sz => s.scale.z,
        Prop::Visible | Prop::VisibleBoxes => f32::from(u8::from(s.visible)),
    }
}

fn hash01(x: u32) -> f32 {
    let mut h = x.wrapping_mul(0x85EB_CA6B) ^ 0xC2B2_AE35;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

fn b(v: bool) -> f32 {
    f32::from(u8::from(v))
}

/// `st` is the caller's, kept across a mob's expressions rather than
/// zeroed again for each.
fn run(
    code: &[Op],
    inputs: &Inputs,
    vars: &[f32],
    parts: &[PartState],
    rng: &mut u32,
    st: &mut [f32; STACK],
) -> f32 {
    // Eternal: the compiler refuses code deeper than `STACK` and tracks
    // the depth through every branch, so `sp` stays in bounds; the checks
    // were a fifth of a Fresh Animations frame.
    let st = st.as_mut_ptr();
    // SAFETY: `0 <= i < STACK` per the compiler's depth check, above.
    let at = |i: usize| unsafe {
        debug_assert!(i < STACK);
        &mut *st.add(i)
    };
    let mut sp = 0;
    let mut pc = 0;
    while let Some(&op) = code.get(pc) {
        pc += 1;
        match op {
            Op::JumpIfZero(to) => {
                sp -= 1;
                if *at(sp) == 0.0 {
                    pc = to as usize;
                }
            }
            Op::JumpIfNonZero(to) => {
                sp -= 1;
                if *at(sp) != 0.0 {
                    pc = to as usize;
                }
            }
            Op::Jump(to) => pc = to as usize,
            Op::Bool => *at(sp - 1) = b(*at(sp - 1) != 0.0),
            Op::Const(c) => {
                *at(sp) = c;
                sp += 1;
            }
            Op::Param(p) => {
                *at(sp) = inputs.0[p as usize];
                sp += 1;
            }
            Op::Var(i) => {
                *at(sp) = vars[i as usize];
                sp += 1;
            }
            Op::Part(slot, p) => {
                *at(sp) = read(&parts[slot as usize], p);
                sp += 1;
            }
            Op::Neg => *at(sp - 1) = -*at(sp - 1),
            Op::Not => *at(sp - 1) = b(*at(sp - 1) == 0.0),
            Op::Bin(op) => {
                sp -= 1;
                *at(sp - 1) = bin(op, *at(sp - 1), *at(sp));
            }
            Op::BinK(op, k) => *at(sp - 1) = bin(op, *at(sp - 1), k),
            Op::AddK(k) => *at(sp - 1) += k,
            Op::SubK(k) => *at(sp - 1) -= k,
            Op::MulK(k) => *at(sp - 1) *= k,
            Op::DivK(k) => *at(sp - 1) /= k,
            Op::AddV(i) => *at(sp - 1) += vars[i as usize],
            Op::SubV(i) => *at(sp - 1) -= vars[i as usize],
            Op::MulV(i) => *at(sp - 1) *= vars[i as usize],
            Op::DivV(i) => *at(sp - 1) /= vars[i as usize],
            Op::AddP(p) => *at(sp - 1) += inputs.0[p as usize],
            Op::SubP(p) => *at(sp - 1) -= inputs.0[p as usize],
            Op::MulP(p) => *at(sp - 1) *= inputs.0[p as usize],
            Op::DivP(p) => *at(sp - 1) /= inputs.0[p as usize],
            Op::Add => {
                sp -= 1;
                *at(sp - 1) += *at(sp);
            }
            Op::Sub => {
                sp -= 1;
                *at(sp - 1) -= *at(sp);
            }
            Op::Mul => {
                sp -= 1;
                *at(sp - 1) *= *at(sp);
            }
            Op::Div => {
                sp -= 1;
                *at(sp - 1) /= *at(sp);
            }
            Op::Sin => *at(sp - 1) = at(sp - 1).sin(),
            Op::Cos => *at(sp - 1) = at(sp - 1).cos(),
            Op::MaxK(k) => *at(sp - 1) = at(sp - 1).max(k),
            Op::MinK(k) => *at(sp - 1) = at(sp - 1).min(k),
            Op::Call(f, n) => {
                let n = n as usize;
                let base = sp - n;
                // SAFETY: `base..sp` is within the stack, as above.
                let a = unsafe { std::slice::from_raw_parts(st.add(base), n) };
                let v = call(f, a, rng);
                *at(base) = v;
                sp = base + 1;
            }
        }
    }
    if sp == 0 { 0.0 } else { *at(sp - 1) }
}

fn bin(op: Bin, l: f32, r: f32) -> f32 {
    match op {
        Bin::Add => l + r,
        Bin::Sub => l - r,
        Bin::Mul => l * r,
        Bin::Div => l / r,
        Bin::Rem => l % r,
        Bin::Eq => b(l == r),
        Bin::Ne => b(l != r),
        Bin::Lt => b(l < r),
        Bin::Le => b(l <= r),
        Bin::Gt => b(l > r),
        Bin::Ge => b(l >= r),
    }
}

fn call(f: Func, a: &[f32], rng: &mut u32) -> f32 {
    match f {
        Func::Sin => a[0].sin(),
        Func::MthSin => eternal_core::util::mth_sin(a[0]),
        Func::MthCos => eternal_core::util::mth_cos(a[0]),
        Func::Rem => a[0] % a[1],
        Func::Cos => a[0].cos(),
        Func::Tan => a[0].tan(),
        Func::Asin => a[0].asin(),
        Func::Acos => a[0].acos(),
        Func::Atan => a[0].atan(),
        Func::Atan2 => a[0].atan2(a[1]),
        Func::ToRad => a[0].to_radians(),
        Func::ToDeg => a[0].to_degrees(),
        Func::Min => a.iter().copied().fold(f32::INFINITY, f32::min),
        Func::Max => a.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        Func::Clamp => a[0].max(a[1]).min(a[2]),
        Func::Abs => a[0].abs(),
        Func::Floor => a[0].floor(),
        Func::Ceil => a[0].ceil(),
        Func::Round => (a[0] + 0.5).floor(),
        Func::Signum => {
            if a[0] > 0.0 {
                1.0
            } else if a[0] < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        Func::Sqrt => a[0].sqrt(),
        Func::Exp => a[0].exp(),
        Func::Log => a[0].ln(),
        Func::Pow => a[0].powf(a[1]),
        Func::Frac => a[0] - a[0].floor(),
        Func::WrapRad => {
            let tau = std::f32::consts::TAU;
            let r = a[0].rem_euclid(tau);
            if r >= std::f32::consts::PI {
                r - tau
            } else {
                r
            }
        }
        Func::WrapDeg => {
            let r = a[0].rem_euclid(360.0);
            if r >= 180.0 { r - 360.0 } else { r }
        }
        Func::Fmod => a[0] - a[1] * (a[0] / a[1]).floor(),
        Func::Lerp => a[1] + a[0] * (a[2] - a[1]),
        Func::Random => match a.first() {
            Some(seed) => hash01(seed.to_bits()),
            None => {
                *rng = rng.wrapping_add(0x9E37_79B9);
                hash01(*rng)
            }
        },
        Func::If => {
            // (cond, value)..., else
            let mut i = 0;
            while i + 1 < a.len() {
                if a[i] != 0.0 {
                    return a[i + 1];
                }
                i += 2;
            }
            a[a.len() - 1]
        }
        Func::Between => b(a[0] >= a[1] && a[0] <= a[2]),
        Func::Equals => b((a[0] - a[1]).abs() <= a[2]),
        Func::In => b(a[1..].contains(&a[0])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity_model::bake_pig_model;

    fn eval(src: &str) -> f32 {
        eval_with(src, &Inputs::default())
    }

    fn eval_with(src: &str, inputs: &Inputs) -> f32 {
        let mut touched = Vec::new();
        let mut vars = HashMap::new();
        let resolve = |_: &str| None;
        let mut scope = Scope {
            resolve: &resolve,
            touched: &mut touched,
            vars: &mut vars,
        };
        let code = compile_expr(src, &mut scope).unwrap_or_else(|e| panic!("{src}: {e}"));
        run(&code, inputs, &[], &[], &mut 7, &mut [0.0; STACK])
    }

    /// Eternal: pack expressions come in every shape; random token runs
    /// (deep nesting, missing arguments, stray operators, part and variable
    /// reads) either compile and run with the stack in bounds or are
    /// refused, never panic. `run` reads its stack unchecked, trusting the
    /// compiler's depth count, so this also checks that count.
    #[test]
    fn random_expressions_compile_or_are_refused() {
        const ATOMS: &[&str] = &[
            "1",
            "0.5",
            "-2",
            "1e3",
            "pi",
            "true",
            "false",
            "limb_swing",
            "age",
            "head_yaw",
            "is_hurt",
            "head.rx",
            "body.ty",
            "var.a",
            "varb.b",
            "this.rx",
            "nbt(x, raw:y)",
            "missing.rx",
            "",
            "(",
            ")",
            ",",
        ];
        const OPS: &[&str] = &[
            "+", "-", "*", "/", "%", "!", "==", "!=", "<", "<=", ">", ">=", "&&", "||", "?", ":",
        ];
        const FUNCS: &[&str] = &[
            "sin", "cos", "tan", "asin", "acos", "atan", "torad", "todeg", "min", "max", "clamp",
            "abs", "floor", "ceil", "round", "signum", "sqrt", "exp", "log", "pow", "frac",
            "wraprad", "wrapdeg", "fmod", "lerp", "random", "if", "ifb", "between", "equals", "in",
            "mth_sin", "mth_cos", "rem", "nope",
        ];
        struct Rng(u32);
        impl Rng {
            fn next(&mut self) -> usize {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 17;
                self.0 ^= self.0 << 5;
                self.0 as usize
            }
        }
        /// A random expression, nested up to `depth`: mostly well formed,
        /// with wrong argument counts now and then.
        fn expr(r: &mut Rng, depth: u32, out: &mut String) {
            let leaf = depth == 0 || r.next() % 4 == 0;
            match if leaf { 0 } else { 1 + r.next() % 4 } {
                0 => out.push_str(ATOMS[r.next() % (ATOMS.len() - 4)]),
                1 => {
                    out.push_str(["-", "!", ""][r.next() % 3]);
                    out.push('(');
                    expr(r, depth - 1, out);
                    out.push(')');
                }
                2 => {
                    expr(r, depth - 1, out);
                    out.push_str(OPS[r.next() % (OPS.len() - 2)]);
                    expr(r, depth - 1, out);
                }
                3 => {
                    expr(r, depth - 1, out);
                    out.push('?');
                    expr(r, depth - 1, out);
                    out.push(':');
                    expr(r, depth - 1, out);
                }
                _ => {
                    out.push_str(FUNCS[r.next() % FUNCS.len()]);
                    out.push('(');
                    for i in 0..r.next() % 6 {
                        if i > 0 {
                            out.push(',');
                        }
                        expr(r, depth - 1, out);
                    }
                    out.push(')');
                }
            }
        }
        let mut r = Rng(0x9e37_79b9);
        let pig = bake_pig_model();
        let mut compiled = 0;
        for i in 0..40_000 {
            let mut src = String::new();
            let depth = 1 + r.next() as u32 % 12;
            expr(&mut r, depth, &mut src);
            // A quarter damaged: a character dropped or one of the tokens
            // spliced in somewhere.
            if i % 4 == 0 && !src.is_empty() {
                let at = r.next() % src.len();
                if src.is_char_boundary(at) && src.is_char_boundary(at + 1) {
                    if r.next() % 2 == 0 {
                        src.remove(at);
                    } else {
                        src.insert_str(at, OPS[r.next() % OPS.len()]);
                    }
                }
            }
            let mut touched = Vec::new();
            let mut vars = HashMap::new();
            let resolve = |name: &str| cem::resolve_part(&pig.parts, name);
            let mut scope = Scope {
                resolve: &resolve,
                touched: &mut touched,
                vars: &mut vars,
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if let Ok(code) = compile_expr(&src, &mut scope) {
                    let var_values = vec![0.0; scope.vars.len()];
                    let parts = vec![
                        PartState {
                            rot: Vec3::ZERO,
                            pos: Vec3::ZERO,
                            scale: Vec3::ONE,
                            visible: true,
                            dirty: 0,
                        };
                        scope.touched.len()
                    ];
                    run(
                        &code,
                        &Inputs::default(),
                        &var_values,
                        &parts,
                        &mut 7,
                        &mut [0.0; STACK],
                    );
                    true
                } else {
                    false
                }
            }));
            match result {
                Ok(true) => compiled += 1,
                Ok(false) => {}
                Err(_) => panic!("panicked on {src:?}"),
            }
        }
        // Enough of them compile that the run half is exercised.
        assert!(compiled > 1_000, "only {compiled} compiled");

        // Chains around the stack's size, each shape keeping more values
        // live: they run within it or are refused as too deep.
        let shapes: [(&str, &str, &str); 5] = [
            ("1+(", "1", ")"),
            ("max(1,", "2", ")"),
            ("clamp(1,2,", "3", ")"),
            ("lerp(0.5,head.rx,", "body.ty", ")"),
            ("true?1:(", "0", ")"),
        ];
        let mut refused = 0;
        for (open, leaf, close) in shapes {
            for n in 1..=80 {
                let src = format!("{}{leaf}{}", open.repeat(n), close.repeat(n));
                let mut touched = Vec::new();
                let mut vars = HashMap::new();
                let resolve = |name: &str| cem::resolve_part(&pig.parts, name);
                let mut scope = Scope {
                    resolve: &resolve,
                    touched: &mut touched,
                    vars: &mut vars,
                };
                match compile_expr(&src, &mut scope) {
                    Ok(code) => {
                        let parts = vec![
                            PartState {
                                rot: Vec3::ZERO,
                                pos: Vec3::ZERO,
                                scale: Vec3::ONE,
                                visible: true,
                                dirty: 0,
                            };
                            scope.touched.len()
                        ];
                        run(
                            &code,
                            &Inputs::default(),
                            &[],
                            &parts,
                            &mut 7,
                            &mut [0.0; STACK],
                        );
                    }
                    Err(_) => refused += 1,
                }
            }
        }
        assert!(refused > 0, "no chain reached the stack's size");

        // Nesting far past any stack: refused, not a stack overflow in the
        // recursive parser (which would end the process, not panic).
        for (open, close) in [("(", ")"), ("-", ""), ("!", ""), ("sin(", ")")] {
            let src = format!("{}1{}", open.repeat(200_000), close.repeat(200_000));
            let mut touched = Vec::new();
            let mut vars = HashMap::new();
            let resolve = |_: &str| None;
            let mut scope = Scope {
                resolve: &resolve,
                touched: &mut touched,
                vars: &mut vars,
            };
            assert!(compile_expr(&src, &mut scope).is_err(), "{open}");
        }
    }

    #[test]
    fn nbt_tests_read_the_held_items_and_flight() {
        let mut i = Inputs::default();
        i.set_bool(Param::OffShield, true);
        i.set_bool(Param::NbtFlying, true);
        assert_eq!(
            eval_with("nbt(Inventory, raw:iregex:.*Slot:-106b.*shield.*)", &i),
            1.0
        );
        assert_eq!(
            eval_with("nbt(SelectedItem.id, raw:iregex:.*shield.*)", &i),
            0.0
        );
        assert_eq!(eval_with("nbt( abilities.flying, 1 ) + 2", &i), 3.0);
        assert_eq!(eval_with("nbt( abilities.flying, 0 )", &i), 0.0);
        assert_eq!(eval_with("is_jumping || is_paused", &i), 0.0);
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(eval("1 + 2 * 3"), 7.0);
        assert_eq!(eval("(1 + 2) * 3"), 9.0);
        assert_eq!(eval("10 - 4 - 3"), 3.0);
        assert_eq!(eval("-2 * -3"), 6.0);
        assert_eq!(eval("7 % 4 + 8 / 4"), 5.0);
        assert_eq!(eval("2 + 3 > 4 && 1 < 2"), 1.0);
        assert_eq!(eval("1 > 2 || 3 >= 3"), 1.0);
        assert_eq!(eval("!(1 == 1) || 2 != 2"), 0.0);
        assert_eq!(eval("true && !false"), 1.0);
        assert_eq!(eval(".5 + 1e1 + 2f"), 12.5);
    }

    #[test]
    fn functions() {
        assert!((eval("sin(pi / 2)") - 1.0).abs() < 1e-6);
        assert!((eval("cos(0)") - 1.0).abs() < 1e-6);
        assert!((eval("torad(180)") - std::f32::consts::PI).abs() < 1e-6);
        assert!((eval("todeg(pi)") - 180.0).abs() < 1e-4);
        assert_eq!(eval("abs(-3) + min(4, 2, 9) + max(1, 5)"), 10.0);
        assert_eq!(eval("clamp(7, 0, 5) + clamp(-1, 0, 5)"), 5.0);
        assert_eq!(
            eval("floor(1.7) + ceil(1.2) + round(2.5) + round(-0.5)"),
            1.0 + 2.0 + 3.0
        );
        assert!((eval("frac(2.25)") - 0.25).abs() < 1e-6);
        assert_eq!(eval("pow(2, 10) + sqrt(16)"), 1028.0);
        assert_eq!(eval("lerp(0.25, 10, 20)"), 12.5);
        assert_eq!(eval("fmod(-1, 3)"), 2.0);
        assert_eq!(eval("if(0, 1, 0, 2, 3)"), 3.0);
        assert_eq!(eval("if(1 > 0, 4, 5)"), 4.0);
        assert_eq!(eval("if(0, 1, 1, 2, 3)"), 2.0);
        assert_eq!(eval("if(1, 1, 1, 2, 3)"), 1.0);
        assert_eq!(eval("if(0, 1, 0, 2, 0, 3, 4) * 2"), 8.0);
        assert_eq!(eval("1 + if(2 > 1, if(0, 5, 6), 7) * 10"), 61.0);
        assert_eq!(eval("if(0 || 0, 1, 1 && 0, 2, 1 || 0, 3, 4)"), 3.0);
        assert_eq!(eval("0 && 1 || 1"), 1.0);
        assert_eq!(eval("1 || 0 && 0"), 1.0);
        assert_eq!(eval("2 && 3"), 1.0);
        assert_eq!(eval("0 || 0.5"), 1.0);
        assert_eq!(eval("-if(1, 2, 3)"), -2.0);
        // Constants fold, but never across where a branch lands.
        assert_eq!(eval("if(1, 5, 3) * 2"), 10.0);
        assert_eq!(eval("if(0, 5, 3) * 2"), 6.0);
        assert_eq!(eval("if(1, 5, 0, 4, 3) - 1"), 4.0);
        assert_eq!(eval("(1 || 0) * 2 + (0 && 1) * 7"), 2.0);
        assert_eq!(eval("-(0 || 0) + !(0 && 1)"), 1.0);
        assert!((eval("torad(180) / 2 + pi * 0") - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(eval("clamp(5, -1, 1) + clamp(-5, -1, 1) * 10"), -9.0);
        assert_eq!(eval("if(1, 4, 0) - if(0, 0, 1) * 2 / if(1, 4, 0)"), 3.5);
        assert!((eval("sin(torad(90)) + cos(0)") - 2.0).abs() < 1e-6);
        assert_eq!(
            eval("between(3, 1, 5) + equals(1, 1.05, 0.1) + in(3, 1, 2, 3)"),
            3.0
        );
        let r = eval("random()");
        assert!((0.0..1.0).contains(&r));
        assert_eq!(eval("random(5)"), eval("random(5)"));
        assert_ne!(eval("random(5)"), eval("random(6)"));
    }

    #[test]
    fn bad_expressions_are_errors() {
        let mut touched = Vec::new();
        let mut vars = HashMap::new();
        let resolve = |_: &str| None;
        for src in [
            "1 +",
            "foo",
            "sin()",
            "if(1, 2)",
            "(1",
            "1 2",
            "head.rx",
            "sin(1, 2)",
        ] {
            let mut scope = Scope {
                resolve: &resolve,
                touched: &mut touched,
                vars: &mut vars,
            };
            assert!(compile_expr(src, &mut scope).is_err(), "{src}");
        }
    }

    #[test]
    fn reads_the_entity() {
        let mut i = Inputs::default();
        i.set(Param::LimbSwing, 2.0);
        i.set(Param::Age, 10.0);
        i.set_bool(Param::IsHurt, true);
        assert_eq!(eval_with("limb_swing * 3 + if(is_hurt, age, 0)", &i), 16.0);
    }

    const JEM: &str = r#"{
        "models": [
            {"part": "head", "id": "head", "invertAxis": "xy", "translate": [0, -12, 6],
             "animations": [
                {"var.t": "age * 0.1",
                 "this.ry": "sin(var.t) * 2",
                 "this.tx": "this.tx + 1",
                 "body.visible": "!is_hurt"},
                {"varb.fast": "limb_speed > 0.5", "this.rx": "if(varb.fast, 1, 2)",
                 "render.shadow_size": "0.5", "this.bogus": "1", "this.rz": "nope"}
             ]}
        ]
    }"#;

    #[test]
    fn animations_keep_file_order_and_skip_bad_lines() {
        let raw = read_animations(JEM);
        assert_eq!(raw.len(), 1);
        let keys: Vec<_> = raw[0].entries.iter().map(|e| e.0.as_str()).collect();
        // Not sorted: `var.t` comes before the `this.ry` reading it.
        assert_eq!(
            keys,
            [
                "var.t",
                "this.ry",
                "this.tx",
                "body.visible",
                "varb.fast",
                "this.rx",
                "render.shadow_size",
                "this.bogus",
                "this.rz"
            ]
        );
    }

    #[test]
    fn runs_against_a_model() {
        let vanilla = bake_pig_model();
        let jem = cem::parse_jem(JEM, &|_| None).unwrap();
        let model = cem::apply(&jem, &vanilla).unwrap();
        let anims = compile(&jem, &model).expect("compiles");
        // `this.bogus` and `this.rz = nope` are dropped; `render.*` is kept
        // as a no-op.
        assert_eq!(anims.steps.len(), 7);
        let head = cem::resolve_part(&model.parts, "head").unwrap();
        let body = cem::resolve_part(&model.parts, "body").unwrap();

        let mut inputs = Inputs::default();
        inputs.set(Param::Age, 5.0);
        inputs.set(Param::LimbSpeed, 0.8);
        let mut anim = PartAnim::default();
        anims.apply(&model, &mut anim, &inputs);
        let rot = anim.rotation.iter().find(|r| r.0 == head).unwrap().1;
        assert!((rot.y - 0.5f32.sin() * 2.0).abs() < 1e-6);
        assert_eq!(rot.x, 1.0, "varb.fast");
        let t = anim.translation.iter().find(|t| t.0 == head).unwrap().1;
        assert_eq!(t, Vec3::new(1.0, 0.0, 0.0), "tx is relative to the pivot");
        // Not hurt: the body stays visible (written as visible, so scale 1).
        let s = anim.scale.iter().find(|s| s.0 == body).unwrap().1;
        assert_eq!(s, Vec3::ONE);

        // Hurt hides it; a vanilla pose is the starting point.
        inputs.set_bool(Param::IsHurt, true);
        let mut anim = PartAnim::default();
        anim.rotation.push((head, Vec3::new(0.0, 0.0, 0.7)));
        anims.apply(&model, &mut anim, &inputs);
        assert_eq!(
            anim.scale.iter().find(|s| s.0 == body).unwrap().1,
            Vec3::ZERO
        );
        let rot = anim.rotation.iter().find(|r| r.0 == head).unwrap().1;
        assert_eq!(rot.z, 0.7, "unwritten axes keep vanilla's pose");
    }

    /// Fresh Animations' `tx ty tz`: a jem entry's are its pivot from the
    /// origin, a direct submodel's the same less 24 on y (from its parent at
    /// rest, riding on it), a deeper one's relative to its parent.
    #[test]
    fn translations_are_read_in_the_frame_of_their_depth() {
        let vanilla = bake_pig_model();
        let jem = cem::parse_jem(
            r#"{"models": [{"part": "head", "id": "head", "invertAxis": "xy", "translate": [0, -12, 6],
                "submodels": [{"id": "a", "invertAxis": "xy", "translate": [0, 14, -6],
                    "submodels": [{"id": "b", "invertAxis": "xy", "translate": [-3, -2, -4]}]}],
                "animations": [{"head.tx": "1", "a.ty": "-10 + 0 * head.ty", "b.tz": "b.tz + 1"}]}]}"#,
            &|_| None,
        )
        .unwrap();
        let model = cem::apply(&jem, &vanilla).unwrap();
        let anims = compile(&jem, &model).unwrap();
        let find = |n: &str| model.parts.iter().position(|p| p.name == n).unwrap();
        let (head, a, b) = (find("head"), find("a"), find("b"));
        let mut anim = PartAnim::default();
        anims.apply(&model, &mut anim, &Inputs::default());
        let t = |i: usize| anim.translation.iter().find(|t| t.0 == i).map(|t| t.1);
        // The head, a pivot at x = 1 rather than 0.
        assert_eq!(t(head), Some(Vec3::new(1.0, 0.0, 0.0)));
        // `a` at y_down 14 from the origin (-10 + 24) while the head rests at
        // y_down 12; it rode at (0, -2) from the head, so 4 lower. It moves
        // with the head, so the head's step to the side is its own too.
        assert_eq!(t(a), Some(Vec3::new(0.0, 4.0, 0.0)));
        // `b` stays relative to `a`; reading its own tz saw the rest (-4).
        assert_eq!(t(b), Some(Vec3::new(0.0, 0.0, 1.0)));
    }

    #[test]
    fn wrapping_functions() {
        assert!((eval("wraprad(torad(190))") - (-170f32).to_radians()).abs() < 1e-5);
        assert!((eval("wraprad(-1)") + 1.0).abs() < 1e-6);
        assert!((eval("wrapdeg(370)") - 10.0).abs() < 1e-4);
    }

    #[test]
    fn variables_persist_per_entity() {
        let vanilla = bake_pig_model();
        let jem = cem::parse_jem(
            r#"{"models": [{"part": "head", "id": "head", "invertAxis": "xy", "translate": [0, -12, 6],
                "animations": [{"var.n": "var.n + 1", "this.rx": "var.n"}]}]}"#,
            &|_| None,
        )
        .unwrap();
        let model = cem::apply(&jem, &vanilla).unwrap();
        let anims = compile(&jem, &model).unwrap();
        let head = cem::resolve_part(&model.parts, "head").unwrap();
        let rx = |id: f32| {
            let mut inputs = Inputs::default();
            inputs.set(Param::Id, id);
            let mut anim = PartAnim::default();
            anims.apply(&model, &mut anim, &inputs);
            anim.rotation.iter().find(|r| r.0 == head).unwrap().1.x
        };
        assert_eq!((rx(1.0), rx(1.0), rx(2.0), rx(1.0)), (1.0, 2.0, 1.0, 3.0));
    }

    /// A variable that eases toward the entity (`drag`) starts at the
    /// entity's value for a model first drawn after it spawned, rather than
    /// at 0 and a second of catching up; a fresh spawn is left to the pack.
    #[test]
    fn smoothed_variables_start_settled() {
        let vanilla = bake_pig_model();
        let jem = cem::parse_jem(
            r#"{"models": [{"part": "head", "id": "head", "invertAxis": "xy", "translate": [0, -12, 6],
                "animations": [{"var.drag": "pos_y*min(1,frame_time*16) +var.drag*max(0,1-frame_time*16)",
                                "this.rx": "var.drag"}]}]}"#,
            &|_| None,
        )
        .unwrap();
        let model = cem::apply(&jem, &vanilla).unwrap();
        let anims = compile(&jem, &model).unwrap();
        let head = cem::resolve_part(&model.parts, "head").unwrap();
        let rx = |id: f32, age: f32| {
            let mut inputs = Inputs::default();
            inputs.set(Param::Id, id);
            inputs.set(Param::Age, age);
            inputs.set(Param::PosY, 64.0);
            inputs.set(Param::FrameTime, 0.01);
            inputs.set(Param::FrameCounter, 500.0);
            let mut anim = PartAnim::default();
            anims.apply(&model, &mut anim, &inputs);
            anim.rotation.iter().find(|r| r.0 == head).unwrap().1.x
        };
        let settled = rx(1.0, 100.0);
        assert!((settled - 64.0).abs() < 0.5, "{settled}");
        // Just spawned: the pack's own `age < 9` branch is what snaps it.
        let spawned = rx(2.0, 2.0);
        assert!(spawned < 64.0 * 0.2, "{spawned}");
    }

    #[test]
    fn no_animations_compiles_to_nothing() {
        let vanilla = bake_pig_model();
        let jem = cem::parse_jem(
            r#"{"models": [{"part": "head", "invertAxis": "xy", "translate": [0, -12, 6]}]}"#,
            &|_| None,
        )
        .unwrap();
        let model = cem::apply(&jem, &vanilla).unwrap();
        assert!(compile(&jem, &model).is_none());
    }

    /// Eternal: Fresh Animations' villager puts `head` at the feet and its
    /// steps lift it to the neck; the hat it never moves rides on the head,
    /// where vanilla has it, instead of 24 pixels above.
    #[test]
    fn an_unmoved_entry_rides_on_a_parent_the_steps_lift() {
        const VILLAGER: &str = r#"{"textureSize": [64, 64], "models": [
            {"part": "head", "id": "head", "invertAxis": "xy", "translate": [0, 0, 0],
             "animations": [{"head.ty": "0.25", "nose.ty": "0"}]},
            {"part": "headwear", "id": "headwear", "invertAxis": "xy", "translate": [0, -24, 0],
             "boxes": [{"coordinates": [-4, 24, -4, 8, 10, 8], "textureOffset": [32, 0]}]},
            {"part": "nose", "id": "nose", "invertAxis": "xy", "translate": [0, -24, 0],
             "boxes": [{"coordinates": [-4, 24, -4, 8, 10, 8], "textureOffset": [0, 0]}]}
        ]}"#;
        let jem = super::super::cem::parse_jem(VILLAGER, &|_| None).unwrap();
        let vanilla = crate::entity_model::bake_villager_model(false);
        let model = super::super::cem::apply(&jem, &vanilla).unwrap();
        let anims = compile_over(&jem, &model, Some(&vanilla)).unwrap();
        let mut anim = PartAnim::default();
        anims.apply(&model, &mut anim, &Inputs::default());
        let transforms = model.compute_part_transforms(&anim);
        let at = |name: &str| {
            let i = model.parts.iter().position(|p| p.name == name).unwrap();
            transforms[i].transform_point3(Vec3::ZERO) * 16.0
        };
        assert!(
            (at("hat") - at("head")).length() < 1e-3,
            "{} {}",
            at("hat"),
            at("head")
        );
        assert!((at("nose") - at("head")).length() < 1e-3);
    }
}

#[cfg(test)]
mod fold_tests {
    use super::*;

    fn code(src: &str) -> Vec<Op> {
        let mut touched = Vec::new();
        let mut vars = HashMap::new();
        let resolve = |_: &str| None;
        let mut scope = Scope {
            resolve: &resolve,
            touched: &mut touched,
            vars: &mut vars,
        };
        compile_expr(src, &mut scope).unwrap()
    }

    /// Eternal: constant work is done once, when compiling.
    #[test]
    fn constants_fold_to_one_op() {
        assert!(matches!(
            code("torad(20) * -2 + pi / 5")[..],
            [Op::Const(_)]
        ));
        assert!(matches!(code("random(3) + 1")[..], [Op::Const(_)]));
        // An unseeded `random()` stays a call.
        assert!(
            code("random() + 1")
                .iter()
                .any(|op| matches!(op, Op::Call(..)))
        );
    }

    /// Eternal: an operation's right side is part of its op, and sin, cos,
    /// torad and constant clamps skip the generic call; still 8 bytes an op.
    #[test]
    fn common_operations_fuse() {
        assert_eq!(std::mem::size_of::<Op>(), 8);
        assert!(matches!(
            code("limb_swing * 2")[..],
            [Op::Param(_), Op::MulK(_)]
        ));
        assert!(matches!(
            code("age + limb_speed")[..],
            [Op::Param(_), Op::AddP(_)]
        ));
        assert!(matches!(
            code("clamp(age, -1, 1)")[..],
            [Op::Param(_), Op::MaxK(_), Op::MinK(_)]
        ));
        assert!(matches!(code("sin(age)")[..], [Op::Param(_), Op::Sin]));
        // Where a jump lands right before the operator, nothing fuses
        // across it.
        assert!(matches!(
            code("if(age, 1, 2) + limb_speed").last(),
            Some(Op::AddP(_))
        ));
        assert!(matches!(
            code("age + if(limb_speed, 1, 2)").last(),
            Some(Op::Add)
        ));
    }
}
