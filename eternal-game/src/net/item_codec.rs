//! What the client makes of a stack beyond reading it: the hashes a click
//! sends in its components' place and the JSON its tooltip is built from,
//! both from pomme's own component forms (`pomme_item::components`).

use std::sync::OnceLock;

use pomme_item::{ItemStack, ItemStackData};
use pomme_protocol::{Direction, PacketTable, Phase};
use pomme_registry::Registry;

use crate::net::registry_holder::RegistryHolder;

/// The native clientbound packets the item-gated raw handlers own.
#[derive(Clone, Copy)]
pub struct ItemPacketIds {
    pub set_entity_data: u32,
    pub update_advancements: u32,
}

pub fn item_packet_ids() -> ItemPacketIds {
    static IDS: OnceLock<ItemPacketIds> = OnceLock::new();
    *IDS.get_or_init(|| {
        let table = PacketTable::native();
        let id = |name| {
            table
                .id(Phase::Game, Direction::Clientbound, name)
                .unwrap_or_else(|| panic!("{name} in packet table"))
        };
        ItemPacketIds {
            set_entity_data: id("set_entity_data"),
            update_advancements: id("update_advancements"),
        }
    })
}

/// The stack as the JSON a hover event shows an item with, which item
/// tooltips are built from.
pub fn stack_json(
    stack: &ItemStackData,
    registries: &crate::net::registry_holder::RegistryHolder,
) -> serde_json::Value {
    pomme_item::components::stack_json(stack, &SessionNames(registries))
}

/// The connection's registries, for the entry names a hash or saved item
/// holds.
pub struct SessionNames<'a>(pub &'a RegistryHolder);

impl pomme_item::hash::Names for SessionNames<'_> {
    fn name(&self, registry: &str, id: u32) -> Option<pomme_registry::Identifier> {
        self.0.name(&registry.into(), id).cloned()
    }

    fn id(&self, registry: &str, name: &pomme_registry::Identifier) -> Option<u32> {
        self.0.protocol_id(&registry.into(), name)
    }
}

/// `HashedStack.create`: the stack with each component value replaced by
/// the hash of its `CODEC` form; `None` when empty.
// TODO: a value with no form yet goes unhashed, so the server resyncs a slot
// holding one.
pub fn hashed_stack(
    stack: &ItemStack,
    registries: &crate::net::registry_holder::RegistryHolder,
) -> Option<pomme_protocol::serverbound::HashedStack> {
    let data = stack.as_present()?;
    let names = SessionNames(registries);
    let mut hashed = pomme_protocol::serverbound::HashedStack {
        item: data.kind.to_u32(),
        count: data.count,
        added: Vec::new(),
        removed: Vec::new(),
    };
    for (kind, value) in data.component_patch.iter() {
        let Some(bytes) = value else {
            hashed.removed.push(kind.to_u32());
            continue;
        };
        if let Some(value) = pomme_item::components::value_of(kind, bytes, &names) {
            hashed.added.push((kind.to_u32(), value.hash().as_i32()));
        }
    }
    Some(hashed)
}

#[cfg(test)]
mod tests {
    use pomme_item::components::{
        BundleContents, Component as _, Damage, EquipmentSlot, Equippable, MaxDamage, Trim,
    };
    use pomme_protocol::ClientRegistry;
    use pomme_protocol::codec::Reader;
    use pomme_protocol::item::ItemCodec;
    use pomme_protocol::wire::write_varint;
    use pomme_registry::Holder;
    use pomme_registry::builtin::{DataComponentKind, ItemKind};

    use super::*;

    fn component(name: &str) -> u32 {
        ItemCodec::native()
            .registries()
            .id_of(ClientRegistry::DataComponentType, name)
            .unwrap()
    }

    fn var(buf: &mut Vec<u8>, v: u32) {
        write_varint(buf, v);
    }

    /// A vanilla optional stack of `count` `item` with one component.
    fn stack_with(item: ItemKind, name: &str, value: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        var(&mut buf, 1);
        var(&mut buf, item.to_u32());
        var(&mut buf, 1);
        var(&mut buf, 0);
        var(&mut buf, component(name));
        buf.extend(value);
        buf
    }

    fn decode(bytes: &[u8]) -> ItemStack {
        let mut r = Reader::new(bytes);
        let stack = ItemCodec::native().read_stack(&mut r).unwrap();
        r.ensure_eof().unwrap();
        stack.map_or(ItemStack::Empty, |stack| ItemStack::from_wire(&stack))
    }

    /// One bread x2 as a vanilla `ItemStackTemplate`; bread is item 1090.
    const BREAD_TEMPLATE: [u8; 5] = [0xC2, 0x08, 0x02, 0x00, 0x00];

    #[test]
    fn a_removed_component_reads_as_absent_not_as_its_default() {
        let mut bundle = ItemStackData::new(ItemKind::Bundle, 1);
        bundle
            .component_patch
            .remove(DataComponentKind::BundleContents);
        assert_eq!(bundle.component::<BundleContents>(), None);

        let pickaxe = ItemStackData::new(ItemKind::IronPickaxe, 1);
        assert!(pickaxe.component::<MaxDamage>().is_some());
        let unbreakable = pickaxe.without::<MaxDamage>();
        assert!(unbreakable.component::<MaxDamage>().is_none());
    }

    #[test]
    fn bundle_entries_are_item_then_count() {
        assert_eq!(ItemKind::Bread.to_u32(), 1090);
        let mut value = vec![1];
        value.extend(BREAD_TEMPLATE);
        let stack = decode(&stack_with(ItemKind::Bundle, "bundle_contents", &value));
        let contents = stack.component::<BundleContents>().unwrap();
        let entry = contents.items[0].as_present().unwrap();
        assert_eq!((entry.kind, entry.count), (ItemKind::Bread, 2));
    }

    #[test]
    fn creative_slots_go_out_delimited_in_vanilla_layout() {
        let bundle = ItemStack::new(ItemKind::Bundle, 1).with(&BundleContents {
            items: vec![ItemStack::new(ItemKind::Bread, 2)],
        });
        let frame = pomme_protocol::serverbound::GamePacket::SetCreativeModeSlot {
            slot: 36,
            stack: bundle.to_wire(),
        }
        .encode();
        let mut expected = Vec::new();
        var(
            &mut expected,
            pomme_protocol::wire::game_serverbound_id("set_creative_mode_slot"),
        );
        expected.extend(36i16.to_be_bytes());
        var(&mut expected, 1);
        var(&mut expected, ItemKind::Bundle.to_u32());
        var(&mut expected, 1);
        var(&mut expected, 0);
        var(&mut expected, component("bundle_contents"));
        var(&mut expected, 1 + BREAD_TEMPLATE.len() as u32);
        expected.push(1);
        expected.extend(BREAD_TEMPLATE);
        assert_eq!(frame, expected);
    }

    #[test]
    fn an_equippable_reads_its_slot_by_id_and_its_sounds_as_holders() {
        let mut value = Vec::new();
        var(&mut value, 5); // vanilla offhand id
        value.push(1); // 26.4: the sounds are optional
        var(&mut value, 12); // sound holder: id 11
        value.extend([0, 0, 0]); // no asset, overlay or entity set
        value.extend([1, 1, 1, 0, 0]);
        value.push(1);
        var(&mut value, 13); // shearing sound holder: id 12
        let stack = decode(&stack_with(ItemKind::Elytra, "equippable", &value));
        let equippable = stack.component::<Equippable>().unwrap();
        assert_eq!(equippable.slot, EquipmentSlot::Offhand);
        assert!(
            matches!(equippable.equip_sound, Some(Holder::Reference(sound)) if sound.to_u32() == 11)
        );
        assert_eq!(*equippable.to_bytes(), value[..]);
    }

    #[test]
    fn a_trim_reads_registry_entries_and_inline_values() {
        let stack = decode(&stack_with(ItemKind::DiamondChestplate, "trim", &[3, 2]));
        let trim = stack.component::<Trim>().unwrap();
        assert!(matches!(trim.material, Holder::Reference(material) if material.to_u32() == 2));
        assert!(matches!(trim.pattern, Holder::Reference(pattern) if pattern.to_u32() == 1));
        assert_eq!(*trim.to_bytes(), [3, 2]);

        // An inline pattern: asset id, an NBT text description, decal flag.
        let mut inline = vec![3, 0];
        inline.push(11);
        inline.extend(b"minecraft:x");
        inline.extend([8, 0, 1, b'y', 0]);
        let stack = decode(&stack_with(ItemKind::DiamondChestplate, "trim", &inline));
        let trim = stack.component::<Trim>().unwrap();
        let Holder::Direct(pattern) = &trim.pattern else {
            panic!("an inline pattern, got {:?}", trim.pattern);
        };
        assert_eq!(pattern.asset_id.to_string(), "minecraft:x");
        assert!(!pattern.decal);
        assert_eq!(*trim.to_bytes(), inline[..]);
    }

    #[test]
    fn a_component_the_fork_cant_hold_stays_on_the_stack_unread() {
        let mut bytes = Vec::new();
        var(&mut bytes, 1);
        var(&mut bytes, ItemKind::DiamondPickaxe.to_u32());
        var(&mut bytes, 2);
        var(&mut bytes, 0);
        var(&mut bytes, component("can_break"));
        var(&mut bytes, 0); // no predicates
        var(&mut bytes, component("damage"));
        var(&mut bytes, 7);
        let stack = decode(&bytes);
        let data = stack.as_present().unwrap();
        assert_eq!(data.component::<Damage>().unwrap().amount, 7);
        assert_eq!(
            data.component_patch.get(DataComponentKind::CanBreak),
            Some(&[0][..])
        );
    }
}

/// The attribute modifiers a stack's enchantments add, vanilla
/// `EnchantmentHelper.forEachModifier` over each enchantment's
/// `minecraft:attributes` effects, as `attribute_modifiers` entries (one per
/// slot group the enchantment names). `enchantments` is the stack's
/// `enchantments` component as JSON (name to level).
pub fn enchantment_attribute_modifiers(
    enchantments: &serde_json::Map<String, serde_json::Value>,
    registries: &RegistryHolder,
) -> Vec<serde_json::Value> {
    use simdnbt::owned::{NbtList, NbtTag};

    let Some(registry) = registries.get(&"minecraft:enchantment".into()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, level) in enchantments {
        let Some(level) = level.as_i64().filter(|level| *level > 0) else {
            continue;
        };
        let Some(definition) = registry.map.get(&pomme_registry::Identifier::new(name)) else {
            continue;
        };
        let slots: Vec<String> = match definition.get("slots") {
            Some(NbtTag::List(NbtList::String(slots))) => slots
                .iter()
                .map(|slot| slot.to_str().into_owned())
                .collect(),
            Some(NbtTag::String(slot)) => vec![slot.to_str().into_owned()],
            _ => Vec::new(),
        };
        let effects = definition
            .compound("effects")
            .and_then(|effects| effects.get("minecraft:attributes"));
        let Some(NbtTag::List(NbtList::Compound(effects))) = effects else {
            continue;
        };
        for effect in effects {
            let (Some(attribute), Some(id), Some(operation)) = (
                effect.string("attribute"),
                effect.string("id"),
                effect.string("operation"),
            ) else {
                continue;
            };
            let Some(amount) = effect
                .get("amount")
                .and_then(|amount| level_based_value(amount, level as i32))
            else {
                continue;
            };
            for slot in &slots {
                out.push(serde_json::json!({
                    "type": attribute.to_str(),
                    // `EnchantmentAttributeEffect.idForSlot`.
                    "id": format!("{}/{slot}", id.to_str()),
                    "amount": f64::from(amount),
                    "operation": operation.to_str(),
                    "slot": slot,
                }));
            }
        }
    }
    out
}

/// Vanilla `LevelBasedValue.calculate`: a number, or one of the typed forms.
fn level_based_value(tag: &simdnbt::owned::NbtTag, level: i32) -> Option<f32> {
    use simdnbt::owned::{NbtList, NbtTag};

    let number = |tag: &NbtTag| match tag {
        NbtTag::Float(v) => Some(*v),
        NbtTag::Double(v) => Some(*v as f32),
        NbtTag::Int(v) => Some(*v as f32),
        NbtTag::Long(v) => Some(*v as f32),
        NbtTag::Short(v) => Some(f32::from(*v)),
        NbtTag::Byte(v) => Some(f32::from(*v)),
        _ => None,
    };
    if let Some(constant) = number(tag) {
        return Some(constant);
    }
    let NbtTag::Compound(value) = tag else {
        return None;
    };
    let field = |key: &str| value.get(key).and_then(|tag| level_based_value(tag, level));
    let kind = value.string("type")?.to_str();
    let kind = kind.strip_prefix("minecraft:").unwrap_or(&kind).to_owned();
    let level_f = level as f32;
    Some(match kind.as_str() {
        "linear" => field("base")? + field("per_level_above_first")? * (level_f - 1.0),
        "levels_squared" => level_f * level_f + field("added")?,
        "clamped" => field("value")?.clamp(
            value.get("min").and_then(number)?,
            value.get("max").and_then(number)?,
        ),
        "fraction" => {
            let denominator = field("denominator")?;
            if denominator == 0.0 {
                0.0
            } else {
                field("numerator")? / denominator
            }
        }
        "exponent" => field("base")?.powf(field("power")?),
        "lookup" => {
            let values: Vec<f32> = match value.get("values") {
                Some(NbtTag::List(NbtList::Float(values))) => values.clone(),
                Some(NbtTag::List(NbtList::Double(values))) => {
                    values.iter().map(|v| *v as f32).collect()
                }
                Some(NbtTag::List(NbtList::Int(values))) => {
                    values.iter().map(|v| *v as f32).collect()
                }
                _ => Vec::new(),
            };
            match usize::try_from(level - 1).ok().and_then(|i| values.get(i)) {
                Some(found) => *found,
                None => field("fallback")?,
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod enchantment_modifier_tests {
    use simdnbt::owned::{NbtCompound, NbtList, NbtTag};

    use super::*;

    fn linear(base: f32, per: f32) -> NbtTag {
        let mut value = NbtCompound::new();
        value.insert("type", NbtTag::String("minecraft:linear".into()));
        value.insert("base", NbtTag::Float(base));
        value.insert("per_level_above_first", NbtTag::Float(per));
        NbtTag::Compound(value)
    }

    #[test]
    fn level_based_values_follow_vanilla() {
        let mut squared = NbtCompound::new();
        squared.insert("type", NbtTag::String("minecraft:levels_squared".into()));
        squared.insert("added", NbtTag::Float(1.0));
        assert_eq!(level_based_value(&NbtTag::Compound(squared), 5), Some(26.0));
        let mut fraction = NbtCompound::new();
        fraction.insert("type", NbtTag::String("minecraft:fraction".into()));
        fraction.insert("numerator", linear(1.0, 1.0));
        fraction.insert("denominator", linear(2.0, 1.0));
        assert_eq!(
            level_based_value(&NbtTag::Compound(fraction), 3),
            Some(0.75)
        );
        assert_eq!(level_based_value(&NbtTag::Float(2.5), 4), Some(2.5));
    }

    #[test]
    fn an_enchantment_adds_its_modifier_per_slot() {
        let mut effect = NbtCompound::new();
        effect.insert(
            "attribute",
            NbtTag::String("minecraft:water_movement_efficiency".into()),
        );
        effect.insert(
            "id",
            NbtTag::String("minecraft:enchantment.depth_strider".into()),
        );
        effect.insert("operation", NbtTag::String("add_value".into()));
        effect.insert("amount", linear(0.333_333_34, 0.333_333_34));
        let mut effects = NbtCompound::new();
        effects.insert(
            "minecraft:attributes",
            NbtTag::List(NbtList::Compound(vec![effect])),
        );
        let mut definition = NbtCompound::new();
        definition.insert("slots", NbtTag::List(NbtList::String(vec!["feet".into()])));
        definition.insert("effects", NbtTag::Compound(effects));
        let mut holder = RegistryHolder::default();
        holder.append(
            "minecraft:enchantment".into(),
            vec![(
                pomme_registry::Identifier::new("minecraft:depth_strider"),
                Some(definition),
            )],
        );
        let mut enchantments = serde_json::Map::new();
        enchantments.insert("minecraft:depth_strider".into(), 3.into());
        let modifiers = enchantment_attribute_modifiers(&enchantments, &holder);
        assert_eq!(modifiers.len(), 1);
        assert_eq!(modifiers[0]["slot"], "feet");
        assert_eq!(
            modifiers[0]["id"],
            "minecraft:enchantment.depth_strider/feet"
        );
        assert!((modifiers[0]["amount"].as_f64().unwrap() - 1.0).abs() < 1e-6);
    }
}
