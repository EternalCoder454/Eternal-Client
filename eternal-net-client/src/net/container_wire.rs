//! Container, inventory and equipment packets, decoded by pomme for every
//! session: translated frames already carry the native layout, and item and
//! menu ids are remapped from the wire version's.

use crossbeam_channel::Sender;
use eternal_input::chat_component::ComponentText;
use pomme_item::ItemStack;
use pomme_item::components::EquipmentSlot;
use pomme_protocol::codec::DecodeResult;
use pomme_protocol::container::{self, ContainerPacket};
use pomme_protocol::{ClientRegistry, item};
use pomme_registry::Registry;
use pomme_registry::builtin::MenuKind;

use super::NetworkEvent;
use super::handler::send_ordered;
use super::translate::native_id;

/// Decodes a container packet; `None` for any other packet.
pub fn handle_raw_container_packet(
    packet_id: u32,
    payload: &[u8],
    event_tx: &Sender<NetworkEvent>,
) -> Option<DecodeResult<()>> {
    Some(
        super::read_raw_packet(packet_id, payload, container::read)?.map(|packet| {
            if let Some(event) = event(packet) {
                send_ordered(event_tx, event);
            }
        }),
    )
}

/// The client event for a packet, if the client acts on it.
fn event(packet: ContainerPacket) -> Option<NetworkEvent> {
    Some(match packet {
        ContainerPacket::OpenScreen {
            container_id,
            menu,
            title,
        } => {
            let Some(menu_type) =
                native_id(ClientRegistry::Menu, menu).and_then(MenuKind::from_u32)
            else {
                tracing::debug!("Ignoring a screen with unknown menu {menu}");
                return None;
            };
            let (title, title_spans) = match super::chat::read_component(&title, &mut 0) {
                // Eternal: the styled runs too, for a title drawn in a pack's
                // font (server menus drawn with font glyphs).
                Ok(title) => (
                    title.plain_text(),
                    eternal_text::text::format_component_spans(
                        &title,
                        eternal_text::text::SLOT_LABEL_COLOR,
                    ),
                ),
                Err(e) => {
                    tracing::debug!("Unreadable screen title: {e}");
                    (String::new(), Vec::new())
                }
            };
            NetworkEvent::OpenScreen {
                container_id,
                menu_type,
                title,
                title_spans,
            }
        }
        ContainerPacket::Content {
            container_id,
            state_id,
            items,
            carried,
        } => NetworkEvent::ContainerContent {
            container_id,
            items: items.into_iter().map(stack).collect(),
            carried: stack(carried),
            state_id,
        },
        ContainerPacket::Slot {
            container_id,
            state_id,
            slot,
            item,
        } => NetworkEvent::ContainerSlot {
            container_id,
            index: slot as u16,
            item: stack(item),
            state_id,
        },
        ContainerPacket::Data {
            container_id,
            id,
            value,
        } => NetworkEvent::ContainerData {
            container_id,
            id: id as u16,
            value: value as u16,
        },
        ContainerPacket::Close { .. } => NetworkEvent::ContainerClosed,
        ContainerPacket::MerchantOffers {
            container_id,
            offers,
            level,
            xp,
            show_progress,
            can_restock,
        } => NetworkEvent::MerchantOffers {
            container_id,
            // An offer with an item this version lacks is left out; the rest
            // keep their place in the server's list.
            offers: offers
                .iter()
                .enumerate()
                .filter_map(|(index, offer)| {
                    eternal_game::trade::Offer::from_wire(offer, index, item)
                })
                .collect(),
            level: level as i32,
            xp: xp as i32,
            show_progress,
            can_restock,
        },
        ContainerPacket::MountScreenOpen {
            container_id,
            columns,
            entity_id,
        } => NetworkEvent::MountScreenOpen {
            container_id,
            columns,
            entity_id,
        },
        ContainerPacket::Cursor { item } => NetworkEvent::CursorItem { item: stack(item) },
        ContainerPacket::PlayerInventory { slot, item } => NetworkEvent::PlayerInventorySlot {
            index: slot,
            item: stack(item),
        },
        ContainerPacket::Equipment { entity, slots } => NetworkEvent::EntityEquipment {
            entity_id: entity,
            slots: slots
                .into_iter()
                .map(|(slot, item)| Some((EquipmentSlot::from_byte(slot)?, stack(item))))
                .collect::<Option<_>>()?,
        },
    })
}

/// A wire stack as the client's, empty when its item has no native
/// counterpart.
fn stack(stack: Option<item::ItemStack>) -> ItemStack {
    stack
        .and_then(|mut stack| {
            stack.item = item(stack.item)?;
            Some(ItemStack::from_wire(&stack))
        })
        .unwrap_or(ItemStack::Empty)
}

/// A wire item id as the client's: remapped from the wire version's ids
/// unless translation already did.
fn item(id: u32) -> Option<u32> {
    if super::translate::active().is_some_and(|t| t.translates_items()) {
        Some(id)
    } else {
        native_id(ClientRegistry::Item, id)
    }
}

#[cfg(test)]
mod tests {
    use pomme_protocol::item::ItemCodec;
    use pomme_protocol::wire::write_varint;
    use pomme_protocol::{ClientRegistry, Direction, PacketTable, Phase};
    use pomme_registry::builtin::ItemKind;

    use super::*;

    fn var(buf: &mut Vec<u8>, v: u32) {
        write_varint(buf, v);
    }

    /// A vanilla optional stack of one `item` with one component.
    fn stack_with(item: ItemKind, name: &str, value: &[u8]) -> Vec<u8> {
        let component = ItemCodec::native()
            .registries()
            .id_of(ClientRegistry::DataComponentType, name)
            .unwrap();
        let mut buf = Vec::new();
        var(&mut buf, 1);
        var(&mut buf, item.to_u32());
        var(&mut buf, 1);
        var(&mut buf, 0);
        var(&mut buf, component);
        buf.extend(value);
        buf
    }

    /// One bread x2 as a vanilla `ItemStackTemplate`; bread is item 1067.
    const BREAD_TEMPLATE: [u8; 5] = [0xAB, 0x08, 0x02, 0x00, 0x00];

    #[test]
    fn container_set_content_decodes() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let mut payload = Vec::new();
        var(&mut payload, 1); // container id
        var(&mut payload, 9); // state id
        var(&mut payload, 2);
        payload.push(0); // empty slot
        let mut value = vec![1];
        value.extend(BREAD_TEMPLATE);
        payload.extend(stack_with(ItemKind::Bundle, "bundle_contents", &value));
        payload.push(0); // empty carried item
        let id = PacketTable::native()
            .id(Phase::Game, Direction::Clientbound, "container_set_content")
            .unwrap();
        let handle = |payload: &[u8]| handle_raw_container_packet(id, payload, &tx).unwrap();
        handle(&payload).unwrap();
        let crate::net::NetworkEvent::ContainerContent {
            container_id,
            items,
            carried,
            state_id,
        } = rx.try_recv().unwrap()
        else {
            panic!("wrong event");
        };
        assert_eq!((container_id, state_id), (1, 9));
        assert!(items[0].is_empty() && carried.is_empty());
        assert_eq!(items[1].kind(), ItemKind::Bundle);

        payload.push(0xEE);
        assert!(handle(&payload).is_err());
    }
}
