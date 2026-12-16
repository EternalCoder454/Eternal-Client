//! Bundles: contents, weight, inserting and removing (vanilla
//! `BundleItem`, `BundleContents`) (Eternal: from `ui/bundle`, 2026-12-15
//! crate split).

use pomme_item::components::{Bees, BundleContents, MaxStackSize};
use pomme_item::{ItemStack, ItemStackData};

pub const NO_SELECTION: i32 = -1;

/// Vanilla `ItemTags.BUNDLES`: the items `BundleItem` and `BundleMouseActions`
/// act on.
pub fn is_bundle(data: &ItemStackData) -> bool {
    pomme_registry::tags::items::BUNDLES.contains(&data.kind)
}

pub fn contents(data: &ItemStackData) -> Option<BundleContents> {
    data.component::<BundleContents>()
}

pub fn set_contents(stack: &mut ItemStack, contents: BundleContents) {
    if let ItemStack::Present(data) = stack {
        data.component_patch.write(&contents);
    }
}

/// Vanilla `BundleItem.getNumberOfItemsToShow` for a bundle of `count`
/// entries.
pub fn shown_count(count: usize) -> usize {
    let available: usize = if count > 12 { 11 } else { 12 };
    let partial = count % 4;
    let empty = if partial == 0 { 0 } else { 4 - partial };
    count.min(available.saturating_sub(empty))
}

pub fn next_selection(wheel: i32, selected: i32, shown: usize) -> i32 {
    if shown == 0 || wheel == 0 {
        return selected;
    }
    let max = shown as i32;
    if selected == NO_SELECTION {
        return if wheel > 0 { max - 1 } else { 0 };
    }
    (selected - wheel).rem_euclid(max)
}

/// Reduced `Fraction`; arithmetic is `None` on overflow, which vanilla reports
/// as a `DataResult` error.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frac(pub i64, pub i64);

impl Frac {
    pub const ZERO: Self = Self(0, 1);
    pub const ONE: Self = Self(1, 1);

    pub fn new(num: i64, den: i64) -> Self {
        let (mut a, mut b) = (num.abs(), den.abs());
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let g = a.max(1);
        Self(num / g, den / g)
    }

    fn add(self, other: Self) -> Option<Self> {
        let num = self
            .0
            .checked_mul(other.1)?
            .checked_add(other.0.checked_mul(self.1)?)?;
        Some(Self::new(num, self.1.checked_mul(other.1)?))
    }

    fn mul(self, n: i64) -> Option<Self> {
        Some(Self::new(self.0.checked_mul(n)?, self.1))
    }

    /// `Mth.mulAndTruncate`.
    pub fn mul_and_truncate(self, factor: i64) -> i64 {
        self.0 * factor / self.1
    }

    pub fn is_full(self) -> bool {
        self.0 >= self.1
    }
}

/// `BundleContents#computeContentWeight`.
pub fn weight(items: &[ItemStack]) -> Option<Frac> {
    items
        .iter()
        .filter_map(ItemStack::as_present)
        .try_fold(Frac::ZERO, |weight, item| {
            weight.add(item_weight(item)?.mul(item.count as i64)?)
        })
}

/// `BundleContents#getWeight`.
pub fn item_weight(data: &ItemStackData) -> Option<Frac> {
    if let Some(bundle) = contents(data) {
        return weight(&bundle.items)?.add(Frac(1, 16));
    }
    if data
        .component::<Bees>()
        .is_some_and(|bees| !bees.occupants.is_empty())
    {
        return Some(Frac::ONE);
    }
    let max_stack_size = data.component::<MaxStackSize>().map_or(1, |m| m.count);
    (max_stack_size > 0).then(|| Frac::new(1, max_stack_size as i64))
}

/// `BundleContents.Mutable.getMaxAmountToAdd`: `(1 - weight) / item_weight`,
/// truncated and floored at zero.
pub fn max_amount_to_add(weight: Frac, item_weight: Frac) -> i32 {
    let remaining = weight.1 - weight.0;
    (remaining * item_weight.1 / (weight.1 * item_weight.0)).clamp(0, i32::MAX as i64) as i32
}

/// `BundleContents.canItemBeInBundle`.
fn can_be_in_bundle(data: &ItemStackData) -> bool {
    data.count > 0 && crate::player::inventory::can_fit_inside_container_items(data.kind)
}

/// `BundleContents.Mutable.tryInsert`: merges into a matching stackable entry
/// (moved to the front) or adds a new front entry, shrinking `other`.
pub fn try_insert(contents: &mut BundleContents, other: &mut ItemStack) -> i32 {
    let Some(data) = other.as_present().filter(|d| can_be_in_bundle(d)) else {
        return 0;
    };
    let (Some(current), Some(each)) = (weight(&contents.items), item_weight(data)) else {
        return 0;
    };
    let amount = data.count.min(max_amount_to_add(current, each));
    if amount == 0 {
        return 0;
    }
    let stackable = data
        .component::<MaxStackSize>()
        .is_some_and(|m| m.count > 1);
    let merge = stackable
        .then(|| {
            contents.items.iter().position(|i| {
                i.as_present()
                    .is_some_and(|e| e.is_same_item_and_components(data))
            })
        })
        .flatten();
    let added = other.split(amount as u32);
    let entry = match merge {
        Some(index) => {
            let mut merged = contents.items.remove(index);
            if let ItemStack::Present(m) = &mut merged {
                m.count += amount;
            }
            merged
        }
        None => added,
    };
    contents.items.insert(0, entry);
    amount
}

/// `BundleContents.Mutable.removeOne`: the selected entry, or the first when
/// nothing valid is selected. Vanilla then clears the selection.
pub fn remove_one(contents: &mut BundleContents, selected: i32) -> Option<ItemStack> {
    if contents.items.is_empty() {
        return None;
    }
    let index = usize::try_from(selected)
        .ok()
        .filter(|&i| i < contents.items.len())
        .unwrap_or(0);
    Some(contents.items.remove(index))
}

/// `BundleItem`'s click sounds, played at the local player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    Insert,
    InsertFail,
    RemoveOne,
}

impl Sound {
    pub fn insert(inserted: bool) -> Self {
        if inserted {
            Self::Insert
        } else {
            Self::InsertFail
        }
    }

    pub fn play(self, audio: &eternal_audio::AudioEngine, pos: eternal_core::components::Position) {
        // `playInsertSound` / `playRemoveOneSound`: 0.8 volume, pitch 0.8-1.2.
        let (event, volume, pitch) = match self {
            Self::Insert => ("item.bundle.insert", 0.8, 0.8 + fastrand::f32() * 0.4),
            Self::RemoveOne => ("item.bundle.remove_one", 0.8, 0.8 + fastrand::f32() * 0.4),
            Self::InsertFail => ("item.bundle.insert_fail", 1.0, 1.0),
        };
        audio.play_world_sound(
            &eternal_audio::SoundRef::event(event),
            eternal_audio::CATEGORY_PLAYERS,
            pos,
            volume,
            pitch,
            fastrand::u64(..),
        );
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;

    #[test]
    fn a_hive_holding_bees_weighs_a_whole_bundle() {
        use pomme_item::components::{BeehiveOccupant, Nbt};
        use pomme_registry::builtin::EntityKind;
        use simdnbt::owned::{NbtCompound, NbtTag};

        let empty = ItemStackData::new(ItemKind::BeeNest, 1);
        assert_eq!(item_weight(&empty), Some(Frac::new(1, 64)));
        let occupied = empty.with(&Bees {
            occupants: vec![BeehiveOccupant {
                entity: EntityKind::Bee,
                entity_data: Nbt::new(&NbtTag::Compound(NbtCompound::new())),
                ticks_in_hive: 0,
                min_ticks_in_hive: 0,
            }],
        });
        assert_eq!(item_weight(&occupied), Some(Frac::ONE));
    }

    #[test]
    fn shown_items_match_vanilla_grid_rules() {
        for (count, expected) in [(0, 0), (1, 1), (4, 4), (5, 5), (8, 8), (12, 12), (13, 8)] {
            assert_eq!(shown_count(count), expected, "count {count}");
        }
    }

    #[test]
    fn ordinary_stackable_items_have_vanilla_bundle_weight() {
        for (kind, count, expected) in [(ItemKind::Bread, 2, 2), (ItemKind::HayBlock, 4, 4)] {
            let items = vec![ItemStack::from(ItemStackData::new(kind, count))];
            assert_eq!(
                weight(&items),
                Some(Frac::new(expected, 64)),
                "{kind:?} x{count}"
            );
        }
    }

    fn kinds(contents: &BundleContents) -> Vec<(ItemKind, i32)> {
        contents
            .items
            .iter()
            .filter_map(ItemStack::as_present)
            .map(|d| (d.kind, d.count))
            .collect()
    }

    #[test]
    fn insert_merges_to_the_front_and_stops_at_capacity() {
        let mut contents = BundleContents {
            items: vec![
                ItemStack::new(ItemKind::Dirt, 2),
                ItemStack::new(ItemKind::Stone, 60),
            ],
        };
        let mut stone = ItemStack::new(ItemKind::Stone, 5);
        assert_eq!(try_insert(&mut contents, &mut stone), 2);
        assert_eq!(stone.count(), 3);
        assert_eq!(
            kinds(&contents),
            [(ItemKind::Stone, 62), (ItemKind::Dirt, 2)]
        );
    }

    #[test]
    fn shulker_boxes_cannot_be_inserted() {
        let mut contents = BundleContents { items: Vec::new() };
        let mut shulker = ItemStack::new(ItemKind::RedShulkerBox, 1);
        assert_eq!(try_insert(&mut contents, &mut shulker), 0);
        assert_eq!(shulker.count(), 1);
    }

    #[test]
    fn remove_one_takes_the_selected_or_first_entry() {
        let stacks = || BundleContents {
            items: vec![
                ItemStack::new(ItemKind::Stone, 3),
                ItemStack::new(ItemKind::Dirt, 2),
            ],
        };
        let mut contents = stacks();
        let removed = remove_one(&mut contents, 1).unwrap();
        assert_eq!(removed.as_present().map(|d| d.kind), Some(ItemKind::Dirt));
        let mut contents = stacks();
        let removed = remove_one(&mut contents, 5).unwrap();
        assert_eq!(removed.as_present().map(|d| d.kind), Some(ItemKind::Stone));
        assert_eq!(
            remove_one(&mut BundleContents { items: Vec::new() }, 0),
            None
        );
    }

    #[test]
    fn stack_specific_max_stack_size_controls_weight() {
        let custom = ItemStack::new(ItemKind::Stone, 1)
            .with(&MaxStackSize { count: 4 })
            .as_present()
            .expect("stone stack should be present")
            .clone();
        assert_eq!(item_weight(&custom), Some(Frac::new(1, 4)));
    }

    #[test]
    fn wheel_selection_wraps_like_vanilla() {
        assert_eq!(next_selection(1, -1, 4), 3);
        assert_eq!(next_selection(-1, -1, 4), 0);
        assert_eq!(next_selection(1, 0, 4), 3);
        assert_eq!(next_selection(-1, 3, 4), 0);
        assert_eq!(next_selection(1, -1, 0), -1);
    }
}
