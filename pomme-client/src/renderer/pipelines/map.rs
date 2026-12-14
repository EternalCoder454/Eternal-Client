//! Eternal: filled maps' pictures (vanilla `MapRenderer`, `MapTextureManager`
//! and the first-person map's background). Each map's 128x128 colours are a
//! texture of their own, made again when the server changes them. Framed
//! maps draw in the world pass; the held map in the hand pass, through the
//! hand's projection.

use std::collections::HashMap;

use glam::{Mat4, Vec3};

use crate::renderer::camera::CameraUniform;
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::{rhi, shader, util};
use crate::resources::{ResourceId, ResourceManager};
use crate::world::map::{DECORATION_TYPES, MAP_SIZE, MapDecoration, MapStore};

/// What a quad samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapTexture {
    /// A map's picture, by map id.
    Picture(i32),
    /// `textures/map/map_background.png`, behind a held map with no data.
    Background,
    /// `textures/map/map_background_checkerboard.png`, behind one with.
    Checkerboard,
    /// A `map_decoration_type` registry id's sprite.
    Decoration(u32),
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MapVertex {
    /// Anchor-relative in the world, hand space in the hand pass.
    pub position: [f32; 3],
    pub uv: [f32; 2],
    /// The light lane (`LightLevels::lane`).
    pub light: f32,
}

impl MapVertex {
    const BUFFER: rhi::VertexBufferLayout<'static> =
        rhi::vertex_buffer!(Self, [Float32x3, Float32x2, Float32]);
}

/// One quad, its corners in vanilla's order.
#[derive(Clone, Debug, PartialEq)]
pub struct MapQuad {
    pub texture: MapTexture,
    pub corners: [MapVertex; 4],
}

/// Eternal: a framed map's quad in map space, before a frame's pose.
struct LocalQuad {
    texture: MapTexture,
    positions: [Vec3; 4],
    uvs: [[f32; 2]; 4],
}

/// The hand pass's stand-in for the camera uniform: [`CameraUniform`]'s
/// layout, with the fog pushed out of reach.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct HandCamera {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    fog_color: [f32; 4],
    camera_block: [i32; 4],
    fog_env: [f32; 4],
    // Eternal: no dynamic lights in the hand pass.
    dynamic: crate::renderer::dynamic_lights::DynamicLights,
}

impl HandCamera {
    fn new(view_proj: Mat4) -> Self {
        const FAR: f32 = 1.0e9;
        Self {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos: [0.0, 0.0, 0.0, FAR],
            fog_color: [0.0, 0.0, 0.0, FAR],
            camera_block: [0; 4],
            fog_env: [FAR, FAR, 0.0, 0.0],
            dynamic: Default::default(),
        }
    }
}

struct Loaded {
    texture: rhi::backend::Texture,
    set: rhi::backend::BindGroup,
}

struct Picture {
    loaded: Loaded,
    version: u64,
}

/// A stretch of quads sharing a texture.
struct Run {
    set: rhi::backend::BindGroup,
    first: u32,
    count: u32,
}

pub struct MapPipeline {
    pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    tex_layout: rhi::backend::BindGroupLayout,
    world_sets: Vec<rhi::backend::BindGroup>,
    world_buffers: Vec<rhi::backend::Buffer>,
    hand_sets: Vec<rhi::backend::BindGroup>,
    hand_buffers: Vec<rhi::backend::Buffer>,
    lightmap_set: rhi::backend::BindGroup,
    sampler: rhi::backend::Sampler,
    pictures: HashMap<i32, Picture>,
    /// Each map's decorations, as last synced.
    decorations: HashMap<i32, Vec<MapDecoration>>,
    sprites: HashMap<MapTexture, Loaded>,
    /// Eternal: each map's framed-map quads in map space, made when its
    /// decorations or the sprites change, so a wall of framed maps only
    /// moves them under each frame's pose.
    framed: HashMap<i32, Vec<LocalQuad>>,
    vertices: super::item_entity::FrameArena<MapVertex>,
    world_runs: Vec<Run>,
    hand_runs: Vec<Run>,
    /// Eternal: last frame's vertex list, emptied, to fill again.
    vertex_scratch: Vec<MapVertex>,
    // Eternal: four vertices a quad, drawn through a repeating index pattern
    // (six of them used to be written and uploaded), one buffer a frame in
    // flight, each grown only while its own frame is not in flight.
    index_buffers: Vec<Option<rhi::backend::Buffer>>,
    index_quads: Vec<usize>,
}

impl MapPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
        lightmap: &Lightmap,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let tex_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, tex_layout, lightmap.layout],
            None,
        );
        let size = std::mem::size_of::<CameraUniform>() as u64;
        let (world_sets, world_buffers) =
            util::create_uniform_sets(device, camera_layout, size, "map_world_camera");
        let (hand_sets, hand_buffers) =
            util::create_uniform_sets(device, camera_layout, size, "map_hand_camera");
        let mut pipeline = Self {
            pipeline: create_pipeline(device, targets, pipeline_layout),
            pipeline_layout,
            camera_layout,
            tex_layout,
            world_sets,
            world_buffers,
            hand_sets,
            hand_buffers,
            lightmap_set: lightmap.group,
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST),
            pictures: HashMap::new(),
            decorations: HashMap::new(),
            framed: HashMap::new(),
            sprites: HashMap::new(),
            vertices: super::item_entity::FrameArena::new(
                device,
                rhi::BufferUsages::VERTEX,
                "map_vertices".into(),
            ),
            world_runs: Vec::new(),
            hand_runs: Vec::new(),
            vertex_scratch: Vec::new(),
            index_buffers: (0..crate::renderer::MAX_FRAMES_IN_FLIGHT)
                .map(|_| None)
                .collect(),
            index_quads: vec![0; crate::renderer::MAX_FRAMES_IN_FLIGHT],
        };
        pipeline.reload_textures(device, resources);
        pipeline
    }

    /// The backgrounds and the decorations' sprites, from the resource packs.
    pub fn reload_textures(
        &mut self,
        device: &rhi::backend::Device,
        resources: &dyn ResourceManager,
    ) {
        for (_, loaded) in self.sprites.drain() {
            loaded.set.destroy(device);
            loaded.texture.destroy(device);
        }
        let mut sources = vec![
            (
                MapTexture::Background,
                "textures/map/map_background.png".to_owned(),
            ),
            (
                MapTexture::Checkerboard,
                "textures/map/map_background_checkerboard.png".to_owned(),
            ),
        ];
        sources.extend(DECORATION_TYPES.iter().enumerate().map(|(id, (name, _))| {
            (
                MapTexture::Decoration(id as u32),
                format!("textures/map/decorations/{name}.png"),
            )
        }));
        for (key, path) in sources {
            let Ok(id) = ResourceId::from_parts("minecraft", &path) else {
                continue;
            };
            let texture = super::entity_renderer::load_entity_texture(device, resources, &[id], 16);
            let set =
                util::create_texture_group(device, self.tex_layout, texture.handle(), self.sampler);
            self.sprites.insert(key, Loaded { texture, set });
        }
        self.framed.clear();
        let ids: Vec<i32> = self.decorations.keys().copied().collect();
        for id in ids {
            self.remake_framed(id);
        }
    }

    /// Makes a texture for each map the store holds that's new or changed,
    /// and lets go of the ones it no longer holds.
    pub fn sync(
        &mut self,
        device: &rhi::backend::Device,
        maps: &MapStore,
        retired: &mut util::Retired,
    ) {
        let gone: Vec<i32> = self
            .pictures
            .keys()
            .copied()
            .filter(|id| maps.get(*id).is_none())
            .collect();
        for id in gone {
            if let Some(picture) = self.pictures.remove(&id) {
                retired.retire(picture.loaded.texture, picture.loaded.set);
            }
        }
        self.decorations.retain(|id, _| maps.get(*id).is_some());
        self.framed.retain(|id, _| maps.get(*id).is_some());
        // Every changed map's picture goes up in one submission: a wall of
        // maps a server animates changes dozens a second.
        let mut uploads = Vec::new();
        let mut staging = Vec::new();
        for (id, data) in maps.iter() {
            if self.decorations.get(&id) != Some(&data.decorations) {
                self.decorations.insert(id, data.decorations.clone());
                self.remake_framed(id);
            } else if !self.framed.contains_key(&id) {
                self.remake_framed(id);
            }
            if self
                .pictures
                .get(&id)
                .is_some_and(|p| p.version == data.version)
            {
                continue;
            }
            let size = MAP_SIZE as u32;
            let pixels = data.rgba();
            let texture =
                rhi::backend::Texture::new(device, &util::sampled_texture_desc("map", size, size));
            let buffer = rhi::backend::Buffer::with_data(
                device,
                "map_staging",
                &pixels,
                rhi::BufferUsages::COPY_SRC,
            );
            uploads.push(util::PendingImageUpload {
                staging_buffer: buffer.handle(),
                staging_size: pixels.len() as u64,
                image: texture.handle(),
                width: size,
                height: size,
                mip_levels: 1,
            });
            staging.push(buffer);
            let set =
                util::create_texture_group(device, self.tex_layout, texture.handle(), self.sampler);
            let fresh = Picture {
                loaded: Loaded { texture, set },
                version: data.version,
            };
            if let Some(old) = self.pictures.insert(id, fresh) {
                retired.retire(old.loaded.texture, old.loaded.set);
            }
        }
        util::upload_images_batched(device, &uploads);
        for buffer in staging {
            buffer.destroy(device);
        }
    }

    /// Whether `id`'s picture is loaded (vanilla: the level has its data).
    pub fn has_picture(&self, id: i32) -> bool {
        self.pictures.contains_key(&id)
    }

    /// `MapRenderer.submit` under `pose`, in map pixels: the picture, then
    /// its decorations (only those shown on a frame, `in_frame`).
    pub fn push_map(
        &self,
        quads: &mut Vec<MapQuad>,
        pose: Mat4,
        id: i32,
        in_frame: bool,
        light: LightLevels,
    ) {
        if let Some(quads_in_map) = self.framed.get(&id).filter(|_| in_frame) {
            let light = light.lane();
            quads.reserve(quads_in_map.len());
            for local in quads_in_map {
                let corner = |i: usize| MapVertex {
                    position: pose.transform_point3(local.positions[i]).into(),
                    uv: local.uvs[i],
                    light,
                };
                quads.push(MapQuad {
                    texture: local.texture,
                    corners: [corner(0), corner(1), corner(2), corner(3)],
                });
            }
            return;
        }
        let light = light.lane();
        let vertex = |m: &Mat4, x: f32, y: f32, z: f32, u: f32, v: f32| MapVertex {
            position: m.transform_point3(Vec3::new(x, y, z)).into(),
            uv: [u, v],
            light,
        };
        const Z: f32 = -0.01;
        quads.push(MapQuad {
            texture: MapTexture::Picture(id),
            corners: [
                vertex(&pose, 0.0, 128.0, Z, 0.0, 1.0),
                vertex(&pose, 128.0, 128.0, Z, 1.0, 1.0),
                vertex(&pose, 128.0, 0.0, Z, 1.0, 0.0),
                vertex(&pose, 0.0, 0.0, Z, 0.0, 0.0),
            ],
        });
        let Some(decorations) = self.decorations.get(&id) else {
            return;
        };
        let mut index = 0;
        for decoration in decorations {
            let shown_on_frame = DECORATION_TYPES
                .get(decoration.kind as usize)
                .is_some_and(|(_, on_frame)| *on_frame);
            if in_frame && !shown_on_frame {
                continue;
            }
            let texture = MapTexture::Decoration(decoration.kind);
            if self.sprites.contains_key(&texture) {
                let m =
                    pose * Mat4::from_translation(Vec3::new(
                        f32::from(decoration.x) / 2.0 + 64.0,
                        f32::from(decoration.y) / 2.0 + 64.0,
                        -0.02,
                    )) * Mat4::from_rotation_z(
                        (f32::from(decoration.rot) * 360.0 / 16.0).to_radians(),
                    ) * Mat4::from_scale(Vec3::new(4.0, 4.0, 3.0))
                        * Mat4::from_translation(Vec3::new(-0.125, 0.125, 0.0));
                let z = index as f32 * -0.001;
                quads.push(MapQuad {
                    texture,
                    corners: [
                        vertex(&m, -1.0, 1.0, z, 0.0, 0.0),
                        vertex(&m, 1.0, 1.0, z, 1.0, 0.0),
                        vertex(&m, 1.0, -1.0, z, 1.0, 1.0),
                        vertex(&m, -1.0, -1.0, z, 0.0, 1.0),
                    ],
                });
            }
            // TODO: the decoration's name under it (`MapRenderer.submit`'s
            // `submitText`).
            index += 1;
        }
    }

    /// Eternal: `id`'s framed-map quads in map space (what [`Self::push_map`]
    /// makes under any pose), kept until its decorations or the sprites
    /// change. The picture quad leads.
    fn remake_framed(&mut self, id: i32) {
        let mut local = Vec::new();
        let at = |m: &Mat4, x: f32, y: f32, z: f32| m.transform_point3(Vec3::new(x, y, z));
        const Z: f32 = -0.01;
        local.push(LocalQuad {
            texture: MapTexture::Picture(id),
            positions: [
                Vec3::new(0.0, 128.0, Z),
                Vec3::new(128.0, 128.0, Z),
                Vec3::new(128.0, 0.0, Z),
                Vec3::new(0.0, 0.0, Z),
            ],
            uvs: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        });
        let mut index = 0;
        for decoration in self.decorations.get(&id).into_iter().flatten() {
            let shown_on_frame = DECORATION_TYPES
                .get(decoration.kind as usize)
                .is_some_and(|(_, on_frame)| *on_frame);
            if !shown_on_frame {
                continue;
            }
            let texture = MapTexture::Decoration(decoration.kind);
            if self.sprites.contains_key(&texture) {
                let m = Mat4::from_translation(Vec3::new(
                    f32::from(decoration.x) / 2.0 + 64.0,
                    f32::from(decoration.y) / 2.0 + 64.0,
                    -0.02,
                )) * Mat4::from_rotation_z(
                    (f32::from(decoration.rot) * 360.0 / 16.0).to_radians(),
                ) * Mat4::from_scale(Vec3::new(4.0, 4.0, 3.0))
                    * Mat4::from_translation(Vec3::new(-0.125, 0.125, 0.0));
                let z = index as f32 * -0.001;
                local.push(LocalQuad {
                    texture,
                    positions: [
                        at(&m, -1.0, 1.0, z),
                        at(&m, 1.0, 1.0, z),
                        at(&m, 1.0, -1.0, z),
                        at(&m, -1.0, -1.0, z),
                    ],
                    uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                });
            }
            index += 1;
        }
        self.framed.insert(id, local);
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        self.world_buffers[frame].write(bytemuck::bytes_of(uniform));
    }

    /// Uploads the framed maps' quads and the held map's, the latter seen
    /// through `hand_view_proj`.
    pub fn prepare(
        &mut self,
        device: &rhi::backend::Device,
        frame: usize,
        world: &[MapQuad],
        hand: &[MapQuad],
        hand_view_proj: Mat4,
    ) {
        self.hand_buffers[frame].write(bytemuck::bytes_of(&HandCamera::new(hand_view_proj)));
        let mut vertices = std::mem::take(&mut self.vertex_scratch);
        vertices.clear();
        vertices.reserve((world.len() + hand.len()) * 4);
        let world_runs = self.runs(world, &mut vertices);
        let hand_runs = self.runs(hand, &mut vertices);
        self.world_runs = world_runs;
        self.hand_runs = hand_runs;
        self.ensure_indices(device, frame, vertices.len() / 4);
        self.vertices.begin_frame(device, frame, vertices.len());
        if !vertices.is_empty() {
            self.vertices.push(frame, &vertices);
        }
        self.vertex_scratch = vertices;
    }

    /// `quads`' vertices onto `vertices`, in runs by texture. Quads keep
    /// their order: the background goes under the picture, the picture
    /// under its decorations.
    fn runs(&self, quads: &[MapQuad], vertices: &mut Vec<MapVertex>) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        // Eternal: a wall of maps repeats one texture for many quads.
        let mut last: Option<(MapTexture, Option<rhi::backend::BindGroup>)> = None;
        for quad in quads {
            let set = match last {
                Some((texture, set)) if texture == quad.texture => set,
                _ => {
                    let set = match quad.texture {
                        MapTexture::Picture(id) => self.pictures.get(&id).map(|p| p.loaded.set),
                        texture => self.sprites.get(&texture).map(|loaded| loaded.set),
                    };
                    last = Some((quad.texture, set));
                    set
                }
            };
            let Some(set) = set else {
                continue;
            };
            let first = vertices.len() as u32;
            vertices.extend_from_slice(&quad.corners);
            match runs.last_mut() {
                Some(run) if run.set == set && run.first + run.count == first => run.count += 4,
                _ => runs.push(Run {
                    set,
                    first,
                    count: 4,
                }),
            }
        }
        runs
    }

    /// Eternal: `frame`'s index buffer holds the pattern for `quads` quads.
    fn ensure_indices(&mut self, device: &rhi::backend::Device, frame: usize, quads: usize) {
        if quads <= self.index_quads[frame] {
            return;
        }
        let capacity = quads.next_power_of_two().max(256);
        if let Some(old) = self.index_buffers[frame].take() {
            old.destroy(device);
        }
        let indices: Vec<u32> = (0..capacity as u32)
            .flat_map(|quad| [0, 1, 2, 0, 2, 3].map(|corner| quad * 4 + corner))
            .collect();
        self.index_buffers[frame] = Some(rhi::backend::Buffer::with_data(
            device,
            "map_indices",
            bytemuck::cast_slice(&indices),
            rhi::BufferUsages::INDEX,
        ));
        self.index_quads[frame] = capacity;
    }

    pub fn draw_world(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        self.draw(pass, frame, &self.world_runs, self.world_sets[frame]);
    }

    pub fn draw_hand(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        self.draw(pass, frame, &self.hand_runs, self.hand_sets[frame]);
    }

    fn draw(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        runs: &[Run],
        camera: rhi::backend::BindGroup,
    ) {
        if runs.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, camera);
        pass.set_bind_group(2, self.lightmap_set);
        pass.set_vertex_buffer(0, self.vertices.buffer(frame).handle());
        if let Some(indices) = &self.index_buffers[frame] {
            pass.set_index_buffer(indices.handle());
        }
        for run in runs {
            pass.set_bind_group(1, run.set);
            // Runs are whole quads: 4 vertices, 6 indices each.
            pass.draw_indexed(run.count / 4 * 6, 1, run.first / 4 * 6, 0, 0);
        }
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        std::mem::replace(
            &mut self.pipeline,
            create_pipeline(device, targets, self.pipeline_layout),
        )
        .destroy(device);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        for loaded in self
            .sprites
            .drain()
            .map(|(_, loaded)| loaded)
            .chain(self.pictures.drain().map(|(_, picture)| picture.loaded))
        {
            loaded.set.destroy(device);
            loaded.texture.destroy(device);
        }
        util::destroy_buffers(device, &mut self.world_buffers);
        util::destroy_buffers(device, &mut self.hand_buffers);
        util::destroy_bind_groups(device, self.world_sets.drain(..));
        util::destroy_bind_groups(device, self.hand_sets.drain(..));
        self.vertices.destroy(device);
        for buffer in self.index_buffers.iter_mut().filter_map(Option::take) {
            buffer.destroy(device);
        }
        self.sampler.destroy(device);
        std::mem::take(&mut self.pipeline).destroy(device);
        self.pipeline_layout.destroy(device);
        self.camera_layout.destroy(device);
        self.tex_layout.destroy(device);
    }
}

/// `RenderTypes.text`: both sides, depth tested and written.
fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            depth: Some(rhi::DepthState::WRITE),
            blend: Some(rhi::BlendState::TRANSLUCENT),
            cull_mode: rhi::CullMode::None,
            ..rhi::RenderPipelineDesc::new(
                "map",
                shader::include_shader!("map.vert"),
                shader::include_shader!("map.frag"),
                &[MapVertex::BUFFER],
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hand_camera_matches_the_world_cameras_layout() {
        assert_eq!(
            std::mem::size_of::<HandCamera>(),
            std::mem::size_of::<CameraUniform>()
        );
    }
}
