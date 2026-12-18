//! Per-entity render extras: the dispatch over entity kinds.

#[allow(unused_imports)]
use super::*;

/// Vanilla `EntityRenderer.getRenderOffset`: zero but for
/// `EndermanRenderer`'s per-frame gaussian x/z shake while screaming. It
/// moves the name tag too; the pufferfish's bob, which this client also
/// carries as a render offset, is vanilla's `setupRotations` and moves only
/// the model.
/// Eternal: on its own, so a name tag's anchor needn't build every extra.
pub(super) fn render_offset(e: &eternal_game::entity::LivingEntity) -> glam::DVec3 {
    if e.entity_type == EntityKind::Enderman && e.is_creepy {
        glam::DVec3::new(
            eternal_game::particle::next_gaussian() * 0.02,
            0.0,
            eternal_game::particle::next_gaussian() * 0.02,
        )
    } else {
        glam::DVec3::ZERO
    }
}

pub(super) fn entity_extras(
    entity_id: i32,
    e: &eternal_game::entity::LivingEntity,
    alpha: f32,
    game_time: i64,
    item_tags: &eternal_game::recipe::ItemTags,
) -> EntityExtras {
    match e.entity_type {
        EntityKind::Cow | EntityKind::Mooshroom => EntityExtras {
            variant_index: e.variant,
            ..Default::default()
        },
        EntityKind::ArmorStand => {
            let stand = &e.armor_stand;
            // `ArmorStandRenderer.setupRotations`: a hit wobbles it for five
            // ticks.
            let wiggle = game_time.wrapping_sub(stand.last_hit) as f32 + alpha;
            EntityExtras {
                kind_data: KindData::ArmorStand(eternal_models::entity_model::ArmorStandPose {
                    poses: stand.poses,
                    show_arms: stand.show_arms(),
                    show_base_plate: stand.show_base_plate(),
                    y_rot_deg: lerp_angle(
                        e.prev_look_dir.y_rot_deg(),
                        e.look_dir.y_rot_deg(),
                        alpha,
                    ),
                }),
                body_transform: (wiggle < 5.0).then(|| {
                    glam::Mat4::from_rotation_y(
                        ((wiggle / 1.5 * std::f32::consts::PI).sin() * 3.0).to_radians(),
                    )
                }),
                ..Default::default()
            }
        }
        EntityKind::Chicken => EntityExtras {
            variant_index: e.variant,
            kind_data: KindData::Flap {
                flap: e.prev_flap.lerp(e.flap, alpha),
                flap_speed: e.prev_flap_speed.lerp(e.flap_speed, alpha),
            },
            ..Default::default()
        },
        EntityKind::Sheep => sheep_extras(entity_id, e, alpha),
        EntityKind::Villager => villager_like_extras(e, &VILLAGER_TYPE_HAT),
        EntityKind::ZombieVillager => villager_like_extras(e, &ZOMBIE_VILLAGER_TYPE_HAT),
        EntityKind::Bogged => EntityExtras {
            overlay_tints: SLOT0_TINTS,
            variant_index: e.is_sheared as u32,
            ..Default::default()
        },
        // Always-visible slot-0 overlay (spider eyes, drowned/stray clothing).
        EntityKind::Spider | EntityKind::CaveSpider | EntityKind::Drowned | EntityKind::Stray => {
            EntityExtras {
                overlay_tints: SLOT0_TINTS,
                ..Default::default()
            }
        }
        EntityKind::Enderman => EntityExtras {
            overlay_tints: SLOT0_TINTS,
            render_offset: render_offset(e),
            ..Default::default()
        },
        EntityKind::Slime => EntityExtras {
            overlay_tints: SLOT0_TINTS,
            body_transform: Some(cube_body_transform(e, alpha, true)),
            ..Default::default()
        },
        EntityKind::SulfurCube => sulfur_cube_extras(e, alpha),
        EntityKind::MagmaCube => EntityExtras {
            kind_data: KindData::Squish(cube_squish(e, alpha)),
            body_transform: Some(cube_size_and_squish(e, alpha, true)),
            ..Default::default()
        },
        EntityKind::Allay => EntityExtras {
            kind_data: KindData::Allay(eternal_models::entity_model::AllayAnims {
                dancing: e.allay.dancing,
                spinning: e.allay.is_spinning(),
                spinning_progress: e
                    .allay
                    .prev_spinning_ticks
                    .lerp(e.allay.spinning_ticks, alpha)
                    / 15.0,
                holding_progress: e
                    .allay
                    .prev_holding_ticks
                    .lerp(e.allay.holding_ticks, alpha)
                    / 5.0,
            }),
            ..Default::default()
        },
        EntityKind::CopperGolem => copper_golem_extras(e, alpha),
        EntityKind::Witch => EntityExtras {
            kind_data: KindData::Witch {
                nose_wobble_speed: 0.01 * (entity_id % 10) as f32,
            },
            ..Default::default()
        },
        EntityKind::Wolf => wolf_extras(e, alpha, game_time),
        EntityKind::Cat => cat_extras(e, alpha),
        EntityKind::Horse => {
            // Markings overlay; id 0 = NONE.
            let (overlay_tints, overlay_variants) = slot0_overlay((e.variant >> 8) & 0xFF);
            EntityExtras {
                variant_index: e.variant & 0xFF,
                overlay_tints,
                overlay_variants,
                ..equine_extras(e, alpha)
            }
        }
        EntityKind::Donkey | EntityKind::Mule => EntityExtras {
            variant_index: e.has_chest as u32,
            ..equine_extras(e, alpha)
        },
        EntityKind::SkeletonHorse | EntityKind::ZombieHorse => equine_extras(e, alpha),
        EntityKind::Llama | EntityKind::TraderLlama => llama_extras(e),
        EntityKind::Squid | EntityKind::GlowSquid => squid_extras(e, alpha),
        EntityKind::Bat => EntityExtras {
            kind_data: KindData::Bat {
                elapsed_secs: e.bat_anim_start.map(|s| anim_clock_secs(e, s, alpha)),
            },
            ..Default::default()
        },
        EntityKind::Cod
        | EntityKind::Salmon
        | EntityKind::TropicalFish
        | EntityKind::Pufferfish => fish_extras(e, alpha),
        EntityKind::IronGolem => golem_extras(e, alpha),
        EntityKind::Armadillo => EntityExtras {
            kind_data: KindData::Armadillo(armadillo_anims(e, alpha)),
            ..Default::default()
        },
        // `GoatRenderer.extractRenderState`.
        EntityKind::Goat => EntityExtras {
            kind_data: KindData::Goat(eternal_models::entity_model::GoatAnims {
                has_left_horn: e.goat.has_left_horn,
                has_right_horn: e.goat.has_right_horn,
                ramming_x_head_rot: e.goat.ramming_x_head_rot(e.is_baby),
            }),
            ..Default::default()
        },
        // `DolphinRenderer.extractRenderState`.
        EntityKind::Dolphin => EntityExtras {
            kind_data: KindData::Dolphin {
                moving: e.velocity.x * e.velocity.x + e.velocity.z * e.velocity.z > 1.0e-7,
            },
            ..Default::default()
        },
        // `TurtleRenderer.extractRenderState`.
        EntityKind::Turtle => EntityExtras {
            kind_data: KindData::Turtle(eternal_models::entity_model::TurtleAnims {
                on_land: !e.is_in_water && e.on_ground,
                laying_egg: e.laying_egg,
                has_egg: !e.is_baby && e.has_egg,
            }),
            ..Default::default()
        },
        EntityKind::Bee => bee_extras(e, alpha, game_time),
        EntityKind::Fox => fox_extras(e, alpha),
        EntityKind::Axolotl => EntityExtras {
            variant_index: e.variant,
            kind_data: KindData::Axolotl(axolotl_anims(e, alpha)),
            ..Default::default()
        },
        // `PolarBear.getStandingAnimationScale`.
        EntityKind::PolarBear => EntityExtras {
            kind_data: KindData::PolarBear {
                stand_anim: lerp(alpha, e.prev_stand_anim, e.stand_anim) / 6.0,
            },
            ..Default::default()
        },
        EntityKind::Panda => panda_extras(e, alpha),
        // `AbstractHoglinRenderer.extractRenderState`.
        EntityKind::Hoglin | EntityKind::Zoglin => EntityExtras {
            kind_data: KindData::Golem {
                attack_ticks: e.golem_attack_ticks.into(),
                offer_flower_ticks: 0,
            },
            ..Default::default()
        },
        EntityKind::EnderDragon => ender_dragon_extras(e, alpha),
        // `PhantomRenderer.extractRenderState`, `setupRotations` and `scale`,
        // and its `PhantomEyesLayer`.
        EntityKind::Warden => warden_extras(e, alpha),
        // `CreakingRenderer.extractRenderState` and its eyes layer.
        EntityKind::Creaking => {
            let c = &e.creaking;
            let clock = |start: Option<u32>| start.map(|start| anim_clock_secs(e, start, alpha));
            EntityExtras {
                kind_data: KindData::Creaking(eternal_models::entity_model::CreakingAnims {
                    attack: clock(c.attack_start()),
                    invulnerability: clock(c.invulnerability_start()),
                    death: clock(c.death_start()),
                    can_move: c.can_move(),
                    eyes_glowing: c.eyes_glowing(),
                }),
                overlay_tints: slot0_tints(c.eyes_glowing()),
                ..Default::default()
            }
        }
        EntityKind::Phantom => EntityExtras {
            overlay_tints: SLOT0_TINTS,
            kind_data: KindData::Flap {
                flap: crate::app::phantom::flap_time(entity_id, e.age_in_ticks as f32 + alpha),
                flap_speed: 0.0,
            },
            body_transform: Some(eternal_models::entity_model::phantom_body_transform(
                e.view_look(alpha).x_rot_deg(),
                e.phantom_size,
            )),
            ..Default::default()
        },
        EntityKind::Wither => wither_extras(e, alpha),
        // `GhastRenderer.getTextureLocation`.
        EntityKind::Ghast => EntityExtras {
            variant_index: e.is_charging as u32,
            ..Default::default()
        },
        EntityKind::HappyGhast => happy_ghast_extras(e, item_tags),
        EntityKind::Piglin | EntityKind::PiglinBrute | EntityKind::ZombifiedPiglin => {
            EntityExtras {
                kind_data: KindData::Piglin(piglin_anims(e, alpha, item_tags)),
                ..Default::default()
            }
        }
        kind if eternal_game::entity::is_illager(kind) => EntityExtras {
            kind_data: KindData::Illager(illager_anims(e, alpha)),
            ..Default::default()
        },
        // `StriderRenderer.extractRenderState` and `getTextureLocation`.
        EntityKind::Strider => EntityExtras {
            variant_index: e.is_suffocating as u32,
            kind_data: KindData::Saddled(Tack {
                saddle: e
                    .equipment(EquipmentSlot::Saddle)
                    .and_then(eternal_game::entity::render_data::equipment_render_info),
                body_armor: worn_body_armor(e),
            }),
            ..Default::default()
        },
        EntityKind::Parrot => parrot_extras(e, alpha),
        EntityKind::Sniffer => EntityExtras {
            kind_data: KindData::Sniffer(sniffer_anims(e, alpha)),
            ..Default::default()
        },
        EntityKind::Rabbit => EntityExtras {
            // "Toast" overrides the variant texture (slot 7).
            variant_index: if e.custom_name.as_deref() == Some("Toast") {
                7
            } else {
                e.variant
            },
            kind_data: KindData::Rabbit {
                hop_elapsed_secs: e.hop_anim_start.map(|s| anim_clock_secs(e, s, alpha)),
            },
            ..Default::default()
        },
        EntityKind::Creeper => creeper_extras(e, alpha),
        // Eternal: the saddle and body armour the other mounts wear, which
        // the render record keeps with the rest of their family's data.
        EntityKind::Pig
        | EntityKind::Camel
        | EntityKind::CamelHusk
        | EntityKind::Nautilus
        | EntityKind::ZombieNautilus => EntityExtras {
            kind_data: KindData::Saddled(Tack {
                saddle: worn_saddle(e),
                body_armor: worn_body_armor(e),
            }),
            ..Default::default()
        },
        _ if eternal_game::entity::is_boat(e.entity_type) => {
            let boat = &e.boat_sim;
            EntityExtras {
                // `BoatRenderer.submitTypeAdditions`: the water patch, unless
                // the boat is under water.
                overlay_tints: slot0_tints(!boat.is_under_water()),
                body_transform: Some(eternal_models::entity_model::boat_body_transform(
                    boat.hurt.wobble_degrees(alpha),
                    boat.bubble_angle(alpha),
                    boat.is_under_water(),
                )),
                ..Default::default()
            }
        }
        _ => EntityExtras::default(),
    }
}

/// Vanilla `WitherBossRenderer.extractRenderState`, `getTextureLocation`
/// and `scale` (2, shrinking while invulnerable), and `WitherArmorLayer`
/// while powered.
pub(super) fn wither_extras(e: &eternal_game::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let w = &e.wither;
    let invulnerable = if w.invulnerable_ticks > 0 {
        w.invulnerable_ticks as f32 - alpha
    } else {
        0.0
    };
    let ticks = invulnerable.floor() as i32;
    let plain_texture = ticks <= 0 || ticks <= 80 && ticks / 5 % 2 == 1;
    let scale = 2.0 - invulnerable / 220.0 * 0.5;
    EntityExtras {
        variant_index: u32::from(!plain_texture),
        kind_data: KindData::Wither(eternal_models::entity_model::WitherAnims {
            x_head_rots: w.x_rot_heads,
            y_head_rots: w.y_rot_heads,
        }),
        overlay_tints: slot0_tints(eternal_game::entity::wither::is_powered(
            e.health,
            e.max_health,
        )),
        body_transform: Some(glam::Mat4::from_scale(glam::Vec3::splat(scale))),
        ..Default::default()
    }
}

/// The saddle a pig or an equine wears (their renderers'
/// `SimpleEquipmentLayer` on `EquipmentSlot.SADDLE`); the strider's comes
/// with its other extras.
pub(super) fn worn_saddle(
    e: &eternal_game::entity::LivingEntity,
) -> Option<eternal_game::entity::render_data::ArmorRenderInfo> {
    matches!(
        e.entity_type,
        EntityKind::Pig
            | EntityKind::Horse
            | EntityKind::Donkey
            | EntityKind::Mule
            | EntityKind::SkeletonHorse
            | EntityKind::ZombieHorse
            | EntityKind::Camel
            | EntityKind::CamelHusk
            | EntityKind::Nautilus
            | EntityKind::ZombieNautilus
    )
    .then(|| e.equipment(EquipmentSlot::Saddle))
    .flatten()
    .and_then(eternal_game::entity::render_data::equipment_render_info)
}

/// A horse's or wolf's body armour (`HorseRenderer`'s `HORSE_BODY` layer,
/// `WolfArmorLayer`).
pub(super) fn worn_body_armor(
    e: &eternal_game::entity::LivingEntity,
) -> Option<eternal_game::entity::render_data::ArmorRenderInfo> {
    matches!(
        e.entity_type,
        EntityKind::Horse | EntityKind::Wolf | EntityKind::Nautilus | EntityKind::ZombieNautilus
    )
    .then(|| e.equipment(EquipmentSlot::Body))
    .flatten()
    .and_then(eternal_game::entity::render_data::equipment_render_info)
}
