//! Eternal: GUI sizes and constants the menu overlay draws with, from the
//! screens that set them (2026-12-15 crate split).

/// Vanilla `menuBackgroundBlurriness`'s default.
pub const DEFAULT_MENU_BACKGROUND_BLURRINESS: u8 = 5;

/// The shulker box tooltip's grid.
pub const SHULKER_COLUMNS: usize = 9;
pub const SHULKER_ROWS: usize = 3;

/// Vanilla `Window.calculateScale`: the largest scale that keeps the screen at
/// least 320x240, capped by `setting` (0 is Auto), then made even while Force
/// Unicode Font is on.
pub fn gui_scale(screen_w: f32, screen_h: f32, setting: u32, enforce_unicode: bool) -> f32 {
    let mut scale = 1;
    while scale != setting
        && screen_w / (scale + 1) as f32 >= 320.0
        && screen_h / (scale + 1) as f32 >= 240.0
    {
        scale += 1;
    }
    if enforce_unicode && scale % 2 != 0 {
        scale += 1;
    }
    scale as f32
}

/// The screen's sprites, loaded into the menu atlas as
/// `SpriteId::Statistics(index)`.
pub mod statistics_sprite {
    pub const PATHS: [&str; 10] = [
        "textures/gui/sprites/statistics/header.png",
        "textures/gui/sprites/statistics/sort_up.png",
        "textures/gui/sprites/statistics/sort_down.png",
        "textures/gui/sprites/statistics/block_mined.png",
        "textures/gui/sprites/statistics/item_broken.png",
        "textures/gui/sprites/statistics/item_crafted.png",
        "textures/gui/sprites/statistics/item_used.png",
        "textures/gui/sprites/statistics/item_picked_up.png",
        "textures/gui/sprites/statistics/item_dropped.png",
        "textures/gui/sprites/container/slot.png",
    ];
    pub const HEADER: u8 = 0;
    pub const SORT_UP: u8 = 1;
    pub const SORT_DOWN: u8 = 2;
    pub const BLOCK_MINED: u8 = 3;
    pub const ITEM_BROKEN: u8 = 4;
    pub const ITEM_CRAFTED: u8 = 5;
    pub const ITEM_USED: u8 = 6;
    pub const ITEM_PICKED_UP: u8 = 7;
    pub const ITEM_DROPPED: u8 = 8;
    pub const SLOT: u8 = 9;
}
