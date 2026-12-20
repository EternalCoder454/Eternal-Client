//! Eternal: the F3 screen, as cards. Where the player is sits in a text block
//! top left; the GPU, memory, frame rate and connection each get a card down
//! the right; the entities around get one bottom right, its bar's legend in
//! rows of its own so nothing covers it.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use eternal_render::renderer::pipelines::menu_overlay::MenuElement;
use eternal_text::text_span::TextSpan;
use glam::DVec3;

use crate::ui::common;
use crate::ui::debug_entries::{self as entries, DebugEntry};

/// The card width, in GUI pixels.
const CARD_W: f32 = 170.0;
const PAD: f32 = 5.0;
const GAP: f32 = 4.0;
const MARGIN: f32 = 4.0;
const BAR_H: f32 = 4.0;

const CARD_BG: [f32; 4] = [0.06, 0.07, 0.09, 0.78];
const BAR_BG: [f32; 4] = [1.0, 1.0, 1.0, 0.12];
const LABEL: u32 = 0x9AA3AE;
const VALUE: u32 = 0xF2F4F7;
const GOOD: u32 = 0x5BD67A;
const FAIR: u32 = 0xF2C14E;
const BAD: u32 = 0xEF5B5B;
const ACCENT_GPU: u32 = 0x7AA2F7;
const ACCENT_RAM: u32 = 0xBB9AF7;
const ACCENT_FPS: u32 = 0x5BD67A;
const ACCENT_NET: u32 = 0x7DCFFF;
const ACCENT_ENTITIES: u32 = 0xFF9E64;
const ACCENT_PASSES: u32 = 0xE0AF68;
/// Rows in the GPU passes and video memory cards.
/// Eternal: rows each half of the GPU detail card lists.
const DETAIL_ROWS: usize = 3;
const HOSTILE: u32 = 0xEF5B5B;
const PASSIVE: u32 = 0x5BD67A;
const ITEMS: u32 = 0xF2C14E;
const PLAYERS: u32 = 0x7AA2F7;
const OTHER: u32 = 0x9AA3AE;

/// A [`throttled`] answer and when it was read.
pub type Throttle<T> = Mutex<Option<(Instant, T)>>;

/// `read`'s answer, asked at most twice a second: for what the F3 screen
/// shows every frame but a driver or the window system must be asked for.
pub fn throttled<T: Copy>(cache: &Throttle<T>, read: impl FnOnce() -> T) -> T {
    let mut cache = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match *cache {
        Some((at, value)) if at.elapsed() < Duration::from_millis(500) => value,
        _ => {
            let value = read();
            *cache = Some((Instant::now(), value));
            value
        }
    }
}

/// The window's monitor's refresh rate, in hertz, asked at most twice a
/// second.
pub fn refresh_rate_hz(window: &winit::window::Window) -> Option<f32> {
    static CACHE: Throttle<Option<f32>> = Mutex::new(None);
    throttled(&CACHE, || {
        window
            .current_monitor()
            .and_then(|monitor| monitor.refresh_rate_millihertz())
            .map(|millihertz| millihertz as f32 / 1000.0)
    })
}

/// Where the player is, for the text block.
pub struct Location {
    pub position: DVec3,
    pub y_rot_deg: f32,
    pub x_rot_deg: f32,
    /// The block looked at and its state's properties.
    pub target: Option<(glam::IVec3, String, Vec<String>)>,
    /// Eternal: vanilla's "Targeted Entity": its position and registry id.
    pub target_entity: Option<(DVec3, String)>,
    pub chunks_loaded: u32,
    pub sections_drawn: u32,
    /// Eternal: the server's `change_difficulty`.
    pub difficulty: Option<String>,
}

/// The connection, for the network card.
pub enum Network {
    Singleplayer,
    /// The server's address and the ping it reports for the player, if any.
    Server(String, Option<i32>),
}

/// How many of each kind of entity are loaded.
#[derive(Clone, Copy, Default)]
pub struct EntityCounts {
    pub hostile: u32,
    pub passive: u32,
    pub items: u32,
    pub players: u32,
    pub other: u32,
}

impl EntityCounts {
    pub fn total(&self) -> u32 {
        self.hostile + self.passive + self.items + self.players + self.other
    }
}

pub struct Overlay<'a> {
    pub location: Location,
    pub gpu_name: &'a str,
    pub gpu_vendor: &'a str,
    pub api_version: &'a str,
    /// Device memory in bytes: the game's use, what the driver lets it use
    /// (less what other programs hold), and the card's size.
    pub vram: Option<(u64, u64, u64)>,
    pub fps: u32,
    /// The last minute's frame rates, a second each, oldest first.
    pub fps_history: &'a VecDeque<u32>,
    /// The slowest 1% of frames' rate.
    pub one_percent_low: u32,
    /// The frame rate the bar fills to: the limit, else the display's
    /// refresh rate.
    pub fps_target: Option<f32>,
    pub network: Network,
    pub entities: EntityCounts,
    pub screen: (u32, u32),
    /// Eternal: the GPU's time per pass, slowest first, in ms.
    pub gpu_passes: Vec<(&'static str, f32)>,
    /// Eternal: live video memory by what holds it, largest first.
    /// Eternal: shared, refreshed once a second, so F3 doesn't copy every
    /// name each frame.
    pub vram_by_name: std::sync::Arc<[(String, u64)]>,
}

/// Lays the screen out: the lines, cards and graphs `shows` lets through
/// (the Debug Options screen's Eternal Overlay entries).
pub fn push(
    elements: &mut Vec<MenuElement>,
    overlay: &Overlay<'_>,
    shows: &dyn Fn(DebugEntry) -> bool,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    text_width: common::TextWidthFn,
) {
    let mut ui = Painter {
        elements,
        gs,
        text_width,
        bars: shows(entries::USAGE_BARS),
    };
    let system = system_stats();
    // Cards stack from the top right in this order, skipping hidden ones.
    let mut y = MARGIN;
    let x = screen_w / gs - MARGIN - CARD_W;
    // Eternal: the text panel stops short of the cards (or the detail
    // card's column, when it shows), shortening long lines.
    let detail = shows(entries::GPU_DETAIL_CARD) && screen_w / gs >= 2.0 * CARD_W + 280.0;
    let cards_left = if detail { x - CARD_W - GAP } else { x };
    let any_card = [
        entries::GPU_CARD,
        entries::MEMORY_CARD,
        entries::FRAME_RATE_CARD,
        entries::NETWORK_CARD,
    ]
    .into_iter()
    .any(|e| shows(e))
        || detail;
    let max_w = if any_card {
        cards_left - GAP - MARGIN
    } else {
        screen_w / gs - 2.0 * MARGIN
    };
    ui.location(overlay, &system, shows, max_w.max(80.0));
    if shows(entries::GPU_CARD) {
        y += ui.gpu_card(x, y, overlay) + GAP;
    }
    if shows(entries::MEMORY_CARD) {
        y += ui.memory_card(x, y, &system) + GAP;
    }
    if shows(entries::FRAME_RATE_CARD) {
        y += ui.fps_card(x, y, overlay, shows(entries::FRAME_RATE_GRAPH)) + GAP;
    }
    if shows(entries::NETWORK_CARD) {
        y += ui.network_card(x, y, &overlay.network) + GAP;
    }

    // Eternal: what each GPU pass and each part of video memory costs, in a
    // second column when the window is wide enough to keep it off the text
    // top left.
    if detail {
        let x2 = x - CARD_W - GAP;
        ui.detail_card(x2, MARGIN, &overlay.gpu_passes, &overlay.vram_by_name);
    }

    // Bottom right, under the others, unless the window is too short to
    // keep them apart.
    if shows(entries::ENTITIES_CARD) {
        let h = ui.entities_height();
        let entities_y = (screen_h / gs - MARGIN - h).max(y);
        ui.entities_card(x, entities_y, &overlay.entities);
    }
}

/// Eternal: a video memory allocation's name as players read it: what it
/// holds rather than the renderer's buffer name.
fn memory_label(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    let has = |w: &str| n.contains(w);
    let plain = if has("staging") || has("upload") {
        "Uploads"
    } else if has("distant") {
        "Distant terrain"
    } else if has("vertex_arena") || has("chunk") || has("terrain") {
        "Terrain"
    } else if has("index") {
        "Terrain indices"
    } else if has("shadow") {
        "Shadows"
    } else if has("atlas") {
        "Textures"
    } else if has("colortex") || has("pack") || has("composite") {
        "Shader pack"
    } else if has("depth") {
        "Depth"
    } else if has("entity") || has("skin") {
        "Entities"
    } else if has("item") {
        "Items"
    } else if has("particle") {
        "Particles"
    } else if has("font") || has("glyph") || has("text") {
        "Text"
    } else if has("gui") || has("menu") || has("hud") {
        "Menus"
    } else if has("swapchain") || has("present") || has("target") {
        "Screen"
    } else if has("hi_z") || has("hiz") || has("cull") {
        "Culling"
    } else {
        let mut words = name.replace(['_', '-'], " ");
        if let Some(first) = words.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        return words;
    };
    plain.to_owned()
}

/// Draws in GUI pixels.
struct Painter<'a, 'b> {
    elements: &'a mut Vec<MenuElement>,
    gs: f32,
    text_width: common::TextWidthFn<'b>,
    /// Whether the GPU and memory cards draw their usage bars.
    bars: bool,
}

impl Painter<'_, '_> {
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: [f32; 4]) {
        let gs = self.gs;
        self.elements.push(MenuElement::Rect {
            x: (x * gs).round(),
            y: (y * gs).round(),
            w: (w * gs).round(),
            h: (h * gs).round(),
            corner_radius: radius * gs,
            color,
        });
    }

    fn text(&mut self, x: f32, y: f32, spans: Vec<(String, u32)>) {
        let gs = self.gs;
        self.elements.push(MenuElement::McText {
            x: (x * gs).round(),
            y: (y * gs).round(),
            spans: spans
                .into_iter()
                .map(|(text, color)| TextSpan::new(text, common::rgb(color)))
                .collect(),
            scale: common::FONT_SIZE * gs,
            centered: false,
            shadow: true,
        });
    }

    /// The width of `text`, in GUI pixels.
    fn width(&self, text: &str) -> f32 {
        (self.text_width)(text, common::FONT_SIZE * self.gs) / self.gs
    }

    /// `text` cut with an ellipsis to fit `max`.
    fn fit(&self, text: &str, max: f32) -> String {
        if self.width(text) <= max {
            return text.to_owned();
        }
        // The longest prefix that fits with its ellipsis, by bisection:
        // a prefix's width only grows with its length.
        let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        let fits = |chars: usize| {
            let end = ends.get(chars).copied().unwrap_or(text.len());
            self.width(&format!("{}...", &text[..end])) <= max
        };
        let (mut lo, mut hi) = (0, ends.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if fits(mid) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let end = ends.get(lo).copied().unwrap_or(text.len());
        format!("{}...", text[..end].trim_end())
    }

    /// A label on the left and its value on the right of a card's row.
    fn row(&mut self, x: f32, y: f32, label: &str, value: &str, color: u32) {
        self.text(x + PAD, y, vec![(label.to_owned(), LABEL)]);
        let room = CARD_W - 2.0 * PAD - self.width(label) - 6.0;
        let value = self.fit(value, room);
        let w = self.width(&value);
        self.text(x + CARD_W - PAD - w, y, vec![(value, color)]);
    }

    fn bar(&mut self, x: f32, y: f32, w: f32, frac: f32, color: u32) {
        self.rect(x, y, w, BAR_H, 1.0, BAR_BG);
        let fill = (w * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { 1.0 } else { 0.0 });
        self.rect(x, y, fill, BAR_H, 1.0, rgba(color, 1.0));
    }

    /// A card's usage bar, unless bars are hidden.
    fn usage_bar(&mut self, x: f32, y: f32, w: f32, frac: f32, color: u32) {
        if self.bars {
            self.bar(x, y, w, frac, color);
        }
    }

    /// The card's backing and title; returns where its rows start.
    fn card(&mut self, x: f32, y: f32, h: f32, title: &str, accent: u32) -> f32 {
        self.rect(x, y, CARD_W, h, 3.0, CARD_BG);
        // The accent on the card's outer edge: the cards sit on the right.
        self.rect(
            x + CARD_W - 2.0,
            y + 3.0,
            2.0,
            h - 6.0,
            1.0,
            rgba(accent, 1.0),
        );
        self.text(x + PAD, y + PAD, vec![(title.to_owned(), accent)]);
        y + PAD + LINE + 2.0
    }

    /// A share at the right of a card's title row.
    fn percent(&mut self, x: f32, y: f32, frac: f32) {
        let text = format!("{:.0}%", frac * 100.0);
        let w = self.width(&text);
        self.text(
            x + CARD_W - PAD - w,
            y + PAD,
            vec![(text, load_color(frac))],
        );
    }

    fn location(
        &mut self,
        overlay: &Overlay<'_>,
        system: &SystemStats,
        shows: &dyn Fn(DebugEntry) -> bool,
        max_w: f32,
    ) {
        let l = &overlay.location;
        let p = l.position;
        let block = p.floor().as_ivec3();
        let (cx, cz) = (block.x.div_euclid(16), block.z.div_euclid(16));
        let mut lines: Vec<Vec<(String, u32)>> = Vec::new();
        if shows(entries::CLIENT_NAME) {
            let ver = eternal_client_services::update::version();
            let tag = if ver == "dev" {
                " dev".to_owned()
            } else {
                format!(" v{ver}")
            };
            lines.push(vec![
                (crate::APP_NAME.to_owned(), ACCENT_GPU),
                (tag, LABEL),
            ]);
        }
        if shows(entries::POSITION) {
            lines.push(kv("XYZ", format!("{:.3} / {:.3} / {:.3}", p.x, p.y, p.z)));
        }
        if shows(entries::BLOCK) {
            lines.push(kv("Block", format!("{} {} {}", block.x, block.y, block.z)));
        }
        if shows(entries::CHUNK) {
            lines.push(kv(
                "Chunk",
                format!(
                    "{} {} in {cx} {cz}",
                    block.x.rem_euclid(16),
                    block.z.rem_euclid(16)
                ),
            ));
        }
        if shows(entries::FACING) {
            lines.push(kv("Facing", facing(l.y_rot_deg, l.x_rot_deg)));
        }
        if let Some((at, id, props)) = &l.target
            && shows(entries::LOOKING_AT)
        {
            lines.push(kv("Looking at", format!("{} {} {}", at.x, at.y, at.z)));
            lines.push(vec![(format!("  {id}"), VALUE)]);
            lines.extend(props.iter().map(|p| vec![(format!("  {p}"), LABEL)]));
        }
        if let Some((at, id)) = &l.target_entity
            && shows(entries::TARGETED_ENTITY)
        {
            lines.push(kv(
                "Targeted Entity",
                format!("{:.2}, {:.2}, {:.2}", at.x, at.y, at.z),
            ));
            lines.push(vec![(format!("  {id}"), VALUE)]);
        }
        if shows(entries::CHUNKS) {
            lines.push(kv(
                "Chunks",
                format!(
                    "{} loaded, {} sections drawn",
                    l.chunks_loaded, l.sections_drawn
                ),
            ));
        }
        if let Some(difficulty) = &l.difficulty
            && shows(entries::DIFFICULTY)
        {
            lines.push(kv("Difficulty", difficulty.clone()));
        }
        if let Some(cpu) = &system.cpu
            && shows(entries::CPU)
        {
            lines.push(kv("CPU", cpu.clone()));
        }
        if shows(entries::DISPLAY) {
            lines.push(kv(
                "Display",
                format!("{}x{}", overlay.screen.0, overlay.screen.1),
            ));
        }
        if lines.is_empty() {
            return;
        }

        // Eternal: a line too long for the room keeps its label and
        // shortens its value.
        let room = max_w - PAD * 2.0;
        for line in &mut lines {
            let total: f32 = line.iter().map(|(t, _)| self.width(t)).sum();
            if total > room
                && let Some((last, _)) = line.last()
            {
                let others = total - self.width(last);
                let fitted = self.fit(last, (room - others).max(8.0));
                if let Some((last, _)) = line.last_mut() {
                    *last = fitted;
                }
            }
        }
        let widest = lines
            .iter()
            .map(|line| line.iter().map(|(t, _)| self.width(t)).sum::<f32>())
            .fold(0.0, f32::max)
            .min(room);
        let h = PAD * 2.0 + LINE * lines.len() as f32 - 1.0;
        self.rect(MARGIN, MARGIN, widest + PAD * 2.0, h, 3.0, CARD_BG);
        for (i, line) in lines.into_iter().enumerate() {
            self.text(MARGIN + PAD, MARGIN + PAD + LINE * i as f32, line);
        }
    }

    /// The room a card's usage bar takes, none when bars are hidden.
    fn bar_room(&self) -> f32 {
        if self.bars { 2.0 + BAR_H + 2.0 } else { 0.0 }
    }

    fn gpu_card(&mut self, x: f32, y: f32, o: &Overlay<'_>) -> f32 {
        let h = PAD * 2.0 + LINE * 5.0 + self.bar_room();
        let mut ry = self.card(x, y, h, "GPU", ACCENT_GPU);
        let name = self.fit(o.gpu_name, CARD_W - 2.0 * PAD);
        self.text(x + PAD, ry, vec![(name, VALUE)]);
        ry += LINE;
        self.row(x, ry, "Vendor", o.gpu_vendor, VALUE);
        ry += LINE;
        self.row(x, ry, "API", o.api_version, VALUE);
        ry += LINE;
        match o.vram {
            Some((used, total, card)) if total > 0 => {
                let frac = used as f32 / total as f32;
                self.percent(x, y, frac);
                // Eternal: the budget is what's left after other programs,
                // so the card's own size goes beside it when they differ.
                let text = if card > total + (256 << 20) {
                    format!(
                        "{} / {} free of {}",
                        gib_bare(used),
                        gib_bare(total),
                        gib(card)
                    )
                } else {
                    format!("{} / {}", gib_bare(used), gib(total))
                };
                self.row(x, ry, "VRAM", &text, load_color(frac));
                self.usage_bar(
                    x + PAD,
                    ry + LINE,
                    CARD_W - 2.0 * PAD,
                    frac,
                    load_color(frac),
                );
            }
            _ => self.row(x, ry, "VRAM", "unknown", LABEL),
        }
        h
    }

    fn memory_card(&mut self, x: f32, y: f32, system: &SystemStats) -> f32 {
        let h = PAD * 2.0 + LINE * 3.0 + self.bar_room();
        let mut ry = self.card(x, y, h, "MEMORY", ACCENT_RAM);
        match system.game_bytes {
            // Eternal: Windows also counts what the game alone committed,
            // which its working set (driver memory mapped in) hides.
            Some(bytes) => match system.game_private {
                Some(private) => self.row(
                    x,
                    ry,
                    "Game",
                    &format!("{} ({} own)", mib(bytes), mib(private)),
                    VALUE,
                ),
                None => self.row(x, ry, "Game", &mib(bytes), VALUE),
            },
            None => self.row(x, ry, "Game", "unknown", LABEL),
        }
        ry += LINE;
        match system.system {
            Some((used, total)) if total > 0 => {
                let frac = used as f32 / total as f32;
                self.percent(x, y, frac);
                self.row(
                    x,
                    ry,
                    "System",
                    &format!("{} / {}", gib_bare(used), gib(total)),
                    load_color(frac),
                );
                self.usage_bar(
                    x + PAD,
                    ry + LINE,
                    CARD_W - 2.0 * PAD,
                    frac,
                    load_color(frac),
                );
            }
            _ => self.row(x, ry, "System", "unknown", LABEL),
        }
        h
    }

    fn fps_card(&mut self, x: f32, y: f32, o: &Overlay<'_>, graph: bool) -> f32 {
        const GRAPH_H: f32 = 18.0;
        // Eternal: title row + three rows + graph + padding (the graph used to
        // run past the card's bottom edge).
        let graph_room = if graph { 2.0 + GRAPH_H } else { 0.0 };
        let h = PAD + LINE + 2.0 + LINE * 3.0 + graph_room + PAD;
        let mut ry = self.card(x, y, h, "FRAME RATE", ACCENT_FPS);
        let history = o.fps_history;
        let (min, max, avg) = if history.is_empty() {
            (o.fps, o.fps, o.fps)
        } else {
            let sum: u64 = history.iter().map(|&f| u64::from(f)).sum();
            (
                history.iter().copied().min().unwrap_or(0),
                history.iter().copied().max().unwrap_or(0),
                (sum / history.len() as u64) as u32,
            )
        };
        let target = o.fps_target.unwrap_or(max.max(1) as f32);
        let color = fps_color(o.fps as f32 / target);
        self.row(x, ry, "Now", &format!("{} FPS", o.fps), color);
        ry += LINE;
        self.row(
            x,
            ry,
            "Avg/Min/Max",
            &format!("{avg} / {min} / {max}"),
            VALUE,
        );
        ry += LINE;
        self.row(
            x,
            ry,
            "1% low",
            &o.one_percent_low.to_string(),
            fps_color(o.one_percent_low as f32 / target),
        );
        ry += LINE;
        if !graph {
            return h;
        }
        // The last minute, a column a second, scaled to the highest.
        let gx = x + PAD;
        let gw = CARD_W - 2.0 * PAD;
        self.rect(gx, ry, gw, GRAPH_H, 1.0, BAR_BG);
        let top = (max as f32).max(target).max(1.0);
        let slots = 60.0;
        let col = gw / slots;
        let start = slots - history.len() as f32;
        for (i, &fps) in history.iter().enumerate() {
            let hh = (GRAPH_H * fps as f32 / top).clamp(1.0, GRAPH_H);
            self.rect(
                gx + (start + i as f32) * col,
                ry + GRAPH_H - hh,
                (col - 0.3).max(0.5),
                hh,
                0.0,
                rgba(fps_color(fps as f32 / target), 0.9),
            );
        }
        h
    }

    /// Eternal: the costliest GPU passes and video memory users, a few of
    /// each, in one card.
    fn detail_card(
        &mut self,
        x: f32,
        y: f32,
        passes: &[(&'static str, f32)],
        parts: &[(String, u64)],
    ) -> f32 {
        let pass_rows = passes.len().clamp(1, DETAIL_ROWS);
        let part_rows = parts.len().clamp(1, DETAIL_ROWS);
        // The title, a heading and rows for each half.
        let h = PAD * 2.0 + LINE * (3 + pass_rows + part_rows) as f32;
        let mut ry = self.card(x, y, h, "GPU DETAIL", ACCENT_PASSES);
        let total: f32 = passes.iter().map(|(_, ms)| ms).sum();
        let heading = if passes.is_empty() {
            "unknown".to_owned()
        } else {
            format!("{total:.2} ms")
        };
        self.row(x, ry, "Passes", &heading, ACCENT_PASSES);
        for (name, ms) in passes.iter().take(DETAIL_ROWS) {
            ry += LINE;
            let label = self.fit(&format!("  {name}"), CARD_W * 0.62);
            let color = if *ms >= total * 0.25 { FAIR } else { VALUE };
            self.row(x, ry, &label, &format!("{ms:.2}"), color);
        }
        ry += LINE * (1 + pass_rows - passes.len().min(DETAIL_ROWS)) as f32;
        // Every part is listed to here, for the total; the card shows the
        // largest few.
        let used: u64 = parts.iter().map(|(_, bytes)| bytes).sum();
        let heading = if parts.is_empty() {
            "unknown".to_owned()
        } else {
            mib(used)
        };
        self.row(x, ry, "Video memory", &heading, ACCENT_RAM);
        // Parts with the same plain name are one row.
        let mut merged: Vec<(String, u64)> = Vec::new();
        for (name, bytes) in parts.iter() {
            let label = memory_label(name);
            match merged.iter_mut().find(|(l, _)| *l == label) {
                Some((_, total)) => *total += bytes,
                None => merged.push((label, *bytes)),
            }
        }
        merged.sort_by(|a, b| b.1.cmp(&a.1));
        for (name, bytes) in merged.iter().take(DETAIL_ROWS) {
            ry += LINE;
            let label = self.fit(&format!("  {name}"), CARD_W * 0.62);
            self.row(x, ry, &label, &mib(*bytes), VALUE);
        }
        h
    }

    fn network_card(&mut self, x: f32, y: f32, network: &Network) -> f32 {
        let h = PAD * 2.0 + LINE * 3.0;
        let ry = self.card(x, y, h, "NETWORK", ACCENT_NET);
        match network {
            Network::Singleplayer => {
                self.row(x, ry, "World", "Singleplayer", VALUE);
                self.row(x, ry + LINE, "Ping", "local", GOOD);
            }
            Network::Server(address, ping) => {
                self.row(x, ry, "Server", address, VALUE);
                match ping {
                    Some(ms) if *ms >= 0 => {
                        let color = match ms {
                            0..150 => GOOD,
                            150..300 => FAIR,
                            _ => BAD,
                        };
                        self.row(x, ry + LINE, "Ping", &format!("{ms} ms"), color);
                    }
                    _ => self.row(x, ry + LINE, "Ping", "unknown", LABEL),
                }
            }
        }
        h
    }

    fn entities_height(&self) -> f32 {
        PAD * 2.0 + LINE * 6.0 + 2.0 + BAR_H + 2.0
    }

    fn entities_card(&mut self, x: f32, y: f32, counts: &EntityCounts) {
        let h = self.entities_height();
        let mut ry = self.card(x, y, h, "ENTITIES", ACCENT_ENTITIES);
        let total = counts.total();
        self.row(x, ry, "Total", &total.to_string(), VALUE);
        ry += LINE;
        // The proportions, then a row for each with its swatch.
        let parts = [
            ("Hostile", counts.hostile, HOSTILE),
            ("Passive", counts.passive, PASSIVE),
            ("Items", counts.items, ITEMS),
            ("Players", counts.players, PLAYERS),
            ("Other", counts.other, OTHER),
        ];
        let bw = CARD_W - 2.0 * PAD;
        self.rect(x + PAD, ry, bw, BAR_H, 1.0, BAR_BG);
        if total > 0 {
            let mut bx = x + PAD;
            for (_, n, color) in parts {
                let w = bw * n as f32 / total as f32;
                if w > 0.0 {
                    self.rect(bx, ry, w, BAR_H, 0.0, rgba(color, 1.0));
                }
                bx += w;
            }
        }
        ry += BAR_H + 3.0;
        // Two columns of legend, each row wide enough for its label.
        let col_w = (CARD_W - 2.0 * PAD) / 2.0;
        for (i, (label, n, color)) in parts.into_iter().enumerate() {
            let cx = x + PAD + col_w * (i % 2) as f32;
            let cy = ry + LINE * (i / 2) as f32;
            self.rect(cx, cy + 1.0, 6.0, 6.0, 1.0, rgba(color, 1.0));
            self.text(
                cx + 9.0,
                cy,
                vec![(format!("{label} "), LABEL), (n.to_string(), VALUE)],
            );
        }
    }
}

/// A row's height, in GUI pixels.
const LINE: f32 = 10.0;

fn kv(label: &str, value: String) -> Vec<(String, u32)> {
    vec![(format!("{label}: "), LABEL), (value, VALUE)]
}

fn rgba(color: u32, alpha: f32) -> [f32; 4] {
    let [r, g, b, _] = common::rgb(color);
    [r, g, b, alpha]
}

/// Green while there's headroom, amber past 70%, red past 90%.
fn load_color(frac: f32) -> u32 {
    if frac >= 0.9 {
        BAD
    } else if frac >= 0.7 {
        FAIR
    } else {
        GOOD
    }
}

/// Green near the target, amber past half of it, red below.
fn fps_color(frac: f32) -> u32 {
    if frac >= 0.8 {
        GOOD
    } else if frac >= 0.5 {
        FAIR
    } else {
        BAD
    }
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

/// [`gib`] without its unit, before a total that has it.
fn gib_bare(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

fn mib(bytes: u64) -> String {
    format!("{:.0} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// Vanilla's facing line: the direction and what it heads towards, with the
/// yaw and pitch.
fn facing(y_rot: f32, x_rot: f32) -> String {
    let yaw = (y_rot % 360.0 + 360.0) % 360.0;
    let (name, towards) = match ((yaw + 45.0) / 90.0) as u32 % 4 {
        0 => ("south", "+Z"),
        1 => ("west", "-X"),
        2 => ("north", "-Z"),
        _ => ("east", "+X"),
    };
    let wrapped = if y_rot > 180.0 { y_rot - 360.0 } else { y_rot };
    format!("{name} ({towards}) {wrapped:.1} / {x_rot:.1}")
}

/// What the operating system says about the machine, sampled at most twice a
/// second.
#[derive(Clone, Default)]
struct SystemStats {
    /// The game's resident memory.
    game_bytes: Option<u64>,
    /// Eternal: memory the game committed for itself (Windows' private
    /// bytes), where the system says.
    game_private: Option<u64>,
    /// The machine's memory in use and in all.
    system: Option<(u64, u64)>,
    /// The processor's name and thread count.
    cpu: Option<String>,
}

fn system_stats() -> SystemStats {
    static CACHE: Mutex<Option<(Instant, SystemStats)>> = Mutex::new(None);
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, stats)) = cache.as_ref()
        && at.elapsed() < Duration::from_millis(500)
    {
        return stats.clone();
    }
    let cpu = cache
        .as_ref()
        .and_then(|(_, stats)| stats.cpu.clone())
        .or_else(cpu_name);
    let stats = SystemStats {
        game_bytes: game_memory(),
        game_private: game_private_memory(),
        system: system_memory(),
        cpu,
    };
    *cache = Some((Instant::now(), stats.clone()));
    stats
}

#[cfg(target_os = "linux")]
fn game_memory() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    meminfo_kib(&status, "VmRSS:").map(|kib| kib * 1024)
}

#[cfg(target_os = "linux")]
fn system_memory() -> Option<(u64, u64)> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let total = meminfo_kib(&info, "MemTotal:")?;
    let available = meminfo_kib(&info, "MemAvailable:")?;
    Some(((total - available.min(total)) * 1024, total * 1024))
}

#[cfg(target_os = "linux")]
fn cpu_name() -> Option<String> {
    let info = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    let name = info
        .lines()
        .find(|line| line.starts_with("model name"))?
        .split_once(':')?
        .1
        .trim()
        .to_owned();
    Some(with_threads(name))
}

// Eternal: Windows reads them from the system too.
#[cfg(windows)]
mod windows;

#[cfg(windows)]
fn game_memory() -> Option<u64> {
    windows::game_memory()
}

#[cfg(windows)]
fn game_private_memory() -> Option<u64> {
    windows::game_private_memory()
}

#[cfg(not(windows))]
fn game_private_memory() -> Option<u64> {
    None
}

#[cfg(windows)]
fn system_memory() -> Option<(u64, u64)> {
    windows::system_memory()
}

#[cfg(windows)]
fn cpu_name() -> Option<String> {
    Some(with_threads(
        windows::cpu_name().unwrap_or_else(|| std::env::consts::ARCH.to_owned()),
    ))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn game_memory() -> Option<u64> {
    None
}

#[cfg(not(any(target_os = "linux", windows)))]
fn system_memory() -> Option<(u64, u64)> {
    None
}

#[cfg(not(any(target_os = "linux", windows)))]
fn cpu_name() -> Option<String> {
    Some(with_threads(std::env::consts::ARCH.to_owned()))
}

/// Eternal: the machine as telemetry reports it
/// (`eternal_client_services::telemetry`): the CPU, total memory and the
/// game's own, both in MiB.
pub fn telemetry_system() -> (String, u64, u64) {
    const MIB: u64 = 1024 * 1024;
    (
        cpu_name().unwrap_or_default(),
        system_memory().map_or(0, |(_, total)| total / MIB),
        game_memory().map_or(0, |bytes| bytes / MIB),
    )
}

fn with_threads(name: String) -> String {
    let threads = eternal_core::cores::available_parallelism();
    format!("{name} ({threads} threads)")
}

/// A `/proc` line's value in KiB, as `Key:   1234 kB`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn meminfo_kib(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find(|line| line.starts_with(key))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

/// The vendor behind a Vulkan `vendorID`.

/// Vanilla's `MobCategory.MONSTER` and the other mobs that attack on sight,
/// for the entities card.
pub fn is_hostile(kind: pomme_registry::builtin::EntityKind) -> bool {
    use pomme_registry::builtin::EntityKind as K;
    matches!(
        kind,
        K::Blaze
            | K::Bogged
            | K::Breeze
            | K::CaveSpider
            | K::Creaking
            | K::Creeper
            | K::Drowned
            | K::ElderGuardian
            | K::Enderman
            | K::Endermite
            | K::EnderDragon
            | K::Evoker
            | K::Ghast
            | K::Giant
            | K::Guardian
            | K::Hoglin
            | K::Husk
            | K::Illusioner
            | K::MagmaCube
            | K::Parched
            | K::Phantom
            | K::Piglin
            | K::PiglinBrute
            | K::Pillager
            | K::Ravager
            | K::Shulker
            | K::Silverfish
            | K::Skeleton
            | K::Slime
            | K::Spider
            | K::Stray
            | K::Vex
            | K::Vindicator
            | K::Warden
            | K::Witch
            | K::Wither
            | K::WitherSkeleton
            | K::Zoglin
            | K::Zombie
            | K::ZombieNautilus
            | K::ZombieVillager
            | K::ZombifiedPiglin
    )
}

/// What isn't a mob: armor stands, mannequins and the like.
pub fn is_mob(kind: pomme_registry::builtin::EntityKind) -> bool {
    use pomme_registry::builtin::EntityKind as K;
    !matches!(kind, K::ArmorStand | K::Mannequin | K::Player)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facing_names_the_direction_the_yaw_heads() {
        assert!(facing(0.0, 0.0).starts_with("south"));
        assert!(facing(90.0, 0.0).starts_with("west"));
        assert!(facing(180.0, 0.0).starts_with("north"));
        assert!(facing(-90.0, 0.0).starts_with("east"));
    }

    #[test]
    fn a_proc_line_reads_its_kib() {
        let text = "MemTotal:       32768000 kB\nMemAvailable:   16384000 kB\n";
        assert_eq!(meminfo_kib(text, "MemTotal:"), Some(32_768_000));
        assert_eq!(meminfo_kib(text, "MemAvailable:"), Some(16_384_000));
        assert_eq!(meminfo_kib(text, "SwapTotal:"), None);
    }
}
