//! Eternal: what the world's item and block draws resolve to, kept between
//! frames. A wall of item frames, a server's furniture of block and item
//! displays, all resolved their item model, tint palette and mesh key from
//! scratch every frame, allocating each time; their answers only change when
//! the stack, the resource packs or the loaded head skins do.
//!
//! Item resolution reads nothing but the stack and the display context while
//! the `compass` and `time` properties read 0 (`item_model`'s TODO); the kinds
//! those animate are left out anyway, so drawing them never goes stale once
//! they're read.

// Eternal: foldhash, not SipHash; these maps are looked up per entity per
// frame.
use std::sync::Arc;

use eternal_game::world::block::item_model::DisplayContext;
use foldhash::HashMap;
use glam::Mat4;
use pomme_item::ItemStackData;
use pomme_registry::builtin::ItemKind;

use super::BlockModel;

/// `Renderer::item_context_draw`'s answer: mesh key, tints, display
/// transform; `None` when the stack draws nothing.
pub type ItemDraw = Option<(Arc<str>, Arc<[u32]>, Mat4)>;

/// Past this many stacks the memo starts over, so a server sending endless
/// unique stacks can't grow it without bound.
const MAX_STACKS: usize = 4096;
/// The same for block states.
const MAX_BLOCKS: usize = 4096;

#[derive(Default)]
pub struct ItemDrawMemo {
    items: HashMap<ItemStackData, Vec<(DisplayContext, ItemDraw)>>,
    /// By the block table's version and the state's id.
    blocks: HashMap<(&'static str, u32), Option<BlockModel>>,
    /// The item frame models, by glow and map.
    frames: [Option<BlockModel>; 4],
}

impl ItemDrawMemo {
    pub fn item(&self, stack: &ItemStackData, context: DisplayContext) -> Option<ItemDraw> {
        self.items
            .get(stack)?
            .iter()
            .find(|(at, _)| *at == context)
            .map(|(_, draw)| draw.clone())
    }

    pub fn remember_item(
        &mut self,
        stack: &ItemStackData,
        context: DisplayContext,
        draw: &ItemDraw,
    ) {
        if !memoizable(stack.kind) {
            return;
        }
        if self.items.len() >= MAX_STACKS && !self.items.contains_key(stack) {
            self.items.clear();
        }
        let draws = self.items.entry(stack.clone()).or_default();
        draws.retain(|(at, _)| *at != context);
        draws.push((context, draw.clone()));
    }

    pub fn block(&self, version: &'static str, state: u32) -> Option<Option<BlockModel>> {
        self.blocks.get(&(version, state)).cloned()
    }

    pub fn remember_block(
        &mut self,
        version: &'static str,
        state: u32,
        model: &Option<BlockModel>,
    ) {
        if self.blocks.len() >= MAX_BLOCKS {
            self.blocks.clear();
        }
        self.blocks.insert((version, state), model.clone());
    }

    pub fn frame(&self, glow: bool, map: bool) -> Option<BlockModel> {
        self.frames[frame_slot(glow, map)].clone()
    }

    pub fn remember_frame(&mut self, glow: bool, map: bool, model: &BlockModel) {
        self.frames[frame_slot(glow, map)] = Some(model.clone());
    }

    /// Everything: the meshes, or the packs they came from, are gone.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The items only: a profiled head draws its skin once that has loaded.
    pub fn clear_items(&mut self) {
        self.items.clear();
    }
}

fn frame_slot(glow: bool, map: bool) -> usize {
    usize::from(glow) * 2 + usize::from(map)
}

/// The kinds whose vanilla models animate on their own (`compass`, `time`).
/// Eternal: public for the client's own memo of dropped stacks.
pub fn memoizable(kind: ItemKind) -> bool {
    !matches!(
        kind,
        ItemKind::Compass | ItemKind::RecoveryCompass | ItemKind::Clock
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(name: &str) -> ItemDraw {
        Some((name.into(), Arc::from([]), Mat4::IDENTITY))
    }

    #[test]
    fn a_stack_is_remembered_per_display_context() {
        let mut memo = ItemDrawMemo::default();
        let sword = ItemStackData::new(ItemKind::DiamondSword, 1);
        assert_eq!(memo.item(&sword, DisplayContext::Fixed), None);
        memo.remember_item(&sword, DisplayContext::Fixed, &draw("fixed"));
        memo.remember_item(&sword, DisplayContext::Ground, &draw("ground"));
        let name = |context| memo.item(&sword, context).unwrap().unwrap().0;
        assert_eq!(&*name(DisplayContext::Fixed), "fixed");
        assert_eq!(&*name(DisplayContext::Ground), "ground");
        // Another count is another stack.
        let two = ItemStackData::new(ItemKind::DiamondSword, 2);
        assert_eq!(memo.item(&two, DisplayContext::Fixed), None);
        // A stack that draws nothing is remembered too.
        memo.remember_item(&two, DisplayContext::Fixed, &None);
        assert_eq!(memo.item(&two, DisplayContext::Fixed), Some(None));
        memo.clear_items();
        assert_eq!(memo.item(&sword, DisplayContext::Fixed), None);
    }

    #[test]
    fn compasses_and_clocks_resolve_every_frame() {
        let mut memo = ItemDrawMemo::default();
        for kind in [
            ItemKind::Compass,
            ItemKind::RecoveryCompass,
            ItemKind::Clock,
        ] {
            let stack = ItemStackData::new(kind, 1);
            memo.remember_item(&stack, DisplayContext::Fixed, &draw("x"));
            assert_eq!(memo.item(&stack, DisplayContext::Fixed), None);
        }
    }

    #[test]
    fn the_memo_starts_over_when_full() {
        let mut memo = ItemDrawMemo::default();
        for count in 0..MAX_STACKS as i32 + 1 {
            let stack = ItemStackData::new(ItemKind::Stone, count + 1);
            memo.remember_item(&stack, DisplayContext::Fixed, &draw("stone"));
        }
        assert_eq!(memo.items.len(), 1);
    }

    #[test]
    fn frame_models_are_kept_by_glow_and_map() {
        let mut memo = ItemDrawMemo::default();
        let model = BlockModel {
            mesh: "glow_map".into(),
            emitted: eternal_terrain::chunk::block_lighter::LightLevels::new(0, 0),
            tints: Arc::from([]),
            transform: Mat4::IDENTITY,
        };
        memo.remember_frame(true, true, &model);
        assert!(memo.frame(true, false).is_none());
        assert_eq!(&*memo.frame(true, true).unwrap().mesh, "glow_map");
        memo.clear();
        assert!(memo.frame(true, true).is_none());
    }
}
