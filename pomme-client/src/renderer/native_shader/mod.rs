//! Eternal: the built-in, clean-room native shader ("Eternal Classic" and
//! "Eternal Vivid"). Wave 1: terrain draws into a G-buffer over the
//! swapchain's depth, a full-screen pass lights it (sun direction, sky
//! light, warm block light, the dynamic lights) into HDR, and a tonemap
//! lays it over the vanilla sky inside the swapchain pass; entities, text
//! and the HUD then draw forward on top, as they do without it. Translucent
//! terrain draws forward after them. Distant terrain stays on, forward over
//! the result. GPL-3.0-or-later.

pub mod atmosphere; // Eternal: sky, fog and clouds
pub mod bloom; // Eternal: bloom and light shafts
pub mod distant; // Eternal: distant terrain lit like the chunks
pub mod gbuffer;
pub mod lighting;
pub mod materials;
pub mod post;
pub mod settings;
pub mod shadow;
pub mod shadow_cache; // Eternal: reuse the map when unchanged
pub mod targets;
pub mod uniforms;
pub mod water; // Eternal: water, glass and ice

use rhi::{TextureTransition, TextureUse};
use settings::NativeShaderSettings;
use targets::Targets;
pub use uniforms::{FrameInputs, NativeFrame};

use super::camera::CameraUniform;
use super::chunk::atlas::TextureAtlas;
use super::chunk::buffer::{ChunkBufferStore, Layer, View};
use super::chunk::moving_blocks::MovingBlockBuffers;
use super::{MAX_FRAMES_IN_FLIGHT, rhi, util};

pub struct NativeShaderRenderer {
    pub settings: NativeShaderSettings,
    frame_layout: rhi::backend::BindGroupLayout,
    atlas_layout: rhi::backend::BindGroupLayout,
    deferred_layout: rhi::backend::BindGroupLayout,
    tonemap_layout: rhi::backend::BindGroupLayout,
    water_layout: rhi::backend::BindGroupLayout,
    layouts: Vec<rhi::backend::PipelineLayout>,
    geometry: gbuffer::GbufferPipelines,
    deferred: rhi::backend::RenderPipeline,
    tonemap: rhi::backend::RenderPipeline,
    nearest: rhi::backend::Sampler,
    linear: rhi::backend::Sampler,
    camera_buffers: Vec<rhi::backend::Buffer>,
    frame_buffers: Vec<rhi::backend::Buffer>,
    frame_groups: Vec<rhi::backend::BindGroup>,
    atlas_group: rhi::backend::BindGroup,
    /// Created and replaced as the world image's size changes.
    targets: Option<Targets>,
    deferred_groups: Vec<rhi::backend::BindGroup>,
    /// One per frame in flight: the HDR image, a sampler and `sky_buffers`.
    tonemap_groups: Vec<rhi::backend::BindGroup>,
    sky_buffers: Vec<rhi::backend::Buffer>,
    /// The translucent pass's set 2, per frame: the lit scene, sky, shadow map,
    /// water.
    water_groups: Vec<rhi::backend::BindGroup>,
    water_buffers: Vec<rhi::backend::Buffer>,
    /// The depth each deferred group was last pointed at.
    bound_depth: [Option<rhi::backend::TextureHandle>; MAX_FRAMES_IN_FLIGHT],
    /// The shadow map generation each deferred group was last pointed at.
    bound_shadow: [Option<u32>; MAX_FRAMES_IN_FLIGHT],
    shadow: shadow::NativeShadow,
    /// This frame's shadow light, eye and anchor, from `prepare`.
    shadow_frame: Option<(glam::Vec3, glam::DVec3, glam::DVec3)>,
    /// Eternal: reuses the shadow map when nothing changed.
    shadow_cache: shadow_cache::ShadowCache,
    shadow_plan: Option<shadow_cache::Plan>,
    /// Eternal: set by the renderer each frame before `prepare`: the terrain
    /// meshes' revision and whether moving blocks are drawn.
    pub world_revision: u64,
    pub moving_active: bool,
    /// Whether this frame's passes ran, so the swapchain pass draws.
    pub drew: bool,
    /// Eternal: distant terrain's native blit, made on first use.
    distant_blit: Option<distant::NativeDistantBlit>,
    swapchain_targets: rhi::backend::PipelineTargets,
    /// Eternal: bloom and light shafts.
    bloom: bloom::BloomPipelines,
    bloom_targets: Option<bloom::BloomTargets>,
    bloom_frame: bloom::BloomFrame,
}

impl NativeShaderRenderer {
    pub fn new(
        device: &rhi::backend::Device,
        swapchain: rhi::backend::PipelineTargets,
        atlas: &TextureAtlas,
        settings: NativeShaderSettings,
    ) -> Self {
        use rhi::{BindGroupLayoutEntry as E, ShaderStages as S};
        let layout = |entries: &[E]| rhi::backend::create_bind_group_layout(device, entries);
        let frame_layout = layout(&[
            E::uniform(S::VERTEX_FRAGMENT),
            E::uniform(S::VERTEX_FRAGMENT),
        ]);
        let atlas_layout = layout(&[
            E::texture(S::VERTEX_FRAGMENT), // Eternal: atlas UVs per vertex
            E::sampler(S::VERTEX_FRAGMENT),
            E::storage(S::VERTEX),
        ]);
        let deferred_layout = layout(&[
            E::texture(S::FRAGMENT),
            E::texture(S::FRAGMENT),
            E::texture(S::FRAGMENT),
            E::texture(S::FRAGMENT),
            E::sampler(S::FRAGMENT),
            E::texture(S::FRAGMENT), // the shadow map
            E::sampler(S::FRAGMENT), // its compare sampler
        ]);
        let tonemap_layout = layout(&[
            util::FRAGMENT_TEXTURE[0],
            util::FRAGMENT_TEXTURE[1],
            E::uniform(S::FRAGMENT),
            E::texture(S::FRAGMENT), // Eternal: the bloom
            E::texture(S::FRAGMENT), // Eternal: the light shafts
        ]);
        let water_layout = layout(&[
            E::texture(S::FRAGMENT), // the lit scene
            E::sampler(S::FRAGMENT),
            E::uniform(S::FRAGMENT), // SkyParams
            E::texture(S::FRAGMENT), // the shadow map
            E::sampler(S::FRAGMENT), // its compare sampler
            E::uniform(S::FRAGMENT), // WaterParams
        ]);
        let pl = |groups: &[rhi::backend::BindGroupLayout]| {
            rhi::backend::create_pipeline_layout(device, groups, None)
        };
        let layouts = vec![
            pl(&[frame_layout, atlas_layout]),
            pl(&[frame_layout, deferred_layout]),
            pl(&[frame_layout, tonemap_layout]),
            pl(&[frame_layout, atlas_layout, water_layout]),
        ];
        let geometry = gbuffer::create(device, layouts[0], layouts[3], swapchain);
        let deferred = lighting::create(device, layouts[1]);
        let tonemap = post::create(device, layouts[2], swapchain);
        let camera_size = size_of::<CameraUniform>() as u64;
        let frame_size = size_of::<NativeFrame>() as u64;
        let camera_buffers = util::create_per_frame_host_buffers(
            device,
            camera_size,
            rhi::BufferUsages::UNIFORM,
            "native_camera",
        );
        let frame_buffers = util::create_per_frame_host_buffers(
            device,
            frame_size,
            rhi::BufferUsages::UNIFORM,
            "native_frame",
        );
        let sky_buffers = util::create_per_frame_host_buffers(
            device,
            size_of::<atmosphere::SkyParams>() as u64,
            rhi::BufferUsages::UNIFORM,
            "native_sky",
        );
        let water_buffers = util::create_per_frame_host_buffers(
            device,
            size_of::<water::WaterParams>() as u64,
            rhi::BufferUsages::UNIFORM,
            "native_water",
        );
        let frame_groups = (0..MAX_FRAMES_IN_FLIGHT)
            .map(|f| {
                device.create_bind_group(
                    frame_layout,
                    &[
                        util::uniform_binding(0, &camera_buffers[f], camera_size),
                        util::uniform_binding(1, &frame_buffers[f], frame_size),
                    ],
                )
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
        let bloom = bloom::BloomPipelines::new(device, frame_layout);
        let shadow = shadow::NativeShadow::new(device, atlas, settings.quality.shadow_resolution());
        Self {
            settings,
            frame_layout,
            atlas_layout,
            deferred_layout,
            tonemap_layout,
            water_layout,
            layouts,
            geometry,
            deferred,
            tonemap,
            nearest: rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST),
            linear: rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR),
            camera_buffers,
            frame_buffers,
            frame_groups,
            atlas_group,
            targets: None,
            deferred_groups: Vec::new(),
            tonemap_groups: Vec::new(),
            sky_buffers,
            water_groups: Vec::new(),
            water_buffers,
            bound_depth: [None; MAX_FRAMES_IN_FLIGHT],
            bound_shadow: [None; MAX_FRAMES_IN_FLIGHT],
            shadow,
            shadow_frame: None,
            shadow_cache: shadow_cache::ShadowCache::default(),
            shadow_plan: None,
            world_revision: 0,
            moving_active: false,
            drew: false,
            distant_blit: None,
            swapchain_targets: swapchain,
            bloom,
            bloom_targets: None,
            bloom_frame: bloom::BloomFrame {
                bloom: false,
                shafts: false,
                glow: false,
                style: self::settings::Style::Classic,
            },
        }
    }

    /// Writes this frame's uniforms.
    pub fn prepare(&mut self, frame: usize, camera: &CameraUniform, inputs: &FrameInputs) {
        self.camera_buffers[frame].write(bytemuck::bytes_of(camera));
        let mut native = NativeFrame::new(inputs);
        // Eternal: bloom and shafts draw in the overworld above water only.
        let clear_air = inputs.dimension < 0.5 && !inputs.eyes_in_water;
        self.bloom_frame = bloom::BloomFrame {
            bloom: inputs.settings.bloom,
            shafts: inputs.settings.light_shafts && clear_air,
            glow: inputs.settings.bloom && clear_air,
            style: inputs.settings.style,
        };
        self.shadow.wind = [
            inputs.seconds,
            f32::from(u8::from(inputs.settings.waving_foliage)),
        ];
        // The light's matrix is made here, from the size the map will have,
        // so the map's pass and the lighting read the same one.
        // Eternal: no sun or moon casts shadows in the Nether or the End.
        self.shadow_frame =
            uniforms::shadow_light(inputs.settings, inputs.sun_angle, inputs.moon_angle)
                .filter(|_| inputs.dimension < 0.5)
                .map(|light| (light, inputs.eye, inputs.anchor));
        if let Some((light, eye, _)) = self.shadow_frame {
            let quality = inputs.settings.quality;
            let matrices = shadow::light_matrices(
                light,
                eye,
                quality.shadow_resolution(),
                quality.shadow_distance(),
            );
            // Eternal: a frame whose map is unchanged samples the cached one.
            let plan = self.shadow_cache.plan(
                &shadow_cache::Facts {
                    mode: inputs.settings.shadow_updates,
                    light,
                    eye,
                    size: quality.shadow_resolution(),
                    distance: quality.shadow_distance(),
                    revision: self.world_revision,
                    moving: self.moving_active,
                    seconds: inputs.seconds,
                    waving: inputs.settings.waving_foliage,
                },
                &matrices,
            );
            native.shadow_view_proj = plan.sample.to_cols_array();
            self.shadow_plan = Some(plan);
            if std::env::var_os("ETERNAL_SHADOW_STATS").is_some() {
                let n = self.shadow_cache.redraws + self.shadow_cache.reuses;
                if n % 200 == 0 {
                    tracing::info!(
                        "shadow map: {} redraws, {} reuses",
                        self.shadow_cache.redraws,
                        self.shadow_cache.reuses
                    );
                }
            }
        } else {
            self.shadow_cache.invalidate();
            self.shadow_plan = None;
        }
        self.frame_buffers[frame].write(bytemuck::bytes_of(&native));
        self.sky_buffers[frame].write(bytemuck::bytes_of(&atmosphere::SkyParams::new(
            &self.settings,
        )));
        self.water_buffers[frame]
            .write(bytemuck::bytes_of(&water::WaterParams::new(&self.settings)));
    }

    /// Makes the targets match `extent`, retiring the old ones.
    fn ensure_targets(
        &mut self,
        device: &rhi::backend::Device,
        extent: rhi::Extent,
        retired: &mut util::Retired,
    ) {
        if self.targets.as_ref().is_some_and(|t| t.extent == extent) {
            return;
        }
        let old_targets = self.targets.take();
        let old_groups = std::mem::take(&mut self.deferred_groups);
        let old_tonemap = std::mem::take(&mut self.tonemap_groups);
        let old_water = std::mem::take(&mut self.water_groups);
        let old_bloom = self.bloom_targets.take();
        retired.defer(move |device| {
            if let Some(b) = old_bloom {
                b.destroy(device);
            }
            if let Some(t) = old_targets {
                t.destroy(device);
            }
            util::destroy_bind_groups(device, old_groups);
            util::destroy_bind_groups(device, old_tonemap);
            util::destroy_bind_groups(device, old_water);
        });
        let targets = Targets::new(device, extent);
        let bloom_targets = bloom::BloomTargets::new(
            device,
            &self.bloom,
            extent,
            targets.hdr.handle(),
            self.linear,
            self.nearest,
        );
        let [bloom_image, shafts_image] = bloom_targets.outputs();
        self.bloom_targets = Some(bloom_targets);
        let sky_size = size_of::<atmosphere::SkyParams>() as u64;
        self.tonemap_groups = (0..MAX_FRAMES_IN_FLIGHT)
            .map(|f| {
                let [texture, sampler] = util::texture_binding(targets.hdr.handle(), self.linear);
                device.create_bind_group(
                    self.tonemap_layout,
                    &[
                        texture,
                        sampler,
                        util::uniform_binding(2, &self.sky_buffers[f], sky_size),
                        (3, rhi::backend::BindingResource::Texture(bloom_image)),
                        (4, rhi::backend::BindingResource::Texture(shafts_image)),
                    ],
                )
            })
            .collect();
        self.bound_depth = [None; MAX_FRAMES_IN_FLIGHT];
        self.targets = Some(targets);
    }

    /// Records the G-buffer and deferred passes, before the swapchain pass.
    /// `depth` is the swapchain's depth, left cleared-and-filled as an
    /// attachment for the frame's later passes.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        extent: rhi::Extent,
        depth: rhi::backend::TextureHandle,
        chunks: &mut ChunkBufferStore,
        moving: &MovingBlockBuffers,
        retired: &mut util::Retired,
        stamp: &mut dyn FnMut(&'static str),
    ) {
        self.ensure_targets(device, extent, retired);
        self.shadow
            .set_size(device, self.settings.quality.shadow_resolution(), retired);
        let sf = match self.shadow_frame {
            Some((light, eye, anchor)) => self.shadow.record(
                device,
                encoder,
                frame,
                chunks,
                moving,
                light,
                eye,
                anchor,
                self.settings.quality.shadow_distance(),
                self.shadow_plan
                    .and_then(|plan| plan.reuse.map(|_| plan.sample)),
            ),
            None => self.shadow.idle_frame(),
        };
        stamp("native shadow");
        let targets = self.targets.as_ref().expect("targets were just made");
        let (albedo, normal, light, hdr) = (
            targets.albedo.handle(),
            targets.normal.handle(),
            targets.light.handle(),
            targets.hdr.handle(),
        );
        if self.bound_depth[frame] != Some(depth) || self.bound_shadow[frame] != Some(sf.generation)
        {
            let bindings = [
                (0, rhi::backend::BindingResource::Texture(albedo)),
                (1, rhi::backend::BindingResource::Texture(normal)),
                (2, rhi::backend::BindingResource::Texture(light)),
                (3, rhi::backend::BindingResource::Texture(depth)),
                (4, rhi::backend::BindingResource::Sampler(self.nearest)),
                (5, rhi::backend::BindingResource::Texture(sf.view)),
                (6, rhi::backend::BindingResource::Sampler(sf.sampler)),
            ];
            if let Some(group) = self.deferred_groups.get_mut(frame) {
                group.replace(device, self.deferred_layout, &bindings);
            } else {
                // Groups are made in frame order; the first frames fill it.
                while self.deferred_groups.len() <= frame {
                    self.deferred_groups
                        .push(device.create_bind_group(self.deferred_layout, &bindings));
                }
            }
            // Eternal: the translucent pass reads the lit scene and the map
            // too.
            let sky_size = size_of::<atmosphere::SkyParams>() as u64;
            let water_size = size_of::<water::WaterParams>() as u64;
            let water_bindings = [
                (0, rhi::backend::BindingResource::Texture(hdr)),
                (1, rhi::backend::BindingResource::Sampler(self.nearest)),
                util::uniform_binding(2, &self.sky_buffers[frame], sky_size),
                (3, rhi::backend::BindingResource::Texture(sf.view)),
                (4, rhi::backend::BindingResource::Sampler(sf.sampler)),
                util::uniform_binding(5, &self.water_buffers[frame], water_size),
            ];
            if let Some(group) = self.water_groups.get_mut(frame) {
                group.replace(device, self.water_layout, &water_bindings);
            } else {
                while self.water_groups.len() <= frame {
                    self.water_groups
                        .push(device.create_bind_group(self.water_layout, &water_bindings));
                }
            }
            self.bound_depth[frame] = Some(depth);
            self.bound_shadow[frame] = Some(sf.generation);
        }

        let attach = |texture, format| rhi::backend::ColorAttachment {
            texture,
            format: rhi::backend::texture_format(format),
            load: rhi::LoadOp::Clear([0.0; 4]),
            store: rhi::StoreOp::Store,
        };
        let colors = [albedo, normal, light];
        let to_attachment: Vec<_> = colors
            .iter()
            .map(|&t| {
                TextureTransition::color(t, TextureUse::ShaderRead, TextureUse::ColorAttachment)
            })
            .collect();
        encoder.transition_textures(&to_attachment);
        let mut pass = encoder.begin_render_pass(
            device,
            &rhi::backend::RenderPassDesc {
                color: Some(attach(albedo, targets::ALBEDO_FORMAT)),
                extra_colors: vec![
                    attach(normal, targets::NORMAL_FORMAT),
                    attach(light, targets::LIGHT_FORMAT),
                ],
                depth: Some(rhi::backend::DepthAttachment {
                    texture: depth,
                    load: rhi::LoadOp::Clear(1.0),
                    store: rhi::StoreOp::Store,
                }),
                extent,
            },
        );
        for (pipeline, layer) in [
            (&self.geometry.solid, Layer::Solid),
            (&self.geometry.cutout, Layer::Cutout),
        ] {
            pass.set_pipeline(pipeline);
            pass.set_bind_groups(0, &[self.frame_groups[frame], self.atlas_group]);
            chunks.draw_indirect(&pass, frame, layer, View::Camera);
            moving.draw(&pass, frame, layer);
        }
        pass.end();
        stamp("native gbuffer");
        let mut sampled: Vec<_> = to_attachment
            .iter()
            .map(|t| TextureTransition {
                from: t.to,
                to: t.from,
                ..*t
            })
            .collect();
        sampled.push(TextureTransition::color(
            depth,
            TextureUse::DepthAttachment,
            TextureUse::DepthRead,
        ));
        sampled.push(TextureTransition::color(
            hdr,
            TextureUse::ShaderRead,
            TextureUse::ColorAttachment,
        ));
        encoder.transition_textures(&sampled);

        let mut pass = encoder.begin_render_pass(
            device,
            &rhi::backend::RenderPassDesc {
                color: Some(attach(hdr, targets::HDR_FORMAT)),
                extra_colors: Vec::new(),
                depth: None,
                extent,
            },
        );
        pass.set_pipeline(&self.deferred);
        pass.set_bind_groups(0, &[self.frame_groups[frame], self.deferred_groups[frame]]);
        pass.draw(3, 1, 0, 0);
        pass.end();
        stamp("native deferred");
        encoder.transition_textures(&[
            TextureTransition::color(hdr, TextureUse::ColorAttachment, TextureUse::ShaderRead),
            TextureTransition::color(depth, TextureUse::DepthRead, TextureUse::DepthAttachment),
        ]);
        // Eternal: bloom and light shafts from the lit image.
        if let Some(bloom) = &self.bloom_targets {
            bloom.record(
                device,
                encoder,
                &self.bloom,
                self.frame_groups[frame],
                self.bloom_frame,
                stamp,
            );
        }
        self.drew = true;
    }

    /// The lit scene over the sky, inside the swapchain pass.
    pub fn draw_scene(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        let Some(&group) = self.tonemap_groups.get(frame) else {
            return;
        };
        pass.set_pipeline(&self.tonemap);
        pass.set_bind_groups(0, &[self.frame_groups[frame], group]);
        pass.draw(3, 1, 0, 0);
    }

    /// Eternal: distant terrain's image laid into the swapchain pass, lit and
    /// hazed like the chunks. `inputs_layout` and `inputs` are distant's
    /// blit inputs; `constants` its push constants. Draws nothing before the
    /// first frame's passes have run.
    pub fn draw_distant(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        inputs_layout: rhi::backend::BindGroupLayout,
        inputs: rhi::backend::BindGroup,
        constants: &[f32],
    ) {
        let Some(&sky) = self.tonemap_groups.get(frame) else {
            return;
        };
        let blit = self.distant_blit.get_or_insert_with(|| {
            distant::NativeDistantBlit::new(
                device,
                self.swapchain_targets,
                self.frame_layout,
                inputs_layout,
                self.tonemap_layout,
            )
        });
        pass.set_pipeline(blit.pipeline());
        pass.set_bind_groups(0, &[self.frame_groups[frame], inputs, sky]);
        pass.set_push_constants(
            rhi::ShaderStages::FRAGMENT,
            0,
            bytemuck::cast_slice(constants),
        );
        pass.draw(3, 1, 0, 0);
    }

    /// Translucent terrain, forward over everything drawn so far.
    pub fn draw_translucent(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        chunks: &ChunkBufferStore,
        moving: &MovingBlockBuffers,
    ) {
        let Some(&water) = self.water_groups.get(frame) else {
            return;
        };
        pass.set_pipeline(&self.geometry.translucent);
        pass.set_bind_groups(0, &[self.frame_groups[frame], self.atlas_group, water]);
        chunks.draw_indirect(pass, frame, Layer::Translucent, View::Camera);
        moving.draw(pass, frame, Layer::Translucent);
    }

    /// Frees every GPU object; the caller retires or waits as it needs.
    pub fn destroy(mut self, device: &rhi::backend::Device) {
        self.geometry.destroy(device);
        self.deferred.destroy(device);
        self.tonemap.destroy(device);
        if let Some(blit) = self.distant_blit.take() {
            blit.destroy(device);
        }
        self.shadow.destroy(device);
        self.bloom.destroy(device);
        if let Some(b) = self.bloom_targets.take() {
            b.destroy(device);
        }
        for l in self.layouts {
            l.destroy(device);
        }
        for l in [
            self.frame_layout,
            self.atlas_layout,
            self.deferred_layout,
            self.tonemap_layout,
        ] {
            l.destroy(device);
        }
        util::destroy_buffers(device, &mut self.camera_buffers);
        util::destroy_buffers(device, &mut self.frame_buffers);
        util::destroy_bind_groups(device, self.frame_groups);
        util::destroy_bind_groups(device, self.deferred_groups);
        self.nearest.destroy(device);
        self.linear.destroy(device);
        self.atlas_group.destroy(device);
        util::destroy_bind_groups(device, self.tonemap_groups);
        util::destroy_bind_groups(device, self.water_groups);
        util::destroy_buffers(device, &mut self.water_buffers);
        self.water_layout.destroy(device);
        util::destroy_buffers(device, &mut self.sky_buffers);
        if let Some(t) = self.targets {
            t.destroy(device);
        }
    }
}
