//! Server dialogs as the server sends them: the dialog registry, a
//! reference to one and the pause menu's server links (Eternal: from the
//! dialog screen, 2026-12-15 crate split).

use std::collections::HashMap;

use eternal_text::chat_component::{Component, DialogHolder, normalize_identifier};
use simdnbt::owned::{NbtCompound, NbtTag};

#[derive(Clone, Debug)]
pub enum DialogReference {
    /// A `Holder<Dialog>`: a registry key or an inline dialog.
    Holder(DialogHolder),
    ProtocolId(u32),
}

impl DialogReference {
    /// A dialog sent inline (`Holder.Direct`) rather than by registry id.
    pub fn inline(nbt: &NbtCompound) -> Self {
        Self::Holder(DialogHolder::Nbt(NbtTag::Compound(nbt.clone())))
    }
}

#[derive(Clone, Debug)]
pub struct ServerLink {
    pub label: Component,
    pub url: String,
}

/// The server's `minecraft:dialog` registry: entries in protocol-id order,
/// plus its tags as entry indices.
#[derive(Clone, Debug, Default)]
pub struct DialogRegistry {
    pub entries: Vec<(String, NbtCompound)>,
    pub tags: HashMap<String, Vec<usize>>,
}

impl DialogRegistry {
    pub fn new(entries: Vec<(String, NbtCompound)>, tags: HashMap<String, Vec<usize>>) -> Self {
        Self { entries, tags }
    }

    /// The same entries with their tags replaced, as a tag reload does.
    pub fn with_tags(&self, tags: HashMap<String, Vec<usize>>) -> Self {
        Self {
            entries: self.entries.clone(),
            tags,
        }
    }

    pub fn by_id(&self, id: usize) -> Option<&NbtCompound> {
        self.entries.get(id).map(|(_, nbt)| nbt)
    }

    pub fn by_key(&self, key: &str) -> Option<&NbtCompound> {
        let key = normalize_identifier(key);
        self.entries
            .iter()
            .find(|(entry, _)| *entry == key)
            .map(|(_, nbt)| nbt)
    }

    /// A tag's entries; an unknown tag is empty, like an unbound one.
    pub fn tag(&self, tag: &str) -> Vec<DialogReference> {
        self.tags
            .get(&normalize_identifier(tag))
            .into_iter()
            .flatten()
            .map(|&id| DialogReference::ProtocolId(id as u32))
            .collect()
    }
}
