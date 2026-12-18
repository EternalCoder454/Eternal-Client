//! SpriteId, the GUI sprite names, and sprite helpers.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpriteId {
    Hotbar,
    HotbarSelection,
    HotbarOffhandLeft,
    HotbarOffhandRight,
    HeartContainer,
    HeartFull,
    HeartHalf,
    HeartAbsorbingFull,
    HeartAbsorbingHalf,
    HeartContainerHardcore,
    HeartHardcoreFull,
    HeartHardcoreHalf,
    HeartAbsorbingHardcoreFull,
    HeartAbsorbingHardcoreHalf,
    HeartVehicleContainer,
    HeartVehicleFull,
    HeartVehicleHalf,
    FoodEmpty,
    FoodFull,
    FoodHalf,
    AirFull,
    AirBursting,
    AirEmpty,
    ArmorEmpty,
    ArmorHalf,
    ArmorFull,
    ExperienceBarBackground,
    ExperienceBarProgress,
    Crosshair,
    CrosshairAttackIndicatorFull,
    CrosshairAttackIndicatorBackground,
    CrosshairAttackIndicatorProgress,
    HotbarAttackIndicatorBackground,
    HotbarAttackIndicatorProgress,
    EffectBackground,
    EffectBackgroundAmbient,
    EffectInventoryBackground,
    EffectInventoryBackgroundAmbient,
    /// Index into `mob_effect::MOB_EFFECTS`.
    MobEffect(u8),
    /// Boss bar sprites, indexed by the wire ordinals: color 0..=6 (pink,
    /// blue, red, green, yellow, purple, white), notch 0..=3 (6/10/12/20).
    BossBarBackground(u8),
    BossBarProgress(u8),
    BossBarNotchedBackground(u8),
    BossBarNotchedProgress(u8),
    ChatModified,
    // Eternal: the Advancements screen's frames (task, goal, challenge;
    // obtained or not: kind * 2 + obtained) and tabs (selected or not).
    AdvancementFrame(u8),
    AdvancementTab(bool),
    // Eternal: the Statistics screen's sprites, `ui::stats_layout::sprite`.
    Statistics(u8),
    ToastAdvancement,
    ToastRecipe,
    ToastSystem,
    ToastTutorial,
    ToastMovementKeys,
    ToastMouse,
    ToastTree,
    ToastRecipeBook,
    ToastWoodenPlanks,
    ToastRightClick,
    JumpBarBackground,
    JumpBarProgress,
    LocatorBarBackground,
    LocatorDotDefault0,
    LocatorDotDefault1,
    LocatorDotDefault2,
    LocatorDotDefault3,
    LocatorDotBowtie,
    LocatorDotMissing,
    LocatorArrowUp0,
    LocatorArrowUp1,
    LocatorArrowDown0,
    LocatorArrowDown1,
    GameModeSwitcherBackground,
    GameModeSwitcherSlot,
    GameModeSwitcherSelection,
    InventoryBackground,
    CraftingTableBackground,
    FurnaceBackground,
    BlastFurnaceBackground,
    SmokerBackground,
    Generic54Top,
    Generic54Bottom,
    ShulkerBoxBackground,
    HopperBackground,
    DispenserBackground,
    BrewingStandBackground,
    BrewingFuelLength,
    BrewingProgress,
    BrewingBubbles,
    EmptyPotion,
    EmptyBrewingFuel,
    CrafterBackground,
    CrafterDisabledSlot,
    CrafterPoweredRedstone,
    CrafterUnpoweredRedstone,
    AnvilBackground,
    AnvilTextField,
    AnvilTextFieldDisabled,
    AnvilError,
    SmithingBackground,
    SmithingError,
    StonecutterBackground,
    // Eternal: workstation and mount screens (`ui/workstation.rs`,
    // `ui/mount.rs`).
    GrindstoneError,
    SlotFrame,
    LoomError,
    LoomPattern,
    LoomPatternHighlighted,
    LoomPatternSelected,
    LoomScroller,
    LoomScrollerDisabled,
    CartographyError,
    CartographyScaledMap,
    CartographyDuplicatedMap,
    CartographyMap,
    CartographyLocked,
    BeaconButton,
    BeaconButtonDisabled,
    BeaconButtonHighlighted,
    BeaconButtonSelected,
    BeaconConfirm,
    BeaconCancel,
    HorseChestSlots,
    EmptyBanner,
    EmptyDye,
    EmptyBannerPattern,
    EmptySaddle,
    EmptyHorseArmor,
    EmptyLlamaArmor,
    EmptyNautilusArmorInventory,
    GrindstoneBackground,
    LoomBackground,
    CartographyBackground,
    BeaconBackground,
    HorseBackground,
    NautilusBackground,
    /// Index into `ui::workstation::BANNER_PATTERN_ASSETS`.
    BannerPattern(u8),
    StonecutterScroller,
    StonecutterScrollerDisabled,
    StonecutterRecipe,
    StonecutterRecipeHighlighted,
    StonecutterRecipeSelected,
    VillagerBackground,
    // Eternal: the book screens' page and the turn buttons.
    BookBackground,
    BookPageForward,
    BookPageForwardHighlighted,
    BookPageBackward,
    BookPageBackwardHighlighted,
    VillagerOutOfStock,
    VillagerXpBarBackground,
    VillagerXpBarCurrent,
    VillagerXpBarResult,
    VillagerScroller,
    VillagerScrollerDisabled,
    VillagerTradeArrow,
    VillagerTradeArrowOutOfStock,
    VillagerDiscountStrikethrough,
    EmptySmithingTemplateArmorTrim,
    EmptySmithingTemplateNetheriteUpgrade,
    EmptySword,
    EmptyPickaxe,
    EmptyAxe,
    EmptyHoe,
    EmptyShovel,
    EmptySpear,
    EmptyNautilusArmor,
    EmptyIngot,
    EmptyRedstoneDust,
    EmptyQuartz,
    EmptyDiamond,
    EmptyEmerald,
    EmptyAmethystShard,
    EnchantingTableBackground,
    EnchantmentSlot,
    EnchantmentSlotDisabled,
    EnchantmentSlotHighlighted,
    EnchantmentLevel1,
    EnchantmentLevel2,
    EnchantmentLevel3,
    EnchantmentLevel1Disabled,
    EnchantmentLevel2Disabled,
    EnchantmentLevel3Disabled,
    EmptyLapisLazuli,
    FurnaceLitProgress,
    FurnaceBurnProgress,
    BlastFurnaceLitProgress,
    BlastFurnaceBurnProgress,
    SmokerLitProgress,
    SmokerBurnProgress,
    CreativeItemsBackground,
    CreativeSearchBackground,
    CreativeInventoryBackground,
    CreativeTabTopUnselected1,
    CreativeTabTopUnselected2,
    CreativeTabTopUnselected3,
    CreativeTabTopUnselected4,
    CreativeTabTopUnselected5,
    CreativeTabTopUnselected6,
    CreativeTabTopUnselected7,
    CreativeTabTopSelected1,
    CreativeTabTopSelected2,
    CreativeTabTopSelected3,
    CreativeTabTopSelected4,
    CreativeTabTopSelected5,
    CreativeTabTopSelected6,
    CreativeTabTopSelected7,
    CreativeTabBottomUnselected1,
    CreativeTabBottomUnselected2,
    CreativeTabBottomUnselected3,
    CreativeTabBottomUnselected4,
    CreativeTabBottomUnselected5,
    CreativeTabBottomUnselected6,
    CreativeTabBottomUnselected7,
    CreativeTabBottomSelected1,
    CreativeTabBottomSelected2,
    CreativeTabBottomSelected3,
    CreativeTabBottomSelected4,
    CreativeTabBottomSelected5,
    CreativeTabBottomSelected6,
    CreativeTabBottomSelected7,
    CreativeScroller,
    CreativeScrollerDisabled,
    EmptyHelmet,
    EmptyChestplate,
    EmptyLeggings,
    EmptyBoots,
    EmptyShield,
    SlotHighlightBack,
    SlotHighlightFront,
    RecipeBookButton,
    RecipeBookButtonHighlighted,
    WidgetTextField,
    WidgetTextFieldHighlighted,
    RecipeBookBackground,
    RecipeBookTab,
    RecipeBookTabSelected,
    RecipeBookFilterEnabled,
    RecipeBookFilterDisabled,
    RecipeBookFilterEnabledHighlighted,
    RecipeBookFilterDisabledHighlighted,
    RecipeBookFurnaceFilterEnabled,
    RecipeBookFurnaceFilterDisabled,
    RecipeBookFurnaceFilterEnabledHighlighted,
    RecipeBookFurnaceFilterDisabledHighlighted,
    RecipeBookSlotCraftable,
    RecipeBookSlotUncraftable,
    RecipeBookSlotManyCraftable,
    RecipeBookSlotManyUncraftable,
    RecipeBookPageForward,
    RecipeBookPageForwardHighlighted,
    RecipeBookPageBackward,
    RecipeBookPageBackwardHighlighted,
    RecipeBookOverlay,
    RecipeBookCraftingOverlay,
    RecipeBookCraftingOverlayHighlighted,
    RecipeBookCraftingOverlayDisabled,
    RecipeBookCraftingOverlayDisabledHighlighted,
    RecipeBookFurnaceOverlay,
    RecipeBookFurnaceOverlayHighlighted,
    RecipeBookFurnaceOverlayDisabled,
    RecipeBookFurnaceOverlayDisabledHighlighted,
    ButtonNormal,
    ButtonHover,
    ButtonDisabled,
    SliderTrack,
    SliderTrackHover,
    SliderHandle,
    SliderHandleHover,
    HeaderSeparator,
    FooterSeparator,
    MenuBackground,
    BundleProgressBorder,
    BundleProgressFill,
    BundleProgressFull,
    BundleSlotBackground,
    BundleSlotHighlightBack,
    BundleSlotHighlightFront,
    TooltipBackground,
    TooltipFrame,
    Scroller,
    ScrollerBackground,
    WarningButton,
    WarningButtonHighlighted,
    Checkbox,
    CheckboxHighlighted,
    CheckboxSelected,
    CheckboxSelectedHighlighted,
    Ping1,
    Ping2,
    Ping3,
    Ping4,
    Ping5,
    PingUnknown,
    ServerJoin,
    ServerJoinHighlighted,
    Tab,
    TabHighlighted,
    TabSelected,
    TabSelectedHighlighted,
    WorldJoin,
    WorldJoinHighlighted,
    WorldError,
    WorldErrorHighlighted,
    ServerMoveUp,
    ServerMoveUpHighlighted,
    ServerMoveDown,
    ServerMoveDownHighlighted,
    UnknownServer,
    Pinging1,
    Pinging2,
    Pinging3,
    Pinging4,
    Pinging5,
    Incompatible,
    Unreachable,
    /// `DefaultPlayerSkin`'s faces, by its index.
    DefaultHead(u8),
    PommeLogo,
    MinecraftLogo,
    /// Pomme's edition strip under the title screen's logo.
    MinecraftEdition,
    /// Vanilla `LogoRenderer.MINECRAFT_EDITION`, for vanilla's own screens.
    JavaEdition,
    /// Eternal: the title screen's own logo, edition included.
    EternalTitle,
    BedrockTitle,
    BedrockButton,
    BedrockButtonHover,
    BedrockButtonPressed,
    BedrockOutline,
    BedrockRealms,
    BedrockRealmsHover,
    BedrockRealmsPressed,
    BedrockSocial,
    BedrockSocialHover,
    BedrockBlack,
    BedrockDropdown,
    BedrockDropdownHover,
    BedrockDropdownSelect,
    BedrockRadioOn,
    BedrockRadioOnHover,
    BedrockRadioOff,
    BedrockRadioOffHover,
    IconFriends,
    IconLanguage,
    IconAccessibility,
    FriendsIllustration,
    FriendsAccept,
    FriendsReject,
    FriendsCancel,
    NetherPortal,
    SpectatorClose,
    SpectatorScrollLeft,
    SpectatorScrollRight,
    SpectatorTeleportToPlayer,
    SpectatorTeleportToTeam,
    /// `textures/gui/signs/<wood>.png`, by `SIGN_WOOD_NAMES` index.
    Sign(u8),
    /// `textures/gui/hanging_signs/<wood>.png`.
    HangingSign(u8),
}

pub const CREATIVE_TAB_SPRITES: [[[SpriteId; 7]; 2]; 2] = [
    [
        [
            SpriteId::CreativeTabTopUnselected1,
            SpriteId::CreativeTabTopUnselected2,
            SpriteId::CreativeTabTopUnselected3,
            SpriteId::CreativeTabTopUnselected4,
            SpriteId::CreativeTabTopUnselected5,
            SpriteId::CreativeTabTopUnselected6,
            SpriteId::CreativeTabTopUnselected7,
        ],
        [
            SpriteId::CreativeTabTopSelected1,
            SpriteId::CreativeTabTopSelected2,
            SpriteId::CreativeTabTopSelected3,
            SpriteId::CreativeTabTopSelected4,
            SpriteId::CreativeTabTopSelected5,
            SpriteId::CreativeTabTopSelected6,
            SpriteId::CreativeTabTopSelected7,
        ],
    ],
    [
        [
            SpriteId::CreativeTabBottomUnselected1,
            SpriteId::CreativeTabBottomUnselected2,
            SpriteId::CreativeTabBottomUnselected3,
            SpriteId::CreativeTabBottomUnselected4,
            SpriteId::CreativeTabBottomUnselected5,
            SpriteId::CreativeTabBottomUnselected6,
            SpriteId::CreativeTabBottomUnselected7,
        ],
        [
            SpriteId::CreativeTabBottomSelected1,
            SpriteId::CreativeTabBottomSelected2,
            SpriteId::CreativeTabBottomSelected3,
            SpriteId::CreativeTabBottomSelected4,
            SpriteId::CreativeTabBottomSelected5,
            SpriteId::CreativeTabBottomSelected6,
            SpriteId::CreativeTabBottomSelected7,
        ],
    ],
];

pub(super) struct SpriteRegion {
    pub(super) u0: f32,
    pub(super) v0: f32,
    pub(super) u1: f32,
    pub(super) v1: f32,
    pub(super) src_w: f32,
    pub(super) src_h: f32,
    pub(super) nine_slice_border: f32,
}

pub(super) struct SpriteAtlas {
    pub(super) regions: HashMap<SpriteId, SpriteRegion>,
}

pub(super) const INV_TEX_W: u32 = 176;
pub(super) const INV_TEX_H: u32 = 166;

/// Gutter kept on all four sides of every sprite. Sprites are sampled with
/// NEAREST, so a quad edge landing a hair outside its region reads the
/// neighbour; a transparent moat makes that a no-op instead of a smear. Vanilla
/// bakes the same symmetric one-texel pad at mip 0 (`Stitcher.registerSprite`).
pub(super) const SPRITE_PAD: u32 = 1;

/// Spins already-built vertices about a screen-space pivot. Every quad the
/// pipeline emits is axis-aligned, so rotation is applied after the fact
/// rather than threaded through each push helper.
pub(super) fn rotate_verts(verts: &mut [Vertex], pivot: (f32, f32), rotation: f32) {
    let (sin, cos) = rotation.sin_cos();
    for v in verts {
        let dx = v.pos[0] - pivot.0;
        let dy = v.pos[1] - pivot.1;
        v.pos = [pivot.0 + dx * cos - dy * sin, pivot.1 + dx * sin + dy * cos];
    }
}

/// Downscales a straight-alpha sprite, filtering it premultiplied so the
/// transparent border's black stays out of the edge texels' colour. The atlas
/// stores straight alpha and the shader premultiplies at sample time, so a
/// naive filter would darken every anti-aliased edge twice over.
pub(super) fn downscale_straight_alpha(src: &image::RgbaImage, w: u32, h: u32) -> image::RgbaImage {
    let mut premul = image::Rgba32FImage::new(src.width(), src.height());
    for (dst, src) in premul.pixels_mut().zip(src.pixels()) {
        let a = f32::from(src[3]) / 255.0;
        *dst = image::Rgba([
            f32::from(src[0]) / 255.0 * a,
            f32::from(src[1]) / 255.0 * a,
            f32::from(src[2]) / 255.0 * a,
            a,
        ]);
    }

    // Lanczos rings and the resize clamps each channel on its own, so colour
    // can land above its own alpha; undo the premultiply against that clamp.
    let scaled = image::imageops::resize(&premul, w, h, image::imageops::FilterType::Lanczos3);
    let mut out = image::RgbaImage::new(w, h);
    for (dst, src) in out.pixels_mut().zip(scaled.pixels()) {
        let a = src[3].clamp(0.0, 1.0);
        let straight = |c: f32| {
            if a == 0.0 {
                0
            } else {
                ((c / a).clamp(0.0, 1.0) * 255.0).round() as u8
            }
        };
        *dst = image::Rgba([
            straight(src[0]),
            straight(src[1]),
            straight(src[2]),
            (a * 255.0).round() as u8,
        ]);
    }
    out
}

/// The Bedrock UI textures the Bedrock title screen draws, by path from
/// `textures/ui` without the extension.
pub(super) const BEDROCK_SPRITES: [(SpriteId, &str); 17] = [
    (SpriteId::BedrockButton, "button_borderless_light"),
    (SpriteId::BedrockButtonHover, "button_borderless_lighthover"),
    (
        SpriteId::BedrockButtonPressed,
        "button_borderless_lightpressed",
    ),
    (SpriteId::BedrockOutline, "focus_border_white"),
    (SpriteId::BedrockRealms, "realms_button_borderless_default"),
    (
        SpriteId::BedrockRealmsHover,
        "realms_button_borderless_hover",
    ),
    (
        SpriteId::BedrockRealmsPressed,
        "realms_button_borderless_hover_pressed",
    ),
    (
        SpriteId::BedrockSocial,
        "socialbuttonicon/social-default-icon",
    ),
    (
        SpriteId::BedrockSocialHover,
        "socialbuttonicon/social-hover-icon",
    ),
    (SpriteId::BedrockBlack, "Black"),
    (SpriteId::BedrockDropdown, "dropdown_background"),
    (SpriteId::BedrockDropdownHover, "dropDownHoverBG"),
    (SpriteId::BedrockDropdownSelect, "dropDownSelectBG"),
    (SpriteId::BedrockRadioOn, "radio_on"),
    (SpriteId::BedrockRadioOnHover, "radio_on_hover"),
    (SpriteId::BedrockRadioOff, "radio_off"),
    (SpriteId::BedrockRadioOffHover, "radio_off_hover"),
];

/// A Bedrock UI file's id: its name lowercased, since Bedrock's capitals
/// (`Black.png`) aren't valid in an id.
pub(super) fn bedrock_ui_id(stem: &str, extension: &str) -> ResourceId {
    ResourceId::from_parts(
        "bedrock",
        &format!("{}.{extension}", stem.to_ascii_lowercase()),
    )
    .expect("Bedrock sprite stems are valid once lowercased")
}

/// Aliases from each sprite's lowercase id to its file, and the `.json` with
/// its nine-slice beside it, for the Bedrock UI mount.
pub fn bedrock_ui_aliases() -> std::collections::BTreeMap<ResourceId, std::path::PathBuf> {
    BEDROCK_SPRITES
        .iter()
        .flat_map(|(_, stem)| {
            ["png", "json"].map(|extension| {
                (
                    bedrock_ui_id(stem, extension),
                    std::path::PathBuf::from(format!("{stem}.{extension}")),
                )
            })
        })
        .collect()
}

/// The `nineslice_size` from the `.json` Bedrock keeps beside a texture, in
/// texels. Only the single-number form is read; anything else is unsliced.
pub(super) fn bedrock_nine_slice(resources: &dyn ResourceManager, stem: &str) -> f32 {
    let id = bedrock_ui_id(stem, "json");
    eternal_resources::assets::resource_content(resources, &id)
        .ok()
        .and_then(|content| content.open().ok())
        .and_then(|json| serde_json::from_reader::<_, serde_json::Value>(json).ok())
        .and_then(|meta| meta.get("nineslice_size")?.as_f64())
        .map_or(0.0, |size| size as f32)
}

pub(super) fn load_pomme_logo(
    resources: &dyn ResourceManager,
) -> io::Result<Option<image::RgbaImage>> {
    let Some(resource) = resources.get_resource(&POMME_ICON)? else {
        return Ok(None);
    };
    let content = resource.content();
    let bytes = content.read_all()?;
    // The credits roll draws the mark at 44 GUI units, so 44 * gui_scale px:
    // 176 at 1080p, 264 at 1440p, 396 at 4K on the default auto scale. The
    // atlas sampler is NEAREST, so 256 is the size that straddles that range
    // with the least resampling either way.
    const POMME_LOGO_SIZE: u32 = 256;
    let image = downscaled_cached("pomme_logo", &bytes, POMME_LOGO_SIZE, Some(POMME_LOGO_SIZE))
        .map_err(|source| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                ResourceError::Io {
                    operation: "decode Pomme logo",
                    id: Some(content.id().clone()),
                    origin: content.origin().clone(),
                    source: io::Error::new(io::ErrorKind::InvalidData, source),
                },
            )
        })?;
    Ok(Some(image))
}

/// Eternal: `bytes` decoded and downscaled to `width` by `height` (else in
/// proportion), remembered under `key` by a hash of the bytes: a reload
/// whose packs leave the image alone skips the work (31 ms of a resource
/// swap for the Bedrock title, 14 for the logo).
pub(super) fn downscaled_cached(
    key: &'static str,
    bytes: &[u8],
    width: u32,
    height: Option<u32>,
) -> Result<image::RgbaImage, image::ImageError> {
    use std::hash::{Hash, Hasher};
    type Cached = (&'static str, u64, image::RgbaImage);
    static CACHE: std::sync::Mutex<Vec<Cached>> = std::sync::Mutex::new(Vec::new());
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (bytes, width, height).hash(&mut hasher);
    let hash = hasher.finish();
    let cache = || {
        CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    if let Some((.., image)) = cache().iter().find(|(k, h, _)| *k == key && *h == hash) {
        return Ok(image.clone());
    }
    let image = eternal_resources::assets::load_image_bytes(bytes)?.to_rgba8();
    let height = height.unwrap_or_else(|| (image.height() * width).div_ceil(image.width()));
    let image = downscale_straight_alpha(&image, width, height);
    let mut cache = cache();
    cache.retain(|(k, ..)| *k != key);
    cache.push((key, hash, image.clone()));
    Ok(image)
}

/// Eternal: the Advancements screen's sprites.
pub(super) fn advancement_sprites() -> Vec<(SpriteId, ResourceId, f32)> {
    let sprite = |path: &str| {
        ResourceId::from_parts("minecraft", path).expect("valid advancement resource ID")
    };
    let mut out = Vec::new();
    for (kind, name) in ["task", "goal", "challenge"].iter().enumerate() {
        for (obtained, state) in ["unobtained", "obtained"].iter().enumerate() {
            out.push((
                SpriteId::AdvancementFrame((kind * 2 + obtained) as u8),
                sprite(&format!(
                    "textures/gui/sprites/advancements/{name}_frame_{state}.png"
                )),
                0.0,
            ));
        }
    }
    out.push((
        SpriteId::AdvancementTab(false),
        sprite("textures/gui/sprites/advancements/tab_above_middle.png"),
        0.0,
    ));
    out.push((
        SpriteId::AdvancementTab(true),
        sprite("textures/gui/sprites/advancements/tab_above_middle_selected.png"),
        0.0,
    ));
    out
}

/// Eternal: the Statistics screen's sprites, in `ui::stats_layout::sprite`'s
/// order.
pub(super) fn statistics_sprites() -> Vec<(SpriteId, ResourceId, f32)> {
    crate::renderer::gui::statistics_sprite::PATHS
        .iter()
        .enumerate()
        .map(|(i, path)| {
            (
                SpriteId::Statistics(i as u8),
                ResourceId::from_parts("minecraft", path).expect("valid statistics resource ID"),
                0.0,
            )
        })
        .collect()
}
