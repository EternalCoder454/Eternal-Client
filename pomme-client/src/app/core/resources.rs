//! Resource packs: selection, reloads and their follow-ups.

#[allow(unused_imports)]
use super::*;

impl AppCore {
    pub(super) fn configure_resources(&mut self) {
        let policy_path = self.data_dirs.game_dir.join("allowed_symlinks.txt");
        let policy = SymlinkPolicy::load(&policy_path);
        self.folder_resources.set_symlink_policy(policy.clone());
        self.registered_resources.set_symlink_policy(policy);

        let root = self.data_dirs.game_dir.join("resourcepacks");
        if !root.is_dir()
            && let Err(error) = std::fs::create_dir_all(&root)
        {
            tracing::warn!(path = %root.display(), %error, "Cannot create resource pack directory");
        }
        let cache = root.join(".server_cache");
        self.folder_resources.set_paths(vec![root], Some(cache));
        self.set_resource_theme(self.menu.theme());
        self.set_resource_installation();
        // Eternal: packs enabled last session, unless the last start ended
        // while loading them: the same packs would end the next one too.
        // Vanilla `clearResourcePacksOnError` turns them off the same way.
        let marker = self.loading_packs_marker();
        if marker.exists() {
            tracing::warn!(
                "The last start stopped while loading resource packs; starting without them. \
                 Turn them on again under Resource Packs."
            );
            let _ = std::fs::remove_file(&marker);
            self.menu
                .remember_resource_packs(Vec::new(), &self.input.key_bindings);
        } else {
            self.restore_resource_packs();
            if !self.menu.saved_resource_packs().is_empty() {
                let _ = std::fs::write(&marker, b"");
            }
        }
        self.reload_resources();
        self.complete_resource_selection();
        self.menu.pick_splash();
    }

    /// Eternal: present from startup until the renderer has loaded the
    /// saved packs ([`Self::packs_loaded`]).
    fn loading_packs_marker(&self) -> std::path::PathBuf {
        self.data_dirs
            .game_dir
            .join("resourcepacks")
            .join(".loading")
    }

    /// Eternal: the saved packs loaded; see [`Self::configure_resources`].
    pub fn packs_loaded(&self) {
        let _ = std::fs::remove_file(self.loading_packs_marker());
    }

    /// Eternal: enables the packs saved in the options, low to high, at their
    /// default edge as the screen's toggle does. Missing ones are skipped.
    pub(super) fn restore_resource_packs(&mut self) {
        let saved = self.menu.saved_resource_packs().to_vec();
        if saved.is_empty() {
            return;
        }
        self.resource_repository.reload();
        self.resource_repository
            .set_enabled(&self.active_resource_ids);
        for location in &saved {
            let id = self
                .resource_repository
                .available_packs()
                .find(|pack| pack.location().id == *location)
                .map(|pack| pack.id().clone());
            match id {
                Some(id) => {
                    self.resource_repository.select_pack(&id);
                }
                None => tracing::warn!(pack = %location, "Saved resource pack not found"),
            }
        }
        self.active_resource_ids = self.resource_repository.enabled_ids().to_vec();
    }

    /// Eternal: saves the enabled packs (not server packs) by location id.
    pub(super) fn remember_resource_packs(&mut self) {
        let ids = self
            .completed_custom_resource_ids
            .iter()
            .filter(|id| !self.completed_server_resource_ids.contains(id))
            .filter_map(|id| self.resource_repository.get_pack(id))
            .map(|pack| pack.location().id.clone())
            .collect();
        self.menu
            .remember_resource_packs(ids, &self.input.key_bindings);
    }

    /// Points the vanilla pack at the version's install, once it's complete.
    pub(super) fn set_resource_installation(&self) {
        let installation = self
            .data_dirs
            .is_installed(&self.version)
            .then(|| self.data_dirs.installation_location(&self.version));
        self.builtin_resources.set_installation(installation);
        let target = self.builtin_resources.target_format();
        self.folder_resources.set_target_format(target);
        self.registered_resources.set_target_format(target);
    }

    pub(super) fn set_resource_theme(&self, theme: PanoramaTheme) {
        self.builtin_resources.set_bedrock_ui(
            self.data_dirs.bedrock_ui_dir(),
            eternal_render::renderer::pipelines::menu_overlay::bedrock_ui_aliases(),
        );
        self.builtin_resources.set_theme(match theme {
            PanoramaTheme::Java => None,
            PanoramaTheme::Pomme => Some(ThemeSpecification::Pomme {
                root: self.data_dirs.pomme_assets_dir.clone(),
            }),
            PanoramaTheme::Bedrock => Some(ThemeSpecification::Bedrock {
                root: pomme_install::bedrock::dir(&self.data_dirs.bedrock_assets_dir)
                    .join("resource_pack"),
            }),
        });
    }

    pub(crate) fn resources(&self) -> &dyn eternal_resources::ResourceManager {
        &self.resources
    }

    pub(crate) fn update_menu_music(&mut self, dt: f32) {
        self.audio.update_menu_music(dt);
    }

    pub(crate) fn reload_resource_theme(&mut self, theme: PanoramaTheme, renderer: &mut Renderer) {
        self.set_resource_theme(theme);
        self.reload_resources();
        renderer.reload_theme_assets(&self.resources);
        self.complete_resource_selection();
    }

    /// Activates the selection with nothing to prepare.
    pub(super) fn reload_resources(&mut self) {
        self.activate_resource_selection(None, |_| Ok(()))
            .expect("activation with nothing to prepare can't fail");
    }

    /// Catalog/source changes are not rolled back. Manager preparation retains
    /// its old view on failure.
    pub(super) fn activate_resource_selection<T>(
        &mut self,
        toggle: Option<(PackId, bool)>,
        prepare: impl FnOnce(&dyn eternal_resources::ResourceManager) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        self.activate_resource_toggles(toggle.as_slice(), true, prepare)
    }

    /// Activates the selection with `toggles` applied in order. `rescan`
    /// walks the pack folders first; the pack screen's toggles skip it, as
    /// the screen scanned them on a worker when it opened.
    pub(super) fn activate_resource_toggles<T>(
        &mut self,
        toggles: &[(PackId, bool)],
        rescan: bool,
        prepare: impl FnOnce(&dyn eternal_resources::ResourceManager) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        if rescan {
            self.resource_repository.reload();
        }
        self.resource_repository
            .set_enabled(&self.active_resource_ids);
        for (id, enable) in toggles {
            if *enable {
                self.resource_repository.select_pack(id);
            } else {
                self.resource_repository.disable_pack(id);
            }
        }
        let opened = self.resource_repository.open_all_enabled();
        let menu = &mut self.menu;
        let audio = &mut self.audio;
        let prepared = self
            .resources
            .reload_with_preparation(opened, prepare, |resources| {
                eternal_text::lang::load(resources);
                menu.load_splashes(resources);
                audio.reload_assets(resources);
            })?;
        self.asset_head_skins.clear();
        self.asset_head_skins_stale = true;
        self.head_skins_dirty = true;
        self.active_resource_ids = self.resource_repository.enabled_ids().to_vec();
        // Server packs are required like vanilla's, but still not the stock
        // assets the block cache was built from.
        let server_ids = &self.server_resource_ids;
        self.active_custom_resource_ids = self
            .resource_repository
            .enabled_packs()
            .filter(|pack| {
                !pack.enablement_config().required || server_ids.values().any(|id| id == pack.id())
            })
            .map(|pack| pack.id().clone())
            .collect();
        Ok(prepared)
    }

    pub(crate) fn resource_catalog(&self) -> &PackRepository {
        &self.resource_repository
    }

    pub(crate) fn completed_resource_packs(&self) -> &[eternal_resources::packs::Pack] {
        &self.completed_resource_packs
    }

    pub(crate) fn completed_resource_ids(&self) -> &[PackId] {
        &self.completed_custom_resource_ids
    }

    pub(crate) fn is_server_resource_pack(&self, id: &PackId) -> bool {
        self.server_resource_ids.values().any(|server| server == id)
    }

    pub(crate) fn is_completed_server_resource_pack(&self, id: &PackId) -> bool {
        self.completed_server_resource_ids.contains(id)
    }

    pub(crate) fn resource_completion_revision(&self) -> u64 {
        self.resource_completion_revision
    }

    pub(crate) fn asset_reload_revision(&self) -> u64 {
        self.asset_reload_revision
    }

    // Eternal: the folder scan's inputs, for a worker to run.
    pub(crate) fn folder_scan_params(&self) -> eternal_resources::packs::FolderScan {
        self.folder_resources.scan_params()
    }

    // Eternal: rebuilds the catalog from a scan a worker finished, so the
    // main thread reads no pack from the disk.
    pub(crate) fn rescan_resource_packs_with(
        &mut self,
        scanned: Vec<eternal_resources::packs::ScannedPack>,
    ) {
        self.folder_resources.set_scanned(scanned);
        self.resource_repository.reload();
    }

    pub(super) fn complete_resource_selection(&mut self) {
        self.completed_custom_resource_ids
            .clone_from(&self.active_custom_resource_ids);
        // Network draining can complete one reload and then fail another before
        // consumers observe it. Keep the successful catalog and classification.
        self.completed_resource_packs = self
            .resource_repository
            .available_packs()
            .cloned()
            .collect();
        self.completed_server_resource_ids = self.server_resource_ids.values().cloned().collect();
        self.resource_completion_revision = self.resource_completion_revision.wrapping_add(1);
        self.remember_resource_packs(); // Eternal
    }

    pub(crate) fn reload_resource_selection(
        &mut self,
        toggles: &[(PackId, bool)],
        renderer: &mut Renderer,
        game: Option<&mut GameState>,
    ) -> std::io::Result<()> {
        // Eternal: the models and atlas build on a worker; the swap happens
        // in `poll_reload`. Callers wait for one still building
        // (`reload_in_flight`) rather than block on it; this finishes one
        // only if they didn't.
        self.finish_pending_reload(renderer, game);
        let previous = self.active_resource_ids.clone();
        let inputs =
            self.activate_resource_toggles(toggles, false, Renderer::prepare_resource_inputs)?;
        self.spawn_reload(inputs, ReloadFollowUp::Selection);
        if let Some(pending) = &mut self.pending_reload {
            pending.previous = previous;
        }
        Ok(())
    }

    /// Eternal: whether a reload is still building on its worker.
    pub(crate) fn reload_in_flight(&self) -> bool {
        self.pending_reload.is_some()
    }

    // Eternal: starts building the models and atlas of a reload on a worker.
    pub(super) fn spawn_reload(
        &mut self,
        inputs: eternal_render::renderer::ResourceInputs,
        follow: ReloadFollowUp,
    ) {
        let handle = std::thread::Builder::new()
            .name("resource-reload".to_owned())
            .spawn(move || {
                let started = std::time::Instant::now();
                let built = inputs.build();
                tracing::info!(
                    "Resource reload built in {:.0} ms on a worker",
                    started.elapsed().as_secs_f32() * 1000.0
                );
                built
            })
            .expect("spawn resource reload thread");
        self.pending_reload = Some(PendingReload {
            handle,
            follow,
            previous: Vec::new(),
        });
    }

    /// Eternal: whether a server pack's reload is still building. Packets wait
    /// meanwhile, so a pop or the next push lands after `SuccessfullyLoaded`
    /// as in vanilla, which blocks its game thread through the reload.
    pub(crate) fn server_pack_reload_pending(&self) -> bool {
        self.pending_reload
            .as_ref()
            .is_some_and(|pending| matches!(pending.follow, ReloadFollowUp::ServerPack(_)))
    }

    /// Eternal: swaps in a reload the worker has finished. `connection` is what
    /// a server pack reports through; without one it waits for the game's
    /// drain.
    pub(crate) fn poll_reload(
        &mut self,
        connection: Option<&ConnectionHandle>,
        renderer: &mut Renderer,
        game: Option<&mut GameState>,
    ) {
        let Some(pending) = &self.pending_reload else {
            return;
        };
        if !pending.handle.is_finished()
            || (connection.is_none() && matches!(pending.follow, ReloadFollowUp::ServerPack(_)))
        {
            return;
        }
        if let Some(pending) = self.pending_reload.take() {
            self.complete_reload(pending, connection, renderer, game);
        }
    }

    /// Eternal: waits for a reload still building and swaps it in.
    pub(crate) fn finish_pending_reload(
        &mut self,
        renderer: &mut Renderer,
        game: Option<&mut GameState>,
    ) {
        if let Some(pending) = self.pending_reload.take() {
            self.complete_reload(pending, None, renderer, game);
        }
    }

    pub(super) fn apply_prepared(
        &mut self,
        renderer: &mut Renderer,
        game: Option<&mut GameState>,
        prepared: eternal_render::renderer::PreparedResources,
    ) {
        match game {
            Some(game) => self.reload_live_resource_assets(game, renderer, prepared),
            None => self.reload_pack_assets(renderer, prepared),
        }
    }

    pub(super) fn complete_reload(
        &mut self,
        pending: PendingReload,
        connection: Option<&ConnectionHandle>,
        renderer: &mut Renderer,
        mut game: Option<&mut GameState>,
    ) {
        let PendingReload {
            handle,
            follow,
            previous,
        } = pending;
        let prepared = handle.join();
        let loaded = prepared.is_ok();
        match prepared {
            Ok(prepared) => self.apply_prepared(renderer, game.as_deref_mut(), prepared),
            Err(_) => tracing::error!("Resource reload thread panicked"),
        }
        // Eternal: a pack toggle whose reload panicked goes back to the packs
        // before it. The resources had switched already and the renderer
        // hadn't, so blocks and the interface drew from different packs.
        if !loaded && matches!(follow, ReloadFollowUp::Selection) {
            self.active_resource_ids = previous;
            match self.activate_resource_toggles(&[], false, Renderer::prepare_resources) {
                Ok(prepared) => {
                    self.apply_prepared(renderer, game.as_deref_mut(), prepared);
                    self.complete_resource_selection();
                    self.remember_resource_packs();
                    tracing::warn!(
                        "Loading the chosen resource packs failed; went back to the packs before"
                    );
                    if let Some(game) = game.as_deref_mut() {
                        let red = [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0];
                        game.chat
                            .push_message(vec![eternal_text::text_span::TextSpan::new(
                            "Those resource packs failed to load; went back to the ones before."
                                .to_owned(),
                            red,
                        )]);
                    }
                }
                Err(error) => tracing::warn!(%error, "Couldn't go back to the previous packs"),
            }
            return;
        }
        let ReloadFollowUp::ServerPack(id) = follow else {
            return;
        };
        let action = if loaded {
            tracing::info!("Resource pack {id} loaded successfully");
            ResourcePackAction::SuccessfullyLoaded
        } else {
            ResourcePackAction::FailedReload
        };
        if let Some(connection) = connection {
            self.report_pack_status(connection, id, action);
        }
        // `markExistingPacksAsRemoved`: a pack that failed to load goes.
        if !loaded {
            match self.remove_server_resource_packs(Some(id), Renderer::prepare_resources) {
                Ok(Some(prepared)) => self.apply_prepared(renderer, game, prepared),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "Failed to pop server resource assets"),
            }
        }
    }
}
