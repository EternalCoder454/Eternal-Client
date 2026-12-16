//! A styled run of text, the shared span type of chat, name tags, text
//! displays and the tab list (Eternal: from `ui/text`, 2026-12-15 crate
//! split).

use std::sync::Arc;

use pomme_text::ResolvedStyle;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum InlineObject {
    AtlasSprite {
        atlas: String,
        sprite: String,
    },
    Player {
        uuid: Option<uuid::Uuid>,
        name: Option<String>,
        textures: Option<String>,
        hat: bool,
    },
}

impl InlineObject {
    /// The glyph's key in the shared atlas. A head carries its whole profile
    /// identity, the way vanilla keys `PlayerSkinRenderCache` by
    /// `ResolvableProfile`: two heads with the same id but different textures
    /// are different glyphs.
    pub fn atlas_key(&self) -> String {
        match self {
            Self::AtlasSprite { atlas, sprite } => format!("object:{atlas}:{sprite}"),
            Self::Player {
                uuid,
                name,
                textures,
                hat,
            } => {
                let layer = if *hat { "hat" } else { "base" };
                let id = uuid.map(|uuid| uuid.to_string()).unwrap_or_default();
                let name = name.as_deref().unwrap_or("");
                let textures = textures.as_deref().map(short_hash).unwrap_or_default();
                format!("player:{id}:{name}:{textures}:{layer}")
            }
        }
    }
}

/// A short, stable digest of a profile's packed textures, so the atlas key
/// stays small.
fn short_hash(value: &str) -> String {
    use sha2::{Digest, Sha256};

    let digest = Sha256::digest(value.as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// A styled run of text (color plus formatting flags). The shared span type for
/// rendering rich chat and server-MOTD text.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpan {
    pub text: String,
    pub color: [f32; 4],
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub underline: bool,
    /// Obfuscated style: each non-space glyph is swapped for a random glyph
    /// of the same advance.
    pub obfuscated: bool,
    /// Explicit shadow color; `None` uses the default 25% shadow.
    pub shadow_color: Option<[f32; 4]>,
    /// Resource font id; `None` is `minecraft:default`.
    pub font: Option<String>,
    /// Object glyph drawn for this span's U+FFFC.
    pub inline_object: Option<InlineObject>,
    /// Resolved component style (click, hover, insertion) of a component's
    /// text; `None` for a plain string's.
    pub component_style: Option<Arc<ResolvedStyle>>,
}

impl TextSpan {
    /// A span with no bold/italic/strikethrough/underline formatting.
    pub fn new(text: String, color: [f32; 4]) -> Self {
        Self {
            text,
            color,
            bold: false,
            italic: false,
            strikethrough: false,
            underline: false,
            obfuscated: false,
            shadow_color: None,
            font: None,
            inline_object: None,
            component_style: None,
        }
    }

    /// This span's formatting applied to `text`.
    pub fn with_text(&self, text: String) -> Self {
        Self {
            text,
            ..self.clone()
        }
    }

    /// Whether `other` is formatted as this span is, whatever their text.
    pub fn same_style(&self, other: &Self) -> bool {
        let Self {
            text: _,
            color,
            bold,
            italic,
            strikethrough,
            underline,
            obfuscated,
            shadow_color,
            font,
            inline_object,
            component_style,
        } = self;
        *color == other.color
            && *bold == other.bold
            && *italic == other.italic
            && *strikethrough == other.strikethrough
            && *underline == other.underline
            && *obfuscated == other.obfuscated
            && *shadow_color == other.shadow_color
            && *font == other.font
            && *inline_object == other.inline_object
            && *component_style == other.component_style
    }
}

/// The spans' text without formatting.
pub fn span_text(spans: &[TextSpan]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

/// The spans with every alpha multiplied by `alpha` (for fade effects).
pub fn with_alpha(spans: &[TextSpan], alpha: f32) -> Vec<TextSpan> {
    let mut spans = spans.to_vec();
    for span in &mut spans {
        span.color[3] *= alpha;
    }
    spans
}
