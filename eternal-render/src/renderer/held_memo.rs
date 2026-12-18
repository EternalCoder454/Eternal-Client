//! Eternal: what a mob's held and worn items resolve to, kept between
//! frames. `with_mob_layers` used to evaluate each item's model tree, tint
//! palette and display transform, and look its mesh up by name, for every
//! item of every mob each frame, though a stack and its context give the
//! same answer until resources reload.

// Eternal: foldhash, not SipHash; these maps are looked up per entity per
// frame.
use std::sync::Arc;

use eternal_game::world::block::item_model::{DisplayContext, ItemContext};
use foldhash::HashMap;
use glam::Mat4;
use pomme_item::ItemStackData;

use super::{Renderer, is_skull, pipelines};

/// Past this many stacks the memo starts over, so a stack that changes every
/// tick (a count-down name, a durability bar) can't grow it forever.
const MAX_ENTRIES: usize = 2048;

/// One resolved stack.
struct Entry {
    /// The mesh it draws with, before a head's skin.
    name: Arc<str>,
    tints: Arc<[u32]>,
    glint: bool,
    skull: bool,
    /// Its `display` transform in the memo's context.
    display: Mat4,
    /// A player head's skin keys, in preference order.
    skin_keys: Vec<String>,
    /// The skin last found, and the mesh name it draws under.
    skinned: Option<(String, Arc<str>)>,
}

/// An item ready to draw.
pub struct Held {
    pub name: Arc<str>,
    pub tints: Arc<[u32]>,
    pub glint: bool,
    pub skull: bool,
    pub display: Mat4,
}

#[derive(Default)]
pub struct HeldMemo {
    entries: HashMap<ItemContext, HashMap<ItemStackData, Option<Entry>>>,
    len: usize,
}

impl HeldMemo {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.len = 0;
    }
}

impl Renderer {
    /// `stack` as drawn in `context`, or none when it draws nothing.
    pub fn memo_held(
        &mut self,
        memo: &mut HeldMemo,
        stack: &ItemStackData,
        context: &ItemContext,
    ) -> Option<Held> {
        // Eternal: a known stack is hashed once, not twice: hashing reads all
        // its components' bytes (a player head's whole profile).
        if let Some(entry) = memo
            .entries
            .get_mut(context)
            .and_then(|stacks| stacks.get_mut(stack))
        {
            return self.held_from(entry.as_mut()?);
        }
        if memo.len >= MAX_ENTRIES {
            memo.clear();
        }
        let entry = self.resolve_entry(stack, context);
        let entry = memo
            .entries
            .entry(*context)
            .or_default()
            .entry(stack.clone())
            .or_insert(entry);
        memo.len += 1;
        self.held_from(entry.as_mut()?)
    }

    /// `entry` with the head skin found so far.
    fn held_from(&self, entry: &mut Entry) -> Option<Held> {
        let pipeline = &self.item_entity_pipeline;
        let found = entry
            .skin_keys
            .iter()
            .find(|key| pipeline.has_head_skin(key));
        let name = match found {
            None => entry.name.clone(),
            Some(key) => match &entry.skinned {
                Some((have, name)) if have == key => name.clone(),
                _ => {
                    let name: Arc<str> =
                        format!("{}{key}", pipelines::item_entity::HEAD_SKIN_ITEM_PREFIX).into();
                    entry.skinned = Some((key.clone(), name.clone()));
                    name
                }
            },
        };
        Some(Held {
            name,
            tints: entry.tints.clone(),
            glint: entry.glint,
            skull: entry.skull,
            display: entry.display,
        })
    }

    fn resolve_entry(&mut self, stack: &ItemStackData, context: &ItemContext) -> Option<Entry> {
        let item = self.held_item(stack, context, None)?;
        // Not through `with_head_skin`: the skin is looked for each frame.
        let skin_keys = eternal_game::player::head_profile::HeadProfile::of_stack(stack)
            .map(|profile| profile.skin_keys().collect())
            .unwrap_or_default();
        let display = match context.display {
            DisplayContext::ThirdPersonLeftHand => {
                self.held_item_pipeline.third_person_display(&item, false)
            }
            DisplayContext::ThirdPersonRightHand => {
                self.held_item_pipeline.third_person_display(&item, true)
            }
            other => self.held_item_pipeline.context_display(&item, other),
        };
        Some(Entry {
            name: item.model.into(),
            tints: item.item_tints.into(),
            glint: item.glint,
            skull: is_skull(stack.kind),
            display: display.to_matrix(),
            skin_keys,
            skinned: None,
        })
    }
}
