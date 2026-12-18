//! Per-mob animation inputs (vanilla renderers' extractRenderState).

#[allow(unused_imports)]
use super::*;

/// Vanilla `PiglinRenderer.extractRenderState` with `Piglin.getArmPose` and
/// `PiglinBrute.getArmPose`; a zombified piglin keeps the `DEFAULT` pose.
pub(super) fn piglin_anims(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
    item_tags: &eternal_game::recipe::ItemTags,
) -> eternal_models::entity_model::PiglinAnims {
    use eternal_models::entity_model::PiglinArmPose;
    use pomme_registry::builtin::{DataComponentKind, ItemKind};
    let held = |slot| e.equipment(slot).and_then(|stack| stack.as_present());
    let (main, off) = (held(EquipmentSlot::Mainhand), held(EquipmentSlot::Offhand));
    // `AbstractPiglin.isHoldingMeleeWeapon`.
    let melee = e.aggressive && main.is_some_and(|d| d.has_component(DataComponentKind::Tool));
    let arm_pose = match e.entity_type {
        EntityKind::PiglinBrute if melee => PiglinArmPose::AttackingWithMeleeWeapon,
        EntityKind::Piglin if e.is_dancing => PiglinArmPose::Dancing,
        EntityKind::Piglin if off.is_some_and(|d| item_tags.is_tagged("piglin_loved", d.kind)) => {
            PiglinArmPose::AdmiringItem
        }
        EntityKind::Piglin if melee => PiglinArmPose::AttackingWithMeleeWeapon,
        EntityKind::Piglin if e.is_charging_crossbow => PiglinArmPose::CrossbowCharge,
        // `isHolding(Items.CROSSBOW) &&
        // CrossbowItem.isCharged(getWeaponItem())`.
        EntityKind::Piglin
            if e.is_holding(ItemKind::Crossbow)
                && main
                    .and_then(|d| d.component::<pomme_item::components::ChargedProjectiles>())
                    .is_some_and(|charged| !charged.items.is_empty()) =>
        {
            PiglinArmPose::CrossbowHold
        }
        _ => PiglinArmPose::Default,
    };
    armed_anims(e, alpha, arm_pose)
}

/// Vanilla `IllagerRenderer.extractRenderState` with each illager's
/// `getArmPose`.
// TODO: a casting spellcaster's `ENTITY_EFFECT` hand particles
// (`SpellcasterIllager.tick`; no entity effect particle yet).
pub(super) fn illager_anims(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
) -> eternal_models::entity_model::IllagerAnims {
    use eternal_models::entity_model::IllagerArmPose as Pose;
    use pomme_registry::builtin::ItemKind;
    // `SpellcasterIllager.isCastingSpell`.
    let casting = e.spell_id > 0;
    let arm_pose = match e.entity_type {
        EntityKind::Pillager if e.is_charging_crossbow => Pose::CrossbowCharge,
        EntityKind::Pillager if e.is_holding(ItemKind::Crossbow) => Pose::CrossbowHold,
        EntityKind::Pillager if e.aggressive => Pose::Attacking,
        EntityKind::Pillager => Pose::Neutral,
        EntityKind::Vindicator if e.aggressive => Pose::Attacking,
        EntityKind::Evoker | EntityKind::Illusioner if casting => Pose::Spellcasting,
        EntityKind::Vindicator | EntityKind::Evoker if e.is_celebrating => Pose::Celebrating,
        EntityKind::Illusioner if e.aggressive => Pose::BowAndArrow,
        _ => Pose::Crossed,
    };
    armed_anims(e, alpha, arm_pose)
}

/// Vanilla `WardenRenderer.extractRenderState`, and its emissive layers'
/// alphas as the overlay tints; a layer at most `1.0E-5` is skipped, and all
/// of them while it's invisible.
pub(super) fn warden_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let w = &e.warden;
    let clock = |start: Option<u32>| start.map(|start| anim_clock_secs(e, start, alpha));
    let warden = eternal_models::entity_model::WardenAnims {
        tendril: w.tendril_animation(alpha),
        heart: w.heart_animation(alpha),
        roar: clock(w.roar_start()),
        sniff: clock(w.sniff_start()),
        emerge: clock(w.emerge_start()),
        digging: clock(w.digging_start()),
        attack: clock(w.attack_start()),
        sonic_boom: clock(w.sonic_boom_start()),
    };
    let alphas =
        eternal_models::entity_model::warden_layer_alphas(e.age_in_ticks as f32 + alpha, &warden);
    let mut overlay_tints = [None; MAX_OVERLAYS];
    for (tint, layer_alpha) in overlay_tints.iter_mut().zip(alphas) {
        *tint = (!e.is_invisible && layer_alpha > 1.0e-5).then_some([1.0, 1.0, 1.0, layer_alpha]);
    }
    EntityExtras {
        kind_data: KindData::Warden(warden),
        overlay_tints,
        ..Default::default()
    }
}

/// Vanilla `GuardianRenderer.extractRenderState`: what its eye watches (its
/// attack target, else the camera entity) and the beam to its target.
pub(super) fn guardian_anims(
    e: &eternal_game::entity::LivingEntity,
    partial: f32,
    game: &GameState,
    camera_eye: Option<glam::DVec3>,
) -> eternal_models::entity_model::GuardianAnims {
    use eternal_models::entity_model::{GuardianAnims, GuardianBeam};
    if !eternal_game::entity::is_guardian(e.entity_type) {
        return GuardianAnims::default();
    }
    // The attack target's middle and eye, as `GuardianRenderer.getPosition`
    // and `getEyePosition` find them.
    let target = (e.guardian.attack_target != 0)
        .then(|| {
            let id = e.guardian.attack_target;
            if id == game.player.entity_id {
                let pos = game
                    .player
                    .prev_position
                    .lerp(game.player.position, f64::from(partial));
                Some((
                    *pos + glam::DVec3::Y * game.player.height() * 0.5,
                    *pos + glam::DVec3::Y * f64::from(game.player.target_eye_height()),
                ))
            } else {
                let target = game.entity_store.living.get(&id)?;
                let pos = target
                    .prev_position
                    .lerp(target.position, f64::from(partial));
                let height = eternal_game::entity::living_entity_dimensions(target).height;
                Some((
                    *pos + glam::DVec3::Y * f64::from(height) * 0.5,
                    *target.eye_position(partial),
                ))
            }
        })
        .flatten();
    let eye = *e.eye_position(partial);
    let look_at = if e.guardian.attack_target != 0 {
        target.map(|(_, target_eye)| target_eye)
    } else {
        camera_eye
    };
    GuardianAnims {
        spikes: e.guardian.spikes(partial),
        tail: e.guardian.tail(partial),
        look: look_at.map(|look_at| (eye, look_at, e.view_look(partial).as_vec().as_dvec3())),
        beam: target.map(|(middle, _)| GuardianBeam {
            vector: (middle - eye).as_vec3(),
            eye_height: (eye.y - e.prev_position.lerp(e.position, f64::from(partial)).y) as f32,
            time: e.guardian.attack_time(partial),
            scale: e.guardian.attack_scale(e.entity_type, partial),
        }),
    }
}

/// `ArmedEntityRenderState`'s main arm and use clock, with the renderer's
/// `arm_pose`.
pub(super) fn armed_anims<P>(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
    arm_pose: P,
) -> eternal_models::entity_model::ArmedAnims<P> {
    eternal_models::entity_model::ArmedAnims {
        arm_pose,
        left_handed: e.left_handed,
        ticks_using_item: e.use_item_ticks.map_or(0.0, |ticks| ticks as f32 + alpha),
    }
}

/// Vanilla `HappyGhastRenderer.extractRenderState`, its
/// `SimpleEquipmentLayer` (any equippable body item with an asset) and
/// `RopesLayer.submit` (a leash holder in a harness).
pub(super) fn happy_ghast_extras(
    e: &eternal_game::entity::LivingEntity,
    item_tags: &eternal_game::recipe::ItemTags,
) -> EntityExtras {
    let body = e.equipment(EquipmentSlot::Body);
    let ropes = e.is_leash_holder
        && body
            .and_then(|stack| stack.as_present())
            .is_some_and(|d| item_tags.is_tagged("harnesses", d.kind));
    EntityExtras {
        kind_data: KindData::HappyGhast {
            anims: eternal_models::entity_model::HappyGhastAnims {
                has_body_item: body.is_some(),
                is_ridden: e.is_vehicle,
            },
            harness: body.and_then(eternal_game::entity::render_data::equipment_render_info),
        },
        overlay_tints: slot0_tints(ropes),
        ..Default::default()
    }
}

/// Vanilla `EnderDragonRenderer.extractRenderState` and `submit`'s pose:
/// turned by the yaw 7 ticks back and pitched by the climb, then pushed a
/// block forward.
pub(super) fn ender_dragon_extras(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
) -> EntityExtras {
    use eternal_models::entity_model::{DRAGON_HISTORY, EnderDragonAnims};
    let d = &e.ender_dragon;
    let partial = if e.health <= 0.0 { 0.0 } else { alpha };
    let history = std::array::from_fn::<_, DRAGON_HISTORY, _>(|delay| {
        d.history.get_lerped(delay as i32, partial)
    });
    let climb = (history[5].y - history[10].y) as f32;
    EntityExtras {
        // The crystal beam is filled in with the rest of the record.
        kind_data: KindData::EnderDragon(Box::new(DragonData {
            anims: EnderDragonAnims {
                flap_time: lerp(alpha, d.prev_flap_time, d.flap_time),
                history,
                is_landing_or_taking_off: d.is_landing_or_taking_off(),
                is_sitting: d.is_sitting(),
                distance_to_egg: d.distance_to_egg,
            },
            crystal_beam: None,
        })),
        // `entity_matrix` turns by 180 minus this: vanilla's `-yr`.
        body_y_rot_deg: Some(180.0 + history[7].y_rot),
        // The eyes.
        overlay_tints: SLOT0_TINTS,
        body_transform: Some(
            glam::Mat4::from_rotation_x((climb * 10.0).to_radians())
                * glam::Mat4::from_translation(glam::Vec3::Z),
        ),
        ..Default::default()
    }
}

/// Vanilla `LlamaRenderer.extractRenderState` and `LlamaDecorLayer.submit`:
/// babies show neither a chest nor a carpet, and a body item with an
/// equipment asset replaces the trader decor.
pub(super) fn llama_extras(e: &eternal_game::entity::LivingEntity) -> EntityExtras {
    use eternal_render::renderer::pipelines::entity_renderer::{
        ArmorRenderInfo, LlamaDecor, equipment_render_info,
    };
    let has_chest = !e.is_baby && e.has_chest;
    let body = e
        .equipment(EquipmentSlot::Body)
        .and_then(equipment_render_info);
    let equipment = match body {
        Some(body) if !e.is_baby => Some(body),
        // `EquipmentAssets.TRADER_LLAMA(_BABY)` with an empty stack.
        _ if e.entity_type == EntityKind::TraderLlama => Some(ArmorRenderInfo {
            asset_id: if e.is_baby {
                "minecraft:trader_llama_baby".into()
            } else {
                "minecraft:trader_llama".into()
            },
            dyed_color: None,
        }),
        _ => None,
    };
    EntityExtras {
        variant_index: e.variant + if has_chest { 4 } else { 0 },
        kind_data: KindData::Llama(equipment.map(|equipment| LlamaDecor {
            equipment,
            has_chest,
        })),
        ..Default::default()
    }
}

/// Vanilla `FoxRenderer.extractRenderState` and `setupRotations` (the
/// pounce / faceplant pitch). `variant_index = variant * 2 + sleeping`.
// TODO: `FoxHeldItemLayer` (the item in the fox's mouth).
pub(super) fn fox_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let f = &e.fox;
    let fox = eternal_models::entity_model::FoxAnims {
        head_roll_angle: e.interested_angle(alpha) * 0.11 * std::f32::consts::PI,
        crouch_amount: lerp(alpha, f.crouch_amount_o, f.crouch_amount),
        is_crouching: f.is_crouching(),
        is_sleeping: f.is_sleeping(),
        is_sitting: e.is_sitting,
        is_faceplanted: f.is_faceplanted(),
        is_pouncing: f.is_pouncing(),
        leg_motion_pos: if f.is_faceplanted() {
            eternal_models::entity_model::advance_fox_leg_motion_pos(e.is_baby)
        } else {
            0.0
        },
    };
    let x_rot = e.view_look(alpha).x_rot_deg();
    EntityExtras {
        variant_index: e.variant * 2 + u32::from(fox.is_sleeping),
        body_transform: (fox.is_pouncing || fox.is_faceplanted)
            .then(|| glam::Mat4::from_rotation_x((-x_rot).to_radians())),
        kind_data: KindData::Fox(fox),
        ..Default::default()
    }
}

/// Vanilla `PandaRenderer.extractRenderState` and `setupRotations`;
/// `variant_index` is the shown gene.
// TODO: `PandaHoldsItemLayer` (the held bamboo/cake while sitting).
pub(super) fn panda_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let p = &e.panda;
    let panda = eternal_models::entity_model::PandaAnims {
        is_unhappy: e.unhappy_counter > 0,
        is_sneezing: p.is_sneezing(),
        sneeze_time: p.sneeze_counter,
        is_eating: p.is_eating(),
        is_scared: p.is_scared,
        sit_amount: lerp(alpha, p.sit_amount_o, p.sit_amount),
        lie_on_back_amount: lerp(alpha, p.on_back_amount_o, p.on_back_amount),
        roll_amount: if e.is_baby {
            0.0
        } else {
            lerp(alpha, p.roll_amount_o, p.roll_amount)
        },
        roll_time: if p.roll_counter > 0 {
            p.roll_counter as f32 + alpha
        } else {
            0.0
        },
    };
    let x_rot = e.view_look(alpha).x_rot_deg();
    EntityExtras {
        variant_index: p.variant(),
        body_transform: eternal_models::entity_model::panda_body_transform(
            &panda,
            e.is_baby,
            x_rot,
            e.age_in_ticks as f32 + alpha,
        ),
        kind_data: KindData::Panda(panda),
        ..Default::default()
    }
}

/// Vanilla `BeeRenderer.extractRenderState` and `getTextureLocation`
/// (variants: plain, nectar, angry, angry with nectar).
pub(super) fn bee_extras(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
    game_time: i64,
) -> EntityExtras {
    // `NeutralMob.isAngry`.
    // Java's long subtraction wraps; a server's game time of -1 did.
    let is_angry = e.anger_end_time > 0 && e.anger_end_time.wrapping_sub(game_time) > 0;
    let has_nectar = e.bee.has_nectar();
    EntityExtras {
        variant_index: u32::from(is_angry) * 2 + u32::from(has_nectar),
        kind_data: KindData::Bee(eternal_models::entity_model::BeeAnims {
            roll_amount: lerp(alpha, e.bee.prev_roll_amount, e.bee.roll_amount),
            has_stinger: !e.bee.has_stung(),
            is_on_ground: e.on_ground && e.velocity.length_squared() < 1.0e-7,
            is_angry,
        }),
        ..Default::default()
    }
}

/// Vanilla `ParrotRenderer.extractRenderState` (`ParrotModel.getPose`).
pub(super) fn parrot_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    use eternal_models::entity_model::ParrotPose;
    let flap = lerp(alpha, e.prev_flap, e.flap);
    let flap_speed = lerp(alpha, e.prev_flap_speed, e.flap_speed);
    let pose = if e.party_parrot {
        ParrotPose::Party
    } else if e.is_sitting {
        ParrotPose::Sitting
    } else if !e.on_ground {
        ParrotPose::Flying
    } else {
        ParrotPose::Standing
    };
    EntityExtras {
        variant_index: e.variant,
        kind_data: KindData::Parrot(eternal_models::entity_model::ParrotAnims {
            flap_angle: (flap.sin() + 1.0) * flap_speed,
            pose,
        }),
        ..Default::default()
    }
}

/// Vanilla `AxolotlRenderer.extractRenderState`.
pub(super) fn axolotl_anims(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
) -> eternal_models::entity_model::AxolotlAnims {
    use eternal_game::entity::BabyAxolotlAnim as A;
    let sim = &e.axolotl;
    let mut anims = eternal_models::entity_model::AxolotlAnims {
        playing_dead_factor: sim.playing_dead_animator.factor(alpha),
        in_water_factor: sim.in_water_animator.factor(alpha),
        on_ground_factor: sim.on_ground_animator.factor(alpha),
        moving_factor: sim.moving_animator.factor(alpha),
        ..Default::default()
    };
    if let Some((anim, start)) = sim.baby_anim {
        let clock = Some(anim_clock_secs(e, start, alpha));
        match anim {
            A::Swim => anims.swim = clock,
            A::Walk => anims.walk = clock,
            A::IdleUnderWater => anims.idle_under_water = clock,
            A::IdleUnderWaterOnGround => anims.idle_under_water_on_ground = clock,
            A::IdleOnGround => anims.idle_on_ground = clock,
            A::PlayDead => anims.play_dead = clock,
            // `BabyAxolotlModel` never reads this state.
            A::WalkUnderWater => {}
        }
    }
    anims
}

/// Vanilla `ArmadilloRenderer.extractRenderState`.
pub(super) fn armadillo_anims(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
) -> eternal_models::entity_model::ArmadilloAnims {
    let a = &e.armadillo;
    // `AnimationState.getTimeInMillis`, whose start may sit before tick 0
    // after a `fastForward`.
    let clock = |start: Option<i64>| {
        start.map(|s| ((e.age_in_ticks as f32 + alpha - s as f32) * 50.0) as i64 as f32 / 1000.0)
    };
    eternal_models::entity_model::ArmadilloAnims {
        hiding_in_shell: a.hiding_in_shell(),
        roll_out: clock(a.roll_out_start),
        roll_up: clock(a.roll_up_start),
        peek: clock(a.peek_start),
    }
}

/// Vanilla `SnifferRenderer.extractRenderState`.
pub(super) fn sniffer_anims(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
) -> eternal_models::entity_model::SnifferAnims {
    use eternal_game::entity::SnifferState as S;
    let clock = e.sniffer_anim_start.map(|s| anim_clock_secs(e, s, alpha));
    let mut anims = eternal_models::entity_model::SnifferAnims {
        searching: e.sniffer_state == S::Searching,
        ..Default::default()
    };
    match e.sniffer_state {
        S::Digging => anims.digging = clock,
        S::Sniffing => anims.sniffing = clock,
        S::Rising => anims.rising = clock,
        S::FeelingHappy => anims.feeling_happy = clock,
        S::Scenting => anims.scenting = clock,
        S::Idling | S::Searching => {}
    }
    anims
}

/// Seconds on a vanilla `AnimationState` clock started at tick `start`
/// (clocks start one tick ahead of the current age, so clamp at 0).
pub(super) fn anim_clock_secs(
    e: &eternal_game::entity::LivingEntity,
    start: u32,
    alpha: f32,
) -> f32 {
    (e.age_in_ticks as f32 - start as f32 + alpha).max(0.0) * 0.05
}

/// Copper golem: weathering picks the body and eyes textures.
pub(super) fn copper_golem_extras(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
) -> EntityExtras {
    let g = &e.copper_golem;
    let clock = |start| Some(anim_clock_secs(e, start, alpha));
    let interaction = |state| match g.interaction {
        Some((s, start)) if s == state => clock(start),
        _ => None,
    };
    let (overlay_tints, overlay_variants) = slot0_overlay(g.weather + 1);
    EntityExtras {
        variant_index: g.weather,
        overlay_tints,
        overlay_variants,
        kind_data: KindData::CopperGolem(eternal_models::entity_model::CopperGolemAnims {
            holding_item: [EquipmentSlot::Mainhand, EquipmentSlot::Offhand]
                .into_iter()
                .any(|slot| e.equipment(slot).is_some()),
            idle: g.idle_anim_start.and_then(clock),
            get_item: interaction(1),
            get_no_item: interaction(2),
            drop_item: interaction(3),
            drop_no_item: interaction(4),
        }),
        ..Default::default()
    }
}

/// The block a mob's block layer draws (`extractRenderState`): an
/// enderman's carried block, a mooshroom's mushroom
/// (`MushroomCow.Variant.getBlockState`), a snow golem's carved pumpkin, an
/// iron golem's offered poppy (`IronGolemFlowerLayer`, while
/// `offerFlowerTick` runs).
pub(super) fn layer_block(
    e: &eternal_game::entity::LivingEntity,
    table: eternal_world::block::BlockStateTable,
) -> Option<pomme_block::BlockState> {
    match e.entity_type {
        EntityKind::Enderman => e.carried_block.and_then(|id| table.try_state(id)),
        EntityKind::Mooshroom => {
            let mushroom = if e.variant == 1 {
                "brown_mushroom"
            } else {
                "red_mushroom"
            };
            table.state_with(mushroom, &[])
        }
        EntityKind::SnowGolem if e.has_pumpkin => {
            table.state_with("carved_pumpkin", &[("facing", "north")])
        }
        EntityKind::IronGolem if e.golem_offer_flower_ticks > 0 => table.state_with("poppy", &[]),
        _ => None,
    }
}

/// Vanilla `CreeperRenderer.scale` and `getWhiteOverlayProgress`: a lit
/// creeper wobbles as it swells and flashes white, and a charged one wears
/// its aura (slot 0).
pub(super) fn creeper_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let swelling = e.creeper.swelling(alpha);
    let wobble = 1.0 + eternal_core::util::mth_sin(swelling * 100.0) * swelling * 0.01;
    let g = swelling.clamp(0.0, 1.0);
    let g = g * g * g * g;
    let width = (1.0 + g * 0.4) * wobble;
    let height = (1.0 + g * 0.1) / wobble;
    EntityExtras {
        overlay_tints: slot0_tints(e.powered),
        body_transform: Some(glam::Mat4::from_scale(glam::Vec3::new(
            width, height, width,
        ))),
        white_overlay_progress: if (swelling * 10.0) as i32 % 2 == 0 {
            0.0
        } else {
            swelling.clamp(0.5, 1.0)
        },
        ..Default::default()
    }
}

/// Vanilla `SulfurCubeRenderer.scale`: a carried block stops the squish and
/// hides the inner cube, and a lit fuse swells it like primed TNT. A skull in
/// the body or head slot only hides the inner cube.
pub(super) fn sulfur_cube_extras(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
) -> EntityExtras {
    let body = e.equipment(EquipmentSlot::Body);
    // TODO: a non-block body item resolves to air in vanilla, which still
    // squishes and draws the inner cube.
    let carries_block = body.is_some_and(|item| !is_skull(item));
    let hides_inner = body.is_some() || e.equipment(EquipmentSlot::Head).is_some_and(is_skull);
    let fuse = if e.sulfur_fuse >= 0 {
        e.sulfur_fuse as f32 - alpha + 1.0
    } else {
        0.0
    };
    let swell = if fuse > 0.0 && fuse < 10.0 {
        1.0 + crate::app::phases::non_living::tnt_swell_amount(fuse)
    } else {
        1.0
    };
    let (extra_downscale, v_offset) = if e.is_baby { (1.0, 1.24) } else { (0.5, 0.98) };
    let one_pixel_up = if e.is_invisible { 0.0 } else { 1.0 / 16.0 };
    EntityExtras {
        overlay_tints: if hides_inner {
            [None; MAX_OVERLAYS]
        } else {
            SLOT0_TINTS
        },
        body_transform: Some(
            cube_body_transform(e, alpha, !carries_block)
                * glam::Mat4::from_scale(glam::Vec3::splat(swell * extra_downscale))
                * glam::Mat4::from_translation(glam::Vec3::new(0.0, one_pixel_up - v_offset, 0.0)),
        ),
        ..Default::default()
    }
}

/// `AbstractCubeMobRenderer.downscaleSlightly` (0.999 shrink + a 0.001 drop
/// that tucks the inner body under the shell surface; vanilla's +0.001 is in
/// flipped space = down), then `applySizeAndSquish`.
pub(super) fn cube_body_transform(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
    squishes: bool,
) -> glam::Mat4 {
    glam::Mat4::from_scale(glam::Vec3::splat(0.999))
        * glam::Mat4::from_translation(glam::Vec3::new(0.0, -0.001, 0.0))
        * cube_size_and_squish(e, alpha, squishes)
}

/// Vanilla `SlimeRenderState.squish`: `lerp(partialTick, oSquish, squish)`.
pub(super) fn cube_squish(e: &eternal_game::entity::LivingEntity, alpha: f32) -> f32 {
    e.prev_squish + (e.squish - e.prev_squish) * alpha
}

/// Vanilla `AbstractCubeMobRenderer.applySizeAndSquish`.
pub(super) fn cube_size_and_squish(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
    squishes: bool,
) -> glam::Mat4 {
    let squish = if squishes { cube_squish(e, alpha) } else { 0.0 };
    let size = e.slime_size as f32;
    let ss = squish / (size * 0.5 + 1.0);
    let w = 1.0 / (ss + 1.0);
    glam::Mat4::from_scale(glam::Vec3::new(w * size, size / w, w * size))
}

/// Iron golem: `IronGolemRenderer.setupRotations` body sway, the punch /
/// flower countdowns, and the `IronGolemCrackinessLayer` health overlay.
pub(super) fn golem_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    // `Crackiness.GOLEM` thresholds over max health 100 (attributes aren't
    // parsed; vanilla never modifies the golem's).
    let crack_level = match e.health / 100.0 {
        f if f < 0.25 => 3,
        f if f < 0.5 => 2,
        f if f < 0.75 => 1,
        _ => 0,
    };
    let (overlay_tints, overlay_variants) = slot0_overlay(crack_level);
    EntityExtras {
        kind_data: KindData::Golem {
            attack_ticks: if e.golem_attack_ticks > 0 {
                e.golem_attack_ticks as f32 - alpha
            } else {
                0.0
            },
            offer_flower_ticks: e.golem_offer_flower_ticks as u32,
        },
        // +-6.5 degree roll in step with the walk cycle.
        body_transform: (e.walk_speed(alpha) >= 0.01).then(|| {
            let sway = 6.5 * triangle_wave(e.walk_pos(alpha) + 6.0, 13.0);
            glam::Mat4::from_rotation_z(sway.to_radians())
        }),
        overlay_tints,
        overlay_variants,
        ..Default::default()
    }
}

/// Squid tentacle stroke + the `SquidRenderer.setupRotations` body pitch and
/// axial spin; glow squid adds the post-hurt dimming.
pub(super) fn squid_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let x_rot = e.prev_x_body_rot + (e.x_body_rot - e.prev_x_body_rot) * alpha;
    // z_body_rot grows without bound; wrap only here, after the lerp.
    let z_rot = (e.prev_z_body_rot + (e.z_body_rot - e.prev_z_body_rot) * alpha).rem_euclid(360.0);
    let (up, down) = if e.is_baby { (0.25, -0.6) } else { (0.5, -1.2) };
    EntityExtras {
        kind_data: KindData::Squid {
            tentacle_angle: e.prev_tentacle_angle
                + (e.tentacle_angle - e.prev_tentacle_angle) * alpha,
        },
        // The axial spin is applied about Y, after the pitch (vanilla).
        body_transform: Some(
            glam::Mat4::from_translation(glam::Vec3::new(0.0, up, 0.0))
                * glam::Mat4::from_rotation_x(x_rot.to_radians())
                * glam::Mat4::from_rotation_y(z_rot.to_radians())
                * glam::Mat4::from_translation(glam::Vec3::new(0.0, down, 0.0)),
        ),
        ..Default::default()
    }
}

/// The four fish renderers' `setupRotations`: body wobble about Y, the
/// on-land 90 degree flop roll, and the pufferfish bob; plus per-kind variant
/// and tint selection.
pub(super) fn fish_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    use std::f32::consts::FRAC_PI_2;
    let age = e.age_in_ticks as f32 + alpha;
    if e.entity_type == EntityKind::Pufferfish {
        return EntityExtras {
            variant_index: e.puff_state as u32,
            render_offset: glam::DVec3::new(0.0, ((age * 0.05).cos() * 0.08) as f64, 0.0),
            ..Default::default()
        };
    }
    // Only the salmon scales its wobble when out of water.
    let (amp, ang) = if e.entity_type == EntityKind::Salmon && !e.is_in_water {
        (1.3, 1.7)
    } else {
        (1.0, 1.0)
    };
    let wobble = (amp * 4.3 * (ang * 0.6 * age).sin()).to_radians();
    let mut m = glam::Mat4::from_rotation_y(wobble);
    if !e.is_in_water {
        let t = if e.entity_type == EntityKind::Cod {
            glam::Vec3::new(0.1, 0.1, -0.1)
        } else {
            glam::Vec3::new(0.2, 0.1, 0.0)
        };
        m *= glam::Mat4::from_translation(t) * glam::Mat4::from_rotation_z(FRAC_PI_2);
    }
    let mut extras = EntityExtras {
        body_transform: Some(m),
        ..Default::default()
    };
    match e.entity_type {
        EntityKind::Salmon => extras.variant_index = e.variant,
        EntityKind::TropicalFish => {
            // Packed variant: b0 shape, b1 pattern, b2 base dye, b3 pattern
            // dye. An unknown shape/pattern pair falls back to KOB (small,
            // pattern 0) like vanilla's sparse id map.
            let v = e.variant as i32;
            let (shape, pattern) = match ((v & 0xFF) as usize, ((v >> 8) & 0xFF) as u32) {
                (shape @ 0..=1, pattern @ 0..=5) => (shape, pattern),
                _ => (0, 0),
            };
            extras.variant_index = shape as u32;
            extras.base_tint = Some(dye_color_tint(((v >> 16) & 0xFF) as u8));
            extras.overlay_tints[shape] = Some(dye_color_tint(((v >> 24) & 0xFF) as u8));
            extras.overlay_variants = [pattern, pattern, 0, 0, 0];
        }
        _ => {}
    }
    extras
}

/// The equines' springs and tail swish, and what they wear.
pub(super) fn equine_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    EntityExtras {
        kind_data: KindData::Equine(EquineData {
            eat_anim: e.prev_eat_anim + (e.eat_anim - e.prev_eat_anim) * alpha,
            stand_anim: e.prev_stand_anim + (e.stand_anim - e.prev_stand_anim) * alpha,
            feeding_anim: e.prev_mouth_anim + (e.mouth_anim - e.prev_mouth_anim) * alpha,
            animate_tail: e.tail_swishing(),
            tack: Tack {
                saddle: worn_saddle(e),
                body_armor: worn_body_armor(e),
            },
        }),
        ..Default::default()
    }
}

/// Wolf texture state (`variant_index = variant * 3 + state`, tame > angry >
/// wild priority), collar tint, tail angle, and the beg/shake/wet values.
pub(super) fn wolf_extras(
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
    game_time: i64,
) -> EntityExtras {
    use std::f32::consts::PI;
    let is_angry = e.anger_end_time > 0 && e.anger_end_time > game_time;
    let state = if e.is_tame {
        1
    } else if is_angry {
        2
    } else {
        0
    };
    let tail_angle = if is_angry {
        1.5393804
    } else if e.is_tame {
        // Tame wolves carry their health in the tail; tame max health is a
        // fixed 40 (`applyTamingSideEffects`), attributes aren't parsed.
        let max_health = 40.0;
        (0.55 - (max_health - e.health) / max_health * 0.4) * PI
    } else {
        0.62831855
    };
    let mut overlay_tints = [None; MAX_OVERLAYS];
    if e.is_tame {
        overlay_tints[0] = Some(dye_color_tint(e.collar_color));
    }
    let wet = e.wet_shade(alpha);
    EntityExtras {
        variant_index: e.variant * 3 + state,
        overlay_tints,
        kind_data: KindData::Wolf(WolfData {
            is_angry,
            tail_angle,
            head_roll_angle: e.interested_angle(alpha) * 0.15 * PI,
            shake_anim: e.prev_shake_anim + (e.shake_anim - e.prev_shake_anim) * alpha,
            body_armor: worn_body_armor(e),
        }),
        base_tint: Some([wet, wet, wet, 1.0]),
        ..Default::default()
    }
}

/// Cat collar, pose springs, and the lie-down whole-body roll (vanilla
/// `CatRenderer.setupRotations`).
// TODO: the extra 0.15 offset while lying on a sleeping player.
pub(super) fn cat_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let mut overlay_tints = [None; MAX_OVERLAYS];
    if e.is_tame {
        overlay_tints[0] = Some(dye_color_tint(e.collar_color));
    }
    let lie = e.prev_lie_down_amount + (e.lie_down_amount - e.prev_lie_down_amount) * alpha;
    let body_transform = (lie > 0.0).then(|| {
        glam::Mat4::from_translation(glam::Vec3::new(0.4 * lie, 0.15 * lie, 0.1 * lie))
            * glam::Mat4::from_rotation_z((90.0 * lie).to_radians())
    });
    EntityExtras {
        variant_index: e.variant,
        overlay_tints,
        kind_data: KindData::Cat(CatData {
            lie_down_amount: lie,
            lie_down_amount_tail: e.prev_lie_down_amount_tail
                + (e.lie_down_amount_tail - e.prev_lie_down_amount_tail) * alpha,
            relax_state_one_amount: e.prev_relax_state_one_amount
                + (e.relax_state_one_amount - e.prev_relax_state_one_amount) * alpha,
        }),
        body_transform,
        ..Default::default()
    }
}

pub(super) fn sheep_extras(
    entity_id: i32,
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
) -> EntityExtras {
    let is_jeb = e.custom_name.as_deref() == Some("jeb_");
    let tint = if is_jeb {
        jeb_sheep_tint(entity_id, e.age_in_ticks)
    } else if let Some(c) = e.wool_color {
        wool_color_tint(c)
    } else {
        WHITE_TINT
    };

    let mut overlay_tints = [None; MAX_OVERLAYS];
    if !e.is_sheared {
        if e.is_baby {
            overlay_tints[0] = Some(tint);
        } else {
            let undercoat_visible = is_jeb || e.wool_color.is_some_and(|c| c != 0);
            overlay_tints[0] = if undercoat_visible { Some(tint) } else { None };
            overlay_tints[1] = Some(tint);
        }
    }

    let (pos_scale, angle_scale) = sheep_eat_scales(e.eat_anim_tick, e.prev_eat_anim_tick, alpha);
    let age_scale = if e.is_baby { 0.5 } else { 1.0 };
    let head_y_offset = pos_scale * 9.0 * age_scale;
    let head_x_rot_deg_override = if e.eat_anim_tick > 0 || e.prev_eat_anim_tick > 0 {
        Some(angle_scale)
    } else {
        None
    };

    EntityExtras {
        overlay_tints,
        kind_data: KindData::Sheep {
            head_y_offset,
            head_x_rot_deg_override,
        },
        ..Default::default()
    }
}

/// Whether the type texture's built-in hat is fully or partially covered by
/// the profession texture's own hat, per the `villager` sections of the
/// `.png.mcmeta` files under `textures/entity/villager/` (hardcoded — no
/// resource-pack support). 0 = none, 1 = partial, 2 = full.
pub(super) const VILLAGER_TYPE_HAT: [u8; 7] = [2, 0, 0, 0, 2, 0, 0]; // desert, snow = full
// `zombie_villager/type/` ships no `.mcmeta` files at all.
pub(super) const ZOMBIE_VILLAGER_TYPE_HAT: [u8; 7] = [0; 7];
pub(super) const VILLAGER_PROFESSION_HAT: [u8; 15] = [
    0, // none
    0, // armorer
    1, // butcher (partial)
    0, // cartographer
    0, // cleric
    2, // farmer
    2, // fisherman
    2, // fletcher
    0, // leatherworker
    2, // librarian
    0, // mason
    0, // nitwit
    2, // shepherd
    0, // toolsmith
    0, // weaponsmith
];

/// Overlay slots: 0 = biome type (full model), 1 = biome type (no-hat model),
/// 2 = profession, 3 = profession level. Mirrors vanilla
/// `VillagerProfessionLayer.submit`, shared by villager and zombie villager
/// (which differ only in their type-hat `.mcmeta` tables).
pub(super) fn villager_like_extras(
    e: &eternal_game::entity::LivingEntity,
    type_hat_table: &[u8; 7],
) -> EntityExtras {
    use eternal_game::entity::villager::VillagerProfession;

    let kind = e.villager_kind as usize;
    let profession = e.villager_profession as usize;

    let type_hat = type_hat_table[kind];
    let prof_hat = VILLAGER_PROFESSION_HAT[profession];
    let type_hat_visible = prof_hat == 0 || (prof_hat == 1 && type_hat != 2);

    let mut overlay_tints = [None; MAX_OVERLAYS];
    overlay_tints[if type_hat_visible { 0 } else { 1 }] = Some(WHITE_TINT);
    // Profession and level layers are adult-only; nitwits have no level badge.
    if !e.is_baby && e.villager_profession != VillagerProfession::None {
        overlay_tints[2] = Some(WHITE_TINT);
        if e.villager_profession != VillagerProfession::Nitwit {
            overlay_tints[3] = Some(WHITE_TINT);
        }
    }

    EntityExtras {
        overlay_tints,
        overlay_variants: [
            kind as u32,
            kind as u32,
            (profession as u32).saturating_sub(1),
            e.villager_level.clamp(1, 5) - 1,
            0,
        ],
        ..Default::default()
    }
}

pub(super) fn sheep_eat_scales(eat_tick: u8, prev_eat_tick: u8, alpha: f32) -> (f32, f32) {
    use std::f32::consts::PI;

    // Mirrors vanilla Sheep.java:127-149. Linear-blend previous and current
    // tick first so the head dip is smooth between server ticks.
    let interp = prev_eat_tick as f32 + (eat_tick as f32 - prev_eat_tick as f32) * alpha;
    let pos_scale = if interp <= 0.0 {
        0.0
    } else if (4.0..=36.0).contains(&interp) {
        1.0
    } else if interp < 4.0 {
        interp / 4.0
    } else {
        -(interp - 40.0) / 4.0
    };

    let angle_scale = if (4.0..36.0).contains(&interp) {
        let s = (interp - 4.0) / 32.0;
        PI / 5.0 + (PI * 7.0 / 100.0) * (s * 28.7).sin()
    } else if interp > 0.0 {
        PI / 5.0
    } else {
        0.0
    };

    (pos_scale, angle_scale)
}
