//! Eternal: the fewest-click plan for the inventory sort.
//!
//! The final layout is worked out first (stacks of one item merged, ordered by
//! item, fullest first, empty slots last). Part stacks are merged with
//! cursor chains, then what's left is permuted into place with the cursor as
//! the one temporary hand: a cycle of `k` stacks costs `k + 1` clicks and a
//! chain ending in an empty slot costs one more than its moves. Stacks
//! already where the layout wants them aren't touched, and identical stacks
//! are matched so as few as possible move.
//!
//! Every click is a plain left click, played on a copy of the menu with
//! vanilla's rules, so the plan carries what each click leaves behind.

use std::collections::HashMap;

use eternal_game::player::click::{ClickOperation, PickupClick};
use eternal_game::player::menu_click::{self, BundleClick, ContainerKind};
use pomme_item::ItemStack;

use super::item_extras::{max_stack, same_item};

/// One planned left click: the menu slot, and what the section and the
/// cursor hold afterwards.
pub struct Planned {
    pub slot: u16,
    pub after: (Vec<ItemStack>, ItemStack),
}

/// An item, and how many of it: the item is an index into `Groups`.
type Cell = Option<(usize, i32)>;

/// The distinct items in the section.
#[derive(Default)]
struct Groups {
    reps: Vec<ItemStack>,
    max: Vec<i32>,
    key: Vec<(u32, String)>,
}

impl Groups {
    fn index(&self, stack: &ItemStack) -> Option<usize> {
        self.reps.iter().position(|rep| same_item(rep, stack))
    }

    fn cell(&self, stack: &ItemStack) -> Cell {
        self.index(stack).map(|g| (g, stack.count()))
    }

    fn len(&self) -> usize {
        self.reps.len()
    }
}

/// The menu as the plan plays it.
struct Sim<'a> {
    kind: ContainerKind<'a>,
    slots: Vec<ItemStack>,
    cursor: ItemStack,
    section: &'a [u16],
    out: Vec<Planned>,
}

impl Sim<'_> {
    /// Left-clicks section position `i`.
    fn click(&mut self, i: usize) {
        let slot = self.section[i];
        let op = ClickOperation::Pickup(PickupClick::Left { slot: Some(slot) });
        let changed = menu_click::apply_click(
            self.kind,
            &self.slots,
            &mut self.cursor,
            &op,
            false,
            &mut BundleClick::default(),
        );
        for (num, stack) in changed {
            if let Some(cell) = self.slots.get_mut(num as usize) {
                *cell = stack;
            }
        }
        self.out.push(Planned {
            slot,
            after: (self.stacks(), self.cursor.clone()),
        });
    }

    fn stacks(&self) -> Vec<ItemStack> {
        self.section
            .iter()
            .map(|&s| self.slots.get(s as usize).cloned().unwrap_or_default())
            .collect()
    }

    fn cells(&self, groups: &Groups) -> Vec<Cell> {
        self.stacks().iter().map(|s| groups.cell(s)).collect()
    }
}

/// The clicks that sort `section` of the menu holding `slots`.
pub fn plan(kind: ContainerKind, slots: &[ItemStack], section: &[u16]) -> Vec<Planned> {
    // Which stack to pick up and which to pour onto first changes what the
    // permutation costs afterwards; try each way and keep the shortest that
    // ends sorted.
    let mut best: Option<(bool, Vec<Planned>)> = None;
    for variant in 0..18 {
        let (done, clicks) = plan_with(kind, slots, section, variant);
        let better = best.as_ref().is_none_or(|(d, b)| {
            (done, std::cmp::Reverse(clicks.len())) > (*d, std::cmp::Reverse(b.len()))
        });
        if better {
            best = Some((done, clicks));
        }
    }
    best.map(|(_, clicks)| clicks).unwrap_or_default()
}

/// One way of sorting; true if it ended with the layout reached.
fn plan_with(
    kind: ContainerKind,
    slots: &[ItemStack],
    section: &[u16],
    variant: usize,
) -> (bool, Vec<Planned>) {
    let mut groups = Groups::default();
    for &s in section {
        if let Some(stack) = slots.get(s as usize)
            && let Some(data) = stack.as_present()
            && groups.index(stack).is_none()
        {
            groups.reps.push(stack.clone());
            groups.max.push(max_stack(stack).max(1));
            groups
                .key
                .push((data.kind as u32, format!("{:?}", data.component_patch)));
        }
    }
    let mut sim = Sim {
        kind,
        slots: slots.to_vec(),
        cursor: ItemStack::Empty,
        section,
        out: Vec::new(),
    };
    let target = target_layout(&sim.cells(&groups), &groups);
    merge(&mut sim, &groups, &target, variant);
    permute(&mut sim, &groups, &target);
    // Anything still carried goes back to an empty slot of the section.
    if sim.cursor.is_present()
        && let Some(empty) = sim.stacks().iter().position(ItemStack::is_empty)
    {
        sim.click(empty);
    }
    let done = sim.cursor.is_empty() && sim.cells(&groups) == target;
    (done, sim.out)
}

/// What each section position should hold in the end.
fn target_layout(cells: &[Cell], groups: &Groups) -> Vec<Cell> {
    let mut list: Vec<(usize, i32)> = Vec::new();
    let mut partial = vec![0i32; groups.len()];
    for &(g, n) in cells.iter().flatten() {
        if n >= groups.max[g] {
            list.push((g, n));
        } else {
            partial[g] += n;
        }
    }
    for (g, &sum) in partial.iter().enumerate() {
        let max = groups.max[g];
        list.extend((0..sum / max).map(|_| (g, max)));
        if sum % max > 0 {
            list.push((g, sum % max));
        }
    }
    list.sort_by(|a, b| (&groups.key[a.0], -a.1).cmp(&(&groups.key[b.0], -b.1)));
    let mut target: Vec<Cell> = list.into_iter().map(Some).collect();
    target.resize(cells.len(), None);
    target
}

/// Merges each item's part stacks: pick up the least wanted one and pour it
/// over the others, fullest wanted first, so one pickup serves many stacks.
fn merge(sim: &mut Sim, groups: &Groups, target: &[Cell], variant: usize) {
    for g in 0..groups.len() {
        let max = groups.max[g];
        for _ in 0..64 {
            let mut parts: Vec<(usize, i32)> = sim
                .cells(groups)
                .iter()
                .enumerate()
                .filter_map(|(i, cell)| match cell {
                    Some((cg, n)) if *cg == g && *n < max => Some((i, *n)),
                    _ => None,
                })
                .collect();
            if parts.len() < 2 {
                break;
            }
            // Stacks in a slot this item is headed for first, then fullest.
            let wanted = |i: usize| target[i].map(|t| t.0) != Some(g);
            match variant % 6 {
                0 => parts.sort_by_key(|&(i, n)| (wanted(i), -n)),
                1 => parts.sort_by_key(|&(_, n)| -n),
                2 => parts.sort_by_key(|&(_, n)| n),
                3 => parts.sort_by_key(|&(i, n)| (wanted(i), n)),
                4 => parts.sort_by_key(|&(i, _)| i),
                _ => parts.sort_by_key(|&(i, _)| std::cmp::Reverse(i)),
            }
            let pick = match variant / 6 {
                0 => parts.len() - 1,
                1 => 0,
                _ => parts
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, p)| p.1)
                    .map_or(0, |(x, _)| x),
            };
            let (from, _) = parts.remove(pick);
            sim.click(from);
            for (i, _) in parts {
                if sim.cursor.is_empty() {
                    break;
                }
                sim.click(i);
            }
            if sim.cursor.is_present() {
                sim.click(from);
            }
        }
    }
}

/// Where the stack at each position goes. `None` for stacks that stay.
type Moves = Vec<Option<usize>>;

/// A component of the move graph: slots in order along its edges, and
/// whether the last one moves on to the first.
struct Comp {
    nodes: Vec<usize>,
    cycle: bool,
}

fn components(moves: &Moves) -> Vec<Comp> {
    let n = moves.len();
    let mut has_in = vec![false; n];
    for dest in moves.iter().flatten() {
        has_in[*dest] = true;
    }
    let mut seen = vec![false; n];
    let mut comps = Vec::new();
    // Chains start where nothing moves in.
    for start in 0..n {
        if moves[start].is_some() && !has_in[start] {
            let mut nodes = vec![start];
            seen[start] = true;
            let mut at = start;
            while let Some(next) = moves[at] {
                nodes.push(next);
                seen[next] = true;
                at = next;
            }
            comps.push(Comp {
                nodes,
                cycle: false,
            });
        }
    }
    for start in 0..n {
        if moves[start].is_some() && !seen[start] {
            let mut nodes = vec![start];
            seen[start] = true;
            let mut at = start;
            while let Some(next) = moves[at] {
                if next == start {
                    break;
                }
                nodes.push(next);
                seen[next] = true;
                at = next;
            }
            comps.push(Comp { nodes, cycle: true });
        }
    }
    comps
}

/// Whether carrying the stack from `src` onto the stack at `dest` would
/// merge instead of swap: same item, and the carried one isn't full.
fn merges_instead(cells: &[Cell], groups: &Groups, src: usize, dest: usize) -> bool {
    match (cells[src], cells[dest]) {
        (Some((a, n)), Some((b, _))) => a == b && n < groups.max[a],
        _ => false,
    }
}

/// The edges (`i` to `i + 1` along `nodes`; a cycle's last to its first)
/// that can't be done as a swap.
fn bad_edges(comp: &Comp, cells: &[Cell], groups: &Groups) -> Vec<usize> {
    let k = comp.nodes.len();
    let edges = if comp.cycle { k } else { k - 1 };
    (0..edges)
        .filter(|&i| merges_instead(cells, groups, comp.nodes[i], comp.nodes[(i + 1) % k]))
        .collect()
}

/// Clicks a component needs, or a big number if it can't be done.
fn comp_cost(comp: &Comp, cells: &[Cell], groups: &Groups) -> usize {
    let bad = bad_edges(comp, cells, groups).len();
    let k = comp.nodes.len();
    if comp.cycle {
        if bad > 1 { 1000 } else { k + 1 }
    } else {
        k + bad
    }
}

fn total_cost(moves: &Moves, cells: &[Cell], groups: &Groups) -> usize {
    components(moves)
        .iter()
        .map(|c| comp_cost(c, cells, groups))
        .sum()
}

/// Puts the merged stacks where the layout wants them.
fn permute(sim: &mut Sim, groups: &Groups, target: &[Cell]) {
    let cells = sim.cells(groups);
    let n = cells.len();
    let fixed: Vec<bool> = (0..n).map(|i| cells[i] == target[i]).collect();
    // Every stack that has to move takes a slot that wants its kind of stack.
    let mut wanting: HashMap<(usize, i32), Vec<usize>> = HashMap::new();
    for i in (0..n).rev() {
        if !fixed[i]
            && let Some(want) = target[i]
        {
            wanting.entry(want).or_default().push(i);
        }
    }
    let mut moves: Moves = vec![None; n];
    for i in 0..n {
        if !fixed[i]
            && let Some(have) = cells[i]
        {
            match wanting.get_mut(&have).and_then(Vec::pop) {
                Some(dest) => moves[i] = Some(dest),
                // The merge couldn't finish; leave the rest alone.
                None => return,
            }
        }
    }
    // Identical stacks are interchangeable: swapping where two of them go
    // can join two cycles into one, or untangle a hard edge.
    let movers: Vec<usize> = (0..n).filter(|&i| moves[i].is_some()).collect();
    let mut cost = total_cost(&moves, &cells, groups);
    loop {
        let mut better = None;
        'search: for (x, &a) in movers.iter().enumerate() {
            for &b in &movers[x + 1..] {
                if cells[a] != cells[b] {
                    continue;
                }
                moves.swap(a, b);
                let c = total_cost(&moves, &cells, groups);
                moves.swap(a, b);
                if c < cost {
                    better = Some((a, b, c));
                    break 'search;
                }
            }
        }
        let Some((a, b, c)) = better else { break };
        moves.swap(a, b);
        cost = c;
    }

    for comp in components(&moves) {
        let bad = bad_edges(&comp, &cells, groups);
        let k = comp.nodes.len();
        if comp.cycle {
            if bad.len() > 1 {
                continue;
            }
            // Start where a hard edge lands, so it's the one that closes it.
            let first = bad.first().map_or(0, |&i| (i + 1) % k);
            for step in 0..=k {
                sim.click(comp.nodes[(first + step) % k]);
            }
        } else {
            // Run the part after each hard edge first: its start empties
            // the slot the part before it ends in.
            let mut starts = vec![0];
            starts.extend(bad.iter().map(|&i| i + 1));
            starts.push(k);
            for part in (0..starts.len() - 1).rev() {
                for &node in &comp.nodes[starts[part]..starts[part + 1]] {
                    sim.click(node);
                }
                if part + 1 < starts.len() - 1 {
                    sim.click(comp.nodes[starts[part + 1]]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashSet, VecDeque};

    use pomme_registry::builtin::ItemKind as K;

    use super::*;

    const KINDS: [K; 5] = [K::Stone, K::Dirt, K::Cobblestone, K::Sand, K::Gravel];

    fn chest(rows: usize) -> (ContainerKind<'static>, Vec<ItemStack>, Vec<u16>) {
        let n = rows * 9;
        (
            ContainerKind::Chest { rows: rows as u8 },
            vec![ItemStack::Empty; n + 36],
            (0..n as u16).collect(),
        )
    }

    /// Plays `plan` from scratch on `slots` and returns the section after.
    fn play(
        kind: ContainerKind,
        slots: &[ItemStack],
        plan: &[Planned],
    ) -> (Vec<ItemStack>, ItemStack) {
        let mut slots = slots.to_vec();
        let mut cursor = ItemStack::Empty;
        for click in plan {
            let op = ClickOperation::Pickup(PickupClick::Left {
                slot: Some(click.slot),
            });
            for (num, stack) in menu_click::apply_click(
                kind,
                &slots,
                &mut cursor,
                &op,
                false,
                &mut BundleClick::default(),
            ) {
                slots[num as usize] = stack;
            }
        }
        (slots, cursor)
    }

    fn shape(stacks: &[ItemStack]) -> Vec<(u32, i32)> {
        stacks
            .iter()
            .map(|s| {
                s.as_present()
                    .map_or((u32::MAX, 0), |d| (d.kind as u32, d.count))
            })
            .collect()
    }

    /// The layout a sort should end with.
    fn expected(slots: &[ItemStack], section: &[u16]) -> Vec<(u32, i32)> {
        let mut groups = Groups::default();
        let stacks: Vec<ItemStack> = section.iter().map(|&s| slots[s as usize].clone()).collect();
        for st in &stacks {
            if let Some(d) = st.as_present()
                && groups.index(st).is_none()
            {
                groups.reps.push(st.clone());
                groups.max.push(max_stack(st));
                groups
                    .key
                    .push((d.kind as u32, format!("{:?}", d.component_patch)));
            }
        }
        let cells: Vec<Cell> = stacks.iter().map(|s| groups.cell(s)).collect();
        target_layout(&cells, &groups)
            .iter()
            .map(|c| c.map_or((u32::MAX, 0), |(g, n)| (groups.key[g].0, n)))
            .collect()
    }

    /// Clicks `plan` takes, checking it ends sorted with the cursor empty.
    fn run(kind: ContainerKind, slots: &[ItemStack], section: &[u16]) -> usize {
        let plan = plan(kind, slots, section);
        let (after, cursor) = play(kind, slots, &plan);
        assert!(cursor.is_empty(), "left something on the cursor");
        let got: Vec<ItemStack> = section.iter().map(|&s| after[s as usize].clone()).collect();
        assert_eq!(shape(&got), expected(slots, section));
        // Each click's recorded state is what really follows.
        if let Some(last) = plan.last() {
            assert_eq!(last.after.0, got);
        }
        plan.len()
    }

    /// The sort this replaced: merge pairs, then selection by swaps.
    fn old_clicks(kind: ContainerKind, slots: &[ItemStack], section: &[u16]) -> usize {
        let mut sim = slots.to_vec();
        let mut cursor = ItemStack::Empty;
        let mut count = 0;
        let mut click = |sim: &mut Vec<ItemStack>, cursor: &mut ItemStack, slot: u16| {
            let op = ClickOperation::Pickup(PickupClick::Left { slot: Some(slot) });
            for (num, stack) in
                menu_click::apply_click(kind, sim, cursor, &op, false, &mut BundleClick::default())
            {
                sim[num as usize] = stack;
            }
            count += 1;
        };
        let get = |sim: &[ItemStack], slot: u16| sim[slot as usize].clone();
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
        let mut wanted: Vec<ItemStack> = section.iter().map(|&s| get(&sim, s)).collect();
        wanted.sort_by_key(|s| match s.as_present() {
            Some(d) => (
                false,
                d.kind as u32,
                format!("{:?}", d.component_patch),
                -d.count,
            ),
            None => (true, 0, String::new(), 0),
        });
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
        count
    }

    fn put(slots: &mut [ItemStack], at: &[(usize, K, i32)]) {
        for &(i, k, n) in at {
            slots[i] = ItemStack::new(k, n);
        }
    }

    /// Fewest clicks that reach `want`, by searching every left-click
    /// sequence (the section only, small chests).
    fn fewest(
        kind: ContainerKind,
        slots: &[ItemStack],
        section: &[u16],
        want: &[(u32, i32)],
    ) -> usize {
        type State = (Vec<(u32, i32)>, (u32, i32));
        let key = |slots: &[ItemStack], cursor: &ItemStack| -> State {
            let st: Vec<ItemStack> = section.iter().map(|&s| slots[s as usize].clone()).collect();
            (shape(&st), shape(std::slice::from_ref(cursor))[0])
        };
        let mut seen: HashSet<State> = HashSet::new();
        let mut queue = VecDeque::new();
        queue.push_back((slots.to_vec(), ItemStack::Empty, 0));
        seen.insert(key(slots, &ItemStack::Empty));
        while let Some((cur, cursor, depth)) = queue.pop_front() {
            let (sec, c) = key(&cur, &cursor);
            if sec == want && c.0 == u32::MAX {
                return depth;
            }
            for &s in section {
                let mut next = cur.clone();
                let mut cur2 = cursor.clone();
                let op = ClickOperation::Pickup(PickupClick::Left { slot: Some(s) });
                for (num, stack) in menu_click::apply_click(
                    kind,
                    &next,
                    &mut cur2,
                    &op,
                    false,
                    &mut BundleClick::default(),
                ) {
                    next[num as usize] = stack;
                }
                if seen.insert(key(&next, &cur2)) {
                    queue.push_back((next, cur2, depth + 1));
                }
            }
        }
        usize::MAX
    }

    #[test]
    fn already_sorted_takes_no_clicks() {
        let (kind, mut slots, section) = chest(3);
        put(
            &mut slots,
            &[
                (0, K::Stone, 64),
                (1, K::Stone, 20),
                (2, K::Dirt, 64),
                (3, K::Dirt, 3),
            ],
        );
        assert_eq!(run(kind, &slots, &section), 0);
        let (kind, slots, section) = chest(1);
        assert_eq!(run(kind, &slots, &section), 0);
    }

    #[test]
    fn a_swapped_pair_takes_three_clicks() {
        let (kind, mut slots, section) = chest(1);
        put(&mut slots, &[(0, K::Dirt, 64), (1, K::Stone, 64)]);
        assert_eq!(run(kind, &slots, &section), 3);
    }

    #[test]
    fn a_stack_into_a_gap_takes_two_clicks() {
        let (kind, mut slots, section) = chest(1);
        put(
            &mut slots,
            &[(0, K::Stone, 64), (1, K::Dirt, 64), (4, K::Sand, 64)],
        );
        assert_eq!(run(kind, &slots, &section), 2);
    }

    #[test]
    fn a_rotation_of_three_takes_four() {
        let (kind, mut slots, section) = chest(1);
        // Sorted is stone, dirt, sand: rotate them.
        put(
            &mut slots,
            &[(0, K::Dirt, 64), (1, K::Sand, 64), (2, K::Stone, 64)],
        );
        assert_eq!(run(kind, &slots, &section), 4);
    }

    #[test]
    fn part_stacks_merge_with_few_clicks() {
        let (kind, mut slots, section) = chest(1);
        put(
            &mut slots,
            &[(0, K::Stone, 10), (3, K::Stone, 60), (5, K::Stone, 7)],
        );
        // 77 = 64 + 13: pick the 7 up and pour it, ... into the 60, rest on
        // the 10, then the 13 goes to slot 1.
        let n = run(kind, &slots, &section);
        assert!(n <= 5, "{n}");
    }

    #[test]
    fn unstackables_move_without_merging() {
        let (kind, mut slots, section) = chest(1);
        put(
            &mut slots,
            &[
                (0, K::DiamondSword, 1),
                (1, K::EnderPearl, 16),
                (2, K::DiamondSword, 1),
                (3, K::Apple, 3),
            ],
        );
        run(kind, &slots, &section);
    }

    #[test]
    fn identical_stacks_stay_where_they_are() {
        let (kind, mut slots, section) = chest(1);
        // Full stacks of one item are interchangeable: only the odd one moves.
        put(
            &mut slots,
            &[
                (0, K::Stone, 64),
                (1, K::Stone, 64),
                (2, K::Dirt, 64),
                (3, K::Stone, 64),
            ],
        );
        // Slot 2 and slot 3 trade: one three-click cycle.
        assert_eq!(run(kind, &slots, &section), 3);
    }

    #[test]
    fn a_part_stack_under_a_full_one_of_its_item() {
        let (kind, mut slots, section) = chest(1);
        // Stone 64 sorts first, so the 5 sits where a 64 goes... and back.
        put(
            &mut slots,
            &[(0, K::Stone, 5), (1, K::Stone, 64), (2, K::Dirt, 64)],
        );
        let n = run(kind, &slots, &section);
        assert!(n <= 3, "{n}");
    }

    #[test]
    fn near_the_fewest_clicks_on_small_chests() {
        let cases: Vec<Vec<(usize, K, i32)>> = vec![
            vec![(0, K::Dirt, 64), (1, K::Stone, 64)],
            vec![(0, K::Dirt, 64), (1, K::Sand, 64), (2, K::Stone, 64)],
            vec![(0, K::Sand, 20), (2, K::Stone, 64), (3, K::Dirt, 5)],
            vec![(0, K::Stone, 30), (1, K::Dirt, 64), (2, K::Stone, 30)],
            vec![(1, K::Stone, 40), (2, K::Stone, 40), (3, K::Stone, 40)],
            vec![
                (0, K::Stone, 5),
                (1, K::Stone, 64),
                (3, K::Dirt, 9),
                (4, K::Dirt, 9),
            ],
            vec![(3, K::Stone, 64), (4, K::Dirt, 64), (5, K::Stone, 64)],
        ];
        for case in cases {
            let kind = ContainerKind::Chest { rows: 1 };
            let mut slots = vec![ItemStack::Empty; 9 + 36];
            put(&mut slots, &case);
            // A short section keeps the search small.
            let section: Vec<u16> = (0..6).collect();
            let want = expected(&slots, &section);
            let best = fewest(kind, &slots, &section, &want);
            let mine = run(kind, &slots, &section);
            let old = old_clicks(kind, &slots, &section);
            eprintln!("{case:?}: fewest {best}, now {mine}, before {old}");
            assert!(mine <= best + 1, "{case:?}: {mine} vs {best}");
            assert!(mine <= old);
        }
    }

    /// A tiny random generator, so the fuzz is repeatable.
    fn rng(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *seed >> 33
    }

    #[test]
    fn random_inventories_end_sorted_in_fewer_clicks() {
        let mut seed = 7;
        let (mut mine_total, mut old_total, mut stuck) = (0, 0, 0);
        for round in 0..400 {
            let rows = 1 + (round % 3);
            let (kind, mut slots, section) = chest(rows);
            let fill = 20 + rng(&mut seed) % 80;
            for &s in &section {
                if rng(&mut seed) % 100 < fill {
                    let k = KINDS[(rng(&mut seed) % 3 + rng(&mut seed) % 3) as usize % 5];
                    let n = 1 + (rng(&mut seed) % 64) as i32;
                    let n = if rng(&mut seed) % 3 == 0 { 64 } else { n };
                    slots[s as usize] = ItemStack::new(k, n);
                }
            }
            let plan = plan(kind, &slots, &section);
            let (after, cursor) = play(kind, &slots, &plan);
            assert!(cursor.is_empty());
            let got: Vec<ItemStack> = section.iter().map(|&s| after[s as usize].clone()).collect();
            if shape(&got) != expected(&slots, &section) {
                stuck += 1;
            }
            mine_total += plan.len();
            old_total += old_clicks(kind, &slots, &section);
        }
        eprintln!(
            "400 random chests: {mine_total} clicks, was {old_total}; {stuck} not fully sorted"
        );
        assert!(mine_total < old_total);
        assert!(stuck * 100 <= 400, "too many unfinished sorts: {stuck}");
    }

    #[test]
    fn click_counts_on_realistic_inventories() {
        // A messy chest of 27, a full player inventory (27 main slots), and
        // part stacks of one item.
        let mut seed = 99;
        let report = |name: &str, kind: ContainerKind, slots: &[ItemStack], section: &[u16]| {
            let mine = run(kind, slots, section);
            let old = old_clicks(kind, slots, section);
            eprintln!("{name}: before {old}, now {mine}");
            assert!(mine <= old, "{name}");
        };
        let (kind, mut slots, section) = chest(3);
        for &s in &section {
            if rng(&mut seed) % 4 != 0 {
                let k = KINDS[rng(&mut seed) as usize % 5];
                slots[s as usize] = ItemStack::new(k, 1 + (rng(&mut seed) % 64) as i32);
            }
        }
        report("messy chest", kind, &slots, &section);
        let mut full = slots.clone();
        for &s in &section {
            if full[s as usize].is_empty() {
                full[s as usize] = ItemStack::new(K::Stone, 64);
            }
        }
        report("full chest", kind, &full, &section);
        let (kind, mut slots, _) = chest(3);
        let main: Vec<u16> = (27..54).collect();
        for &s in &main {
            let k = KINDS[rng(&mut seed) as usize % 5];
            slots[s as usize] = ItemStack::new(k, 1 + (rng(&mut seed) % 64) as i32);
        }
        report("full inventory", kind, &slots, &main);
        let (kind, mut slots, section) = chest(1);
        put(
            &mut slots,
            &[
                (0, K::Stone, 10),
                (1, K::Stone, 20),
                (2, K::Stone, 30),
                (3, K::Stone, 40),
                (4, K::Stone, 50),
            ],
        );
        report("part stacks", kind, &slots, &section);
        let (kind, mut slots, section) = chest(1);
        for (i, k) in [
            K::Sand,
            K::DiamondSword,
            K::Stone,
            K::DiamondPickaxe,
            K::Dirt,
        ]
        .iter()
        .enumerate()
        {
            slots[i] = ItemStack::new(*k, 1);
        }
        report("unstackables", kind, &slots, &section);
    }
}
