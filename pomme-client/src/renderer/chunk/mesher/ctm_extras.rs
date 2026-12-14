//! Eternal: the quads drawn over a face besides its own: connected-texture
//! overlays (grass edges on dirt) and emissive sprites. Both share the base
//! quad's corners and UVs, and sit later in the cutout (or translucent)
//! index list than the base face, so they draw over it.

use super::{
    ChunkStoreSnapshot, Direction, LightLevels, MeshSink, PACKED_WHITE_SHIFTED, VertexLight,
    emit_face_into, tint_color,
};
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::renderer::chunk::ctm::BlockCtm;
use crate::renderer::chunk::ctm::overlay::OverlayTint;
use crate::world::block::model::BakedQuad;

impl MeshSink {
    /// The index list a quad over a face goes in: cutout, or translucent
    /// when asked or when its sprite has partial alpha.
    fn extra_layer(
        &mut self,
        region: AtlasRegion,
        translucent: bool,
    ) -> (&mut Vec<super::TerrainVertex>, &mut Vec<u32>) {
        let indices = if translucent || region.translucent {
            &mut self.translucent
        } else {
            &mut self.cutout
        };
        (&mut self.vertices, indices)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit(
    sink: &mut MeshSink,
    ctm: &BlockCtm<'_>,
    block_pos: [f32; 3],
    quad: &BakedQuad,
    direction: Option<Direction>,
    uvs: &[[f32; 2]; 4],
    lights: [VertexLight; 4],
    snapshot: &ChunkStoreSnapshot,
    state: pomme_block::BlockState,
    bpos: [i32; 3],
) {
    let [x, y, z] = bpos;
    ctm.overlays(
        quad.texture,
        &quad.positions,
        &quad.uvs,
        direction,
        quad.cullface,
        bpos,
        &|[x, y, z]| snapshot.get_block_state(x, y, z),
        &|[x, y, z]| snapshot.get_biome(x, y, z),
        &mut |overlay| {
            let tint = match overlay.tint {
                OverlayTint::None => PACKED_WHITE_SHIFTED,
                OverlayTint::Quad => tint_color(quad.tint, snapshot, state, x, y, z),
                OverlayTint::Of(tint) => tint_color(tint, snapshot, state, x, y, z),
            };
            let (vertices, indices) = sink.extra_layer(overlay.region, overlay.translucent);
            emit_face_into(
                vertices,
                indices,
                block_pos,
                &quad.positions,
                direction,
                uvs,
                lights,
                overlay.region,
                tint,
            );
        },
    );
    if let Some(region) = ctm.emissive(quad.texture) {
        let bright = [VertexLight::flat(1.0, LightLevels::FULL_BRIGHT); 4];
        let (vertices, indices) = sink.extra_layer(region, false);
        emit_face_into(
            vertices,
            indices,
            block_pos,
            &quad.positions,
            direction,
            uvs,
            bright,
            region,
            PACKED_WHITE_SHIFTED,
        );
    }
}
