//! Eternal: inventory extras.
//!
//! - Tooltips show durability and food values without advanced tooltips.
//! - Container screens get a search box above the panel; slots whose item
//!   doesn't match what's typed are dimmed.
//! - Middle-clicking a slot outside creative sorts its section (a chest's own
//!   slots, or the inventory's main rows): stacks merge, then sort by item. As
//!   the Client Sort mod does, the clicks go out one at a time, each after a
//!   random wait between Controls' Sort Delay Min and Max. Before each one the
//!   section must still hold what the last click left; if anything else changed
//!   it (a pickup, the server correcting a slot), the sort stops and puts down
//!   whatever it was carrying. Clicking anything yourself stops it too.
//! - Middle-clicking a hotbar slot locks it: nothing moves it, throws from it
//!   or drops it with Q until it's unlocked. Locks are kept on disk.
//!
//! The container code calls in here at a few marked points.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pomme_item::ItemStack;
use pomme_item::components::{Food, MaxStackSize};
use pomme_item::defaults::ItemKindExt;

use crate::player::click::{ClickOperation, PickupClick, SwapClick};
use crate::player::menu_click::{self, BundleClick, ContainerKind};
use crate::renderer::pipelines::menu_overlay::{MenuElement, TooltipLine};
use crate::ui::common;
use crate::ui::text_edit::{SystemClipboard, TextFieldState, TextInputEvent};

/// The search box, in GUI pixels.
const SEARCH_W: f32 = 90.0;
const SEARCH_H: f32 = 12.0;

#[derive(Default)]
struct State {
    search: Option<TextFieldState>,
    focused: bool,
    /// This frame's panel: x, y, width and scale.
    panel: Option<(f32, f32, f32, f32)>,
    /// This frame's hotbar slots: menu slot and hotbar column.
    hotbar: Vec<(u16, u8)>,
    sort: Option<Sort>,
    locked: Option<u16>,
}

/// A sort under way: the clicks to go, and what the section and cursor
/// should hold now.
struct Sort {
    section: Vec<u16>,
    steps: VecDeque<SortStep>,
    expect: (Vec<ItemStack>, ItemStack),
    last_click: Instant,
    /// How long this click waits: picked afresh after each one.
    wait: Option<Duration>,
}

/// A random wait in `ms`, to the millisecond.
fn pick_wait(ms: &std::ops::RangeInclusive<u64>) -> Duration {
    let (lo, hi) = (*ms.start(), (*ms.end()).max(*ms.start()));
    Duration::from_millis(fastrand::u64(lo..=hi))
}

/// One sort click, and what it leaves in the section and on the cursor.
struct SortStep {
    op: ClickOperation,
    after: (Vec<ItemStack>, ItemStack),
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Sets the folder `locked_slots.json` lives in.
pub fn set_dir(dir: PathBuf) {
    *DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
}

fn locks_path() -> Option<PathBuf> {
    let dir = DIR.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    Some(dir.join("locked_slots.json"))
}

fn locked_mask(state: &mut State) -> u16 {
    *state.locked.get_or_insert_with(|| {
        locks_path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|json| serde_json::from_str::<Vec<u8>>(&json).ok())
            .map_or(0, |cols| cols.iter().fold(0, |mask, col| mask | 1 << col))
    })
}

/// Whether hotbar column `col` (0 to 8) is locked.
pub fn is_locked(col: u8) -> bool {
    STATE.with(|state| locked_mask(&mut state.borrow_mut()) & (1 << col) != 0)
}

fn toggle_lock(state: &mut State, col: u8) {
    let mask = locked_mask(state) ^ (1 << col);
    state.locked = Some(mask);
    let cols: Vec<u8> = (0..9).filter(|c| mask & (1 << c) != 0).collect();
    if let Some(path) = locks_path()
        && let Ok(json) = serde_json::to_string(&cols)
    {
        let _ = std::fs::write(path, json);
    }
}

// --- Tooltips ---

/// Durability and food lines for `stack`'s tooltip.
pub fn tooltip_lines(
    lines: &mut Vec<TooltipLine>,
    stack: &pomme_item::ItemStackData,
    advanced: bool,
) {
    // Advanced tooltips already show durability.
    // `durability` gives the damage taken; what's left is the rest.
    if !advanced && let Some((damage, max)) = stack.durability() {
        let left = max - damage;
        let frac = left as f32 / max.max(1) as f32;
        let color = if frac > 0.5 {
            common::rgb(0x55ff55)
        } else if frac > 0.2 {
            common::rgb(0xffff55)
        } else {
            common::rgb(0xff5555)
        };
        lines.push(TooltipLine::new(
            format!("Durability: {left} / {max}"),
            color,
        ));
    }
    if let Some(food) = stack.component::<Food>() {
        lines.push(TooltipLine::new(
            format!(
                "Hunger: {}  Saturation: {:.1}",
                food.nutrition, food.saturation
            ),
            common::rgb(0xffaa00),
        ));
    }
}

// --- Search ---

fn stack_matches(stack: &ItemStack, query: &str) -> bool {
    let Some(data) = stack.as_present() else {
        return false;
    };
    let query = query.to_lowercase();
    crate::lang::item_display_name(data.kind)
        .to_lowercase()
        .contains(&query)
        || crate::player::inventory::item_resource_name(data.kind)
            .contains(&query.replace(' ', "_"))
}

/// Notes this frame's container panel, as slot drawing starts.
pub fn note_panel(ox: f32, oy: f32, w: f32, scale: f32) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.panel = Some((ox, oy, w, scale));
        state.hotbar.clear();
    });
}

/// Notes that menu slot `num` is hotbar column `col`, before it's drawn.
pub fn note_hotbar(num: u16, col: u8) {
    STATE.with(|state| state.borrow_mut().hotbar.push((num, col)));
}

fn hotbar_col(state: &State, num: u16) -> Option<u8> {
    state
        .hotbar
        .iter()
        .find(|(slot, _)| *slot == num)
        .map(|(_, col)| *col)
}

/// After a slot is drawn: dims it when a search leaves it out, and marks
/// it when it's a locked hotbar slot.
pub fn slot_drawn(elements: &mut Vec<MenuElement>, rect: [f32; 4], item: &ItemStack, num: u16) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let [x, y, w, h] = rect;
        if let Some(col) = hotbar_col(&state, num)
            && locked_mask(&mut state) & (1 << col) != 0
        {
            let edge = (w / 18.0).max(1.0);
            let red = [1.0, 0.3, 0.3, 0.9];
            for r in [
                [x, y, w, edge],
                [x, y + h - edge, w, edge],
                [x, y, edge, h],
                [x + w - edge, y, edge, h],
            ] {
                elements.push(rect_element(r, red));
            }
        }
        let query = state
            .search
            .as_ref()
            .map(|field| field.value().trim().to_owned())
            .unwrap_or_default();
        if !query.is_empty() && !stack_matches(item, &query) {
            elements.push(rect_element(rect, [0.0, 0.0, 0.0, 0.6]));
        }
    });
}

fn rect_element([x, y, w, h]: [f32; 4], color: [f32; 4]) -> MenuElement {
    MenuElement::Rect {
        x,
        y,
        w,
        h,
        corner_radius: 0.0,
        color,
    }
}

/// Whether the search box is taking the keyboard.
pub fn search_focused() -> bool {
    STATE.with(|state| state.borrow().focused)
}

/// Ends the search with the screen it was in.
pub fn screen_closed() {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.search = None;
        state.focused = false;
        state.panel = None;
        state.sort = None;
    });
}

/// This frame's input for the search box.
pub struct SearchInput<'a> {
    pub cursor: (f32, f32),
    pub clicked: bool,
    pub enter: bool,
    pub text_events: &'a [TextInputEvent],
    pub width_fn: &'a dyn Fn(&str, f32) -> f32,
}

/// Draws the search box over the panel's top right and takes its input.
/// True when it took this frame's click, which the screen then ignores.
pub fn search_frame(elements: &mut Vec<MenuElement>, input: SearchInput<'_>) -> bool {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let Some((ox, oy, w, scale)) = state.panel else {
            return false;
        };
        let bw = SEARCH_W * scale;
        let bh = SEARCH_H * scale;
        let rect = [ox + w - bw, oy - bh - 2.0 * scale, bw, bh];
        let hit = common::hit_test(input.cursor, rect);
        if input.clicked {
            state.focused = hit;
        }
        if state.focused && input.enter {
            state.focused = false;
        }
        let focused = state.focused;
        let field = state.search.get_or_insert_with(|| TextFieldState::new(50));
        field.set_focused(focused);
        let fs = common::FONT_SIZE * scale;
        let inner_w = bw - 6.0 * scale;
        let wf = |t: &str| (input.width_fn)(t, fs);
        if focused {
            let mut clipboard = SystemClipboard;
            for event in input.text_events {
                field.handle(event, &mut clipboard, inner_w, &wf);
            }
        }
        let border = if focused {
            [1.0, 1.0, 1.0, 1.0]
        } else {
            [0.63, 0.63, 0.63, 1.0]
        };
        elements.push(rect_element(rect, border));
        elements.push(rect_element(
            [
                rect[0] + scale,
                rect[1] + scale,
                bw - 2.0 * scale,
                bh - 2.0 * scale,
            ],
            [0.0, 0.0, 0.0, 1.0],
        ));
        let text_x = rect[0] + 3.0 * scale;
        let text_y = rect[1] + (bh - fs) / 2.0 + scale;
        if field.value().is_empty() && !focused {
            elements.push(MenuElement::Text {
                x: text_x,
                y: text_y,
                text: "Search...".into(),
                scale: fs,
                color: [0.5, 0.5, 0.5, 1.0],
                centered: false,
            });
        } else {
            let info = field.render_info(inner_w, true, &wf);
            let shown = &field.value()[info.display_start..info.display_end];
            common::push_field_text(
                elements,
                &info,
                shown,
                None,
                text_x,
                text_y,
                fs,
                scale,
                scale,
                common::WHITE,
                None,
                &wf,
            );
        }
        input.clicked && hit
    })
}

// --- Locks ---

/// Drops the clicks that would move a locked hotbar slot's stack.
pub fn filter_locked(ops: &mut Vec<ClickOperation>) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let mask = locked_mask(&mut state);
        if mask == 0 {
            return;
        }
        let locked_slot = |num: u16| hotbar_col(&state, num).is_some_and(|c| mask & (1 << c) != 0);
        ops.retain(|op| match op {
            ClickOperation::Swap(SwapClick {
                source_slot,
                target_slot,
            }) => {
                !locked_slot(*source_slot) && !(*target_slot < 9 && mask & (1 << target_slot) != 0)
            }
            ClickOperation::QuickCraft(_) => true,
            other => other.slot_num().is_none_or(|num| !locked_slot(num)),
        });
    });
}

// --- Sorting ---

/// What a middle-click over `hovered` does outside creative: lock or unlock
/// a hotbar slot, or sort the section it's in. `container` is the range of
/// the open container's own storage slots (none for crafting and the like),
/// `main` the inventory's three main rows. True when it did something, so
/// the click goes no further.
pub fn middle_click(
    hovered: u16,
    kind: ContainerKind,
    slots: &[ItemStack],
    cursor: &ItemStack,
    container: Option<std::ops::Range<u16>>,
    main: std::ops::Range<u16>,
) -> bool {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if let Some(col) = hotbar_col(&state, hovered) {
            toggle_lock(&mut state, col);
            return true;
        }
        if cursor.is_present() || state.sort.is_some() {
            return false;
        }
        let section: Vec<u16> = match container {
            Some(range) if range.contains(&hovered) => range,
            _ if main.contains(&hovered) => main,
            _ => return false,
        }
        .collect();
        let steps = sort_clicks(kind, slots, &section);
        if !steps.is_empty() {
            state.sort = Some(Sort {
                expect: (section_of(slots, &section), ItemStack::Empty),
                section,
                steps: steps.into(),
                // The first click waits too.
                last_click: Instant::now(),
                wait: None,
            });
        }
        true
    })
}

fn section_of(slots: &[ItemStack], section: &[u16]) -> Vec<ItemStack> {
    section
        .iter()
        .map(|&s| slots.get(s as usize).cloned().unwrap_or_default())
        .collect()
}

/// The next sort click, once a random wait in `delay_ms` has passed since
/// the last. `clicked`
/// says the player clicked this frame, which stops the sort: their click
/// decides where anything carried goes. So does a section that no longer
/// holds what the last click left; then whatever the cursor carries goes
/// down in an empty slot of the section.
pub fn next_sort_click(
    now: Instant,
    delay_ms: std::ops::RangeInclusive<u64>,
    slots: &[ItemStack],
    cursor: &ItemStack,
    clicked: bool,
) -> Option<ClickOperation> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let sort = state.sort.as_mut()?;
        if clicked {
            state.sort = None;
            return None;
        }
        let wait = *sort.wait.get_or_insert_with(|| pick_wait(&delay_ms));
        if now.duration_since(sort.last_click) < wait {
            return None;
        }
        sort.last_click = now;
        sort.wait = None;
        let here = (section_of(slots, &sort.section), cursor.clone());
        if here != sort.expect {
            tracing::debug!("The inventory changed under a sort; stopping it");
            let put_down = cursor.is_present().then(|| {
                sort.section
                    .iter()
                    .copied()
                    .find(|&s| slots.get(s as usize).is_some_and(ItemStack::is_empty))
            });
            state.sort = None;
            return put_down
                .flatten()
                .map(|slot| ClickOperation::Pickup(PickupClick::Left { slot: Some(slot) }));
        }
        let step = sort.steps.pop_front()?;
        sort.expect = step.after;
        if sort.steps.is_empty() {
            state.sort = None;
        }
        Some(step.op)
    })
}

fn max_stack(stack: &ItemStack) -> i32 {
    stack.as_present().map_or(64, |data| {
        data.component::<MaxStackSize>()
            .map_or_else(|| data.kind.max_stack_size(), |size| size.count)
    })
}

/// Same item, same components; counts aside.
fn same_item(a: &ItemStack, b: &ItemStack) -> bool {
    match (a.as_present(), b.as_present()) {
        (Some(a), Some(b)) => a.kind == b.kind && a.component_patch == b.component_patch,
        _ => false,
    }
}

/// The order a sort leaves stacks in: by item, then fullest first.
fn sort_key(stack: &ItemStack) -> (bool, u32, String, i32) {
    match stack.as_present() {
        Some(data) => (
            false,
            data.kind as u32,
            format!("{:?}", data.component_patch),
            -data.count,
        ),
        None => (true, 0, String::new(), 0),
    }
}

/// The left clicks that sort `section`, worked out by playing them on a copy
/// of the menu as the server will, each with what it leaves.
fn sort_clicks(kind: ContainerKind, slots: &[ItemStack], section: &[u16]) -> Vec<SortStep> {
    let mut sim = slots.to_vec();
    let mut cursor = ItemStack::Empty;
    let mut clicks = Vec::new();
    let mut click = |sim: &mut Vec<ItemStack>, cursor: &mut ItemStack, slot: u16| {
        let op = ClickOperation::Pickup(PickupClick::Left { slot: Some(slot) });
        let changed =
            menu_click::apply_click(kind, sim, cursor, &op, false, &mut BundleClick::default());
        for (num, stack) in changed {
            if let Some(cell) = sim.get_mut(num as usize) {
                *cell = stack;
            }
        }
        clicks.push(SortStep {
            op,
            after: (section_of(sim, section), cursor.clone()),
        });
    };
    let get = |sim: &[ItemStack], slot: u16| sim.get(slot as usize).cloned().unwrap_or_default();

    // Merge part stacks of the same item, earlier slots first.
    for (i, &a) in section.iter().enumerate() {
        for &b in &section[i + 1..] {
            let (sa, sb) = (get(&sim, a), get(&sim, b));
            if same_item(&sa, &sb) && sa.count() < max_stack(&sa) {
                click(&mut sim, &mut cursor, b);
                click(&mut sim, &mut cursor, a);
                if cursor.is_present() {
                    click(&mut sim, &mut cursor, b);
                }
            }
        }
    }

    // Then put each slot's stack where the sorted order wants it.
    let mut wanted: Vec<ItemStack> = section.iter().map(|&s| get(&sim, s)).collect();
    wanted.sort_by_key(sort_key);
    for (i, &slot) in section.iter().enumerate() {
        let here = get(&sim, slot);
        if wanted[i].is_empty() {
            break;
        }
        if same_item(&here, &wanted[i]) && here.count() == wanted[i].count() {
            continue;
        }
        let Some(&from) = section[i + 1..].iter().find(|&&s| {
            let there = get(&sim, s);
            same_item(&there, &wanted[i]) && there.count() == wanted[i].count()
        }) else {
            continue;
        };
        click(&mut sim, &mut cursor, from);
        click(&mut sim, &mut cursor, slot);
        if cursor.is_present() {
            click(&mut sim, &mut cursor, from);
        }
    }
    // Anything still carried goes back to an empty slot of the section.
    if cursor.is_present()
        && let Some(&empty) = section.iter().find(|&&s| get(&sim, s).is_empty())
    {
        click(&mut sim, &mut cursor, empty);
    }
    clicks
}

/// Whether Q may drop from hotbar column `col` outside a screen.
pub fn may_drop(col: u8) -> bool {
    !is_locked(col)
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;

    fn play(kind: ContainerKind, slots: &mut [ItemStack], clicks: &[ClickOperation]) {
        let mut cursor = ItemStack::Empty;
        for op in clicks {
            for (num, stack) in menu_click::apply_click(
                kind,
                slots,
                &mut cursor,
                op,
                false,
                &mut BundleClick::default(),
            ) {
                slots[num as usize] = stack;
            }
        }
        assert!(cursor.is_empty(), "the sort left something on the cursor");
    }

    #[test]
    fn a_sort_merges_and_orders_a_chest() {
        let kind = ContainerKind::Chest { rows: 1 };
        let mut slots = vec![ItemStack::Empty; 9 + 36];
        slots[0] = ItemStack::new(ItemKind::Stone, 10);
        slots[1] = ItemStack::new(ItemKind::Dirt, 5);
        slots[3] = ItemStack::new(ItemKind::Stone, 60);
        slots[5] = ItemStack::new(ItemKind::Dirt, 7);
        let section: Vec<u16> = (0..9).collect();
        let clicks: Vec<ClickOperation> = sort_clicks(kind, &slots, &section)
            .into_iter()
            .map(|step| step.op)
            .collect();
        play(kind, &mut slots, &clicks);
        let shown: Vec<(ItemKind, i32)> = slots[..9]
            .iter()
            .filter(|s| s.is_present())
            .map(|s| (s.kind(), s.count()))
            .collect();
        let mut expected = vec![
            (ItemKind::Stone, 64),
            (ItemKind::Stone, 6),
            (ItemKind::Dirt, 12),
        ];
        expected.sort_by_key(|(kind, count)| (*kind as u32, -count));
        assert_eq!(shown, expected);
        assert!(slots[..3].iter().all(ItemStack::is_present));
    }

    /// A chest of mixed stacks whose sort is under way, and when it began.
    fn sorting(kind: ContainerKind) -> (Vec<ItemStack>, Instant) {
        STATE.with(|state| state.borrow_mut().sort = None);
        let mut slots = vec![ItemStack::Empty; 9 + 36];
        slots[0] = ItemStack::new(ItemKind::Stone, 10);
        slots[1] = ItemStack::new(ItemKind::Dirt, 5);
        slots[3] = ItemStack::new(ItemKind::Stone, 60);
        assert!(middle_click(
            0,
            kind,
            &slots,
            &ItemStack::Empty,
            Some(0..9),
            9..36
        ));
        // The sort's clock starts with the middle-click.
        (slots, Instant::now())
    }

    /// Plays one click on `slots` and `cursor`, as the client predicts it.
    fn apply(
        kind: ContainerKind,
        slots: &mut [ItemStack],
        cursor: &mut ItemStack,
        op: &ClickOperation,
    ) {
        for (num, stack) in
            menu_click::apply_click(kind, slots, cursor, op, false, &mut BundleClick::default())
        {
            slots[num as usize] = stack;
        }
    }

    #[test]
    fn a_sort_clicks_once_per_delay() {
        let kind = ContainerKind::Chest { rows: 1 };
        let (mut slots, start) = sorting(kind);
        let mut cursor = ItemStack::Empty;
        let fixed = 100..=100;
        let mut at = start;
        let mut clicks = 0;
        for _ in 0..200 {
            at += Duration::from_millis(50);
            let Some(op) = next_sort_click(at, fixed.clone(), &slots, &cursor, false) else {
                continue;
            };
            apply(kind, &mut slots, &mut cursor, &op);
            clicks += 1;
            // Never two within the delay.
            assert!(next_sort_click(at, fixed.clone(), &slots, &cursor, false).is_none());
        }
        assert!(clicks > 0);
        assert!(
            STATE.with(|state| state.borrow().sort.is_none()),
            "the sort finished"
        );
        assert_eq!(slots[0].count(), 64);
        assert!(cursor.is_empty());
    }

    #[test]
    fn a_changed_inventory_stops_the_sort_and_puts_the_cursor_down() {
        let kind = ContainerKind::Chest { rows: 1 };
        let (mut slots, start) = sorting(kind);
        let mut cursor = ItemStack::Empty;
        let delay = Duration::from_millis(100);
        let fixed = 100..=100;
        // The first click picks a stack up.
        let op =
            next_sort_click(start + delay, fixed.clone(), &slots, &cursor, false).expect("a click");
        apply(kind, &mut slots, &mut cursor, &op);
        assert!(cursor.is_present());
        // Something lands in the chest that the sort didn't put there.
        slots[8] = ItemStack::new(ItemKind::Cobblestone, 1);
        let put_down = next_sort_click(start + delay * 2, fixed.clone(), &slots, &cursor, false)
            .expect("puts the cursor down");
        let ClickOperation::Pickup(PickupClick::Left { slot: Some(slot) }) = put_down else {
            panic!("not a left click: {put_down:?}");
        };
        assert!(slots[slot as usize].is_empty());
        assert!(STATE.with(|state| state.borrow().sort.is_none()));
    }

    #[test]
    fn the_players_own_click_stops_the_sort() {
        let kind = ContainerKind::Chest { rows: 1 };
        let (slots, start) = sorting(kind);
        let delay = Duration::from_millis(100);
        let fixed = 100..=100;
        assert!(
            next_sort_click(
                start + delay,
                fixed.clone(),
                &slots,
                &ItemStack::Empty,
                true
            )
            .is_none()
        );
        assert!(STATE.with(|state| state.borrow().sort.is_none()));
    }

    #[test]
    fn each_click_waits_a_random_time_in_the_range() {
        let kind = ContainerKind::Chest { rows: 1 };
        let (mut slots, start) = sorting(kind);
        let mut cursor = ItemStack::Empty;
        let mut at = start;
        let mut last = start;
        let mut gaps = Vec::new();
        for _ in 0..2000 {
            at += Duration::from_millis(1);
            if let Some(op) = next_sort_click(at, 25..=40, &slots, &cursor, false) {
                apply(kind, &mut slots, &mut cursor, &op);
                gaps.push(at - last);
                last = at;
            }
        }
        assert!(gaps.len() > 2);
        assert!(
            gaps.iter().all(|gap| (25..=40).contains(&gap.as_millis())),
            "{gaps:?}"
        );
    }
}
