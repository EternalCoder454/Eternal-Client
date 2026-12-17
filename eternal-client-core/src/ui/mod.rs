// Eternal: small UI animations.
pub mod anim;
pub mod anvil;
pub mod book_extras; // Eternal: book undo and search
pub mod book_files; // Eternal: book export, import and page splitting
pub mod book_format; // Eternal: § formatting codes in book pages
pub mod book_spread; // Eternal: the two-page spread and its toolbar
pub mod book_tooltip; // Eternal: lectern and chiseled bookshelf tooltip
pub mod boss_bar;
pub mod brewing_stand;
pub mod camera_overlays; // Eternal: powder snow and spyglass overlays
pub mod chat;
#[cfg(feature = "test-harness")]
pub mod harness_buttons; // Eternal: from `harness/buttons.rs` (2026-12-15)
// Eternal: chat stacking, timestamps, faces, copy, search and history.
pub mod chat_extras;
// Eternal: chat mention highlight and ping.
pub mod chat_mention;
// Eternal: tooltip extras, container search, sorting and hotbar locks.
pub mod chest;
pub mod common;
pub mod confirm_screen;
pub mod container;
pub mod crafter;
pub mod crafting_table;
pub mod creative_inventory;
pub mod creative_tab_data;
pub mod credits_roll;
pub mod death;
pub mod debug_entries;
pub mod effects_in_inventory;
pub mod enchantment;
pub mod item_extras;
pub mod mouse_tweaks;
pub mod sort_plan; // Eternal: fewest-click inventory sort
// Eternal: the F3 screen as cards.
pub mod eternal_debug;
pub use eternal_text::font; // Eternal: in eternal-text (2026-12-15)
pub mod friends;
pub mod furnace;
pub mod game_mode_switcher;
pub mod hud;
pub mod inventory;
pub mod menu;
pub mod merchant;
pub use eternal_render::renderer::object_glyph; // Eternal: in the renderer (2026-12-15)
pub mod pack_prompt;
pub mod pause;
pub mod raised; // Eternal: Hotbar Height

// Eternal: the Advancements and Statistics screens.
pub mod player_tab;
pub mod progress;
pub mod recipe_book;
pub mod server_dialog;
pub mod server_list;
pub mod server_pins;
pub mod server_presets; // Eternal: per-server settings // Eternal: pinned servers and the list filter
// Eternal: shift-drag across slots.
pub mod mount; // Eternal: horse, donkey, llama, camel and nautilus inventories
pub mod shift_sweep;
pub mod smithing;
pub mod social; // Eternal: the Social Interactions screen
pub mod spectator_menu;
pub mod workstation; // Eternal: grindstone, loom, cartography table and beacon
// Eternal: the Statistics screen's layout.
pub mod stats_layout;
pub mod stonecutter;
pub mod subtitles;
// Eternal: chat lines for the log, with their colours.
pub mod chat_log;
pub mod shulker; // Eternal: shulker box contents in the tooltip
pub use eternal_text::text; // Eternal: in eternal-text (2026-12-15)
pub mod text_edit;
pub mod title;
pub mod toast;
pub use eternal_render::renderer::tooltip_scroll; // Eternal: in the renderer (2026-12-15)
pub mod touch_controls;
pub mod win_screen;
pub mod world_list;

pub mod book;
pub mod bundle;
pub mod code_of_conduct;
pub mod sign_edit;
