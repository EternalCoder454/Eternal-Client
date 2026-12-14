//! Eternal: the per-frame collections of the GUI item atlas pass, kept on the
//! renderer between frames so a frame of icons allocates none of them anew.

use std::collections::HashMap;

use super::pipelines::gui_item_atlas::Slot;
use super::pipelines::menu_overlay::ItemIcon;
use crate::world::block::model::DisplayTransform;

/// One icon to bake this frame.
pub(super) struct BakeJob {
    pub slot: Slot,
    pub name: String,
    pub item_tints: Vec<u32>,
    pub display: DisplayTransform,
    pub needs_clear: bool,
    /// Baked with the glint over it.
    pub glint: bool,
}

#[derive(Default)]
pub(super) struct GuiItemScratch {
    /// The distinct icons on screen, by atlas key.
    pub unique_items: HashMap<String, ItemIcon>,
    /// Each icon's slot UVs. Kept across frames: an entry is rewritten in
    /// place, and entries for icons no longer on screen are dropped by
    /// [`Self::retain_on_screen`].
    pub atlas_uvs: HashMap<String, [f32; 4]>,
    pub bake_list: Vec<BakeJob>,
}

impl GuiItemScratch {
    /// Starts a frame: nothing is wanted or to be baked yet.
    pub fn begin_frame(&mut self) {
        self.unique_items.clear();
        self.bake_list.clear();
    }

    /// Drops the UVs of icons that aren't wanted this frame.
    pub fn retain_on_screen(&mut self) {
        let wanted = &self.unique_items;
        self.atlas_uvs.retain(|key, _| wanted.contains_key(key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uvs_follow_the_icons_on_screen() {
        let mut scratch = GuiItemScratch::default();
        scratch
            .unique_items
            .insert("a".into(), (String::new(), vec![]));
        scratch.atlas_uvs.insert("a".into(), [2.0; 4]);
        scratch.atlas_uvs.insert("b".into(), [1.0; 4]);
        scratch.retain_on_screen();
        assert_eq!(scratch.atlas_uvs.len(), 1);
        assert_eq!(scratch.atlas_uvs["a"], [2.0; 4]);
        scratch.begin_frame();
        scratch.retain_on_screen();
        assert!(scratch.atlas_uvs.is_empty());
    }
}
