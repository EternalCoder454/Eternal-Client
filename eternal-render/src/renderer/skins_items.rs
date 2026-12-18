//! Player skins, heads, held items, maps and item and block models.

#[allow(unused_imports)]
use super::*;

impl Renderer {
    pub fn set_skin_parts(&mut self, parts: u8) {
        self.skin_parts = parts;
    }

    /// Eternal: the first-person hands' `inverseArmHeight`, main hand first
    /// (`player::hand_height`).
    pub fn set_inverse_arm_heights(&mut self, heights: [f32; 2]) {
        self.inverse_arm_heights = heights;
    }

    pub fn trigger_skin_swing(&mut self) {
        self.skin_preview.trigger_swing();
    }

    /// Shows the local player's default skin, then starts downloading their
    /// own when they have a profile: vanilla `SkinManager` fetches skins
    /// asynchronously too, drawing `DefaultPlayerSkin.get(uuid)` until then.
    // TODO: vanilla draws the skin of the profile the server sent, so an
    // offline-mode server shows the default skin of its offline uuid; this
    // shows the account's own skin everywhere.
    // TODO: the app should start this lookup and hand the result over, as it
    // does for other players' skins, so the renderer needs no runtime.
    pub fn load_player_skin(
        &mut self,
        user: &eternal_game::user::UserData,
        resources: &dyn ResourceManager,
        rt: &tokio::runtime::Runtime,
    ) {
        self.default_skin = eternal_game::player::default_skin::index(&user.uuid);
        self.pending_skin = None;
        self.show_default_skin(resources);
        if !user.has_profile {
            return;
        }
        let uuid = user.uuid;
        let uuid_str = uuid.to_string().replace('-', "");
        let (tx, rx) = std::sync::mpsc::channel();
        rt.spawn(async move {
            let _ = tx.send(fetch_skin_texture(&uuid_str).await);
        });
        self.pending_skin = Some((uuid, rx));
    }

    pub(super) fn show_default_skin(&mut self, resources: &dyn ResourceManager) {
        let slim = self.hand_pipeline.reload_default_skin(
            &self.ctx.device,
            resources,
            self.default_skin,
            &mut self.retired,
            &mut self.texture_uploads,
        );
        self.rebuild_skin_preview(slim);
    }

    /// Points the skin preview at the hand's skin, with its arm model. The
    /// old preview is retired, not waited out.
    pub(super) fn rebuild_skin_preview(&mut self, slim: bool) {
        let preview = SkinPreviewPipeline::new(
            &self.ctx.device,
            self.swapchain.targets(),
            self.hand_pipeline.skin_texture(),
            self.hand_pipeline.skin_sampler(),
            slim,
        );
        let mut old = std::mem::replace(&mut self.skin_preview, preview);
        self.retired.defer(move |device| old.destroy(device));
    }

    pub(super) fn apply_fetched_skin(&mut self) {
        let Some((uuid, rx)) = &self.pending_skin else {
            return;
        };
        let uuid = *uuid;
        let skin = match rx.try_recv() {
            Ok(skin) => skin,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("the skin download stopped".to_owned())
            }
        };
        self.pending_skin = None;
        match skin {
            Ok(skin) => {
                // Eternal: in-flight frames may still read the old skin, hand
                // mesh and preview; they are retired, not waited out.
                self.hand_pipeline.reload_skin(
                    &self.ctx.device,
                    &skin,
                    &mut self.retired,
                    &mut self.texture_uploads,
                );
                self.rebuild_skin_preview(skin.slim);
                self.update_player_entity_skin(&uuid, &skin);
            }
            Err(e) => tracing::warn!("Failed to load player skin: {e}"),
        }
    }

    pub fn update_player_entity_skin(&mut self, uuid: &uuid::Uuid, skin: &SkinData) {
        self.entity_renderer.update_player_skin(
            &self.ctx.device,
            uuid,
            skin,
            &mut self.retired,
            &mut self.texture_uploads,
        );
    }

    pub fn remove_player_entity_skin(&mut self, uuid: &uuid::Uuid) {
        self.entity_renderer
            .remove_player_skin(uuid, &mut self.retired);
    }

    pub fn clear_player_entity_skins(&mut self) {
        self.entity_renderer.clear_player_skins(&mut self.retired);
    }

    pub fn update_favicon_atlas(&mut self, favicons: &[(String, Vec<u8>, u32)]) {
        // Eternal: the old atlas is retired, not waited out.
        self.menu_pipeline.update_favicon_atlas(
            &self.ctx.device,
            favicons,
            &mut self.retired,
            &mut self.texture_uploads,
        );
    }

    /// Holds the skins player head items are drawn with, by head key.
    pub fn sync_head_skins<'a>(
        &mut self,
        heads: impl IntoIterator<Item = (&'a str, &'a [u8])>,
        invalidate_cached_items: bool,
    ) {
        // Eternal: the world's heads draw with the same skins.
        let heads: Vec<(&str, &[u8])> = heads.into_iter().collect();
        self.item_entity_pipeline.sync_head_skins(
            &self.ctx.device,
            heads.iter().copied(),
            &mut self.retired,
            &mut self.texture_uploads,
        );
        // Eternal: and so do the heads placed as blocks.
        self.block_entity_pipeline.sync_head_skins(
            &self.ctx.device,
            heads.iter().copied(),
            &mut self.retired,
            &mut self.texture_uploads,
        );
        self.gui_item_pipeline.sync_head_skins(
            &self.ctx.device,
            heads,
            &mut self.retired,
            &mut self.texture_uploads,
        );
        if invalidate_cached_items {
            self.gui_item_atlas.invalidate_all();
        }
    }

    /// Player faces reuse the string-keyed favicon atlas, which holds only
    /// the last upload; the menu sends faces and favicons together
    /// (`MainMenu::menu_atlas_images`).
    pub fn update_face_atlas(&mut self, faces: &[(String, Vec<u8>, u32)]) {
        self.update_favicon_atlas(faces);
    }

    /// The inline objects the menu text drew since the last call.
    pub fn drain_drawn_inline_objects(
        &mut self,
    ) -> std::collections::hash_map::Drain<'_, String, eternal_text::text_span::InlineObject> {
        self.menu_pipeline.geometry.drain_drawn_inline_objects()
    }

    /// Points an animated inline object at the frame showing now.
    pub fn set_inline_object_frame(&mut self, key: &str, frame_key: &str) {
        self.menu_pipeline
            .geometry
            .set_inline_object_frame(key, frame_key);
    }

    pub fn menu_text_width(&self, text: &str, scale: f32) -> f32 {
        self.menu_pipeline.geometry.text_width(text, scale)
    }

    /// The local player's main and offhand stacks, drawn in first or third
    /// person.
    pub(super) fn player_hand_items(
        &mut self,
        hands: &PlayerHands<'_>,
        first_person: bool,
    ) -> [Option<pipelines::held_item::HeldItemInfo>; 2] {
        [0, 1].map(|hand| {
            let main = hand == 0;
            let holder = ItemHolder {
                using: hands.uses[hand],
                selected: main,
                right_handed: hands.main_hand_right,
                fishing: self.local_fishing_hand == Some(hand),
            };
            let display = DisplayContext::hand(first_person, hands.main_hand_right == main);
            let context = ItemContext::new(display, Some(holder));
            self.held_item(hands.stacks[hand].as_ref()?, &context, hands.team_color)
        })
    }

    /// A stack to draw in `context`, its mesh loaded, or none for a stack
    /// that draws nothing; `team_color` is its holder's, for `team` tints.
    pub(super) fn held_item(
        &mut self,
        stack: &pomme_item::ItemStackData,
        context: &ItemContext,
        team_color: Option<u32>,
    ) -> Option<pipelines::held_item::HeldItemInfo> {
        let resolved = self.render_assets.resolve_item(stack, context)?;
        let model = resolved.model;
        let item_tints = self
            .render_assets
            .item_tint_palette(&model, Some(stack), team_color);
        let has_3d_model = self.ensure_item_mesh(&model).is_block_model;
        // Eternal: a player head in the world draws with its owner's skin.
        let model = self.with_head_skin(stack, model);
        Some(pipelines::held_item::HeldItemInfo {
            display: resolved.display,
            model,
            item_tints,
            has_3d_model,
            charged_crossbow: eternal_game::player::interaction::is_charged_crossbow(stack),
            shield: stack.kind == pomme_registry::builtin::ItemKind::Shield,
            glint: pipelines::item_glint::has_foil(stack),
        })
    }

    /// Eternal: `items` as an owned list, made with room for `extra` more
    /// on its first push: `Cow::to_mut` copies the slice at its exact
    /// length, so every held item after it regrew (and copied) the list.
    fn owned_items<'b, 'c>(
        items: &'c mut std::borrow::Cow<'b, [pipelines::item_entity::ItemRenderInfo]>,
        extra: usize,
    ) -> &'c mut Vec<pipelines::item_entity::ItemRenderInfo> {
        if let std::borrow::Cow::Borrowed(slice) = items {
            let mut list = Vec::with_capacity(slice.len() + extra);
            list.extend_from_slice(slice);
            *items = std::borrow::Cow::Owned(list);
        }
        items.to_mut()
    }

    /// `item_entities` plus the items `entities` hold (vanilla
    /// `ItemInHandLayer`) and their block layers, which draw with them.
    // TODO: the holder's team colour for `team` tints.
    pub(super) fn with_mob_layers<'a>(
        &mut self,
        block_render: BlockRenderView<'_>,
        item_entities: &'a [pipelines::item_entity::ItemRenderInfo],
        entities: &[EntityRenderInfo],
        render_distance: u32,
    ) -> std::borrow::Cow<'a, [pipelines::item_entity::ItemRenderInfo]> {
        let anchor = self.camera_anchor();
        let mut items = std::borrow::Cow::Borrowed(item_entities);
        // Eternal: culled with the mob, as vanilla culls a mob's layers with
        // it: posing a hand or head is a whole pose of the mob, which an
        // off-screen holder spent every frame. Items draw only from the
        // camera, never into a shader pack's shadow.
        let frustum = self.camera.frustum_planes();
        let eye = self.camera_render_position();
        let cull_dist = super::entity_cull_distance(render_distance);
        // Eternal: every holder posed at once, on the posing threads, with
        // the camera's crowd and its hands; the layers below find each pose
        // in the memo.
        self.entity_renderer
            .pre_pose(entities, &frustum, eye, cull_dist, anchor);
        // Eternal: the player seen from their own eyes is passed for a shader
        // pack's shadow only; their body isn't drawn, so neither is what
        // they hold (the first-person hand draws that).
        let entity_count = entities.len();
        let entities = entities.iter().filter(move |info| {
            info.pack_shadow != pipelines::entity_renderer::PackShadow::FirstPersonPlayer
                && pipelines::entity_renderer::camera_may_draw(info, &frustum, eye, cull_dist)
        });
        for info in entities.clone() {
            let Some(block) = info
                .layer_block
                .and_then(|state| self.block_model(block_render, state))
            else {
                continue;
            };
            let (poses, overlay) = self.entity_renderer.block_layer_poses(info, anchor);
            for pose in poses {
                items
                    .to_mut()
                    .push(block.submit(pose, info.light, overlay, info.outline_color));
            }
        }
        // Eternal: each stack resolved once (`held_memo`), not every frame.
        let mut memo = std::mem::take(&mut self.held_memo);
        memo.begin_frame();
        let holders = entities
            .clone()
            .filter(|info| info.held_items.iter().any(Option::is_some));
        for info in holders {
            let Some(hands) = self.entity_renderer.posed_hands(info, anchor) else {
                continue;
            };
            for (arm, held) in info.held_items.iter().enumerate() {
                let Some(stack) = held else {
                    continue;
                };
                let mut context = third_person_context(arm == 0);
                // Eternal: the rod it fishes with draws cast.
                if let Some(holder) = &mut context.holder {
                    holder.fishing = info.fishing_arm.map(usize::from) == Some(arm);
                }
                let Some(item) = self.memo_held(&mut memo, stack, &context) else {
                    continue;
                };
                Self::owned_items(&mut items, entity_count).push(
                    pipelines::item_entity::ItemRenderInfo {
                        item_name: item.name,
                        outline_color: info.outline_color,
                        tints: item.tints,
                        model_matrix: hands[arm] * item.display,
                        light: info.light,
                        overlay: pipelines::entity_renderer::NO_OVERLAY,
                        glint: item.glint,
                    },
                );
            }
        }
        // Eternal: `CustomHeadLayer`, which Pomme left out: a worn skull, or
        // an item in its `head` display (Hypixel's minions and pets are
        // armor stands wearing player heads).
        for info in entities {
            let Some(stack) = &info.head_item else {
                continue;
            };
            let context = ItemContext::new(DisplayContext::Head, None);
            let Some(item) = self.memo_held(&mut memo, stack, &context) else {
                continue;
            };
            let Some(pose) = self
                .entity_renderer
                .head_item_pose(info, anchor, item.skull)
            else {
                continue;
            };
            let model_matrix = if item.skull {
                pose
            } else {
                pose * item.display
            };
            Self::owned_items(&mut items, entity_count).push(
                pipelines::item_entity::ItemRenderInfo {
                    item_name: item.name,
                    outline_color: info.outline_color,
                    tints: item.tints,
                    model_matrix,
                    light: info.light,
                    overlay: pipelines::entity_renderer::NO_OVERLAY,
                    glint: item.glint,
                },
            );
        }
        self.held_memo = memo;
        items
    }

    /// Eternal: `model`, or for a profiled player head whose skin has
    /// arrived, the head mesh drawn with that skin.
    pub(super) fn with_head_skin(
        &self,
        stack: &pomme_item::ItemStackData,
        model: String,
    ) -> String {
        eternal_game::player::head_profile::HeadProfile::of_stack(stack)
            .and_then(|profile| {
                profile
                    .skin_keys()
                    .find(|key| self.item_entity_pipeline.has_head_skin(key))
            })
            .map_or(model, |key| {
                format!("{}{key}", pipelines::item_entity::HEAD_SKIN_ITEM_PREFIX)
            })
    }

    /// Menu text width in the SGA (`minecraft:alt`) glyphs.
    pub fn menu_text_width_sga(&self, text: &str, scale: f32) -> f32 {
        self.menu_pipeline.geometry.mc_text_width_sga(text, scale)
    }

    pub fn menu_spans_width(&self, spans: &[eternal_text::text_span::TextSpan], scale: f32) -> f32 {
        self.menu_pipeline.geometry.spans_width(spans, scale)
    }

    /// Eternal: uploads the maps that are new or changed.
    pub fn sync_maps(&mut self, maps: &eternal_game::world::map::MapStore) {
        self.map_pipeline.sync(
            &self.ctx.device,
            maps,
            &mut self.retired,
            &mut self.texture_uploads,
        );
    }

    /// Eternal: whether map `id`'s picture is loaded.
    pub fn has_map(&self, id: i32) -> bool {
        self.map_pipeline.has_picture(id)
    }

    /// Eternal: `MapRenderer.submit` for a framed map under `pose`, made
    /// into quads when the frame is prepared.
    pub fn push_map(
        &self,
        maps: &mut Vec<pipelines::map::FramedMap>,
        pose: Mat4,
        id: i32,
        light: LightLevels,
    ) {
        maps.push(pipelines::map::FramedMap::new(pose, id, light));
    }

    /// Eternal: what held maps draw this frame, vanilla
    /// `submitArmWithItem`'s map branch: two-handed when the main hand holds
    /// it and the offhand nothing, else in its own hand.
    pub(super) fn held_map_scene(
        &self,
        held_maps: [Option<i32>; 2],
        hands_held: [bool; 2],
        swing_progress: [f32; 2],
        main_hand_right: bool,
        light: LightLevels,
        shown: [bool; 2],
    ) -> pipelines::held_map::HeldMapScene {
        use pipelines::held_map::{HeldMap, one_handed, two_handed};
        let mut scene = pipelines::held_map::HeldMapScene::default();
        let x_rot = self.camera.look_dir.x_rot_deg();
        for hand in 0..2 {
            let Some(id) = held_maps[hand].filter(|_| shown[hand]) else {
                continue;
            };
            let map = HeldMap {
                id,
                main_hand: hand == 0,
                right_arm: main_hand_right == (hand == 0),
                swing: swing_progress[hand],
                inverse_arm_height: self.inverse_arm_heights[hand],
            };
            if map.main_hand && !hands_held[1] {
                two_handed(&mut scene, &self.map_pipeline, &map, x_rot, light);
            } else {
                one_handed(&mut scene, &self.map_pipeline, &map, light);
            }
        }
        scene
    }

    /// Eternal: the framed maps the next world frame draws.
    /// Eternal: an empty list that kept last frame's room, to fill with the
    /// framed maps and hand back to [`Self::set_map_quads`].
    pub fn take_map_quads_scratch(&mut self) -> Vec<pipelines::map::FramedMap> {
        std::mem::take(&mut self.map_quads_spare)
    }

    pub fn set_map_quads(&mut self, quads: Vec<pipelines::map::FramedMap>) {
        self.map_quads = quads;
    }

    /// The custom geometry the next world frame draws, and its
    /// `Globals.GameTime`.
    pub fn set_custom_geometry(
        &mut self,
        quads: Vec<pipelines::custom_geometry::CustomQuad>,
        game_time: f32,
    ) {
        self.custom_quads = (quads, game_time);
    }

    /// Hands the next world frame its text displays.
    pub fn set_text_displays(
        &mut self,
        displays: Vec<pipelines::text_display::TextDisplayRenderInfo>,
    ) {
        self.text_displays = displays;
    }

    pub fn has_custom_texture(&self, texture: &pipelines::custom_geometry::CustomTexture) -> bool {
        self.custom_geometry_pipeline.has_texture(texture)
    }

    /// `stack`'s mesh key, tints and display transform in `context`; none
    /// when it draws nothing.
    pub fn item_context_draw(
        &mut self,
        stack: &pomme_item::ItemStackData,
        context: DisplayContext,
    ) -> Option<(std::sync::Arc<str>, std::sync::Arc<[u32]>, glam::Mat4)> {
        // Eternal: resolved once per stack and context (`draw_memo`).
        if let Some(draw) = self.item_entity_pipeline.draw_memo().item(stack, context) {
            return draw;
        }
        let draw = self
            .held_item(stack, &ItemContext::new(context, None), None)
            .map(|item| {
                let display = self.held_item_pipeline.context_display(&item, context);
                (
                    item.model.into(),
                    item.item_tints.into(),
                    display.to_matrix(),
                )
            });
        self.item_entity_pipeline
            .draw_memo()
            .remember_item(stack, context, &draw);
        draw
    }

    /// Local item-mesh classification and bounds used by dropped-item layout.
    pub fn item_mesh_info(&self, name: &str) -> Option<pipelines::item_entity::ItemMeshInfo> {
        self.item_entity_pipeline.mesh_info(name)
    }

    /// `BlockModelResolver.update`: `state`'s model as an entity draws it,
    /// picked as from seed 42, or its `BuiltInBlockModels` one; `None` for a
    /// state without one.
    // TODO: the other built-in models: a double chest's halves, shulker boxes,
    // beds, banners, signs, heads, conduits and decorated pots draw nothing.
    pub fn block_model(
        &mut self,
        view: BlockRenderView<'_>,
        state: pomme_block::BlockState,
    ) -> Option<pipelines::item_entity::BlockModel> {
        let table = view.block_state_table();
        // Eternal: resolved once per state (`draw_memo`).
        let memo_key = (table.version(), u32::from(state.id()));
        if let Some(model) = self
            .item_entity_pipeline
            .draw_memo()
            .block(memo_key.0, memo_key.1)
        {
            return model;
        }
        let model = self.block_model_uncached(view, state);
        self.item_entity_pipeline
            .draw_memo()
            .remember_block(memo_key.0, memo_key.1, &model);
        model
    }

    pub(super) fn block_model_uncached(
        &mut self,
        view: BlockRenderView<'_>,
        state: pomme_block::BlockState,
    ) -> Option<pipelines::item_entity::BlockModel> {
        let table = view.block_state_table();
        let data = table.block_state_data(state);
        // Eternal: every single chest, in its item's mesh (see
        // `world::block::chest_items`); upstream drew only the normal one.
        if let Some(kind) = eternal_world::block::entity_kinds::rendered_kind(data.id())
            && matches!(
                kind,
                pomme_registry::builtin::BlockEntityKind::Chest
                    | pomme_registry::builtin::BlockEntityKind::TrappedChest
                    | pomme_registry::builtin::BlockEntityKind::EnderChest
            )
            && matches!(data.properties().get("type"), None | Some("single"))
        {
            let y_rot = pipelines::block_entity::yaw_for_block(kind, data.properties());
            return Some(self.chest_model(data.id(), y_rot));
        }
        let mesh: Arc<str> = format!("block_state/{}/{}", table.version(), state.id()).into();
        let seed = eternal_game::world::block::render_assets::ModelSeed::Fixed(42);
        let quads = view.model_quads(state, seed)?;
        self.item_entity_pipeline.ensure_quads_mesh(
            &self.ctx.device,
            &mesh,
            quads.iter().copied(),
            &self.atlas.uv_map,
        );
        let tints = view.display_tints(state, &quads).into();
        let emitted = if data.render().emissive_rendering {
            LightLevels::FULL_BRIGHT
        } else {
            LightLevels::new(0, data.light_props().emission)
        };
        Some(pipelines::item_entity::BlockModel {
            mesh,
            emitted,
            tints,
            transform: Mat4::IDENTITY,
        })
    }

    /// `BuiltInBlockModels.createChest` for a single chest facing `y_rot`:
    /// the chest item's mesh (`ChestSpecialRenderer`, latch to the south),
    /// turned by `ChestRenderer.modelTransformation`.
    // Eternal: `block` picks the chest item's mesh, the normal chest's when
    // it has none.
    pub(super) fn chest_model(
        &mut self,
        block: &str,
        y_rot: f32,
    ) -> pipelines::item_entity::BlockModel {
        let mesh = if self.render_assets.has_item_model(block) {
            block
        } else {
            CHEST_MESH
        };
        self.ensure_item_mesh(mesh);
        let center = Vec3::new(0.5, 0.0, 0.5);
        pipelines::item_entity::BlockModel {
            mesh: mesh.into(),
            emitted: LightLevels::new(0, 0),
            tints: Arc::from([]),
            transform: Mat4::from_translation(center)
                * Mat4::from_rotation_y((-y_rot).to_radians())
                * Mat4::from_translation(-center),
        }
    }

    /// `BlockModelResolver.updateForItemFrame`: the frame's model, from its
    /// fake block state's `map=false` variant.
    // TODO: `map=true` once the client keeps maps.
    pub fn item_frame_model(
        &mut self,
        glow: bool,
        map: bool,
    ) -> pipelines::item_entity::BlockModel {
        // Eternal: made once (`draw_memo`).
        if let Some(model) = self.item_entity_pipeline.draw_memo().frame(glow, map) {
            return model;
        }
        let mesh = eternal_game::world::block::model::item_frame_model_key(glow, map);
        self.ensure_item_mesh(mesh);
        let model = pipelines::item_entity::BlockModel {
            mesh: mesh.into(),
            emitted: LightLevels::new(0, 0),
            tints: Arc::from([]),
            transform: Mat4::IDENTITY,
        };
        self.item_entity_pipeline
            .draw_memo()
            .remember_frame(glow, map, &model);
        model
    }

    pub fn ensure_item_mesh(&mut self, name: &str) -> pipelines::item_entity::ItemMeshInfo {
        if let Some(info) = self.item_entity_pipeline.mesh_info(name) {
            return info;
        }
        // Eternal: combination meshes this one pushes out.
        for buffer in self.item_entity_pipeline.take_evicted() {
            self.retired.defer(move |device| buffer.destroy(device));
        }
        let is_block_model = if let Some(model) = self.render_assets.get_item_model(name) {
            self.item_entity_pipeline.ensure_mesh(
                &self.ctx.device,
                name,
                &model,
                &self.atlas.uv_map,
            );
            true
        } else {
            self.item_entity_pipeline.ensure_flat_mesh(
                &self.ctx.device,
                name,
                &self.render_assets.flat_item_layers(name),
                &self.atlas.uv_map,
            );
            false
        };
        // Read back the real bounds; fall back to full-cube / flat defaults if
        // the mesh baked empty (missing asset) — nothing renders for it anyway.
        self.item_entity_pipeline
            .mesh_info(name)
            .unwrap_or(pipelines::item_entity::ItemMeshInfo {
                is_block_model,
                bounds_min: if is_block_model {
                    glam::Vec3::splat(-0.5)
                } else {
                    glam::Vec3::new(-0.5, -0.5, -1.0 / 32.0)
                },
                bounds_max: if is_block_model {
                    glam::Vec3::splat(0.5)
                } else {
                    glam::Vec3::new(0.5, 0.5, 1.0 / 32.0)
                },
            })
    }
}
