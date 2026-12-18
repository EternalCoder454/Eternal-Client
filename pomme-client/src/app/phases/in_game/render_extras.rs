//! What each entity's render needs beyond its pose: held items, spawners, the
//! fishing rod, the debug overlay.

#[allow(unused_imports)]
use super::*;

#[derive(Default)]
pub(super) struct EntityExtras {
    pub(super) variant_index: u32,
    pub(super) overlay_tints: [Option<[f32; 4]>; MAX_OVERLAYS],
    pub(super) overlay_variants: [u32; MAX_OVERLAYS],
    pub(super) head_y_offset: f32,
    pub(super) head_x_rot_deg_override: Option<f32>,
    pub(super) flap: f32,
    pub(super) flap_speed: f32,
    pub(super) body_transform: Option<glam::Mat4>,
    pub(super) white_overlay_progress: f32,
    pub(super) render_offset: glam::DVec3,
    pub(super) armor_stand: eternal_models::entity_model::ArmorStandPose,
    pub(super) nose_wobble_speed: f32,
    pub(super) is_angry: bool,
    pub(super) tail_angle: f32,
    pub(super) head_roll_angle: f32,
    pub(super) shake_anim: f32,
    pub(super) lie_down_amount: f32,
    pub(super) lie_down_amount_tail: f32,
    pub(super) relax_state_one_amount: f32,
    pub(super) hop_elapsed_secs: Option<f32>,
    /// Base-model tint (wolf wet shade, glow squid dimming, tropical fish
    /// base dye); `None` = white.
    pub(super) base_tint: Option<[f32; 4]>,
    pub(super) eat_anim: f32,
    pub(super) stand_anim: f32,
    pub(super) feeding_anim: f32,
    pub(super) animate_tail: bool,
    pub(super) tentacle_angle: f32,
    pub(super) squish: f32,
    pub(super) bat_elapsed_secs: Option<f32>,
    pub(super) sniffer: eternal_models::entity_model::SnifferAnims,
    pub(super) allay: eternal_models::entity_model::AllayAnims,
    pub(super) copper_golem: eternal_models::entity_model::CopperGolemAnims,
    pub(super) llama_decor:
        Option<eternal_render::renderer::pipelines::entity_renderer::LlamaDecor>,
    pub(super) happy_ghast_harness: Option<eternal_game::entity::render_data::ArmorRenderInfo>,
    pub(super) saddle: Option<eternal_game::entity::render_data::ArmorRenderInfo>,
    pub(super) happy_ghast: eternal_models::entity_model::HappyGhastAnims,
    pub(super) bee: eternal_models::entity_model::BeeAnims,
    pub(super) fox: eternal_models::entity_model::FoxAnims,
    pub(super) axolotl: eternal_models::entity_model::AxolotlAnims,
    pub(super) panda: eternal_models::entity_model::PandaAnims,
    pub(super) armadillo: eternal_models::entity_model::ArmadilloAnims,
    pub(super) goat: eternal_models::entity_model::GoatAnims,
    pub(super) ender_dragon: eternal_models::entity_model::EnderDragonAnims,
    /// A renderer's own yaw, in place of the interpolated body yaw.
    pub(super) body_y_rot_deg: Option<f32>,
    pub(super) wither: eternal_models::entity_model::WitherAnims,
    pub(super) parrot: eternal_models::entity_model::ParrotAnims,
    pub(super) dolphin_moving: bool,
    pub(super) turtle: eternal_models::entity_model::TurtleAnims,
    pub(super) piglin: eternal_models::entity_model::PiglinAnims,
    pub(super) illager: eternal_models::entity_model::IllagerAnims,
    pub(super) creaking: eternal_models::entity_model::CreakingAnims,
    pub(super) warden: eternal_models::entity_model::WardenAnims,
    pub(super) golem_attack_ticks: f32,
    pub(super) golem_offer_flower_ticks: u32,
}

/// Only the first overlay slot visible, untinted.
pub(super) const SLOT0_TINTS: [Option<[f32; 4]>; MAX_OVERLAYS] = {
    let mut tints = [None; MAX_OVERLAYS];
    tints[0] = Some(WHITE_TINT);
    tints
};

/// An `AbstractSkullBlock` item, which `LivingEntityRenderer` wears as a head.
/// Eternal: matched by kind, where it built the item's name twice per test,
/// a helmeted mob a frame.
pub(super) fn is_skull(item: &pomme_item::ItemStack) -> bool {
    matches!(
        item.kind(),
        ItemKind::SkeletonSkull
            | ItemKind::WitherSkeletonSkull
            | ItemKind::ZombieHead
            | ItemKind::PlayerHead
            | ItemKind::CreeperHead
            | ItemKind::DragonHead
            | ItemKind::PiglinHead
    )
}

/// The first overlay slot, untinted, when `shown`; no overlays otherwise.
pub(super) fn slot0_tints(shown: bool) -> [Option<[f32; 4]>; MAX_OVERLAYS] {
    if shown {
        SLOT0_TINTS
    } else {
        [None; MAX_OVERLAYS]
    }
}

/// Slot-0 overlay picked by a 1-based id (0 draws nothing), as
/// (`overlay_tints`, `overlay_variants`).
pub(super) fn slot0_overlay(id: u32) -> ([Option<[f32; 4]>; MAX_OVERLAYS], [u32; MAX_OVERLAYS]) {
    (slot0_tints(id != 0), [id.saturating_sub(1), 0, 0, 0, 0])
}

/// `EntityGetter.hasNearbyAlivePlayer`'s players.
/// Eternal: the living entity a conduit's `Target` names, as
/// `ConduitBlockEntity.animationTick` reads it.
pub(super) fn conduit_target(
    entities: &eternal_game::entity::EntityStore,
    id: uuid::Uuid,
) -> Option<eternal_game::world::block_entity_client::ConduitTarget> {
    use eternal_game::entity::dimensions::EntityDimensions;
    let entity = entities.living.values().find(|entity| entity.uuid == id)?;
    let kind = entity.entity_type;
    let (size, eye_height) = if entity.is_baby {
        (
            EntityDimensions::of(kind).baby(kind),
            EntityDimensions::baby_eye_height(kind),
        )
    } else {
        (
            EntityDimensions::of(kind),
            EntityDimensions::eye_height(kind),
        )
    };
    Some(eternal_game::world::block_entity_client::ConduitTarget {
        eye: DVec3::new(
            entity.position.x,
            entity.position.y + f64::from(eye_height),
            entity.position.z,
        ),
        width: size.width,
        height: size.height,
    })
}

pub(super) fn spawner_players(game: &GameState) -> Vec<DVec3> {
    let local = (!game.dead && !is_spectator(game.player.game_mode)).then(|| *game.player.position);
    let others = game
        .entity_store
        .living
        .values()
        .filter(|e| {
            e.entity_type == EntityKind::Player && e.health > 0.0 && !game.tab_list.is_spectator(e)
        })
        .map(|e| *e.position);
    local.into_iter().chain(others).collect()
}

pub(super) fn spawner_renders(
    game: &GameState,
    world_light: &WorldLight,
    partial_tick: f32,
    eye: DVec3,
) -> Vec<EntityRenderInfo> {
    game.chunk_store
        .block_entities
        .near_kinds(
            eye,
            BLOCK_ENTITY_VIEW_DISTANCE,
            eternal_game::world::block_entity::kind_bit(
                pomme_registry::builtin::BlockEntityKind::MobSpawner,
            ),
        )
        .filter_map(|(&pos, be)| {
            let spawner = be.spawner.as_ref()?;
            // TODO: a spawner showing an entity that isn't a mob (an item,
            // TNT, a minecart) draws an empty cage.
            let kind = spawner
                .display
                .filter(|kind| *kind != EntityKind::Player && is_living_mob(kind))?;
            if pos.center().distance_squared(eye) >= BLOCK_ENTITY_VIEW_DISTANCE.powi(2) {
                return None;
            }
            let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
            if game.block_registry.block_state_data(state).id() != "spawner" {
                return None;
            }
            let entity = spawner.display_entity(|| {
                let mut entity = LivingEntity::new(
                    kind,
                    Position::new(0.0, 0.0, 0.0),
                    LookDirection::new(0.0, 0.0),
                    Uuid::nil(),
                );
                entity.apply_spawn_data(&spawner.display_data, &game.registries);
                entity
            });
            let extras = entity_extras(
                0,
                entity,
                partial_tick,
                game.sky_state.game_time as i64,
                game.recipe_book.item_tags(),
            );
            let pose = spawner::body_transform(
                spawner.spin_degrees(partial_tick),
                living_entity_dimensions(entity),
            );
            Some(EntityRenderInfo {
                position: (pos.corner() + spawner::ENTITY_OFFSET).into(),
                entity_kind: kind,
                is_baby: entity.is_baby,
                armor: entity.armor.clone(),
                main_hand: main_hand_kind(entity),
                held_items: held_items(entity),
                body_y_rot_deg: 0.0,
                body_transform: Some(pose * extras.body_transform.unwrap_or(Mat4::IDENTITY)),
                variant_index: extras.variant_index,
                overlay_tints: extras.overlay_tints,
                overlay_variants: extras.overlay_variants,
                base_tint: extras.base_tint.unwrap_or(WHITE_TINT),
                light: block_lighter::light_coords(world_light, [pos.x, pos.y, pos.z]),
                ..Default::default()
            })
        })
        .collect()
}

pub(super) fn main_hand_kind(entity: &LivingEntity) -> Option<ItemKind> {
    entity
        .equipment(EquipmentSlot::Mainhand)
        .map(ItemStack::kind)
}

/// `ArmedEntityRenderState`'s right then left hand items.
/// The local player's stacks by arm, right then left: the selected hotbar
/// slot in the main hand and the offhand slot in the other.
/// Eternal: the local player's numbers for custom model expressions.
pub(super) fn local_player_live(
    game: &GameState,
    core: &AppCore,
    partial_tick: f32,
) -> eternal_models::optifine_entity::anim::PlayerLive {
    use eternal_game::player::hand_anim::UseAnim;
    let main_right = core.menu.main_hand_right();
    let main_swing = game
        .interaction
        .swing_progress(InteractionHand::MainHand, partial_tick);
    let off_swing = game
        .interaction
        .swing_progress(InteractionHand::OffHand, partial_tick);
    let using = |h| game.interaction.use_animation(h, partial_tick);
    eternal_models::optifine_entity::anim::PlayerLive {
        age: game.tick_count as f32 + partial_tick,
        sprinting: game.player.sprinting,
        in_water: game.player.in_water,
        jumping: game.player.was_jump_pressed,
        move_forward: game.player.move_forward,
        move_strafe: game.player.move_strafe,
        using_item: using(InteractionHand::MainHand).is_some()
            || using(InteractionHand::OffHand).is_some(),
        blocking: matches!(using(InteractionHand::MainHand), Some(UseAnim::Block))
            || matches!(using(InteractionHand::OffHand), Some(UseAnim::Block)),
        swing: main_swing.max(off_swing),
        swing_right: (main_swing > 0.0) == main_right,
        right_handed: main_right,
        climbing: false,
        crawling: game.player.swimming_pose && !game.player.swimming,
        gliding: game.player.fall_flying,
        swimming: game.player.swimming,
        flying: game.player.flying,
        sleeping: game.player.is_sleeping(),
        fluid_depth: if game.player.in_water {
            game.player.fluid_height as f32
        } else {
            0.0
        },
    }
}

pub(super) fn local_held_items(
    game: &GameState,
    selected: u8,
    main_right: bool,
) -> [Option<ItemStackData>; 2] {
    let inventory = &game.player.inventory;
    let main = held_stack(&inventory.hotbar_slots()[selected as usize]);
    let off = held_stack(inventory.offhand());
    if main_right { [main, off] } else { [off, main] }
}

/// Eternal: what the F3 cards show.
pub(super) fn eternal_debug_overlay<'a>(
    core: &AppCore,
    game: &GameState,
    gfx: &'a Gfx,
) -> eternal_client_core::ui::eternal_debug::Overlay<'a> {
    use eternal_client_core::ui::eternal_debug::{
        self as cards, EntityCounts, Location, Network, Overlay,
    };
    let target = game.interaction.target.and_then(|t| {
        let HitResult::Block(t) = t else {
            return None;
        };
        let state = game
            .chunk_store
            .get_block_state(t.block_pos.x, t.block_pos.y, t.block_pos.z);
        let data = game.block_registry.block_state_data(state);
        let props = data
            .properties()
            .entries()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect();
        Some((
            glam::IVec3::new(t.block_pos.x, t.block_pos.y, t.block_pos.z),
            data.id().to_string(),
            props,
        ))
    });
    let target_entity = match game.interaction.target {
        Some(HitResult::Entity(hit)) => game
            .entity_store
            .living
            .get(&hit.entity_id)
            .map(|e| e.entity_type)
            .or_else(|| {
                game.non_living_store
                    .entities()
                    .find(|(id, _)| *id == hit.entity_id)
                    .map(|(_, e)| e.kind)
            })
            .map(|kind| (hit.entity_pos, kind.to_str().to_owned())),
        _ => None,
    };
    let mut entities = EntityCounts {
        items: game.item_entity_store.len() as u32,
        other: game.non_living_store.len() as u32,
        // The local player isn't in the store.
        players: 1,
        ..EntityCounts::default()
    };
    for e in game.entity_store.living.values() {
        let kind = e.entity_type;
        if kind == EntityKind::Player {
            entities.players += 1;
        } else if cards::is_hostile(kind) {
            entities.hostile += 1;
        } else if cards::is_mob(kind) {
            entities.passive += 1;
        } else {
            entities.other += 1;
        }
    }
    let network = if game.singleplayer {
        Network::Singleplayer
    } else {
        let ping = game
            .tab_list
            .players
            .get(&core.user.uuid)
            .map(|player| player.latency);
        Network::Server(eternal_net_client::net::connection::last_server(), ping)
    };
    let limit = core.menu.max_framerate;
    let fps_target = (limit < eternal_client_core::ui::menu::MAX_FRAMERATE_UNLIMITED)
        .then_some(limit as f32)
        .or_else(|| cards::refresh_rate_hz(&gfx.window));
    let look = gfx.renderer.camera_look_dir();
    Overlay {
        location: Location {
            position: *game.player.position,
            y_rot_deg: look.y_rot_deg(),
            x_rot_deg: look.x_rot_deg(),
            target,
            target_entity,
            chunks_loaded: gfx.renderer.loaded_chunk_count(),
            sections_drawn: gfx.renderer.sections_drawn(),
            difficulty: game.server.difficulty_label(),
        },
        gpu_name: gfx.renderer.gpu_name(),
        gpu_vendor: gfx.renderer.gpu_vendor(),
        api_version: gfx.renderer.api_version(),
        vram: {
            static VRAM: cards::Throttle<Option<(u64, u64, u64)>> = std::sync::Mutex::new(None);
            cards::throttled(&VRAM, || gfx.renderer.vram())
        },
        fps: gfx.fps_counter.display_fps(),
        fps_history: gfx.fps_counter.history(),
        one_percent_low: gfx.fps_counter.lows().0,
        fps_target,
        network,
        entities,
        screen: (gfx.renderer.screen_width(), gfx.renderer.screen_height()),
        gpu_passes: averaged_gpu_passes(&gfx.renderer.last_timings().gpu),
        vram_by_name: {
            type Parts = std::sync::Mutex<Option<(std::time::Instant, Vec<(String, u64)>)>>;
            static PARTS: Parts = std::sync::Mutex::new(None);
            let mut parts = PARTS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*parts {
                Some((at, list)) if at.elapsed() < std::time::Duration::from_secs(1) => {
                    list.clone()
                }
                _ => {
                    let list = gfx.renderer.vram_by_name(usize::MAX);
                    *parts = Some((std::time::Instant::now(), list.clone()));
                    list
                }
            }
        },
    }
}

/// Eternal: each GPU pass's time averaged over half a second, slowest
/// first, so F3's GPU passes card is readable instead of flickering.
fn averaged_gpu_passes(frame: &[(&'static str, f32)]) -> Vec<(&'static str, f32)> {
    struct Average {
        since: std::time::Instant,
        sums: Vec<(&'static str, f32)>,
        frames: u32,
        shown: Vec<(&'static str, f32)>,
    }
    static AVERAGE: std::sync::Mutex<Option<Average>> = std::sync::Mutex::new(None);
    let mut average = AVERAGE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let average = average.get_or_insert_with(|| Average {
        since: std::time::Instant::now(),
        sums: Vec::new(),
        frames: 0,
        shown: Vec::new(),
    });
    for &(name, ms) in frame {
        match average.sums.iter_mut().find(|(n, _)| *n == name) {
            Some((_, sum)) => *sum += ms,
            None => average.sums.push((name, ms)),
        }
    }
    average.frames += u32::from(!frame.is_empty());
    if average.since.elapsed() >= std::time::Duration::from_millis(500) && average.frames > 0 {
        let frames = average.frames as f32;
        let mut shown: Vec<_> = average
            .sums
            .drain(..)
            .map(|(name, sum)| (name, sum / frames))
            .collect();
        shown.sort_by(|a, b| b.1.total_cmp(&a.1));
        average.shown = shown;
        average.frames = 0;
        average.since = std::time::Instant::now();
    }
    average.shown.clone()
}

/// Eternal: the camera a first-person fishing line runs to.
pub(super) struct RodView {
    pub(super) eye: DVec3,
    pub(super) orientation: glam::Mat3,
    /// The FOV option, which vanilla's near plane uses, not the dynamic one.
    pub(super) fov_deg: f32,
    pub(super) aspect: f32,
    /// `sin(sqrt(attackAnim) * PI)`.
    pub(super) swing: f32,
}

/// Eternal: vanilla `FishingHookRenderer.getPlayerHandPos`: where a player's
/// fishing line ends, at the rod in the hand that holds one (the main hand's
/// side, or the other when the main hand holds no rod). Seen from the local
/// player's eyes, a point in front of the camera; otherwise beside the body.
pub(super) fn rod_tip(
    game: &GameState,
    owner: i32,
    partial: f32,
    first_person: Option<&RodView>,
    local_main_right: bool,
    selected: u8,
) -> Option<DVec3> {
    let local = owner == game.player.entity_id;
    let (eye, body_yaw, crouching, main_right, main_kind) = if local {
        let main = game.player.inventory.hotbar_slots()[selected as usize].kind();
        if let Some(view) = first_person {
            let side = rod_side(local_main_right, main);
            return Some(
                view.eye
                    + crate::app::phases::fishing_hook::first_person_rod_offset(
                        view.orientation,
                        view.fov_deg,
                        view.aspect,
                        side,
                        view.swing,
                    ),
            );
        }
        let position = game
            .player
            .prev_position
            .lerp(game.player.position, f64::from(partial));
        let height = if game.player.crouching {
            eternal_game::player::CROUCH_EYE_HEIGHT
        } else {
            eternal_game::player::STANDING_EYE_HEIGHT
        };
        let yaw = lerp_angle(game.player.prev_body_y_rot, game.player.body_y_rot, partial);
        (
            *position + DVec3::Y * f64::from(height),
            yaw,
            game.player.crouching,
            local_main_right,
            main,
        )
    } else {
        let e = game.entity_store.living.get(&owner)?;
        if e.entity_type != EntityKind::Player {
            return None;
        }
        let main = e
            .equipment(EquipmentSlot::Mainhand)
            .map_or(ItemKind::Air, ItemStack::kind);
        (
            *e.eye_position(partial),
            lerp_angle(e.prev_body_y_rot_deg, e.body_y_rot_deg, partial),
            e.is_crouching,
            !e.left_handed,
            main,
        )
    };
    let side = f64::from(rod_side(main_right, main_kind));
    let yaw = f64::from(body_yaw.to_radians());
    let (sin, cos) = yaw.sin_cos();
    let (j, k) = (side * 0.35, 0.8);
    let drop = if crouching { -0.1875 } else { 0.0 };
    Some(eye + DVec3::new(-cos * j - sin * k, drop - 0.45, -sin * j + cos * k))
}

/// The side, 1 right or -1 left, of the hand holding the rod.
pub(super) fn rod_side(main_right: bool, main: ItemKind) -> f32 {
    let side = if main_right { 1.0 } else { -1.0 };
    if main == ItemKind::FishingRod {
        side
    } else {
        -side
    }
}

/// Eternal: the arm (0 right, 1 left) whose rod `FishingRodCast` reads true
/// for, while its holder fishes: the first holding a rod.
pub(super) fn fishing_arm(
    held: &[Option<impl std::borrow::Borrow<ItemStackData>>; 2],
    fishing: bool,
) -> Option<usize> {
    held.iter()
        .position(|stack| {
            stack.as_ref().is_some_and(|s| {
                std::borrow::Borrow::<ItemStackData>::borrow(s).kind == ItemKind::FishingRod
            })
        })
        .filter(|_| fishing)
}

/// Eternal: what `CustomHeadLayer` draws on the head: a skull, or an item
/// with no armor model (`HumanoidArmorLayer.shouldRender` false), as the
/// heads Hypixel's minions and pets wear on armor stands. Shared with the
/// entity's equipment, not cloned each frame.
pub(super) fn worn_head_item(entity: &LivingEntity) -> Option<std::sync::Arc<ItemStackData>> {
    let item = entity.equipment(EquipmentSlot::Head)?;
    if entity.armor[0].is_some() && !is_skull(item) {
        return None;
    }
    entity.equipment.shared(&EquipmentSlot::Head).cloned()
}

/// `ArmedEntityRenderState`'s right then left hand items, non-empty
/// (`held_stack`). Eternal: shared with the entity's equipment, so a frame
/// copies a pointer, not each stack's components.
pub(super) fn held_items(entity: &LivingEntity) -> [Option<std::sync::Arc<ItemStackData>>; 2] {
    [true, false].map(|right| {
        entity
            .shared_item_held_by_arm(right)
            .filter(|stack| !stack.is_empty())
            .cloned()
    })
}

pub(super) fn tick_spawners(game: &mut GameState, camera_pos: DVec3) {
    let players = spawner_players(game);
    for pos in game.chunk_store.block_entities.tick_spawners(&players) {
        let at = pos.corner() + dvec3(fastrand::f64(), fastrand::f64(), fastrand::f64());
        game.particle_store.add_spawner_particles(at, camera_pos);
    }
}
