//! Eternal: the Language screen. Every language vanilla ships, the chosen one
//! marked; choosing one reloads resources with it over English, as vanilla's
//! does, and tells the server. Font Settings is above the list.
//!
//! Only text that comes translated changes: item and block names, chat and
//! death messages, advancements and the like. Pomme's own menus are English.

use super::*;
use crate::lang_names::LANGUAGES;

/// A language's row: its name and region, marked when chosen.
fn label(name: &str, region: &str, chosen: bool) -> String {
    if chosen {
        format!("» {name} ({region}) «")
    } else {
        format!("{name} ({region})")
    }
}

/// The code of the language a row's label names.
pub(super) fn code_of(label: &str) -> Option<&'static str> {
    let bare = label.trim_start_matches("» ").trim_end_matches(" «");
    LANGUAGES
        .iter()
        .find(|(_, name, region)| format!("{name} ({region})") == bare)
        .map(|(code, _, _)| *code)
}

impl MainMenu {
    pub(in crate::ui::menu) fn build_language(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let chosen = crate::lang::language();
        let labels: Vec<String> = LANGUAGES
            .iter()
            .map(|(code, name, region)| label(name, region, *code == chosen))
            .collect();
        let mut rows = vec![OptRow::Big("Font Settings...")];
        rows.extend(labels.iter().map(|l| OptRow::Big(l)));
        let nav: &[(&str, Screen)] = &[("Font Settings...", Screen::OptionsFontSettings)];
        let back = self.settings_back.clone_screen();
        self.build_options_grid(
            sw,
            sh,
            input,
            "Language",
            back,
            &rows,
            nav,
            &[],
            &[],
            true,
            &[],
            text_width_fn,
            key_bindings,
        )
    }

    /// Chooses the language `code`, reloading resources when it's new.
    pub(super) fn choose_language(&mut self, code: &str) {
        if crate::lang::set_language(code) {
            self.language = code.to_owned();
            self.settings_dirty = true;
            self.reload_assets = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_name_their_language_marked_or_not() {
        assert_eq!(code_of("Deutsch (Deutschland)"), Some("de_de"));
        assert_eq!(code_of("» English (United States) «"), Some("en_us"));
        assert_eq!(code_of("Font Settings..."), None);
    }
}
