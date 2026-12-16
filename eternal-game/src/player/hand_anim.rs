//! Which hands first person draws and how a held item animates while in use
//! (Eternal: from the held item renderer, 2026-12-15 crate split).

/// A hand's first-person use animation (vanilla
/// `FirstPersonHandsAndItemsRenderer`'s use-animation switch).
#[derive(Clone, Copy)]
pub enum UseAnim {
    /// Eating or drinking.
    Eat(EatAnim),
    /// A shield held up: its blocking display, without the swing.
    Block,
    /// A bow drawn for `time_held` ticks, partial ones included.
    Bow { time_held: f32 },
}

/// The inputs to vanilla `applyEatTransform`.
#[derive(Clone, Copy)]
pub struct EatAnim {
    /// Vanilla `useItemRemaining - partialTick + 1`.
    pub curr_usage_time: f32,
    pub duration: f32,
}

/// Vanilla `ItemInHandRenderer.HandRenderSelection`: which hands first
/// person draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandRenderSelection {
    pub main: bool,
    pub off: bool,
}

impl HandRenderSelection {
    pub const BOTH: Self = Self {
        main: true,
        off: true,
    };
    pub const MAIN_ONLY: Self = Self {
        main: true,
        off: false,
    };
    pub const OFF_ONLY: Self = Self {
        main: false,
        off: true,
    };
    pub const NONE: Self = Self {
        main: false,
        off: false,
    };
}
