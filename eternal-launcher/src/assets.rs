//! Files baked into the launcher binary.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

/// Open Sans Medium (wght 500), cut from the official variable font (SIL
/// Open Font License 1.1, `assets/fonts/OpenSans-OFL.txt`).
pub const OPEN_SANS_MEDIUM: &[u8] = include_bytes!("../assets/fonts/OpenSans-Medium.ttf");
pub const FONT_FAMILY: &str = "Open Sans";

/// Montserrat SemiBold (wght 600), the static cut from the font's own
/// repository (SIL Open Font License 1.1, `assets/fonts/Montserrat-OFL.txt`).
/// The logo, the big button and headings use it; everything else is Open Sans.
pub const MONTSERRAT_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Montserrat-SemiBold.ttf");
pub const DISPLAY_FONT_FAMILY: &str = "Montserrat";

/// JetBrains Mono Regular and Bold, version 2.304, unmodified (SIL Open Font
/// License 1.1, `assets/fonts/JetBrainsMono-OFL.txt`), for the game log.
pub const JETBRAINS_MONO_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.otf");
pub const JETBRAINS_MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Bold.otf");
pub const MONO_FONT_FAMILY: &str = "JetBrains Mono";

/// The window's backdrop.
pub const BACKGROUND: &[u8] = include_bytes!("../assets/background.jpg");

/// The Eternal Client logo, 1004x212 (the artwork plus one clear column, so
/// half of it is a whole number of pixels).
pub const BRAND: &[u8] = include_bytes!("../assets/brand.png");

/// The icons the view draws with `svg()`, by path. `gear.svg` is Lucide's
/// `settings` icon (ISC License, see `THIRD_PARTY_LICENSES.md`).
pub struct Icons;

const ICONS: &[(&str, &[u8])] = &[
    (
        "icons/close.svg",
        include_bytes!("../assets/icons/close.svg"),
    ),
    (
        "icons/minimize.svg",
        include_bytes!("../assets/icons/minimize.svg"),
    ),
    (
        "icons/chevron.svg",
        include_bytes!("../assets/icons/chevron.svg"),
    ),
    ("icons/gear.svg", include_bytes!("../assets/icons/gear.svg")),
];

impl AssetSource for Icons {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}
