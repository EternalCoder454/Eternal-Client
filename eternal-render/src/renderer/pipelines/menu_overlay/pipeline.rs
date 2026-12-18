//! MenuOverlayPipeline: GPU resources, uploads and the draw.

#[allow(unused_imports)]
use super::*;

pub struct MenuOverlayPipeline {
    pub geometry: MenuGeometry,
    pub(super) pomme_logo: Option<image::RgbaImage>,
    /// One per [`OverlayBlend`], in its order.
    pub(super) pipelines: [rhi::backend::RenderPipeline; 3],
    pub(super) pipeline_layout: rhi::backend::PipelineLayout,
    pub(super) globals_layout: rhi::backend::BindGroupLayout,
    pub(super) tex_layout: rhi::backend::BindGroupLayout,
    pub(super) globals_sets: Vec<rhi::backend::BindGroup>,
    pub(super) tex_set: rhi::backend::BindGroup,
    pub(super) tex_slots: TextureSlots,
    pub(super) globals_buffers: Vec<rhi::backend::Buffer>,
    pub(super) font: TextureResources,
    pub(super) sprite: TextureResources,
    pub(super) item_placeholder: TextureResources,
    pub(super) mc_font: TextureResources,
    pub(super) mc_font_color: TextureResources,
    /// Layers in the glyph atlas arrays, which grow as stitching opens pages.
    pub(super) mc_font_layers: u32,
    pub(super) mc_font_color_layers: u32,
    /// Glyph atlas layer cap from the device, reused on reload.
    pub(super) font_layer_limit: u32,
    /// Per frame in flight: the glyph pixels uploaded that frame.
    pub(super) glyph_staging: Vec<GlyphStaging>,
    /// The frame slot glyphs last flushed from: a slot's staging is filled
    /// once per frame.
    pub(super) glyph_flush_slot: Option<usize>,
    /// A failed growth of each atlas, grayscale then colour, was warned
    /// about.
    pub(super) warned_font_growth: [bool; 2],
    pub(super) vertex_slots: Vec<VertexSlot>,
    pub(super) favicon: TextureResources,
    pub(super) favicon_atlas_size: u32,
    pub(super) overlay: TextureResources,
    pub(super) underwater: TextureResources,
    /// Eternal: a resource pack's core GUI shaders, drawing the GUI's text,
    /// fills and sprites in vanilla's place ([`core_gui`]), and what they
    /// need: the targets to build them for and the GUI's scale, time and
    /// camera.
    pub(super) core_gui: Option<core_gui::CoreGui>,
    pub(super) targets: rhi::backend::PipelineTargets,
    pub(super) core_gui_frame: CoreGuiFrame,
}

/// The frame's GUI values a pack's core shaders read.
#[derive(Clone, Copy, Debug)]
pub struct CoreGuiFrame {
    pub gui_scale: f32,
    /// Vanilla's `GameTime`: the day's fraction of 24000 ticks.
    pub game_time: f32,
    pub menu_blur_radius: i32,
    /// Vanilla's `CameraBlockPos` and `CameraOffset`.
    pub camera_block: [i32; 3],
    pub camera_offset: [f32; 3],
}

impl Default for CoreGuiFrame {
    fn default() -> Self {
        Self {
            gui_scale: 2.0,
            game_time: 0.0,
            menu_blur_radius: 0,
            camera_block: [0; 3],
            camera_offset: [0.0; 3],
        }
    }
}

impl MenuOverlayPipeline {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
        font_sources: FontSources<'_>,
        font_layer_limit: u32,
    ) -> Result<Self, String> {
        let pomme_logo = match load_pomme_logo(resources) {
            Ok(logo) => logo,
            Err(error) => {
                tracing::warn!(%error, id = %POMME_ICON, "Failed to load Pomme logo; omitting the sprite");
                None
            }
        };
        let (geometry, atlases) =
            MenuGeometry::new(font_sources, pomme_logo.as_ref(), font_layer_limit)?;

        let globals_layout =
            rhi::backend::create_bind_group_layout(device, util::VERTEX_FRAGMENT_UNIFORM);
        let tex_layout = rhi::backend::create_bind_group_layout(device, TEXTURES);
        let pipeline_layout =
            rhi::backend::create_pipeline_layout(device, &[globals_layout, tex_layout], None);

        let pipelines = create_pipelines(device, targets, pipeline_layout);

        let (globals_sets, globals_buffers) = util::create_uniform_sets(
            device,
            globals_layout,
            size_of::<[f32; 2]>() as u64,
            "menu_globals",
        );

        let font = rhi::backend::Texture::new(
            device,
            &rhi::TextureDesc {
                format: rhi::TextureFormat::Rgba8Unorm,
                ..util::sampled_texture_desc(
                    "menu_font_atlas",
                    atlases.font.width,
                    atlases.font.height,
                )
            },
        );

        util::upload_image(
            device,
            font.handle(),
            &atlases.font.pixels,
            atlases.font.width,
            atlases.font.height,
            "menu_font_staging",
        );

        let font = TextureResources {
            texture: font,
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR),
        };

        let sprite = TextureResources {
            texture: sprite_texture(device, &atlases.sprites),
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST),
        };

        let item_placeholder = TextureResources {
            texture: util::create_sampled_texture(
                device,
                "item_atlas_placeholder",
                &[0u8, 0, 0, 0],
                1,
                1,
            ),
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST),
        };

        let (mc_font, mc_font_color) =
            create_font_textures(device, geometry.mc_glyph_map.is_some())?;

        let favicon = TextureResources {
            texture: util::create_sampled_texture(
                device,
                "favicon_placeholder",
                &[255u8, 255, 255, 255],
                1,
                1,
            ),
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST),
        };

        let overlay = TextureResources {
            texture: util::create_sampled_texture(
                device,
                "camera_overlay",
                &atlases.camera_overlay.pixels,
                atlases.camera_overlay.width,
                atlases.camera_overlay.height,
            ),
            // Both source textures ship mcmeta `blur: true`.
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR),
        };

        let (pixels, w, h) = load_overlay_rgba(resources, &UNDERWATER_TEXTURE);
        let underwater = TextureResources {
            texture: util::create_sampled_texture(device, "underwater_overlay", &pixels, w, h),
            // Repeat wrapping: the overlay tiles 4x and scrolls with the look
            // direction.
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST_REPEAT),
        };

        // In menu_overlay.frag slot order; blur (4) starts as a font-atlas
        // placeholder until set_blur_texture.
        let slots = [
            font.slot(),
            sprite.slot(),
            item_placeholder.slot(),
            mc_font.slot(),
            font.slot(),
            favicon.slot(),
            overlay.slot(),
            underwater.slot(),
            mc_font_color.slot(),
        ];
        let tex_set = device.create_bind_group(tex_layout, &texture_slot_bindings(&slots));

        let vertex_slots = (0..MAX_FRAMES_IN_FLIGHT)
            .map(|_| VertexSlot::new(device, INITIAL_VERTICES))
            .collect();

        Ok(Self {
            geometry,
            pomme_logo,
            pipelines,
            pipeline_layout,
            globals_layout,
            tex_layout,
            globals_sets,
            tex_set,
            tex_slots: slots,
            globals_buffers,
            font,
            sprite,
            item_placeholder,
            mc_font,
            mc_font_color,
            mc_font_layers: INITIAL_GRAYSCALE_FONT_LAYERS,
            mc_font_color_layers: INITIAL_COLORED_FONT_LAYERS,
            font_layer_limit,
            glyph_staging: (0..MAX_FRAMES_IN_FLIGHT)
                .map(|_| GlyphStaging::default())
                .collect(),
            glyph_flush_slot: None,
            warned_font_growth: [false; 2],
            vertex_slots,
            favicon,
            favicon_atlas_size: 1,
            overlay,
            underwater,
            core_gui: core_gui::CoreGui::load(device, targets, resources),
            targets,
            core_gui_frame: CoreGuiFrame::default(),
        })
    }

    /// Rebuilds the glyph atlases from the current pack stack. Call with the
    /// device idle: the old textures are destroyed right away.
    pub fn reload_minecraft_fonts(
        &mut self,
        device: &rhi::backend::Device,
        font_sources: FontSources<'_>,
        retired: &mut util::Retired,
    ) -> Result<(), String> {
        let glyph_map = GlyphMap::load(font_sources, self.font_layer_limit)?;
        let (gray, color) = create_font_textures(device, true)?;
        self.tex_slots[3] = gray.slot();
        self.tex_slots[8] = color.slot();
        // Eternal: the old group and font textures are retired, not waited out.
        let group =
            device.create_bind_group(self.tex_layout, &texture_slot_bindings(&self.tex_slots));
        let old_set = std::mem::replace(&mut self.tex_set, group);
        let mut old_gray = std::mem::replace(&mut self.mc_font, gray);
        let mut old_color = std::mem::replace(&mut self.mc_font_color, color);
        retired.defer(move |device| {
            old_set.destroy(device);
            destroy_texture_resources(device, &mut old_gray);
            destroy_texture_resources(device, &mut old_color);
        });
        self.mc_font_layers = INITIAL_GRAYSCALE_FONT_LAYERS;
        self.mc_font_color_layers = INITIAL_COLORED_FONT_LAYERS;
        self.geometry.mc_glyph_map = Some(glyph_map);
        Ok(())
    }

    pub fn mc_font_texture(&self) -> rhi::backend::TextureHandle {
        self.mc_font.texture.handle()
    }

    pub fn mc_font_color_texture(&self) -> rhi::backend::TextureHandle {
        self.mc_font_color.texture.handle()
    }

    pub fn mc_font_sampler(&self) -> rhi::backend::Sampler {
        self.mc_font.sampler
    }

    #[cfg(feature = "test-harness")]
    pub fn font_atlas_layers(&self) -> u32 {
        self.mc_font_layers
    }

    pub fn mc_glyph_map(&self) -> Option<&GlyphMap> {
        self.geometry.mc_glyph_map.as_ref()
    }

    /// Builds `elements`' vertices. That stitches the glyphs they use, so it
    /// runs before [`Self::flush_glyph_uploads`] and the render pass.
    pub fn prepare_mesh(
        &mut self,
        elements: &[MenuElement],
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
    ) -> MenuMesh {
        self.geometry.build(elements, item_atlas_uvs)
    }

    /// Records the upload of the glyphs stitched since the last call, first
    /// growing the atlas arrays when stitching opened pages past them. Runs
    /// outside a render pass. Returns whether the font textures were replaced,
    /// so other pipelines sampling them must rebind.
    pub fn flush_glyph_uploads(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        // Eternal: the grown-out textures and groups retire here.
        retired: &mut util::Retired,
    ) -> bool {
        let Some(gm) = &self.geometry.mc_glyph_map else {
            return false;
        };
        debug_assert_ne!(
            self.glyph_flush_slot.replace(frame),
            Some(frame),
            "glyphs flushed twice in one frame"
        );
        let [warned_gray, warned_color] = &mut self.warned_font_growth;
        let atlases = [
            (
                &mut self.mc_font,
                &mut self.mc_font_layers,
                "mc_font_atlas",
                rhi::TextureFormat::R8Unorm,
                gm.wanted_layers(false),
                warned_gray,
            ),
            (
                &mut self.mc_font_color,
                &mut self.mc_font_color_layers,
                "mc_font_color_atlas",
                rhi::TextureFormat::Rgba8Unorm,
                gm.wanted_layers(true),
                warned_color,
            ),
        ];
        let mut grown = false;
        for (font, layers, name, format, wanted, warned) in atlases {
            if wanted <= *layers {
                continue;
            }
            let desc = font_texture_desc(name, format, GLYPH_ATLAS_SIZE, wanted);
            match grow_font_texture(device, encoder, &mut font.texture, &desc, *layers, retired) {
                Ok(()) => {
                    tracing::info!("Grew {name} to {wanted} layers");
                    *layers = wanted;
                    grown = true;
                }
                Err(error) => {
                    // The glyphs on the new pages stay queued for a later
                    // frame's growth, and their text samples the last layer
                    // meanwhile. The rest still upload.
                    if !std::mem::replace(warned, true) {
                        tracing::warn!("Failed to grow {name} to {wanted} layers: {error}");
                    }
                }
            }
        }
        if grown {
            self.tex_slots[3] = self.mc_font.slot();
            self.tex_slots[8] = self.mc_font_color.slot();
            self.rebind_textures_retiring(device, retired);
        }
        self.upload_glyphs(device, encoder, frame);
        grown
    }

    pub(super) fn upload_glyphs(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
    ) {
        let Some(gm) = self.geometry.mc_glyph_map.as_mut() else {
            return;
        };
        let layers = [self.mc_font_layers, self.mc_font_color_layers];
        let (bytes, uploads) = gm.pending_uploads();
        if uploads.is_empty() {
            return;
        }
        let staging = match self.glyph_staging[frame].fill(device, bytes) {
            Ok(staging) => staging,
            Err(error) => {
                // The glyphs stay queued for the next frame.
                tracing::warn!("Failed to stage glyph uploads: {error}");
                return;
            }
        };
        for (font, colored) in [(&self.mc_font, false), (&self.mc_font_color, true)] {
            let copies: Vec<_> = uploads
                .iter()
                .filter(|upload| upload.colored == colored && upload.fits(layers))
                .map(|upload| rhi::TexelCopy {
                    buffer_offset: upload.offset as u64,
                    mip_level: 0,
                    layer: upload.layer,
                    origin: [upload.x, upload.y],
                    width: upload.width,
                    height: upload.height,
                })
                .collect();
            if copies.is_empty() {
                continue;
            }
            let texture = font.texture.handle();
            let pages = layers[usize::from(colored)];
            encoder.transition_textures(&[pages_transition(
                texture,
                pages,
                rhi::TextureUse::ShaderRead,
                rhi::TextureUse::CopyDst,
            )]);
            encoder.copy_buffer_to_texture(staging, texture, &copies);
            encoder.transition_textures(&[pages_transition(
                texture,
                pages,
                rhi::TextureUse::CopyDst,
                rhi::TextureUse::ShaderRead,
            )]);
        }
        gm.clear_uploads(layers);
    }

    /// Draws `mesh` with its vertices written from `vertex_base` in the
    /// frame's vertex buffer, returning the next free index, so it can run
    /// more than once per frame (e.g. a backdrop before the blur and a dialog
    /// after).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_prepared(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        screen_w: f32,
        screen_h: f32,
        mesh: MenuMesh,
        vertex_base: u32,
    ) -> u32 {
        let globals: [f32; 2] = [screen_w, screen_h];
        self.globals_buffers[frame].write(bytemuck::cast_slice(&globals));

        let MenuMesh {
            vertices,
            ops: draw_ops,
        } = mesh;

        if draw_ops.is_empty() {
            return vertex_base;
        }

        let slot = &mut self.vertex_slots[frame];
        // The first draw of a frame runs after the slot's fence, so buffers
        // replaced last time round are no longer in use.
        if vertex_base == 0 && !slot.retired.is_empty() {
            slot.free_retired(device);
        }
        let end = vertex_base as usize + vertices.len();
        if end > slot.capacity {
            let grown = VertexSlot::new(device, end.max(slot.capacity * 2));
            let old = std::mem::replace(slot, grown);
            slot.retired = old.retired;
            slot.retired.push(old.buffer);
        }
        slot.buffer.write_at(
            vertex_base as usize * VERTEX_SIZE,
            bytemuck::cast_slice(&vertices),
        );
        let vertex_buffer = slot.buffer.handle();

        let default_scissor = rhi::Rect::covering(rhi::Extent {
            width: screen_w as u32,
            height: screen_h as u32,
        });

        if let Some(core_gui) = &mut self.core_gui {
            if vertex_base == 0 {
                core_gui.begin_frame(device, frame);
            }
            let f = self.core_gui_frame;
            core_gui.write_blocks(
                frame,
                &core_gui::GuiFrame {
                    screen: [screen_w, screen_h],
                    gui_scale: f.gui_scale,
                    game_time: f.game_time,
                    menu_blur_radius: f.menu_blur_radius,
                    camera_block: f.camera_block,
                    camera_offset: f.camera_offset,
                },
            );
            core_gui.set_sources(
                frame,
                &[
                    self.mc_font.texture.handle(),
                    self.mc_font_color.texture.handle(),
                    self.sprite.texture.handle(),
                ],
            );
            self.draw_ops_with_core_gui(
                device,
                pass,
                frame,
                &vertices,
                &draw_ops,
                vertex_base,
                vertex_buffer,
                default_scissor,
            );
            return end as u32;
        }

        let pipeline_for = |blend: OverlayBlend| self.pipelines[blend as usize];
        // Bind groups and vertex buffer stay valid across pipeline switches
        // (the pipelines share the layout).
        let mut bound_blend = draw_ops[0].blend;
        pass.set_pipeline(&pipeline_for(bound_blend));
        pass.set_bind_groups(0, &[self.globals_sets[frame], self.tex_set]);
        pass.set_vertex_buffer(0, vertex_buffer);
        for op in &draw_ops {
            if bound_blend != op.blend {
                pass.set_pipeline(&pipeline_for(op.blend));
                bound_blend = op.blend;
            }
            let rect = if let Some(s) = op.scissor {
                rhi::Rect {
                    x: s[0] as u32,
                    y: s[1] as u32,
                    width: s[2] as u32,
                    height: s[3] as u32,
                }
            } else {
                default_scissor
            };
            pass.set_scissor_rect(rect);
            pass.draw(op.count, 1, vertex_base + op.start, 0);
        }
        pass.set_scissor_rect(default_scissor);
        end as u32
    }

    /// [`Self::draw_prepared`]'s draws with a pack's core GUI shaders: each
    /// op's runs of quads one of them draws (glyphs from one font page,
    /// fills, sprites) go through it in vanilla's format, the rest through
    /// the overlay as usual, in the same order.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_ops_with_core_gui(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        vertices: &[Vertex],
        draw_ops: &[DrawOp],
        vertex_base: u32,
        vertex_buffer: rhi::backend::BufferHandle,
        default_scissor: rhi::Rect,
    ) {
        let Some(core_gui) = &mut self.core_gui else {
            return;
        };
        let pages = [
            (
                self.mc_font.texture.handle(),
                self.mc_font.sampler,
                rhi::TextureFormat::R8Unorm,
            ),
            (
                self.mc_font_color.texture.handle(),
                self.mc_font_color.sampler,
                rhi::TextureFormat::Rgba8Unorm,
            ),
        ];
        let sprites = core_gui::CoreTexture {
            texture: self.sprite.texture.handle(),
            layer: None,
            sampler: self.sprite.sampler,
        };
        let drawn: Vec<core_gui::CoreDraw> = core_gui::CoreDraw::ALL
            .into_iter()
            .filter(|&d| core_gui.draws(d))
            .collect();
        // What a quad starting at `v` draws through the pack, if anything.
        let classify = |v: &Vertex,
                        blend: OverlayBlend|
         -> Option<(core_gui::CoreDraw, core_gui::CoreTexture)> {
            let (draw, texture) = if is_glyph(v) {
                let colored = v.mode == GLYPH_COLORED;
                let (texture, sampler, format) = pages[usize::from(colored)];
                let texture = core_gui::CoreTexture {
                    texture,
                    layer: Some((v.rect_size[0] as u32, format)),
                    sampler,
                };
                (core_gui::CoreDraw::Text { colored }, texture)
            } else if v.mode == FILL_MODE && blend == OverlayBlend::Over {
                (core_gui::CoreDraw::Fill, sprites)
            } else if v.mode == SPRITE_MODE && blend != OverlayBlend::Vignette {
                let invert = blend == OverlayBlend::Invert;
                (core_gui::CoreDraw::Sprite { invert }, sprites)
            } else {
                return None;
            };
            drawn.contains(&draw).then_some((draw, texture))
        };
        let scale = self.core_gui_frame.gui_scale.max(1.0);
        let mut bound: Option<OverlayBlend> = None;
        let mut core_vertices = Vec::new();
        for op in draw_ops {
            let rect = if let Some(s) = op.scissor {
                rhi::Rect {
                    x: s[0] as u32,
                    y: s[1] as u32,
                    width: s[2] as u32,
                    height: s[3] as u32,
                }
            } else {
                default_scissor
            };
            pass.set_scissor_rect(rect);
            let draw_overlay = |pass: &mut rhi::backend::RenderPassEncoder,
                                bound: &mut Option<OverlayBlend>,
                                from: u32,
                                to: u32| {
                if to <= from {
                    return;
                }
                if *bound != Some(op.blend) {
                    pass.set_pipeline(&self.pipelines[op.blend as usize]);
                    pass.set_bind_groups(0, &[self.globals_sets[frame], self.tex_set]);
                    pass.set_vertex_buffer(0, vertex_buffer);
                    *bound = Some(op.blend);
                }
                pass.draw(to - from, 1, vertex_base + from, 0);
            };
            let end = op.start + op.count;
            let (mut i, mut segment) = (op.start, op.start);
            // Every overlay primitive is a quad of six vertices.
            while i + 6 <= end {
                let Some(kind) = classify(&vertices[i as usize], op.blend) else {
                    i += 6;
                    continue;
                };
                draw_overlay(pass, &mut bound, segment, i);
                let run = i;
                while i + 6 <= end
                    && classify(&vertices[i as usize], op.blend)
                        .is_some_and(|(d, t)| d == kind.0 && t.same(&kind.1))
                {
                    i += 6;
                }
                core_vertices.clear();
                core_quad_vertices(
                    kind.0,
                    &vertices[run as usize..i as usize],
                    scale,
                    &mut core_vertices,
                );
                core_gui.draw(device, pass, frame, kind.0, kind.1, &core_vertices);
                bound = None;
                segment = i;
            }
            draw_overlay(pass, &mut bound, segment, end);
        }
        pass.set_scissor_rect(default_scissor);
    }

    pub fn set_item_atlas(
        &mut self,
        device: &rhi::backend::Device,
        texture: rhi::backend::TextureHandle,
        sampler: rhi::backend::Sampler,
    ) {
        self.set_texture(device, 2, texture, sampler);
    }

    pub fn set_blur_texture(
        &mut self,
        device: &rhi::backend::Device,
        texture: rhi::backend::TextureHandle,
        sampler: rhi::backend::Sampler,
    ) {
        self.set_texture(device, 4, texture, sampler);
    }

    /// Eternal: [`Self::set_blur_texture`] while frames in flight may still
    /// use the group, as the post targets are made and freed; the old group
    /// is retired.
    pub fn set_blur_texture_retiring(
        &mut self,
        device: &rhi::backend::Device,
        texture: rhi::backend::TextureHandle,
        sampler: rhi::backend::Sampler,
        retired: &mut util::Retired,
    ) {
        self.tex_slots[4] = (texture, sampler);
        self.rebind_textures_retiring(device, retired);
    }

    pub(super) fn set_texture(
        &mut self,
        device: &rhi::backend::Device,
        slot: usize,
        texture: rhi::backend::TextureHandle,
        sampler: rhi::backend::Sampler,
    ) {
        self.tex_slots[slot] = (texture, sampler);
        self.rebind_textures(device);
    }

    /// Eternal: [`Self::rebind_textures`] for a group frames in flight may
    /// still use; the old one is retired.
    pub(super) fn rebind_textures_retiring(
        &mut self,
        device: &rhi::backend::Device,
        retired: &mut util::Retired,
    ) {
        let group =
            device.create_bind_group(self.tex_layout, &texture_slot_bindings(&self.tex_slots));
        let old = std::mem::replace(&mut self.tex_set, group);
        retired.defer(move |device| old.destroy(device));
    }

    /// Eternal: [`Self::set_item_atlas`] for a swap mid-frame; the old group
    /// is retired.
    pub fn set_item_atlas_retiring(
        &mut self,
        device: &rhi::backend::Device,
        texture: rhi::backend::TextureHandle,
        sampler: rhi::backend::Sampler,
        retired: &mut util::Retired,
    ) {
        self.tex_slots[2] = (texture, sampler);
        self.rebind_textures_retiring(device, retired);
    }

    pub(super) fn rebind_textures(&mut self, device: &rhi::backend::Device) {
        self.tex_set.replace(
            device,
            self.tex_layout,
            &texture_slot_bindings(&self.tex_slots),
        );
    }

    /// Consumes the fonts prepared before activation, without resolving them
    /// again. Missing content clears the logo; I/O/decode errors retain the
    /// last good pixels and atlas without rolling back the already-active
    /// resource view.
    pub fn reload_resource_images(
        &mut self,
        resources: &dyn ResourceManager,
        device: &rhi::backend::Device,
        prepared: PreparedFontAtlas,
    ) {
        let PreparedFontAtlas { atlas, image: font } = prepared;
        device.wait_idle();
        let font_texture = util::create_sampled_texture(
            device,
            "menu_font_atlas",
            &font.pixels,
            font.width,
            font.height,
        );
        if self.tex_slots[4].0 == self.font.texture.handle() {
            self.tex_slots[4] = (font_texture.handle(), self.font.sampler);
        }
        self.tex_slots[0] = (font_texture.handle(), self.font.sampler);
        self.geometry.atlas = atlas;

        let (overlay, overlay_uvs) = build_camera_overlay_texture(resources);
        let overlay_texture = util::create_sampled_texture(
            device,
            "camera_overlay",
            &overlay.pixels,
            overlay.width,
            overlay.height,
        );
        self.geometry.overlay_uvs = overlay_uvs;
        self.tex_slots[6] = (overlay_texture.handle(), self.overlay.sampler);
        let (pixels, width, height) = load_overlay_rgba(resources, &UNDERWATER_TEXTURE);
        let underwater_texture =
            util::create_sampled_texture(device, "underwater_overlay", &pixels, width, height);
        self.tex_slots[7] = (underwater_texture.handle(), self.underwater.sampler);
        self.rebind_textures(device);
        std::mem::replace(&mut self.font.texture, font_texture).destroy(device);
        std::mem::replace(&mut self.overlay.texture, overlay_texture).destroy(device);
        std::mem::replace(&mut self.underwater.texture, underwater_texture).destroy(device);

        let pomme_logo = match load_pomme_logo(resources) {
            Ok(logo) => logo,
            Err(error) => {
                tracing::warn!(%error, id = %POMME_ICON, "Failed to load Pomme logo; retaining the last good image and atlas");
                return;
            }
        };
        let (atlas, sprites) = build_sprite_atlas(resources, pomme_logo.as_ref());
        self.publish_sprite_atlas(device, atlas, sprites);
        self.pomme_logo = pomme_logo;
        self.reload_core_shaders(resources, device);
    }

    /// Eternal: (re)loads a resource pack's core shaders after a resource
    /// reload; the device is idle.
    pub(super) fn reload_core_shaders(
        &mut self,
        resources: &dyn ResourceManager,
        device: &rhi::backend::Device,
    ) {
        if let Some(old) = self.core_gui.take() {
            old.destroy(device);
        }
        self.core_gui = core_gui::CoreGui::load(device, self.targets, resources);
    }

    /// Eternal: the GUI scale, time and camera a pack's core shaders read
    /// this frame.
    pub fn set_core_gui(&mut self, frame: CoreGuiFrame) {
        self.core_gui_frame = frame;
    }

    /// Eternal: the game time a pack's core shaders read this frame.
    pub fn core_game_time(&self) -> f32 {
        self.core_gui_frame.game_time
    }

    /// Rebuilds the sprite atlas alone, keeping the current logo, for sprites
    /// whose files a theme switch brought in.
    pub fn reload_sprite_atlas(
        &mut self,
        resources: &dyn ResourceManager,
        device: &rhi::backend::Device,
    ) {
        let (atlas, sprites) = build_sprite_atlas(resources, self.pomme_logo.as_ref());
        self.publish_sprite_atlas(device, atlas, sprites);
    }

    pub(super) fn publish_sprite_atlas(
        &mut self,
        device: &rhi::backend::Device,
        atlas: SpriteAtlas,
        sprites: AtlasImage,
    ) {
        device.wait_idle();
        std::mem::replace(&mut self.sprite.texture, sprite_texture(device, &sprites))
            .destroy(device);
        self.geometry.sprite_atlas = atlas;
        let (texture, sampler) = self.sprite.slot();
        self.set_texture(device, 1, texture, sampler);
    }

    pub fn update_favicon_atlas(
        &mut self,
        device: &rhi::backend::Device,
        favicons: &[(String, Vec<u8>, u32)],
        retired: &mut util::Retired,
        uploads: &mut util::TextureUploads,
    ) {
        if favicons.is_empty() {
            return;
        }

        // Eternal: cells as big as the biggest picture (Modrinth's gallery
        // shots are 256); servers' 64px favicons keep 64.
        let icon_size = favicons
            .iter()
            .map(|f| f.2)
            .max()
            .unwrap_or(64)
            .clamp(64, 256);
        let cols = (favicons.len() as f32).sqrt().ceil() as u32;
        let rows = (favicons.len() as u32).div_ceil(cols);
        let atlas_w = cols * icon_size;
        let atlas_h = rows * icon_size;
        let mut pixels = vec![0u8; (atlas_w * atlas_h * 4) as usize];
        let mut regions = std::collections::HashMap::new();

        for (i, (addr, rgba, src_size)) in favicons.iter().enumerate() {
            let col = i as u32 % cols;
            let row = i as u32 / cols;
            let dst_x = col * icon_size;
            let dst_y = row * icon_size;

            for py in 0..icon_size {
                for px in 0..icon_size {
                    let sx = (px * src_size / icon_size).min(src_size - 1);
                    let sy = (py * src_size / icon_size).min(src_size - 1);
                    let src_off = ((sy * src_size + sx) * 4) as usize;
                    let dst_off = (((dst_y + py) * atlas_w + dst_x + px) * 4) as usize;
                    if src_off + 3 < rgba.len() && dst_off + 3 < pixels.len() {
                        pixels[dst_off..dst_off + 4].copy_from_slice(&rgba[src_off..src_off + 4]);
                    }
                }
            }

            let u0 = dst_x as f32 / atlas_w as f32;
            let v0 = dst_y as f32 / atlas_h as f32;
            let u1 = (dst_x + icon_size) as f32 / atlas_w as f32;
            let v1 = (dst_y + icon_size) as f32 / atlas_h as f32;
            regions.insert(addr.clone(), [u0, v0, u1, v1]);
        }

        // Eternal: a new atlas and texture set, the old pair freed once no
        // frame in flight reads them, in place of `wait_idle` (which stalled
        // the frame every time a face or favicon arrived). The pixels go up
        // on the next frame's command buffer, not by a submit that waits for
        // the GPU (a skin arriving with the tab list open rebuilds it).
        let texture = rhi::backend::Texture::new(
            device,
            &util::sampled_texture_desc("favicon_atlas", atlas_w, atlas_h),
        );
        uploads.queue_new(texture.handle(), pixels, atlas_w, atlas_h);
        let old_texture = std::mem::replace(&mut self.favicon.texture, texture);
        self.geometry.favicon_regions = regions;
        self.favicon_atlas_size = atlas_w;

        self.tex_slots[5] = self.favicon.slot();
        let new_set =
            device.create_bind_group(self.tex_layout, &texture_slot_bindings(&self.tex_slots));
        let old_set = std::mem::replace(&mut self.tex_set, new_set);
        retired.retire(old_texture, old_set);
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        for pipeline in &mut self.pipelines {
            pipeline.destroy(device);
        }
        self.pipelines = create_pipelines(device, targets, self.pipeline_layout);
        self.targets = targets;
        if let Some(core_gui) = &mut self.core_gui {
            core_gui.recreate_pipelines(device, targets);
        }
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.globals_buffers);

        for slot in self.vertex_slots.drain(..) {
            slot.destroy(device);
        }
        for staging in self.glyph_staging.drain(..) {
            staging.destroy(device);
        }

        for res in [
            &mut self.font,
            &mut self.sprite,
            &mut self.item_placeholder,
            &mut self.favicon,
            &mut self.overlay,
            &mut self.underwater,
            &mut self.mc_font,
            &mut self.mc_font_color,
        ] {
            destroy_texture_resources(device, res);
        }

        for pipeline in &mut self.pipelines {
            pipeline.destroy(device);
        }
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.globals_sets.drain(..));
        self.tex_set.destroy(device);
        self.globals_layout.destroy(device);
        self.tex_layout.destroy(device);
        if let Some(core_gui) = self.core_gui.take() {
            core_gui.destroy(device);
        }
    }
}
