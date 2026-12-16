//! Eternal: the pause menu's Advancements and Statistics screens, which
//! Pomme showed as disabled buttons.
//!
//! Advancements is laid out as the Better Advancements mod lays out
//! vanilla's: a window filling the screen with a tab per root, the tree
//! dragged around inside, lines and frames lit once obtained, and on hover
//! the title, description, a progress bar and the criteria done and left.
//! Statistics asks the server for the player's statistics
//! (`ClientCommand::RequestStats`); `ui::stats_layout` lays them out.

use std::collections::HashMap;

use eternal_net_client::net::stats_wire::Stat;
use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, SpriteId, TooltipLine};
use eternal_text::text_span::TextSpan;

use super::common::{self, rgb};
use crate::ui::toast::{AdvancementFrame, AdvancementStore};

/// Vanilla `AdvancementsScreen`'s window, its inside, and a tab.
/// The window's smallest size, vanilla's.
const WINDOW_W: f32 = 252.0;
const WINDOW_H: f32 = 140.0;
const INSIDE_X: f32 = 9.0;
const INSIDE_Y: f32 = 18.0;
const TAB_W: f32 = 28.0;
const TAB_H: f32 = 32.0;
/// `AdvancementWidget`'s grid: 28 by 27 per position unit, 26px frames.
const GRID_X: f32 = 28.0;
const GRID_Y: f32 = 27.0;
const FRAME: f32 = 26.0;

const WHITE: [f32; 4] = rgb(0xFFFFFF);
const GREY: [f32; 4] = rgb(0xA0A0A0);
const DARK_GREY: [f32; 4] = rgb(0x404040);
const GREEN: [f32; 4] = rgb(0x55FF55);
const PURPLE: [f32; 4] = rgb(0xFF55FF);
const YELLOW: [f32; 4] = rgb(0xFFFF55);
const RED: [f32; 4] = rgb(0xFF5555);

/// What a screen asks of the pause menu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProgressAction {
    None,
    Back,
}

/// The input a screen reads this frame, in screen pixels.
pub struct ProgressInput<'a> {
    pub cursor: (f32, f32),
    pub clicked: bool,
    pub held: bool,
    pub scroll: f32,
    pub text_width: &'a dyn Fn(&str, f32) -> f32,
}

/// The screens' state, kept while in game.
#[derive(Default)]
pub struct ProgressState {
    stats: super::stats_layout::StatMap,
    /// Whether the server answered since Statistics last asked.
    stats_received: bool,
    tab: usize,
    /// Each tab's scroll, by its root's id.
    pan: HashMap<String, (f32, f32)>,
    drag_from: Option<(f32, f32)>,
    /// Eternal: the Statistics screen's tab, sorts and scroll.
    stats_view: super::stats_layout::StatsView,
}

impl ProgressState {
    /// `ClientboundAwardStatsPacket`: the values given replace the old.
    pub fn apply_stats(&mut self, stats: Vec<Stat>) {
        for stat in stats {
            self.stats.insert((stat.kind, stat.entry), stat.value);
        }
        self.stats_received = true;
        self.stats_view.invalidate();
    }

    /// Statistics opens: its numbers are asked for again.
    pub fn request_stats(&mut self) {
        self.stats_received = false;
        self.stats_view.opened();
    }
}

/// A vanilla string, or its English where the language lacks it.
fn translate(key: &str) -> &'static str {
    if let Some(s) = eternal_text::lang::translate(key) {
        return s;
    }
    match key {
        "gui.advancements" => "Advancements",
        "advancements.empty" => "There doesn't seem to be anything here...",
        "gui.stats" => "Statistics",
        _ => "Retrieving statistics...",
    }
}

fn text(elements: &mut Vec<MenuElement>, x: f32, y: f32, s: &str, color: [f32; 4], gs: f32) {
    elements.push(MenuElement::Text {
        x,
        y,
        text: s.to_owned(),
        scale: common::FONT_SIZE * gs,
        color,
        centered: false,
    });
}

/// A dark grey window label, without a shadow.
fn flat(elements: &mut Vec<MenuElement>, x: f32, y: f32, s: &str, gs: f32) {
    elements.push(MenuElement::TextFlat {
        x,
        y,
        text: s.to_owned(),
        scale: common::FONT_SIZE * gs,
        color: DARK_GREY,
    });
}

fn rect(elements: &mut Vec<MenuElement>, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
    elements.push(MenuElement::Rect {
        x,
        y,
        w,
        h,
        corner_radius: 0.0,
        color,
    });
}

fn item(elements: &mut Vec<MenuElement>, name: &str, x: f32, y: f32, size: f32) {
    elements.push(MenuElement::ItemIcon {
        x,
        y,
        w: size,
        h: size,
        item_name: name.to_owned(),
        item_stack: None,
        owner: None,
        item_tints: Vec::new(),
        tint: [1.0; 4],
    });
}

fn plain(spans: &[TextSpan]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

/// Greedy word wrap of `s` to `width` screen px.
fn wrap(s: &str, width: f32, scale: f32, text_width: &dyn Fn(&str, f32) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && text_width(&candidate, scale) > width {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// The roots that start a tab, in a stable order.
fn roots(store: &AdvancementStore) -> Vec<&str> {
    let mut roots: Vec<&str> = store
        .all()
        .iter()
        .filter(|(_, a)| a.parent.is_none() && a.display.is_some())
        .map(|(id, _)| id.as_str())
        .collect();
    // Vanilla's own tabs first, in their order, then the rest by id.
    let order = |id: &str| match id {
        "minecraft:story/root" => 0,
        "minecraft:nether/root" => 1,
        "minecraft:end/root" => 2,
        "minecraft:adventure/root" => 3,
        "minecraft:husbandry/root" => 4,
        _ => 5,
    };
    roots.sort_by(|a, b| order(a).cmp(&order(b)).then(a.cmp(b)));
    roots
}

/// Eternal: the tab `root` is, among `roots`.
fn tab_position(roots: &[&str], root: &str) -> Option<usize> {
    roots.iter().position(|r| *r == root)
}

impl ProgressState {
    /// Eternal: `ClientboundSelectAdvancementsTabPacket`: focus the tab whose
    /// root is `root`; whether it exists yet.
    pub fn select_root(&mut self, store: &AdvancementStore, root: &str) -> bool {
        match tab_position(&roots(store), root) {
            Some(i) => {
                self.tab = i;
                true
            }
            None => false,
        }
    }
}

/// The root an advancement's tree grows from.
fn root_of<'a>(store: &'a AdvancementStore, mut id: &'a str) -> &'a str {
    for _ in 0..256 {
        match store.all().get(id).and_then(|a| a.parent.as_deref()) {
            Some(parent) => id = parent,
            None => break,
        }
    }
    id
}

/// Whether an advancement shows: hidden ones once obtained, as vanilla's
/// do once they or a child are.
fn shown(store: &AdvancementStore, id: &str) -> bool {
    match store.all().get(id).and_then(|a| a.display.as_ref()) {
        Some(display) => !display.hidden || store.done(id),
        None => false,
    }
}

fn frame_index(frame: AdvancementFrame) -> u8 {
    match frame {
        AdvancementFrame::Task => 0,
        AdvancementFrame::Goal => 1,
        AdvancementFrame::Challenge => 2,
    }
}

/// A window panel as vanilla's GUI draws one: black edge, light face, white
/// highlight above and left, grey shadow below and right.
fn panel(elements: &mut Vec<MenuElement>, x: f32, y: f32, w: f32, h: f32, gs: f32) {
    rect(elements, x + gs, y, w - 2.0 * gs, h, rgb(0x000000));
    rect(elements, x, y + gs, w, h - 2.0 * gs, rgb(0x000000));
    rect(
        elements,
        x + gs,
        y + gs,
        w - 2.0 * gs,
        h - 2.0 * gs,
        rgb(0xC6C6C6),
    );
    rect(elements, x + gs, y + gs, w - 3.0 * gs, 2.0 * gs, WHITE);
    rect(elements, x + gs, y + gs, 2.0 * gs, h - 3.0 * gs, WHITE);
    rect(
        elements,
        x + 2.0 * gs,
        y + h - 3.0 * gs,
        w - 3.0 * gs,
        2.0 * gs,
        rgb(0x555555),
    );
    rect(
        elements,
        x + w - 3.0 * gs,
        y + 2.0 * gs,
        2.0 * gs,
        h - 3.0 * gs,
        rgb(0x555555),
    );
}

/// A criterion's name: what it names translated where it's a biome, mob,
/// block or item, else its id in words.
fn criterion_name(id: &str) -> String {
    let bare = id.rsplit(':').next().unwrap_or(id);
    for key in ["biome", "entity", "block", "item"] {
        if let Some(name) = eternal_text::lang::translate(&format!("{key}.minecraft.{bare}")) {
            return name.to_owned();
        }
    }
    let mut out = String::new();
    for word in bare.split(['_', '/']) {
        if !out.is_empty() {
            out.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

/// The most criteria a tooltip lists in each of its two groups.
const MAX_CRITERIA: usize = 10;

/// The Advancements screen, laid out as the Better Advancements mod lays
/// out vanilla's: the window fills the screen, a line lights once the
/// advancement it leads to is done, and hovering shows progress and which
/// criteria are done and which remain.
pub fn build_advancements(
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    input: &ProgressInput,
    store: &AdvancementStore,
    state: &mut ProgressState,
) -> ProgressAction {
    elements.push(MenuElement::BlurBackground);
    // The window: the screen less a margin, room for tabs above and Done
    // below.
    let (gw, gh) = ((sw / gs).floor(), (sh / gs).floor());
    let margin = 12.0;
    let win_w = (gw - margin * 2.0).max(WINDOW_W);
    let win_h = (gh - TAB_H - 4.0 - 30.0).max(WINDOW_H);
    let ox = ((gw - win_w) / 2.0).floor() * gs;
    let oy = (TAB_H - 2.0) * gs;
    let (w, h) = (win_w * gs, win_h * gs);
    let inside_w = win_w - INSIDE_X * 2.0;
    let inside_h = win_h - INSIDE_Y - INSIDE_X;
    let roots = roots(store);
    state.tab = state.tab.min(roots.len().saturating_sub(1));
    let (cx, cy) = input.cursor;

    // Tabs above the window, as many as fit; the chosen one in front.
    let max_tabs = (win_w / TAB_W).floor() as usize;
    let mut tab_hover = None;
    for (i, root) in roots.iter().enumerate().take(max_tabs) {
        let tx = ox + i as f32 * TAB_W * gs;
        let ty = oy - (TAB_H - 4.0) * gs;
        let selected = i == state.tab;
        let hovered = cx >= tx && cx < tx + TAB_W * gs && cy >= ty && cy < oy;
        if hovered {
            tab_hover = Some(*root);
            if input.clicked {
                state.tab = i;
            }
        }
        elements.push(MenuElement::Image {
            x: tx,
            y: ty,
            w: TAB_W * gs,
            h: TAB_H * gs,
            sprite: SpriteId::AdvancementTab(selected),
            tint: [1.0; 4],
        });
        if let Some(display) = store.all().get(*root).and_then(|a| a.display.as_ref())
            && let Some(icon) = &display.icon_item
        {
            item(elements, icon, tx + 6.0 * gs, ty + 9.0 * gs, 16.0 * gs);
        }
    }

    panel(elements, ox, oy, w, h, gs);
    let (ix, iy) = (ox + INSIDE_X * gs, oy + INSIDE_Y * gs);
    let (iw, ih) = (inside_w * gs, inside_h * gs);
    rect(
        elements,
        ix - gs,
        iy - gs,
        iw + 2.0 * gs,
        ih + 2.0 * gs,
        rgb(0x373737),
    );
    rect(elements, ix, iy, iw, ih, rgb(0x1E1E1E));
    let mut hovered_node = None;
    let mut tab_progress = (0, 0);
    if let Some(root) = roots.get(state.tab).copied() {
        let nodes: Vec<(&str, f32, f32)> = store
            .all()
            .iter()
            .filter(|(id, _)| root_of(store, id) == root && shown(store, id))
            .filter_map(|(id, a)| {
                let d = a.display.as_ref()?;
                Some((id.as_str(), d.x * GRID_X, d.y * GRID_Y))
            })
            .collect();
        tab_progress = (
            nodes.iter().filter(|(id, _, _)| store.done(id)).count(),
            store
                .all()
                .iter()
                .filter(|(id, a)| a.display.is_some() && root_of(store, id) == root)
                .count(),
        );
        let min_x = nodes.iter().map(|n| n.1).fold(f32::MAX, f32::min);
        let max_x = nodes.iter().map(|n| n.1 + GRID_X).fold(f32::MIN, f32::max);
        let min_y = nodes.iter().map(|n| n.2).fold(f32::MAX, f32::min);
        let max_y = nodes.iter().map(|n| n.2 + GRID_Y).fold(f32::MIN, f32::max);
        // Scroll limits, centred where the tree fits.
        let bounds = |pan: (f32, f32)| {
            let clamp = |v: f32, min: f32, max: f32, view: f32| {
                if max - min <= view - 8.0 {
                    ((view - (max + min)) / 2.0).floor()
                } else {
                    v.clamp(view - max - 4.0, 4.0 - min)
                }
            };
            (
                clamp(pan.0, min_x, max_x, inside_w),
                clamp(pan.1, min_y, max_y, inside_h),
            )
        };
        let mut pan = bounds(*state.pan.get(root).unwrap_or(&(4.0 - min_x, 4.0 - min_y)));
        let inside = cx >= ix && cx < ix + iw && cy >= iy && cy < iy + ih;
        if input.held {
            if let Some(from) = state.drag_from {
                pan = bounds((pan.0 + (cx - from.0) / gs, pan.1 + (cy - from.1) / gs));
                state.drag_from = Some((cx, cy));
            } else if inside && input.clicked {
                state.drag_from = Some((cx, cy));
            }
        } else {
            state.drag_from = None;
        }
        if inside && input.scroll != 0.0 {
            pan = bounds((pan.0, pan.1 + input.scroll * 16.0));
        }
        state.pan.insert(root.to_owned(), pan);

        elements.push(MenuElement::ScissorPush {
            x: ix,
            y: iy,
            w: iw,
            h: ih,
        });
        let at = |x: f32, y: f32| {
            (
                ix + ((x + pan.0) * gs).round(),
                iy + ((y + pan.1) * gs).round(),
            )
        };
        // Connections first: across from the parent to half way, along,
        // then across to the child. Lit once the child is done.
        let positions: HashMap<&str, (f32, f32)> =
            nodes.iter().map(|(id, x, y)| (*id, (*x, *y))).collect();
        for outline in [true, false] {
            for (id, x, y) in &nodes {
                let Some(parent) = store.all().get(*id).and_then(|a| a.parent.as_deref()) else {
                    continue;
                };
                let Some(&(px, py)) = positions.get(parent) else {
                    continue;
                };
                let (pcx, pcy) = at(px + 13.0, py + 13.0);
                let (ccx, ccy) = at(x + 13.0, y + 13.0);
                let mid = at(x - 2.0, 0.0).0.min(pcx.max(ccx)).max(pcx.min(ccx));
                let (t, color) = match (outline, store.done(id)) {
                    (true, _) => (3.0 * gs, rgb(0x000000)),
                    (false, true) => (gs, WHITE),
                    (false, false) => (gs, rgb(0x5A5A5A)),
                };
                let half = (t - gs) / 2.0;
                let hline = |e: &mut Vec<MenuElement>, a: f32, b: f32, y: f32| {
                    rect(e, a.min(b) - half, y - half, (a - b).abs() + t, t, color);
                };
                hline(elements, pcx, mid, pcy);
                rect(
                    elements,
                    mid - half,
                    pcy.min(ccy) - half,
                    t,
                    (pcy - ccy).abs() + t,
                    color,
                );
                hline(elements, mid, ccx, ccy);
            }
        }
        for (id, x, y) in &nodes {
            let Some(display) = store.all().get(*id).and_then(|a| a.display.as_ref()) else {
                continue;
            };
            let (nx, ny) = at(*x, *y);
            let done = store.done(id);
            elements.push(MenuElement::Image {
                x: nx,
                y: ny,
                w: FRAME * gs,
                h: FRAME * gs,
                sprite: SpriteId::AdvancementFrame(frame_index(display.frame) * 2 + u8::from(done)),
                tint: [1.0; 4],
            });
            if let Some(icon) = &display.icon_item {
                item(elements, icon, nx + 5.0 * gs, ny + 5.0 * gs, 16.0 * gs);
            }
            // Scripts hover an advancement by its title.
            #[cfg(feature = "test-harness")]
            crate::ui::harness_buttons::note(
                &plain(&display.title),
                [nx, ny, FRAME * gs, FRAME * gs],
            );
            if inside
                && state.drag_from.is_none()
                && cx >= nx
                && cx < nx + FRAME * gs
                && cy >= ny
                && cy < ny + FRAME * gs
            {
                hovered_node = Some(*id);
            }
        }
        elements.push(MenuElement::ScissorPop);
    }

    // The title, and the tab's progress on the right.
    let title = match roots
        .get(state.tab)
        .and_then(|r| store.all().get(*r))
        .and_then(|a| a.display.as_ref())
    {
        Some(display) => plain(&display.title),
        None => translate("gui.advancements").to_owned(),
    };
    let fs = common::FONT_SIZE * gs;
    // Window labels are flat, as vanilla's: no shadow on the light panel.
    flat(elements, ox + 8.0 * gs, oy + 6.0 * gs, &title, gs);
    if tab_progress.1 > 0 {
        let (met, of) = tab_progress;
        let summary = format!("{met}/{of} ({}%)", met * 100 / of);
        let tw = (input.text_width)(&summary, fs);
        flat(
            elements,
            ox + w - 8.0 * gs - tw,
            oy + 6.0 * gs,
            &summary,
            gs,
        );
    }
    if roots.is_empty() {
        let empty = translate("advancements.empty");
        let tw = (input.text_width)(empty, fs);
        text(
            elements,
            ix + (iw - tw) / 2.0,
            iy + ih / 2.0 - 4.0 * gs,
            empty,
            WHITE,
            gs,
        );
    }

    if let Some(id) = hovered_node
        && let Some(display) = store.all().get(id).and_then(|a| a.display.as_ref())
    {
        let done = store.done(id);
        let color = match display.frame {
            AdvancementFrame::Challenge => PURPLE,
            _ if done => YELLOW,
            _ => WHITE,
        };
        let mut lines = vec![TooltipLine::new(plain(&display.title), color)];
        for line in wrap(
            &plain(&display.description),
            180.0 * gs,
            fs,
            input.text_width,
        ) {
            lines.push(TooltipLine::new(line, GREEN));
        }
        let criteria = store.criteria(id);
        let met = criteria.iter().filter(|(_, m)| *m).count();
        if criteria.len() > 1 {
            lines.push(TooltipLine::new(
                format!(
                    "Progress: {met}/{} ({}%)",
                    criteria.len(),
                    met * 100 / criteria.len()
                ),
                if done { GREEN } else { GREY },
            ));
            for (obtained, color, mark) in [(true, GREEN, "+"), (false, RED, "-")] {
                let group: Vec<&String> = criteria
                    .iter()
                    .filter(|(_, m)| *m == obtained)
                    .map(|(name, _)| name)
                    .collect();
                for name in group.iter().take(MAX_CRITERIA) {
                    lines.push(TooltipLine::new(
                        format!("{mark} {}", criterion_name(name)),
                        color,
                    ));
                }
                if group.len() > MAX_CRITERIA {
                    lines.push(TooltipLine::new(
                        format!("  and {} more", group.len() - MAX_CRITERIA),
                        color,
                    ));
                }
            }
        }
        elements.push(MenuElement::TooltipLines {
            x: cx,
            y: cy,
            lines,
            scale: fs,
            screen_w: sw,
            screen_h: sh,
        });
    } else if let Some(root) = tab_hover
        && let Some(display) = store.all().get(root).and_then(|a| a.display.as_ref())
    {
        elements.push(MenuElement::TooltipLines {
            x: cx,
            y: cy,
            lines: vec![TooltipLine::new(plain(&display.title), WHITE)],
            scale: fs,
            screen_w: sw,
            screen_h: sh,
        });
    }

    let bw = 200.0 * gs;
    if common::push_button(
        elements,
        input.cursor,
        (sw - bw) / 2.0,
        oy + h + 4.0 * gs,
        bw,
        common::BTN_H * gs,
        gs,
        fs,
        "Done",
        true,
    ) && input.clicked
    {
        return ProgressAction::Back;
    }
    ProgressAction::None
}

/// Eternal: the Statistics screen, laid out in `ui::stats_layout`.
pub fn build_statistics(
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    input: &ProgressInput,
    state: &mut ProgressState,
) -> ProgressAction {
    super::stats_layout::build(
        elements,
        sw,
        sh,
        gs,
        input,
        &state.stats,
        state.stats_received,
        &mut state.stats_view,
    )
}

#[cfg(test)]
mod eternal_tab_tests {
    use super::*;

    #[test]
    fn a_selected_root_is_found_among_the_tabs() {
        let roots = ["minecraft:story/root", "minecraft:nether/root"];
        assert_eq!(tab_position(&roots, "minecraft:nether/root"), Some(1));
        assert_eq!(tab_position(&roots, "minecraft:end/root"), None);
    }
}
