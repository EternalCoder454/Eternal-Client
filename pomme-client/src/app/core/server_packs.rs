//! Server resource packs: prompts, downloads, code of conduct and fonts.

#[allow(unused_imports)]
use super::*;

impl AppCore {
    pub(super) fn reload_live_resource_assets(
        &mut self,
        game: &mut GameState,
        renderer: &mut Renderer,
        prepared: eternal_render::renderer::PreparedResources,
    ) {
        // The shared atlas bakes UVs into chunk vertices, so a live pack swap
        // must retire chunk geometry before repacking the atlas. Recreate the
        // CPU mesher and particle atlas state from the same freshly-reloaded
        // registry/UV map, then let the normal rescan rebuild loaded columns.
        let started = std::time::Instant::now();
        renderer.clear_chunk_meshes();
        self.reload_pack_assets(renderer, prepared);
        let assets_ms = started.elapsed().as_secs_f32() * 1000.0;
        // Eternal: what the swap had to give up, said in chat.
        if let Some(warning) = renderer.take_resource_warning() {
            let red = [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0];
            game.chat
                .push_message(vec![eternal_text::text_span::TextSpan::new(warning, red)]);
        }
        game.block_registry
            .replace_render_assets(renderer.shared_render_assets());

        let mesh_dispatcher = renderer.create_mesh_dispatcher(
            game.block_registry.owned_render_view(),
            Arc::clone(&game.biome_climate),
            self.resources(),
            game.cardinal_light,
        );
        let (grass, foliage, dry_foliage) = mesh_dispatcher.colormaps();
        game.mesh_dispatcher = mesh_dispatcher;
        game.sync_distant_colors();
        game.particle_store = eternal_game::particle::ParticleStore::new(
            renderer.uv_map().clone(),
            grass,
            foliage,
            dry_foliage,
        );

        game.rebuild_meshes();
        // Eternal: what the swap held the frame up for.
        tracing::info!(
            "Resource swap: {:.0} ms on the main thread ({assets_ms:.0} ms assets)",
            started.elapsed().as_secs_f32() * 1000.0
        );
        trim_c_heap(std::time::Duration::ZERO);
    }

    pub(super) fn clear_server_ui(&mut self, game: &mut GameState, renderer: &mut Renderer) {
        game.tab_list.clear();
        game.scoreboard.clear();
        game.player.effects.clear();
        game.boss_bars.clear();
        game.toasts.clear();
        // Vanilla Hud.onDisconnected: clearTitles + resetTitleTimes.
        game.title.clear(true);
        game.subtitles.clear();
        self.requested_player_skins.clear();
        self.requested_player_skins.shrink_to_fit();
        self.player_faces.clear();
        self.player_faces.shrink_to_fit();
        self.player_faces_dirty = false;
        self.inline_objects.clear();
        self.inline_objects.shrink_to_fit();
        self.player_heads.clear();
        self.player_heads.shrink_to_fit();
        self.asset_head_skins.clear();
        self.asset_head_skins.shrink_to_fit();
        self.head_skins_dirty = true;
        self.game_dynamic_atlas_keys.clear();
        self.game_dynamic_atlas_keys.shrink_to_fit();
        renderer.clear_player_entity_skins();
        trim_c_heap(std::time::Duration::from_millis(200));
    }

    /// Eternal: the packs left behind rebuild on the reload worker, as a
    /// pushed pack's do; leaving a server with a large pack froze the game
    /// for seconds while the models and atlas built on the frame thread.
    /// The title screen polls it in (`poll_reload`).
    pub fn clear_server_resource_packs(&mut self, renderer: &mut Renderer) {
        self.finish_pending_reload(renderer, None);
        match self.remove_server_resource_packs(None, Renderer::prepare_resource_inputs) {
            Ok(Some(inputs)) => {
                renderer.clear_chunk_meshes();
                self.spawn_reload(inputs, ReloadFollowUp::Selection);
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "Failed to clear server resource assets"),
        }
    }

    /// Vanilla `DownloadedPackSource.configureForServerControl` from
    /// `ConnectScreen`. A world keeps `cleanupAfterDisconnect`'s state, as
    /// one without a `resources.zip` does.
    pub(crate) fn begin_server_packs(&mut self, server: Option<JoinedServer>) {
        self.pack_prompt_status = match server.as_ref().map(|server| server.pack_status) {
            Some(ServerPackStatus::Enabled) => PackPromptStatus::Allowed,
            Some(ServerPackStatus::Disabled) => PackPromptStatus::Declined,
            None | Some(ServerPackStatus::Prompt) => PackPromptStatus::Pending,
        };
        // Eternal: the harness remembers the test server across a world.
        #[cfg(feature = "test-harness")]
        if let Some(server) = &server {
            crate::harness::exec::remember_server(&server.address);
        }
        // Eternal: per-server settings, for a server (not a world).
        match &server {
            Some(server) => self.menu.begin_server_preset(&server.address),
            None => self.menu.end_server_preset(),
        }
        self.joined_server = server;
    }

    /// Vanilla `DownloadedPackSource.packFeedback`: sent to a server, only
    /// logged in a world.
    pub(super) fn report_pack_status(
        &self,
        connection: &ConnectionHandle,
        id: uuid::Uuid,
        action: ResourcePackAction,
    ) {
        if self.joined_server.is_some() {
            send_pack_status(connection, id, action);
        } else {
            tracing::debug!("Downloaded pack {id} changed state to {action:?}");
        }
    }

    /// Vanilla `ServerPackManager.pushPack`. A prompting server's pushes wait
    /// in the prompt, so they only arrive here once it's answered.
    pub(super) fn push_server_pack(
        &mut self,
        connection: &ConnectionHandle,
        request: ServerPackRequest,
    ) {
        if self.pack_prompt_status == PackPromptStatus::Declined {
            self.report_pack_status(connection, request.id, ResourcePackAction::Declined);
            return;
        }
        // Eternal: the very pack already loaded under this id (a proxy
        // re-sending its stack on a lobby switch) answers at once, with no
        // download, reload or hitch. Vanilla replaces and reloads it.
        if self.same_server_pack_loaded(&request) {
            tracing::info!("Resource pack {} already loaded, not reloading", request.id);
            self.cancel_server_pack_requests(Some(request.id));
            for action in [
                ResourcePackAction::Accepted,
                ResourcePackAction::Downloaded,
                ResourcePackAction::SuccessfullyLoaded,
            ] {
                self.report_pack_status(connection, request.id, action);
            }
            return;
        }
        // `markExistingPacksAsRemoved`: a pending pack with this id is
        // replaced and never reports.
        self.cancel_server_pack_requests(Some(request.id));
        self.report_pack_status(connection, request.id, ResourcePackAction::Accepted);
        self.server_pack_queue.push_back(request);
    }

    /// Eternal: whether `request` is the pack already active under its id:
    /// same valid SHA-1, and its reload finished.
    fn same_server_pack_loaded(&self, request: &ServerPackRequest) -> bool {
        let hash = request.hash.to_ascii_lowercase();
        hash.len() == 40
            && self.server_pack_hashes.get(&request.id) == Some(&hash)
            && self
                .server_resource_ids
                .get(&request.id)
                .is_some_and(|id| self.completed_server_resource_ids.contains(id))
    }

    /// Vanilla `PackConfirmScreen`'s callback: the reason to disconnect when a
    /// required pack is turned down.
    pub(super) fn answer_pack_prompt(
        &mut self,
        connection: &ConnectionHandle,
        prompt: PackPrompt,
    ) -> Option<String> {
        let status = if prompt.answer == Some(true) {
            self.pack_prompt_status = PackPromptStatus::Allowed;
            ServerPackStatus::Enabled
        } else {
            self.pack_prompt_status = PackPromptStatus::Declined;
            if prompt.required {
                // The connection closes before the requests could answer.
                let key = "multiplayer.requiredTexturePrompt.disconnect";
                return Some(eternal_text::lang::translate(key).unwrap_or(key).to_owned());
            }
            ServerPackStatus::Disabled
        };
        for request in prompt.requests {
            self.push_server_pack(connection, request);
        }
        if let Some(server) = &mut self.joined_server {
            server.pack_status = status;
            self.menu.save_pack_status(server);
        }
        None
    }

    /// Eternal: `CodeOfConductScreen.onResult` and the callback in
    /// `ClientConfigurationPacketListenerImpl.handleCodeOfConduct`: the
    /// reason to disconnect when the code is turned down. The server's entry
    /// keeps an acknowledged text's hash only when Do not notify again was
    /// ticked, and forgets it otherwise.
    pub(super) fn answer_code_of_conduct(
        &mut self,
        connection: &ConnectionHandle,
        prompt: eternal_client_core::ui::code_of_conduct::CodeOfConduct,
    ) -> Option<String> {
        use eternal_client_core::ui::code_of_conduct::{Answer, java_hash};
        let answer = prompt.answer?;
        if let Some(server) = &mut self.joined_server {
            server.accepted_code_of_conduct = match answer {
                Answer::Accept { remember: true } => Some(java_hash(&prompt.text)),
                _ => None,
            };
            self.menu.save_code_of_conduct(server);
        }
        match answer {
            Answer::Accept { .. } => {
                connection
                    .packet_tx
                    .send(pomme_protocol::serverbound::GamePacket::AcceptCodeOfConduct);
                None
            }
            Answer::Disconnect => {
                let key = "multiplayer.disconnect.code_of_conduct";
                Some(eternal_text::lang::translate(key).unwrap_or(key).to_owned())
            }
        }
    }

    /// Drops requests for a popped or replaced pack and prevents a running
    /// download from mounting it. With no UUID, cancels all requests for this
    /// connection.
    pub(super) fn cancel_server_pack_requests(&mut self, uuid: Option<uuid::Uuid>) {
        self.server_pack_queue
            .retain(|request| uuid.is_some_and(|id| request.id != id));
        if let Some(pending) = &mut self.pending_pack_download
            && uuid.is_none_or(|id| pending.id == id)
        {
            pending.cancelled = true;
        }
    }

    /// Starts the oldest queued request once the previous worker has finished.
    pub(super) fn start_next_server_pack(&mut self) {
        if self.pending_pack_download.is_some() {
            return;
        }
        let Some(ServerPackRequest { id, url, hash }) = self.server_pack_queue.pop_front() else {
            return;
        };
        // Vanilla `DownloadQueue.runDownload`: `downloads/<pack id>/<sha1>`.
        let cache_dir = self
            .data_dirs
            .game_dir
            .join("downloads")
            .join(id.to_string());
        let download_hash = hash.clone();
        // Eternal: vanilla's download headers.
        let headers = eternal_resources::packs::PackHeaders {
            username: self.user.username.clone(),
            uuid: self.user.uuid,
            version: pomme_protocol::version::LATEST.name.to_owned(),
            pack_format: self
                .builtin_resources
                .target_format()
                .map(|format| format.to_string()),
        };
        self.pending_pack_download = Some(PendingPackDownload {
            id,
            hash,
            cancelled: false,
            handle: std::thread::spawn(move || {
                download_server_pack(&cache_dir, &url, &download_hash, &headers)
            }),
        });
    }

    /// Cancels pending requests and atomically removes the affected active
    /// packs, restoring their registrations if resource preparation fails.
    pub(super) fn remove_server_resource_packs<T>(
        &mut self,
        uuid: Option<uuid::Uuid>,
        prepare: impl FnOnce(&dyn eternal_resources::ResourceManager) -> std::io::Result<T>,
    ) -> std::io::Result<Option<T>> {
        self.cancel_server_pack_requests(uuid);
        match uuid {
            Some(uuid) => {
                self.server_pack_hashes.remove(&uuid);
            }
            None => self.server_pack_hashes.clear(),
        }
        let ids: Vec<_> = match uuid {
            Some(uuid) => self
                .server_resource_ids
                .remove(&uuid)
                .map(|id| (uuid, id))
                .into_iter()
                .collect(),
            None => self.server_resource_ids.drain().collect(),
        };
        if ids.is_empty() {
            return Ok(None);
        }
        let removed: Vec<_> = ids
            .into_iter()
            .map(|(uuid, id)| {
                let registration = self.registered_resources.take_registration(&id);
                (uuid, id, registration)
            })
            .collect();
        match self.activate_resource_selection(None, prepare) {
            Ok(prepared) => Ok(Some(prepared)),
            Err(error) => {
                // Positions were captured as each definition was removed.
                for (uuid, id, registration) in removed.into_iter().rev() {
                    if let Some(registration) = registration {
                        self.registered_resources.restore_registration(registration);
                    }
                    self.server_resource_ids.insert(uuid, id);
                }
                Err(error)
            }
        }
    }

    /// Vanilla `handleResourcePackPop`, or every pack without an id.
    pub(super) fn pop_server_packs(
        &mut self,
        uuid: Option<uuid::Uuid>,
        game: &mut GameState,
        renderer: &mut Renderer,
    ) {
        self.finish_pending_reload(renderer, Some(&mut *game));
        // Eternal: built on the reload worker and swapped in by
        // `poll_reload`, as a pushed pack is.
        match self.remove_server_resource_packs(uuid, Renderer::prepare_resource_inputs) {
            Ok(Some(inputs)) => self.spawn_reload(inputs, ReloadFollowUp::Selection),
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "Failed to pop server resource assets"),
        }
    }

    pub(super) fn activate_server_resource_pack<T>(
        &mut self,
        uuid: uuid::Uuid,
        hash: &str,
        path: std::path::PathBuf,
        prepare: impl FnOnce(&dyn eternal_resources::ResourceManager) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        let location = PackLocationInfo {
            id: uuid.to_string(),
            title: pomme_text::Component::text(hash),
            known_pack_info: None,
        };
        // Vanilla `DownloadedPackSource.loadRequestedPacks`: a pack without
        // valid metadata fails the reload before anything changes.
        let metadata = Pack::read_metadata(
            &location,
            &FileResourcesSupplier::new(path.clone()),
            PackType::ClientResources,
            self.builtin_resources.target_format(),
        )?;
        if metadata.is_none() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid pack metadata in {}, ignoring all", path.display()),
            ));
        }
        let previous = self
            .server_resource_ids
            .get(&uuid)
            .and_then(|id| self.registered_resources.take_registration(id));
        let id = self.registered_resources.register(
            location,
            PhysicalPack::Zip(path),
            // Vanilla `DownloadedPackSource.DOWNLOADED_PACK_SELECTION`: pinned
            // above the player's packs, so one enabled later can't cover it.
            PackEnablementConfig {
                required: true,
                default_position: PackPosition::Top,
                fixed_position: true,
            },
        );
        let previous_id = self.server_resource_ids.insert(uuid, id.clone());
        let previous_hash = self
            .server_pack_hashes
            .insert(uuid, hash.to_ascii_lowercase());
        let prepared = match self.activate_resource_selection(Some((id.clone(), true)), prepare) {
            Ok(prepared) => prepared,
            Err(error) => {
                self.registered_resources.unregister(&id);
                match previous_hash {
                    Some(previous_hash) => {
                        self.server_pack_hashes.insert(uuid, previous_hash);
                    }
                    None => {
                        self.server_pack_hashes.remove(&uuid);
                    }
                }
                if let Some(previous) = previous {
                    self.registered_resources.restore_registration(previous);
                }
                if self.server_resource_ids.get(&uuid) == Some(&id) {
                    match previous_id {
                        Some(previous_id) => {
                            self.server_resource_ids.insert(uuid, previous_id);
                        }
                        None => {
                            self.server_resource_ids.remove(&uuid);
                        }
                    }
                }
                return Err(error);
            }
        };
        Ok(prepared)
    }

    pub(crate) fn font_sources(&self) -> eternal_text::font::FontSources<'_> {
        eternal_text::font::FontSources {
            resources: &self.resources,
            options: self.menu.font_options(),
        }
    }

    /// Rebuilds what was built from assets that didn't exist yet, once the
    /// first-run download has put them on disk. Only the install boot screen
    /// exists here; it is discarded before constructing the new Renderer.
    pub(crate) fn reload_installed_assets(&mut self) {
        self.set_resource_installation();
        self.set_resource_theme(self.menu.theme());
        self.reload_resources();
        self.menu.pick_splash();
        self.audio
            .restart(&self.resources, self.menu.category_volumes());
        self.complete_resource_selection();
    }

    pub(crate) fn use_vanilla_block_cache(&self) -> bool {
        self.active_custom_resource_ids.is_empty()
    }

    pub(super) fn reload_pack_assets(
        &mut self,
        renderer: &mut Renderer,
        prepared: eternal_render::renderer::PreparedResources,
    ) {
        renderer.reload_assets(self.font_sources(), prepared);
        // A pack swap changes what the sprites look like, so they reload.
        self.inline_objects
            .retain(|_, entry| matches!(entry.content, InlineObjectContent::Head { .. }));
        self.game_dynamic_atlas_keys.clear();
        self.asset_reload_revision = self.asset_reload_revision.wrapping_add(1);
        self.complete_resource_selection();
    }

    /// Vanilla `Options.updateFontOptions`: a Font Settings toggle applies at
    /// once, from the title screen or in game.
    pub fn apply_font_options(&mut self, renderer: &mut Renderer) {
        if std::mem::take(&mut self.menu.reload_fonts) {
            renderer.reload_fonts(self.font_sources());
        }
    }
}

/// Eternal: hands the free memory glibc's malloc holds back to the system,
/// on a thread of its own. The game's own allocations go through mimalloc,
/// which returns freed memory by itself; the graphics driver and OpenAL
/// allocate through glibc, which keeps what a resource reload freed until
/// told. Linux with glibc only; elsewhere the C heap returns memory itself
/// or the call doesn't exist. `after`: how long to wait first, for frees
/// that land after the caller returns.
pub(crate) fn trim_c_heap(after: std::time::Duration) {
    let _ = std::thread::Builder::new()
        .name("heap-trim".to_owned())
        .spawn(move || {
            if !after.is_zero() {
                std::thread::sleep(after);
            }
            // Eternal: force mimalloc to purge abandoned/freed segments back
            // to the OS on both Linux and Windows (reduces post-reload and
            // post-disconnect RSS spikes).
            // SAFETY: `mi_collect` is thread-safe and takes only a bool.
            unsafe { libmimalloc_sys::mi_collect(true) };
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            {
                unsafe extern "C" {
                    fn malloc_trim(pad: usize) -> std::ffi::c_int;
                }
                // SAFETY: glibc's malloc_trim takes no pointers and is safe
                // to call from any thread at any time.
                unsafe { malloc_trim(0) };
            }
        });
}
