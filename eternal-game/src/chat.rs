//! Chat as the server sends it: where a message came from, its trust tag
//! and command suggestions (Eternal: from the chat screen, 2026-12-15 crate
//! split).

use eternal_text::chat_component::Component;
use eternal_text::text as common;

/// `component` with its style's color set to `rgb`.
fn colored(mut component: Component, rgb: u32) -> Component {
    component.style.color = Some(rgb);
    component
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatMessageSource {
    Player,
    SystemServer,
    SystemClient,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChatMessageTag {
    System,
    SystemSinglePlayer,
    NotSecure,
    Modified { original: String },
    Error,
}

impl ChatMessageTag {
    pub fn indicator_color(&self) -> [f32; 4] {
        match self {
            Self::System | Self::SystemSinglePlayer | Self::NotSecure => common::rgb(0xd0d0d0),
            Self::Modified { .. } => common::rgb(0x606060),
            Self::Error => common::rgb(0xff5555),
        }
    }

    pub fn tooltip_component(&self) -> Component {
        match self {
            Self::System => Component::translate("chat.tag.system", Vec::new()),
            Self::SystemSinglePlayer => {
                Component::translate("chat.tag.system_single_player", Vec::new())
            }
            Self::NotSecure => Component::translate("chat.tag.not_secure", Vec::new()),
            Self::Modified { original } => {
                let mut component = Component::translate("chat.tag.modified", Vec::new());
                component
                    .siblings
                    .push(colored(Component::text(format!("\n{original}")), 0xaaaaaa));
                component
            }
            Self::Error => Component::translate("chat.tag.error", Vec::new()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatSuggestion {
    pub text: String,
    pub tooltip: Option<Component>,
}

impl ChatSuggestion {
    pub fn plain(text: String) -> Self {
        Self {
            text,
            tooltip: None,
        }
    }
}
