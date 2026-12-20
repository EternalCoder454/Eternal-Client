//! Eternal: on/off settings, each declared once here: the label its row
//! starts with, the line under the row, its performance impact, the field it
//! flips and what else a change needs. Settings draws the row from the entry
//! ([`MainMenu::toggle_row`]) and a click on it flips the field
//! ([`MainMenu::apply_toggle`]), so a new on/off setting is one entry here and
//! one `toggle_row` where its row goes.

use super::video_settings::Opt;
use super::*;

pub(crate) struct Toggle {
    /// The start of the row's label; ` ON`/` OFF` (or `Hold`/`Toggle`)
    /// follows it.
    pub label: &'static str,
    /// The line Settings shows under the row; search matches it too.
    pub description: &'static str,
    /// The performance impact Video settings show, if any.
    pub impact: Option<&'static str>,
    pub get: fn(&MainMenu) -> bool,
    pub field: fn(&mut MainMenu) -> &mut bool,
    /// How the value reads: `on_off` or `hold_or_toggle`.
    pub shown: fn(bool) -> &'static str,
    /// Saves at once (`true`) or at the next settings save (`false`).
    pub save_now: bool,
    /// What else a change needs, after the flip.
    pub changed: fn(&mut MainMenu),
}

macro_rules! toggle {
    ($name:ident, $label:expr, $($field:ident).+, $desc:expr, $impact:expr, $shown:expr,
     $save_now:expr, $changed:expr) => {
        pub(crate) const $name: Toggle = Toggle {
            label: $label,
            description: $desc,
            impact: $impact,
            get: |m| m.$($field).+,
            field: |m| &mut m.$($field).+,
            shown: $shown,
            save_now: $save_now,
            changed: $changed,
        };
    };
}

toggle!(
    VIEW_BOBBING,
    "View Bobbing:",
    view_bobbing,
    "Sways the view as you walk.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    PER_SERVER_SETTINGS,
    "Per-Server Settings:",
    per_server_settings,
    "Each server remembers the shader pack, render distance and distant \
     terrain you changed while on it, and leaving puts your usual ones back.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    SHOW_AUTOSAVE_INDICATOR,
    "Show Autosave Indicator:",
    show_autosave_indicator,
    "Shows a small notice while singleplayer saves the world.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    UPSCALE_SHARPENING,
    super::UPSCALE_SHARPENING,
    upscale_sharpening,
    "Sharpens the world after it is scaled to the window, with AMD \
     FidelityFX Contrast Adaptive Sharpening. Does nothing at 100%.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    SHOW_SUBTITLES,
    "Show Subtitles:",
    show_subtitles,
    "Shows captions for the sounds around you and where they come from.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    FORCE_UNICODE_FONT,
    super::FORCE_UNICODE_FONT,
    force_unicode_font,
    "Draws all text in the smoother Unicode font instead of the blocky \
     default one.",
    None,
    on_off,
    true,
    |m| {
        m.reload_fonts = true;
    }
);
toggle!(
    JAPANESE_GLYPH_VARIANTS,
    super::JAPANESE_GLYPH_VARIANTS,
    japanese_glyph_variants,
    "Uses Japanese variants of CJK characters in the default font.",
    None,
    on_off,
    true,
    |m| {
        m.reload_fonts = true;
    }
);
toggle!(
    INVERT_MOUSE_X,
    super::INVERT_MOUSE_X,
    invert_mouse_x,
    "Turns the view the other way when the mouse moves sideways.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    INVERT_MOUSE_Y,
    super::INVERT_MOUSE_Y,
    invert_mouse_y,
    "Looks down when the mouse moves up, and up when it moves down.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    LOW_HEALTH_WARNING,
    "Low Health Warning:",
    low_health_warning,
    "Pulses a subtle red edge around the screen when your health is below 20%.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    VIGNETTE,
    "Vignette:",
    vignette,
    "Darkens the corners of the screen, as vanilla does.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    GENERATE_DISTANT_TERRAIN,
    super::GENERATE_DISTANT,
    generate_distant_terrain,
    "In singleplayer, generates the land past what you've explored from the \
     world's seed, so Distant Terrain shows it before you go there. \
     Experimental: it runs the world generator ahead of you, which costs CPU \
     time and disk space.",
    Some("Medium"),
    on_off,
    true,
    |_| {}
);
toggle!(
    ENTITY_CULLING,
    super::ENTITY_CULLING,
    entity_culling,
    "Skips drawing mobs and players hidden behind solid blocks.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    ASYNC_PARTICLES,
    super::ASYNC_PARTICLES,
    async_particles,
    "Moves particle physics and building to other CPU cores, so big \
     bursts of smoke and flames cost the main thread much less.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    BEAM_CULLING,
    super::BEAM_CULLING,
    beam_culling,
    "Skips the parts of a beam that are off screen or behind terrain.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    SIGN_TEXT_CULLING,
    super::SIGN_TEXT_CULLING,
    sign_text_culling,
    "Skips sign text on the side facing away from you.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    FRAME_CULLING,
    super::FRAME_CULLING,
    frame_culling,
    "Skips item frame and painting faces and contents you can't see.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    WEATHER_CULLING,
    super::WEATHER_CULLING,
    weather_culling,
    "Skips rain and snow hidden behind terrain.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    CONNECTED_TEXTURES,
    super::CONNECTED_TEXTURES,
    connected_textures,
    "Joins blocks' textures across neighbours where a resource \
     pack gives connected textures (OptiFine's format).",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    CUSTOM_ANIMATIONS,
    super::CUSTOM_ANIMATIONS,
    custom_animations,
    "Plays the animations a resource pack gives its textures \
     (OptiFine's custom animations). Changing it reloads \
     resources.",
    Some("Low"),
    on_off,
    true,
    |m| {
        eternal_terrain::custom_anim::set_enabled(m.custom_animations);
        // The textures go back to their first frame.
        m.reload_assets = true;
    }
);
toggle!(
    CONNECTED_GLASS,
    super::CONNECTED_GLASS,
    connected_glass,
    "Glass, stained glass and glass panes join up: the frame only \
     runs around the outside of a connected area.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    EMISSIVE_TEXTURES,
    super::EMISSIVE_TEXTURES,
    emissive_textures,
    "Resource packs' emissive textures (OptiFine's emissive.properties) \
     glow at full brightness, as ore does in the dark.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    CUSTOM_ENTITY_MODELS,
    super::CUSTOM_ENTITY_MODELS,
    custom_entity_models,
    "Draws mobs with the models a resource pack gives them \
     (OptiFine's custom entity models).",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    RANDOM_ENTITY_TEXTURES,
    super::RANDOM_ENTITY_TEXTURES,
    random_entity_textures,
    "Mobs wear the textures a resource pack varies by mob, name, \
     biome and more, with glowing (emissive) parts.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    CUSTOM_ITEM_TEXTURES,
    super::CUSTOM_ITEM_TEXTURES,
    custom_item_textures,
    "Items, armor and elytra wear the textures and models a resource \
     pack gives them by name, damage, enchantment and more \
     (OptiFine's custom item textures).",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    ENTITY_SHADOWS,
    "Entity Shadows:",
    entity_shadows,
    "Draws the round shadows under mobs, players and items.",
    Some("Low"),
    on_off,
    true,
    |_| {}
);
toggle!(
    SHOW_CURRENT_SERVER,
    "Show Current Server:",
    show_current_server,
    "",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    COLORS,
    super::CHAT_COLORS,
    chat_options.colors,
    "Shows the colours and formatting in messages.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    LINKS,
    super::CHAT_LINKS,
    chat_options.links,
    "Makes web links in messages clickable.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    LINKS_PROMPT,
    super::CHAT_LINKS_PROMPT,
    chat_options.links_prompt,
    "Asks before a clicked link opens in the browser.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    AUTO_SUGGESTIONS,
    super::AUTO_SUGGESTIONS,
    chat_options.auto_suggestions,
    "Suggests commands and their arguments as you type them.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    ONLY_SECURE,
    super::ONLY_SHOW_SECURE_CHAT,
    chat_options.only_secure,
    "Only display messages from other players that can be verified to have \
     been sent by that player, and have not been modified.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    SAVE_DRAFTS,
    super::SAVE_CHAT_DRAFTS,
    chat_options.save_drafts,
    "Unsent messages will be saved and can be sent the next time chat is \
     opened.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    SMOOTH_LIGHTING,
    super::SMOOTH_LIGHTING,
    smooth_lighting,
    "Shades corners and edges where blocks meet, as light would \
     gather there.",
    Some("Low"),
    on_off,
    false,
    |_| {}
);
toggle!(
    FAST_LEAVES,
    super::LEAVES,
    fast_leaves,
    "",
    None,
    on_off,
    false,
    |_| {}
);
toggle!(
    SKIN_CAPE,
    "Cape:",
    skin_cape,
    "",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    SKIN_JACKET,
    "Jacket:",
    skin_jacket,
    "",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    SKIN_LEFT_SLEEVE,
    "Left Sleeve:",
    skin_left_sleeve,
    "",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    SKIN_RIGHT_SLEEVE,
    "Right Sleeve:",
    skin_right_sleeve,
    "",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    SKIN_LEFT_PANTS,
    "Left Pants Leg:",
    skin_left_pants,
    "",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    SKIN_RIGHT_PANTS,
    "Right Pants Leg:",
    skin_right_pants,
    "",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(SKIN_HAT, "Hat:", skin_hat, "", None, on_off, true, |_| {});
toggle!(
    TOGGLE_CROUCH,
    super::SNEAK,
    controls.toggle_crouch,
    "Hold: sneak while the key is held. Toggle: each press starts or stops \
     sneaking.",
    None,
    hold_or_toggle,
    true,
    |_| {}
);
toggle!(
    TOGGLE_SPRINT,
    super::SPRINT,
    controls.toggle_sprint,
    "Hold: sprint while the key is held. Toggle: each press starts or stops \
     sprinting.",
    None,
    hold_or_toggle,
    true,
    |_| {}
);
toggle!(
    TOGGLE_ATTACK,
    super::ATTACK,
    controls.toggle_attack,
    "Hold: attack and mine while the key is held. Toggle: each press starts \
     or stops.",
    None,
    hold_or_toggle,
    true,
    |_| {}
);
toggle!(
    TOGGLE_USE,
    super::USE,
    controls.toggle_use,
    "Hold: use items and place blocks while the key is held. Toggle: each \
     press starts or stops.",
    None,
    hold_or_toggle,
    true,
    |_| {}
);
toggle!(
    AUTO_JUMP,
    super::AUTO_JUMP,
    controls.auto_jump,
    "Jumps up single blocks in your way as you walk into them.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    OPERATOR_ITEMS_TAB,
    super::OPERATOR_ITEMS_TAB,
    controls.operator_items_tab,
    "Shows the Operator Utilities tab in the creative inventory, for players \
     with the permission to use its items.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    INSTA_PLACE,
    super::INSTA_PLACE,
    controls.insta_place,
    "Removes the 4-tick cooldown when holding Use to place blocks. Always \
     disabled on Hypixel and minigame servers.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    ALWAYS_SPRINT,
    super::ALWAYS_SPRINT,
    controls.always_sprint,
    "Sprints whenever you walk forward, as if the sprint key were held.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    INV_MOVE,
    super::INV_MOVE,
    controls.inv_move,
    "Keeps the movement keys working while an inventory or container is \
     open: walk, strafe, jump and sprint. Typing in a text field, chat and \
     menus still stop you, and the mouse stays with the screen.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    INV_MOVE_SNEAK,
    super::INV_MOVE_SNEAK,
    controls.inv_move_sneak,
    "Lets the sneak key sneak in inventories too. Off by default, since \
     shift-clicking items would also sneak.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    INV_MOVE_HYPIXEL,
    super::INV_MOVE_HYPIXEL,
    controls.inv_move_hypixel,
    "Lets you move in inventories on Hypixel (hypixel.net). Anticheats \
     commonly flag moving while clicking in an inventory, so it is off \
     there by default. Turn it on at your own risk.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    MT_RMB_DRAG,
    super::MT_RMB,
    controls.mt_rmb_drag,
    "Drag with the right button while carrying an item to put one into each \
     slot you pass over, once per slot, including slots already holding it.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    MT_LMB_DRAG,
    super::MT_LMB,
    controls.mt_lmb_drag,
    "Drag with the left button while carrying an item to pick up the matching \
     stacks you pass over, when they fit. Replaces vanilla's left-drag spread.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    MT_SHIFT_DRAG,
    super::MT_SHIFT,
    controls.mt_shift_drag,
    "Hold Shift and drag across slots to shift-click each one.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    MT_WHEEL,
    super::MT_WHEEL,
    controls.mt_wheel,
    "Scroll over a stack to move one item between a chest and your \
     inventory (or your main rows and hotbar). Needs an empty cursor.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    MT_LAST_FIRST,
    super::MT_SEARCH,
    controls.mt_last_first,
    "Which end of the other inventory the wheel looks at first.",
    None,
    |v| if v { "Last to First" } else { "First to Last" },
    true,
    |_| {}
);
toggle!(
    MT_ALT_DROP,
    super::MT_ALT,
    controls.mt_alt_drop,
    "More Mouse Tweaks: Alt + left-click drops a stack, and dragging with Alt \
     held drops each stack you pass over.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    MT_HYPIXEL,
    super::MT_HYPIXEL,
    controls.mt_hypixel,
    "The tweaks work on Hypixel too. Off by default: Hypixel does not list \
     Mouse Tweaks as allowed, and it sends several clicks for one mouse \
     action. Turn it on at your own risk.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    BOOK_TOOLTIP,
    super::BOOK_TOOLTIP,
    controls.book_tooltip,
    "Shows the book's title and author near the crosshair when you look at \
     a lectern's book or a slot of a chiseled bookshelf. A lectern's book is \
     known once you have opened it.",
    None,
    on_off,
    true,
    |_| {}
);
toggle!(
    STACK_REPEATS,
    super::STACK_REPEATS,
    chat_options.stack_repeats,
    "A message sent again in a row shows once, with a count beside it.",
    None,
    on_off,
    false,
    |_| {}
);
toggle!(
    TIMESTAMPS,
    super::TIMESTAMPS,
    chat_options.timestamps,
    "Shows the time each message came in beside it.",
    None,
    on_off,
    false,
    |_| {}
);
toggle!(
    HEADS,
    super::CHAT_HEADS,
    chat_options.heads,
    "Shows the sender's face beside their messages.",
    None,
    on_off,
    false,
    |_| {}
);
toggle!(
    MENTION_HIGHLIGHT,
    super::MENTION_HIGHLIGHT,
    chat_options.mention_highlight,
    "Tints the background of a message that names you.",
    None,
    on_off,
    false,
    |_| {}
);
toggle!(
    MENTION_SOUND,
    super::MENTION_SOUND,
    chat_options.mention_sound,
    "Plays a quiet ping when a message names you.",
    None,
    on_off,
    false,
    |_| {}
);

/// Every toggle, for clicks and search.
pub(crate) const ALL: &[&Toggle] = &[
    &VIEW_BOBBING,
    &SHOW_AUTOSAVE_INDICATOR,
    &PER_SERVER_SETTINGS,
    &UPSCALE_SHARPENING,
    &SHOW_SUBTITLES,
    &FORCE_UNICODE_FONT,
    &JAPANESE_GLYPH_VARIANTS,
    &INVERT_MOUSE_X,
    &INVERT_MOUSE_Y,
    &LOW_HEALTH_WARNING,
    &VIGNETTE,
    &GENERATE_DISTANT_TERRAIN,
    &ENTITY_CULLING,
    &ASYNC_PARTICLES,
    &BEAM_CULLING,
    &SIGN_TEXT_CULLING,
    &FRAME_CULLING,
    &WEATHER_CULLING,
    &CONNECTED_TEXTURES,
    &CUSTOM_ANIMATIONS,
    &CONNECTED_GLASS,
    &EMISSIVE_TEXTURES,
    &CUSTOM_ENTITY_MODELS,
    &RANDOM_ENTITY_TEXTURES,
    &CUSTOM_ITEM_TEXTURES,
    &ENTITY_SHADOWS,
    &SHOW_CURRENT_SERVER,
    &COLORS,
    &LINKS,
    &LINKS_PROMPT,
    &AUTO_SUGGESTIONS,
    &ONLY_SECURE,
    &SAVE_DRAFTS,
    &SMOOTH_LIGHTING,
    &FAST_LEAVES,
    &SKIN_CAPE,
    &SKIN_JACKET,
    &SKIN_LEFT_SLEEVE,
    &SKIN_RIGHT_SLEEVE,
    &SKIN_LEFT_PANTS,
    &SKIN_RIGHT_PANTS,
    &SKIN_HAT,
    &TOGGLE_CROUCH,
    &TOGGLE_SPRINT,
    &TOGGLE_ATTACK,
    &TOGGLE_USE,
    &AUTO_JUMP,
    &OPERATOR_ITEMS_TAB,
    &INSTA_PLACE,
    &ALWAYS_SPRINT,
    &INV_MOVE,
    &INV_MOVE_SNEAK,
    &INV_MOVE_HYPIXEL,
    &MT_RMB_DRAG,
    &MT_LMB_DRAG,
    &MT_SHIFT_DRAG,
    &MT_WHEEL,
    &MT_LAST_FIRST,
    &MT_ALT_DROP,
    &MT_HYPIXEL,
    &BOOK_TOOLTIP,
    &STACK_REPEATS,
    &TIMESTAMPS,
    &HEADS,
    &MENTION_HIGHLIGHT,
    &MENTION_SOUND,
];

impl MainMenu {
    /// The Settings row for `toggle`.
    pub(crate) fn toggle_row(&self, toggle: &Toggle) -> Opt {
        let label = format!("{} {}", toggle.label, (toggle.shown)((toggle.get)(self)));
        video_settings::button_with_impact(label, toggle.description, toggle.impact)
    }

    /// Flips the toggle whose row `label` is, if any; true when one matched.
    pub(crate) fn apply_toggle(&mut self, label: &str, key_bindings: &KeyBindings) -> bool {
        let Some(toggle) = ALL.iter().find(|t| label.starts_with(t.label)) else {
            return false;
        };
        let value = (toggle.field)(self);
        *value = !*value;
        (toggle.changed)(self);
        if toggle.save_now {
            self.save_settings(key_bindings);
        } else {
            self.settings_dirty = true;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_label_starts_another() {
        for a in ALL {
            for b in ALL {
                if !std::ptr::eq(*a, *b) {
                    assert!(!b.label.starts_with(a.label), "{} / {}", a.label, b.label);
                }
            }
        }
    }

    #[test]
    fn a_click_on_the_row_flips_its_field() {
        let mut key_bindings = eternal_input::input::KeyBindings::default();
        let mut menu = super::super::super::test_menu("pomme-toggles-test", &mut key_bindings);
        for toggle in ALL {
            let before = (toggle.get)(&menu);
            let row = menu.toggle_row(toggle).label;
            assert!(row.starts_with(toggle.label), "{row}");
            assert!(menu.apply_toggle(&row, &key_bindings), "{row}");
            assert_eq!((toggle.get)(&menu), !before, "{row}");
        }
        assert!(!menu.apply_toggle("GUI Scale: Auto", &key_bindings));
    }
}
