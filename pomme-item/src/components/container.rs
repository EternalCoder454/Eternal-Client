//! Eternal: `ItemContainerContents`, the stacks a shulker box item carries.

use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::item as wire;
use pomme_protocol::wire::write_varint;
use pomme_registry::builtin::DataComponentKind;

use super::{Component, read_template};
use crate::ItemStack;
use crate::hash::{Names, Value};

/// Vanilla `ItemContainerContents`: one entry per slot, `Empty` for a slot
/// with nothing in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContainerContents {
    pub slots: Vec<ItemStack>,
}

impl ContainerContents {
    /// `ByteBufCodecs.list(256)`.
    const MAX_SLOTS: usize = 256;

    /// Whether every slot is empty.
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|slot| slot.as_present().is_none())
    }
}

impl Component for ContainerContents {
    const KIND: DataComponentKind = DataComponentKind::Container;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let slots = r.list(Self::MAX_SLOTS, |r| r.optional(read_template))?;
        Ok(Self {
            slots: slots
                .into_iter()
                .map(|slot| slot.unwrap_or(ItemStack::Empty))
                .collect(),
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_varint(buf, self.slots.len() as u32);
        for slot in &self.slots {
            match slot.to_wire() {
                Some(template) => {
                    buf.push(1);
                    wire::write_template(buf, &template);
                }
                None => buf.push(0),
            }
        }
    }

    /// Hashed through `forms`, which already reads this component.
    fn value(&self, _: &dyn Names) -> Option<Value> {
        None
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;

    #[test]
    fn slots_keep_their_places_and_empties() {
        let contents = ContainerContents {
            slots: vec![
                ItemStack::new(ItemKind::Diamond, 5),
                ItemStack::Empty,
                ItemStack::new(ItemKind::Stone, 64),
            ],
        };
        let bytes = contents.to_bytes();
        assert_eq!(ContainerContents::from_bytes(&bytes), Some(contents));
        assert!(!ContainerContents::default().to_bytes().is_empty());
    }

    #[test]
    fn a_container_of_empties_is_empty() {
        let contents = ContainerContents {
            slots: vec![ItemStack::Empty; 3],
        };
        assert!(contents.is_empty());
        assert!(
            !ContainerContents {
                slots: vec![ItemStack::new(ItemKind::Stone, 1)]
            }
            .is_empty()
        );
    }
}
