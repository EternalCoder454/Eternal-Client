//! One frame's surfaces: where each part of the interface starts in the
//! element list, the nodes tree surfaces placed, and the pass that applies
//! edits to the parts still built as elements.

use std::cell::RefCell;

use eternal_render::renderer::pipelines::menu_overlay::MenuElement;
use serde::Serialize;

use crate::tree::Placed;

/// What layout reads of the screen and the font.
#[derive(Clone, Copy)]
pub struct Metrics<'a> {
    /// The GUI scale: screen pixels per GUI pixel.
    pub gs: f32,
    pub screen_w: f32,
    pub screen_h: f32,
    /// The font's size and line height in GUI pixels (8 and 9).
    pub font_size: f32,
    pub line_height: f32,
    /// A string's width in screen pixels at a font size in screen pixels.
    pub text_width: &'a dyn Fn(&str, f32) -> f32,
}

#[derive(Default)]
struct Frame {
    gs: f32,
    screen: (f32, f32),
    /// Where each surface starts, in order.
    marks: Vec<(usize, String)>,
    /// Named groups inside element surfaces (`hud/hotbar`): where each
    /// starts; it runs to the next group or surface mark. An empty name
    /// ends a group without starting one.
    groups: Vec<(usize, String)>,
    /// Nodes tree surfaces placed: surface, node, element range.
    nodes: Vec<(String, Placed)>,
    /// Surfaces seen last frame, and their nodes, for plugins to look up.
    last: Vec<SurfaceInfo>,
}

thread_local! {
    static FRAME: RefCell<Frame> = RefCell::new(Frame::default());
}

/// A surface as plugins see it: its name and the ids of its nodes, or of its
/// elements (`surface/#index`) where it is still built as elements.
#[derive(Clone, Debug, Serialize)]
pub struct SurfaceInfo {
    pub name: String,
    pub nodes: Vec<NodeInfo>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NodeInfo {
    pub id: String,
    /// GUI pixels: x, y, width, height.
    pub rect: [f32; 4],
    pub text: Option<String>,
}

/// Starts a frame's element list.
pub fn begin(m: &crate::Metrics) {
    FRAME.with_borrow_mut(|f| {
        f.gs = m.gs;
        f.screen = (m.screen_w, m.screen_h);
        f.marks.clear();
        f.groups.clear();
        f.nodes.clear();
    });
}

/// Marks where `surface`'s elements start: everything appended from here
/// until the next mark belongs to it.
pub fn mark(elements: &[MenuElement], surface: &str) {
    let at = elements.len();
    FRAME.with_borrow_mut(|f| {
        // A list cut short (a screen that covers everything clears it)
        // drops the surfaces that were cut.
        f.marks.retain(|(m, _)| *m <= at);
        f.marks.push((at, surface.to_owned()));
    });
}

/// Names the elements appended from here, until the next group or surface,
/// as one part of the current surface (`hotbar` gives `hud/hotbar`), so
/// edits can hide, move or scale it as a whole. Ids may nest with `/`.
pub fn group(elements: &[MenuElement], id: &str) {
    let at = elements.len();
    FRAME.with_borrow_mut(|f| {
        f.groups.retain(|(g, _)| *g <= at);
        if let Some(last) = f.groups.last_mut()
            && last.0 == at
        {
            last.1 = id.to_owned();
        } else {
            f.groups.push((at, id.to_owned()));
        }
    });
}

/// A label as a group id: the text before any `:`, lowercased, with runs of
/// other characters as `_` (`Render Distance: 12` gives `render_distance`).
pub fn slug(label: &str) -> String {
    let label = label.split(':').next().unwrap_or(label);
    let mut out = String::new();
    for c in label.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_matches('_');
    if out.is_empty() {
        "unnamed".to_owned()
    } else {
        out.chars().take(40).collect()
    }
}

/// Ends the current group: what follows belongs to the surface alone.
pub fn group_end(elements: &[MenuElement]) {
    group(elements, "");
}

/// A surface's groups, as (id, range within the surface).
fn groups_in(
    groups: &[(usize, String)],
    marks: &[(usize, String)],
    range: &std::ops::Range<usize>,
) -> Vec<(String, std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let inside: Vec<&(usize, String)> =
        groups.iter().filter(|(at, _)| range.contains(at)).collect();
    for (i, (at, id)) in inside.iter().enumerate() {
        let mut end = inside.get(i + 1).map_or(range.end, |(next, _)| *next);
        // A surface mark inside the range can't happen (ranges split at
        // marks), but a later mark bounds the last group all the same.
        if let Some((m, _)) = marks.iter().find(|(m, _)| *m > *at && *m < end) {
            end = *m;
        }
        if !id.is_empty() && end > *at {
            out.push((id.clone(), at - range.start..end - range.start));
        }
    }
    out
}

pub(crate) fn record_nodes(surface: &str, placed: &[Placed], base: usize) {
    FRAME.with_borrow_mut(|f| {
        for p in placed {
            let mut p = p.clone();
            p.elements = p.elements.start + base..p.elements.end + base;
            f.nodes.push((surface.to_owned(), p));
        }
    });
}

/// The surfaces last frame drew, for plugins discovering what to edit.
pub fn surfaces() -> Vec<SurfaceInfo> {
    FRAME.with_borrow(|f| f.last.clone())
}

/// Each surface's element range, from the marks.
fn ranges(marks: &[(usize, String)], len: usize) -> Vec<(String, std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let mut marks = marks.to_vec();
    marks.sort_by_key(|(at, _)| *at);
    if marks.first().is_none_or(|(at, _)| *at > 0) {
        marks.insert(0, (0, "world".to_owned()));
    }
    for (i, (at, name)) in marks.iter().enumerate() {
        let end = marks.get(i + 1).map_or(len, |(next, _)| *next).min(len);
        if end > *at {
            out.push((name.clone(), *at..end));
        }
    }
    out
}

/// Ends the frame: applies the edits to surfaces built as elements, draws
/// inserted nodes, and keeps what was drawn for [`surfaces`].
pub fn finish(elements: &mut Vec<MenuElement>, m: &crate::Metrics) {
    let (marks, nodes, groups) =
        FRAME.with_borrow(|f| (f.marks.clone(), f.nodes.clone(), f.groups.clone()));
    let ranges = ranges(&marks, elements.len());
    let gs = m.gs.max(f32::EPSILON);

    // What plugins can look up next frame, before anything moves.
    let last = ranges
        .iter()
        .map(|(surface, range)| {
            let tree: Vec<NodeInfo> = nodes
                .iter()
                .filter(|(s, _)| s == surface)
                .map(|(_, p)| NodeInfo {
                    id: p.id.clone(),
                    rect: p.rect.map(|v| v / gs),
                    text: p
                        .elements
                        .clone()
                        .filter_map(|i| elements.get(i).and_then(crate::edit::element_text))
                        .next(),
                })
                .collect();
            let nodes = if tree.is_empty() {
                let groups = groups_in(&groups, &marks, range);
                let group_infos = groups.iter().filter_map(|(id, r)| {
                    let rect = crate::edit::group_rect(&elements[range.start..][r.clone()])?;
                    Some(NodeInfo {
                        id: format!("{surface}/{id}"),
                        rect: rect.map(|v| v / gs),
                        text: elements[range.start..][r.clone()]
                            .iter()
                            .find_map(crate::edit::element_text),
                    })
                });
                group_infos
                    .collect::<Vec<_>>()
                    .into_iter()
                    .chain(
                        elements[range.clone()]
                            .iter()
                            .enumerate()
                            .filter_map(|(i, e)| {
                                let rect = crate::edit::element_rect(e)?;
                                Some(NodeInfo {
                                    id: format!("{surface}/#{i}"),
                                    rect: rect.map(|v| v / gs),
                                    text: crate::edit::element_text(e),
                                })
                            }),
                    )
                    .collect()
            } else {
                tree
            };
            SurfaceInfo {
                name: surface.clone(),
                nodes,
            }
        })
        .collect();
    FRAME.with_borrow_mut(|f| f.last = last);

    let mut hidden = vec![false; elements.len()];
    for (surface, range) in &ranges {
        let tree = nodes.iter().any(|(s, _)| s == surface);
        let groups = groups_in(&groups, &marks, range);
        crate::edit::apply_to_elements(
            surface,
            tree,
            gs,
            &groups,
            &mut elements[range.clone()],
            &mut hidden[range.clone()],
        );
    }
    let mut inserted = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (surface, _) in &ranges {
        if seen.insert(surface.as_str()) {
            crate::edit::insert_nodes(surface, m, &mut inserted);
        }
    }
    if hidden.iter().any(|h| *h) {
        let mut i = 0;
        elements.retain(|_| {
            let keep = !hidden[i];
            i += 1;
            keep
        });
    }
    elements.extend(inserted);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmarked_elements_belong_to_the_world_and_marks_split_the_rest() {
        let marks = vec![(2, "hud".to_owned()), (5, "debug".to_owned())];
        let r = ranges(&marks, 7);
        assert_eq!(
            r,
            vec![
                ("world".to_owned(), 0..2),
                ("hud".to_owned(), 2..5),
                ("debug".to_owned(), 5..7),
            ]
        );
    }
}
