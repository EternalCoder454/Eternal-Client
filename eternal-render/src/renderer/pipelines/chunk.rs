use eternal_terrain::chunk::atlas::TextureAtlas;
use eternal_terrain::chunk::buffer::CHUNK_VERTEX_BUFFERS;

use crate::renderer::camera::CameraUniform;
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::{rhi, shader, util};

/// Set 1: the atlas, its sampler and the sprite-rectangle buffer the fragment
/// shaders resolve sprite UVs with.
const ATLAS_LAYOUT: &[rhi::BindGroupLayoutEntry] = &[
    // Eternal: the vertex shader maps sprite UVs into the atlas.
    rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::VERTEX_FRAGMENT),
    rhi::BindGroupLayoutEntry::sampler(rhi::ShaderStages::VERTEX_FRAGMENT),
    rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::VERTEX),
];

pub struct ChunkPipeline {
    /// Opaque terrain: no discard, early-Z. Drawn first (front-to-back).
    pub pipeline_solid: rhi::backend::RenderPipeline,
    /// Cutout terrain: alpha-test discard. Drawn after solid.
    pub pipeline_cutout: rhi::backend::RenderPipeline,
    /// Translucent terrain: alpha blending on, depth write off. Shares the
    /// terrain pipelines' layout and bind groups.
    pub translucent_pipeline: rhi::backend::RenderPipeline,
    pub pipeline_layout: rhi::backend::PipelineLayout,
    pub camera_layout: rhi::backend::BindGroupLayout,
    pub atlas_layout: rhi::backend::BindGroupLayout,
    pub camera_sets: Vec<rhi::backend::BindGroup>,
    pub atlas_set: rhi::backend::BindGroup,
    /// Set 2, which [`Lightmap`] owns.
    lightmap_set: rhi::backend::BindGroup,
    camera_buffers: Vec<rhi::backend::Buffer>,
    /// Eternal: set 3, a terrain quad buffer (an arena or a moving-block
    /// buffer) for the vertex shader to read.
    quads_layout: rhi::backend::BindGroupLayout,
    /// Each quad buffer's set by its id, and the frame it was last bound in.
    /// One unused for [`QUAD_SET_FRAMES`] frames is freed.
    /// Eternal: looked up for every terrain draw, so a fast hasher rather
    /// than SipHash.
    quad_sets:
        std::collections::HashMap<u64, (rhi::backend::BindGroup, u64), foldhash::fast::RandomState>,
    frame_counter: u64,
}

/// Frames a quad buffer's set outlives its last use: past every frame in
/// flight, so a buffer gone (its arena freed) has no set any frame reads.
const QUAD_SET_FRAMES: u64 = 16;

impl ChunkPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        atlas: &TextureAtlas,
        lightmap: &Lightmap,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(
            device,
            // Eternal: the fragment shaders read the fog colour.
            &[rhi::BindGroupLayoutEntry::uniform(
                rhi::ShaderStages::VERTEX_FRAGMENT,
            )],
        );
        let atlas_layout = rhi::backend::create_bind_group_layout(device, ATLAS_LAYOUT);
        let quads_layout = rhi::backend::create_bind_group_layout(
            device,
            &[rhi::BindGroupLayoutEntry::storage(
                rhi::ShaderStages::VERTEX,
            )],
        );
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, atlas_layout, lightmap.layout, quads_layout],
            None,
        );

        let [pipeline_solid, pipeline_cutout, translucent_pipeline] =
            create_pipelines(device, targets, pipeline_layout);

        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            size_of::<CameraUniform>() as u64,
            "camera_uniform",
        );

        let mut pipeline = Self {
            pipeline_solid,
            pipeline_cutout,
            translucent_pipeline,
            pipeline_layout,
            camera_layout,
            atlas_layout,
            camera_sets,
            atlas_set: rhi::backend::BindGroup::default(),
            lightmap_set: lightmap.group,
            camera_buffers,
            quads_layout,
            quad_sets: std::collections::HashMap::default(),
            frame_counter: 0,
        };
        pipeline.rebind_atlas(device, atlas);
        pipeline
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        let bytes = bytemuck::bytes_of(uniform);
        self.camera_buffers[frame].write(bytes);
    }

    /// Eternal: starts a frame's quad-set bookkeeping, freeing the sets no
    /// frame has bound for a while (their buffer gone) once no frame in
    /// flight can still use them. Call once a frame, after its fence.
    pub fn begin_frame(&mut self, device: &rhi::backend::Device) {
        self.frame_counter += 1;
        let now = self.frame_counter;
        let stale: Vec<u64> = self
            .quad_sets
            .iter()
            .filter(|(_, (_, last))| now - *last > QUAD_SET_FRAMES)
            .map(|(&id, _)| id)
            .collect();
        for id in stale {
            if let Some((group, _)) = self.quad_sets.remove(&id) {
                util::destroy_bind_groups(device, [group]);
            }
        }
    }

    /// Eternal: binds set 3 with the quad buffer `id`, for the terrain
    /// vertex shader to read its quads from.
    pub fn bind_quads(
        &mut self,
        device: &rhi::backend::Device,
        pass: &rhi::backend::RenderPassEncoder,
        id: u64,
        quads: &rhi::backend::Buffer,
    ) {
        let frame = self.frame_counter;
        let layout = self.quads_layout;
        let entry = self.quad_sets.entry(id).or_insert_with(|| {
            let group = device.create_bind_group(
                layout,
                &[(
                    0,
                    rhi::backend::BindingResource::storage(quads, quads.size()),
                )],
            );
            (group, frame)
        });
        entry.1 = frame;
        pass.set_bind_group(3, entry.0);
    }

    pub fn rebind_atlas(&mut self, device: &rhi::backend::Device, atlas: &TextureAtlas) {
        let [texture, sampler] = util::texture_binding(atlas.texture.handle(), atlas.sampler);
        self.atlas_set.replace(
            device,
            self.atlas_layout,
            &[
                texture,
                sampler,
                (
                    2,
                    rhi::backend::BindingResource::storage(
                        &atlas.sprite_rects,
                        atlas.sprite_rects_bytes(),
                    ),
                ),
            ],
        );
    }

    pub fn bind(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize, cutout: bool) {
        let pipeline = if cutout {
            self.pipeline_cutout
        } else {
            self.pipeline_solid
        };
        self.bind_with(pass, pipeline, frame);
    }

    /// Bind the translucent pipeline (same bind groups as `bind`).
    pub fn bind_translucent(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        self.bind_with(pass, self.translucent_pipeline, frame);
    }

    fn bind_with(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        pipeline: rhi::backend::RenderPipeline,
        frame: usize,
    ) {
        pass.set_pipeline(&pipeline);
        pass.set_bind_groups(
            0,
            &[self.camera_sets[frame], self.atlas_set, self.lightmap_set],
        );
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.camera_buffers);

        self.pipeline_solid.destroy(device);
        self.pipeline_cutout.destroy(device);
        self.translucent_pipeline.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        util::destroy_bind_groups(device, self.quad_sets.drain().map(|(_, (group, _))| group));
        self.atlas_set.destroy(device);
        self.camera_layout.destroy(device);
        self.atlas_layout.destroy(device);
        self.quads_layout.destroy(device);
    }
}

/// Builds the chunk pipelines: `solid` (chunk_solid.frag, no discard,
/// early-Z), `cutout` (chunk.frag, alpha-test discard) and `translucent`,
/// all over the packed vertices and the per-instance meta.
fn create_pipelines(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> [rhi::backend::RenderPipeline; 3] {
    let terrain = |label, fragment_shader| rhi::RenderPipelineDesc {
        cull_mode: rhi::CullMode::Back,
        depth: Some(rhi::DepthState::WRITE),
        ..rhi::RenderPipelineDesc::new(
            label,
            shader::include_shader!("chunk.vert"),
            fragment_shader,
            &CHUNK_VERTEX_BUFFERS,
        )
    };
    let translucent = rhi::RenderPipelineDesc {
        depth: Some(rhi::DepthState::READ_ONLY),
        blend: Some(rhi::BlendState::TRANSLUCENT),
        ..terrain(
            "translucent chunk",
            shader::include_shader!("translucent.frag"),
        )
    };
    [
        terrain("solid chunk", shader::include_shader!("chunk_solid.frag")),
        terrain("cutout chunk", shader::include_shader!("chunk.frag")),
        translucent,
    ]
    .map(|desc| rhi::backend::create_render_pipeline(device, targets, layout, &desc))
}
