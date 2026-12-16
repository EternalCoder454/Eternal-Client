//! Nodes, their layout, and their lowering to the renderer's elements.
//!
//! Sizes and offsets are GUI pixels; lowering scales them by the GUI scale.
//! Layout is a small flexbox: a node lays its children in a row or a column
//! with a gap, inside its padding, aligned on the cross axis; a child with an
//! [`Anchor`] is taken out of the flow and pinned to a corner or edge of its
//! parent instead.

use std::hash::{Hash, Hasher};

use eternal_text::text_span::TextSpan;
use serde::{Deserialize, Serialize};

use crate::frame::Metrics;
use crate::{MenuElement, SpriteId};

pub type Color = [f32; 4];

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Size {
    /// As big as the content.
    #[default]
    Auto,
    Px(f32),
    /// The parent's whole inner size on that axis.
    Fill,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Axis {
    Row,
    #[default]
    Column,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    /// Where on each axis it sits: 0 start, 0.5 middle, 1 end.
    fn fractions(self) -> (f32, f32) {
        match self {
            Self::TopLeft => (0.0, 0.0),
            Self::Top => (0.5, 0.0),
            Self::TopRight => (1.0, 0.0),
            Self::Left => (0.0, 0.5),
            Self::Center => (0.5, 0.5),
            Self::Right => (1.0, 0.5),
            Self::BottomLeft => (0.0, 1.0),
            Self::Bottom => (0.5, 1.0),
            Self::BottomRight => (1.0, 1.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub axis: Axis,
    pub gap: f32,
    /// Left, top, right, bottom.
    pub padding: [f32; 4],
    pub width: Size,
    pub height: Size,
    /// The children's placement across `axis`.
    pub align: Align,
    /// Out of the flow, pinned to this point of the parent.
    pub anchor: Option<Anchor>,
    /// Moved by this much after layout.
    pub offset: (f32, f32),
    /// Drawn this much bigger, about the node's top-left corner.
    pub scale: f32,
    pub background: Option<Color>,
    pub visible: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            axis: Axis::Column,
            gap: 0.0,
            padding: [0.0; 4],
            width: Size::Auto,
            height: Size::Auto,
            align: Align::Start,
            anchor: None,
            offset: (0.0, 0.0),
            scale: 1.0,
            background: None,
            visible: true,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub enum Content {
    #[default]
    None,
    /// One line in the Minecraft font.
    Text {
        spans: Vec<SpanSpec>,
        shadow: bool,
    },
    Rect {
        color: Color,
    },
    /// A GUI sprite by its name (`SpriteId`'s variant, as `Hotbar`).
    Sprite {
        sprite: String,
        w: f32,
        h: f32,
        tint: Color,
    },
    /// Elements a part still builds itself, `w` by `h` GUI pixels from the
    /// node's corner; they are moved with it.
    #[serde(skip)]
    Elements {
        elements: RawElements,
        w: f32,
        h: f32,
    },
}

/// Elements a node carries as they are.
#[derive(Clone, Default)]
pub struct RawElements(pub Vec<MenuElement>);

impl std::fmt::Debug for RawElements {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} elements", self.0.len())
    }
}

/// A run of text and its colour, as plugins and nodes name it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpanSpec {
    pub text: String,
    pub color: Color,
}

impl Content {
    pub fn text(text: impl Into<String>, color: Color, shadow: bool) -> Self {
        Self::Text {
            spans: vec![SpanSpec {
                text: text.into(),
                color,
            }],
            shadow,
        }
    }

    /// Text in the player's language: an Eternal label in English, looked
    /// up like the menus' (`eternal_text::lang::ui_str`), so a language
    /// file or resource pack can translate what a node or plugin shows.
    pub fn translated(english: &str, color: Color, shadow: bool) -> Self {
        Self::text(
            eternal_text::lang::ui_str(english).into_owned(),
            color,
            shadow,
        )
    }

    /// Its text, if it has any.
    pub fn plain_text(&self) -> Option<String> {
        match self {
            Self::Text { spans, .. } => Some(spans.iter().map(|s| s.text.as_str()).collect()),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Node {
    /// Its name among its siblings; the full id is the path of names from
    /// the surface, as `debug/left/fps`.
    pub id: String,
    pub style: Style,
    pub content: Content,
    pub children: Vec<Node>,
}

impl Node {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ..Self::default()
        }
    }

    pub fn style(mut self, f: impl FnOnce(&mut Style)) -> Self {
        f(&mut self.style);
        self
    }

    pub fn content(mut self, content: Content) -> Self {
        self.content = content;
        self
    }

    pub fn child(mut self, child: Node) -> Self {
        self.children.push(child);
        self
    }

    /// Calls `f` on this node and every descendant with its full id.
    pub fn walk_mut(&mut self, path: &str, f: &mut dyn FnMut(&str, &mut Node)) {
        let full = join(path, &self.id);
        f(&full, self);
        for child in &mut self.children {
            child.walk_mut(&full, f);
        }
    }

    /// A digest of everything layout and drawing read, for the cache.
    pub fn digest(&self, hasher: &mut impl Hasher) {
        self.id.hash(hasher);
        let s = &self.style;
        s.axis.hash(hasher);
        s.align.hash(hasher);
        s.anchor.hash(hasher);
        s.visible.hash(hasher);
        for f in [s.gap, s.offset.0, s.offset.1, s.scale]
            .iter()
            .chain(&s.padding)
            .chain(s.background.iter().flatten())
        {
            f.to_bits().hash(hasher);
        }
        for size in [s.width, s.height] {
            match size {
                Size::Auto => 0u32.hash(hasher),
                Size::Fill => 1u32.hash(hasher),
                Size::Px(v) => v.to_bits().hash(hasher),
            }
        }
        match &self.content {
            Content::None => 0u8.hash(hasher),
            Content::Text { spans, shadow } => {
                1u8.hash(hasher);
                shadow.hash(hasher);
                for span in spans {
                    span.text.hash(hasher);
                    span.color.iter().for_each(|c| c.to_bits().hash(hasher));
                }
            }
            Content::Rect { color } => {
                2u8.hash(hasher);
                color.iter().for_each(|c| c.to_bits().hash(hasher));
            }
            Content::Sprite { sprite, w, h, tint } => {
                3u8.hash(hasher);
                sprite.hash(hasher);
                [*w, *h]
                    .iter()
                    .chain(tint)
                    .for_each(|c| c.to_bits().hash(hasher));
            }
            // Not hashable; a node holding raw elements is never cached.
            Content::Elements { .. } => u64::MAX.hash(hasher),
        }
        self.children.len().hash(hasher);
        for child in &self.children {
            child.digest(hasher);
        }
    }

    fn uncacheable(&self) -> bool {
        matches!(self.content, Content::Elements { .. })
            || self.children.iter().any(Node::uncacheable)
    }
}

pub fn join(path: &str, id: &str) -> String {
    if path.is_empty() {
        id.to_owned()
    } else {
        format!("{path}/{id}")
    }
}

/// A node's place on screen, in screen pixels, and the elements it drew.
#[derive(Clone, Debug)]
pub struct Placed {
    pub id: String,
    pub rect: [f32; 4],
    pub elements: std::ops::Range<usize>,
}

fn content_size(content: &Content, m: &Metrics) -> (f32, f32) {
    match content {
        Content::None | Content::Rect { .. } => (0.0, 0.0),
        Content::Text { spans, .. } => {
            // Measured as drawn: right-to-left runs reordered and Arabic
            // joined into presentation forms, whose glyphs have their own
            // widths.
            let spans: Vec<TextSpan> = spans
                .iter()
                .map(|span| TextSpan::new(span.text.clone(), span.color))
                .collect();
            let text: String = eternal_text::text::font_spans(&spans)
                .iter()
                .map(|span| span.text.as_str())
                .collect();
            (
                (m.text_width)(&text, m.font_size * m.gs) / m.gs,
                m.line_height,
            )
        }
        Content::Sprite { w, h, .. } => (*w, *h),
        Content::Elements { w, h, .. } => (*w, *h),
    }
}

/// The node's own size in GUI pixels, given the room its parent offers.
fn measure(node: &Node, m: &Metrics, room: (f32, f32)) -> (f32, f32) {
    let s = &node.style;
    let [pl, pt, pr, pb] = s.padding;
    let (cw, ch) = content_size(&node.content, m);
    let inner_room = (room.0 - pl - pr, room.1 - pt - pb);
    let (mut main, mut cross) = (0.0f32, 0.0f32);
    let mut flowing = 0;
    for child in node
        .children
        .iter()
        .filter(|c| c.style.visible && c.style.anchor.is_none())
    {
        let (w, h) = measure(child, m, inner_room);
        let (a, b) = match s.axis {
            Axis::Row => (w, h),
            Axis::Column => (h, w),
        };
        main += a;
        cross = cross.max(b);
        flowing += 1;
    }
    main += s.gap * (flowing as f32 - 1.0).max(0.0);
    let (kids_w, kids_h) = match s.axis {
        Axis::Row => (main, cross),
        Axis::Column => (cross, main),
    };
    let auto = (cw.max(kids_w) + pl + pr, ch.max(kids_h) + pt + pb);
    let pick = |size: Size, auto: f32, room: f32| match size {
        Size::Auto => auto,
        Size::Px(v) => v,
        Size::Fill => room,
    };
    (
        pick(s.width, auto.0, room.0),
        pick(s.height, auto.1, room.1),
    )
}

/// Lays `node` out in `rect` (GUI pixels) and appends what it draws.
fn lower(
    node: &Node,
    path: &str,
    rect: [f32; 4],
    m: &Metrics,
    out: &mut Vec<MenuElement>,
    placed: &mut Vec<Placed>,
) {
    if !node.style.visible {
        return;
    }
    let s = &node.style;
    let full = join(path, &node.id);
    let [x, y, w, h] = rect;
    let (x, y) = (x + s.offset.0, y + s.offset.1);
    let start = out.len();
    let gs = m.gs;
    if let Some(color) = s.background {
        out.push(MenuElement::Rect {
            x: x * gs,
            y: y * gs,
            w: w * gs,
            h: h * gs,
            corner_radius: 0.0,
            color,
        });
    }
    let [pl, pt, pr, pb] = s.padding;
    let (ix, iy) = (x + pl, y + pt);
    match &node.content {
        Content::None => {}
        Content::Text { spans, shadow } => out.push(MenuElement::McText {
            x: ix * gs,
            y: iy * gs,
            spans: spans
                .iter()
                .map(|span| TextSpan::new(span.text.clone(), span.color))
                .collect(),
            scale: m.font_size * gs,
            centered: false,
            shadow: *shadow,
        }),
        Content::Rect { color } => out.push(MenuElement::Rect {
            x: x * gs,
            y: y * gs,
            w: w * gs,
            h: h * gs,
            corner_radius: 0.0,
            color: *color,
        }),
        Content::Sprite { sprite, w, h, tint } => {
            if let Some(sprite) = sprite_by_name(sprite) {
                out.push(MenuElement::Image {
                    x: ix * gs,
                    y: iy * gs,
                    w: w * gs,
                    h: h * gs,
                    sprite,
                    tint: *tint,
                });
            }
        }
        Content::Elements { elements, .. } => {
            let at = out.len();
            out.extend(elements.0.iter().cloned());
            for element in &mut out[at..] {
                crate::edit::translate(element, ix * gs, iy * gs);
            }
        }
    }
    let inner = [ix, iy, w - pl - pr, h - pt - pb];
    let mut cursor = 0.0;
    for child in node.children.iter().filter(|c| c.style.visible) {
        let (cw, ch) = measure(child, m, (inner[2], inner[3]));
        let child_rect = if let Some(anchor) = child.style.anchor {
            let (fx, fy) = anchor.fractions();
            [
                inner[0] + (inner[2] - cw) * fx,
                inner[1] + (inner[3] - ch) * fy,
                cw,
                ch,
            ]
        } else {
            let along = |free: f32| match s.align {
                Align::Start => 0.0,
                Align::Center => free / 2.0,
                Align::End => free,
            };
            let r = match s.axis {
                Axis::Row => [inner[0] + cursor, inner[1] + along(inner[3] - ch), cw, ch],
                Axis::Column => [inner[0] + along(inner[2] - cw), inner[1] + cursor, cw, ch],
            };
            cursor += match s.axis {
                Axis::Row => cw,
                Axis::Column => ch,
            } + s.gap;
            r
        };
        lower(child, &full, child_rect, m, out, placed);
    }
    if s.scale != 1.0 {
        for element in &mut out[start..] {
            crate::edit::scale_about(element, x * gs, y * gs, s.scale);
        }
    }
    placed.push(Placed {
        id: full,
        rect: [x * gs, y * gs, w * gs * s.scale, h * gs * s.scale],
        elements: start..out.len(),
    });
}

/// GUI sprites plugins and nodes may name.
pub fn sprite_by_name(name: &str) -> Option<SpriteId> {
    Some(match name {
        "Hotbar" => SpriteId::Hotbar,
        "HotbarSelection" => SpriteId::HotbarSelection,
        "HeartFull" => SpriteId::HeartFull,
        "HeartHalf" => SpriteId::HeartHalf,
        "HeartContainer" => SpriteId::HeartContainer,
        "FoodFull" => SpriteId::FoodFull,
        "FoodHalf" => SpriteId::FoodHalf,
        "FoodEmpty" => SpriteId::FoodEmpty,
        "AirFull" => SpriteId::AirFull,
        "AirEmpty" => SpriteId::AirEmpty,
        _ => return None,
    })
}

/// A surface built as a node tree, with its last lowering kept: a frame
/// whose tree (after edits), screen size and scale are unchanged reuses it.
#[derive(Default)]
pub struct Retained {
    key: Option<u64>,
    elements: Vec<MenuElement>,
    placed: Vec<Placed>,
}

impl Retained {
    /// Applies the surface's edits to `root`, lays it out over the screen and
    /// appends its elements to `out` (marking the surface first).
    pub fn draw(&mut self, surface: &str, mut root: Node, m: &Metrics, out: &mut Vec<MenuElement>) {
        crate::frame::mark(out, surface);
        crate::edit::apply_to_tree(surface, &mut root);
        let key = (!root.uncacheable()).then(|| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            root.digest(&mut hasher);
            [m.gs, m.screen_w, m.screen_h, m.font_size, m.line_height]
                .iter()
                .for_each(|f| f.to_bits().hash(&mut hasher));
            hasher.finish()
        });
        if key.is_none() || key != self.key {
            self.elements.clear();
            self.placed.clear();
            let screen = [0.0, 0.0, m.screen_w / m.gs, m.screen_h / m.gs];
            let (w, h) = measure(&root, m, (screen[2], screen[3]));
            let rect = match root.style.anchor {
                Some(anchor) => {
                    let (fx, fy) = anchor.fractions();
                    [(screen[2] - w) * fx, (screen[3] - h) * fy, w, h]
                }
                None => [0.0, 0.0, w, h],
            };
            lower(
                &root,
                surface,
                rect,
                m,
                &mut self.elements,
                &mut self.placed,
            );
            self.key = key;
        }
        let base = out.len();
        out.extend(self.elements.iter().cloned());
        crate::frame::record_nodes(surface, &self.placed, base);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> Metrics<'static> {
        Metrics {
            gs: 2.0,
            screen_w: 800.0,
            screen_h: 600.0,
            font_size: 8.0,
            line_height: 9.0,
            text_width: &|text, size| text.len() as f32 * size * 0.75,
        }
    }

    fn line(id: &str, text: &str) -> Node {
        Node::new(id).content(Content::text(text, [1.0; 4], false))
    }

    #[test]
    fn arabic_text_is_measured_as_it_is_drawn_joined() {
        // A lam then an alef join into one ligature glyph when drawn.
        let joined = Content::text("\u{0644}\u{0627}", [1.0; 4], false);
        let (w, _) = content_size(&joined, &metrics());
        // The test width counts UTF-8 bytes: the ligature U+FEFB is 3 bytes
        // where the two letters are 4, at 16 px font over a GUI scale of 2.
        assert_eq!(w, 3.0 * 16.0 * 0.75 / 2.0);
    }

    #[test]
    fn a_column_stacks_its_children_and_an_anchor_pins_one_to_the_corner() {
        let root = Node::new("root")
            .style(|s| {
                s.width = Size::Fill;
                s.height = Size::Fill;
            })
            .child(line("a", "ab"))
            .child(line("b", "abcd"))
            .child(line("c", "x").style(|s| s.anchor = Some(Anchor::BottomRight)));
        let m = metrics();
        let (mut out, mut placed) = (Vec::new(), Vec::new());
        lower(
            &root,
            "s",
            [0.0, 0.0, 400.0, 300.0],
            &m,
            &mut out,
            &mut placed,
        );
        let rect = |id: &str| placed.iter().find(|p| p.id == id).unwrap().rect;
        assert_eq!(rect("s/root/a")[1], 0.0);
        assert_eq!(rect("s/root/b")[1], 18.0);
        // "x" is 6 GUI px wide and 9 high; pinned to 400x300's corner.
        assert_eq!(
            rect("s/root/c")[..2],
            [(400.0 - 6.0) * 2.0, (300.0 - 9.0) * 2.0]
        );
    }

    #[test]
    fn an_unchanged_tree_reuses_its_lowering() {
        let mut retained = Retained::default();
        let m = metrics();
        let tree = || Node::new("root").child(line("a", "hello"));
        let mut out = Vec::new();
        crate::frame::begin(&m);
        retained.draw("test.cache", tree(), &m, &mut out);
        let first = retained.key;
        retained.draw("test.cache", tree(), &m, &mut out);
        assert_eq!(retained.key, first);
        retained.draw(
            "test.cache",
            Node::new("root").child(line("a", "bye")),
            &m,
            &mut out,
        );
        assert_ne!(retained.key, first);
    }
}
