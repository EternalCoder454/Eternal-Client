//! Removing and moving tracked entities.

#[allow(unused_imports)]
use super::*;

impl AppCore {
    /// Drops `ids` from every entity store and the state keyed by them, for a
    /// server's `remove_entities` and for what the client discards itself.
    pub(crate) fn remove_entities(
        &mut self,
        renderer: &mut Renderer,
        game: &mut GameState,
        ids: &[i32],
    ) {
        for id in ids {
            if let Some(entity) = game.entity_store.remove_living(*id)
                && let Some(uuid) = entity.player_uuid.or_else(|| {
                    // Eternal: a mannequin's skin, unless another draws it.
                    entity
                        .mannequin
                        .as_ref()
                        .map(|mannequin| mannequin.skin_uuid())
                })
                && !game.entity_store.draws_skin(&uuid)
            {
                self.remove_player_skin(renderer, &uuid);
            }
            game.entity_positions.remove(id);
            game.entity_kinds.remove(id);
            game.silent_entities.remove(id);
            game.server.leashes.remove(id);
            self.audio.stop_entity_sounds(*id);
        }
        game.item_entity_store.remove(ids);
        game.non_living_store.remove(ids);
        if game.controlled_vehicle_id.is_some_and(|v| ids.contains(&v)) {
            game.controlled_vehicle_id = None;
        }
        if game.riding_vehicle_id.is_some_and(|v| ids.contains(&v)) {
            game.riding_vehicle_id = None;
        }
        for id in ids {
            game.vehicle_passengers.remove(id);
        }
        for (vehicle, passengers) in &mut game.vehicle_passengers {
            passengers.retain(|p| !ids.contains(p));
            if passengers.is_empty()
                && let Some(e) = game.entity_store.living.get_mut(vehicle)
            {
                e.is_vehicle = false;
            }
        }
    }

    /// A server move's delta for the non-living store and `entity_positions`;
    /// a hanging entity's position re-derives from its block.
    pub(super) fn move_tracked_entity(
        &mut self,
        game: &mut GameState,
        id: i32,
        delta: glam::DVec3,
        on_ground: bool,
    ) {
        game.non_living_store.move_delta(id, delta, on_ground);
        if let Some(pos) = game.entity_positions.get_mut(&id) {
            *pos += delta;
        }
        sync_hanging_position(game, id);
        if let Some(pos) = game.entity_positions.get(&id) {
            self.audio.update_entity_sound_position(id, *pos);
        }
    }

    pub(super) fn remove_player_skin(&mut self, renderer: &mut Renderer, uuid: &uuid::Uuid) {
        self.requested_player_skins.remove(uuid);
        let removed = self.player_faces.remove(uuid).is_some();
        if removed {
            self.player_faces_dirty = true;
        }
        renderer.remove_player_entity_skin(uuid);
    }
}
