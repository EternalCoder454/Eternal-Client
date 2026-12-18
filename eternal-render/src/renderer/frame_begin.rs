//! Frame begin and finish.

#[allow(unused_imports)]
use super::*;

impl Renderer {
    /// Brings up the GPU and the splash, and starts loading the block models
    /// and atlas images on another thread; [`Self::finish`] builds the rest.
    pub fn begin(
        window: &Window,
        resources: &dyn ResourceManager,
        font_sources: FontSources<'_>,
        use_vanilla_cache: bool,
        cache_dir: &Path,
        vsync: vsync_mode::VsyncMode,
    ) -> Result<RendererBoot, RendererError> {
        // The first frame goes up before the resource scans below.
        let mut screen = boot::BootScreen::new(window, resources, font_sources, vsync)?;
        let _ = screen.draw(0.0, "Loading block models...");
        let model_inputs = Arc::new(
            eternal_game::world::block::model::ModelInputs::prepare(resources).map_err(
                |error| RendererError::Atlas(format!("prepare model resources: {error}")),
            )?,
        );
        let atlas_inputs = chunk::atlas::AtlasInputs::prepare(resources)
            .map_err(|error| RendererError::Atlas(format!("prepare texture resources: {error}")))?;
        let progress = Arc::new(LoadProgress::default());
        let loaded = {
            let model_inputs = Arc::clone(&model_inputs);
            let cache_dir = cache_dir.to_path_buf();
            let progress = Arc::clone(&progress);
            std::thread::spawn(move || {
                let render_assets = BlockRenderAssets::load(
                    &model_inputs,
                    Some(&cache_dir),
                    use_vanilla_cache,
                    Some(&progress),
                );
                let (texture_names, generated_item_textures) =
                    chunk::atlas::atlas_texture_names(&render_assets);
                let atlas = TextureAtlas::build_cpu(
                    &atlas_inputs,
                    &texture_names,
                    &generated_item_textures,
                    Some(&progress),
                );
                (render_assets, atlas)
            })
        };

        let mut boot = RendererBoot {
            screen,
            loaded,
            model_inputs,
            progress,
            shown: 0.0,
        };
        boot.draw_splash();
        Ok(boot)
    }

    /// The renderer `boot` started, waiting for its loading thread if it isn't
    /// done yet.
    pub fn finish(
        boot: RendererBoot,
        font_sources: FontSources<'_>,
        game_dir: &Path,
    ) -> Result<Self, RendererError> {
        let FontSources {
            resources,
            options: font_options,
        } = font_sources;
        let RendererBoot {
            screen,
            loaded,
            model_inputs,
            ..
        } = boot;
        let vsync = screen.vsync();
        let boot::BootParts {
            ctx,
            swapchain: swapchain_state,
            mut frames,
            menu: mut menu_pipeline,
        } = screen.into_parts();
        // The swapchain may pick the surface's `current_extent` rather than the
        // requested size; track that actual extent so layout matches rendering.
        let swapchain_extent = swapchain_state.extent;

        let sw = swapchain_extent.width as f32;
        let sh = swapchain_extent.height as f32;

        let mut splash = |menu: &mut MenuOverlayPipeline, progress: f32, status: &str| {
            let _ = Self::render_splash(
                &ctx,
                &swapchain_state,
                &mut frames,
                menu,
                sw,
                sh,
                progress,
                status,
            );
        };

        let camera = Camera::new(swapchain_state.extent.aspect_ratio());
        let (render_assets, atlas) = loaded.join().expect("loading thread panicked");
        let render_assets = Arc::new(render_assets);
        let atlas = TextureAtlas::upload(&ctx.device, atlas).map_err(RendererError::Atlas)?;

        splash(&mut menu_pipeline, 0.5, "Creating pipelines...");

        let lightmap = Lightmap::new(&ctx.device);
        let chunk_pipeline =
            ChunkPipeline::new(&ctx.device, swapchain_state.targets(), &atlas, &lightmap);

        let hand_pipeline =
            HandPipeline::new(&ctx.device, swapchain_state.targets(), resources, &lightmap);

        let block_overlay_pipeline =
            BlockOverlayPipeline::new(&ctx.device, swapchain_state.targets(), resources);
        let block_outline_pipeline =
            BlockOutlinePipeline::new(&ctx.device, swapchain_state.targets());

        splash(&mut menu_pipeline, 0.7, "Loading sky and panorama...");

        let sky_pipeline = SkyPipeline::new(&ctx.device, swapchain_state.targets(), resources);

        let weather_pipeline =
            WeatherPipeline::new(&ctx.device, swapchain_state.targets(), resources, &lightmap);
        let world_border_pipeline = pipelines::world_border::WorldBorderPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            resources,
        );
        let custom_geometry_pipeline = pipelines::custom_geometry::CustomGeometryPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            resources,
            &atlas,
            &lightmap,
        );
        let map_pipeline = pipelines::map::MapPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            resources,
            &lightmap,
        );

        let particle_pipeline =
            ParticlePipeline::new(&ctx.device, swapchain_state.targets(), &atlas, &lightmap);

        let cloud_pipeline = CloudPipeline::new(&ctx.device, swapchain_state.targets(), resources);

        let panorama_pipeline = PanoramaPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            pipelines::panorama::resolve_panorama_faces(resources),
        );

        splash(&mut menu_pipeline, 0.9, "Finalizing...");

        // Wide arms until the profile's skin (and its model flag) is fetched.
        let skin_preview = SkinPreviewPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            hand_pipeline.skin_texture(),
            hand_pipeline.skin_sampler(),
            false,
        );

        let book_preview =
            BookPreviewPipeline::new(&ctx.device, swapchain_state.targets(), resources);

        let entity_outline =
            EntityOutline::new(&ctx.device, swapchain_state.targets(), swapchain_extent);
        let world_scaler = world_scale::WorldScaler::new(&ctx.device, swapchain_state.targets());
        let post_effects =
            PostEffects::new(&ctx.device, swapchain_state.targets(), swapchain_extent);
        menu_pipeline.set_blur_texture(
            &ctx.device,
            post_effects.blurred_texture(),
            post_effects.blurred_sampler(),
        );

        let entity_renderer = EntityRenderer::new(
            &ctx.device,
            swapchain_state.targets(),
            resources,
            &lightmap,
            ctx.indirect_draw.multi_draw,
        );

        let moving_block_buffers = MovingBlockBuffers::new(&ctx.device);

        let entity_shadow_pipeline =
            EntityShadowPipeline::new(&ctx.device, swapchain_state.targets(), resources);

        let block_entity_pipeline =
            BlockEntityPipeline::new(&ctx.device, swapchain_state.targets(), resources, &lightmap);

        let chunk_border_pipeline = pipelines::chunk_borders::ChunkBorderPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
        );

        // Eternal: F3+B entity hitboxes.
        let hitbox_pipeline = pipelines::chunk_borders::ChunkBorderPipeline::with_capacity(
            &ctx.device,
            swapchain_state.targets(),
            eternal_game::entity::hitbox_debug::MAX_LINES * 2,
        );

        let chunk_buffers = ChunkBufferStore::new(&ctx.device, ctx.indirect_draw);

        let mut item_entity_pipeline = pipelines::item_entity::ItemEntityPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            &atlas,
            &lightmap,
        );

        let held_item_pipeline = pipelines::held_item::HeldItemPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            &atlas,
            &model_inputs,
            &lightmap,
        );

        splash(&mut menu_pipeline, 0.95, "Caching item meshes...");
        // After the last splash, which may grow the glyph atlases it binds.
        let world_text_pipeline = WorldTextPipeline::new(
            &ctx.device,
            swapchain_state.targets(),
            menu_pipeline.mc_font_texture(),
            menu_pipeline.mc_font_color_texture(),
            menu_pipeline.mc_font_sampler(),
            &lightmap,
        );

        let initial_slot_px =
            pipelines::gui_item_atlas::slot_px_for_screen(sw, sh, font_options.uniform);
        let gui_item_atlas = build_gui_item_atlas(&ctx.device, &mut menu_pipeline, initial_slot_px);

        let gui_item_pipeline = pipelines::gui_item::GuiItemPipeline::new(
            &ctx.device,
            gui_item_atlas.targets(),
            gui_item_atlas.atlas_px(),
            &atlas,
            &lightmap,
        );

        warm_item_meshes(
            &ctx.device,
            &mut item_entity_pipeline,
            &atlas.uv_map,
            &render_assets,
        );
        // Eternal: room for a stamp per pack pass with ETERNAL_PACK_STAMPS.
        let stamps = if pipelines::shaderpack::detail_stamps() {
            64
        } else {
            24
        };
        let gpu_timer = rhi::backend::GpuTimer::new(&ctx, stamps);

        Ok(Self {
            ctx,
            swapchain: swapchain_state,
            camera,
            render_assets,
            atlas,
            chunk_pipeline,
            lightmap,
            hand_pipeline,
            skin_parts: 0,
            inverse_arm_heights: [0.0; 2],
            block_overlay_pipeline,
            block_outline_pipeline,
            core_lines_hide_camera_block: false,
            sky_pipeline,
            panorama_pipeline,
            menu_pipeline,
            menu_blur_radius: crate::renderer::gui::DEFAULT_MENU_BACKGROUND_BLURRINESS,
            entity_outline,
            world_scaler,
            render_scale: 100,
            upscale_sharpening: false,
            post_effects,
            skin_preview,
            book_preview,
            entity_renderer,
            entity_shadow_pipeline,
            moving_block_buffers,
            block_entity_pipeline,
            shader_pack: None,
            pack_block_states: None,
            pack_compile: None,
            shader_pack_selected: None,
            pack_error: None,       // Eternal
            resource_warning: None, // Eternal
            pack_world: Default::default(),
            chunk_border_pipeline,
            hitbox_pipeline,
            item_entity_pipeline,
            held_item_pipeline,
            weather_pipeline,
            world_border_pipeline,
            custom_geometry_pipeline,
            map_pipeline,
            map_quads: Vec::new(),
            map_quads_spare: Vec::new(),
            held_map_arms: Vec::new(),
            custom_quads: (Vec::new(), 0.0),
            text_displays: Vec::new(),
            particle_pipeline,
            cloud_pipeline,
            world_text_pipeline,
            pack_drew_cracks: false,
            pack_drew_outline: false,
            pack_drew_clouds: false,
            held_memo: Default::default(),
            dynamic_lights: Default::default(),
            sign_layouts: Default::default(),
            gui_item_pipeline,
            gui_item_atlas,
            gui_item_scratch: Default::default(),
            font_options,
            chunk_buffers,
            distant: None,
            distant_columns: HashMap::new(),
            chunk_visibility: Arc::default(),
            frames,
            gpu_timer,
            screenshot: screenshot::ScreenshotCapture::new(game_dir.to_path_buf()),
            swapchain_dirty: false,
            minimized_idle: false,
            suspended: false,
            vsync,
            width: swapchain_extent.width,
            height: swapchain_extent.height,
            last_timings: RenderTimings::default(),
            default_skin: eternal_game::player::default_skin::STEVE,
            pending_skin: None,
            retired: util::Retired::default(),
            texture_uploads: util::TextureUploads::default(),
            glint_texture: None,
            local_fishing_hand: None,
        })
        .map(|mut renderer| {
            renderer.reload_glint(resources);
            renderer
        })
    }
}
