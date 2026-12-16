//! Advancements and unlocked recipes as the server sends them (Eternal:
//! from the toasts, 2026-12-15 crate split).

use std::collections::HashMap;

use eternal_text::text::{TextSpan, rgb};

const HEADER_COLOR_CHALLENGE: [f32; 4] = rgb(0xFF88FF); // vanilla -30465
const HEADER_COLOR_NORMAL: [f32; 4] = rgb(0xFFFF00); // vanilla -256

fn translate(key: &'static str) -> &'static str {
    eternal_text::lang::translate(key).unwrap_or(key)
}

#[derive(Clone, Copy, PartialEq)]
pub enum AdvancementFrame {
    Task,
    Challenge,
    Goal,
}

impl AdvancementFrame {
    /// Vanilla `AdvancementType.getDisplayName()`.
    pub fn header(self) -> &'static str {
        translate(match self {
            Self::Task => "advancements.toast.task",
            Self::Challenge => "advancements.toast.challenge",
            Self::Goal => "advancements.toast.goal",
        })
    }

    pub fn header_color(self) -> [f32; 4] {
        match self {
            Self::Challenge => HEADER_COLOR_CHALLENGE,
            _ => HEADER_COLOR_NORMAL,
        }
    }
}

pub struct AdvancementDisplay {
    pub title: Vec<TextSpan>,
    pub frame: AdvancementFrame,
    pub show_toast: bool,
    /// Bare item resource name for the icon; `None` for an empty icon stack.
    pub icon_item: Option<String>,
    /// Eternal: for the Advancements screen, the description, whether it's
    /// hidden until obtained, and where it sits on its tab.
    pub description: Vec<TextSpan>,
    pub hidden: bool,
    pub x: f32,
    pub y: f32,
}

pub struct AdvancementData {
    pub display: Option<AdvancementDisplay>,
    pub requirements: Vec<Vec<String>>,
    /// Eternal: the parent's id, for the Advancements screen's tree.
    pub parent: Option<String>,
}

/// Decoded `ClientboundUpdateAdvancements`.
pub struct AdvancementsUpdate {
    pub reset: bool,
    pub added: Vec<(String, AdvancementData)>,
    pub removed: Vec<String>,
    /// Per advancement, the complete criterion -> obtained map.
    pub progress: Vec<(String, HashMap<String, bool>)>,
    pub show_advancements: bool,
}

pub struct RecipeToastEntry {
    /// Crafting-station icon item (vanilla `RecipeDisplay.craftingStation()`).
    pub category_item: Option<String>,
    /// Result icon item (vanilla `RecipeDisplay.result()`).
    pub unlocked_item: Option<String>,
}
