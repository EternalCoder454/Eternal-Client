//! Text components: in `eternal-text` (Eternal, 2026-12-15 crate split),
//! with the client's key bindings as their key names.

use std::borrow::Cow;

pub use eternal_text::chat_component::*;

use crate::input::{Action, KeyBindings};

impl KeyNames for KeyBindings {
    fn key_name(&self, mapping: &str) -> Option<Cow<'static, str>> {
        Action::from_id(mapping).map(|action| KeyBindings::key_name(self, action))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The client's default bindings, as at startup.
    fn default_keys() {
        set_default_key_names(KeyBindings::defaults());
    }

    #[test]
    fn keybind_component_uses_actual_pomme_binding_label() {
        default_keys();
        let component = Component::from_value(&serde_json::json!({"keybind":"key.jump"})).unwrap();
        assert_eq!(component.plain_text(), "Space");
        let mut rendered = String::new();
        component.visit_text(&ResolvedStyle::default(), &mut |text, _| {
            rendered.push_str(text)
        });
        assert_eq!(rendered, "Space");
    }

    #[test]
    fn keybind_component_uses_configured_inputs_in_nested_runs() {
        use winit::event::MouseButton;
        use winit::keyboard::KeyCode;

        use crate::input::{Action, InputKey, KeyBindings};

        let component = Component::from_value(&serde_json::json!({
            "translate": "missing.keybind.test", "fallback": "Press %s", "bold": true,
            "with": [{"keybind": "key.jump"}],
            "extra": [{"text": " or ", "extra": [{"keybind": "key.attack"}]}]
        }))
        .unwrap();
        let mut bindings = KeyBindings::default();
        bindings.set(Action::Jump, vec![InputKey::Keyboard(KeyCode::KeyJ)]);
        bindings.set(
            Action::Destroy,
            vec![
                InputKey::Mouse(MouseButton::Right),
                InputKey::Keyboard(KeyCode::KeyK),
            ],
        );
        let spans = eternal_text::text::format_component_spans_with_bindings(
            &component, [1.0; 4], &bindings,
        );
        assert_eq!(
            eternal_text::text_span::span_text(&spans),
            "Press J or Right Button"
        );
        assert!(spans.iter().all(|span| span.bold));
        assert_eq!(
            component.plain_text_with_bindings(&bindings),
            "Press J or Right Button"
        );
    }

    #[test]
    fn keybind_component_unbound_and_fixed_inputs() {
        use crate::input::{Action, KeyBindings, NOT_BOUND};

        let mut bindings = KeyBindings::default();
        bindings.set(Action::Jump, Vec::new());
        bindings.set(Action::OpenMenu, Vec::new());
        let jump = Component::new(Content::Keybind("key.jump".into()));
        assert_eq!(
            jump.plain_text_with_bindings(&bindings),
            NOT_BOUND.resolve()
        );
        let menu = Component::new(Content::Keybind("key.menu".into()));
        assert_eq!(menu.plain_text_with_bindings(&bindings), "Escape");
    }

    #[test]
    fn keybind_component_unknown_ids_use_translation_or_raw_id() {
        default_keys();
        for key in [
            "unknown.keybind.test",
            "key.advancements",
            "key.debug.crash",
        ] {
            let component = Component::new(Content::Keybind(key.into()));
            assert_eq!(
                component.plain_text(),
                eternal_text::lang::translate(key).unwrap_or(key)
            );
        }
    }
}
