//! The options the client sends the server (`ClientInformation`): chat
//! and skin parts (Eternal: from the UI, 2026-12-15 crate split).

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChatVisibilitySetting {
    Full,
    System,
    Hidden,
}

impl ChatVisibilitySetting {
    pub fn cycle(self) -> Self {
        match self {
            Self::Full => Self::System,
            Self::System => Self::Hidden,
            Self::Hidden => Self::Full,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "Shown",
            Self::System => "Commands Only",
            Self::Hidden => "Hidden",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ChatOptions {
    pub visibility: ChatVisibilitySetting,
    pub opacity: f32,
    pub line_spacing: f32,
    pub text_background_opacity: f32,
    pub scale: f32,
    pub width: f32,
    pub height_focused: f32,
    pub height_unfocused: f32,
    pub delay_secs: f32,
    pub colors: bool,
    pub links: bool,
    pub links_prompt: bool,
    pub auto_suggestions: bool,
    pub only_secure: bool,
    pub save_drafts: bool,
    /// Eternal: a line repeating the last stacks onto it as `(x2)`.
    pub stack_repeats: bool,
    /// Eternal: each line starts with the time it arrived.
    pub timestamps: bool,
    /// Eternal: a line from a listed player starts with their face.
    pub heads: bool,
    /// Eternal: a line naming you gets a tinted background (`chat_mention`).
    pub mention_highlight: bool,
    /// Eternal: and a quiet ping.
    pub mention_sound: bool,
}

impl Default for ChatOptions {
    fn default() -> Self {
        Self {
            visibility: ChatVisibilitySetting::Full,
            opacity: 1.0,
            line_spacing: 0.0,
            text_background_opacity: 0.5,
            scale: 1.0,
            width: 1.0,
            height_focused: 1.0,
            height_unfocused: 70.0 / 160.0,
            delay_secs: 0.0,
            colors: true,
            links: true,
            links_prompt: true,
            auto_suggestions: true,
            only_secure: false,
            save_drafts: false,
            stack_repeats: true,
            timestamps: false,
            heads: true,
            mention_highlight: true,
            mention_sound: true,
        }
    }
}

impl ChatOptions {
    pub fn width_px(self) -> f32 {
        (self.width.clamp(0.0, 1.0) * 280.0 + 40.0).floor()
    }

    /// Vanilla `addMessageToDisplayQueue`'s wrap width, floored. Unbounded at
    /// scale 0, where nothing is drawn.
    pub fn wrap_width_px(self) -> f32 {
        (self.width_px() / self.scale.clamp(0.0, 1.0)).floor()
    }

    /// Vanilla `extractRenderState`'s `maxWidth`, which rounds up instead.
    pub fn render_width_px(self) -> f32 {
        (self.width_px() / self.scale.clamp(0.0, 1.0)).ceil()
    }

    pub fn height_px(self, focused: bool) -> f32 {
        let pct = if focused {
            self.height_focused
        } else {
            self.height_unfocused
        };
        (pct.clamp(0.0, 1.0) * 160.0 + 20.0).floor()
    }

    pub fn effective_text_opacity(self) -> f32 {
        self.opacity.clamp(0.0, 1.0) * 0.9 + 0.1
    }

    pub fn line_height(self) -> f32 {
        (9.0 * (self.line_spacing.clamp(0.0, 1.0) + 1.0))
            .floor()
            .max(1.0)
    }

    /// Vanilla `OptionInstance.set` on load: an invalid value falls back to
    /// the option's default instead of being clamped.
    pub fn sanitized(self) -> Self {
        let default = Self::default();
        // `UnitDouble.validateValue`.
        let unit = |v: f32, d: f32| if (0.0..=1.0).contains(&v) { v } else { d };
        // `chatDelay` is `IntRange(0, 60)` in tenths, xmapped through `(int)`.
        let tenths = (self.delay_secs * 10.0) as i32;
        Self {
            opacity: unit(self.opacity, default.opacity),
            line_spacing: unit(self.line_spacing, default.line_spacing),
            text_background_opacity: unit(
                self.text_background_opacity,
                default.text_background_opacity,
            ),
            scale: unit(self.scale, default.scale),
            width: unit(self.width, default.width),
            height_focused: unit(self.height_focused, default.height_focused),
            height_unfocused: unit(self.height_unfocused, default.height_unfocused),
            delay_secs: if (0..=60).contains(&tenths) {
                tenths as f32 / 10.0
            } else {
                default.delay_secs
            },
            ..self
        }
    }
}

/// The skin customization options the server is told about: which model
/// parts show, and the main hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkinOptions {
    pub cape: bool,
    pub jacket: bool,
    pub left_sleeve: bool,
    pub right_sleeve: bool,
    pub left_pants: bool,
    pub right_pants: bool,
    pub hat: bool,
    pub main_hand_right: bool,
}

impl SkinOptions {
    /// The `PlayerModelPart` mask of the parts shown.
    pub fn model_parts(self) -> u8 {
        use eternal_models::entity_model::PlayerModelPart::*;
        [
            (Cape, self.cape),
            (Jacket, self.jacket),
            (LeftSleeve, self.left_sleeve),
            (RightSleeve, self.right_sleeve),
            (LeftPantsLeg, self.left_pants),
            (RightPantsLeg, self.right_pants),
            (Hat, self.hat),
        ]
        .into_iter()
        .filter(|&(_, shown)| shown)
        .fold(0, |mask, (part, _)| mask | part.mask())
    }
}

impl Default for SkinOptions {
    fn default() -> Self {
        Self {
            cape: true,
            jacket: true,
            left_sleeve: true,
            right_sleeve: true,
            left_pants: true,
            right_pants: true,
            hat: true,
            main_hand_right: true,
        }
    }
}
