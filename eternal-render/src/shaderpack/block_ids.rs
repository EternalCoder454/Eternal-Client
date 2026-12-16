//! Eternal: a shader pack's `block.properties` ids
//! ([`eternal_shaderpack::block_ids`]) applied to this client's block states.

use std::sync::Arc;

use eternal_game::world::block::{BlockStateTable, BlockTags};
pub use eternal_shaderpack::block_ids::*;

/// Each state's id, by state id ([`Matcher::id`]).
fn state_ids(ids: &BlockIds, table: BlockStateTable, tags: &BlockTags) -> Vec<i32> {
    let matcher = ids.matcher();
    (0..table.state_count() as u32)
        .filter_map(|id| table.try_state(id))
        .map(|state| {
            let data = table.block_state_data(state);
            let properties = data.properties();
            matcher.id(
                data.id(),
                |key| properties.get(key).map(|v| v.to_string()),
                |tag| tags.contains(tag, data.id()),
            )
        })
        .collect()
}

/// The packed `mc_Entity` of every block state: Iris's `(id + 1) << 1`, with
/// the low bit set for `water` and `lava`, whose states only fluid quads take
/// (`BlockStateTable::fluid_block`), which the terrain shaders look up by each
/// vertex's block state (Eternal, 2026-12-15; the mesher wrote it into every
/// vertex before). With the dimension's up-face shade, the flat shade of a
/// block quad with directional shading off.
pub struct PackBlockIds {
    /// The entries these came from, to tell when a pack changes.
    pub source: Arc<BlockIds>,
    pub up_shade: f32,
    states: Vec<u32>,
}

impl PackBlockIds {
    pub fn new(
        source: Arc<BlockIds>,
        table: BlockStateTable,
        tags: &BlockTags,
        up_shade: f32,
    ) -> Self {
        let emission = |state: u32| {
            table
                .try_state(state)
                .map_or(0, |s| table.block_state_data(s).light_props().emission)
        };
        let fluid = |state: u32| {
            table
                .try_state(state)
                .is_some_and(|s| matches!(table.block_state_data(s).id(), "water" | "lava"))
        };
        let states = state_ids(&source, table, tags)
            .into_iter()
            .zip(0u32..)
            .map(|(id, state)| {
                ((id + 1) as u32) << 1 & ENTITY_MASK
                    | u32::from(fluid(state))
                    | u32::from(emission(state).min(15)) << 28
            })
            .collect();
        Self {
            source,
            up_shade,
            states,
        }
    }

    /// Every state's packed id, by state id.
    pub fn states(&self) -> &[u32] {
        &self.states
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_without_block_properties_read_the_legacy_ids() {
        let table = BlockStateTable::native();
        let state_ids = state_ids(&BlockIds::legacy(), table, &BlockTags::default());
        let id = |name| state_ids[table.find_state(name, &[]).id() as usize];
        assert_eq!(id("stone"), 1);
        assert_eq!(id("white_wool"), 35);
        assert_eq!(id("emerald_block"), -123);
        assert_eq!(id("dirt"), -1);
    }

    #[test]
    fn states_take_the_first_matching_id() {
        let ids = BlockIds::parse(
            "block.10=grass_block:snowy=false\nblock.20=grass_block stone\nblock.30=%minecraft:mineable/pickaxe\n",
        );
        let table = BlockStateTable::native();
        let state_ids = state_ids(&ids, table, &BlockTags::default());
        let id =
            |name, props: &[(&str, &str)]| state_ids[table.find_state(name, props).id() as usize];
        assert_eq!(id("grass_block", &[("snowy", "false")]), 10);
        assert_eq!(id("grass_block", &[("snowy", "true")]), 20);
        assert_eq!(id("stone", &[]), 20);
        assert_eq!(id("dirt", &[]), -1);
    }
}
