//! Eternal: the native shader's sun and moon shadow map. A depth-only,
//! orthographic view from the light over the terrain around the eye, snapped
//! to whole shadow texels in light space so the shadows hold still while the
//! camera moves. Solid and cutout terrain (and moving blocks) cast; the
//! cull is the shader pack path's face-group shadow cull
//! (`ChunkBufferStore::dispatch_shadow_cull`), so only sections inside the
//! light's box draw, and only the faces that don't turn from the light.
//! GPL-3.0-or-later.

use glam::{DVec3, Mat4, Vec3, Vec4};
use rhi::{TextureTransition, TextureUse};

use crate::renderer::camera::{Camera, CameraUniform};
use crate::renderer::chunk::atlas::TextureAtlas;
use crate::renderer::chunk::buffer::{ChunkBufferStore, Layer, PACK_CHUNK_VERTEX_BUFFERS, View};
use crate::renderer::chunk::moving_blocks::MovingBlockBuffers;
use crate::renderer::{rhi, shader, util};

/// How far the box reaches towards the light (tall terrain and trees above
/// the eye cast down on it) and away from it, past the eye's own distance.
const DEPTH_TOWARD: f32 = 256.0;
const DEPTH_AWAY_EXTRA: f32 = 64.0;

/// What a frame's shadow pass made, for the passes that sample it.
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub struct ShadowFrame {
    /// The `Depth32Float` map, in `DepthRead` layout between frames.
    pub view: rhi::backend::TextureHandle,
    /// Linear filtering with a `LessEqual` comparison, for `samplerShadow`.
    pub sampler: rhi::backend::Sampler,
    /// Eye-relative world to light clip, Vulkan depth (0..1), column-major.
    /// Feed it to `NativeFrame::shadow_view_proj` as it is.
    pub light_view_proj: [[f32; 4]; 4],
    /// The map's side in texels.
    pub size: u32,
    /// Changes whenever `view` is a new texture, so a bind group made from
    /// the old one needs rewriting.
    pub generation: u32,
}

/// The light's matrices for one eye position.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct LightMatrices {
    /// Eye-relative world to light clip, Vulkan depth.
    pub view_proj: Mat4,
    /// The same with OpenGL depth (-1..1), the form frustum planes come from.
    pub view_proj_gl: Mat4,
    /// One texel's width in blocks.
    pub texel: f32,
    /// Eternal: which whole texel of the light-space grid the box is
    /// centred on, for [`super::shadow_cache`].
    pub cell: (i64, i64),
}

/// The orthographic box `distance` blocks out each way from `eye` (the
/// absolute eye position), looking along `-toward_light`, in eye-relative
/// space. Its x and y edges sit on whole texels of a fixed grid in light
/// space, so as the eye moves the matrix only changes by whole texels in
/// where a world point lands.
pub fn light_matrices(toward_light: Vec3, eye: DVec3, size: u32, distance: f32) -> LightMatrices {
    let l = toward_light.as_dvec3().try_normalize().unwrap_or(DVec3::Y);
    // Z is perpendicular to the sun's path, so it is the reference that
    // never goes parallel; the fallback is for a custom path.
    let reference = if l.z.abs() > 0.999 {
        DVec3::X
    } else {
        DVec3::Z
    };
    let right = reference.cross(l).normalize();
    let up = l.cross(right);

    let half = f64::from(distance);
    let texel = 2.0 * half / f64::from(size.max(1));
    let cell_of = |axis: DVec3| (axis.dot(eye) / texel).round() as i64; // Eternal:
    let snap = |axis: DVec3| {
        let at = axis.dot(eye);
        // The snapped centre less where the eye is: the box's offset from
        // the eye along this axis, under half a texel.
        (at / texel).round() * texel - at
    };
    let (shift_x, shift_y) = (snap(right), snap(up));

    let toward = f64::from(DEPTH_TOWARD);
    let depth = toward + half + f64::from(DEPTH_AWAY_EXTRA);
    let row = |v: DVec3, w: f64| Vec4::new(v.x as f32, v.y as f32, v.z as f32, w as f32);
    let x = row(right / half, -shift_x / half);
    let y = row(up / half, -shift_y / half);
    // Light-space depth grows away from the light: z = -(l . p).
    let z_gl = row(-l * (2.0 / depth), 2.0 * toward / depth - 1.0);
    let z_vk = row(-l / depth, toward / depth);
    let w = Vec4::new(0.0, 0.0, 0.0, 1.0);
    let from_rows = |a: Vec4, b: Vec4, c: Vec4, d: Vec4| Mat4::from_cols(a, b, c, d).transpose();
    LightMatrices {
        view_proj: from_rows(x, y, z_vk, w),
        view_proj_gl: from_rows(x, y, z_gl, w),
        texel: texel as f32,
        cell: (cell_of(right), cell_of(up)),
    }
}

/// The caster's vertex uniform: a prefix of `CameraUniform`'s layout, with
/// the light's matrix where the camera's goes.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ShadowCamera {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    /// x: 1 when foliage waves.
    wind: [f32; 4],
    camera_block: [i32; 4],
}

const _: () = assert!(size_of::<ShadowCamera>() <= size_of::<CameraUniform>());

struct Map {
    texture: rhi::backend::Texture,
    size: u32,
}

impl Map {
    fn new(device: &rhi::backend::Device, size: u32) -> Self {
        let size = size.clamp(256, device.max_texture_size);
        let texture = rhi::backend::Texture::new(
            device,
            &rhi::TextureDesc::new(
                "native_shadow_map",
                size,
                size,
                rhi::TextureFormat::Depth32Float,
                rhi::TextureUsages::RENDER_ATTACHMENT | rhi::TextureUsages::TEXTURE_BINDING,
            ),
        );
        device.submit(|encoder| {
            encoder.transition_textures(&[TextureTransition::color(
                texture.handle(),
                TextureUse::Undefined,
                TextureUse::DepthRead,
            )]);
        });
        Self { texture, size }
    }
}

pub struct NativeShadow {
    /// Seconds and the waving flag, set each frame (`native_wind.glsl`).
    pub wind: [f32; 2],
    map: Map,
    generation: u32,
    sampler: rhi::backend::Sampler,
    camera_layout: rhi::backend::BindGroupLayout,
    atlas_layout: rhi::backend::BindGroupLayout,
    pipeline_layout: rhi::backend::PipelineLayout,
    solid: rhi::backend::RenderPipeline,
    cutout: rhi::backend::RenderPipeline,
    camera_buffers: Vec<rhi::backend::Buffer>,
    camera_groups: Vec<rhi::backend::BindGroup>,
    atlas_group: rhi::backend::BindGroup,
}

impl NativeShadow {
    /// `size` is the map's side in texels (the quality setting, 2048 by
    /// default). The atlas is the terrain's, for the cutout layer's holes.
    pub fn new(device: &rhi::backend::Device, atlas: &TextureAtlas, size: u32) -> Self {
        use rhi::{BindGroupLayoutEntry as E, ShaderStages as S};
        let camera_layout =
            rhi::backend::create_bind_group_layout(device, &[E::uniform(S::VERTEX)]);
        let atlas_layout = rhi::backend::create_bind_group_layout(
            device,
            &[
                E::texture(S::VERTEX_FRAGMENT), // Eternal: atlas UVs per vertex
                E::sampler(S::VERTEX_FRAGMENT),
                E::storage(S::VERTEX),
            ],
        );
        let pipeline_layout =
            rhi::backend::create_pipeline_layout(device, &[camera_layout, atlas_layout], None);
        let caster = |label, frag| rhi::RenderPipelineDesc {
            // Both faces: a thin wall must shadow from either side.
            cull_mode: rhi::CullMode::None,
            depth: Some(rhi::DepthState {
                write: true,
                compare: rhi::CompareFunction::LessEqual,
                bias: Some(rhi::DepthBias {
                    constant: 1,
                    slope: 1.5,
                }),
            }),
            // Terrain above the box's near plane still casts.
            depth_clamp: true,
            write_color: false,
            ..rhi::RenderPipelineDesc::new(
                label,
                shader::include_shader!("native/native_shadow.vert"),
                frag,
                &PACK_CHUNK_VERTEX_BUFFERS,
            )
        };
        let make = |desc| {
            rhi::backend::create_render_pipeline(
                device,
                rhi::backend::PipelineTargets::depth_only(),
                pipeline_layout,
                &desc,
            )
        };
        let solid = make(caster(
            "native shadow solid",
            shader::include_shader!("native/native_shadow_solid.frag"),
        ));
        let cutout = make(caster(
            "native shadow cutout",
            shader::include_shader!("native/native_shadow.frag"),
        ));

        let bytes = size_of::<ShadowCamera>() as u64;
        let camera_buffers = util::create_per_frame_host_buffers(
            device,
            bytes,
            rhi::BufferUsages::UNIFORM,
            "native_shadow_camera",
        );
        let camera_groups = camera_buffers
            .iter()
            .map(|buffer| {
                device.create_bind_group(camera_layout, &[util::uniform_binding(0, buffer, bytes)])
            })
            .collect();
        let atlas_group = device.create_bind_group(
            atlas_layout,
            &[
                (
                    0,
                    rhi::backend::BindingResource::Texture(atlas.texture.handle()),
                ),
                (1, rhi::backend::BindingResource::Sampler(atlas.sampler)),
                (
                    2,
                    rhi::backend::BindingResource::storage(
                        &atlas.sprite_rects,
                        atlas.sprite_rects_bytes(),
                    ),
                ),
            ],
        );
        let sampler = rhi::backend::create_sampler(
            device,
            &rhi::SamplerDesc {
                compare: Some(rhi::CompareFunction::LessEqual),
                ..rhi::SamplerDesc::LINEAR
            },
        );
        Self {
            wind: [0.0; 2],
            map: Map::new(device, size),
            generation: 0,
            sampler,
            camera_layout,
            atlas_layout,
            pipeline_layout,
            solid,
            cutout,
            camera_buffers,
            camera_groups,
            atlas_group,
        }
    }

    /// Makes the map `size` texels on a side (a no-op if it already is),
    /// retiring the old one once no frame in flight can read it. The next
    /// frame's `generation` changes.
    pub fn set_size(
        &mut self,
        device: &rhi::backend::Device,
        size: u32,
        retired: &mut util::Retired,
    ) {
        let size = size.clamp(256, device.max_texture_size);
        if size == self.map.size {
            return;
        }
        let old = std::mem::replace(&mut self.map, Map::new(device, size));
        retired.defer(move |device| old.texture.destroy(device));
        self.generation = self.generation.wrapping_add(1);
    }

    /// The map as it is, for passes that bind it on a frame that drew no
    /// shadows (the shader then doesn't sample it).
    pub fn idle_frame(&self) -> ShadowFrame {
        ShadowFrame {
            view: self.map.texture.handle(),
            sampler: self.sampler,
            light_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            size: self.map.size,
            generation: self.generation,
        }
    }

    /// Culls the terrain against the light's box and draws it into the map.
    /// Call it outside any render pass, after this frame's camera cull
    /// (`ChunkBufferStore::dispatch_cull`) and before a pass samples the map.
    /// `toward_light` is the unit direction to the sun by day or the moon by
    /// night; `eye` is the absolute eye position the camera draws from and
    /// `anchor` the render anchor (`Camera::anchor`); `distance` is the box's
    /// half-side in blocks.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        chunks: &mut ChunkBufferStore,
        moving: &MovingBlockBuffers,
        toward_light: Vec3,
        eye: DVec3,
        anchor: DVec3,
        distance: f32,
        reuse: Option<Mat4>, // Eternal: the map as it is, sampled with this matrix
    ) -> ShadowFrame {
        if let Some(sample) = reuse {
            return ShadowFrame {
                light_view_proj: sample.to_cols_array_2d(),
                ..self.idle_frame()
            };
        }
        let matrices = light_matrices(toward_light, eye, self.map.size, distance);
        let uniform = ShadowCamera {
            view_proj: matrices.view_proj.to_cols_array_2d(),
            camera_pos: (eye - anchor).as_vec3().extend(self.wind[0]).to_array(),
            wind: [f32::from(u8::from(self.wind[1] > 0.5)), 0.0, 0.0, 0.0],
            camera_block: anchor.as_ivec3().extend(0).to_array(),
        };
        self.camera_buffers[frame].write(bytemuck::bytes_of(&uniform));

        let planes = Camera::planes_from_view_projection(matrices.view_proj_gl);
        let light = toward_light.try_normalize().unwrap_or(Vec3::Y).to_array();
        chunks.dispatch_shadow_cull(device, encoder, frame, &planes, anchor, eye, light);

        let depth = self.map.texture.handle();
        encoder.transition_textures(&[TextureTransition::color(
            depth,
            TextureUse::DepthRead,
            TextureUse::DepthAttachment,
        )]);
        let extent = rhi::Extent {
            width: self.map.size,
            height: self.map.size,
        };
        let mut pass = encoder.begin_render_pass(
            device,
            &rhi::backend::RenderPassDesc {
                color: None,
                extra_colors: Vec::new(),
                depth: Some(rhi::backend::DepthAttachment {
                    texture: depth,
                    load: rhi::LoadOp::Clear(1.0),
                    store: rhi::StoreOp::Store,
                }),
                extent,
            },
        );
        for (pipeline, layer) in [(&self.solid, Layer::Solid), (&self.cutout, Layer::Cutout)] {
            pass.set_pipeline(pipeline);
            pass.set_bind_groups(0, &[self.camera_groups[frame], self.atlas_group]);
            chunks.draw_indirect(&pass, frame, layer, View::Shadow);
            moving.draw(&pass, frame, layer);
        }
        pass.end();
        encoder.transition_textures(&[TextureTransition::color(
            depth,
            TextureUse::DepthAttachment,
            TextureUse::DepthRead,
        )]);
        ShadowFrame {
            view: depth,
            sampler: self.sampler,
            light_view_proj: matrices.view_proj.to_cols_array_2d(),
            size: self.map.size,
            generation: self.generation,
        }
    }

    /// Frees the pipelines, buffers and the map. The caller waits or retires
    /// as it needs, as the renderer's own `destroy` does.
    pub fn destroy(self, device: &rhi::backend::Device) {
        self.solid.destroy(device);
        self.cutout.destroy(device);
        self.pipeline_layout.destroy(device);
        self.camera_layout.destroy(device);
        self.atlas_layout.destroy(device);
        let mut buffers = self.camera_buffers;
        util::destroy_buffers(device, &mut buffers);
        util::destroy_bind_groups(device, self.camera_groups);
        self.atlas_group.destroy(device);
        self.sampler.destroy(device);
        self.map.texture.destroy(device);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lights() -> [Vec3; 5] {
        [
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-0.5, 0.8, 0.0).normalize(),
            Vec3::new(0.9, 0.2, 0.0).normalize(),
            Vec3::new(-0.2, 0.05, 0.1).normalize(),
            Vec3::new(0.3, -0.6, 0.4).normalize(),
        ]
    }

    /// Where `world` lands in the map, in texels, for an eye at `eye`.
    fn texel_of(m: &LightMatrices, eye: DVec3, world: DVec3, size: u32) -> (f32, f32) {
        let rel = (world - eye).as_vec3();
        let clip = m.view_proj * rel.extend(1.0);
        (
            (clip.x * 0.5 + 0.5) * size as f32,
            (clip.y * 0.5 + 0.5) * size as f32,
        )
    }

    #[test]
    fn the_grid_stays_put_as_the_eye_moves_a_quarter_block() {
        let size = 2048;
        let world = DVec3::new(1234.7, 71.3, -8841.2);
        for light in lights() {
            let mut eye = DVec3::new(1230.3, 80.0, -8840.0);
            let first = light_matrices(light, eye, size, 160.0);
            let mut last = texel_of(&first, eye, world, size);
            for step in 0..64 {
                eye += match step % 3 {
                    0 => DVec3::new(0.25, 0.0, 0.0),
                    1 => DVec3::new(0.0, 0.0, 0.25),
                    _ => DVec3::new(0.25, 0.25, 0.25),
                };
                let m = light_matrices(light, eye, size, 160.0);
                let now = texel_of(&m, eye, world, size);
                for (a, b) in [(last.0, now.0), (last.1, now.1)] {
                    // The point's place changes by a whole number of texels.
                    let moved = b - a;
                    assert!(
                        (moved - moved.round()).abs() < 0.05,
                        "light {light}: moved {moved} texels"
                    );
                }
                last = now;
            }
        }
    }

    #[test]
    fn the_box_covers_the_eye_and_what_is_around_it() {
        for light in lights() {
            for eye in [DVec3::ZERO, DVec3::new(-30000.4, 64.0, 12345.9)] {
                let m = light_matrices(light, eye, 2048, 160.0);
                for offset in [
                    Vec3::ZERO,
                    Vec3::new(140.0, 0.0, 0.0),
                    Vec3::new(-140.0, 20.0, 0.0),
                    Vec3::new(0.0, 0.0, 140.0),
                    Vec3::new(0.0, -60.0, -140.0),
                    Vec3::new(0.0, 100.0, 0.0),
                ] {
                    let clip = m.view_proj * offset.extend(1.0);
                    assert!(
                        clip.x.abs() < 1.0 && clip.y.abs() < 1.0,
                        "light {light}, offset {offset}: {clip}"
                    );
                    assert!((0.0..1.0).contains(&clip.z), "light {light}: z {}", clip.z);
                    // The OpenGL form maps the same point to the same place.
                    let gl = m.view_proj_gl * offset.extend(1.0);
                    assert!((gl.x - clip.x).abs() < 1e-5 && (gl.y - clip.y).abs() < 1e-5);
                    assert!(((gl.z + 1.0) * 0.5 - clip.z).abs() < 1e-5);
                }
            }
        }
    }

    #[test]
    fn nearer_the_light_is_a_smaller_depth() {
        let m = light_matrices(Vec3::new(0.0, 1.0, 0.0), DVec3::ZERO, 2048, 160.0);
        let low = m.view_proj * Vec4::new(0.0, 0.0, 0.0, 1.0);
        let high = m.view_proj * Vec4::new(0.0, 40.0, 0.0, 1.0);
        assert!(high.z < low.z);
    }

    #[test]
    fn the_culling_planes_keep_the_eye_and_drop_what_is_far_off() {
        let m = light_matrices(
            Vec3::new(-0.4, 0.9, 0.1).normalize(),
            DVec3::ZERO,
            2048,
            160.0,
        );
        let planes = Camera::planes_from_view_projection(m.view_proj_gl);
        let inside = |p: Vec3| {
            planes
                .iter()
                .all(|q| q[0] * p.x + q[1] * p.y + q[2] * p.z + q[3] >= 0.0)
        };
        assert!(inside(Vec3::ZERO));
        assert!(inside(Vec3::new(100.0, 10.0, -100.0)));
        assert!(!inside(Vec3::new(400.0, 0.0, 0.0)));
        assert!(!inside(Vec3::new(0.0, 0.0, 400.0)));
    }
}
