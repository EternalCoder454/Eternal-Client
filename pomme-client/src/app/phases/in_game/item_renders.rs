//! Dropped items, item frames, moving blocks and vault items, as render infos.

#[allow(unused_imports)]
use super::*;

pub(super) fn stack_render_count(count: i32) -> usize {
    if count <= 1 {
        1
    } else if count <= 16 {
        2
    } else if count <= 32 {
        3
    } else if count <= 48 {
        4
    } else {
        5
    }
}

/// Eternal: what [`build_weather_columns`] found around the camera's block,
/// before the per-frame occlusion test; kept while the key matches.
#[derive(Default)]
struct WeatherColumnCache {
    key: Option<WeatherKey>,
    /// `(x, z, bottom_y, top_y, precipitation, light)` per column.
    columns: Vec<(
        i32,
        i32,
        i32,
        i32,
        eternal_render::renderer::pipelines::weather::Precip,
        LightLevels,
    )>,
}

/// Everything the column scan reads: the camera's block (each column's span
/// and the biome sample's height), the radius, the biome climates and the
/// world (heightmaps, biomes and light), which [`GameState::world_revision`]
/// stands for: every block, light or biome change remeshes or (un)loads a
/// column, and each of those bumps it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct WeatherKey {
    cam: [i32; 3],
    radius: i32,
    climate: usize,
    world_revision: u64,
}

thread_local! {
    static WEATHER_COLUMNS: std::cell::RefCell<WeatherColumnCache> = Default::default();
}

/// Builds the rain/snow columns in a square around the camera (vanilla
/// WeatherEffectRenderer.extractRenderState). Returns empty when it is not
/// raining or when no precipitation biomes are nearby.
/// Eternal: the scan (two chunk reads and a light lookup per column, some
/// 441 columns) runs again only when the camera changes block, the radius
/// changes or the world changes ([`WeatherKey`]); the occlusion test, which
/// follows the view, still runs every frame.
pub(super) fn build_weather_columns(
    world_light: &WorldLight,
    biome_climate: &HashMap<u32, BiomeClimate>,
    world_revision: u64,
    cam: glam::DVec3,
    rain: f32,
    hidden: &dyn Fn(glam::DVec3, glam::DVec3) -> bool,
) -> Vec<eternal_render::renderer::WeatherColumn> {
    use eternal_render::renderer::WeatherColumn;
    use eternal_render::renderer::pipelines::weather::{Precip, WEATHER_RADIUS, precipitation_for};

    if rain <= 0.0 {
        return Vec::new();
    }

    let chunk_store = world_light.chunks;
    let cam_x = cam.x.floor() as i32;
    let cam_y = cam.y.floor() as i32;
    let cam_z = cam.z.floor() as i32;
    // Eternal: Video Settings' Weather Radius, at most the buffers' size.
    let radius = eternal_render::renderer::view_options::weather_radius().min(WEATHER_RADIUS);
    let key = WeatherKey {
        cam: [cam_x, cam_y, cam_z],
        radius,
        climate: std::ptr::from_ref(biome_climate) as usize,
        world_revision,
    };

    WEATHER_COLUMNS.with_borrow_mut(|cache| {
        if cache.key != Some(key) {
            cache.key = Some(key);
            cache.columns.clear();
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    let wx = cam_x + dx;
                    let wz = cam_z + dz;
                    let terrain = chunk_store.motion_blocking_height(wx, wz);
                    let y0 = (cam_y - radius).max(terrain);
                    let y1 = (cam_y + radius).max(terrain);
                    if y1 - y0 == 0 {
                        continue;
                    }
                    let climate = biome_climate
                        .get(&chunk_store.biome_id(wx, cam_y, wz))
                        .copied()
                        .unwrap_or_default();
                    let precip = precipitation_for(&climate, cam_y);
                    if precip == Precip::None {
                        continue;
                    }
                    let light =
                        block_lighter::light_coords(world_light, [wx, cam_y.max(terrain), wz]);
                    cache.columns.push((wx, wz, y0, y1, precip, light));
                }
            }
        }
        cache
            .columns
            .iter()
            .filter(|&&(wx, wz, y0, y1, ..)| {
                !hidden(
                    glam::dvec3(f64::from(wx), f64::from(y0), f64::from(wz)),
                    glam::dvec3(f64::from(wx + 1), f64::from(y1), f64::from(wz + 1)),
                )
            })
            .map(|&(x, z, y0, y1, precip, light)| WeatherColumn {
                x,
                z,
                bottom_y: y0 as f32,
                top_y: y1 as f32,
                precip,
                light,
            })
            .collect()
    })
}

pub(super) fn item_stack_seed(item_id: u32, damage: i32) -> i64 {
    (item_id as i32).wrapping_add(damage) as i64
}

pub(super) fn transform_item_bounds(
    min: glam::Vec3,
    max: glam::Vec3,
    transform: glam::Mat4,
) -> (glam::Vec3, glam::Vec3) {
    let mut out_min = glam::Vec3::splat(f32::INFINITY);
    let mut out_max = glam::Vec3::splat(f32::NEG_INFINITY);
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                let point = transform.transform_point3(glam::Vec3::new(x, y, z));
                out_min = out_min.min(point);
                out_max = out_max.max(point);
            }
        }
    }
    (out_min, out_max)
}

#[cfg(test)]
mod dropped_item_tests {
    use pomme_registry::builtin::EntityKind;

    use crate::app::phases::in_game::{
        hand_visible, item_stack_seed, should_render_local_player, sleeping_head_pitch_deg,
        standing_eye_height, transform_item_bounds,
    };

    #[test]
    fn dropped_item_scatter_seed_includes_damage() {
        assert_eq!(item_stack_seed(42, 0), 42);
        assert_eq!(item_stack_seed(42, 7), 49);
        assert_eq!(item_stack_seed(u32::MAX, 2), 1);
    }

    #[test]
    fn sleeping_head_pitch_is_zero_like_vanilla_living_entity_tick() {
        assert_eq!(sleeping_head_pitch_deg(true, -43.0), 0.0);
        assert_eq!(sleeping_head_pitch_deg(true, 61.5), 0.0);
        assert_eq!(sleeping_head_pitch_deg(false, -17.25), -17.25);
    }

    #[test]
    fn first_person_sleeping_player_remains_rendered_like_vanilla() {
        assert!(!should_render_local_player(false, true, false, false));
        assert!(should_render_local_player(false, true, true, false));
        assert!(should_render_local_player(false, false, false, false));
        assert!(!should_render_local_player(true, false, true, false));
        assert!(!should_render_local_player(false, false, true, true));
    }

    #[test]
    fn hand_hides_asleep_with_f1_and_in_spectator() {
        assert!(hand_visible(false, false, 0));
        assert!(hand_visible(false, false, 1));
        assert!(!hand_visible(true, false, 0));
        assert!(!hand_visible(false, true, 0));
        assert!(!hand_visible(false, false, 3));
    }

    #[test]
    fn villager_sleeping_eye_height_uses_explicit_baby_dimensions() {
        assert_eq!(standing_eye_height(EntityKind::Villager, false), 1.62);
        assert_eq!(standing_eye_height(EntityKind::Villager, true), 0.63);
    }

    /// Eternal: what a dropped stack draws as is kept for one set of render
    /// assets only, its geometry filled in once final.
    #[test]
    fn dropped_stacks_are_kept_per_set_of_render_assets() {
        use eternal_bake::render_assets::BlockRenderAssets;
        use pomme_item::ItemStackData;
        use pomme_registry::builtin::ItemKind;

        use super::{DroppedDraw, with_item_model_cache};

        let first = BlockRenderAssets::default();
        let second = BlockRenderAssets::default();
        let stone = ItemStackData::new(ItemKind::Stone, 1);
        let draw = Some(DroppedDraw {
            model: "stone".into(),
            tints: std::sync::Arc::from([]),
            glint: false,
            geometry: None,
        });
        let kept = |assets: &BlockRenderAssets, stack: &ItemStackData| {
            with_item_model_cache(assets, |cache| cache.dropped("stone", Some(stack)))
        };
        with_item_model_cache(&first, |cache| {
            cache.remember_dropped("stone", Some(&stone), &draw);
            cache.remember_geometry("stone", Some(&stone), (glam::Mat4::IDENTITY, 0.25, 0.5));
        });
        let found = kept(&first, &stone).expect("kept").expect("draws");
        assert_eq!(&*found.model, "stone");
        assert_eq!(found.geometry.map(|(_, min_y, _)| min_y), Some(0.25));
        // Another count is another stack.
        assert!(kept(&first, &ItemStackData::new(ItemKind::Stone, 2)).is_none());
        // A reload's assets start empty, and the old ones aren't back.
        assert!(kept(&second, &stone).is_none());
        assert!(kept(&first, &stone).is_none());
        // A stack that draws nothing is remembered too, and without a stack
        // the item's name is the key.
        with_item_model_cache(&first, |cache| {
            cache.remember_dropped("barrier", None, &None);
            assert!(matches!(cache.dropped("barrier", None), Some(None)));
            assert!(cache.dropped("stone", None).is_none());
        });
    }

    #[test]
    fn the_dropped_stack_cache_starts_over_when_full() {
        use eternal_bake::render_assets::BlockRenderAssets;
        use pomme_item::ItemStackData;
        use pomme_registry::builtin::ItemKind;

        use super::{MAX_DROPPED_STACKS, with_item_model_cache};

        let assets = BlockRenderAssets::default();
        with_item_model_cache(&assets, |cache| {
            for count in 0..MAX_DROPPED_STACKS as i32 + 1 {
                let stack = ItemStackData::new(ItemKind::Stone, count + 1);
                cache.remember_dropped("stone", Some(&stack), &None);
            }
            assert_eq!(cache.stacks.len(), 1);
        });
    }

    #[test]
    fn transformed_bounds_follow_ground_display_transform() {
        let transform = glam::Mat4::from_translation(glam::Vec3::new(0.0, 3.0 / 16.0, 0.0))
            * glam::Mat4::from_scale(glam::Vec3::splat(0.5));
        let (min, max) =
            transform_item_bounds(glam::Vec3::splat(-0.5), glam::Vec3::splat(0.5), transform);

        assert!((min - glam::Vec3::new(-0.25, -0.0625, -0.25)).length() < 1.0e-6);
        assert!((max - glam::Vec3::new(0.25, 0.4375, 0.25)).length() < 1.0e-6);
    }
}

/// `BlockEntityRenderer.getViewDistance`'s default.
pub(super) const BLOCK_ENTITY_VIEW_DISTANCE: f64 = 64.0;

/// A dropped item, which no living entity holds.
pub(super) const DROPPED_ITEM: ItemContext = ItemContext::new(DisplayContext::Ground, None);

/// A stack's item name and data, for drawing it in a hand; `None` when empty.
/// Eternal: per item model, what [`dropped_item_geometry`] works out and the
/// shared name every copy's draw carries, and per dropped stack what it draws
/// as ([`DroppedDraw`]), kept while the render assets are the same ones (a
/// resource pack change replaces them) and custom item textures stay on or
/// off, so a field of dropped items doesn't redo the lookups and allocations
/// every frame.
#[derive(Default)]
pub(super) struct ItemModelCache {
    /// The render assets' id ([`BlockRenderAssets::id`]), which a reload
    /// changes, and whether custom item textures were on, which changes what
    /// a stack resolves to.
    ///
    /// [`BlockRenderAssets::id`]: eternal_bake::render_assets::BlockRenderAssets::id
    pub(super) key: (u64, bool),
    pub(super) geometry: HashMap<String, (glam::Mat4, f32, f32)>,
    pub(super) names: HashMap<String, std::sync::Arc<str>>,
    /// What each dropped stack draws as; `None` for nothing.
    stacks: foldhash::HashMap<pomme_item::ItemStackData, Option<DroppedDraw>>,
    /// The same for an item entity without its stack, by item name.
    unstacked: foldhash::HashMap<String, Option<DroppedDraw>>,
}

/// Eternal: past this many dropped stacks the cache starts over, so a server
/// sending endless unique stacks can't grow it without bound (as
/// `ItemDrawMemo`'s `MAX_STACKS`).
const MAX_DROPPED_STACKS: usize = 4096;

impl ItemModelCache {
    fn dropped(
        &self,
        name: &str,
        stack: Option<&pomme_item::ItemStackData>,
    ) -> Option<Option<DroppedDraw>> {
        match stack {
            Some(stack) => self.stacks.get(stack).cloned(),
            None => self.unstacked.get(name).cloned(),
        }
    }

    fn remember_dropped(
        &mut self,
        name: &str,
        stack: Option<&pomme_item::ItemStackData>,
        draw: &Option<DroppedDraw>,
    ) {
        if self.stacks.len() + self.unstacked.len() >= MAX_DROPPED_STACKS {
            self.stacks.clear();
            self.unstacked.clear();
        }
        match stack {
            Some(stack) => {
                self.stacks.insert(stack.clone(), draw.clone());
            }
            None => {
                self.unstacked.insert(name.to_owned(), draw.clone());
            }
        }
    }

    /// Fills in the geometry of a remembered stack once its mesh is built.
    fn remember_geometry(
        &mut self,
        name: &str,
        stack: Option<&pomme_item::ItemStackData>,
        geometry: (glam::Mat4, f32, f32),
    ) {
        let entry = match stack {
            Some(stack) => self.stacks.get_mut(stack),
            None => self.unstacked.get_mut(name),
        };
        if let Some(Some(draw)) = entry {
            draw.geometry = Some(geometry);
        }
    }
}

/// Eternal: what a dropped stack draws as: its mesh key, shared, with
/// [`emit_item_cluster`]'s tint palette and foil. All three read nothing but
/// the stack, the render assets and the custom item textures setting
/// (`ItemDrawMemo` rests on the same), so they're worked out once per stack
/// rather than once per item per frame.
#[derive(Clone)]
pub(super) struct DroppedDraw {
    pub(super) model: std::sync::Arc<str>,
    pub(super) tints: std::sync::Arc<[u32]>,
    pub(super) glint: bool,
    /// [`dropped_item_geometry`]'s answer, once it is final.
    geometry: Option<(glam::Mat4, f32, f32)>,
}

thread_local! {
    static ITEM_MODEL_CACHE: std::cell::RefCell<ItemModelCache> = Default::default();
}

/// Runs `f` on the cache for `assets`, emptied first if they were replaced
/// or custom item textures were switched.
pub(super) fn with_item_model_cache<T>(
    assets: &eternal_bake::render_assets::BlockRenderAssets,
    f: impl FnOnce(&mut ItemModelCache) -> T,
) -> T {
    let key = (assets.id(), eternal_bake::cit::enabled());
    ITEM_MODEL_CACHE.with_borrow_mut(|cache| {
        if cache.key != key {
            *cache = ItemModelCache {
                key,
                ..Default::default()
            };
        }
        f(cache)
    })
}

/// `item_name` as a shared string, made once per model.
pub(super) fn interned_item_name(
    assets: &eternal_bake::render_assets::BlockRenderAssets,
    item_name: &str,
) -> std::sync::Arc<str> {
    with_item_model_cache(assets, |cache| {
        if let Some(name) = cache.names.get(item_name) {
            return std::sync::Arc::clone(name);
        }
        let name: std::sync::Arc<str> = item_name.into();
        cache
            .names
            .insert(item_name.to_owned(), std::sync::Arc::clone(&name));
        name
    })
}

pub(crate) fn dropped_item_geometry(
    renderer: &Renderer,
    item_name: &str,
) -> (glam::Mat4, f32, f32) {
    item_geometry(renderer, item_name).0
}

/// [`dropped_item_geometry`], and whether it is final: worked out from a
/// built mesh, and so kept.
fn item_geometry(renderer: &Renderer, item_name: &str) -> ((glam::Mat4, f32, f32), bool) {
    // Eternal: worked out once per model; only a baked mesh's is final.
    let cached = with_item_model_cache(renderer.render_assets(), |cache| {
        cache.geometry.get(item_name).copied()
    });
    if let Some(geometry) = cached {
        return (geometry, true);
    }
    let geometry = item_geometry_uncached(renderer, item_name);
    let built = renderer.item_mesh_info(item_name).is_some();
    if built {
        with_item_model_cache(renderer.render_assets(), |cache| {
            cache.geometry.insert(item_name.to_owned(), geometry);
        });
    }
    (geometry, built)
}

pub(super) fn item_geometry_uncached(
    renderer: &Renderer,
    item_name: &str,
) -> (glam::Mat4, f32, f32) {
    let mesh = renderer.item_mesh_info(item_name);
    let is_block_model = mesh
        .map(|mesh| mesh.is_block_model)
        .unwrap_or_else(|| renderer.render_assets().has_item_model(item_name));
    let fallback_transform = if is_block_model {
        eternal_bake::model::default_block_ground_transform()
    } else {
        glam::Mat4::from_scale(glam::Vec3::splat(0.5))
    };
    let ground_transform = renderer
        .render_assets()
        .get_item_ground_transform(item_name)
        .unwrap_or(fallback_transform);
    let (bounds_min, bounds_max) = mesh
        .map(|mesh| (mesh.bounds_min, mesh.bounds_max))
        .unwrap_or_else(|| {
            if is_block_model {
                (glam::Vec3::splat(-0.5), glam::Vec3::splat(0.5))
            } else {
                (
                    glam::Vec3::new(-0.5, -0.5, -1.0 / 32.0),
                    glam::Vec3::new(0.5, 0.5, 1.0 / 32.0),
                )
            }
        });
    let (min, max) = transform_item_bounds(bounds_min, bounds_max, ground_transform);
    (ground_transform, min.y, max.z - min.z)
}

/// Emits the hovering, spinning, multi-copy cluster for one dropped item,
/// shared by resting items and the pickup fly-animation. `ground_transform`
/// is the model's resolved GROUND display transform; `min_y` and `z_size` are
/// the bounds after that transform, matching `ItemStackRenderState`.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_item_copies(
    infos: &mut Vec<eternal_render::renderer::pipelines::item_entity::ItemRenderInfo>,
    draw: &DroppedDraw,
    item_id: u32,
    damage: i32,
    count: i32,
    anchor_rel_pos: glam::Vec3,
    age_f: f32,
    bob_offset: f32,
    ground_transform: glam::Mat4,
    min_y: f32,
    z_size: f32,
    light: LightLevels,
    outline_color: Option<u32>,
) {
    let bob = (age_f / 10.0 + bob_offset).sin() * 0.1 + 0.1;
    let spin = age_f / 20.0 + bob_offset;
    // hover = bob + (-modelBoundingBox.minY) + 0.0625
    let hover_y = bob - min_y + 0.0625;
    let base = glam::Mat4::from_translation(anchor_rel_pos + glam::Vec3::new(0.0, hover_y, 0.0))
        * glam::Mat4::from_rotation_y(spin);
    emit_item_cluster(
        infos,
        ClusterItem {
            draw,
            id: item_id,
            damage,
            count,
        },
        base,
        ground_transform,
        z_size,
        light,
        outline_color,
    );
}

/// The stack a cluster draws.
pub(super) struct ClusterItem<'a> {
    /// Its model, tints and foil.
    pub(super) draw: &'a DroppedDraw,
    pub(super) id: u32,
    pub(super) damage: i32,
    pub(super) count: i32,
}

/// `ItemEntityRenderer.renderMultipleFromCount`: the copies of a stack under
/// `base`.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_item_cluster(
    infos: &mut Vec<eternal_render::renderer::pipelines::item_entity::ItemRenderInfo>,
    item: ClusterItem,
    base: glam::Mat4,
    ground_transform: glam::Mat4,
    z_size: f32,
    light: LightLevels,
    outline_color: Option<u32>,
) {
    use eternal_core::util::JavaRandom;
    use eternal_render::renderer::pipelines::item_entity::ItemRenderInfo;

    let copies = stack_render_count(item.count);
    let draw = item.draw;
    let mut push = |copy_offset: glam::Mat4| {
        infos.push(ItemRenderInfo {
            item_name: draw.model.clone(),
            outline_color,
            tints: draw.tints.clone(),
            model_matrix: base * copy_offset * ground_transform,
            light,
            overlay: NO_OVERLAY,
            glint: draw.glint,
        });
    };

    // ItemClusterRenderState.getSeedForItemStack: registry id + damage value.
    let mut rng = JavaRandom::new(item_stack_seed(item.id, item.damage));
    let mut jitter = |spread: f32| (rng.next_float() * 2.0 - 1.0) * spread;

    if z_size > 0.0625 {
        push(glam::Mat4::IDENTITY);
        for _ in 1..copies {
            let off = glam::Vec3::new(jitter(0.15), jitter(0.15), jitter(0.15));
            push(glam::Mat4::from_translation(off));
        }
    } else {
        let z_step = z_size * 1.5;
        let z_start = -(z_step * (copies - 1) as f32 / 2.0);
        push(glam::Mat4::from_translation(glam::Vec3::new(
            0.0, 0.0, z_start,
        )));
        for i in 1..copies {
            let z = z_start + z_step * i as f32;
            let off = glam::Vec3::new(jitter(0.15 * 0.5), jitter(0.15 * 0.5), z);
            push(glam::Mat4::from_translation(off));
        }
    }
}

/// Vanilla `PistonHeadRenderer.extractRenderState`: each moving block, meshed
/// as terrain at its offset from the moving piston's cell and lit from the
/// cell it left. A retracting piston also draws its base, extended, in place.
pub(super) fn moving_block_renders(
    game: &GameState,
    camera_pos: glam::DVec3,
    partial_tick: f32,
) -> Vec<eternal_terrain::chunk::moving_blocks::MovingBlockRender> {
    use eternal_game::world::piston;
    /// Vanilla `PistonHeadRenderer.getViewDistance`.
    const VIEW_DISTANCE: f64 = 68.0;
    let blocks = game.block_registry.block_state_table();
    let mut renders = Vec::new();
    for (pos, moving) in game.block_entity_anim.pistons.iter() {
        let state = moving.moved_state;
        let data = blocks.block_state_data(state);
        let center = glam::DVec3::new(pos.x as f64, pos.y as f64, pos.z as f64) + 0.5;
        if data.is_air() || center.distance_squared(camera_pos) >= VIEW_DISTANCE * VIEW_DISTANCE {
            continue;
        }
        let origin = [pos.x, pos.y, pos.z];
        let cell = piston::relative(*pos, moving.movement_direction().opposite(), 1);
        let cell = [cell.x, cell.y, cell.z];
        let mut mesh = |state, cell, base| {
            renders.push(eternal_terrain::chunk::moving_blocks::MovingBlockRender {
                origin,
                mesh: game.mesh_dispatcher.mesh_moving_block(
                    &game.chunk_store,
                    state,
                    cell,
                    cell,
                    base,
                ),
            });
        };
        let progress = moving.progress(partial_tick);
        let offset = moving.offset(partial_tick);
        if data.id() == "piston_head" && progress <= 4.0 {
            mesh(
                piston::with_short(blocks, state, progress <= 0.5),
                cell,
                offset,
            );
        } else if moving.source && !moving.extending {
            let Some(head) = piston::head_of(blocks, state, progress >= 0.5) else {
                continue;
            };
            mesh(head, cell, offset);
            let base = blocks
                .with_property(state, "extended", "true")
                .unwrap_or(state);
            mesh(base, origin, [0.0; 3]);
        } else {
            mesh(state, cell, offset);
        }
    }
    renders
}

/// Vanilla `extractShadow`'s casters: every rendered entity, and each resting
/// item entity once, at its own position rather than its bobbing copies'.
/// Items being picked up are gone in vanilla, so they cast none, and the
/// first-person player is only in the list for shader pack shadows.
pub(super) fn shadow_casters(
    entities: &[EntityRenderInfo],
    items: &eternal_game::entity::ItemEntityStore,
    camera_pos: glam::DVec3,
    partial_tick: f32,
) -> Vec<ShadowCaster> {
    let (item_radius, item_strength) = eternal_game::entity::shadow::ITEM;
    let entities = entities
        .iter()
        .filter(|e| e.pack_shadow != PackShadow::FirstPersonPlayer)
        .map(|e| e.shadow);
    // A full-strength shadow fades out 16 blocks from the camera.
    let items = items
        .visible_items(camera_pos, 16.0)
        .into_iter()
        .map(|item| ShadowCaster {
            position: *item.prev_position.lerp(item.position, partial_tick as f64),
            radius: item_radius,
            strength: item_strength,
            ..Default::default()
        });
    entities.chain(items).collect()
}

/// Vanilla `VaultRenderer`: a vault's display item, spinning in its cage.
pub(super) fn vault_item_render_infos(
    game: &GameState,
    world_light: &WorldLight,
    renderer: &mut Renderer,
    eye: glam::DVec3,
    anchor: glam::DVec3,
    partial_tick: f32,
) -> Vec<eternal_render::renderer::pipelines::item_entity::ItemRenderInfo> {
    use pomme_registry::Registry;
    /// `BlockEntityRenderer.getViewDistance`.
    const VIEW_DISTANCE: f64 = 64.0;
    let mut infos = Vec::new();
    for (pos, be) in game.chunk_store.block_entities.near_kinds(
        eye,
        VIEW_DISTANCE,
        eternal_game::world::block_entity::kind_bit(
            pomme_registry::builtin::BlockEntityKind::Vault,
        ),
    ) {
        let Some(vault) = &be.vault else { continue };
        let Some(stack) = &vault.item else { continue };
        if pos.center().distance_squared(eye) >= VIEW_DISTANCE * VIEW_DISTANCE {
            continue;
        }
        let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
        if game.block_registry.block_state_data(state).id() != "vault" {
            continue;
        }
        let name = eternal_game::player::inventory::item_resource_name(stack.kind);
        let Some((draw, (ground_transform, _, z_size))) =
            dropped_draw(renderer, &name, Some(stack))
        else {
            continue;
        };
        let damage = stack
            .component::<pomme_item::components::Damage>()
            .map_or(0, |component| component.amount);
        let origin = (pos.corner() - anchor).as_vec3();
        let base = glam::Mat4::from_translation(origin + glam::Vec3::new(0.5, 0.4, 0.5))
            * glam::Mat4::from_rotation_y(vault.spin(partial_tick).to_radians());
        emit_item_cluster(
            &mut infos,
            ClusterItem {
                draw: &draw,
                id: stack.kind.to_u32(),
                damage,
                count: stack.count,
            },
            base,
            ground_transform,
            z_size,
            block_lighter::light_coords(world_light, [pos.x, pos.y, pos.z]),
            None,
        );
    }
    infos
}

/// A dropped stack's draw, its mesh built, and its model's
/// [`dropped_item_geometry`]; none when it draws nothing. With no `stack`,
/// the item `name`'s default stack.
/// Eternal: resolved once per stack ([`DroppedDraw`]); the mesh is still
/// ensured every frame, which keeps it from being evicted (and rebuilds it if
/// it was).
pub(super) fn dropped_draw(
    renderer: &mut Renderer,
    name: &str,
    stack: Option<&pomme_item::ItemStackData>,
) -> Option<(DroppedDraw, (glam::Mat4, f32, f32))> {
    let assets = renderer.render_assets();
    let cached = with_item_model_cache(assets, |cache| cache.dropped(name, stack));
    let draw = match cached {
        Some(draw) => draw?,
        None => {
            let draw = resolve_dropped_draw(assets, name, stack);
            // Eternal: compasses and clocks animate on their own.
            let kind = stack.map(|stack| stack.kind).or_else(|| name.parse().ok());
            if kind
                .is_none_or(eternal_render::renderer::pipelines::item_entity::draw_memo::memoizable)
            {
                with_item_model_cache(assets, |cache| {
                    cache.remember_dropped(name, stack, &draw);
                });
            }
            draw?
        }
    };
    renderer.ensure_item_mesh(&draw.model);
    let geometry = match draw.geometry {
        Some(geometry) => geometry,
        None => {
            let (geometry, built) = item_geometry(renderer, &draw.model);
            if built {
                with_item_model_cache(renderer.render_assets(), |cache| {
                    cache.remember_geometry(name, stack, geometry);
                });
            }
            geometry
        }
    };
    Some((draw, geometry))
}

/// [`DroppedDraw`] worked out afresh.
fn resolve_dropped_draw(
    assets: &eternal_bake::render_assets::BlockRenderAssets,
    name: &str,
    stack: Option<&pomme_item::ItemStackData>,
) -> Option<DroppedDraw> {
    let model = assets.model_key(name, stack, &DROPPED_ITEM)?;
    // Dropped item entities are not LivingEntity owners in vanilla, so a
    // `team` tint source falls back to the JSON default here.
    let tints = assets.item_tint_palette(&model, stack, None).into();
    Some(DroppedDraw {
        // Eternal: one shared name per model, not one per stack.
        model: interned_item_name(assets, &model),
        tints,
        // Eternal: a foil stack's copies glint.
        glint: stack.is_some_and(eternal_render::renderer::pipelines::item_glint::has_foil),
        geometry: None,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_item_render_infos(
    entity_store: &eternal_game::entity::ItemEntityStore,
    world_light: &WorldLight,
    renderer: &mut Renderer,
    camera_pos: glam::DVec3,
    anchor: glam::DVec3,
    partial_tick: f32,
    outline: impl Fn(&eternal_game::entity::ItemEntity) -> Option<u32>,
) -> Vec<eternal_render::renderer::pipelines::item_entity::ItemRenderInfo> {
    // TODO: an item's fire flag, and its fire immunity.
    let light = |pos: Position| {
        let eye_height =
            eternal_game::entity::dimensions::EntityDimensions::eye_height(EntityKind::Item);
        let eye = pos + glam::dvec3(0.0, f64::from(eye_height), 0.0);
        entity_light(world_light, EntityKind::Item, eye, false, 0)
    };
    // Eternal: items out of view skip the model lookups (vanilla's
    // `EntityRenderer.shouldRender` frustum test), unless a shader pack's
    // shadow pass may still need them.
    let frustum = (!renderer.shader_pack_on()).then(|| renderer.frustum_planes());
    let eye = renderer.camera_render_position();
    let in_view = |at: glam::DVec3| {
        // The cluster's copies, bob and spin stay well within a block.
        const RADIUS: f32 = 1.0;
        let q = (at - eye).as_vec3() + glam::Vec3::Y * 0.25;
        frustum.is_none_or(|planes| {
            planes
                .iter()
                .all(|p| p[0] * q.x + p[1] * q.y + p[2] * q.z + p[3] >= -RADIUS)
        })
    };
    let mut infos = Vec::new();
    for item in entity_store.visible_items(camera_pos, 64.0) {
        let age_f = item.age as f32 + partial_tick;
        let lerped = item.prev_position.lerp(item.position, partial_tick as f64);
        if !in_view(*lerped) {
            continue;
        }
        let Some((draw, (ground_transform, min_y, z_size))) =
            dropped_draw(renderer, &item.item_name, item.stack.as_ref())
        else {
            continue;
        };
        emit_item_copies(
            &mut infos,
            &draw,
            item.item_id,
            item.damage,
            item.count,
            (*lerped - anchor).as_vec3(),
            age_f,
            item.bob_offset,
            ground_transform,
            min_y,
            z_size,
            light(lerped),
            outline(item),
        );
    }

    // Pickup fly-animation: the cluster at the lerped position, age frozen at
    // pickup.
    for pickup in entity_store.active_pickups(partial_tick) {
        let age_f = pickup.age as f32 + partial_tick;
        let Some((draw, (ground_transform, min_y, z_size))) =
            dropped_draw(renderer, &pickup.item_name, pickup.stack.as_ref())
        else {
            continue;
        };
        emit_item_copies(
            &mut infos,
            &draw,
            pickup.item_id,
            pickup.damage,
            pickup.count,
            (*pickup.position - anchor).as_vec3(),
            age_f,
            pickup.bob_offset,
            ground_transform,
            min_y,
            z_size,
            // TODO: vanilla's `ItemPickupParticle` keeps the item's light from
            // the pickup.
            light(pickup.position),
            // Vanilla's `ItemPickupParticle` clears its outline.
            None,
        );
    }

    infos
}
