//! Eternal: the block entities the block-entity pipeline draws, built once
//! per chunk column and kept, as the Enhanced Block Entities mod does for
//! its baked ones (our own code).
//!
//! Every frame used to look each block entity within 64 blocks up again: its
//! block state, kind, variant, facing, light, a double chest's other half, a
//! banner's layers and a pot's sides, with fresh strings for each layer and
//! side. Now a column's list is built the first time it shows and again only
//! when one of its block entities (or the block one stands in) changes,
//! appears or goes ([`BlockEntities::stamp`]), when its light changes (the
//! light engine publishes a new `Arc` for the column), or when the pipeline's
//! resources reload ([`pipeline::epoch`]). A frame then checks each section
//! once and fills in only what moves: a chest or shulker box's lid while it
//! opens or closes, a banner's sway and a pot's wobble.
//!
//! [`BlockEntities::stamp`]: eternal_game::world::block_entity::BlockEntities::stamp

use std::sync::{Arc, Weak};

use eternal_game::net::registry_holder::RegistryHolder;
use eternal_game::world::block::block_registry::BlockRegistry;
use eternal_game::world::block_entity::{
    self as be, BannerBlock, PotWobble, SignBlock, StoredBlockEntity,
};
use eternal_game::world::block_entity_anim::BlockEntityAnimStore;
use eternal_game::world::chunk::{ChunkLightData, ChunkStore, WorldLight};
use eternal_render::renderer::pipelines::block_entity::{
    self as pipeline, BANNER_PATTERN_BASE, BannerRender, BlockEntityRenderInfo, Pose, PotRender,
};
use eternal_render::renderer::pipelines::entity_renderer::dye_color_tint;
use eternal_terrain::chunk::block_lighter;
use eternal_world::position::{BlockPos, ChunkPos};
use glam::DVec3;
use pomme_registry::builtin::BlockEntityKind;

use crate::world::block_entity_render_more::{self, More, Prepared};

/// Vanilla `BlockEntityRenderer.getViewDistance`'s default.
pub const VIEW_DISTANCE: f64 = 64.0;

/// Frames a column may go unseen before its list is dropped.
const EVICT_FRAMES: u32 = 600;

/// What a frame's list is built from.
pub struct FrameInput<'a> {
    pub chunks: &'a ChunkStore,
    pub blocks: &'a BlockRegistry,
    pub registries: &'a RegistryHolder,
    pub anim: &'a BlockEntityAnimStore,
    pub light: &'a WorldLight<'a>,
    /// The camera.
    pub eye: DVec3,
    pub game_time: i64,
    pub partial_tick: f32,
    /// The camera's culling frustum, eye-relative.
    pub frustum: [[f32; 4]; 6],
    /// Whether a shader pack's shadow pass draws them too, which takes the
    /// ones the camera doesn't see.
    pub shadow_pass: bool,
    /// Banners hold still, at the start of their sway, so shots of them
    /// repeat (the harness's deterministic mode).
    pub still_banners: bool,
    /// Eternal: `CameraRenderState.orientation`, which a conduit's eye faces.
    pub camera_orientation: glam::Mat3,
}

/// One block entity as built, with what a frame needs to move it.
struct CachedItem {
    /// As drawn at rest: lid shut, unwobbled.
    info: BlockEntityRenderInfo,
    /// A container whose lid can move.
    container: bool,
    /// A double chest's other half, whose lid moves with this one's.
    partner: Option<BlockPos>,
    /// A pot's last wobble.
    wobble: Option<PotWobble>,
    /// Eternal: what moves a skull, bell, book or conduit
    /// (`block_entity_render_more`).
    more: Option<More>,
}

impl CachedItem {
    fn build(
        pos: BlockPos,
        entity: &StoredBlockEntity,
        input: &FrameInput<'_>,
        light_columns: &mut Vec<(i32, i32)>,
    ) -> Option<Self> {
        let state = input.chunks.get_block_state(pos.x, pos.y, pos.z);
        let data = input.blocks.block_state_data(state);
        let id = data.id();
        // A predicted break leaves a stale entry until the server confirms;
        // don't draw entries whose block is gone.
        if !be::is_block_entity_block(id) {
            return None;
        }
        let has_block_model = input.blocks.render_view().has_block_model(state);
        if !be::drawn_by_pipeline(entity.kind, has_block_model) {
            return None;
        }
        let props = data.properties();
        // Eternal: the kinds drawn since `block_entity_render_more`.
        let drawn = match block_entity_render_more::prepare(entity, id, props) {
            Prepared::Nothing => return None,
            Prepared::Draw(draw) => Some(draw),
            Prepared::Other => None,
        };
        let light_at = |p: &BlockPos| block_lighter::light_coords(input.light, [p.x, p.y, p.z]);
        let mut light = light_at(&pos);
        // A double chest's lids follow the max openness of both halves
        // (vanilla opennessCombiner), and its light the max of both
        // (`BrightnessCombiner`); the open block event only arrives at the
        // interacted half's position.
        let mut partner = None;
        if matches!(
            entity.kind,
            BlockEntityKind::Chest | BlockEntityKind::TrappedChest
        ) && let Some((dx, dz)) = pipeline::chest_partner_offset(
            props.get("facing").unwrap_or("north"),
            props.get("type").unwrap_or("single"),
        ) {
            let other = BlockPos::new(pos.x + dx, pos.y, pos.z + dz);
            light = light.max(light_at(&other));
            let column = (other.x >> 4, other.z >> 4);
            if !light_columns.contains(&column) {
                light_columns.push(column);
            }
            partner = Some(other);
        }
        let banner = BannerBlock::of(id, props);
        let is_pot = entity.kind == BlockEntityKind::DecoratedPot;
        let placement = SignBlock::of(id, props)
            .map(|sign| (sign.model_index(), sign.body_transformation()))
            .or_else(|| banner.map(|banner| (banner.model_index(), banner.transformation())))
            .or_else(|| {
                is_pot
                    .then(|| be::decorated_pot_transformation(props, None))
                    .flatten()
                    .map(|transformation| (0, transformation))
            });
        let banner = banner.map(|banner| {
            let layer = |asset_id: String, color| (asset_id, dye_color_tint(color));
            BannerRender {
                phase: 0.0,
                layers: std::iter::once(layer(BANNER_PATTERN_BASE.into(), banner.color))
                    .chain(
                        entity
                            .banner_layers(input.registries)
                            .iter()
                            .map(|pattern| layer(pattern.asset_id.clone(), pattern.color)),
                    )
                    .collect(),
            }
        });
        let pot = is_pot.then(|| {
            let [back, left, right, front] = entity.pot_patterns(input.registries).clone();
            PotRender {
                sides: Arc::new([front, back, left, right]),
            }
        });
        let draw_tint = drawn.as_ref().map_or([1.0; 4], |draw| draw.tint);
        let (more, placement, variant, skin, pose) = match drawn {
            Some(draw) => (
                draw.more,
                draw.placement,
                draw.variant,
                draw.skin,
                draw.pose,
            ),
            None => (
                None,
                placement,
                pipeline::variant_for_block(entity.kind, id, props),
                None,
                Pose::Rest,
            ),
        };
        Some(Self {
            info: BlockEntityRenderInfo {
                pos,
                kind: entity.kind,
                yaw: pipeline::yaw_for_block(entity.kind, props),
                variant,
                lid_open: 0.0,
                light,
                placement,
                banner,
                pot,
                skin,
                pose,
                uv_v: 0.0,
                tint: draw_tint,
            },
            more,
            container: matches!(
                entity.kind,
                BlockEntityKind::Chest
                    | BlockEntityKind::TrappedChest
                    | BlockEntityKind::EnderChest
                    | BlockEntityKind::ShulkerBox
            ),
            partner,
            wobble: entity.pot_wobble.filter(|_| is_pot),
        })
    }

    /// Eternal: this frame's infos, which for a conduit are its parts.
    fn push_frame(&self, input: &FrameInput<'_>, out: &mut Vec<BlockEntityRenderInfo>) {
        match self.more {
            Some(more) => more.push_frame(&self.info, input, out),
            None => out.push(self.frame_info(input)),
        }
    }

    /// This frame's render info: the one built, with its lid, sway and wobble
    /// where they move.
    fn frame_info(&self, input: &FrameInput<'_>) -> BlockEntityRenderInfo {
        let mut info = self.info.clone();
        if self.container && !input.anim.containers_idle() {
            let openness = |p: &BlockPos| {
                input
                    .anim
                    .container(p)
                    .map_or(0.0, |anim| anim.openness(input.partial_tick))
            };
            info.lid_open = openness(&info.pos);
            if let Some(partner) = &self.partner {
                info.lid_open = info.lid_open.max(openness(partner));
            }
        }
        if let Some(banner) = &mut info.banner {
            banner.phase = if input.still_banners {
                be::banner_phase(info.pos, 0, 0.0)
            } else {
                be::banner_phase(info.pos, input.game_time, input.partial_tick)
            };
        }
        if let Some(angle) = self
            .wobble
            .and_then(|wobble| wobble.angle(input.game_time, input.partial_tick))
            && let Some((_, placement)) = &mut info.placement
        {
            *placement = be::wobbled_pot_transformation(*placement, angle);
        }
        info
    }
}

/// The light a column's list was built with: by column, the `Arc` the light
/// engine had published (held weakly, so its address can't be reused while
/// it's compared against).
type LightStamp = Vec<((i32, i32), Option<Weak<ChunkLightData>>)>;

fn light_stamp(chunks: &ChunkStore, columns: &[(i32, i32)]) -> LightStamp {
    columns
        .iter()
        .map(|&column| (column, chunks.light_data.get(&column).map(Arc::downgrade)))
        .collect()
}

fn light_current(chunks: &ChunkStore, stamp: &LightStamp) -> bool {
    stamp.iter().all(
        |(column, built)| match (chunks.light_data.get(column), built) {
            (Some(now), Some(built)) => std::ptr::eq(Arc::as_ptr(now), Weak::as_ptr(built)),
            (None, None) => true,
            _ => false,
        },
    )
}

/// A column's block entities as built.
struct CachedColumn {
    stamp: u64,
    epoch: u64,
    light: LightStamp,
    /// Sorted by section.
    items: Vec<CachedItem>,
    /// Each section's run in `items`: its section y (block y >> 4) and range.
    sections: Vec<(i32, std::ops::Range<usize>)>,
    seen_frame: u32,
}

impl CachedColumn {
    fn build<'a>(
        column: ChunkPos,
        entities: impl Iterator<Item = (&'a BlockPos, &'a StoredBlockEntity)>,
        input: &FrameInput<'_>,
        stamp: u64,
        epoch: u64,
    ) -> Self {
        let mut light_columns = vec![(column.x, column.z)];
        let mut items: Vec<CachedItem> = entities
            .filter_map(|(&pos, entity)| CachedItem::build(pos, entity, input, &mut light_columns))
            .collect();
        // Within a section, the order the column's map gave, as before.
        items.sort_by_key(|item| item.info.pos.y >> 4);
        let mut sections: Vec<(i32, std::ops::Range<usize>)> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let y = item.info.pos.y >> 4;
            match sections.last_mut() {
                Some((last, range)) if *last == y => range.end = i + 1,
                _ => sections.push((y, i..i + 1)),
            }
        }
        Self {
            stamp,
            epoch,
            light: light_stamp(input.chunks, &light_columns),
            items,
            sections,
            seen_frame: 0,
        }
    }
}

/// The kept lists, and this frame's.
#[derive(Default)]
pub struct BlockEntityRenderCache {
    /// Eternal: quick-hashed; each column near the camera looks itself up
    /// here every frame.
    columns: eternal_world::light::fast_hash::Map<ChunkPos, CachedColumn>,
    frame: u32,
    /// This frame's: those the camera sees, then the rest in range for a
    /// shader pack's shadow pass.
    renders: Vec<BlockEntityRenderInfo>,
    camera_len: usize,
    shadow_only: Vec<BlockEntityRenderInfo>,
}

impl BlockEntityRenderCache {
    /// This frame's list: those within [`VIEW_DISTANCE`] of the camera in
    /// compiled sections, the ones in sections `section_shown` says the
    /// camera sees (and in its frustum) first. `section_shown` takes a
    /// column and section index and says `None` for an uncompiled section,
    /// else whether the camera sees it.
    pub fn update(
        &mut self,
        input: &FrameInput<'_>,
        section_shown: impl Fn(ChunkPos, i32) -> Option<bool>,
    ) {
        self.frame = self.frame.wrapping_add(1);
        self.renders.clear();
        self.shadow_only.clear();
        let epoch = pipeline::epoch();
        let min_section_y = input.chunks.min_y() >> 4;
        let store = &input.chunks.block_entities;
        for (column, entities) in store.columns_near(input.eye, VIEW_DISTANCE) {
            let stamp = store.stamp(column);
            // Unbatched, they are built each frame, as before.
            let current = pipeline::batching()
                && self.columns.get(&column).is_some_and(|cached| {
                    cached.stamp == stamp
                        && cached.epoch == epoch
                        && light_current(input.chunks, &cached.light)
                });
            if !current {
                let built = CachedColumn::build(column, entities.iter(), input, stamp, epoch);
                self.columns.insert(column, built);
            }
            let cached = self.columns.get_mut(&column).expect("built above");
            cached.seen_frame = self.frame;
            for (section_y, range) in &cached.sections {
                let Some(camera) = section_shown(column, section_y - min_section_y) else {
                    continue;
                };
                let camera =
                    camera && section_in_frustum(column, *section_y, input.eye, &input.frustum);
                if !camera && !input.shadow_pass {
                    continue;
                }
                let out = if camera {
                    &mut self.renders
                } else {
                    &mut self.shadow_only
                };
                for item in &cached.items[range.clone()] {
                    if item.info.pos.center().distance_squared(input.eye)
                        >= VIEW_DISTANCE * VIEW_DISTANCE
                    {
                        continue;
                    }
                    item.push_frame(input, out);
                }
            }
        }
        self.camera_len = self.renders.len();
        self.renders.append(&mut self.shadow_only);
        if self.frame.is_multiple_of(EVICT_FRAMES) {
            let frame = self.frame;
            self.columns
                .retain(|_, cached| frame.wrapping_sub(cached.seen_frame) < EVICT_FRAMES);
        }
    }

    /// Draws nothing this frame (benchmarks).
    pub fn clear(&mut self) {
        self.renders.clear();
        self.camera_len = 0;
    }

    pub fn renders(&self) -> &[BlockEntityRenderInfo] {
        &self.renders
    }

    pub fn camera_len(&self) -> usize {
        self.camera_len
    }
}

/// Whether a section's block entities may show in the camera's frustum
/// (eye-relative planes): the section grown by a block, for banners reaching
/// past theirs.
fn section_in_frustum(
    column: ChunkPos,
    section_y: i32,
    eye: DVec3,
    frustum: &[[f32; 4]; 6],
) -> bool {
    let min = DVec3::new(
        f64::from(column.x * 16 - 1),
        f64::from(section_y * 16 - 1),
        f64::from(column.z * 16 - 1),
    ) - eye;
    let max = min + DVec3::splat(18.0);
    eternal_terrain::chunk::occlusion_graph::aabb_in_frustum(
        &min.as_vec3().to_array(),
        &max.as_vec3().to_array(),
        frustum,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_stamp_follows_the_published_arc() {
        let mut chunks = ChunkStore::new(2);
        let columns = [(0, 0), (1, 0)];
        let stamp = light_stamp(&chunks, &columns);
        assert!(light_current(&chunks, &stamp), "no light either time");
        let data = Arc::new(ChunkLightData {
            sky_sections: Vec::new(),
            block_sections: Vec::new(),
            min_y: -64,
            has_sky: true,
            sky_top_section: None,
        });
        chunks.light_data.insert((1, 0), data.clone());
        assert!(!light_current(&chunks, &stamp), "light arrived");
        let stamp = light_stamp(&chunks, &columns);
        assert!(light_current(&chunks, &stamp));
        // The engine publishes a new `Arc` when the column's light changes.
        chunks
            .light_data
            .insert((1, 0), Arc::new(ChunkLightData::clone(&data)));
        drop(data);
        assert!(!light_current(&chunks, &stamp), "light changed");
    }

    #[test]
    fn frustum_test_takes_sections_in_front() {
        // A frustum that keeps only x >= 0, eye-relative.
        let mut frustum = [[0.0, 0.0, 0.0, 1.0]; 6];
        frustum[0] = [1.0, 0.0, 0.0, 0.0];
        let eye = DVec3::new(0.5, 70.0, 0.5);
        assert!(section_in_frustum(ChunkPos::new(1, 0), 4, eye, &frustum));
        assert!(
            section_in_frustum(ChunkPos::new(0, 0), -2, eye, &frustum),
            "the eye's own column"
        );
        assert!(
            section_in_frustum(ChunkPos::new(-1, 0), 4, eye, &frustum),
            "a block over the edge"
        );
        assert!(!section_in_frustum(ChunkPos::new(-2, 0), 4, eye, &frustum));
    }
}
