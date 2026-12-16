//! MenuElement, the menu's draw list, and tooltip lines and item icons.

#[allow(unused_imports)]
use super::*;

#[derive(Clone)]
pub struct TooltipLine {
    pub spans: Vec<TextSpan>,
    /// Aligned against the widest line in the tooltip instead of the left.
    pub right_align: bool,
}

impl TooltipLine {
    pub fn from_spans(spans: Vec<TextSpan>) -> Self {
        Self {
            spans,
            right_align: false,
        }
    }

    /// A single-color line.
    pub fn new(text: String, color: [f32; 4]) -> Self {
        Self::from_spans(vec![TextSpan::new(text, color)])
    }

    /// A single-color right-aligned line.
    pub fn right_aligned(text: String, color: [f32; 4]) -> Self {
        Self {
            right_align: true,
            ..Self::new(text, color)
        }
    }
}

/// An item's model key and tint palette, which together pick its GUI icon.
pub type ItemIcon = (String, Vec<u32>);

/// Eternal: the quad for an icon whose UVs cover more than its own slot
/// (`gui_item_atlas::icon_span_of_uv`): grown evenly around the slot.
pub(super) fn spread_icon(uv: &[f32; 4], x: f32, y: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
    let span = crate::renderer::pipelines::gui_item_atlas::icon_span_of_uv(uv);
    let around = (span - 1) as f32 / 2.0;
    (
        x - w * around,
        y - h * around,
        w * span as f32,
        h * span as f32,
    )
}

pub fn item_icon_atlas_key(item_name: &str, item_tints: &[u32]) -> String {
    use std::fmt::Write as _;

    let mut key = format!("{item_name}#");
    for color in item_tints {
        let _ = write!(key, "{color:06x}-");
    }
    key
}

#[derive(Clone)]
pub enum MenuElement {
    ScissorPush {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    ScissorPop,
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        corner_radius: f32,
        color: [f32; 4],
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        scale: f32,
        color: [f32; 4],
        centered: bool,
    },
    TextSpans {
        x: f32,
        y: f32,
        spans: Vec<eternal_text::text_span::TextSpan>,
        scale: f32,
        centered: bool,
    },
    TextFlat {
        x: f32,
        y: f32,
        text: String,
        scale: f32,
        color: [f32; 4],
    },
    Icon {
        x: f32,
        y: f32,
        icon: char,
        scale: f32,
        color: [f32; 4],
    },
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        sprite: SpriteId,
        tint: [f32; 4],
    },
    /// `Image` drawn with vanilla's INVERT blend (`RenderPipelines.CROSSHAIR`).
    ImageInvert {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        sprite: SpriteId,
        tint: [f32; 4],
    },
    /// `src_rect` (`[u0, v0, u1, v1]`, fractions of the sprite) stretched
    /// over the rect: `GuiGraphics.blit` of part of a texture.
    SubImage {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        sprite: SpriteId,
        src_rect: [f32; 4],
        tint: [f32; 4],
    },
    NineSlice {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        sprite: SpriteId,
        border: f32,
        tint: [f32; 4],
    },
    ItemIcon {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        item_name: String,
        item_stack: Option<pomme_item::ItemStackData>,
        /// Vanilla GUI `item(...)` supplies the local player as owner;
        /// `fakeItem(...)` supplies none. Its team tints and item model read
        /// it.
        owner: Option<ItemHolder>,
        item_tints: Vec<u32>,
        tint: [f32; 4],
    },
    /// Where `group`'s cooldown overlay goes in the 16-unit slot at `(x, y)`;
    /// the game screen swaps it for the overlay (`resolve_item_cooldowns`).
    ItemCooldown {
        x: f32,
        y: f32,
        scale: f32,
        group: eternal_game::player::item_cooldowns::CooldownGroup,
    },
    McText {
        x: f32,
        y: f32,
        spans: Vec<TextSpan>,
        scale: f32,
        centered: bool,
        shadow: bool,
    },
    /// Vanilla `SplashRenderer`: text laid out unrotated from `(x, y)`, then
    /// spun about `pivot` (radians, clockwise on screen like vanilla's
    /// `Matrix3x2f.rotate`).
    McTextRotated {
        x: f32,
        y: f32,
        pivot: (f32, f32),
        rotation: f32,
        spans: Vec<TextSpan>,
        scale: f32,
        shadow: bool,
    },
    TiledImage {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        sprite: SpriteId,
        tile_size: f32,
        tint: [f32; 4],
    },
    GradientRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        corner_radius: f32,
        color_top: [f32; 4],
        color_bottom: [f32; 4],
    },
    Tooltip {
        x: f32,
        y: f32,
        text: String,
        scale: f32,
        screen_w: f32,
        screen_h: f32,
        /// The hovered widget's top and height, when the tooltip is one of
        /// `WidgetTooltipHolder`'s and so keeps clear of it.
        widget: Option<(f32, f32)>,
    },
    /// `ClientBundleTooltip` under the bundle's styled name.
    BundleTooltip {
        x: f32,
        y: f32,
        title: Vec<TextSpan>,
        items: Vec<pomme_item::ItemStack>,
        /// Per-item icons, parallel to `items`; filled by the renderer.
        item_icons: Vec<ItemIcon>,
        selected: i32,
        weight: eternal_game::player::bundle::Frac,
        /// The tooltip's lines after its name, which follow the image.
        footer: Vec<TooltipLine>,
        scale: f32,
        screen_w: f32,
        screen_h: f32,
    },
    /// Eternal: a shulker box's name over its 9x3 contents, in its colour.
    ShulkerTooltip {
        x: f32,
        y: f32,
        title: Vec<TextSpan>,
        /// All 27 slots, in place.
        items: Vec<pomme_item::ItemStack>,
        /// Per-slot icons, parallel to `items`; filled by the renderer.
        item_icons: Vec<ItemIcon>,
        tint: [f32; 3],
        footer: Vec<TooltipLine>,
        scale: f32,
        screen_w: f32,
        screen_h: f32,
    },
    TooltipLines {
        x: f32,
        y: f32,
        lines: Vec<TooltipLine>,
        scale: f32,
        screen_w: f32,
        screen_h: f32,
    },
    FrostedRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        corner_radius: f32,
        tint: [f32; 4],
    },
    Favicon {
        x: f32,
        y: f32,
        size: f32,
        address: String,
    },
    /// A player's 8x8 skin face, looked up in the shared face/favicon atlas by
    /// UUID; falls back to `DefaultPlayerSkin.get(uuid)`'s face until it loads.
    SkinFace {
        x: f32,
        y: f32,
        size: f32,
        uuid: String,
        tint: [f32; 4],
    },
    /// Split marker for the menu draw: elements before it are rendered into the
    /// scene so the blur pass captures them; elements after are drawn sharp on
    /// top. Used to render the title screen blurred behind the Friends dialog.
    BlurBackdrop,
    /// Vanilla `blurBeforeThisStratum`: elements before it are blurred in
    /// place by the Menu Background Blur, and the rest drawn sharp on top.
    BlurBackground,
    /// Vanilla `PictureInPictureRenderer.blitTexture`: the frame's 3D preview
    /// (player model, enchanting book) draws here, under later elements.
    PictureInPicture,
    /// Vanilla `WinScreen.extractBackground` under the poem: the end portal
    /// over the whole screen. Only as the first element.
    EndPortalBackground,
    /// Full-screen vignette, multiplying the framebuffer down by `brightness`.
    Vignette {
        w: f32,
        h: f32,
        brightness: f32,
        warning: f32,
    },
    /// Vanilla `WinScreen.extractVignette`: the credits vignette over the
    /// whole screen, through the vignette blend.
    CreditsVignette {
        w: f32,
        h: f32,
    },
    /// Eternal: a camera overlay picture (`Hud.extractTextureOverlay`) in the
    /// rectangle, white at `alpha`.
    CameraTexture {
        which: CameraTexture,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        alpha: f32,
    },
    /// Full-screen pumpkin-blur camera overlay.
    PumpkinOverlay {
        w: f32,
        h: f32,
    },
    /// Full-screen underwater tint, its 4x-tiled UVs scrolled to `(u0, v0)`.
    UnderwaterOverlay {
        w: f32,
        h: f32,
        u0: f32,
        v0: f32,
        brightness: f32,
    },
    /// Full-screen sleep fade (vanilla Hud.extractSleepOverlay): 0x101020
    /// filled at alpha (int)(220 * amount) / 255.
    SleepOverlay {
        w: f32,
        h: f32,
        amount: f32,
    },
}
