//! Pomme's text components (`pomme-text`), resolved against the client's
//! language and key bindings ([`KeyNames`]).

use std::borrow::Cow;

pub use pomme_text::*;

/// The keys bound to `keybind` components' mappings (`key.jump`): the
/// client's key bindings (Eternal, 2026-12-15 crate split).
pub trait KeyNames: Sync {
    /// The name of the key bound to `mapping`, or `None` for a mapping the
    /// client doesn't have.
    fn key_name(&self, mapping: &str) -> Option<Cow<'static, str>>;
}

/// No bindings: every mapping is unknown.
struct NoKeys;

impl KeyNames for NoKeys {
    fn key_name(&self, _mapping: &str) -> Option<Cow<'static, str>> {
        None
    }
}

static DEFAULT_KEYS: std::sync::OnceLock<&'static dyn KeyNames> = std::sync::OnceLock::new();

/// Sets the default bindings, which text drawn without the bindings in
/// effect reads.
pub fn set_default_key_names(keys: &'static dyn KeyNames) {
    let _ = DEFAULT_KEYS.set(keys);
}

/// The default bindings ([`set_default_key_names`]).
pub fn default_key_names() -> &'static dyn KeyNames {
    DEFAULT_KEYS.get().copied().unwrap_or(&NoKeys)
}

/// The client's language and the given key bindings.
struct ClientText<'a>(&'a dyn KeyNames);

impl Resolver for ClientText<'_> {
    fn translate(&self, key: &str) -> Option<&str> {
        crate::lang::translate(key)
    }

    /// The bound key's name, or the translated id for an unknown mapping.
    fn keybind<'a>(&self, key: &'a str) -> Cow<'a, str> {
        // Chat presents a single key, so the first effective assignment.
        match self.0.key_name(key) {
            Some(name) => name,
            None => Cow::Borrowed(crate::lang::translate(key).unwrap_or(key)),
        }
    }
}

/// A component's text in the client's language.
pub trait ComponentText {
    /// [`Component::visit_text_with`] under the default bindings.
    fn visit_text(&self, parent: &ResolvedStyle, visitor: &mut impl FnMut(&str, &ResolvedStyle));

    /// [`Component::visit_text_with`] under the bindings in effect.
    fn visit_text_with_bindings(
        &self,
        parent: &ResolvedStyle,
        bindings: &dyn KeyNames,
        visitor: &mut impl FnMut(&str, &ResolvedStyle),
    );

    /// [`Component::plain_text_with`] under the default bindings.
    fn plain_text(&self) -> String;

    /// [`Component::plain_text_with`] under the bindings in effect.
    fn plain_text_with_bindings(&self, bindings: &dyn KeyNames) -> String;
}

impl ComponentText for Component {
    fn visit_text(&self, parent: &ResolvedStyle, visitor: &mut impl FnMut(&str, &ResolvedStyle)) {
        self.visit_text_with_bindings(parent, default_key_names(), visitor);
    }

    fn visit_text_with_bindings(
        &self,
        parent: &ResolvedStyle,
        bindings: &dyn KeyNames,
        visitor: &mut impl FnMut(&str, &ResolvedStyle),
    ) {
        self.visit_text_with(parent, &ClientText(bindings), visitor);
    }

    fn plain_text(&self) -> String {
        self.plain_text_with_bindings(default_key_names())
    }

    fn plain_text_with_bindings(&self, bindings: &dyn KeyNames) -> String {
        self.plain_text_with(&ClientText(bindings))
    }
}
