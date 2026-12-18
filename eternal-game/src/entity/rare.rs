//! Eternal: per-mob simulation state that only a few kinds ever use, kept
//! off [`super::LivingEntity`] so every pig, zombie and armor stand doesn't
//! carry an ender dragon's flight history.
//!
//! [`Rare<T>`] is an `Option<Box<T>>` that reads as a `T`: until something
//! writes it, a read sees one shared default, and the first write boxes a
//! fresh one. Call sites keep the plain `entity.fox.crouch_amount` spelling.

use std::ops::{Deref, DerefMut};

/// A state type with one shared, never-written default for reads to see.
pub trait Shared: Default + Sync + 'static {
    fn shared() -> &'static Self;
}

/// Implements [`Shared`] for each type.
macro_rules! shared_defaults {
    ($($ty:ty),* $(,)?) => {$(
        impl $crate::entity::rare::Shared for $ty {
            fn shared() -> &'static Self {
                static DEFAULT: std::sync::OnceLock<$ty> = std::sync::OnceLock::new();
                DEFAULT.get_or_init(<$ty>::default)
            }
        }
    )*};
}
pub(crate) use shared_defaults;

pub struct Rare<T: Shared>(Option<Box<T>>);

impl<T: Shared> Rare<T> {
    /// Whether anything ever wrote this state.
    #[cfg(test)]
    pub fn is_set(&self) -> bool {
        self.0.is_some()
    }
}

impl<T: Shared> Default for Rare<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Shared> Deref for Rare<T> {
    type Target = T;

    fn deref(&self) -> &T {
        match &self.0 {
            Some(state) => state,
            None => T::shared(),
        }
    }
}

impl<T: Shared> DerefMut for Rare<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.get_or_insert_with(Box::default)
    }
}

/// Vanilla `Sniffer`'s client-held sounds: the playing `SnifferSoundInstance`s,
/// stopped once digging ends.
#[derive(Default)]
pub struct SnifferSim {
    pub dig_sounds: Vec<u64>,
}

shared_defaults!(SnifferSim);

/// The equipment a mob wears, by slot, with a `HashMap`'s reading API. Most
/// mobs wear nothing, so the eight slots are boxed on the first item.
#[derive(Default)]
pub struct Equipment {
    slots: Option<Box<Slots>>,
}

#[derive(Default)]
struct Slots {
    stacks: [Option<pomme_item::ItemStack>; SLOTS],
    /// Eternal: each present stack again, shared: the frame's render info
    /// copies a pointer to what a mob holds or wears on its head, where it
    /// cloned the stack's components for every mob every frame.
    shared: [Option<std::sync::Arc<pomme_item::ItemStackData>>; SLOTS],
}

const SLOTS: usize = 8;

fn slot_index(slot: pomme_item::components::EquipmentSlot) -> usize {
    use pomme_item::components::EquipmentSlot as S;
    match slot {
        S::Mainhand => 0,
        S::Offhand => 1,
        S::Feet => 2,
        S::Legs => 3,
        S::Chest => 4,
        S::Head => 5,
        S::Body => 6,
        S::Saddle => 7,
    }
}

const SLOT_ORDER: [pomme_item::components::EquipmentSlot; SLOTS] = {
    use pomme_item::components::EquipmentSlot as S;
    [
        S::Mainhand,
        S::Offhand,
        S::Feet,
        S::Legs,
        S::Chest,
        S::Head,
        S::Body,
        S::Saddle,
    ]
};

impl Equipment {
    pub fn get(
        &self,
        slot: &pomme_item::components::EquipmentSlot,
    ) -> Option<&pomme_item::ItemStack> {
        self.slots.as_ref()?.stacks[slot_index(*slot)].as_ref()
    }

    /// Eternal: [`Self::get`]'s stack when present, shared.
    pub fn shared(
        &self,
        slot: &pomme_item::components::EquipmentSlot,
    ) -> Option<&std::sync::Arc<pomme_item::ItemStackData>> {
        self.slots.as_ref()?.shared[slot_index(*slot)].as_ref()
    }

    pub fn insert(
        &mut self,
        slot: pomme_item::components::EquipmentSlot,
        item: pomme_item::ItemStack,
    ) {
        let slots = self.slots.get_or_insert_with(Default::default);
        let i = slot_index(slot);
        slots.shared[i] = item.as_present().cloned().map(std::sync::Arc::new);
        slots.stacks[i] = Some(item);
    }

    pub fn remove(&mut self, slot: &pomme_item::components::EquipmentSlot) {
        if let Some(slots) = &mut self.slots {
            let i = slot_index(*slot);
            slots.stacks[i] = None;
            slots.shared[i] = None;
            if slots.stacks.iter().all(Option::is_none) {
                self.slots = None;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_none()
    }

    pub fn iter(
        &self,
    ) -> impl Iterator<
        Item = (
            pomme_item::components::EquipmentSlot,
            &pomme_item::ItemStack,
        ),
    > {
        SLOT_ORDER
            .into_iter()
            .filter_map(|slot| Some((slot, self.get(&slot)?)))
    }

    pub fn values(&self) -> impl Iterator<Item = &pomme_item::ItemStack> {
        self.iter().map(|(_, stack)| stack)
    }
}

#[cfg(test)]
mod tests {
    use pomme_item::components::EquipmentSlot;

    use super::*;

    #[test]
    fn rare_reads_the_default_and_boxes_on_write() {
        let mut sounds: Rare<SnifferSim> = Rare::default();
        assert!(sounds.dig_sounds.is_empty() && !sounds.is_set());
        sounds.dig_sounds.push(4);
        assert!(sounds.is_set());
        assert_eq!(sounds.dig_sounds, [4]);
    }

    #[test]
    fn equipment_is_empty_until_an_item_goes_in_and_again_after() {
        let mut equipment = Equipment::default();
        assert!(equipment.is_empty());
        assert!(equipment.get(&EquipmentSlot::Head).is_none());
        let stack = pomme_item::ItemStack::default();
        equipment.insert(EquipmentSlot::Saddle, stack.clone());
        assert!(!equipment.is_empty());
        assert_eq!(equipment.get(&EquipmentSlot::Saddle), Some(&stack));
        // An empty stack has nothing to share.
        assert!(equipment.shared(&EquipmentSlot::Saddle).is_none());
        assert!(equipment.get(&EquipmentSlot::Body).is_none());
        assert_eq!(equipment.iter().count(), 1);
        equipment.remove(&EquipmentSlot::Saddle);
        assert!(equipment.is_empty());
    }
}
