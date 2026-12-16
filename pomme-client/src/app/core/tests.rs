use eternal_core::attribute::{
    AttributeKind, AttributeMap, AttributeModifier, AttributeModifierOperation, AttributeSnapshot,
};
use eternal_core::components::{LookDirection, Position, Velocity};
use eternal_game::chat::ChatMessageTag;
use eternal_game::net::chat_verify::SignedChatBody;
use eternal_game::player::tab_list::{PlayerInfoEntry, TabList};
use eternal_game::player::{LocalPlayer, valid_player_name};

use super::{
    CHUNK_PACKET_BUDGET, CursorOp, DeathRoute, HeadProfile, MENU_REPEAT_DELAY,
    MENU_REPEAT_INTERVAL, RepeatStepper, accepted_player_chat_tag, cursor_step, death_route,
    player_input_state, resolve_corrected_look, resolve_head_profile,
    resolve_player_position_correction, serverbound_player_input, sync_living_attribute_mirrors,
    sync_player_attribute_mirrors, sync_respawn_attributes,
};
use crate::app::input::{InputState, gamepad_movement_axes};

fn tab_list_with(uuid: uuid::Uuid, name: &str, textures: Option<&str>) -> TabList {
    let mut tab_list = TabList::new();
    tab_list.apply_update(
        &pomme_protocol::player_info::Actions {
            add_player: true,
            ..Default::default()
        },
        &[PlayerInfoEntry {
            uuid,
            name: name.to_owned(),
            textures: textures.map(str::to_owned),
            game_mode: 0,
            listed: true,
            latency: 0,
            display_name: None,
            list_order: 0,
            chat_session: None,
        }],
    );
    tab_list
}

#[test]
fn packets_wait_only_on_a_frame_that_owes_no_tick() {
    use crate::app::TICK_RATE;
    let spent = CHUNK_PACKET_BUDGET;
    assert!(!super::defer_packets(spent / 2, 0.0));
    assert!(super::defer_packets(spent, 0.9 * TICK_RATE));
    assert!(!super::defer_packets(spent, TICK_RATE));
    assert!(!super::defer_packets(spent * 10, 3.0 * TICK_RATE));
}

#[test]
fn the_fov_follows_the_movement_speed_attribute() {
    let mut player = LocalPlayer::new();
    assert_eq!(super::compute_fov_modifier(&player, None, 1.0), 1.0);
    player.set_sprinting(true);
    assert!((super::compute_fov_modifier(&player, None, 1.0) - 1.15).abs() < 1.0e-6);
    // A server that raises the walking speed with the attribute's base
    // leaves the ratio, and the FOV, where it was.
    player.set_sprinting(false);
    player.walk_speed = 0.2;
    player
        .attributes
        .apply_snapshot(&eternal_core::attribute::AttributeSnapshot {
            attribute: AttributeKind::MovementSpeed,
            base: f64::from(0.2_f32),
            modifiers: Vec::new(),
        });
    assert_eq!(super::compute_fov_modifier(&player, None, 1.0), 1.0);
    // `walkingSpeed` 0 skips the term rather than dividing by it.
    player.walk_speed = 0.0;
    assert_eq!(super::compute_fov_modifier(&player, None, 1.0), 1.0);
}

/// A drawn bow narrows the FOV by up to 15% over its first second.
#[test]
fn drawing_a_bow_narrows_the_fov() {
    let player = LocalPlayer::new();
    let fov = |ticks| super::compute_fov_modifier(&player, Some(ticks), 1.0);
    assert!((fov(10) - (1.0 - 0.25 * 0.15)).abs() < 1.0e-6);
    assert!((fov(40) - 0.85).abs() < 1.0e-6);
    assert!((super::compute_fov_modifier(&player, Some(40), 0.0) - 1.0).abs() < 1.0e-6);
}

#[test]
fn a_player_goes_by_the_name_it_spawned_with() {
    use pomme_registry::builtin::EntityKind;

    let uuid = uuid::Uuid::from_u128(7);
    let mut npc = eternal_game::entity::LivingEntity::new(
        EntityKind::Player,
        Default::default(),
        Default::default(),
        uuid,
    );
    // Without one it reads the tab list, and its UUID outside it.
    let listed = tab_list_with(uuid, "Listed", None);
    assert_eq!(npc.scoreboard_name(&listed), "Listed");
    assert_eq!(npc.scoreboard_name(&TabList::new()), uuid.to_string());
    // The name outlives the entry, and a rename in the list.
    npc.profile_name = Some("Npc".into());
    assert_eq!(npc.scoreboard_name(&TabList::new()), "Npc");
    assert_eq!(npc.scoreboard_name(&listed), "Npc");
}

#[test]
fn a_login_or_another_dimension_starts_a_new_level() {
    let (overworld, nether) = ("minecraft:overworld", "minecraft:the_nether");
    // A proxy moving the player to another server logs them in again.
    assert!(super::starts_new_level(true, overworld, overworld));
    assert!(super::starts_new_level(false, overworld, nether));
    // A respawn after dying keeps the level and what is in it.
    assert!(!super::starts_new_level(false, overworld, overworld));
}

#[test]
fn player_names_follow_the_codec_rules() {
    assert!(valid_player_name("Dinnerbone"));
    assert!(valid_player_name("a_1234567890_bcd"));
    // 17 characters, a space, a control character and a non-ASCII one.
    assert!(!valid_player_name("a_1234567890_bcde"));
    assert!(!valid_player_name("two words"));
    assert!(!valid_player_name("tab	here"));
    assert!(!valid_player_name("héllo"));
}

#[test]
fn profiles_resolve_like_resolvable_profile() {
    let uuid = uuid::Uuid::from_u128(1);
    let tab_list = tab_list_with(uuid, "Alex", Some("packed"));

    // Dynamic: one of name/id and no properties, so the tab list answers
    // first — by name, ignoring case.
    let by_name = HeadProfile {
        id: None,
        name: Some("alex".to_owned()),
        textures: None,
        patch_texture: None,
    };
    assert!(!by_name.is_static());
    let resolved = resolve_head_profile(by_name, &tab_list);
    assert_eq!(resolved.id, Some(uuid));
    assert_eq!(resolved.textures.as_deref(), Some("packed"));

    let by_id = HeadProfile {
        id: Some(uuid),
        name: None,
        textures: None,
        patch_texture: None,
    };
    assert_eq!(
        resolve_head_profile(by_id, &tab_list).textures.as_deref(),
        Some("packed")
    );

    // A name nobody in the list has keeps its own identity for the
    // Mojang lookup.
    let stranger = HeadProfile {
        id: None,
        name: Some("Notch".to_owned()),
        textures: None,
        patch_texture: None,
    };
    assert_eq!(resolve_head_profile(stranger.clone(), &tab_list), stranger);

    // Static: both, neither, or properties present, and never resolved.
    let both = HeadProfile {
        id: Some(uuid),
        name: Some("Alex".to_owned()),
        textures: None,
        patch_texture: None,
    };
    assert!(both.is_static());
    assert_eq!(resolve_head_profile(both.clone(), &tab_list), both);
    assert!(
        HeadProfile {
            id: None,
            name: None,
            textures: None,
            patch_texture: None,
        }
        .is_static()
    );
    assert!(
        HeadProfile {
            id: None,
            name: Some("Alex".to_owned()),
            textures: Some("packed".to_owned()),
            patch_texture: None,
        }
        .is_static()
    );
}

/// Total steps from holding `dir` for `seconds` at a fixed frame time.
fn held_steps(dir: i32, seconds: f32, dt: f32) -> i32 {
    let mut stepper = RepeatStepper::default();
    let mut total = 0;
    let mut elapsed = 0.0;
    while elapsed < seconds {
        total += stepper.step(dir, dt);
        elapsed += dt;
    }
    total
}

#[test]
fn dpad_press_steps_once_then_waits_for_the_repeat_delay() {
    let dt = 1.0 / 60.0;
    // Only the press itself until the delay is up, then repeats.
    assert_eq!(held_steps(1, MENU_REPEAT_DELAY - dt, dt), 1);
    assert!(held_steps(1, MENU_REPEAT_DELAY + MENU_REPEAT_INTERVAL * 2.0, dt) > 1);
}

/// The regression this guards: reading the DPad as level state stepped
/// once per rendered frame, so a second of holding gave 60 steps at 60fps
/// and 300 at 300fps. Sampling a fixed repeat at different frame times
/// still lands a step either side of a boundary, hence the tolerance.
#[test]
fn dpad_repeat_rate_does_not_depend_on_the_framerate() {
    // One press plus a second minus the delay, repeating at the interval.
    let expected = 1 + ((1.0 - MENU_REPEAT_DELAY) / MENU_REPEAT_INTERVAL) as i32;
    for dt in [1.0 / 30.0, 1.0 / 60.0, 1.0 / 144.0, 1.0 / 300.0] {
        let steps = held_steps(1, 1.0, dt);
        assert!(
            (steps - expected).abs() <= 1,
            "{steps} steps in a second at dt {dt}, expected about {expected}"
        );
    }
}

#[test]
fn releasing_re_arms_the_delay_and_a_flip_steps_immediately() {
    let dt = 1.0 / 60.0;
    let mut stepper = RepeatStepper::default();
    assert_eq!(stepper.step(1, dt), 1);
    assert_eq!(stepper.step(0, dt), 0);
    assert_eq!(stepper.step(1, dt), 1);
    // Right to Left with no neutral frame between.
    assert_eq!(stepper.step(-1, dt), -1);
    assert_eq!(stepper.step(-1, dt), 0);
}

#[test]
fn controller_packet_directions_match_physical_stick_direction() {
    let input = InputState::released();

    let right_state =
        player_input_state(&input, gamepad_movement_axes(glam::vec2(1.0, 0.0)), false);
    let right = serverbound_player_input(&right_state);
    assert!(right.right);
    assert!(!right.left);

    let left_state =
        player_input_state(&input, gamepad_movement_axes(glam::vec2(-1.0, 0.0)), false);
    let left = serverbound_player_input(&left_state);
    assert!(left.left);
    assert!(!left.right);

    let forward_right_state =
        player_input_state(&input, gamepad_movement_axes(glam::vec2(0.8, 0.8)), false);
    let forward_right = serverbound_player_input(&forward_right_state);
    assert!(forward_right.forward);
    assert!(forward_right.right);
    assert!(!forward_right.backward);
    assert!(!forward_right.left);
}

#[test]
fn cursor_never_grabs_while_unfocused() {
    assert_eq!(
        cursor_step(false, false, true, false),
        (CursorOp::Keep, false, false)
    );
    assert_eq!(
        cursor_step(true, true, true, false),
        (CursorOp::Keep, true, true)
    );
}

#[test]
fn cursor_calls_are_idempotent() {
    assert_eq!(
        cursor_step(false, false, false, true),
        (CursorOp::Keep, false, false)
    );
    assert_eq!(
        cursor_step(true, false, true, true),
        (CursorOp::Keep, true, false)
    );
}

#[test]
fn cursor_centers_once_on_grabbed_to_released() {
    let (op, grabbed, stale) = cursor_step(true, false, false, true);
    assert_eq!(op, CursorOp::Release { center: true });
    assert_eq!(
        cursor_step(grabbed, stale, false, true),
        (CursorOp::Keep, false, false)
    );
}

#[test]
fn stale_cursor_reissues_without_warping_a_free_cursor() {
    // Refocus while gameplay holds the grab: the WM may have dropped the
    // lock, so it is re-locked.
    assert_eq!(
        cursor_step(true, true, true, true),
        (CursorOp::Grab, true, false)
    );
    // Refocus on a screen: the release is re-issued without a warp.
    assert_eq!(
        cursor_step(false, true, false, true),
        (CursorOp::Release { center: false }, false, false)
    );
}

#[test]
fn death_route_follows_show_death_screen() {
    assert_eq!(death_route(true), DeathRoute::ShowDeathScreen);
    assert_eq!(death_route(false), DeathRoute::Respawn);
}

fn chat_body() -> SignedChatBody {
    SignedChatBody {
        content: "hello".to_owned(),
        timestamp_ms: 1_000,
        salt: 0,
        last_seen: Vec::new(),
        message_index: 0,
        decorated_content: Box::new(pomme_text::Component::text("hello")),
        decorated_signed_content: Box::new(pomme_text::Component::text("hello")),
        modified_style: true,
        fully_filtered: false,
    }
}

#[test]
fn integrated_server_own_chat_is_always_secure() {
    let body = chat_body();
    let bindings = eternal_input::input::key_bindings::KeyBindings::default();
    let expired_now = 1_000 + 8 * 60 * 1000;
    assert_eq!(
        accepted_player_chat_tag(true, false, &body, expired_now, false, &bindings),
        None
    );
    assert_eq!(
        accepted_player_chat_tag(true, true, &body, expired_now, false, &bindings),
        None
    );
    assert_eq!(
        accepted_player_chat_tag(true, true, &body, 1_001, true, &bindings),
        None
    );

    assert_eq!(
        accepted_player_chat_tag(false, false, &body, 1_001, false, &bindings),
        Some(ChatMessageTag::NotSecure)
    );
    assert_eq!(
        accepted_player_chat_tag(false, true, &body, expired_now, false, &bindings),
        Some(ChatMessageTag::NotSecure)
    );
    assert_eq!(
        accepted_player_chat_tag(false, true, &body, 1_001, true, &bindings),
        Some(ChatMessageTag::Modified {
            original: "hello".to_owned(),
        })
    );
}

#[test]
fn correction_pitch_clamps_before_entity_setter_modulo() {
    let current = LookDirection::new(30.0, 80.0);

    let absolute = resolve_corrected_look(current, 720.0, 360.0, false, false);
    assert_eq!(absolute.y_rot_deg(), 720.0);
    assert_eq!(absolute.x_rot_deg(), 90.0);

    let relative = resolve_corrected_look(current, 400.0, 50.0, true, true);
    assert_eq!(relative.y_rot_deg(), 430.0);
    assert_eq!(relative.x_rot_deg(), 90.0);
}

#[test]
fn mounted_player_position_correction_is_acknowledged_without_local_application() {
    use pomme_protocol::entity::{PositionMoveRotation, Relative};

    let mut player = LocalPlayer::new();
    player.position = Position::new(1.0, 2.0, 3.0);
    player.prev_position = Position::new(0.5, 1.5, 2.5);
    player.velocity = Velocity::new(0.1, 0.2, 0.3);
    player.look_dir = LookDirection::new(10.0, 20.0);
    player.prev_look_dir = LookDirection::new(5.0, 15.0);

    let change = PositionMoveRotation {
        position: glam::DVec3::new(100.0, 200.0, 300.0),
        delta: glam::DVec3::new(1.0, 2.0, 3.0),
        y_rot: 90.0,
        x_rot: 45.0,
    };
    let relative = Relative::default();

    let unmounted = resolve_player_position_correction(&player, &change, &relative, false)
        .expect("unmounted correction applies");
    assert_eq!(unmounted.position, Position::new(100.0, 200.0, 300.0));
    assert_eq!(unmounted.velocity, Velocity::new(1.0, 2.0, 3.0));
    assert_eq!(unmounted.look_dir, LookDirection::new(90.0, 45.0));

    assert!(
        resolve_player_position_correction(&player, &change, &relative, true).is_none(),
        "vanilla mounted clients acknowledge the teleport but keep current local PosRot"
    );
}

#[test]
fn player_input_packet_uses_physical_sprint_key_state() {
    let input = InputState::released();
    let pressed = serverbound_player_input(&player_input_state(&input, glam::Vec2::ZERO, true));
    let released = serverbound_player_input(&player_input_state(&input, glam::Vec2::ZERO, false));
    assert!(pressed.sprint);
    assert!(!released.sprint);
}

#[test]
fn max_health_updates_clamp_current_health() {
    let mut attributes = AttributeMap::player();
    let (mut health, mut max_health, mut camera_distance) = (18.0, 20.0, 4.0);
    let mut set_max_health = |base, dirty: bool| {
        assert!(attributes.apply_snapshot(&AttributeSnapshot {
            attribute: AttributeKind::MaxHealth,
            base,
            modifiers: vec![],
        }));
        sync_living_attribute_mirrors(
            &attributes,
            &mut health,
            &mut max_health,
            &mut camera_distance,
            |_| dirty,
        );
        (health, max_health)
    };
    assert_eq!(set_max_health(10.0, false), (18.0, 10.0));
    assert_eq!(set_max_health(10.0, true), (10.0, 10.0));
    assert_eq!(set_max_health(30.0, true), (10.0, 30.0));
}

#[test]
fn respawn_sync_applies_attributes_after_player_reset() {
    let mut player = LocalPlayer::new();
    assert!(player.attributes.apply_snapshot(&AttributeSnapshot {
        attribute: AttributeKind::Armor,
        base: 6.0,
        modifiers: vec![AttributeModifier {
            id: "minecraft:test_armor".into(),
            amount: 2.0,
            operation: AttributeModifierOperation::Value,
        }],
    }));
    assert!(player.attributes.apply_snapshot(&AttributeSnapshot {
        attribute: AttributeKind::MaxHealth,
        base: 10.0,
        modifiers: vec![AttributeModifier {
            id: "minecraft:test_health".into(),
            amount: 4.0,
            operation: AttributeModifierOperation::Value,
        }],
    }));

    player.reset_for_respawn(false);
    sync_respawn_attributes(&mut player, true);
    assert_eq!(player.armor, 8);
    assert_eq!(player.max_health, 14.0);
    assert_eq!(player.health, 14.0);

    player.reset_for_respawn(false);
    sync_respawn_attributes(&mut player, false);
    assert_eq!(player.armor, 6);
    assert_eq!(player.max_health, 10.0);
    assert_eq!(player.health, 10.0);
}

#[test]
fn max_absorption_update_clamps_absorption() {
    let mut player = LocalPlayer::new();
    player.absorption = 8.0;
    assert!(player.attributes.apply_snapshot(&AttributeSnapshot {
        attribute: AttributeKind::MaxAbsorption,
        base: 4.0,
        modifiers: vec![],
    }));
    sync_player_attribute_mirrors(&mut player, |_| false);
    assert_eq!(player.absorption, 8.0);
    sync_player_attribute_mirrors(&mut player, |kind| kind == AttributeKind::MaxAbsorption);
    assert_eq!(player.absorption, 4.0);
}

#[test]
fn chunk_detail_off_keeps_every_column_at_full_detail() {
    use eternal_world::position::ChunkPos;
    let player = ChunkPos::new(0, 0);
    let far = ChunkPos::new(100, -100);
    assert_eq!(super::chunk_lod(far, player, 8), 2);
    assert_eq!(
        super::chunk_lod(far, player, eternal_client_core::ui::menu::CHUNK_DETAIL_OFF),
        0
    );
}
