//! Vanilla `EntityRenderer.getPackedLightCoords`: an entity's light, read at
//! its light probe (the eye), with each renderer's `getBlockLightLevel`.

use eternal_core::components::Position;
use eternal_world::block::BlockStateData;
use eternal_world::chunk::{ChunkStore, ColumnExtra};
use pomme_registry::builtin::EntityKind;

use crate::renderer::chunk::block_lighter::{LightLevels, LightSource, WorldLight};

/// Eternal: the live world as [`entity_light`] reads it, both levels from
/// one column lookup. [`WorldLight`] looks the column up for each level, a
/// hash each, which every mob, name tag and held item paid every frame.
pub struct ProbeLight<'a, 'w, E = ()>(pub &'a WorldLight<'w, E>);

impl<E: ColumnExtra> LightSource for ProbeLight<'_, '_, E> {
    fn state_data(&self, at: [i32; 3]) -> &BlockStateData {
        self.0.state_data(at)
    }

    fn levels(&self, at: [i32; 3]) -> LightLevels {
        store_levels(self.0.chunks, at)
    }
}

/// `ChunkStore.get_sky_light` and `get_block_light` at `at`, the column
/// found once: an unloaded column reads open sky and no block light, as
/// they do.
fn store_levels<E: ColumnExtra>(chunks: &ChunkStore<E>, [x, y, z]: [i32; 3]) -> LightLevels {
    match chunks.light_data.get(&(x.div_euclid(16), z.div_euclid(16))) {
        Some(column) => {
            let (x, z) = (x.rem_euclid(16), z.rem_euclid(16));
            LightLevels::new(
                column.get_sky_light(x, y, z),
                column.get_block_light(x, y, z),
            )
        }
        None => LightLevels::new(15, 0),
    }
}

/// The light an entity of `kind` renders with, its eye at `eye`. `on_fire` is
/// the shared fire flag; `dark_ticks` the glow squid's dark countdown.
// TODO: an armor stand marker probes its brightest block (`ArmorStand.
// getLightProbePosition`), a heart-bound creaking is fire immune, and a mob's
// eye height ignores its pose.
pub fn entity_light(
    world: &impl LightSource,
    kind: EntityKind,
    eye: Position,
    on_fire: bool,
    dark_ticks: i32,
) -> LightLevels {
    let levels = world.levels(eye.floor().as_ivec3().to_array());
    let block = if is_on_fire(kind, on_fire) {
        15
    } else {
        levels.block()
    };
    LightLevels::new(levels.sky(), block_light_level(kind, block, dark_ticks))
}

/// The client's `Entity.isOnFire`: the shared fire flag, on a kind that
/// isn't fire immune. A blaze's flag is its charge, which `Blaze.isOnFire`
/// reads regardless.
pub fn is_on_fire(kind: EntityKind, on_fire_flag: bool) -> bool {
    on_fire_flag && (kind == EntityKind::Blaze || !fire_immune(kind))
}

/// `EntityType.Builder.fireImmune` in `EntityTypes`: these never show as on
/// fire (`Entity.isOnFire`).
fn fire_immune(kind: EntityKind) -> bool {
    use EntityKind::*;
    matches!(
        kind,
        AreaEffectCloud
            | Blaze
            | EnderDragon
            | EndCrystal
            | Ghast
            | MagmaCube
            | Shulker
            | Strider
            | Tnt
            | Vex
            | Warden
            | Wither
            | WitherSkeleton
            | Zoglin
            | ZombifiedPiglin
    )
}

/// The renderers' `getBlockLightLevel` overrides of `block`.
fn block_light_level(kind: EntityKind, block: u8, dark_ticks: i32) -> u8 {
    use EntityKind::*;
    match kind {
        Allay | Blaze | DragonFireball | MagmaCube | ShulkerBullet | Vex | Wither | WitherSkull => {
            15
        }
        kind if super::non_living::thrown_item_style(kind).is_some_and(|s| s.full_bright) => 15,
        ExperienceOrb => (block + 7).min(15),
        // `ItemFrameRenderer.GLOW_FRAME_BRIGHTNESS`.
        GlowItemFrame => block.max(5),
        // `Mth.clampedLerp` truncated to an int.
        GlowSquid => match ((1.0 - dark_ticks as f32 / 10.0).clamp(0.0, 1.0) * 15.0) as u8 {
            15 => 15,
            glow => glow.max(block),
        },
        _ => block,
    }
}

#[cfg(test)]
mod tests {
    use eternal_world::block::BlockStateData;

    use super::*;

    /// Sky 12 and block 3 everywhere but y = 0, which is sky 0 and block 9.
    struct Levels;

    impl LightSource for Levels {
        fn state_data(&self, _: [i32; 3]) -> &BlockStateData {
            unreachable!()
        }

        fn levels(&self, [_, y, _]: [i32; 3]) -> LightLevels {
            if y == 0 {
                LightLevels::new(0, 9)
            } else {
                LightLevels::new(12, 3)
            }
        }
    }

    fn light(kind: EntityKind, eye_y: f64, on_fire: bool, dark_ticks: i32) -> LightLevels {
        entity_light(
            &Levels,
            kind,
            Position::new(0.5, eye_y, 0.5),
            on_fire,
            dark_ticks,
        )
    }

    /// Eternal: one lookup reads what the store's two did, loaded column
    /// or not, either side of zero.
    #[test]
    fn one_lookup_reads_the_stores_levels() {
        use eternal_world::chunk::ChunkLightData;
        use eternal_world::light::DataLayer;

        let mut chunks = ChunkStore::<()>::new(4);
        let layers = |levels: [u8; 3]| Vec::from(levels.map(|l| Some(DataLayer::filled(l))));
        chunks.light_data.insert(
            (-1, 0),
            std::sync::Arc::new(ChunkLightData {
                sky_sections: layers([0, 6, 11]),
                block_sections: layers([2, 9, 4]),
                min_y: 0,
                has_sky: true,
                sky_top_section: Some(3),
            }),
        );
        for at in [
            [-1, 5, 3],
            [-16, 20, 15],
            [-17, 5, 0],
            [0, 5, 0],
            [-3, 40, -1],
            [-3, 100, 2],
            [-8, -4, 7],
        ] {
            let [x, y, z] = at;
            assert_eq!(
                store_levels(&chunks, at),
                LightLevels::new(
                    chunks.get_sky_light(x, y, z),
                    chunks.get_block_light(x, y, z)
                ),
                "{at:?}"
            );
        }
    }

    #[test]
    fn probes_the_block_holding_the_eye() {
        assert_eq!(
            light(EntityKind::Cow, 0.99, false, 0),
            LightLevels::new(0, 9)
        );
        assert_eq!(
            light(EntityKind::Cow, 1.0, false, 0),
            LightLevels::new(12, 3)
        );
        assert_eq!(
            light(EntityKind::Cow, -0.01, false, 0),
            LightLevels::new(12, 3)
        );
    }

    #[test]
    fn fire_lights_all_but_the_fire_immune() {
        assert_eq!(
            light(EntityKind::Cow, 1.5, true, 0),
            LightLevels::new(12, 15)
        );
        assert_eq!(
            light(EntityKind::Ghast, 1.5, true, 0),
            LightLevels::new(12, 3)
        );
    }

    #[test]
    fn renderer_overrides() {
        assert_eq!(
            light(EntityKind::Blaze, 1.5, false, 0),
            LightLevels::new(12, 15)
        );
        assert_eq!(
            light(EntityKind::ExperienceOrb, 1.5, false, 0),
            LightLevels::new(12, 10)
        );
        assert_eq!(
            light(EntityKind::Fireball, 1.5, false, 0),
            LightLevels::new(12, 15)
        );
        assert_eq!(
            light(EntityKind::GlowItemFrame, 1.5, false, 0),
            LightLevels::new(12, 5)
        );
        assert_eq!(
            light(EntityKind::GlowItemFrame, 0.5, false, 0),
            LightLevels::new(0, 9)
        );
        assert_eq!(
            light(EntityKind::ExperienceOrb, 0.5, false, 0),
            LightLevels::new(0, 15)
        );
        assert_eq!(
            light(EntityKind::GlowSquid, 1.5, false, 0),
            LightLevels::new(12, 15)
        );
        // 5 dark ticks left: lerp 0.5 -> 7.
        assert_eq!(
            light(EntityKind::GlowSquid, 1.5, false, 5),
            LightLevels::new(12, 7)
        );
        assert_eq!(
            light(EntityKind::GlowSquid, 0.5, false, 10),
            LightLevels::new(0, 9)
        );
    }
}
