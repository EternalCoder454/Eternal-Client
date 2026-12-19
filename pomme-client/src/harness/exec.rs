//! Runs one [`Command`] against the app, as its UI path would.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::protocol::{self, Command, CreativeSetSlot};
use crate::app::core::AppCore;
use crate::app::input::{Action, InputKey};
use crate::app::phases::AppPhase;

/// How long a requested screenshot may take to be written.
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(15);

pub enum Outcome {
    Done(Result<Value, String>),
    /// Answered once the screenshot at this path is written, then scaled to
    /// at most the width given.
    Screenshot(PathBuf, Option<u32>),
}

pub fn run(command: &Command, core: &mut AppCore, phase: &mut AppPhase) -> Outcome {
    if runs_anywhere(command) {
        return run_anywhere(command, core, phase);
    }
    // Eternal: the wheel over the open screen outside a world too.
    if let Command::Scroll { y } = command
        && !matches!(phase, AppPhase::InGame { .. })
    {
        core.input.on_menu_scroll_xy(0.0, *y);
        return Outcome::Done(Ok(Value::Null));
    }
    let name = phase_name(phase);
    let AppPhase::InGame {
        gfx,
        connection,
        game,
        ..
    } = phase
    else {
        return Outcome::Done(Err(format!("not in game ({name})")));
    };
    Outcome::Done(match command {
        Command::Chat { text } => {
            // Eternal: a script can't know the test server's port, so
            // `{server_host}` and `{server_port}` stand for the joined one.
            let text = expand_server(text);
            connection.packet_tx.send_chat(text);
            Ok(Value::Null)
        }
        Command::OpenInventory | Command::CloseMenu => {
            if *command == Command::OpenInventory {
                game.open_inventory();
            } else {
                game.close_inventory();
            }
            core.apply_cursor_grab(&gfx.window, Some(game));
            Ok(Value::Null)
        }
        Command::Click(click) => {
            if game.open_menu_id().is_none() {
                Err("no menu open".into())
            } else {
                crate::app::phases::in_game::send_container_clicks(
                    game,
                    connection,
                    &core.audio,
                    vec![click.operation()],
                );
                Ok(Value::Null)
            }
        }
        Command::CreativeSetSlot(CreativeSetSlot { slot, from }) => {
            let stack = game.player.inventory.slot(usize::from(*from)).clone();
            if crate::app::phases::in_game::set_creative_slot(game, connection, *slot, stack) {
                Ok(Value::Null)
            } else {
                Err("not in creative mode".into())
            }
        }
        Command::Inventory => to_value(protocol::inventory(game)),
        Command::Entities => to_value(protocol::entities(game)),
        Command::Player => to_value(protocol::player(game)),
        Command::Hud => to_value(protocol::hud(game)),
        Command::Sounds => to_value(core.audio.recent_sounds()),
        Command::Block { at } => Ok(json!(protocol::block(game, *at))),
        Command::Bind(bind) => bind_keys(core, bind),
        Command::Option(options) => set_options(core, options).inspect(|_| {
            if options.resource_pack.is_some()
                || options.mipmap_levels.is_some()
                || options.anisotropy.is_some()
            {
                crate::app::pack_options::apply_resource_pack_options(
                    core,
                    &mut gfx.renderer,
                    Some(game),
                );
            }
        }),
        Command::HoldPackets { hold } => {
            game.hold_packets = *hold;
            Ok(Value::Null)
        }
        Command::GolemFlower { offering } => {
            let golems: Vec<i32> = game
                .entity_store
                .living
                .iter()
                .filter(|(_, e)| e.entity_type == pomme_registry::builtin::EntityKind::IronGolem)
                .map(|(id, _)| *id)
                .collect();
            for id in golems {
                game.entity_store.set_golem_offering_flower(id, *offering);
            }
            Ok(Value::Null)
        }
        Command::TestCape => {
            use eternal_game::player::skin::{CapeImage, SkinData};
            let solid = |w: u32, h: u32, rgba: [u8; 4]| rgba.repeat((w * h) as usize);
            let skin = SkinData {
                pixels: solid(64, 64, [120, 120, 120, 255]),
                width: 64,
                height: 64,
                slim: false,
                cape: Some(CapeImage {
                    pixels: solid(64, 32, [220, 20, 20, 255]),
                    width: 64,
                    height: 32,
                }),
                elytra: None,
            };
            gfx.renderer
                .update_player_entity_skin(&core.user.uuid, &skin);
            Ok(Value::Null)
        }
        Command::ShoulderParrots(parrots) => {
            game.player.shoulder_parrots = parrots.map(|v| u8::try_from(v).ok());
            Ok(Value::Null)
        }
        Command::Deterministic => {
            game.deterministic = true;
            game.block_light_flicker = 0.0;
            Ok(Value::Null)
        }
        Command::BreakProgress(p) => {
            let pos = eternal_world::position::BlockPos::new(p.at[0], p.at[1], p.at[2]);
            let tick = game.tick_count;
            game.server.block_destruction(p.breaker, pos, p.stage, tick);
            Ok(Value::Null)
        }
        Command::Leash { mob, holder } => {
            game.server.apply(
                &eternal_game::net::server_event::ServerEvent::EntityLink {
                    source: *mob,
                    dest: *holder,
                },
                game.tick_count,
            );
            Ok(Value::Null)
        }
        Command::ChunkArenas(arenas) => {
            if gfx
                .renderer
                .set_chunk_arena_limits(arenas.vertices, arenas.max)
            {
                game.rebuild_meshes();
            }
            Ok(Value::Null)
        }
        Command::Hover(target) => hover(core, gfx, game, target),
        Command::Scroll { y } => {
            // Eternal: Advancements and Statistics take the wheel too.
            if game.gui_open() || game.options_from_game || game.progress_open() {
                core.input.on_menu_scroll_xy(0.0, *y);
            } else {
                // Eternal: the world's wheel, Zoom and plugins first.
                crate::app::scroll_world(core, *y);
            }
            Ok(Value::Null)
        }
        Command::LookAt { at } => {
            let eye = game.player.eye_pos();
            let (y_rot, x_rot) = protocol::look_angles(eye.into(), glam::DVec3::from_array(*at));
            let look = eternal_core::components::LookDirection::new(y_rot, x_rot);
            game.player.look_dir = look;
            gfx.renderer.reset_camera(eye, look);
            Ok(Value::Null)
        }
        Command::Advancements => Ok(json!(game.toasts.advancement_ids().collect::<Vec<_>>())),
        Command::ChatLog => Ok(json!(game.chat.message_texts().collect::<Vec<_>>())),
        Command::Target => Ok(super::agent::target(game)),
        Command::Subscribe { .. } => Err("subscribe works only on the socket".into()),
        _ => unreachable!("runs_anywhere lists the commands run_anywhere runs"),
    })
}

/// Whether `command` works outside a world too, on the menu: status, input
/// and screenshots.
pub fn runs_anywhere(command: &Command) -> bool {
    matches!(
        command,
        Command::Status
            | Command::Press(_)
            | Command::KeyDown(_)
            | Command::KeyUp(_)
            | Command::Focus { .. }
            | Command::Modifiers(_)
            | Command::Cursor { .. }
            | Command::CursorToButton { .. }
            | Command::Buttons
            | Command::ClickButton { .. }
            | Command::WindowState
            | Command::CursorInPanel { .. }
            | Command::Text { .. }
            | Command::MouseDown { .. }
            | Command::MouseUp { .. }
            | Command::Screenshot { .. }
    ) || matches!(command, Command::Option(options) if options.menu_only()) // Eternal
}

fn run_anywhere(command: &Command, core: &mut AppCore, phase: &mut AppPhase) -> Outcome {
    Outcome::Done(match command {
        Command::Status => Ok(json!(phase_name(phase))),
        Command::Press(press) => keyboard_key(&press.action, &press.key).map(|code| {
            // On the menu every key goes to the open screen.
            let to_screen = match phase {
                // The chat box takes typing as a screen's field does.
                // Eternal: and Settings opened from the game, as
                // `App::window_event` hands them every key.
                AppPhase::InGame { game, .. } => {
                    game.wants_text_input()
                        || game.chat.is_open()
                        || game.options_from_game
                        // Eternal: as `App::window_event` hands the pause
                        // menu Tab and Enter.
                        || (game.paused
                            && matches!(
                                code,
                                winit::keyboard::KeyCode::Tab
                                    | winit::keyboard::KeyCode::Enter
                                    | winit::keyboard::KeyCode::NumpadEnter
                            ))
                }
                _ => true,
            };
            // Eternal: F2 goes with the window's key events, which a press
            // here skips.
            if core
                .input
                .key_bindings
                .matches_key(eternal_input::input::action::Action::Screenshot, code)
                && let Some(gfx) = phase.gfx_mut()
            {
                gfx.renderer.request_screenshot();
            }
            core.input.press_key(code, press.ctrl, to_screen);
            Value::Null
        }),
        Command::KeyDown(key) | Command::KeyUp(key) => {
            keyboard_key(&key.action, &key.key).map(|code| {
                let down = matches!(command, Command::KeyDown(_));
                core.input.hold_key(code, down, key.repeat);
                Value::Null
            })
        }
        Command::Focus { focused } => {
            crate::app::focus_changed(core, phase, *focused);
            Ok(Value::Null)
        }
        Command::Modifiers(modifiers) => {
            core.input.hold_harness_shift(modifiers.shift);
            Ok(Value::Null)
        }
        Command::Cursor { at } => phase
            .gfx_mut()
            .ok_or_else(|| "no window yet".to_owned())
            .map(|gfx| {
                let gs = gui_scale(core, gfx);
                core.input.on_cursor_moved(at[0] * gs, at[1] * gs);
                Value::Null
            }),
        Command::CursorInPanel { at } => super::buttons::find_prefix("panel@")
            .ok_or_else(|| "no container panel on screen".to_owned())
            .map(|(label, [x, y, _, _])| {
                let scale: f32 = label["panel@".len()..].parse().unwrap_or(1.0);
                core.input
                    .on_cursor_moved(x + at[0] * scale, y + at[1] * scale);
                Value::Null
            }),
        Command::CursorToButton { label } => super::buttons::find(label)
            .ok_or_else(|| format!("no button {label:?} on screen"))
            .map(|[x, y, w, h]| {
                core.input.on_cursor_moved(x + w / 2.0, y + h / 2.0);
                Value::Null
            }),
        Command::Buttons => Ok(super::agent::buttons()),
        Command::ClickButton { label } => super::buttons::find(label)
            .ok_or_else(|| format!("no button {label:?} on screen"))
            .map(|[x, y, w, h]| {
                core.input.on_cursor_moved(x + w / 2.0, y + h / 2.0);
                for state in [
                    winit::event::ElementState::Pressed,
                    winit::event::ElementState::Released,
                ] {
                    core.input
                        .harness_mouse_button(winit::event::MouseButton::Left, state);
                }
                Value::Null
            }),
        Command::WindowState => Ok(super::agent::window_state(core, phase)),
        Command::Text { text } => {
            // Eternal: the test server's address, remembered across a
            // singleplayer world, for the Direct Connection field.
            core.input.type_text(expand_server(text));
            Ok(Value::Null)
        }
        Command::MouseDown { button } | Command::MouseUp { button } => {
            let state = if matches!(command, Command::MouseDown { .. }) {
                winit::event::ElementState::Pressed
            } else {
                winit::event::ElementState::Released
            };
            core.input.harness_mouse_button((*button).into(), state);
            Ok(Value::Null)
        }
        Command::Screenshot {
            path,
            keep_chat,
            max_width,
        } => {
            if !keep_chat && let AppPhase::InGame { game, .. } = phase {
                game.chat.clear_messages();
            }
            let Some(gfx) = phase.gfx_mut() else {
                return Outcome::Done(Err("no window yet".into()));
            };
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // A shot from an earlier run would read as this one written.
            let _ = std::fs::remove_file(path);
            gfx.renderer.request_screenshot_to(path.clone());
            return Outcome::Screenshot(path.clone(), *max_width);
        }
        // Eternal: options the menu holds alone, such as the GUI scale.
        Command::Option(options) => set_options(core, options),
        _ => unreachable!("runs_anywhere lists the commands run here"),
    })
}

fn to_value(value: impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// A requested screenshot's progress: `Some(Ok)` once `path` is written,
/// `Some(Err)` when it took too long since `asked`, `None` while pending.
pub fn screenshot_progress(
    phase: &mut AppPhase,
    path: &Path,
    asked: Instant,
) -> Option<Result<(), String>> {
    let saving = phase
        .gfx_mut()
        .is_none_or(|gfx| gfx.renderer.screenshot_saving());
    if !saving && path.exists() {
        Some(Ok(()))
    } else if asked.elapsed() > SCREENSHOT_TIMEOUT {
        Some(Err("screenshot never written".into()))
    } else {
        None
    }
}

pub fn phase_name(phase: &AppPhase) -> &'static str {
    match phase {
        AppPhase::Setup { .. } => "setup",
        AppPhase::InMenu { .. } => "menu",
        AppPhase::Connecting { .. } => "connecting",
        AppPhase::InGame { .. } => "in_game",
        AppPhase::SavingWorld { .. } => "saving",
    }
}

fn action(id: &str) -> Result<Action, String> {
    Action::from_id(id).ok_or_else(|| format!("no key binding {id}"))
}

fn input_key(id: &str) -> Result<InputKey, String> {
    InputKey::from_input_id(id).map_err(|e| e.to_string())
}

/// The keyboard key a binding `action` defaults to, or the physical `key`.
fn keyboard_key(
    action_id: &Option<String>,
    key: &Option<String>,
) -> Result<winit::keyboard::KeyCode, String> {
    match (action_id, key) {
        (Some(id), None) => action(id)?
            .default_key()
            .ok_or_else(|| format!("{id} has no default key")),
        (None, Some(id)) => match input_key(id)? {
            InputKey::Keyboard(code) => Ok(code),
            _ => Err(format!("{id} isn't a keyboard key")),
        },
        _ => Err("a key takes one of action or key".into()),
    }
}

fn bind_keys(core: &mut AppCore, bind: &protocol::Bind) -> Result<Value, String> {
    let action = action(&bind.action)?;
    match &bind.keys {
        Some(keys) => {
            let inputs = keys
                .iter()
                .map(|id| input_key(id))
                .collect::<Result<_, _>>()?;
            core.input.key_bindings.set(action, inputs);
        }
        None => core.input.key_bindings.reset(action),
    }
    Ok(Value::Null)
}

/// Sets options as their screen would, then saves them as it does closing.
fn set_options(core: &mut AppCore, options: &protocol::OptionSet) -> Result<Value, String> {
    if let Some(hand) = options.main_hand {
        core.menu
            .set_main_hand_right(hand == protocol::Hand::Right, &core.input.key_bindings);
    }
    if let Some(radius) = options.menu_background_blur {
        core.menu.set_menu_background_blurriness(radius);
    }
    if let Some(brightness) = options.brightness {
        core.menu.brightness = brightness.clamp(0.0, 1.0);
    }
    if let Some(pack) = &options.shader_pack {
        core.menu.shader_pack = (!pack.is_empty()).then(|| pack.clone());
    }
    if let Some(chunks) = options.render_distance {
        core.menu.render_distance = chunks.clamp(2, core.menu.render_distance_max());
    }
    if let Some(chunks) = options.distant_terrain {
        core.menu.set_distant_terrain(chunks);
    }
    if let Some(generate) = options.generate_distant_terrain {
        core.menu.generate_distant_terrain = generate;
    }
    if let Some(pack) = &options.resource_pack {
        let (name, enable) = match pack.strip_prefix('-') {
            Some(name) => (name, false),
            None => (pack.as_str(), true),
        };
        let location = format!("file/{name}");
        let id = core
            .resource_catalog()
            .available_packs()
            .find(|pack| pack.location().id == location)
            .map(|pack| pack.id().clone())
            .ok_or_else(|| format!("no resource pack {name} in resourcepacks/"))?;
        core.menu.toggle_resource_pack(id, enable);
    }
    if let Some(secs) = options.chunk_fade {
        core.menu.set_chunk_fade_secs(secs);
    }
    if let Some(show) = options.show_subtitles {
        core.menu.show_subtitles = show;
    }
    if let Some(limit) = options.inactivity_fps_limit {
        core.menu.inactivity_fps_limit = limit;
    }
    if let Some(limit) = options.unfocused_fps {
        core.menu.unfocused_fps = limit;
    }
    for (&part, &shown) in options.skin_parts.iter().flatten() {
        core.menu.set_model_part(part, shown);
    }
    if let Some(scale) = options.gui_scale {
        core.menu.gui_scale_setting = scale;
    }
    if let Some(px) = options.hotbar_height {
        core.menu.hotbar_height = px.min(eternal_client_core::ui::raised::MAX);
    }
    if let Some(levels) = options.mipmap_levels {
        core.menu.set_mipmap_levels_now(levels);
    }
    if let Some(samples) = options.anisotropy {
        core.menu.anisotropy = samples.max(1);
        eternal_terrain::chunk::atlas::set_anisotropy(u32::from(core.menu.anisotropy));
    }
    // Eternal: the Modrinth browser's API, a local fixture in tests.
    if let Some(api) = &options.modrinth_api {
        eternal_modrinth::fixture::set_api_for_harness(api);
        if api == "fixture" {
            eternal_modrinth::fixture::remove_stale_packs(&core.menu.packs_dir);
            eternal_modrinth::fixture::remove_stale_packs(&core.menu.shader_packs_dir);
        }
    }
    // Eternal: voice chat's fake microphone.
    if let Some(what) = &options.voice {
        eternal_net_client::voice::with(|v| v.apply_harness_option(what))?;
    }
    // Eternal: the Friends screen's made-up lists.
    if let Some(kind) = &options.fake_friends {
        core.menu.set_fake_friends(kind)?;
    }
    if let Some(count) = options.fake_social_players {
        eternal_client_core::ui::social::set_fake_players(count);
    }
    if let Some(status) = options.particles {
        core.menu.particles = status.min(2);
        eternal_game::particle::set_status(core.menu.particles);
    }
    if let Some(on) = options.entity_culling {
        core.menu.entity_culling = on;
    }
    if let Some(mode) = options.dynamic_lights {
        core.menu.dynamic_lights = mode.min(2);
    }
    if let Some(on) = options.dynamic_light_entities {
        core.menu.dynamic_light_entities = on;
    }
    if let Some(on) = options.connected_textures {
        core.menu.connected_textures = on;
    }
    if let Some(mode) = options.better_grass {
        core.menu.better_grass = mode.min(2);
    }
    if let Some(on) = options.connected_glass {
        core.menu.connected_glass = on;
    }
    if let Some(on) = options.emissive_textures {
        core.menu.emissive_textures = on;
    }
    if let Some(on) = options.custom_entity_models {
        core.menu.custom_entity_models = on;
    }
    if let Some(on) = options.random_entity_textures {
        core.menu.random_entity_textures = on;
    }
    if let Some(on) = options.leaf_culling {
        core.menu.leaf_culling = if on {
            eternal_terrain::chunk::leaf_culling::LeafCulling::Depth
        } else {
            eternal_terrain::chunk::leaf_culling::LeafCulling::Off
        };
    }
    if let Some(mode) = options
        .leaf_mode
        .as_deref()
        .and_then(eternal_terrain::chunk::leaf_culling::LeafCulling::from_name)
    {
        core.menu.leaf_culling = mode;
    }
    if let Some(on) = options.fast_leaves {
        core.menu.fast_leaves = on;
    }
    if let Some(on) = options.beam_culling {
        core.menu.beam_culling = on;
    }
    if let Some(on) = options.sign_text_culling {
        core.menu.sign_text_culling = on;
    }
    if let Some(on) = options.frame_culling {
        core.menu.frame_culling = on;
    }
    if let Some(on) = options.weather_culling {
        core.menu.weather_culling = on;
    }
    if let Some(on) = options.async_particles {
        core.menu.async_particles = on;
    }
    // Eternal: not a menu option; for timing runs.
    if let Some(on) = options.block_entity_batching {
        eternal_render::renderer::pipelines::block_entity::set_batching(on);
    }
    if let Some(on) = options.low_health_warning {
        core.menu.low_health_warning = on;
    }
    if let Some(on) = options.always_sprint {
        core.menu.controls.always_sprint = on;
    }
    if let Some(on) = options.vsync {
        core.menu.vsync = if on {
            eternal_rhi::vsync_mode::VsyncMode::On
        } else {
            eternal_rhi::vsync_mode::VsyncMode::Off
        };
    }
    if let Some(mode) = options
        .vsync_mode
        .as_deref()
        .and_then(eternal_rhi::vsync_mode::VsyncMode::from_name)
    {
        core.menu.vsync = mode;
    }
    if let Some(percent) = options.render_scale {
        core.menu.set_render_scale(percent);
    }
    if let Some(on) = options.upscale_sharpening {
        core.menu.upscale_sharpening = on;
    }
    if let Some(fps) = options.max_framerate {
        core.menu.max_framerate =
            fps.clamp(10, eternal_client_core::ui::menu::MAX_FRAMERATE_UNLIMITED);
    }
    // Eternal: FOV.
    if let Some(fov) = options.fov {
        core.menu.fov = fov.clamp(30, 110) as _;
    }
    core.menu.save_options(&core.input.key_bindings);
    Ok(Value::Null)
}

/// The cursor over a creative item-tab cell, where the screen hit-tests it.
fn hover(
    core: &mut AppCore,
    gfx: &crate::app::phases::Gfx,
    game: &crate::app::phases::in_game::GameState,
    target: &protocol::Hover,
) -> Result<Value, String> {
    use eternal_client_core::ui::creative_inventory::{CreativeTab, HoverTarget, slot_center};

    if !game.creative_inventory_open {
        return Err("hover needs the creative inventory open".into());
    }
    let cell = match (target.slot, target.catalog, &target.tab, target.trash) {
        (Some(slot), None, None, false) => HoverTarget::Hotbar(slot),
        (None, Some(cell), None, false) => HoverTarget::Catalog(cell),
        (None, None, Some(id), false) => HoverTarget::Tab(
            CreativeTab::from_id(id).ok_or_else(|| format!("no creative tab {id}"))?,
        ),
        (None, None, None, true) => HoverTarget::Trash,
        _ => return Err("hover takes one of slot, catalog, tab or trash".into()),
    };
    let w = gfx.renderer.screen_width() as f32;
    let h = gfx.renderer.screen_height() as f32;
    let (x, y) = slot_center(
        &game.creative_state,
        cell,
        target.offset,
        w,
        h,
        gui_scale(core, gfx),
    )?;
    core.input.on_cursor_moved(x, y);
    Ok(Value::Null)
}

fn gui_scale(core: &AppCore, gfx: &crate::app::phases::Gfx) -> f32 {
    let w = gfx.renderer.screen_width() as f32;
    let h = gfx.renderer.screen_height() as f32;
    core.menu.gui_scale(w, h)
}

/// Eternal: the address of the first server the client joined, kept for the
/// rest of the run so a script can come back to it after a singleplayer world.
static TEST_SERVER: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Remembers the first joined server's `host:port`.
pub(crate) fn remember_server(address: &str) {
    if let Ok(mut slot) = TEST_SERVER.lock()
        && slot.is_none()
    {
        *slot = Some(address.to_owned());
    }
}

/// `text` with `{server_host}` and `{server_port}` filled in.
fn expand_server(text: &str) -> String {
    let address = TEST_SERVER.lock().ok().and_then(|s| s.clone());
    match address.as_deref().and_then(|a| a.rsplit_once(':')) {
        Some((host, port)) => text
            .replace("{server_host}", host)
            .replace("{server_port}", port),
        None => text.to_owned(),
    }
}
