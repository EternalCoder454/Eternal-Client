//! Eternal: the Statistics screen, vanilla's look with more order.
//!
//! Vanilla's tab bar runs across the top (General, Blocks, Items, Mobs) over
//! the dark menu backdrop, with Done in the footer. General opens on a
//! summary of the headline numbers (play time, deaths, kills, distance,
//! blocks, damage), then the general statistics in labelled sections (Time,
//! Movement, Combat, Containers, Workstations, Interactions, Other), in two
//! columns where the screen is wide enough. Blocks, Items and Mobs are
//! tables with an icon in a slot per row and vanilla's column headers;
//! clicking a header sorts by it, most first, then least, then by name, as
//! vanilla's `StatsScreen` does. Every list scrolls with the wheel or its
//! scrollbar.

use std::collections::HashMap;

use pomme_registry::builtin::{BlockKind, CustomStat, ItemKind, StatKind};

use super::common::{self, rgb};
use super::progress::{ProgressAction, ProgressInput};
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::ui::anim::Glide;
use crate::ui::menu::helpers::{push_menu_backdrop, push_scrollbar};

/// The screen's sprites, loaded into the menu atlas as
/// `SpriteId::Statistics(index)`.
pub mod sprite {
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

/// The statistics the server sent, by type and entry (`minecraft:` dropped).
pub type StatMap = HashMap<(StatKind, String), i32>;

const WHITE: [f32; 4] = rgb(0xFFFFFF);
/// Vanilla's list rows alternate white and this (`-4539718`).
const ROW_GREY: [f32; 4] = rgb(0xBABABA);
const LABEL: [f32; 4] = rgb(0xA0A0A0);
const ZERO: [f32; 4] = rgb(0x707070);
const STRIPE: [f32; 4] = [1.0, 1.0, 1.0, 0.05];
const RULE: [f32; 4] = [1.0, 1.0, 1.0, 0.25];
const CELL_BG: [f32; 4] = [0.0, 0.0, 0.0, 0.35];

/// `TabNavigationBar`'s height, and the widest the bar grows, less its
/// margin (as Create World's).
const TAB_BAR_H: f32 = 24.0;
const TAB_BAR_MAX_W: f32 = 400.0;
const TAB_BAR_MARGIN: f32 = 28.0;
/// `HeaderAndFooterLayout`'s footer.
const FOOTER_H: f32 = 33.0;
/// What's kept clear either side of the lists, the scrollbar's room in it.
const SIDE: f32 = 14.0;
const SUMMARY_CELL_MIN_W: f32 = 124.0;
const SUMMARY_CELL_H: f32 = 22.0;
const GAP: f32 = 4.0;
/// Sections sit in two columns from this width.
const TWO_COLUMNS_W: f32 = 440.0;
const COLUMN_GAP: f32 = 12.0;
const SECTION_HEADER_H: f32 = 14.0;
const SECTION_GAP: f32 = 8.0;
const ROW_H: f32 = 12.0;
const TABLE_ROW_H: f32 = 20.0;
const TABLE_HEADER_H: f32 = 22.0;
const TABLE_COL_MIN_W: f32 = 40.0;
/// Wheel scroll per line, as the options lists'.
const WHEEL_STEP: f32 = 20.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    General,
    Blocks,
    Items,
    Mobs,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::General, Tab::Blocks, Tab::Items, Tab::Mobs];

    fn label(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Blocks => "Blocks",
            Tab::Items => "Items",
            Tab::Mobs => "Mobs",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// A General section.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Time,
    Movement,
    Combat,
    Containers,
    Workstations,
    Interactions,
    Other,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Time => "Time",
            Section::Movement => "Movement",
            Section::Combat => "Combat",
            Section::Containers => "Containers",
            Section::Workstations => "Workstations",
            Section::Interactions => "Interactions",
            Section::Other => "Other",
        }
    }
}

/// The general statistics each section lists, in the order it lists them.
/// Any other goes by its name: distances to Movement, damage to Combat,
/// `open_` and `inspect_` to Containers, `interact_with_` to Workstations,
/// the rest to Other, by name.
const ORDER: &[(&str, Section)] = &[
    ("play_time", Section::Time),
    ("time_since_death", Section::Time),
    ("time_since_rest", Section::Time),
    ("sneak_time", Section::Time),
    ("total_world_time", Section::Time),
    ("walk_one_cm", Section::Movement),
    ("sprint_one_cm", Section::Movement),
    ("crouch_one_cm", Section::Movement),
    ("swim_one_cm", Section::Movement),
    ("walk_on_water_one_cm", Section::Movement),
    ("walk_under_water_one_cm", Section::Movement),
    ("climb_one_cm", Section::Movement),
    ("fall_one_cm", Section::Movement),
    ("fly_one_cm", Section::Movement),
    ("aviate_one_cm", Section::Movement),
    ("boat_one_cm", Section::Movement),
    ("minecart_one_cm", Section::Movement),
    ("horse_one_cm", Section::Movement),
    ("pig_one_cm", Section::Movement),
    ("strider_one_cm", Section::Movement),
    ("happy_ghast_one_cm", Section::Movement),
    ("nautilus_one_cm", Section::Movement),
    ("jump", Section::Movement),
    ("damage_dealt", Section::Combat),
    ("damage_dealt_absorbed", Section::Combat),
    ("damage_dealt_resisted", Section::Combat),
    ("damage_taken", Section::Combat),
    ("damage_blocked_by_shield", Section::Combat),
    ("damage_absorbed", Section::Combat),
    ("damage_resisted", Section::Combat),
    ("mob_kills", Section::Combat),
    ("player_kills", Section::Combat),
    ("deaths", Section::Combat),
    ("target_hit", Section::Combat),
    ("raid_trigger", Section::Combat),
    ("raid_win", Section::Combat),
    ("open_chest", Section::Containers),
    ("trigger_trapped_chest", Section::Containers),
    ("open_enderchest", Section::Containers),
    ("open_barrel", Section::Containers),
    ("open_shulker_box", Section::Containers),
    ("inspect_hopper", Section::Containers),
    ("inspect_dropper", Section::Containers),
    ("inspect_dispenser", Section::Containers),
    ("interact_with_crafting_table", Section::Workstations),
    ("interact_with_furnace", Section::Workstations),
    ("interact_with_blast_furnace", Section::Workstations),
    ("interact_with_smoker", Section::Workstations),
    ("interact_with_campfire", Section::Workstations),
    ("interact_with_anvil", Section::Workstations),
    ("interact_with_grindstone", Section::Workstations),
    ("interact_with_smithing_table", Section::Workstations),
    ("enchant_item", Section::Workstations),
    ("interact_with_brewingstand", Section::Workstations),
    ("interact_with_beacon", Section::Workstations),
    ("interact_with_stonecutter", Section::Workstations),
    ("interact_with_loom", Section::Workstations),
    ("interact_with_cartography_table", Section::Workstations),
    ("interact_with_lectern", Section::Workstations),
    ("talked_to_villager", Section::Interactions),
    ("traded_with_villager", Section::Interactions),
    ("sleep_in_bed", Section::Interactions),
    ("sleep_in_straw_bed", Section::Interactions),
    ("eat_cake_slice", Section::Interactions),
    ("fill_cauldron", Section::Interactions),
    ("use_cauldron", Section::Interactions),
    ("clean_armor", Section::Interactions),
    ("clean_banner", Section::Interactions),
    ("clean_shulker_box", Section::Interactions),
    ("pot_flower", Section::Interactions),
    ("play_noteblock", Section::Interactions),
    ("tune_noteblock", Section::Interactions),
    ("play_record", Section::Interactions),
    ("bell_ring", Section::Interactions),
];

/// The section a general statistic goes in, and its place there.
pub fn categorize(key: &str) -> (Section, usize) {
    if let Some(i) = ORDER.iter().position(|(k, _)| *k == key) {
        return (ORDER[i].1, i);
    }
    let section = if key.ends_with("_one_cm") {
        Section::Movement
    } else if key.starts_with("damage_") {
        Section::Combat
    } else if key.starts_with("open_") || key.starts_with("inspect_") {
        Section::Containers
    } else if key.starts_with("interact_with_") {
        Section::Workstations
    } else {
        Section::Other
    };
    (section, usize::MAX)
}

/// `1234567` as `1,234,567`, as vanilla's `StatFormatter.DEFAULT`.
pub fn format_count(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if value < 0 {
        out.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A count in at most six characters: `9,999`, `12.3K`, `4.5M`, `1.2B`.
pub fn format_compact(value: i64) -> String {
    let v = value.unsigned_abs() as f64;
    let sign = if value < 0 { "-" } else { "" };
    if v < 10_000.0 {
        return format_count(value);
    }
    let (scaled, unit) = if v < 999_950.0 {
        (v / 1e3, "K")
    } else if v < 999_950_000.0 {
        (v / 1e6, "M")
    } else {
        (v / 1e9, "B")
    };
    format!("{sign}{scaled:.1}{unit}")
}

/// Ticks as `45s`, `12m 5s` or `12h 34m`.
pub fn format_duration(ticks: i64) -> String {
    let secs = ticks.max(0) / 20;
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{}h {m}m", format_count(h))
    } else if m > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{s}s")
    }
}

/// Centimetres as `85 cm`, `12.3 m` or `4.56 km`.
pub fn format_distance(cm: i64) -> String {
    let cm = cm.max(0);
    if cm < 100 {
        return format!("{cm} cm");
    }
    let m = cm as f64 / 100.0;
    if m < 1000.0 {
        format!("{m:.1} m")
    } else {
        let km = m / 1000.0;
        // Whole kilometres take separators; two decimals after.
        let hundredths = (km * 100.0).round() as i64;
        format!(
            "{}.{:02} km",
            format_count(hundredths / 100),
            hundredths % 100
        )
    }
}

/// Damage, kept in tenths of a health point, as `12.5`.
pub fn format_damage(tenths: i64) -> String {
    let tenths = tenths.max(0);
    format!("{}.{}", format_count(tenths / 10), tenths % 10)
}

fn is_time(key: &str) -> bool {
    matches!(
        key,
        "play_time" | "total_world_time" | "time_since_death" | "time_since_rest" | "sneak_time"
    )
}

/// A general statistic's value as the screen shows it.
pub fn format_custom(key: &str, value: i64) -> String {
    if is_time(key) {
        format_duration(value)
    } else if key.ends_with("_one_cm") {
        format_distance(value)
    } else if key.starts_with("damage_") {
        format_damage(value)
    } else {
        format_count(value)
    }
}

fn custom(stats: &StatMap, key: &str) -> i64 {
    stats
        .get(&(StatKind::Custom, key.to_owned()))
        .copied()
        .map_or(0, i64::from)
}

/// Every distance statistic together, in centimetres.
pub fn total_distance_cm(stats: &StatMap) -> i64 {
    stats
        .iter()
        .filter(|((kind, key), _)| *kind == StatKind::Custom && key.ends_with("_one_cm"))
        .map(|(_, v)| i64::from(*v))
        .sum()
}

/// One statistic type summed over every entry, those `keep` keeps.
fn sum_of(stats: &StatMap, kind: StatKind, keep: impl Fn(&str) -> bool) -> i64 {
    stats
        .iter()
        .filter(|((k, name), _)| *k == kind && keep(name))
        .map(|(_, v)| i64::from(*v))
        .sum()
}

fn is_block(name: &str) -> bool {
    name.parse::<BlockKind>().is_ok()
}

/// One of the summary's numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct SummaryCell {
    pub label: &'static str,
    pub icon: &'static str,
    pub value: String,
}

/// The summary's numbers, in its reading order.
pub fn summary(stats: &StatMap) -> Vec<SummaryCell> {
    let cell = |label, icon, value| SummaryCell { label, icon, value };
    vec![
        cell(
            "Play Time",
            "clock",
            format_duration(custom(stats, "play_time")),
        ),
        cell(
            "Since Last Death",
            "totem_of_undying",
            format_duration(custom(stats, "time_since_death")),
        ),
        cell(
            "Deaths",
            "skeleton_skull",
            format_count(custom(stats, "deaths")),
        ),
        cell(
            "Distance Travelled",
            "leather_boots",
            format_distance(total_distance_cm(stats)),
        ),
        cell(
            "Mob Kills",
            "zombie_head",
            format_count(custom(stats, "mob_kills")),
        ),
        cell(
            "Player Kills",
            "player_head",
            format_count(custom(stats, "player_kills")),
        ),
        cell(
            "Damage Dealt",
            "iron_sword",
            format_damage(custom(stats, "damage_dealt")),
        ),
        cell(
            "Damage Taken",
            "iron_chestplate",
            format_damage(custom(stats, "damage_taken")),
        ),
        cell(
            "Blocks Mined",
            "iron_pickaxe",
            format_count(sum_of(stats, StatKind::Mined, |_| true)),
        ),
        cell(
            "Blocks Placed",
            "grass_block",
            format_count(sum_of(stats, StatKind::Used, is_block)),
        ),
        cell(
            "Items Crafted",
            "crafting_table",
            format_count(sum_of(stats, StatKind::Crafted, |_| true)),
        ),
        cell("Jumps", "rabbit_foot", format_count(custom(stats, "jump"))),
    ]
}

/// One row of a General section.
#[derive(Clone, Debug, PartialEq)]
pub struct GeneralRow {
    pub key: String,
    pub name: String,
    pub value: String,
    pub zero: bool,
}

fn words(id: &str) -> String {
    let mut out = String::new();
    for word in id.split(['_', '/']).filter(|w| !w.is_empty()) {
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

fn custom_name(key: &str) -> String {
    crate::lang::translate(&format!("stat.minecraft.{key}"))
        .map(str::to_owned)
        .unwrap_or_else(|| words(key))
}

/// Every general statistic, vanilla's whole list and any other the server
/// sent, in its sections; a section with none is left out.
pub fn general_sections(stats: &StatMap) -> Vec<(Section, Vec<GeneralRow>)> {
    let mut keys: Vec<String> = CustomStat::ALL
        .iter()
        .map(|s| s.to_str().trim_start_matches("minecraft:").to_owned())
        .collect();
    for (kind, key) in stats.keys() {
        if *kind == StatKind::Custom && !keys.contains(key) {
            keys.push(key.clone());
        }
    }
    let mut rows: Vec<(Section, usize, GeneralRow)> = keys
        .into_iter()
        .map(|key| {
            let (section, order) = categorize(&key);
            let value = custom(stats, &key);
            let row = GeneralRow {
                name: custom_name(&key),
                value: format_custom(&key, value),
                zero: value == 0,
                key,
            };
            (section, order, row)
        })
        .collect();
    rows.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.name.cmp(&b.2.name)));
    let sections = [
        Section::Time,
        Section::Movement,
        Section::Combat,
        Section::Containers,
        Section::Workstations,
        Section::Interactions,
        Section::Other,
    ];
    sections
        .into_iter()
        .filter_map(|section| {
            let list: Vec<GeneralRow> = rows
                .iter()
                .filter(|(s, _, _)| *s == section)
                .map(|(_, _, row)| row.clone())
                .collect();
            (!list.is_empty()).then_some((section, list))
        })
        .collect()
}

/// A table's column: the statistic it counts, its header sprite (else its
/// label is the header) and the hover text.
#[derive(Clone, Copy)]
struct Column {
    kind: StatKind,
    label: &'static str,
    sprite: Option<u8>,
    tooltip: &'static str,
}

const fn column(
    kind: StatKind,
    label: &'static str,
    sprite: Option<u8>,
    tooltip: &'static str,
) -> Column {
    Column {
        kind,
        label,
        sprite,
        tooltip,
    }
}

const BLOCK_COLUMNS: [Column; 5] = [
    column(
        StatKind::Mined,
        "Mined",
        Some(sprite::BLOCK_MINED),
        "Times Mined",
    ),
    column(
        StatKind::Used,
        "Placed",
        Some(sprite::ITEM_USED),
        "Times Placed",
    ),
    column(
        StatKind::Crafted,
        "Crafted",
        Some(sprite::ITEM_CRAFTED),
        "Times Crafted",
    ),
    column(
        StatKind::PickedUp,
        "Picked Up",
        Some(sprite::ITEM_PICKED_UP),
        "Times Picked Up",
    ),
    column(
        StatKind::Dropped,
        "Dropped",
        Some(sprite::ITEM_DROPPED),
        "Times Dropped",
    ),
];
const ITEM_COLUMNS: [Column; 5] = [
    column(
        StatKind::Crafted,
        "Crafted",
        Some(sprite::ITEM_CRAFTED),
        "Times Crafted",
    ),
    column(
        StatKind::Used,
        "Used",
        Some(sprite::ITEM_USED),
        "Times Used",
    ),
    column(
        StatKind::Broken,
        "Broken",
        Some(sprite::ITEM_BROKEN),
        "Times Broken",
    ),
    column(
        StatKind::PickedUp,
        "Picked Up",
        Some(sprite::ITEM_PICKED_UP),
        "Times Picked Up",
    ),
    column(
        StatKind::Dropped,
        "Dropped",
        Some(sprite::ITEM_DROPPED),
        "Times Dropped",
    ),
];
const MOB_COLUMNS: [Column; 2] = [
    column(StatKind::Killed, "Killed", None, "Times You Killed It"),
    column(StatKind::KilledBy, "Killed By", None, "Times It Killed You"),
];

fn columns(tab: Tab) -> &'static [Column] {
    match tab {
        Tab::General => &[],
        Tab::Blocks => &BLOCK_COLUMNS,
        Tab::Items => &ITEM_COLUMNS,
        Tab::Mobs => &MOB_COLUMNS,
    }
}

fn name_header(tab: Tab) -> &'static str {
    match tab {
        Tab::Mobs => "Mob",
        Tab::Items => "Item",
        _ => "Block",
    }
}

/// A table row: its entry, icon, name and one value per column.
#[derive(Clone, Debug, PartialEq)]
pub struct TableRow {
    pub id: String,
    pub icon: Option<String>,
    pub name: String,
    pub values: Vec<i32>,
}

fn item_name(id: &str) -> String {
    id.parse::<ItemKind>()
        .map(crate::lang::item_display_name)
        .unwrap_or_else(|_| {
            crate::lang::translate(&format!("block.minecraft.{id}"))
                .map(str::to_owned)
                .unwrap_or_else(|| words(id))
        })
}

/// The tab's rows, those with a value in any column (as vanilla lists only
/// those), by name.
fn table_rows(stats: &StatMap, tab: Tab) -> Vec<TableRow> {
    let cols = columns(tab);
    let mut ids: Vec<&str> = stats
        .iter()
        .filter(|((kind, _), v)| **v != 0 && cols.iter().any(|c| c.kind == *kind))
        .map(|((_, id), _)| id.as_str())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let mut rows: Vec<TableRow> = ids
        .into_iter()
        .filter(|id| match tab {
            // An entry mined is a block; else one the block registry knows.
            Tab::Blocks => stats.contains_key(&(StatKind::Mined, (*id).to_owned())) || is_block(id),
            Tab::Items => {
                !stats.contains_key(&(StatKind::Mined, (*id).to_owned())) && !is_block(id)
            }
            _ => true,
        })
        .map(|id| {
            let (icon, name) = if tab == Tab::Mobs {
                let egg = format!("{id}_spawn_egg");
                let name = crate::lang::translate(&format!("entity.minecraft.{id}"))
                    .map(str::to_owned)
                    .unwrap_or_else(|| words(id));
                (egg.parse::<ItemKind>().is_ok().then_some(egg), name)
            } else {
                (
                    id.parse::<ItemKind>().is_ok().then(|| id.to_owned()),
                    item_name(id),
                )
            };
            TableRow {
                id: id.to_owned(),
                icon,
                name,
                values: cols
                    .iter()
                    .map(|c| stats.get(&(c.kind, id.to_owned())).copied().unwrap_or(0))
                    .collect(),
            }
        })
        .collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows
}

/// How a table is sorted: by name (A to Z, or Z to A), or by a column,
/// most first or least first.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sort {
    #[default]
    NameAsc,
    NameDesc,
    Most(usize),
    Least(usize),
}

impl Sort {
    /// Vanilla `sortByColumn`: a new column sorts most first, the same one
    /// again least first, a third time back to the names.
    pub fn click_column(self, col: usize) -> Sort {
        match self {
            Sort::Most(c) if c == col => Sort::Least(col),
            Sort::Least(c) if c == col => Sort::NameAsc,
            _ => Sort::Most(col),
        }
    }

    pub fn click_name(self) -> Sort {
        match self {
            Sort::NameAsc => Sort::NameDesc,
            _ => Sort::NameAsc,
        }
    }
}

/// Sorts `rows` (named A to Z already) by `sort`; ties stay by name.
fn sort_rows(rows: &mut [TableRow], sort: Sort) {
    match sort {
        Sort::NameAsc => {}
        Sort::NameDesc => rows.reverse(),
        Sort::Most(c) => rows.sort_by(|a, b| b.values[c].cmp(&a.values[c])),
        Sort::Least(c) => rows.sort_by(|a, b| a.values[c].cmp(&b.values[c])),
    }
}

/// What a tab shows, built when the numbers or its sort change rather than
/// each frame.
struct Cache {
    tab: Tab,
    sort: Sort,
    summary: Vec<SummaryCell>,
    sections: Vec<(Section, Vec<GeneralRow>)>,
    rows: Vec<TableRow>,
}

/// The screen's own state, kept while in game.
#[derive(Default)]
pub struct StatsView {
    tab: Tab,
    /// Each table's sort, by tab.
    sort: [Sort; 4],
    scroll: f32,
    glide: Glide,
    /// The cursor's last y while the scrollbar is dragged.
    bar_drag: Option<f32>,
    cache: Option<Cache>,
}

impl StatsView {
    /// New numbers arrived.
    pub fn invalidate(&mut self) {
        self.cache = None;
    }

    /// The screen opens again: back to the top of its tab.
    pub fn opened(&mut self) {
        self.scroll = 0.0;
        self.glide.clear();
        self.bar_drag = None;
    }

    fn switch_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.opened();
    }

    fn cache(&mut self, stats: &StatMap) -> &Cache {
        let (tab, sort) = (self.tab, self.sort[self.tab.index()]);
        if self
            .cache
            .as_ref()
            .is_none_or(|c| c.tab != tab || c.sort != sort)
        {
            let (summary, sections, mut rows) = if tab == Tab::General {
                (summary(stats), general_sections(stats), Vec::new())
            } else {
                (Vec::new(), Vec::new(), table_rows(stats, tab))
            };
            sort_rows(&mut rows, sort);
            self.cache = Some(Cache {
                tab,
                sort,
                summary,
                sections,
                rows,
            });
        }
        self.cache.as_ref().expect("built above")
    }

    /// A list's wheel scroll while the cursor is `over` it, eased, and its
    /// scrollbar dragged; the offset then kept to `0..=max`.
    #[allow(clippy::too_many_arguments)]
    fn scroll_list(
        &mut self,
        input: &ProgressInput,
        over: bool,
        track_x: f32,
        top: f32,
        h: f32,
        total: f32,
        gs: f32,
    ) {
        let max = (total - h).max(0.0);
        if over && input.scroll != 0.0 {
            self.glide.push(-input.scroll * WHEEL_STEP * gs);
        }
        // `AbstractScrollArea`: a click on the bar grabs it.
        let (x, y) = input.cursor;
        let on_bar =
            max > 0.0 && (track_x..=track_x + 6.0 * gs).contains(&x) && (top..top + h).contains(&y);
        if input.clicked && on_bar {
            self.bar_drag = Some(y);
        }
        if !input.held {
            self.bar_drag = None;
        }
        if let Some(last) = self.bar_drag {
            self.glide.clear();
            let thumb = thumb_h(h, total, gs);
            let scale = (max.max(gs) / (h - thumb).max(gs)).max(1.0);
            self.scroll += (y - last) * scale;
            self.bar_drag = Some(y);
        }
        self.scroll = (self.scroll + self.glide.step()).clamp(0.0, max);
        if (self.scroll <= 0.0 && self.glide.heading(-1.0))
            || (self.scroll >= max && self.glide.heading(1.0))
        {
            self.glide.clear();
        }
    }
}

/// The scrollbar's smallest thumb, as the options lists'.
const MIN_THUMB: f32 = 32.0;

fn thumb_h(h: f32, total: f32, gs: f32) -> f32 {
    let min = MIN_THUMB * gs;
    (h * h / total).clamp(min, (h - 8.0 * gs).max(min))
}

fn text(elements: &mut Vec<MenuElement>, x: f32, y: f32, s: &str, color: [f32; 4], fs: f32) {
    elements.push(MenuElement::Text {
        x,
        y,
        text: s.to_owned(),
        scale: fs,
        color,
        centered: false,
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

fn image(elements: &mut Vec<MenuElement>, x: f32, y: f32, size: f32, sprite: u8) {
    elements.push(MenuElement::Image {
        x,
        y,
        w: size,
        h: size,
        sprite: SpriteId::Statistics(sprite),
        tint: [1.0; 4],
    });
}

/// An item in a slot, as vanilla's statistics rows draw one; `gs` per GUI
/// pixel.
fn slot_icon(elements: &mut Vec<MenuElement>, x: f32, y: f32, item: Option<&str>, gs: f32) {
    image(elements, x, y, 18.0 * gs, sprite::SLOT);
    if let Some(item) = item {
        elements.push(MenuElement::ItemIcon {
            x: x + gs,
            y: y + gs,
            w: 16.0 * gs,
            h: 16.0 * gs,
            item_name: item.to_owned(),
            item_stack: None,
            owner: None,
            item_tints: Vec::new(),
            tint: [1.0; 4],
        });
    }
}

/// `s` cut to `max` px with `...`, and whether it was cut.
fn fit(s: &str, max: f32, fs: f32, tw: &dyn Fn(&str, f32) -> f32) -> (String, bool) {
    if tw(s, fs) <= max {
        return (s.to_owned(), false);
    }
    let mut chars: Vec<char> = s.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let cut = format!("{}...", chars.iter().collect::<String>().trim_end());
        if tw(&cut, fs) <= max {
            return (cut, true);
        }
    }
    ("...".to_owned(), true)
}

/// The Statistics screen.
#[allow(clippy::too_many_arguments)]
pub fn build(
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    input: &ProgressInput,
    stats: &StatMap,
    received: bool,
    view: &mut StatsView,
) -> ProgressAction {
    elements.push(MenuElement::BlurBackground);
    let fs = common::FONT_SIZE * gs;
    let gw = (sw / gs).floor();
    let top = TAB_BAR_H * gs;
    let bottom = sh - FOOTER_H * gs;

    // The dark backdrop between the tab bar and the footer.
    push_menu_backdrop(elements, 0.0, top, sw, (bottom - top).max(0.0), gs);
    elements.push(MenuElement::Image {
        x: 0.0,
        y: bottom,
        w: sw,
        h: 2.0 * gs,
        sprite: SpriteId::FooterSeparator,
        tint: WHITE,
    });
    tab_bar(elements, sw, gs, gw, input, view);

    let done_w = (200.0 * gs).min(sw - 16.0 * gs);
    if common::push_button(
        elements,
        input.cursor,
        ((sw - done_w) / 2.0).floor(),
        bottom + ((FOOTER_H - common::BTN_H) / 2.0).floor() * gs,
        done_w,
        common::BTN_H * gs,
        gs,
        fs,
        "Done",
        true,
    ) && input.clicked
    {
        return ProgressAction::Back;
    }

    if !received {
        let msg = crate::lang::translate("multiplayer.downloadingStats")
            .unwrap_or("Retrieving statistics...");
        let w = (input.text_width)(msg, fs);
        text(
            elements,
            ((sw - w) / 2.0).floor(),
            ((top + bottom) / 2.0 - 4.0 * gs).floor(),
            msg,
            WHITE,
            fs,
        );
        return ProgressAction::None;
    }

    if view.tab == Tab::General {
        general(elements, sw, sh, gs, gw, top, bottom, input, stats, view);
    } else {
        table(elements, sw, sh, gs, gw, top, bottom, input, stats, view);
    }
    ProgressAction::None
}

/// Vanilla `TabNavigationBar`, as Create World draws it: the tabs at most
/// 400 across, the chosen one open onto the backdrop with its label
/// underlined, the header separator either side.
fn tab_bar(
    elements: &mut Vec<MenuElement>,
    sw: f32,
    gs: f32,
    gw: f32,
    input: &ProgressInput,
    view: &mut StatsView,
) {
    let fs = common::FONT_SIZE * gs;
    let tab_h = TAB_BAR_H * gs;
    // `Mth.roundToward(.., 2)`.
    let even = |v: f32| (v.floor() / 2.0).ceil() * 2.0;
    let tabs_w = gw.min(TAB_BAR_MAX_W) - TAB_BAR_MARGIN;
    let tab_w = even(tabs_w / Tab::ALL.len() as f32) * gs;
    let bar_x = even((gw - tabs_w) / 2.0) * gs;
    let tabs_end = bar_x + tab_w * Tab::ALL.len() as f32;
    for (i, tab) in Tab::ALL.into_iter().enumerate() {
        let x = bar_x + tab_w * i as f32;
        let active = view.tab == tab;
        let hovered = common::hit_test(input.cursor, [x, 0.0, tab_w, tab_h]);
        #[cfg(feature = "test-harness")]
        crate::harness::buttons::note(tab.label(), [x, 0.0, tab_w, tab_h]);
        let sprite = match (active, hovered) {
            (true, true) => SpriteId::TabSelectedHighlighted,
            (true, false) => SpriteId::TabSelected,
            (false, true) => SpriteId::TabHighlighted,
            (false, false) => SpriteId::Tab,
        };
        elements.push(MenuElement::NineSlice {
            x,
            y: 0.0,
            w: tab_w,
            h: tab_h,
            sprite,
            border: 2.0 * gs,
            tint: WHITE,
        });
        let label_top = if active {
            push_menu_backdrop(
                elements,
                x + 2.0 * gs,
                2.0 * gs,
                tab_w - 4.0 * gs,
                tab_h - 2.0 * gs,
                gs,
            );
            0.0
        } else {
            3.0 * gs
        };
        elements.push(MenuElement::Text {
            x: x + tab_w / 2.0,
            y: (label_top + (tab_h - label_top - fs) / 2.0).floor(),
            text: tab.label().into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        if active {
            let uw = (input.text_width)(tab.label(), fs).min(tab_w - 4.0 * gs);
            rect(
                elements,
                (x + (tab_w - uw) / 2.0).floor(),
                tab_h - 2.0 * gs,
                uw,
                gs,
                WHITE,
            );
        }
        if input.clicked && hovered && !active {
            view.switch_tab(tab);
        }
    }
    for (x, w) in [(0.0, bar_x), (tabs_end, sw - tabs_end)] {
        elements.push(MenuElement::Image {
            x,
            y: tab_h - 2.0 * gs,
            w,
            h: 2.0 * gs,
            sprite: SpriteId::HeaderSeparator,
            tint: WHITE,
        });
    }
}

/// The lists' width and left edge, in GUI px: centred, at most `widest`,
/// with room either side for the scrollbar.
fn block(gw: f32, widest: f32) -> (f32, f32) {
    let w = (gw - 2.0 * SIDE).min(widest).max(0.0).floor();
    (((gw - w) / 2.0).floor(), w)
}

/// How many summary cells go in a row of `w`.
pub fn summary_columns(w: f32) -> usize {
    (((w + GAP) / (SUMMARY_CELL_MIN_W + GAP)).floor() as usize).clamp(1, 4)
}

/// Sections into columns: each to the shorter, in order. Returns each
/// section's column and its top, from the first section's, in GUI px, and
/// the columns' height.
pub fn place_sections(heights: &[f32], columns: usize) -> (Vec<(usize, f32)>, f32) {
    let mut tops = vec![0.0f32; columns.max(1)];
    let mut placed = Vec::with_capacity(heights.len());
    for h in heights {
        let (col, _) =
            tops.iter().enumerate().fold(
                (0, f32::MAX),
                |best, (i, t)| if *t < best.1 { (i, *t) } else { best },
            );
        placed.push((col, tops[col]));
        tops[col] += h;
    }
    (placed, tops.into_iter().fold(0.0, f32::max))
}

fn section_h(rows: usize) -> f32 {
    SECTION_HEADER_H + rows as f32 * ROW_H + SECTION_GAP
}

/// General: the summary, then each section's rows.
#[allow(clippy::too_many_arguments)]
fn general(
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    gw: f32,
    top: f32,
    bottom: f32,
    input: &ProgressInput,
    stats: &StatMap,
    view: &mut StatsView,
) {
    let fs = common::FONT_SIZE * gs;
    let tw = input.text_width;
    let (bx, bw) = block(gw, 520.0);

    // The layout in GUI px from the list's top.
    let cols = summary_columns(bw);
    let cell_w = ((bw - GAP * (cols as f32 - 1.0)) / cols as f32).floor();
    let cell_count = view.cache(stats).summary.len();
    let summary_rows = cell_count.div_ceil(cols);
    let summary_h = summary_rows as f32 * (SUMMARY_CELL_H + GAP) - GAP;
    let sections_top = 6.0 + summary_h + 10.0;
    let two = bw >= TWO_COLUMNS_W;
    let section_cols = if two { 2 } else { 1 };
    let col_w = if two {
        ((bw - COLUMN_GAP) / 2.0).floor()
    } else {
        bw
    };
    let heights: Vec<f32> = view
        .cache(stats)
        .sections
        .iter()
        .map(|(_, rows)| section_h(rows.len()))
        .collect();
    let (placed, sections_h) = place_sections(&heights, section_cols);
    let total = (sections_top + sections_h) * gs;

    let view_h = (bottom - top).max(0.0);
    let track_x = (bx + bw + 4.0).min(gw - 7.0) * gs;
    let over = common::hit_test(input.cursor, [0.0, top, sw, view_h]);
    view.scroll_list(input, over, track_x, top, view_h, total, gs);
    let scroll = view.scroll.round();
    let cache = view.cache(stats);

    elements.push(MenuElement::ScissorPush {
        x: 0.0,
        y: top,
        w: sw,
        h: view_h,
    });
    let origin = top - scroll;
    let visible = |y: f32, h: f32| y + h > top && y < bottom;
    let (cx, cy) = input.cursor;
    let mut tooltip: Option<String> = None;

    // The summary's cells.
    for (i, cell) in cache.summary.iter().enumerate() {
        let (row, col) = (i / cols, i % cols);
        let x = (bx + col as f32 * (cell_w + GAP)) * gs;
        let y = origin + (6.0 + row as f32 * (SUMMARY_CELL_H + GAP)) * gs;
        if !visible(y, SUMMARY_CELL_H * gs) {
            continue;
        }
        rect(elements, x, y, cell_w * gs, SUMMARY_CELL_H * gs, CELL_BG);
        slot_icon(elements, x + 2.0 * gs, y + 2.0 * gs, Some(cell.icon), gs);
        let text_x = x + 24.0 * gs;
        let room = (cell_w - 26.0) * gs;
        let (label, cut) = fit(cell.label, room, fs, tw);
        text(elements, text_x, y + 2.0 * gs, &label, LABEL, fs);
        let (value, value_cut) = fit(&cell.value, room, fs, tw);
        text(elements, text_x, y + 12.0 * gs, &value, WHITE, fs);
        if (cut || value_cut)
            && cy >= top
            && cy < bottom
            && common::hit_test((cx, cy), [x, y, cell_w * gs, SUMMARY_CELL_H * gs])
        {
            tooltip = Some(format!("{}: {}", cell.label, cell.value));
        }
    }

    // The sections.
    for ((section, rows), (col, at)) in cache.sections.iter().zip(&placed) {
        let x = (bx + *col as f32 * (col_w + COLUMN_GAP)) * gs;
        let y = origin + (sections_top + at) * gs;
        let w = col_w * gs;
        if visible(y, SECTION_HEADER_H * gs) {
            text(
                elements,
                x + 2.0 * gs,
                y + 2.0 * gs,
                section.title(),
                WHITE,
                fs,
            );
            rect(elements, x, y + 11.0 * gs, w, gs, RULE);
        }
        for (i, row) in rows.iter().enumerate() {
            let ry = y + (SECTION_HEADER_H + i as f32 * ROW_H) * gs;
            if !visible(ry, ROW_H * gs) {
                continue;
            }
            if i % 2 == 1 {
                rect(elements, x, ry, w, ROW_H * gs, STRIPE);
            }
            let color = if i % 2 == 0 { WHITE } else { ROW_GREY };
            let vw = tw(&row.value, fs);
            let ty = ry + 2.0 * gs;
            text(
                elements,
                x + w - 3.0 * gs - vw,
                ty,
                &row.value,
                if row.zero { ZERO } else { color },
                fs,
            );
            let (name, cut) = fit(&row.name, w - vw - 10.0 * gs, fs, tw);
            text(elements, x + 3.0 * gs, ty, &name, color, fs);
            if cut && cy >= top && cy < bottom && common::hit_test((cx, cy), [x, ry, w, ROW_H * gs])
            {
                tooltip = Some(row.name.clone());
            }
        }
    }
    elements.push(MenuElement::ScissorPop);
    push_scrollbar(
        elements,
        track_x,
        top,
        view_h,
        total,
        scroll,
        gs,
        MIN_THUMB * gs,
    );
    if let Some(tip) = tooltip {
        common::push_tooltip(elements, input.cursor, sw, sh, gs, &tip);
    }
}

/// Blocks, Items or Mobs: a header row of columns that sort, over rows of
/// an icon, a name and the counts.
#[allow(clippy::too_many_arguments)]
fn table(
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    gw: f32,
    top: f32,
    bottom: f32,
    input: &ProgressInput,
    stats: &StatMap,
    view: &mut StatsView,
) {
    let fs = common::FONT_SIZE * gs;
    let tw = input.text_width;
    let tab = view.tab;
    let cols = columns(tab);
    let sort = view.sort[tab.index()];
    let gui_w = |s: &str| (tw(s, fs) / gs).ceil();

    // Column widths fit their widest count and, for a text header, the
    // header and its arrow.
    let (_, avail) = block(gw, f32::MAX);
    let header_w = |c: &Column| {
        if c.sprite.is_some() {
            18.0
        } else {
            gui_w(c.label) + 16.0
        }
    };
    let widths = |values: &[f32]| -> Vec<f32> {
        cols.iter()
            .zip(values)
            .map(|(c, v)| TABLE_COL_MIN_W.max(header_w(c) + 6.0).max(v + 8.0))
            .collect()
    };
    let (row_count, widest_name, full, short) = {
        let cache = view.cache(stats);
        let widest_name = cache
            .rows
            .iter()
            .map(|r| gui_w(&r.name))
            .fold(0.0f32, f32::max);
        let widest = |format: fn(i64) -> String| -> Vec<f32> {
            (0..cols.len())
                .map(|c| {
                    cache
                        .rows
                        .iter()
                        .map(|r| gui_w(&format(i64::from(r.values[c]))))
                        .fold(0.0f32, f32::max)
                })
                .collect()
        };
        (
            cache.rows.len(),
            widest_name,
            widest(format_count),
            widest(format_compact),
        )
    };
    // Where whole counts leave the names too little room, they shorten
    // (`1.2M`); where even those don't fit, the columns share what's left.
    let min_name = 60.0;
    let mut compact = false;
    let mut col_ws = widths(&full);
    if min_name + col_ws.iter().sum::<f32>() > avail {
        compact = true;
        col_ws = widths(&short);
        let n = cols.len() as f32;
        if min_name + col_ws.iter().sum::<f32>() > avail {
            let each = ((avail - min_name) / n).floor().max(24.0);
            col_ws = vec![each; cols.len()];
        }
    }
    let cols_w: f32 = col_ws.iter().sum();
    let name_w = (widest_name + 28.0)
        .clamp(110.0, 230.0)
        .min(avail - cols_w)
        .max(min_name)
        .floor();
    let table_w = name_w + cols_w;
    let tx = ((gw - table_w) / 2.0).floor().max(2.0);
    // Each column's right edge, in GUI px, where its header and counts end.
    let col_right = |c: usize| tx + name_w + col_ws[..=c].iter().sum::<f32>() - 2.0;

    let (cx, cy) = input.cursor;
    let mut tooltip: Option<String> = None;

    // The header row, above the scrolling rows.
    let hy = top + 3.0 * gs;
    let header_label = name_header(tab);
    let name_rect = [tx * gs, hy, (name_w - 4.0) * gs, 20.0 * gs];
    #[cfg(feature = "test-harness")]
    crate::harness::buttons::note(header_label, name_rect);
    let name_sorted = matches!(sort, Sort::NameAsc | Sort::NameDesc);
    let name_hover = common::hit_test(input.cursor, name_rect);
    text(
        elements,
        (tx + 2.0) * gs,
        hy + 6.0 * gs,
        header_label,
        if name_sorted || name_hover {
            WHITE
        } else {
            LABEL
        },
        fs,
    );
    if name_sorted {
        let ax = tx + 2.0 + gui_w(header_label) - 2.0;
        let arrow = if sort == Sort::NameAsc {
            sprite::SORT_UP
        } else {
            sprite::SORT_DOWN
        };
        image(elements, ax * gs, hy + gs, 18.0 * gs, arrow);
    }
    if name_hover {
        tooltip = Some("Sort by Name".to_owned());
        if input.clicked {
            view.sort[tab.index()] = sort.click_name();
        }
    }
    for (c, column) in cols.iter().enumerate() {
        let right = col_right(c);
        let left = right - col_ws[c] + 4.0;
        let hit = [left * gs, hy, (right - left) * gs, 20.0 * gs];
        #[cfg(feature = "test-harness")]
        crate::harness::buttons::note(column.label, hit);
        let hovered = common::hit_test(input.cursor, hit);
        let arrow = match sort {
            Sort::Most(s) if s == c => Some(sprite::SORT_DOWN),
            Sort::Least(s) if s == c => Some(sprite::SORT_UP),
            _ => None,
        };
        match column.sprite {
            Some(icon) => {
                // Vanilla `renderHeader`: the icon on its header, pressed in
                // a pixel while sorted, the arrow left of it.
                let hx = (right - 18.0) * gs;
                image(elements, hx, hy + gs, 18.0 * gs, sprite::HEADER);
                let press = if arrow.is_some() { gs } else { 0.0 };
                image(elements, hx + press, hy + gs + press, 18.0 * gs, icon);
                if let Some(arrow) = arrow {
                    image(elements, hx - 18.0 * gs, hy + gs, 18.0 * gs, arrow);
                }
            }
            None => {
                let w = gui_w(column.label);
                let lx = right - w;
                let color = if arrow.is_some() || hovered {
                    WHITE
                } else {
                    LABEL
                };
                text(elements, lx * gs, hy + 6.0 * gs, column.label, color, fs);
                if let Some(arrow) = arrow {
                    image(elements, (lx - 16.0) * gs, hy + gs, 18.0 * gs, arrow);
                }
            }
        }
        if hovered {
            tooltip = Some(column.tooltip.to_owned());
            if input.clicked {
                view.sort[tab.index()] = sort.click_column(c);
            }
        }
    }
    let rule_y = top + (TABLE_HEADER_H + 1.0) * gs;
    rect(elements, tx * gs, rule_y, table_w * gs, gs, RULE);

    // The rows.
    let list_top = rule_y + 2.0 * gs;
    let view_h = (bottom - list_top).max(0.0);
    let total = (row_count as f32 * TABLE_ROW_H + 4.0) * gs;
    let track_x = (tx + table_w + 4.0).min(gw - 7.0) * gs;
    let over = common::hit_test(input.cursor, [0.0, list_top, sw, view_h]);
    view.scroll_list(input, over, track_x, list_top, view_h, total, gs);
    let scroll = view.scroll.round();
    let cache = view.cache(stats);

    if cache.rows.is_empty() {
        let msg = match tab {
            Tab::Mobs => "No mobs killed, and none has killed you.",
            Tab::Items => "No items crafted, used or picked up yet.",
            _ => "No blocks mined or placed yet.",
        };
        let w = tw(msg, fs);
        text(
            elements,
            ((sw - w) / 2.0).floor(),
            list_top + 12.0 * gs,
            msg,
            LABEL,
            fs,
        );
    }
    elements.push(MenuElement::ScissorPush {
        x: 0.0,
        y: list_top,
        w: sw,
        h: view_h,
    });
    let first = ((scroll / gs) / TABLE_ROW_H).floor().max(0.0) as usize;
    for (i, row) in cache.rows.iter().enumerate().skip(first) {
        let y = list_top + 2.0 * gs + i as f32 * TABLE_ROW_H * gs - scroll;
        if y > bottom {
            break;
        }
        if i % 2 == 1 {
            rect(elements, tx * gs, y, table_w * gs, TABLE_ROW_H * gs, STRIPE);
        }
        let color = if i % 2 == 0 { WHITE } else { ROW_GREY };
        slot_icon(elements, tx * gs, y + gs, row.icon.as_deref(), gs);
        let ty = y + 6.0 * gs;
        let (name, cut) = fit(&row.name, (name_w - 26.0) * gs, fs, tw);
        text(elements, (tx + 22.0) * gs, ty, &name, color, fs);
        // The name, over its icon as vanilla's, or over a name cut short.
        let in_list = cy >= list_top && cy < bottom;
        let hover_w = if cut { name_w } else { 20.0 };
        if in_list && common::hit_test((cx, cy), [tx * gs, y, hover_w * gs, TABLE_ROW_H * gs]) {
            tooltip = Some(row.name.clone());
        }
        for (c, value) in row.values.iter().enumerate() {
            let (s, color) = if *value == 0 {
                ("-".to_owned(), ZERO)
            } else if compact {
                (format_compact(i64::from(*value)), color)
            } else {
                (format_count(i64::from(*value)), color)
            };
            let w = tw(&s, fs);
            let x = col_right(c) * gs - w;
            text(elements, x, ty, &s, color, fs);
            // A shortened count shows in full under the cursor.
            if compact
                && *value != 0
                && in_list
                && common::hit_test((cx, cy), [x, y, w, TABLE_ROW_H * gs])
            {
                tooltip = Some(format_count(i64::from(*value)));
            }
        }
    }
    elements.push(MenuElement::ScissorPop);
    push_scrollbar(
        elements,
        track_x,
        list_top,
        view_h,
        total,
        scroll,
        gs,
        MIN_THUMB * gs,
    );
    if let Some(tip) = tooltip {
        common::push_tooltip(elements, input.cursor, sw, sh, gs, &tip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(entries: &[(StatKind, &str, i32)]) -> StatMap {
        entries
            .iter()
            .map(|(k, e, v)| ((*k, (*e).to_owned()), *v))
            .collect()
    }

    #[test]
    fn durations_read_as_hours_and_minutes() {
        assert_eq!(format_duration(0), "0s");
        assert_eq!(format_duration(20 * 45), "45s");
        assert_eq!(format_duration(20 * (12 * 60 + 5)), "12m 5s");
        // 754.2 minutes, as vanilla showed it.
        assert_eq!(format_duration(20 * 60 * 754 + 20 * 12), "12h 34m");
        assert_eq!(format_duration(20 * 3600 * 1234), "1,234h 0m");
        assert_eq!(format_duration(-5), "0s");
    }

    #[test]
    fn distances_pick_their_unit() {
        assert_eq!(format_distance(0), "0 cm");
        assert_eq!(format_distance(85), "85 cm");
        assert_eq!(format_distance(1234), "12.3 m");
        assert_eq!(format_distance(99_999), "1000.0 m");
        assert_eq!(format_distance(456_000), "4.56 km");
        assert_eq!(format_distance(123_456_789), "1,234.57 km");
    }

    #[test]
    fn counts_and_damage_format() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1000), "1,000");
        assert_eq!(format_count(1_234_567), "1,234,567");
        assert_eq!(format_count(-1234), "-1,234");
        assert_eq!(format_compact(9_999), "9,999");
        assert_eq!(format_compact(12_345), "12.3K");
        assert_eq!(format_compact(999_949), "999.9K");
        assert_eq!(format_compact(999_999), "1.0M");
        assert_eq!(format_compact(1_234_567), "1.2M");
        assert_eq!(format_compact(2_147_483_647), "2.1B");
        assert_eq!(format_damage(125), "12.5");
        assert_eq!(format_damage(123_450), "12,345.0");
        assert_eq!(format_custom("damage_taken", 40), "4.0");
        assert_eq!(format_custom("walk_one_cm", 150_000), "1.50 km");
        assert_eq!(format_custom("play_time", 20 * 90), "1m 30s");
        assert_eq!(format_custom("jump", 7), "7");
    }

    #[test]
    fn statistics_go_in_their_sections() {
        assert_eq!(categorize("play_time").0, Section::Time);
        assert_eq!(categorize("sneak_time").0, Section::Time);
        assert_eq!(categorize("sprint_one_cm").0, Section::Movement);
        assert_eq!(categorize("jump").0, Section::Movement);
        // A distance vanilla doesn't have yet still goes with the others.
        assert_eq!(categorize("glide_one_cm"), (Section::Movement, usize::MAX));
        assert_eq!(categorize("damage_blocked_by_shield").0, Section::Combat);
        assert_eq!(categorize("deaths").0, Section::Combat);
        assert_eq!(categorize("mob_kills").0, Section::Combat);
        assert_eq!(categorize("open_chest").0, Section::Containers);
        assert_eq!(categorize("inspect_hopper").0, Section::Containers);
        assert_eq!(
            categorize("interact_with_crafting_table").0,
            Section::Workstations
        );
        assert_eq!(categorize("interact_with_furnace").0, Section::Workstations);
        assert_eq!(categorize("traded_with_villager").0, Section::Interactions);
        assert_eq!(categorize("sleep_in_bed").0, Section::Interactions);
        assert_eq!(categorize("leave_game").0, Section::Other);
        assert_eq!(categorize("fish_caught").0, Section::Other);
        // Play time leads its section.
        assert!(categorize("play_time").1 < categorize("time_since_death").1);
    }

    #[test]
    fn every_vanilla_statistic_is_listed_once() {
        let sections = general_sections(&StatMap::new());
        let listed: usize = sections.iter().map(|(_, rows)| rows.len()).sum();
        assert_eq!(listed, CustomStat::ALL.len());
        assert_eq!(sections[0].0, Section::Time);
        assert_eq!(sections[0].1[0].key, "play_time");
        assert!(sections.iter().all(|(_, rows)| rows.iter().all(|r| r.zero)));
    }

    #[test]
    fn a_servers_own_statistic_goes_in_other() {
        let s = stats(&[(StatKind::Custom, "pvp_wins", 3)]);
        let sections = general_sections(&s);
        let (section, rows) = sections.last().unwrap();
        assert_eq!(*section, Section::Other);
        let row = rows.iter().find(|r| r.key == "pvp_wins").unwrap();
        assert_eq!(row.value, "3");
        assert!(!row.zero);
    }

    #[test]
    fn summary_totals_distance_blocks_and_crafts() {
        let s = stats(&[
            (StatKind::Custom, "play_time", 20 * 3600 * 2 + 20 * 60 * 5),
            (StatKind::Custom, "walk_one_cm", 50_000),
            (StatKind::Custom, "sprint_one_cm", 40_000),
            (StatKind::Custom, "fall_one_cm", 10_000),
            (StatKind::Custom, "jump", 1500),
            (StatKind::Custom, "damage_dealt", 205),
            (StatKind::Mined, "stone", 30),
            (StatKind::Mined, "dirt", 12),
            (StatKind::Used, "stone", 7),
            (StatKind::Used, "diamond_sword", 99),
            (StatKind::Crafted, "stick", 8),
            (StatKind::Crafted, "crafting_table", 1),
        ]);
        assert_eq!(total_distance_cm(&s), 100_000);
        let cells = summary(&s);
        let value = |label: &str| {
            cells
                .iter()
                .find(|c| c.label == label)
                .map(|c| c.value.clone())
                .unwrap()
        };
        assert_eq!(cells[0].label, "Play Time");
        assert_eq!(value("Play Time"), "2h 5m");
        assert_eq!(value("Distance Travelled"), "1.00 km");
        assert_eq!(value("Blocks Mined"), "42");
        assert_eq!(value("Blocks Placed"), "7");
        assert_eq!(value("Items Crafted"), "9");
        assert_eq!(value("Jumps"), "1,500");
        assert_eq!(value("Damage Dealt"), "20.5");
        assert_eq!(value("Deaths"), "0");
    }

    #[test]
    fn tables_split_blocks_from_items_and_sort() {
        let s = stats(&[
            (StatKind::Mined, "stone", 30),
            (StatKind::Used, "stone", 5),
            (StatKind::Mined, "dirt", 50),
            (StatKind::Crafted, "stick", 8),
            (StatKind::Used, "diamond_sword", 3),
            (StatKind::Killed, "zombie", 4),
            (StatKind::KilledBy, "skeleton", 2),
        ]);
        let ids = |rows: &[TableRow]| rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        let mut blocks = table_rows(&s, Tab::Blocks);
        assert_eq!(ids(&blocks), ["dirt", "stone"]);
        assert_eq!(blocks[1].values, [30, 5, 0, 0, 0]);
        let mut items = table_rows(&s, Tab::Items);
        items.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(ids(&items), ["diamond_sword", "stick"]);
        let mobs = table_rows(&s, Tab::Mobs);
        assert_eq!(ids(&mobs), ["skeleton", "zombie"]);
        assert_eq!(mobs[1].values, [4, 0]);
        assert_eq!(mobs[1].icon.as_deref(), Some("zombie_spawn_egg"));

        // Placed, most first, then least first, then by name again.
        let sort = Sort::default().click_column(1);
        assert_eq!(sort, Sort::Most(1));
        sort_rows(&mut blocks, sort);
        assert_eq!(ids(&blocks), ["stone", "dirt"]);
        assert_eq!(sort.click_column(1), Sort::Least(1));
        assert_eq!(sort.click_column(1).click_column(1), Sort::NameAsc);
        assert_eq!(sort.click_column(0), Sort::Most(0));
        assert_eq!(Sort::NameAsc.click_name(), Sort::NameDesc);
    }

    #[test]
    fn layout_fits_the_width() {
        assert_eq!(summary_columns(520.0), 4);
        assert_eq!(summary_columns(398.0), 3);
        assert_eq!(summary_columns(292.0), 2);
        assert_eq!(summary_columns(100.0), 1);
        let (placed, h) = place_sections(&[10.0, 30.0, 5.0, 5.0], 2);
        assert_eq!(placed, [(0, 0.0), (1, 0.0), (0, 10.0), (0, 15.0)]);
        assert_eq!(h, 30.0);
        let (placed, h) = place_sections(&[10.0, 30.0], 1);
        assert_eq!(placed, [(0, 0.0), (0, 10.0)]);
        assert_eq!(h, 40.0);
        // A large GUI scale's narrow screen keeps a margin.
        assert_eq!(block(320.0, 520.0), (14.0, 292.0));
        assert_eq!(block(640.0, 520.0), (60.0, 520.0));
    }

    /// Draws every tab at a screen size and GUI scale, and checks that no
    /// text runs off the screen's sides and no two texts on a line overlap.
    fn check_layout(sw: f32, sh: f32, gs: f32) {
        let mut entries = vec![
            (StatKind::Custom, "play_time", 20 * 3600 * 1234),
            (StatKind::Custom, "walk_one_cm", 987_654_321),
            (StatKind::Custom, "damage_dealt", 12_345_678),
            (StatKind::Custom, "some_servers_very_long_statistic_name", 5),
        ];
        for name in ["stone", "oak_planks", "polished_blackstone_brick_stairs"] {
            entries.push((StatKind::Mined, name, 1_234_567));
            entries.push((StatKind::Used, name, 89));
        }
        // Every column of a row at its widest.
        for kind in [StatKind::Crafted, StatKind::PickedUp, StatKind::Dropped] {
            entries.push((kind, "stone", 1_234_567));
        }
        for name in ["diamond_sword", "netherite_upgrade_smithing_template"] {
            entries.push((StatKind::Used, name, 7));
            entries.push((StatKind::Dropped, name, 123_456));
        }
        entries.push((StatKind::Killed, "zombie_villager", 3));
        entries.push((StatKind::KilledBy, "elder_guardian", 12_345));
        let stats = stats(&entries);
        let width = |s: &str, scale: f32| s.chars().count() as f32 * 6.0 * scale / 8.0;
        let mut view = StatsView::default();
        for tab in Tab::ALL {
            view.switch_tab(tab);
            for scroll in [0.0, -1000.0] {
                let input = ProgressInput {
                    cursor: (sw / 2.0, sh / 2.0),
                    clicked: false,
                    held: false,
                    scroll,
                    text_width: &width,
                };
                let mut elements = Vec::new();
                build(&mut elements, sw, sh, gs, &input, &stats, true, &mut view);
                let texts: Vec<(f32, f32, f32, &str)> = elements
                    .iter()
                    .filter_map(|e| match e {
                        MenuElement::Text {
                            x,
                            y,
                            text,
                            scale,
                            centered: false,
                            ..
                        } => Some((*x, *y, width(text, *scale), text.as_str())),
                        _ => None,
                    })
                    .collect();
                for &(x, _, w, t) in &texts {
                    assert!(
                        x >= 0.0 && x + w <= sw,
                        "{tab:?} at {sw}x{sh}, scale {gs}: {t:?} runs off the screen"
                    );
                }
                for (i, a) in texts.iter().enumerate() {
                    for b in &texts[i + 1..] {
                        let overlap = a.1 == b.1 && a.0 < b.0 + b.2 && b.0 < a.0 + a.2;
                        assert!(
                            !overlap,
                            "{tab:?} at {sw}x{sh}, scale {gs}: {:?} overlaps {:?}",
                            a.3, b.3
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_overlaps_or_runs_off_at_any_size() {
        // The test window at each GUI scale (from 320 GUI px across), the
        // smallest window vanilla's scale allows, and a wide one.
        for gs in [1.0, 2.0, 3.0, 4.0] {
            check_layout(1280.0, 685.0, gs);
        }
        check_layout(320.0, 240.0, 1.0);
        check_layout(640.0, 480.0, 2.0);
        check_layout(3840.0, 2160.0, 3.0);
    }
}
