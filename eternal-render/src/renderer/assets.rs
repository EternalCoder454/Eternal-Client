//! Vanilla world and menu passes, and asset and font reloads.

#[allow(unused_imports)]
use super::*;

impl Renderer {
    #[allow(clippy::too_many_arguments)]
    pub fn render_world(
        &mut self,
        block_render: BlockRenderView<'_>,
        window: &Window,
        hide_cursor: bool,
        overlay: Vec<MenuElement>,
        swing_progress: [f32; 2],
        use_anim: [Option<UseAnim>; 2],
        held_items: [Option<pomme_item::ItemStackData>; 2],
        item_uses: [Option<ItemUse>; 2],
        main_hand_right: bool,
        hand_light: LightLevels,
        shown_hands: HandRenderSelection,
        player_team_color: Option<u32>,
        render_first_person_hand: bool,
        destroy_info: Vec<(BlockPos, u32, BlockState)>, // Eternal: every breaker's
        block_outline: Option<(glam::DVec3, &'static [LocalBox])>,
        show_chunk_borders: bool,
        mut sky: SkyState,
        shadows: ShadowScene<'_>,
        moving_blocks: &[MovingBlockRender],
        entities: &[EntityRenderInfo],
        // Eternal: the frame's own list, which the mobs' held items and block
        // layers are pushed onto rather than a copy of it.
        item_entities: &mut Vec<pipelines::item_entity::ItemRenderInfo>,
        block_entities: BlockEntityList<'_>,
        particles: &[ParticleQuad],
        nameplates: &[NameplateRenderInfo],
        signs: &[SignRenderInfo],
        weather: &[WeatherColumn],
        world_border: &eternal_game::world::border::BorderRenderState,
        cloud_mode: CloudMode,
        render_distance: u32,
        distant_terrain: u32,
        player_preview: Option<PlayerPreview>,
        book_preview: Option<BookPreview>,
        entity_preview: Option<EntityPreview>,
        eyes_in_water: bool,
    ) -> Result<(), RendererError> {
        // Refresh the far plane before this frame's view/projection and fog.
        self.camera.set_render_distance(render_distance);
        let hands_held = held_items.each_ref().map(Option::is_some);
        let held_maps = held_items
            .each_ref()
            .map(|stack| stack.as_ref().and_then(eternal_game::world::map::map_id));
        let hands = PlayerHands {
            stacks: &held_items,
            uses: item_uses,
            main_hand_right,
            team_color: player_team_color,
        };
        let preview_items = player_preview
            .is_some()
            .then(|| self.player_hand_items(&hands, false));
        let held_items = self.player_hand_items(&hands, true);
        eternal_core::slow_frames::lap_render("rw/hand_items");
        self.entity_renderer.begin_frame();
        self.with_mob_layers(block_render, item_entities, entities, render_distance);
        let item_entities = &**item_entities;
        eternal_core::slow_frames::lap_render("rw/mob_layers");
        let entity_preview = entity_preview.map(|preview| self.with_preview_hands(preview));
        sky.fog_color =
            fog::frame_fog_color(&sky, self.camera.forward(), render_distance, eyes_in_water);
        // Vanilla clears to the fog colour, which shows below the sky disc's
        // rim (underwater, in lava or snow, that environment's colour).
        let [r, g, b] = sky.fog_color.to_array();
        self.render_frame(
            window,
            hide_cursor,
            [r, g, b, 1.0],
            RenderMode::World {
                block_render,
                overlay,
                swing_progress,
                use_anim,
                held_items,
                preview_items,
                hands_held,
                held_maps,
                main_hand_right,
                hand_light,
                shown_hands,
                player_team_color,
                render_first_person_hand,
                destroy_info,
                block_outline,
                show_chunk_borders,
                sky,
                shadows,
                moving_blocks,
                entities,
                item_entities,
                block_entities,
                particles,
                nameplates,
                signs,
                weather,
                world_border,
                cloud_mode,
                render_distance,
                distant_terrain,
                player_preview,
                book_preview,
                entity_preview,
                eyes_in_water,
            },
        )
    }

    /// `preview` with the items its entity holds (`ItemInHandLayer`), posed
    /// in the box.
    pub(super) fn with_preview_hands(&mut self, preview: EntityPreview) -> EntityPreviewDraw {
        let poses = self
            .entity_renderer
            .hand_poses(&preview.info, glam::DVec3::ZERO);
        let hands = poses
            .into_iter()
            .flat_map(|poses| poses.into_iter().zip(preview.info.held_items.iter()))
            .enumerate()
            .filter_map(|(arm, (hand, held))| {
                let context = third_person_context(arm == 0);
                Some((
                    self.held_item(held.as_ref()?, &context, None)?,
                    arm == 0,
                    hand,
                ))
            })
            .collect();
        EntityPreviewDraw { preview, hands }
    }

    pub fn render_menu(
        &mut self,
        window: &Window,
        scroll: f32,
        elements: Vec<MenuElement>,
        cursor: (f32, f32),
        skin: Option<MenuSkin>,
    ) -> Result<(), RendererError> {
        self.render_frame(
            window,
            false,
            [0.0, 0.0, 0.0, 1.0],
            RenderMode::MainMenu {
                scroll,
                elements,
                cursor,
                skin,
            },
        )
    }

    pub fn prepare_resources(
        resources: &dyn ResourceManager,
    ) -> std::io::Result<PreparedResources> {
        Self::prepare_resource_inputs(resources).map(ResourceInputs::build)
    }

    /// Eternal: the half of [`Self::prepare_resources`] that reads the view
    /// (fast); [`ResourceInputs::build`] is the rest and may run on a worker.
    pub fn prepare_resource_inputs(
        resources: &dyn ResourceManager,
    ) -> std::io::Result<ResourceInputs> {
        async_reload::inputs(resources)
    }

    /// Can't fail, so a caller that already retired chunk geometry always gets
    /// it rebuilt.
    pub fn reload_assets(&mut self, font_sources: FontSources<'_>, prepared: PreparedResources) {
        let resources = font_sources.resources;
        let PreparedResources {
            menu_fonts,
            render_assets,
            model_inputs,
            atlas,
        } = prepared;
        // Eternal: each step's time, logged once, to see what holds the
        // frame up.
        let mut lap = Lap::new();
        self.ctx.device.wait_idle();
        lap.mark("idle");

        self.render_assets = Arc::new(render_assets);

        self.item_entity_pipeline.clear_meshes(&self.ctx.device);
        // Eternal: its meshes and models are gone.
        self.held_memo.clear();
        // Eternal: custom animations stop; the new textures start theirs.
        custom_anim::clear(&self.ctx.device);
        self.atlas.destroy(&self.ctx.device);
        // Eternal: a sheet too big for the GPU's memory (a server pack's on a
        // small card) leaves the game running with every sprite drawn as the
        // missing texture, and says why, rather than ending it.
        // TODO: roll back to the default packs instead, as
        // `Minecraft.clearResourcePacksOnError` does.
        self.atlas = match TextureAtlas::upload(&self.ctx.device, atlas) {
            Ok(atlas) => atlas,
            Err(error) => {
                tracing::error!(
                    "The resource packs' textures don't fit in video memory ({error}); \
                     drawing them as missing textures"
                );
                self.resource_warning = Some(
                    "Not enough video memory for these resource packs' textures; \
                     they show as missing textures. Try fewer or smaller packs."
                        .into(),
                );
                let inputs = chunk::atlas::AtlasInputs::prepare(resources)
                    .expect("the packs' textures read a moment ago");
                let placeholder = TextureAtlas::build_cpu(
                    &inputs,
                    &Default::default(),
                    &Default::default(),
                    None,
                );
                TextureAtlas::upload(&self.ctx.device, placeholder)
                    .expect("the placeholder sheet, a few kilobytes")
            }
        };
        lap.mark("atlas");

        self.chunk_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        self.item_entity_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        self.gui_item_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        self.held_item_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        self.held_item_pipeline.reload_display(&model_inputs);
        self.particle_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        self.custom_geometry_pipeline
            .rebind_atlas(&self.ctx.device, &self.atlas);
        // The pack binds the old atlas; it rebuilds on the next frame.
        if let Some((_, pack)) = &mut self.shader_pack
            && let Some(mut pack) = pack.take()
        {
            pack.destroy(&self.ctx.device);
        }
        lap.mark("rebind");
        self.entity_renderer
            .reload_armor_assets(&self.ctx.device, resources);
        lap.mark("armor");

        self.reload_fixed_assets(resources, menu_fonts, &mut lap);
        self.reload_glint(resources);
        lap.mark("glint");

        self.reload_fonts(font_sources);
        lap.mark("fonts");

        warm_item_meshes(
            &self.ctx.device,
            &mut self.item_entity_pipeline,
            &self.atlas.uv_map,
            &self.render_assets,
        );

        // GUI item slots cache fully rendered pixels. Releasing their keys is
        // enough: reused slots are marked stale and cleared before rebaking.
        self.gui_item_atlas.invalidate_all();
        lap.mark("items");

        tracing::info!("Assets reloaded: {lap}");
    }

    /// The caller has made the device idle and retired atlas-dependent draws.
    pub(super) fn reload_fixed_assets(
        &mut self,
        resources: &dyn ResourceManager,
        menu_fonts: PreparedFontAtlas,
        lap: &mut Lap,
    ) {
        let device = &self.ctx.device;
        let targets = self.swapchain.targets();
        self.sky_pipeline.destroy(device);
        self.sky_pipeline = SkyPipeline::new(device, targets, resources);
        self.weather_pipeline.destroy(device);
        self.weather_pipeline = WeatherPipeline::new(device, targets, resources, &self.lightmap);
        self.world_border_pipeline.destroy(device);
        self.world_border_pipeline =
            pipelines::world_border::WorldBorderPipeline::new(device, targets, resources);
        self.custom_geometry_pipeline
            .reload_textures(device, resources);
        self.map_pipeline.reload_textures(device, resources);
        lap.mark("sky/weather/border/geometry/maps");
        self.cloud_pipeline.destroy(device);
        self.cloud_pipeline = CloudPipeline::new(device, targets, resources);
        self.block_overlay_pipeline.destroy(device);
        self.block_overlay_pipeline = BlockOverlayPipeline::new(device, targets, resources);
        // Eternal: placed heads keep the skins that were downloaded.
        let head_skins = self.block_entity_pipeline.take_head_skins();
        self.block_entity_pipeline.destroy(device);
        self.block_entity_pipeline =
            BlockEntityPipeline::new(device, targets, resources, &self.lightmap);
        self.block_entity_pipeline.restore_head_skins(head_skins);
        lap.mark("clouds/overlay/block entities");
        self.entity_shadow_pipeline.destroy(device);
        self.entity_shadow_pipeline = EntityShadowPipeline::new(device, targets, resources);
        self.book_preview.destroy(device);
        self.book_preview = BookPreviewPipeline::new(device, targets, resources);
        lap.mark("shadow/book");
        self.entity_renderer.reload_textures(device, resources);
        lap.mark("entity textures");
        self.panorama_pipeline.replace_faces(
            device,
            pipelines::panorama::resolve_panorama_faces(resources),
        );
        lap.mark("panorama");
        self.menu_pipeline
            .reload_resource_images(resources, device, menu_fonts);
        lap.mark("menu images");
        self.item_entity_pipeline
            .reload_core_shaders(device, resources);
        self.held_item_pipeline
            .reload_core_shaders(device, resources);
        // Eternal: MineTanki's `rendertype_lines` leaves the outline of the
        // block the camera is in unexpanded, so it shows nothing.
        self.core_lines_hide_camera_block =
            pipelines::core_gui::overridden(resources, "rendertype_lines");
        if !self.hand_pipeline.has_profile_skin() {
            self.show_default_skin(resources);
        }
        lap.mark("core shaders/skin");
    }

    /// A theme switch: theme packs only alias the panorama faces, and the
    /// Bedrock title sprites may have arrived with it, so nothing else that was
    /// built from the view changes.
    pub fn reload_theme_assets(&mut self, resources: &dyn ResourceManager) {
        let device = &self.ctx.device;
        self.panorama_pipeline.reload_cubemap(
            device,
            pipelines::panorama::resolve_panorama_faces(resources),
        );
        self.menu_pipeline.reload_sprite_atlas(resources, device);
    }

    /// Vanilla `FontManager.updateOptions`: only the font sets change.
    pub fn reload_fonts(&mut self, font_sources: FontSources<'_>) {
        self.font_options = font_sources.options;
        // Eternal: the old font textures are retired, not waited out.
        if let Err(error) = self.menu_pipeline.reload_minecraft_fonts(
            &self.ctx.device,
            font_sources,
            &mut self.retired,
        ) {
            tracing::warn!("Keeping previous Minecraft fonts after reload failure: {error}");
        }
        self.world_text_pipeline.rebind_font_retiring(
            &self.ctx.device,
            self.menu_pipeline.mc_font_texture(),
            self.menu_pipeline.mc_font_color_texture(),
            self.menu_pipeline.mc_font_sampler(),
            &mut self.retired,
        );
    }
}

/// Eternal: the time each step of a reload took, for one log line.
pub(super) struct Lap {
    last: std::time::Instant,
    steps: Vec<(&'static str, f32)>,
}

impl Lap {
    fn new() -> Self {
        Self {
            last: std::time::Instant::now(),
            steps: Vec::new(),
        }
    }

    fn mark(&mut self, step: &'static str) {
        let now = std::time::Instant::now();
        self.steps
            .push((step, (now - self.last).as_secs_f32() * 1000.0));
        self.last = now;
    }
}

impl std::fmt::Display for Lap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let total: f32 = self.steps.iter().map(|(_, ms)| ms).sum();
        write!(f, "{total:.0} ms")?;
        for (step, ms) in &self.steps {
            write!(f, ", {step} {ms:.0}")?;
        }
        Ok(())
    }
}
