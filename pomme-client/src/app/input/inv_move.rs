//! Eternal: InvMove, after the InvMove mod. While an inventory or container
//! screen is open, the movement keys keep moving the player: forward, back,
//! left, right, jump and sprint, and sneak when Sneak in Inventories is on.
//! The cursor stays the screen's, so mouse look stays off.
//!
//! A screen normally ticks the player with a neutral input (no keys held).
//! [`input_for_screen`] builds the input such a tick uses instead: one that
//! knows only the movement keys, so attacking, using, dropping and the
//! hotbar keys stay the screen's. Held keys are read from the live key
//! state, which screens never clear, so a key held as the screen opens keeps
//! walking, letting go of it in the screen stops, and one still held as the
//! screen closes walks on.
//!
//! It never moves the player while a text field has focus (chat, commands,
//! signs, the anvil's name, creative and recipe book search), on the pause
//! menu, options, death or credits screens, a server dialog, the F3+F4
//! switcher, or while a key bind is being set. On Hypixel it works only with
//! Move on Hypixel on, since anticheats commonly flag moving while clicking
//! in an inventory.

use winit::keyboard::KeyCode;

use super::{Action, ControlOptions, HOTBAR_SLOTS, InputKey, InputState, KeyBindings};
use crate::app::phases::in_game::{ContainerScreen, GameState};

/// The screen on top of the world, as InvMove sorts them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// No screen: the world has the input.
    None,
    /// The survival inventory.
    Inventory,
    /// The creative inventory.
    Creative,
    /// A server-opened container: a chest, furnace, crafting table, anvil,
    /// villager trades and the like.
    Container(ContainerScreen),
    /// The sign editor, which is all text field.
    Sign,
    /// Chat or the command line.
    Chat,
    /// A server dialog, resource pack prompt or link confirmation.
    Dialog,
    /// The pause menu, and the Advancements, Statistics and Benchmark
    /// screens over it.
    Pause,
    /// The options screens opened from the game.
    Options,
    /// The death screen or the credits after the End.
    DeathOrCredits,
    /// The F3+F4 game mode switcher.
    GameModeSwitcher,
    /// A benchmark's result.
    Benchmark,
}

impl Screen {
    /// The top screen in `game`, the one taking input.
    pub fn of(game: &GameState) -> Self {
        if game.dialog_open() {
            Self::Dialog
        } else if game.full_screen_open() || game.dead {
            Self::DeathOrCredits
        } else if game.options_from_game {
            Self::Options
        } else if game.paused {
            Self::Pause
        } else if game.benchmark_result.is_some() || game.chunk_load_result.is_some() {
            Self::Benchmark
        } else if game.chat.is_open() {
            Self::Chat
        } else if game.game_mode_switcher.is_some() {
            Self::GameModeSwitcher
        } else if game.sign_editor.is_some() || game.book_screen.is_some() {
            // Eternal: a book screen is a text screen like the sign editor.
            Self::Sign
        } else if game.creative_inventory_open {
            Self::Creative
        } else if let Some(container) = &game.open_container {
            Self::Container(container.screen)
        } else if game.inventory_open {
            Self::Inventory
        } else {
            Self::None
        }
    }

    /// Whether InvMove lets the player walk with this screen up: the
    /// inventories and every container screen.
    pub fn allows_movement(self) -> bool {
        matches!(self, Self::Inventory | Self::Creative | Self::Container(_))
    }
}

/// What InvMove looks at to decide whether the player may move.
#[derive(Clone, Copy)]
pub struct Situation {
    pub screen: Screen,
    /// A text field has focus: typing goes to it, not to the player.
    pub text_focus: bool,
    /// A key bind is being set.
    pub binding_capture: bool,
    /// The server is Hypixel (see [`is_hypixel`]).
    pub on_hypixel: bool,
}

/// Whether the movement keys move the player in `situation`.
pub fn allows_movement(options: &ControlOptions, situation: Situation) -> bool {
    options.inv_move
        && situation.screen.allows_movement()
        && !situation.text_focus
        && !situation.binding_capture
        && (!situation.on_hypixel || options.inv_move_hypixel)
}

/// Whether `address` (as typed, with or without a port) is hypixel.net or
/// one of its subdomains, such as mc.hypixel.net.
pub fn is_hypixel(address: &str) -> bool {
    let host = normalized_host(address);
    host == "hypixel.net" || host.ends_with(".hypixel.net")
}

/// Eternal: strip port / trailing dot and lowercase a server address host.
fn normalized_host(address: &str) -> String {
    let address = address.trim();
    // A port, unless the colon is an IPv6 address's.
    let host = match address.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.bytes().all(|b| b.is_ascii_digit()) => {
            host
        }
        _ => address,
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// Eternal: competitive / minigame server networks where fast block-placement
/// tweaks (Insta-Place) are always disabled with no override.
const MINIGAME_HOSTS: &[&str] = &[
    "hypixel.net",
    "mccisland.net",
    "cubecraft.net",
    "gommehd.net",
    "minemen.club",
    "hoplite.gg",
    "tubnet.gg",
    "pika-network.net",
    "pikanetwork.net",
    "jartexnetwork.com",
    "jartex.fun",
    "mineplex.com",
    "lunar.gg",
    "pvplegacy.net",
    "bedwarspractice.club",
    "antiac.net",
    "blocksmc.com",
    "cytooxien.de",
    "pvpland.net",
    "coldpvp.com",
    "stray.gg",
    "mcpvp.club",
    "mineberry.org",
    "herobrine.org",
    "universocraft.com",
];

/// Eternal: whether `address` belongs to Hypixel or another known competitive /
/// minigame network where Insta-Place must stay disabled.
pub fn is_minigame_server(address: &str) -> bool {
    let host = normalized_host(address);
    MINIGAME_HOSTS
        .iter()
        .any(|&domain| host == domain || host.ends_with(&format!(".{domain}")))
}

/// The keys InvMove keeps working.
fn movement_actions(sneak: bool) -> impl Iterator<Item = Action> {
    [
        Action::Forward,
        Action::Backward,
        Action::StrafeLeft,
        Action::StrafeRight,
        Action::Jump,
        Action::Sprint,
    ]
    .into_iter()
    .chain(sneak.then_some(Action::Sneak))
}

/// The keys a container screen uses itself: closing it, throwing and
/// swapping the hovered item, and the hotbar keys that swap with a slot.
fn screen_actions() -> impl Iterator<Item = Action> {
    [
        Action::ToggleInventory,
        Action::Close,
        Action::DropItem,
        Action::SwapOffhand,
        Action::PickBlock,
        Action::OpenChat,
        Action::OpenCommands,
    ]
    .into_iter()
    .chain(HOTBAR_SLOTS)
}

/// Whether `code` moves the player in a screen: it is bound to one of the
/// movement keys InvMove keeps, and not to a key the screen uses.
pub fn moves_in_screen(bindings: &KeyBindings, code: KeyCode, sneak: bool) -> bool {
    let key = InputKey::Keyboard(code);
    movement_actions(sneak).any(|action| bindings.matches(action, &key))
        && !screen_actions().any(|action| bindings.matches(action, &key))
}

/// The input a tick in a screen uses when InvMove allows it: `source`'s held
/// movement keys and nothing else. Only keyboard keys count; the mouse
/// buttons belong to the screen. Toggled sneak and sprint stay as they were
/// when the screen opened (a screen takes the presses that would toggle
/// them), and Always Sprint and Auto Walk carry on.
pub fn movement_input(source: &InputState) -> InputState {
    let sneak = source.controls.inv_move_sneak;
    let mut input = InputState::released();
    input.set_selected_slot(source.selected_slot());
    input.controls = source.controls;
    input.auto_walk = source.auto_walk;

    // The movement keys alone are bound, so nothing else reads as held.
    let mut bindings = KeyBindings::default();
    for &action in Action::ALL.iter() {
        bindings.set(action, Vec::new());
    }
    for action in movement_actions(sneak) {
        let keys = source
            .key_bindings
            .inputs_for_action(action)
            .filter(|key| match key {
                InputKey::Keyboard(code) => moves_in_screen(&source.key_bindings, *code, sneak),
                _ => false,
            })
            .copied()
            .collect();
        bindings.set(action, keys);
        if source.controls.toggles(action) && source.toggle_keys.on_through_screen(action) {
            input.toggle_keys.press(action);
        }
    }
    input.pressed = source
        .pressed
        .iter()
        .copied()
        .filter(|&code| moves_in_screen(&source.key_bindings, code, sneak))
        .collect();
    input.key_bindings = bindings;
    input
}

/// The input for a tick with a screen open, when InvMove lets the player
/// move with it up; `None` leaves the tick its neutral input.
pub fn input_for_screen(source: &InputState, game: &GameState) -> Option<InputState> {
    let situation = Situation {
        screen: Screen::of(game),
        text_focus: source.text_capture || game.wants_text_input() || game.chat.is_open(),
        binding_capture: source.binding_capture_active(),
        on_hypixel: !game.singleplayer
            && is_hypixel(&eternal_net_client::net::connection::last_server()),
    };
    let frozen = game.chunk_load_bench.is_some();
    (!frozen && allows_movement(&source.controls, situation)).then(|| movement_input(source))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_screen(screen: Screen) -> Situation {
        Situation {
            screen,
            text_focus: false,
            binding_capture: false,
            on_hypixel: false,
        }
    }

    #[test]
    fn inventories_and_containers_allow_movement() {
        let options = ControlOptions::default();
        for screen in [
            Screen::Inventory,
            Screen::Creative,
            Screen::Container(ContainerScreen::Chest { rows: 3 }),
            Screen::Container(ContainerScreen::CraftingTable),
            Screen::Container(ContainerScreen::Anvil),
            Screen::Container(ContainerScreen::Merchant),
            Screen::Container(ContainerScreen::Furnace(
                eternal_client_core::ui::furnace::FurnaceVariant::Furnace,
            )),
        ] {
            assert!(allows_movement(&options, in_screen(screen)));
        }
    }

    #[test]
    fn other_screens_never_move_the_player() {
        let options = ControlOptions::default();
        for screen in [
            Screen::None,
            Screen::Sign,
            Screen::Chat,
            Screen::Dialog,
            Screen::Pause,
            Screen::Options,
            Screen::DeathOrCredits,
            Screen::GameModeSwitcher,
            Screen::Benchmark,
        ] {
            assert!(!allows_movement(&options, in_screen(screen)));
        }
    }

    #[test]
    fn a_focused_text_field_or_bind_capture_stops_it() {
        let options = ControlOptions::default();
        let mut situation = in_screen(Screen::Container(ContainerScreen::Anvil));
        situation.text_focus = true;
        assert!(!allows_movement(&options, situation));
        let mut situation = in_screen(Screen::Inventory);
        situation.binding_capture = true;
        assert!(!allows_movement(&options, situation));
    }

    #[test]
    fn the_option_turns_it_off() {
        let options = ControlOptions {
            inv_move: false,
            ..ControlOptions::default()
        };
        assert!(!allows_movement(&options, in_screen(Screen::Inventory)));
    }

    #[test]
    fn hypixel_needs_its_own_option() {
        let mut situation = in_screen(Screen::Inventory);
        situation.on_hypixel = true;
        assert!(!allows_movement(&ControlOptions::default(), situation));
        let options = ControlOptions {
            inv_move_hypixel: true,
            ..ControlOptions::default()
        };
        assert!(allows_movement(&options, situation));
        // Move on Hypixel alone doesn't turn InvMove on.
        let options = ControlOptions {
            inv_move: false,
            inv_move_hypixel: true,
            ..ControlOptions::default()
        };
        assert!(!allows_movement(&options, situation));
    }

    #[test]
    fn the_defaults_match_the_mod() {
        let options = ControlOptions::default();
        assert!(options.inv_move);
        assert!(!options.inv_move_sneak);
        assert!(!options.inv_move_hypixel);
        // Options saved before InvMove get the defaults.
        let saved: ControlOptions = serde_json::from_str(r#"{"auto_jump": true}"#).unwrap();
        assert!(saved.inv_move && !saved.inv_move_sneak && !saved.inv_move_hypixel);
    }

    #[test]
    fn hypixel_and_its_subdomains_are_recognised() {
        for address in [
            "hypixel.net",
            "mc.hypixel.net",
            "MC.Hypixel.NET",
            "mc.hypixel.net:25565",
            "hypixel.net.",
            " play.hypixel.net ",
        ] {
            assert!(is_hypixel(address), "{address}");
        }
        for address in [
            "",
            "localhost",
            "127.0.0.1:25565",
            "nothypixel.net",
            "hypixel.net.example.com",
            "hypixel.network",
            "[::1]:25565",
        ] {
            assert!(!is_hypixel(address), "{address}");
        }
    }

    #[test]
    fn only_bound_movement_keys_count() {
        let bindings = KeyBindings::default();
        for code in [KeyCode::KeyW, KeyCode::KeyA, KeyCode::KeyS, KeyCode::KeyD] {
            assert!(moves_in_screen(&bindings, code, false));
        }
        assert!(moves_in_screen(&bindings, KeyCode::Space, false));
        assert!(moves_in_screen(&bindings, KeyCode::ControlLeft, false));
        // Sneak only with its option.
        assert!(!moves_in_screen(&bindings, KeyCode::ShiftLeft, false));
        assert!(moves_in_screen(&bindings, KeyCode::ShiftLeft, true));
        // The keys the screen uses: hotbar swaps, throwing, closing.
        for code in [KeyCode::Digit1, KeyCode::KeyQ, KeyCode::KeyE, KeyCode::KeyF] {
            assert!(!moves_in_screen(&bindings, code, true));
        }
    }

    #[test]
    fn a_movement_key_the_screen_also_uses_does_not_move() {
        let mut bindings = KeyBindings::default();
        bindings.set(Action::Forward, vec![InputKey::Keyboard(KeyCode::Digit1)]);
        assert!(!moves_in_screen(&bindings, KeyCode::Digit1, false));
    }

    fn held(keys: &[KeyCode]) -> InputState {
        let mut input = InputState::released();
        for &key in keys {
            input.set_key_pressed_for_test(key, true);
        }
        input
    }

    #[test]
    fn the_movement_input_holds_only_movement_keys() {
        let source = held(&[
            KeyCode::KeyW,
            KeyCode::Space,
            KeyCode::KeyQ,
            KeyCode::ShiftLeft,
        ]);
        let input = movement_input(&source);
        assert!(input.action_held(Action::Forward));
        assert!(input.performing_action(Action::Jump));
        assert!(!input.action_held(Action::DropItem));
        assert!(!input.performing_action(Action::Sneak));
        assert!(!input.is_cursor_captured());
    }

    #[test]
    fn sneak_in_inventories_keeps_sneak() {
        let mut source = held(&[KeyCode::ShiftLeft]);
        source.controls.inv_move_sneak = true;
        assert!(movement_input(&source).performing_action(Action::Sneak));
    }

    #[test]
    fn mouse_bound_actions_stay_with_the_screen() {
        let mut source = held(&[KeyCode::KeyW]);
        source.key_bindings.set(
            Action::Jump,
            vec![InputKey::Mouse(winit::event::MouseButton::Left)],
        );
        source
            .mouse_keys_down
            .insert(winit::event::MouseButton::Left);
        let input = movement_input(&source);
        assert!(!input.performing_action(Action::Jump));
        assert!(!input.performing_action(Action::Destroy));
    }

    #[test]
    fn held_keys_carry_over_the_screen() {
        // W held as the screen opens keeps walking in it.
        let mut source = held(&[KeyCode::KeyW]);
        source.set_menu_capture(true);
        source.set_screen_open(true);
        assert!(movement_input(&source).action_held(Action::Forward));
        // Letting go in the screen stops.
        source.set_key_pressed_for_test(KeyCode::KeyW, false);
        assert!(!movement_input(&source).action_held(Action::Forward));
        // Held again and still held as the screen closes, the world has it.
        source.set_key_pressed_for_test(KeyCode::KeyW, true);
        source.set_menu_capture(false);
        source.set_screen_open(false);
        assert!(source.action_held(Action::Forward));
    }

    #[test]
    fn toggled_sprint_carries_through_the_screen() {
        let mut source = held(&[]);
        source.controls.toggle_sprint = true;
        source.controls.toggle_crouch = true;
        source.toggle_keys.press(Action::Sprint);
        source.toggle_keys.press(Action::Sneak);
        source.set_menu_capture(true);
        source.set_screen_open(true);
        let input = movement_input(&source);
        assert!(input.performing_action(Action::Sprint));
        // Toggled sneak only with Sneak in Inventories.
        assert!(!input.performing_action(Action::Sneak));
        source.controls.inv_move_sneak = true;
        assert!(movement_input(&source).performing_action(Action::Sneak));
    }

    #[test]
    fn always_sprint_and_auto_walk_carry_on() {
        let mut source = held(&[]);
        source.controls.always_sprint = true;
        source.auto_walk = true;
        source.set_menu_capture(true);
        let input = movement_input(&source);
        assert!(input.action_held(Action::Forward));
        assert!(input.performing_action(Action::Sprint));
    }

    #[test]
    fn minigame_server_matches_hypixel_and_networks() {
        assert!(is_minigame_server("mc.hypixel.net"));
        assert!(is_minigame_server("HYPIXEL.NET:25565"));
        assert!(is_minigame_server("play.mccisland.net."));
        assert!(is_minigame_server("play.cubecraft.net:25565"));
        assert!(is_minigame_server("hoplite.gg"));
        assert!(!is_minigame_server("play.my-smp.example"));
        assert!(!is_minigame_server("not-hypixel.net"));
        assert!(!is_minigame_server("127.0.0.1:25565"));
    }
}
