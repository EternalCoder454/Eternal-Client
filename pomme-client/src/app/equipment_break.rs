//! Eternal: `LivingEntity.handleEntityEvent` 47..=52, 65 and 68, the broken
//! equipment events. The client still holds the stack when one arrives (the
//! slot update follows), so it plays the stack's break sound and throws its
//! item crumbs (`LivingEntity.breakItem`).

use pomme_item::components::EquipmentSlot;
use pomme_item::{ItemStack, ItemStackData};
use pomme_protocol::codec::Reader;
use pomme_registry::Registry;
use pomme_registry::builtin::{DataComponentKind, SoundEvent};

use crate::app::phases::in_game::GameState;
use crate::audio::{AudioEngine, CATEGORY_HOSTILE, CATEGORY_NEUTRAL, CATEGORY_PLAYERS, SoundRef};
use crate::entity::components::Position;

/// `LivingEntity.breakItem`'s crumb count.
const BREAK_PARTICLES: u32 = 5;

/// The slot `LivingEntity.handleEntityEvent` breaks the item of for `event`.
pub fn slot_for_event(event: i8) -> Option<EquipmentSlot> {
    Some(match event {
        47 => EquipmentSlot::Mainhand,
        48 => EquipmentSlot::Offhand,
        49 => EquipmentSlot::Head,
        50 => EquipmentSlot::Chest,
        51 => EquipmentSlot::Legs,
        52 => EquipmentSlot::Feet,
        65 => EquipmentSlot::Body,
        68 => EquipmentSlot::Saddle,
        _ => return None,
    })
}

/// The sound `stack`'s `break_sound` component names (its default is
/// `entity.item.break`; a shield and wolf armour have their own), or `None`
/// for a stack without one.
pub fn break_sound(stack: &ItemStackData) -> Option<SoundRef> {
    parse_sound(stack.component_bytes(DataComponentKind::BreakSound)?)
}

/// A wire `Holder<SoundEvent>`: zero and a location, else the entry's id
/// plus one.
fn parse_sound(bytes: &[u8]) -> Option<SoundRef> {
    let mut r = Reader::new(bytes);
    match r.varint().ok()? {
        0 => Some(SoundRef::from_id(r.identifier().ok()?)),
        id => SoundEvent::from_u32(id - 1).map(|event| SoundRef::from_id(event.to_str())),
    }
}

/// `getSoundSource`: players are Players, monsters Hostile, the rest Neutral.
pub fn sound_category(kind: pomme_registry::builtin::EntityKind) -> u8 {
    if kind == pomme_registry::builtin::EntityKind::Player {
        CATEGORY_PLAYERS
    } else if crate::ui::eternal_debug::is_hostile(kind) {
        CATEGORY_HOSTILE
    } else {
        CATEGORY_NEUTRAL
    }
}

/// Plays and throws what a break of `stack` does for an entity at `pos`
/// looking along `look` (degrees `(x_rot, y_rot)`), eyes at `eye`.
#[allow(clippy::too_many_arguments)]
fn break_item(
    audio: &AudioEngine,
    game: &mut GameState,
    stack: &ItemStackData,
    silent: bool,
    category: u8,
    pos: Position,
    eye: Position,
    look: (f32, f32),
) {
    if stack.is_empty() {
        return;
    }
    if !silent && let Some(sound) = break_sound(stack) {
        audio.play_world_sound(
            &sound,
            category,
            pos,
            0.8,
            0.8 + fastrand::f32() * 0.4,
            fastrand::u64(..),
        );
    }
    game.particle_store.add_item_use_particles(
        BREAK_PARTICLES,
        &crate::particle::item_particle_texture(stack.kind),
        eye.into(),
        look.0,
        look.1,
    );
}

/// An `event` of `id` that broke a slot's item: the entity's own stack in it.
pub fn handle(
    audio: &AudioEngine,
    game: &mut GameState,
    selected: u8,
    id: i32,
    slot: EquipmentSlot,
) {
    let silent = game.silent_entities.contains(&id);
    if id == game.player.entity_id {
        let Some(stack) = game.player.inventory.equipped(slot, selected).cloned() else {
            return;
        };
        let (pos, eye) = (game.player.position, game.player.eye_pos());
        let look = (
            game.player.look_dir.x_rot_deg(),
            game.player.look_dir.y_rot_deg(),
        );
        break_item(
            audio,
            game,
            &stack,
            silent,
            CATEGORY_PLAYERS,
            pos,
            eye,
            look,
        );
    } else if let Some(e) = game.entity_store.living.get(&id) {
        let Some(ItemStack::Present(stack)) = e.equipment(slot).cloned() else {
            return;
        };
        let category = sound_category(e.entity_type);
        let (pos, eye) = (e.position, e.eye_position(1.0));
        let look = (e.look_dir.x_rot_deg(), e.look_dir.y_rot_deg());
        break_item(audio, game, &stack, silent, category, pos, eye, look);
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;

    #[test]
    fn events_map_to_vanilla_slots() {
        let expected = [
            (47, EquipmentSlot::Mainhand),
            (48, EquipmentSlot::Offhand),
            (49, EquipmentSlot::Head),
            (50, EquipmentSlot::Chest),
            (51, EquipmentSlot::Legs),
            (52, EquipmentSlot::Feet),
            (65, EquipmentSlot::Body),
            (68, EquipmentSlot::Saddle),
        ];
        for (event, slot) in expected {
            assert_eq!(slot_for_event(event), Some(slot), "event {event}");
        }
        for event in [3, 46, 53, 54, 64, 66, 67, 69, -1] {
            assert_eq!(slot_for_event(event), None, "event {event}");
        }
    }

    #[test]
    fn monsters_break_items_hostile() {
        use pomme_registry::builtin::EntityKind as K;
        assert_eq!(sound_category(K::Zombie), CATEGORY_HOSTILE);
        assert_eq!(sound_category(K::Skeleton), CATEGORY_HOSTILE);
        assert_eq!(sound_category(K::Player), CATEGORY_PLAYERS);
        assert_eq!(sound_category(K::Villager), CATEGORY_NEUTRAL);
    }

    #[test]
    fn a_tool_breaks_with_the_default_sound() {
        let pick = ItemStackData::new(ItemKind::IronPickaxe, 1);
        assert_eq!(
            break_sound(&pick).unwrap().event_name(),
            "entity.item.break"
        );
    }

    #[test]
    fn a_shield_and_wolf_armor_break_with_their_own() {
        let shield = ItemStackData::new(ItemKind::Shield, 1);
        assert_eq!(
            break_sound(&shield).unwrap().event_name(),
            "item.shield.break"
        );
        let armor = ItemStackData::new(ItemKind::WolfArmor, 1);
        assert_eq!(
            break_sound(&armor).unwrap().event_name(),
            "item.wolf_armor.break"
        );
    }

    #[test]
    fn a_direct_sound_is_named_by_its_location() {
        let mut bytes = vec![0];
        pomme_protocol::wire::write_utf(&mut bytes, "minecraft:block.anvil.land");
        bytes.push(0);
        assert_eq!(
            parse_sound(&bytes).unwrap().event_name(),
            "block.anvil.land"
        );
    }
}
