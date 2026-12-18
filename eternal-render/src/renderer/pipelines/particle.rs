use std::ops::Range;

use eternal_terrain::chunk::atlas::TextureAtlas;
use glam::Vec3;

// Eternal: in `eternal_game::particle` (2026-12-15 crate split).
pub use crate::particle::{MAX_PARTICLE_QUADS, ParticleQuad};
use crate::renderer::camera::{Camera, CameraUniform};
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::{rhi, shader, util};

const MAX_VERTS: usize = MAX_PARTICLE_QUADS * 6;
/// Eternal: the quads each frame's vertex buffer starts with room for. Play
/// shows a few hundred particles at a time, so the buffers start at 168 KiB
/// and double as a frame needs more, up to [`MAX_PARTICLE_QUADS`], instead of
/// holding three 2.6 MiB buffers in (CPU-visible) video memory from the start.
const INITIAL_QUADS: usize = 1024;

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ParticleVertex {
    position: [f32; 3],
    uv: [f32; 2],
    color: u32,
    light: f32,
}

impl ParticleVertex {
    pub const BUFFER: rhi::VertexBufferLayout<'static> =
        rhi::vertex_buffer!(Self, [Float32x3, Float32x2, Unorm8x4, Float32]);
}

pub struct ParticlePipeline {
    pipeline: rhi::backend::RenderPipeline,
    translucent_pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    atlas_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    atlas_set: rhi::backend::BindGroup,
    atlas_sampler: rhi::backend::Sampler,
    camera_buffers: Vec<rhi::backend::Buffer>,
    /// The shared [`Lightmap`]'s group, set 2.
    lightmap_set: rhi::backend::BindGroup,
    vertex_buffers: Vec<rhi::backend::Buffer>,
    /// This frame's opaque and translucent vertex ranges.
    layers: [Range<u32>; 2],
    /// Eternal: the parallel path's vertices, kept between frames.
    scratch: Vec<ParticleVertex>,
}

impl ParticlePipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        atlas: &TextureAtlas,
        lightmap: &Lightmap,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let atlas_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, atlas_layout, lightmap.layout],
            None,
        );

        let pipeline = create_pipeline(device, targets, pipeline_layout, false);
        let translucent_pipeline = create_pipeline(device, targets, pipeline_layout, true);

        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            std::mem::size_of::<CameraUniform>() as u64,
            "particle_camera",
        );
        // Vanilla's particles atlas has no mip chain. Pomme stores particle
        // sprites in the combined atlas image, so clamp this consumer to LOD 0.
        let atlas_sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);

        let vertex_buffers = util::create_per_frame_host_buffers(
            device,
            (INITIAL_QUADS * 6 * std::mem::size_of::<ParticleVertex>()) as u64,
            rhi::BufferUsages::VERTEX,
            "particle_vertices",
        );

        let mut this = Self {
            pipeline,
            translucent_pipeline,
            pipeline_layout,
            camera_layout,
            atlas_layout,
            camera_sets,
            atlas_set: rhi::backend::BindGroup::default(),
            atlas_sampler,
            camera_buffers,
            lightmap_set: lightmap.group,
            vertex_buffers,
            layers: [0..0, 0..0],
            scratch: Vec::new(),
        };
        this.rebind_atlas(device, atlas);
        this
    }

    pub fn rebind_atlas(&mut self, device: &rhi::backend::Device, atlas: &TextureAtlas) {
        self.atlas_set.replace(
            device,
            self.atlas_layout,
            &util::texture_binding(atlas.texture.handle(), self.atlas_sampler),
        );
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        let bytes = bytemuck::bytes_of(uniform);
        self.camera_buffers[frame].write(bytes);
    }

    /// Builds this frame's billboards facing `camera`.
    pub fn prepare(
        &mut self,
        device: &rhi::backend::Device,
        frame: usize,
        camera: &Camera,
        quads: &[ParticleQuad],
    ) {
        self.layers = [0..0, 0..0];
        if quads.is_empty() {
            return;
        }

        let (right, up) = camera.billboard_axes();
        // Eternal: Async Particles builds big stores' vertices across threads.
        if quads.len() >= PARALLEL_FROM && eternal_game::particle::async_enabled() {
            self.prepare_parallel(device, frame, right, up, quads);
            return;
        }
        let mut verts: Vec<ParticleVertex> =
            Vec::with_capacity(quads.len().min(MAX_PARTICLE_QUADS) * 6);
        // Opaque quads first, then translucent, so each layer is one
        // contiguous draw range (vanilla renders the layers separately).
        let emit = |verts: &mut Vec<ParticleVertex>, translucent: bool| {
            for quad in quads.iter().filter(|q| q.translucent == translucent) {
                if verts.len() >= MAX_VERTS {
                    return;
                }
                let center = Vec3::from(quad.pos);
                let corner = |nx: f32, ny: f32, u: f32, v: f32| ParticleVertex {
                    position: (center + (right * nx + up * ny) * quad.size).into(),
                    uv: [u, v],
                    color: quad.color,
                    light: quad.light,
                };
                // Vanilla QuadParticleRenderState corner order and UV mapping.
                let corners = [
                    corner(1.0, -1.0, quad.u1, quad.v1),
                    corner(1.0, 1.0, quad.u1, quad.v0),
                    corner(-1.0, 1.0, quad.u0, quad.v0),
                    corner(-1.0, -1.0, quad.u0, quad.v1),
                ];
                for &i in &[0usize, 1, 2, 0, 2, 3] {
                    verts.push(corners[i]);
                }
            }
        };
        emit(&mut verts, false);
        let opaque_verts = verts.len();
        emit(&mut verts, true);

        self.reserve(device, frame, verts.len());
        let bytes = bytemuck::cast_slice::<ParticleVertex, u8>(&verts);
        self.vertex_buffers[frame].write(bytes);
        let opaque_verts = opaque_verts as u32;
        self.layers = [0..opaque_verts, opaque_verts..verts.len() as u32];
    }

    /// [`Self::prepare`] with each layer's vertices written in parallel
    /// slices of one buffer: the same vertices in the same order.
    fn prepare_parallel(
        &mut self,
        device: &rhi::backend::Device,
        frame: usize,
        right: Vec3,
        up: Vec3,
        quads: &[ParticleQuad],
    ) {
        use rayon::prelude::*;
        let opaque: Vec<&ParticleQuad> = quads.iter().filter(|q| !q.translucent).collect();
        let translucent: Vec<&ParticleQuad> = quads.iter().filter(|q| q.translucent).collect();
        let opaque = &opaque[..opaque.len().min(MAX_PARTICLE_QUADS)];
        let translucent = &translucent[..translucent.len().min(MAX_PARTICLE_QUADS - opaque.len())];
        let layer_split = opaque.len();
        let mut all = opaque.to_vec();
        all.extend_from_slice(translucent);
        self.reserve(device, frame, all.len() * 6);
        let verts = &mut self.scratch;
        verts.resize(all.len() * 6, bytemuck::Zeroable::zeroed());
        verts
            .par_chunks_mut(6 * 512)
            .zip(all.par_chunks(512))
            .for_each(|(out, quads)| {
                for (quad, out) in quads.iter().zip(out.as_chunks_mut::<6>().0) {
                    *out = quad_vertices(quad, right, up);
                }
            });
        self.vertex_buffers[frame].write(bytemuck::cast_slice::<ParticleVertex, u8>(verts));
        let opaque_verts = (layer_split * 6) as u32;
        self.layers = [0..opaque_verts, opaque_verts..verts.len() as u32];
    }

    /// Eternal: grows `frame`'s vertex buffer to hold `verts` vertices, by
    /// doubling. Only this frame slot draws from it and its fence was waited
    /// before [`Self::prepare`], so the old buffer goes at once.
    fn reserve(&mut self, device: &rhi::backend::Device, frame: usize, verts: usize) {
        let vertex = std::mem::size_of::<ParticleVertex>();
        if self.vertex_buffers[frame].size() >= (verts * vertex) as u64 {
            return;
        }
        let quads = verts
            .div_ceil(6)
            .next_power_of_two()
            .clamp(INITIAL_QUADS, MAX_PARTICLE_QUADS);
        let grown = rhi::backend::Buffer::new(
            device,
            "particle_vertices",
            (quads * 6 * vertex) as u64,
            rhi::BufferUsages::VERTEX,
            rhi::MemoryLocation::Host,
        );
        std::mem::replace(&mut self.vertex_buffers[frame], grown).destroy(device);
    }

    /// Draws [`Self::prepare`]'s billboards.
    pub fn draw(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        pass.set_vertex_buffer(0, self.vertex_buffers[frame].handle());
        for (pipeline, range) in [self.pipeline, self.translucent_pipeline]
            .into_iter()
            .zip(&self.layers)
        {
            if range.is_empty() {
                continue;
            }
            pass.set_pipeline(&pipeline);
            pass.set_bind_groups(
                0,
                &[self.camera_sets[frame], self.atlas_set, self.lightmap_set],
            );
            pass.draw(range.len() as u32, 1, range.start, 0);
        }
    }

    /// Whether [`Self::prepare`] built any billboards of the layer.
    pub fn has_layer(&self, translucent: bool) -> bool {
        !self.layers[usize::from(translucent)].is_empty()
    }

    /// Draws one layer through a shader pack's program, which the pass has
    /// bound at sets 0-2.
    pub fn draw_pack(
        &self,
        pass: &rhi::backend::RenderPassEncoder,
        frame: usize,
        translucent: bool,
    ) {
        let range = self.layers[usize::from(translucent)].clone();
        pass.set_vertex_buffer(0, self.vertex_buffers[frame].handle());
        pass.set_bind_group(3, self.atlas_set);
        pass.draw(range.len() as u32, 1, range.start, 0);
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.pipeline.destroy(device);
        self.translucent_pipeline.destroy(device);
        self.pipeline = create_pipeline(device, targets, self.pipeline_layout, false);
        self.translucent_pipeline = create_pipeline(device, targets, self.pipeline_layout, true);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.camera_buffers);
        util::destroy_buffers(device, &mut self.vertex_buffers);

        self.pipeline.destroy(device);
        self.translucent_pipeline.destroy(device);
        self.atlas_sampler.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.atlas_set.destroy(device);
        self.camera_layout.destroy(device);
        self.atlas_layout.destroy(device);
    }
}

/// Big enough for [`ParticlePipeline::prepare_parallel`] to pay off.
const PARALLEL_FROM: usize = 2048;

/// One billboard's two triangles, in vanilla `QuadParticleRenderState`'s
/// corner order and UV mapping.
fn quad_vertices(quad: &ParticleQuad, right: Vec3, up: Vec3) -> [ParticleVertex; 6] {
    let center = Vec3::from(quad.pos);
    let corner = |nx: f32, ny: f32, u: f32, v: f32| ParticleVertex {
        position: (center + (right * nx + up * ny) * quad.size).into(),
        uv: [u, v],
        color: quad.color,
        light: quad.light,
    };
    let corners = [
        corner(1.0, -1.0, quad.u1, quad.v1),
        corner(1.0, 1.0, quad.u1, quad.v0),
        corner(-1.0, 1.0, quad.u0, quad.v0),
        corner(-1.0, -1.0, quad.u0, quad.v1),
    ];
    [0usize, 1, 2, 0, 2, 3].map(|i| corners[i])
}

fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    translucent: bool,
) -> rhi::backend::RenderPipeline {
    // Billboards always face the camera, so culling is a no-op; vanilla's
    // back-face cull is skipped rather than fighting winding conventions.
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            // Vanilla PARTICLE_SNIPPET: depth test AND write for both layers.
            // OPAQUE_PARTICLE has no blending (alpha is handled by the
            // fragment discard); TRANSLUCENT_PARTICLE adds standard alpha
            // blending.
            depth: Some(rhi::DepthState {
                compare: rhi::CompareFunction::Less,
                ..rhi::DepthState::WRITE
            }),
            blend: translucent.then_some(rhi::BlendState::TRANSLUCENT),
            ..rhi::RenderPipelineDesc::new(
                "particle",
                shader::include_shader!("particle.vert"),
                shader::include_shader!("particle.frag"),
                &[ParticleVertex::BUFFER],
            )
        },
    )
}
