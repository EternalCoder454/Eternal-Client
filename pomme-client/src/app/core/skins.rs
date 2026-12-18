//! Player and mannequin skins, the dynamic atlas, inline objects and heads.

#[allow(unused_imports)]
use super::*;

/// Eternal: the most downloaded skins [`AppCore::drain_player_skin_results`]
/// applies in one frame, and the time after which it leaves the rest.
const SKINS_PER_FRAME: usize = 4;
const SKIN_FRAME_BUDGET: std::time::Duration = std::time::Duration::from_micros(500);

impl AppCore {
    /// Queues a tab-list player's entity skin: the textures the server sent,
    /// else a session-server lookup by id.
    pub(super) fn queue_player_skin(&mut self, uuid: uuid::Uuid, textures: Option<String>) {
        let source = textures
            .map(PlayerSkinSource::Textures)
            .unwrap_or(PlayerSkinSource::Uuid);
        if self.requested_player_skins.get(&uuid) == Some(&source) {
            return;
        }
        self.requested_player_skins.insert(uuid, source.clone());

        // Name-derived (v3) UUIDs from offline-mode servers have no Mojang
        // profile to fetch; keep the default skin.
        if matches!(source, PlayerSkinSource::Uuid) && uuid.get_version_num() == 3 {
            return;
        }

        let tx = self.player_skin_tx.clone();
        self.tokio_rt.spawn(async move {
            let result = fetch_skin(&source, Some(uuid)).await;
            let _ = tx.send(PlayerSkinResult {
                uuid,
                source,
                result,
            });
        });
    }

    /// Eternal: a mannequin's skin, held under `key`
    /// ([`eternal_game::entity::mannequin::Mannequin::skin_uuid`]) as a
    /// player's is under its id, so the player model draws it.
    pub(super) fn queue_mannequin_skin(
        &mut self,
        key: uuid::Uuid,
        request: eternal_game::entity::mannequin::SkinRequest,
    ) {
        use eternal_game::entity::mannequin::SkinRequest;
        let source = match request {
            SkinRequest::Textures(textures) => PlayerSkinSource::Textures(textures),
            SkinRequest::Id => PlayerSkinSource::Uuid,
            SkinRequest::Name(name) => PlayerSkinSource::Name(name),
        };
        if self.requested_player_skins.get(&key) == Some(&source) {
            return;
        }
        self.requested_player_skins.insert(key, source.clone());
        let tx = self.player_skin_tx.clone();
        self.tokio_rt.spawn(async move {
            let result = fetch_skin(&source, Some(key)).await;
            let _ = tx.send(PlayerSkinResult {
                uuid: key,
                source,
                result,
            });
        });
    }

    /// Eternal: applies the skins that finished downloading, a few a frame:
    /// joining a full server finishes dozens at once, and each makes up to
    /// three textures. The rest stay in the channel for the next frames.
    pub(super) fn drain_player_skin_results(&mut self, renderer: &mut Renderer) {
        let started = Instant::now();
        let mut applied = 0;
        while applied < SKINS_PER_FRAME
            && started.elapsed() < SKIN_FRAME_BUDGET
            && let Ok(skin) = self.player_skin_rx.try_recv()
        {
            if self.requested_player_skins.get(&skin.uuid) != Some(&skin.source) {
                continue;
            }
            applied += 1;
            match skin.result {
                Ok(data) => {
                    if let Some(face) =
                        eternal_render::renderer::pipelines::menu_overlay::extract_face_8x8(
                            &data.pixels,
                            data.width,
                            data.height,
                        )
                    {
                        self.player_faces.insert(skin.uuid, face);
                        self.player_faces_dirty = true;
                    }
                    renderer.update_player_entity_skin(&skin.uuid, &data);
                }
                Err(e) => {
                    tracing::warn!("Failed to load entity player skin for {}: {e}", skin.uuid)
                }
            }
        }
    }

    /// Loads what the text drew last frame into the shared glyph atlas and
    /// rebuilds it when its contents change. Player faces (spectator menu,
    /// tab list) share the same texture binding, so they are packed alongside
    /// while `faces_shown`.
    pub fn sync_game_dynamic_atlas(
        &mut self,
        game: &GameState,
        renderer: &mut Renderer,
        faces_shown: bool,
    ) {
        let now = Instant::now();
        self.drain_head_results();

        // Objects drawn last frame are the ones to keep loaded.
        let drawn: Vec<(String, InlineObject)> = renderer.drain_drawn_inline_objects().collect();
        for (key, object) in drawn {
            match self.inline_objects.get_mut(&key) {
                Some(entry) => entry.last_used = now,
                None => {
                    let content = self.load_inline_object(&object, game);
                    self.inline_objects.insert(
                        key,
                        InlineObjectEntry {
                            content,
                            last_used: now,
                        },
                    );
                    self.inline_atlas_dirty = true;
                }
            }
        }

        // `expireAfterAccess`: a glyph the text stopped drawing is dropped
        // once it has been unused for the cache duration.
        self.inline_objects
            .retain(|_, entry| now.duration_since(entry.last_used) < GLYPH_CACHE_DURATION);
        let heads = self.player_heads.len();
        self.player_heads
            .retain(|_, entry| now.duration_since(entry.last_used) < GLYPH_CACHE_DURATION);
        self.head_skins_dirty |= self.player_heads.len() != heads;
        if std::mem::take(&mut self.head_skins_dirty) {
            for profile in self.player_heads.keys() {
                let texture = profile.asset_skin();
                if !self.asset_head_skins.contains_key(texture.as_ref()) {
                    let skin = eternal_resources::assets::AssetId::parse(&texture)
                        .resource_id("textures", ".png")
                        .ok()
                        .and_then(|id| eternal_resources::png::load_asset_png(&self.resources, &id))
                        .filter(|&(_, width, height)| (width, height) == (64, 64))
                        .map(|(pixels, ..)| pixels);
                    self.asset_head_skins.insert(texture.into_owned(), skin);
                }
            }
            // Asset skins stay until disconnect or resource-view replacement;
            // downloaded profile skins survive resource reloads.
            let own = self
                .player_heads
                .iter()
                .filter_map(|(profile, entry)| match &entry.state {
                    HeadState::Ready { skin, .. } if profile.patch_texture.is_none() => {
                        Some((profile.skin_key(), skin.as_slice()))
                    }
                    _ => None,
                });
            let mut skins: Vec<(String, &[u8])> = own.collect();
            if std::mem::take(&mut self.asset_head_skins_stale) {
                renderer
                    .sync_head_skins(skins.iter().map(|(key, skin)| (key.as_str(), *skin)), true);
            }
            let assets = self.asset_head_skins.iter().filter_map(|(texture, skin)| {
                Some((HeadProfile::asset_skin_key(texture), skin.as_deref()?))
            });
            skins.extend(assets);
            renderer.sync_head_skins(skins.iter().map(|(key, skin)| (key.as_str(), *skin)), false);
        }
        for entry in self.inline_objects.values() {
            if let InlineObjectContent::Head { profile, .. } = &entry.content
                && let Some(head) = self.player_heads.get_mut(profile)
            {
                head.last_used = now;
            }
        }

        // A head with no skin yet draws the default head sprite, so it packs
        // nothing; the arrival sets the dirty flag.
        let head_ready = |profile: &HeadProfile| {
            matches!(
                self.player_heads.get(profile),
                Some(HeadEntry {
                    state: HeadState::Ready { .. },
                    ..
                })
            )
        };
        let packable = |entry: &InlineObjectEntry| match &entry.content {
            InlineObjectContent::Sprite { .. } => true,
            InlineObjectContent::Head { profile, .. } => head_ready(profile),
        };
        // The packed set is compared by its keys, without rebuilding the
        // tiles every frame.
        let wanted = self.inline_objects.values().filter(|e| packable(e)).count();
        let rebuild = self.inline_atlas_dirty
            || wanted != self.game_dynamic_atlas_keys.len()
            || self
                .inline_objects
                .iter()
                .any(|(key, entry)| packable(entry) && !self.game_dynamic_atlas_keys.contains(key))
            || faces_shown != self.player_faces_packed
            || (faces_shown && self.player_faces_dirty);
        if rebuild {
            let mut entries = Vec::<(String, Vec<u8>, u32)>::new();
            if faces_shown {
                entries.extend(
                    self.player_faces
                        .iter()
                        .map(|(uuid, face)| (uuid.to_string(), face.clone(), 8)),
                );
            }
            self.game_dynamic_atlas_keys.clear();
            for (key, entry) in &self.inline_objects {
                match &entry.content {
                    InlineObjectContent::Sprite { frames, .. } => {
                        // Every frame of an animation is packed; the base key
                        // points at the one showing.
                        if frames.animated() {
                            for frame in 0..frames.frame_count() {
                                entries.push((
                                    format!("{key}#{frame}"),
                                    frames.pixels(frame).to_vec(),
                                    frames.size,
                                ));
                            }
                        }
                        entries.push((key.clone(), frames.pixels(0).to_vec(), frames.size));
                        self.game_dynamic_atlas_keys.insert(key.clone());
                    }
                    InlineObjectContent::Head { profile, hat } => {
                        if let Some(HeadEntry {
                            state:
                                HeadState::Ready {
                                    hat: hat_face,
                                    base,
                                    ..
                                },
                            ..
                        }) = self.player_heads.get(profile)
                        {
                            let face = if *hat { hat_face } else { base };
                            entries.push((key.clone(), face.clone(), 8));
                            self.game_dynamic_atlas_keys.insert(key.clone());
                        }
                    }
                }
            }
            if !entries.is_empty() {
                renderer.update_face_atlas(&entries);
            }
            self.inline_atlas_dirty = false;
            self.player_faces_packed = faces_shown;
            if faces_shown {
                self.player_faces_dirty = false;
            }
        }

        // An animated sprite keeps every frame in the atlas; the key the text
        // draws with points at the one showing this tick.
        for (key, entry) in &mut self.inline_objects {
            if let InlineObjectContent::Sprite { frames, frame } = &mut entry.content
                && frames.animated()
            {
                let next = frames.frame_at(game.tick_count);
                if *frame != next || rebuild {
                    *frame = next;
                    renderer.set_inline_object_frame(key, &format!("{key}#{next}"));
                }
            }
        }
    }

    /// The tile (or frames) behind one inline object, starting a head fetch
    /// where one is needed.
    pub(super) fn load_inline_object(
        &mut self,
        object: &InlineObject,
        game: &GameState,
    ) -> InlineObjectContent {
        match object {
            InlineObject::AtlasSprite { atlas, sprite } => {
                let frames = eternal_render::renderer::object_glyph::load_atlas_sprite(
                    &self.resources,
                    atlas,
                    sprite,
                )
                .unwrap_or_else(|| {
                    // A sprite the atlas doesn't have keeps the missing
                    // texture, as `TextureAtlas.missingSprite` does.
                    let (pixels, size) = eternal_render::renderer::object_glyph::missing_tile();
                    eternal_render::renderer::object_glyph::SpriteFrames::still(pixels, size)
                });
                InlineObjectContent::Sprite { frames, frame: 0 }
            }
            InlineObject::Player {
                uuid,
                name,
                textures,
                hat,
            } => {
                let profile = resolve_head_profile(
                    HeadProfile {
                        id: *uuid,
                        name: name.clone(),
                        textures: textures.clone(),
                        patch_texture: None,
                    },
                    &game.tab_list,
                );
                self.request_head(profile.clone());
                InlineObjectContent::Head { profile, hat: *hat }
            }
        }
    }

    /// Starts the one fetch a profile needs; its hat and base glyphs share it.
    pub(crate) fn request_head(&mut self, profile: HeadProfile) {
        if let Some(entry) = self.player_heads.get_mut(&profile) {
            entry.last_used = Instant::now();
            return;
        }
        // Its default skin draws until its own arrives.
        self.head_skins_dirty = true;
        // A `Static` profile with no textures has nothing to fetch: vanilla's
        // `SkinManager.get` reads the profile's own property and falls back to
        // the default skin without a lookup.
        let source = match (&profile.textures, &profile.id, &profile.name) {
            (Some(textures), _, _) => Some(PlayerSkinSource::Textures(textures.clone())),
            _ if profile.is_static() => None,
            (_, Some(_), _) => Some(PlayerSkinSource::Uuid),
            (_, None, Some(name)) if eternal_game::player::valid_player_name(name) => {
                Some(PlayerSkinSource::Name(name.clone()))
            }
            _ => None,
        };
        let Some(source) = source else {
            self.player_heads.insert(
                profile,
                HeadEntry {
                    state: HeadState::Fallback,
                    last_used: Instant::now(),
                },
            );
            return;
        };
        self.player_heads.insert(
            profile.clone(),
            HeadEntry {
                state: HeadState::Pending,
                last_used: Instant::now(),
            },
        );
        let id = profile.id;
        let tx = self.head_tx.clone();
        self.tokio_rt.spawn(async move {
            let result = fetch_skin(&source, id).await;
            let _ = tx.send(HeadResult { profile, result });
        });
    }

    pub(super) fn drain_head_results(&mut self) {
        while let Ok(head) = self.head_rx.try_recv() {
            let Some(entry) = self.player_heads.get_mut(&head.profile) else {
                continue;
            };
            entry.state = match head.result {
                Ok(data) => {
                    use eternal_render::renderer::pipelines::menu_overlay::{
                        extract_face_8x8, extract_face_8x8_with_hat,
                    };
                    match (
                        extract_face_8x8(&data.pixels, data.width, data.height),
                        extract_face_8x8_with_hat(&data.pixels, data.width, data.height, false),
                    ) {
                        (Some(hat), Some(base)) => {
                            self.head_skins_dirty = true;
                            HeadState::Ready {
                                hat,
                                base,
                                skin: data.pixels,
                            }
                        }
                        _ => HeadState::Fallback,
                    }
                }
                Err(e) => {
                    tracing::warn!("Failed to load head skin for {:?}: {e}", head.profile);
                    HeadState::Fallback
                }
            };
            self.inline_atlas_dirty = true;
        }
    }
}
