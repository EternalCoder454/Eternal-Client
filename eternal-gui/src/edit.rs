//! Edits: rules that change what a surface draws.
//!
//! An edit names surfaces (`hud`, `screen.*`, `debug`), a target in them and
//! an action. On a surface built as nodes the target is a node id pattern
//! (`debug/left/fps`, `debug/right/*`) and the action changes the node before
//! layout, so the rest of the surface makes room. On a surface still built as
//! elements the target matches elements by id (`hud/#12`), text, or kind,
//! and the action changes them after they are built. Every edit has an owner
//! (a plugin), and goes when its owner removes it or unloads.

use std::sync::Mutex;

use eternal_render::renderer::pipelines::menu_overlay::MenuElement;
use serde::{Deserialize, Serialize};

use crate::tree::{Color, Content, Node, SpanSpec};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// Nodes (or elements, as `surface/#index`) whose full id matches the
    /// pattern; `*` matches any run of characters.
    Id(String),
    /// Elements or nodes whose text contains this.
    Text(String),
    /// Elements of a kind: `text`, `rect`, `image`, `item`, `tooltip`.
    Kind(String),
    /// Everything on the surface.
    All,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Hide,
    /// By this many GUI pixels.
    Move {
        dx: f32,
        dy: f32,
    },
    /// About the target's own top-left corner.
    Scale(f32),
    /// Text colour, a fill's colour or a sprite's tint.
    Color(Color),
    /// Replaces the text, keeping the first colour. English is shown in the
    /// player's language where a language file has it.
    Text(String),
    /// Draws a node over the surface, placed by its own anchor and offset
    /// against the whole screen. The target is ignored.
    Insert(Node),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Edit {
    /// Which plugin made it.
    #[serde(default)]
    pub owner: String,
    /// The surfaces it applies to; `*` matches any run of characters.
    pub surface: String,
    #[serde(default = "all")]
    pub target: Target,
    pub action: Action,
}

fn all() -> Target {
    Target::All
}

static EDITS: Mutex<Vec<Edit>> = Mutex::new(Vec::new());

fn edits() -> std::sync::MutexGuard<'static, Vec<Edit>> {
    EDITS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Adds an edit; it applies from the next frame.
pub fn add(edit: Edit) {
    edits().push(edit);
}

/// Removes every edit `owner` made.
pub fn clear_owner(owner: &str) {
    edits().retain(|e| e.owner != owner);
}

/// How many edits are in force.
pub fn count() -> usize {
    edits().len()
}

/// How many edits `owner` has in force.
pub fn count_for(owner: &str) -> usize {
    edits().iter().filter(|e| e.owner == owner).count()
}

/// `*` matches any run of characters; everything else matches itself.
pub fn glob(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            let Some(r) = rest.strip_prefix(part) else {
                return false;
            };
            rest = r;
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            let Some(at) = rest.find(part) else {
                return false;
            };
            rest = &rest[at + part.len()..];
        }
    }
    true
}

fn for_surface(surface: &str) -> Vec<Edit> {
    edits()
        .iter()
        .filter(|e| glob(&e.surface, surface))
        .cloned()
        .collect()
}

/// Applies `surface`'s edits to a tree before its layout.
pub fn apply_to_tree(surface: &str, root: &mut Node) {
    let edits = for_surface(surface);
    if edits.is_empty() {
        return;
    }
    root.walk_mut(surface, &mut |id, node| {
        for edit in &edits {
            let hit = match &edit.target {
                Target::Id(pattern) => glob(pattern, id),
                Target::Text(needle) => node
                    .content
                    .plain_text()
                    .is_some_and(|t| t.contains(needle.as_str())),
                Target::Kind(kind) => match &node.content {
                    Content::Text { .. } => kind == "text",
                    Content::Rect { .. } => kind == "rect",
                    Content::Sprite { .. } => kind == "image",
                    _ => false,
                },
                Target::All => id == surface || !id.contains('/'),
            };
            if !hit {
                continue;
            }
            match &edit.action {
                Action::Hide => node.style.visible = false,
                Action::Move { dx, dy } => {
                    node.style.offset.0 += dx;
                    node.style.offset.1 += dy;
                }
                Action::Scale(s) => node.style.scale *= s,
                Action::Color(color) => match &mut node.content {
                    Content::Text { spans, .. } => spans.iter_mut().for_each(|s| s.color = *color),
                    Content::Rect { color: c } => *c = *color,
                    Content::Sprite { tint, .. } => *tint = *color,
                    _ => {
                        if node.style.background.is_some() {
                            node.style.background = Some(*color);
                        }
                    }
                },
                Action::Text(text) => {
                    if let Content::Text { spans, .. } = &mut node.content {
                        let color = spans.first().map_or([1.0; 4], |s| s.color);
                        *spans = vec![SpanSpec {
                            text: eternal_text::lang::ui_str(text).into_owned(),
                            color,
                        }];
                    }
                }
                Action::Insert(_) => {}
            }
        }
    });
}

/// Applies `surface`'s element edits to its slice of the frame. `tree`
/// surfaces took their id edits already.
pub(crate) fn apply_to_elements(
    surface: &str,
    tree: bool,
    gs: f32,
    groups: &[(String, std::ops::Range<usize>)],
    elements: &mut [MenuElement],
    hidden: &mut [bool],
) {
    let edits = for_surface(surface);
    if edits.is_empty() {
        return;
    }
    // Named groups first: an edit by a group's id acts on the group as one
    // piece (a scale about the group's corner, not each element's).
    for edit in &edits {
        let Target::Id(pattern) = &edit.target else {
            continue;
        };
        for (id, range) in groups {
            if !glob(pattern, &format!("{surface}/{id}")) {
                continue;
            }
            let corner = group_rect(&elements[range.clone()]).map(|[x, y, _, _]| (x, y));
            for i in range.clone() {
                let element = &mut elements[i];
                // A clip region belongs to whatever draws around the group.
                if matches!(
                    element,
                    MenuElement::ScissorPush { .. } | MenuElement::ScissorPop
                ) {
                    continue;
                }
                match &edit.action {
                    Action::Hide => hidden[i] = true,
                    Action::Move { dx, dy } => translate(element, dx * gs, dy * gs),
                    Action::Scale(s) => {
                        if let Some((x, y)) = corner {
                            scale_about(element, x, y, *s);
                        }
                    }
                    Action::Color(color) => set_color(element, *color),
                    Action::Text(text) => set_text(element, &eternal_text::lang::ui_str(text)),
                    Action::Insert(_) => {}
                }
            }
        }
    }
    for (i, element) in elements.iter_mut().enumerate() {
        if matches!(
            element,
            MenuElement::ScissorPush { .. } | MenuElement::ScissorPop
        ) {
            continue;
        }
        for edit in &edits {
            let hit = match &edit.target {
                Target::Id(pattern) => !tree && glob(pattern, &format!("{surface}/#{i}")),
                Target::Text(needle) => {
                    element_text(element).is_some_and(|t| t.contains(needle.as_str()))
                }
                Target::Kind(kind) => element_kind(element) == kind,
                Target::All => !tree,
            };
            if !hit {
                continue;
            }
            match &edit.action {
                Action::Hide => hidden[i] = true,
                Action::Move { dx, dy } => translate(element, dx * gs, dy * gs),
                Action::Scale(s) => {
                    if let Some([x, y, _, _]) = element_rect(element) {
                        scale_about(element, x, y, *s);
                    }
                }
                Action::Color(color) => set_color(element, *color),
                Action::Text(text) => set_text(element, &eternal_text::lang::ui_str(text)),
                Action::Insert(_) => {}
            }
        }
    }
}

/// The box around a group's elements, in screen pixels.
pub fn group_rect(elements: &[MenuElement]) -> Option<[f32; 4]> {
    let mut b: Option<[f32; 4]> = None;
    for e in elements {
        if let Some([x, y, w, h]) = element_rect(e) {
            b = Some(match b {
                None => [x, y, x + w, y + h],
                Some([a, c, d, f]) => [a.min(x), c.min(y), d.max(x + w), f.max(y + h)],
            });
        }
    }
    b.map(|[x0, y0, x1, y1]| [x0, y0, x1 - x0, y1 - y0])
}

/// Draws the nodes edits insert on `surface`.
pub(crate) fn insert_nodes(surface: &str, m: &crate::Metrics, out: &mut Vec<MenuElement>) {
    let edits = for_surface(surface);
    for edit in edits {
        if let Action::Insert(node) = edit.action {
            let mut retained = crate::tree::Retained::default();
            let mut scratch = Vec::new();
            retained.draw(&format!("{surface}.{}", edit.owner), node, m, &mut scratch);
            out.append(&mut scratch);
        }
    }
}

/// The kind name edits match.
pub fn element_kind(element: &MenuElement) -> &'static str {
    use MenuElement as E;
    match element {
        E::Text { .. }
        | E::TextSpans { .. }
        | E::TextFlat { .. }
        | E::McText { .. }
        | E::McTextRotated { .. }
        | E::Icon { .. } => "text",
        E::Rect { .. } | E::GradientRect { .. } | E::FrostedRect { .. } => "rect",
        E::Image { .. }
        | E::ImageInvert { .. }
        | E::SubImage { .. }
        | E::NineSlice { .. }
        | E::TiledImage { .. } => "image",
        E::ItemIcon { .. } | E::ItemCooldown { .. } => "item",
        E::Tooltip { .. }
        | E::TooltipLines { .. }
        | E::BundleTooltip { .. }
        | E::ShulkerTooltip { .. } => "tooltip",
        _ => "other",
    }
}

fn spans_text(spans: &[eternal_text::text_span::TextSpan]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

/// The text an element draws, if any.
pub fn element_text(element: &MenuElement) -> Option<String> {
    use MenuElement as E;
    match element {
        E::Text { text, .. } | E::TextFlat { text, .. } | E::Tooltip { text, .. } => {
            Some(text.clone())
        }
        E::TextSpans { spans, .. } | E::McText { spans, .. } | E::McTextRotated { spans, .. } => {
            Some(spans_text(spans))
        }
        _ => None,
    }
}

/// An element's top-left corner and size in screen pixels, where it has a
/// place (text has no size here: 0 by 0).
pub fn element_rect(element: &MenuElement) -> Option<[f32; 4]> {
    use MenuElement as E;
    Some(match element {
        E::Rect { x, y, w, h, .. }
        | E::GradientRect { x, y, w, h, .. }
        | E::Image { x, y, w, h, .. }
        | E::ImageInvert { x, y, w, h, .. }
        | E::SubImage { x, y, w, h, .. }
        | E::NineSlice { x, y, w, h, .. }
        | E::TiledImage { x, y, w, h, .. }
        | E::ItemIcon { x, y, w, h, .. } => [*x, *y, *w, *h],
        E::Text { x, y, .. }
        | E::TextSpans { x, y, .. }
        | E::TextFlat { x, y, .. }
        | E::McText { x, y, .. }
        | E::McTextRotated { x, y, .. }
        | E::Icon { x, y, .. }
        | E::ItemCooldown { x, y, .. }
        | E::Tooltip { x, y, .. } => [*x, *y, 0.0, 0.0],
        _ => return None,
    })
}

fn position(element: &mut MenuElement) -> Option<(&mut f32, &mut f32)> {
    use MenuElement as E;
    match element {
        E::Rect { x, y, .. }
        | E::GradientRect { x, y, .. }
        | E::Image { x, y, .. }
        | E::ImageInvert { x, y, .. }
        | E::SubImage { x, y, .. }
        | E::NineSlice { x, y, .. }
        | E::TiledImage { x, y, .. }
        | E::ItemIcon { x, y, .. }
        | E::Text { x, y, .. }
        | E::TextSpans { x, y, .. }
        | E::TextFlat { x, y, .. }
        | E::McText { x, y, .. }
        | E::McTextRotated { x, y, .. }
        | E::Icon { x, y, .. }
        | E::ItemCooldown { x, y, .. }
        | E::Tooltip { x, y, .. }
        | E::ScissorPush { x, y, .. } => Some((x, y)),
        _ => None,
    }
}

/// Moves an element by screen pixels.
pub fn translate(element: &mut MenuElement, dx: f32, dy: f32) {
    if let MenuElement::McTextRotated { pivot, .. } = element {
        pivot.0 += dx;
        pivot.1 += dy;
    }
    if let Some((x, y)) = position(element) {
        *x += dx;
        *y += dy;
    }
}

/// Grows an element `s` times about the screen point `(ox, oy)`.
pub fn scale_about(element: &mut MenuElement, ox: f32, oy: f32, s: f32) {
    use MenuElement as E;
    if let Some((x, y)) = position(element) {
        *x = ox + (*x - ox) * s;
        *y = oy + (*y - oy) * s;
    }
    match element {
        E::Rect { w, h, .. }
        | E::GradientRect { w, h, .. }
        | E::Image { w, h, .. }
        | E::ImageInvert { w, h, .. }
        | E::SubImage { w, h, .. }
        | E::NineSlice { w, h, .. }
        | E::TiledImage { w, h, .. }
        | E::ItemIcon { w, h, .. }
        | E::ScissorPush { w, h, .. } => {
            *w *= s;
            *h *= s;
        }
        E::Text { scale, .. }
        | E::TextSpans { scale, .. }
        | E::TextFlat { scale, .. }
        | E::McText { scale, .. }
        | E::McTextRotated { scale, .. }
        | E::Icon { scale, .. }
        | E::ItemCooldown { scale, .. }
        | E::Tooltip { scale, .. } => *scale *= s,
        _ => {}
    }
}

fn set_color(element: &mut MenuElement, color: Color) {
    use MenuElement as E;
    match element {
        E::Rect { color: c, .. }
        | E::Text { color: c, .. }
        | E::TextFlat { color: c, .. }
        | E::Icon { color: c, .. } => *c = color,
        E::GradientRect {
            color_top,
            color_bottom,
            ..
        } => {
            *color_top = color;
            *color_bottom = color;
        }
        E::Image { tint, .. }
        | E::ImageInvert { tint, .. }
        | E::SubImage { tint, .. }
        | E::NineSlice { tint, .. }
        | E::TiledImage { tint, .. }
        | E::ItemIcon { tint, .. } => *tint = color,
        E::TextSpans { spans, .. } | E::McText { spans, .. } | E::McTextRotated { spans, .. } => {
            spans.iter_mut().for_each(|s| s.color = color);
        }
        _ => {}
    }
}

fn set_text(element: &mut MenuElement, text: &str) {
    use MenuElement as E;
    match element {
        E::Text { text: t, .. } | E::TextFlat { text: t, .. } | E::Tooltip { text: t, .. } => {
            *t = text.to_owned();
        }
        E::TextSpans { spans, .. } | E::McText { spans, .. } | E::McTextRotated { spans, .. } => {
            if let Some(first) = spans.first().cloned() {
                *spans = vec![eternal_text::text_span::TextSpan {
                    text: text.to_owned(),
                    ..first
                }];
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Content;

    #[test]
    fn globs_match_runs_of_characters() {
        assert!(glob("debug/left/*", "debug/left/fps"));
        assert!(glob("screen.*", "screen.pause"));
        assert!(glob("*fps*", "debug/left/fps_lows"));
        assert!(!glob("debug/right/*", "debug/left/fps"));
        assert!(glob("hud", "hud"));
        assert!(!glob("hud", "hud.voice"));
    }

    #[test]
    fn a_tree_edit_hides_moves_and_retexts_nodes_by_id() {
        let owner = "test.tree_edit";
        let surface = "test.tree_edit_surface";
        for (target, action) in [
            ("*/a", Action::Hide),
            ("*/b", Action::Move { dx: 3.0, dy: 4.0 }),
            ("*/c", Action::Text("changed".to_owned())),
        ] {
            add(Edit {
                owner: owner.to_owned(),
                surface: surface.to_owned(),
                target: Target::Id(target.to_owned()),
                action,
            });
        }
        let mut root = Node::new("root")
            .child(Node::new("a"))
            .child(Node::new("b"))
            .child(Node::new("c").content(Content::text("before", [1.0; 4], false)));
        apply_to_tree(surface, &mut root);
        assert!(!root.children[0].style.visible);
        assert_eq!(root.children[1].style.offset, (3.0, 4.0));
        assert_eq!(root.children[2].content.plain_text().unwrap(), "changed");
        clear_owner(owner);
        assert!(for_surface(surface).is_empty());
    }

    #[test]
    fn an_element_edit_finds_text_and_moves_it_in_screen_pixels() {
        let owner = "test.element_edit";
        let surface = "test.element_surface";
        add(Edit {
            owner: owner.to_owned(),
            surface: surface.to_owned(),
            target: Target::Text("FPS".to_owned()),
            action: Action::Move { dx: 10.0, dy: 0.0 },
        });
        add(Edit {
            owner: owner.to_owned(),
            surface: surface.to_owned(),
            target: Target::Kind("rect".to_owned()),
            action: Action::Hide,
        });
        let mut elements = vec![
            MenuElement::Text {
                x: 1.0,
                y: 2.0,
                text: "120 FPS".to_owned(),
                scale: 16.0,
                color: [1.0; 4],
                centered: false,
            },
            MenuElement::Rect {
                x: 0.0,
                y: 0.0,
                w: 5.0,
                h: 5.0,
                corner_radius: 0.0,
                color: [0.0; 4],
            },
        ];
        let mut hidden = vec![false; 2];
        apply_to_elements(surface, false, 2.0, &[], &mut elements, &mut hidden);
        assert_eq!(element_rect(&elements[0]).unwrap()[0], 21.0);
        assert_eq!(hidden, [false, true]);
        clear_owner(owner);
    }

    #[test]
    fn a_group_scales_about_its_own_corner_and_hides_as_one() {
        let owner = "test-group";
        let surface = "test.group";
        let rect = |x: f32| MenuElement::Rect {
            x,
            y: 10.0,
            w: 4.0,
            h: 4.0,
            corner_radius: 0.0,
            color: [1.0; 4],
        };
        for edit in [
            Edit {
                owner: owner.into(),
                surface: surface.into(),
                target: Target::Id("test.group/bar".into()),
                action: Action::Scale(2.0),
            },
            Edit {
                owner: owner.into(),
                surface: surface.into(),
                target: Target::Id("*/gone".into()),
                action: Action::Hide,
            },
        ] {
            add(edit);
        }
        let mut elements = vec![rect(0.0), rect(10.0), rect(20.0), rect(30.0)];
        let mut hidden = vec![false; 4];
        let groups = vec![("bar".to_owned(), 1..3), ("gone".to_owned(), 3..4)];
        apply_to_elements(surface, false, 1.0, &groups, &mut elements, &mut hidden);
        // The group's corner is (10, 10): the first stays, the second doubles
        // its offset.
        assert_eq!(element_rect(&elements[0]).unwrap(), [0.0, 10.0, 4.0, 4.0]);
        assert_eq!(element_rect(&elements[1]).unwrap(), [10.0, 10.0, 8.0, 8.0]);
        assert_eq!(element_rect(&elements[2]).unwrap(), [30.0, 10.0, 8.0, 8.0]);
        assert_eq!(hidden, [false, false, false, true]);
        clear_owner(owner);
    }
}
