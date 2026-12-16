//! Eternal: vanilla `FirstPersonHandsAndItems`, the first-person hands'
//! height. Upstream Pomme drew the held items at full height always, so a
//! placed block (`Minecraft.startUseItem`'s `itemUsed`) didn't dip and rise
//! again, and a newly selected item didn't lower the old one and raise
//! itself.

use pomme_item::ItemStackData;
use pomme_protocol::serverbound::InteractionHand;
use pomme_registry::builtin::DataComponentKind;

/// How far a hand moves toward its target height in a tick.
const STEP: f32 = 0.4;

/// A hand's visible item is swapped for the held one below this height.
const SWAP_HEIGHT: f32 = 0.1;

/// The two hands' heights and the stacks they show, main hand first.
#[derive(Debug, Clone)]
pub struct HandHeights {
    /// `mainHandItem` and `offHandItem`: the stacks drawn, which trail the
    /// held ones while the old one lowers.
    visible: [Option<ItemStackData>; 2],
    /// `mainHandHeight` and `offHandHeight`: 1 is fully raised.
    height: [f32; 2],
    o_height: [f32; 2],
    /// Vanilla `Player.itemSwapTicker`: ticks since the main hand's item
    /// type last changed.
    item_swap_ticker: u32,
    /// `Player.lastItemInMainHand`'s item type, for the ticker's reset.
    last_main_kind: Option<pomme_registry::builtin::ItemKind>,
}

impl Default for HandHeights {
    fn default() -> Self {
        Self {
            visible: [None, None],
            height: [0.0; 2],
            o_height: [0.0; 2],
            item_swap_ticker: 0,
            last_main_kind: None,
        }
    }
}

impl HandHeights {
    /// `FirstPersonHandsAndItems.tick` (with `Player.tick`'s swap ticker):
    /// `held` is the main hand's then the offhand's stack, `attack_delay`
    /// `Player.getCurrentItemAttackStrengthDelay`, and `hands_busy`
    /// `LocalPlayer.isHandsBusy`.
    pub fn tick(&mut self, held: [Option<&ItemStackData>; 2], attack_delay: f32, hands_busy: bool) {
        let main_kind = held[0].map(|stack| stack.kind);
        if main_kind != self.last_main_kind {
            self.item_swap_ticker = 0;
            self.last_main_kind = main_kind;
        } else {
            self.item_swap_ticker = self.item_swap_ticker.saturating_add(1);
        }

        self.o_height = self.height;
        for (visible, next) in self.visible.iter_mut().zip(held) {
            if instantly_replaces(visible.as_ref(), next) {
                *visible = next.cloned();
            }
        }
        if hands_busy {
            for height in &mut self.height {
                *height = (*height - STEP).clamp(0.0, 1.0);
            }
        } else {
            // `getItemSwapScale(1.0)`.
            let swap = ((self.item_swap_ticker as f32 + 1.0) / attack_delay).clamp(0.0, 1.0);
            let targets = [swap * swap * swap, 1.0];
            for i in 0..2 {
                // `mainHandItem != nextMainHand`: still showing another stack.
                let target = if self.visible[i].as_ref() == held[i] {
                    targets[i]
                } else {
                    0.0
                };
                self.height[i] += (target - self.height[i]).clamp(-STEP, STEP);
            }
        }
        for i in 0..2 {
            if self.height[i] < SWAP_HEIGHT {
                self.visible[i] = held[i].cloned();
            }
        }
    }

    /// `FirstPersonHandsAndItems.itemUsed`: `hand` drops to the bottom and
    /// rises again over the next ticks.
    pub fn item_used(&mut self, hand: InteractionHand) {
        self.height[hand as usize] = 0.0;
    }

    /// The stacks drawn in first person, main hand first.
    pub fn visible(&self) -> [Option<ItemStackData>; 2] {
        self.visible.clone()
    }

    /// `submitHandsWithItems`' `inverseArmHeight` per hand, main hand
    /// first: 0 raised, 1 fully lowered.
    // TODO: times the item's `swap_animation_scale` (`ClientItem.Properties`),
    // which Pomme doesn't read; vanilla's default is 1.
    pub fn inverse_arm_heights(&self, partial_tick: f32) -> [f32; 2] {
        [0, 1]
            .map(|i| 1.0 - (self.o_height[i] + (self.height[i] - self.o_height[i]) * partial_tick))
    }

    /// A respawn's fresh `LocalPlayer`: its swap ticker starts over.
    pub fn reset_for_respawn(&mut self) {
        self.item_swap_ticker = 0;
        self.last_main_kind = None;
    }
}

/// `shouldInstantlyReplaceVisibleItem`: the same item, count and
/// components, but for those that `ignoreSwapAnimation` (only `damage`).
// TODO: also when the new item's `hand_animation_on_swap` is false.
fn instantly_replaces(visible: Option<&ItemStackData>, next: Option<&ItemStackData>) -> bool {
    match (visible, next) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let significant = |stack: &ItemStackData| {
                stack
                    .component_patch
                    .iter()
                    .filter(|(kind, _)| *kind != DataComponentKind::Damage)
                    .map(|(kind, value)| (kind, value.map(<[u8]>::to_vec)))
                    .collect::<Vec<_>>()
            };
            a.count == b.count && a.kind == b.kind && significant(a) == significant(b)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;

    /// A hand that has held `stack` long enough to be fully raised.
    fn settled(stack: &ItemStackData) -> HandHeights {
        let mut hands = HandHeights::default();
        for _ in 0..20 {
            hands.tick([Some(stack), None], 5.0, false);
        }
        hands
    }

    fn main_height(hands: &HandHeights) -> f32 {
        1.0 - hands.inverse_arm_heights(1.0)[0]
    }

    #[test]
    fn placing_a_block_dips_the_hand_and_raises_it_again() {
        let stone = ItemStackData::new(ItemKind::Stone, 16);
        let mut hands = settled(&stone);
        assert_eq!(main_height(&hands), 1.0);

        hands.item_used(InteractionHand::MainHand);
        assert_eq!(main_height(&hands), 0.0);
        // The server's count update: a new stack, swapped in at the bottom.
        let placed = ItemStackData::new(ItemKind::Stone, 15);
        let mut heights = Vec::new();
        for _ in 0..4 {
            hands.tick([Some(&placed), None], 5.0, false);
            heights.push(main_height(&hands));
        }
        for (height, want) in heights.into_iter().zip([0.0, 0.4, 0.8, 1.0]) {
            assert!((height - want).abs() < 1e-6, "{height} != {want}");
        }
        assert_eq!(hands.visible()[0], Some(placed));
    }

    #[test]
    fn creative_use_rises_at_once() {
        let stone = ItemStackData::new(ItemKind::Stone, 64);
        let mut hands = settled(&stone);
        hands.item_used(InteractionHand::MainHand);
        hands.tick([Some(&stone), None], 5.0, false);
        assert!((main_height(&hands) - 0.4).abs() < 1e-6);
        // Between ticks the height is lerped.
        assert!((hands.inverse_arm_heights(0.5)[0] - 0.8).abs() < 1e-6);
    }

    #[test]
    fn switching_items_lowers_the_old_one_before_raising_the_new() {
        let stone = ItemStackData::new(ItemKind::Stone, 1);
        let dirt = ItemStackData::new(ItemKind::Dirt, 1);
        let mut hands = settled(&stone);
        hands.tick([Some(&dirt), None], 5.0, false);
        assert_eq!(hands.visible()[0], Some(stone.clone()));
        assert!((main_height(&hands) - 0.6).abs() < 1e-6);
        while hands.visible()[0].as_ref() != Some(&dirt) {
            hands.tick([Some(&dirt), None], 5.0, false);
        }
        // Then it climbs back with the swap scale.
        for _ in 0..20 {
            hands.tick([Some(&dirt), None], 5.0, false);
        }
        assert_eq!(main_height(&hands), 1.0);
    }

    #[test]
    fn damage_alone_swaps_without_lowering() {
        let sword = ItemStackData::new(ItemKind::IronSword, 1);
        let mut hands = settled(&sword);
        let mut worn = sword.clone();
        worn.component_patch.remove(DataComponentKind::Damage);
        hands.tick([Some(&worn), None], 5.0, false);
        assert_eq!(hands.visible()[0], Some(worn));
        assert_eq!(main_height(&hands), 1.0);
    }

    #[test]
    fn offhand_item_used_dips_only_the_offhand() {
        let shield = ItemStackData::new(ItemKind::Shield, 1);
        let mut hands = HandHeights::default();
        for _ in 0..20 {
            hands.tick([None, Some(&shield)], 5.0, false);
        }
        hands.item_used(InteractionHand::OffHand);
        assert_eq!(hands.inverse_arm_heights(1.0), [0.0, 1.0]);
    }
}
