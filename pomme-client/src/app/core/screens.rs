//! Menu input, display mode, the cursor, and opening screens.

#[allow(unused_imports)]
use super::*;

impl AppCore {
    pub fn build_menu_input(&mut self, dt: f32) -> MenuInput {
        if self.input.binding_capture_active() {
            self.menu_dpad.step(0, dt);
            return MenuInput {
                cursor: self.input.cursor_pos(),
                scroll_delta: self.input.consume_menu_scroll(),
                dt,
                binding_capture: true,
                binding_presses: self.input.take_binding_presses(),
                ..MenuInput::default()
            };
        }
        let credits_keys_down = credits_key_mask(|code| self.input.key_pressed(code));
        let credits_keys_pressed = credits_key_mask(|code| self.input.key_just_pressed(code));
        let dpad_dir = i32::from(self.input.gamepad_button_down(gilrs::Button::DPadRight))
            - i32::from(self.input.gamepad_button_down(gilrs::Button::DPadLeft));
        let gamepad_steps = self.menu_dpad.step(dpad_dir, dt);
        MenuInput {
            cursor: self.input.cursor_pos(),
            clicked: self.input.left_just_pressed(),
            right_clicked: self.input.right_just_pressed(),
            mouse_held: self.input.left_held(),
            events: self.input.drain_text_events(),
            shift: self.input.shift_held(),
            enter: self.input.enter_pressed(),
            escape: self.input.escape_pressed(),
            tab: self.input.tab_pressed(),
            f5: self.input.f5_pressed(),
            gamepad_steps,
            scroll_delta: self.input.consume_menu_scroll(),
            dt,
            credits_keys_down,
            credits_keys_pressed,
            ..MenuInput::default()
        }
    }

    /// Uses `mode` for the window and every sync after, whatever the saved
    /// one is.
    pub fn override_display_mode(&mut self, mode: DisplayMode) {
        self.display_mode = mode;
        self.display_mode_override = Some(mode);
    }

    /// The fullscreen key, vanilla `Window.toggleFullScreen`: windowed and
    /// back, the full-screen side being the last one used (Borderless at
    /// first); Settings' button still goes through all three. Saved, unless
    /// an override holds it.
    pub fn toggle_display_mode(&mut self, window: &Window) {
        if self.display_mode_override.is_some() {
            return;
        }
        let display_mode = match self.display_mode {
            DisplayMode::Windowed => self.full_screen_mode,
            _ => DisplayMode::Windowed,
        };
        self.menu
            .set_display_mode(display_mode, &self.input.key_bindings);
        self.sync_display_mode(window);
    }

    pub fn sync_display_mode(&mut self, window: &Window) {
        let wanted = self.display_mode_override.unwrap_or(self.menu.display_mode);
        if wanted != DisplayMode::Windowed {
            self.full_screen_mode = wanted;
        }
        if wanted != self.display_mode {
            self.display_mode = wanted;
            self.apply_display_mode(window);
        }
    }

    pub fn apply_display_mode(&mut self, window: &Window) {
        window.set_fullscreen(self.display_mode.fullscreen_for(window.current_monitor()));
        if self.display_mode == DisplayMode::Windowed {
            window.set_decorations(true);
        }
        // Eternal: Windows clips a locked cursor to where it was locked; the
        // window moved and resized under it, so it's locked again (GLFW's
        // `updateClipRect` on WM_SIZE/WM_MOVE, under vanilla).
        self.invalidate_cursor_grab_state();
    }

    pub fn invalidate_cursor_grab_state(&mut self) {
        self.os_grab_stale = true;
    }

    /// GLFW, under vanilla, lets a disabled cursor go while another window
    /// has focus; the refocus grab takes it back. winit doesn't, so the Start
    /// menu or an alt-tabbed window would find the cursor still hidden and
    /// clipped to this one.
    pub fn suspend_cursor_grab(&mut self, window: &Window) {
        if self.mouse_grabbed {
            self.free_os_cursor(window);
        }
    }

    pub fn apply_cursor_grab(&mut self, window: &Window, game: Option<&mut GameState>) {
        let captured =
            game.is_some_and(|g| g.input_live() && !g.dead && self.input.is_cursor_captured());
        if captured {
            self.grab_cursor(window);
        } else {
            self.release_cursor(window);
        }
    }

    /// Vanilla `MouseHandler.grabMouse`.
    pub(super) fn grab_cursor(&mut self, window: &Window) {
        let op = self.step_cursor(true);
        if op == CursorOp::Grab {
            // Vanilla centers on grab too; warp before locking, which
            // freezes the position on some platforms.
            self.center_cursor(window);
            self.lock_os_cursor(window);
        }
    }

    pub(super) fn step_cursor(&mut self, want: bool) -> CursorOp {
        let (op, grabbed, stale) = cursor_step(
            self.mouse_grabbed,
            self.os_grab_stale,
            want,
            self.unfocused_since.is_none(),
        );
        self.mouse_grabbed = grabbed;
        self.os_grab_stale = stale;
        op
    }

    /// The chunk radius to ask a server for, from the video settings.
    pub const fn view_distance(&self) -> u8 {
        self.menu.render_distance as u8
    }

    /// Eternal: the chunk radius the integrated server simulates, from the
    /// Simulation Distance option.
    pub const fn simulation_distance(&self) -> u8 {
        self.menu.simulation_distance as u8
    }

    /// Eternal: keeps Discord's presence in step with Settings and where
    /// the player is; it starts the first time it is enabled. Called every
    /// frame; nothing is sent unless something changed.
    /// Eternal: refreshes the signed-in account's token once it has expired
    /// (it lasts a day), at most every 5 minutes. A game started while
    /// Microsoft was unreachable (before Wi-Fi or a VPN came up) or left
    /// running past a day kept the dead token, and every online server
    /// refused the join with "the session is invalid".
    pub fn tick_session(&mut self) {
        if let Some(rx) = &self.session_refresh {
            match rx.try_recv() {
                Ok(Some(account))
                    if account.expires_at > self.user.expires_at
                        && uuid::Uuid::parse_str(&account.uuid).ok() == Some(self.user.uuid) =>
                {
                    tracing::info!("Sign-in refreshed");
                    self.user.access_token = Some(account.access_token);
                    self.user.expires_at = account.expires_at;
                    self.menu.set_account(
                        self.user.username.clone(),
                        self.user.access_token.clone(),
                        &self.input.key_bindings,
                    );
                    self.session_refresh = None;
                }
                Ok(_) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.session_refresh = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let expired = self.user.access_token.is_some()
            && self.user.expires_at != 0
            && now >= self.user.expires_at;
        if !expired
            || self
                .session_refresh_at
                .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(300))
        {
            return;
        }
        self.session_refresh_at = Some(Instant::now());
        self.session_refresh = Some(
            self.menu
                .refresh_session(&self.tokio_rt, self.user.uuid.to_string()),
        );
    }

    pub fn tick_discord(&mut self) {
        // Eternal: one game a computer talks to Discord: not a second window
        // on the same folder, an `--instance` or a `--no-discord` run.
        if cfg!(feature = "test-harness")
            || crate::args::LaunchExtras::get().no_discord
            || !eternal_client_services::logging::is_primary_instance()
        {
            return;
        }
        let options = &self.menu.discord;
        if self.presence.is_none() && options.enabled && !self.presence_tried {
            self.presence_tried = true;
            self.presence = DiscordPresence::start(
                eternal_client_services::update::version(),
                &self.version,
                options.clone(),
            );
        }
        if let Some(p) = &self.presence {
            p.set_options(options);
            p.set_state(self.discord_state.clone());
        }
    }

    /// Eternal: the joined server's name for the presence: its server list
    /// name, else its address.
    pub fn presence_server(&self) -> String {
        self.joined_server.as_ref().map_or_else(String::new, |s| {
            if s.name.trim().is_empty() || s.name == "Minecraft Server" {
                s.address.clone()
            } else {
                s.name.clone()
            }
        })
    }

    /// Every return from a world or server, before the title screen shows.
    /// Vanilla builds a fresh `TitleScreen` here, which rolls a new splash.
    pub fn return_to_menu(&mut self, gfx: &mut Gfx) {
        self.menu.restore_bench_render_distance();
        self.menu.end_server_preset();
        self.clear_server_resource_packs(&mut gfx.renderer);
        // Leaving the world still retires it if resource preparation failed.
        gfx.renderer.clear_chunk_meshes();
        gfx.renderer.reset_distant();
        self.discord_state = eternal_client_services::discord::PresenceState::InMenu;
        self.apply_cursor_grab(&gfx.window, None);
        self.menu.splash = None;
        self.menu.pick_splash();
    }

    /// Releases the cursor, warping it to the window center only when it was
    /// grabbed, like vanilla `MouseHandler.releaseMouse` (a screen opened from
    /// gameplay starts with a centered cursor).
    pub(super) fn release_cursor(&mut self, window: &Window) {
        if let CursorOp::Release { center } = self.step_cursor(false) {
            self.free_os_cursor(window);
            if center {
                self.center_cursor(window);
            }
        }
    }

    pub(super) fn lock_os_cursor(&mut self, window: &Window) {
        if !self.test_window {
            let grabbed = window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
            // Eternal: a refused grab left an invisible, free cursor whose
            // clicks landed in other windows; it stays visible until a
            // retry takes.
            match grabbed {
                Ok(()) => {
                    self.grab_refused_at = None;
                    window.set_cursor_visible(false);
                }
                Err(e) => {
                    if self.grab_refused_at.is_none() {
                        tracing::warn!("The system refused to capture the mouse ({e}); retrying");
                    }
                    self.grab_refused_at = Some(std::time::Instant::now());
                }
            }
        }
    }

    /// Eternal: tries a refused grab again about once a second while the
    /// game still wants the mouse and has focus.
    pub fn retry_cursor_grab(&mut self, window: &Window) {
        let due = self
            .grab_refused_at
            .is_some_and(|at| at.elapsed() >= std::time::Duration::from_secs(1));
        if due && self.mouse_grabbed && self.unfocused_since.is_none() {
            self.lock_os_cursor(window);
        }
    }

    pub(super) fn free_os_cursor(&mut self, window: &Window) {
        self.grab_refused_at = None;
        if !self.test_window {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            window.set_cursor_visible(true);
        }
    }

    /// Never warps the OS pointer while another window has focus, or in a
    /// test window.
    pub(super) fn center_cursor(&mut self, window: &Window) {
        let size = window.inner_size();
        let (x, y) = (size.width as f32 / 2.0, size.height as f32 / 2.0);
        if self.unfocused_since.is_none() && !self.test_window {
            let _ = window.set_cursor_position(winit::dpi::PhysicalPosition::new(x, y));
        }
        self.input.on_cursor_moved(x, y);
    }

    /// `Gui.setScreen` with a new screen: whatever is up goes, running its
    /// `removed()`, so an options screen saves and chat keeps its draft.
    pub(super) fn replace_screen(&mut self, connection: &ConnectionHandle, game: &mut GameState) {
        // Also when one menu replaces another, which `update_game` doesn't
        // see as a screen opening.
        self.input.screen_opened();
        game.close_sign_editor(&connection.packet_tx);
        // Eternal: a book screen goes too.
        game.close_book_screen();
        game.paused = false;
        self.menu
            .screen_removed(game.options_from_game, &self.input.key_bindings);
        game.options_from_game = false;
        game.options_close_to_game = false;
        game.close_creative_inventory();
        game.chat
            .close(eternal_client_core::ui::chat::ChatExitReason::Interrupted);
        game.game_mode_switcher = None;
        game.server_dialog = None;
    }

    /// `Minecraft.setScreen` for a screen over the whole game: whatever was
    /// open closes, any block breaking stops and the cursor comes free.
    pub(super) fn open_full_screen(
        &mut self,
        connection: &ConnectionHandle,
        window: &Window,
        game: &mut GameState,
    ) {
        game.interaction
            .stop_destroying_for_screen(&connection.packet_tx);
        self.replace_screen(connection, game);
        game.close_menu();
        self.release_cursor(window);
    }

    pub(crate) fn open_death_screen(
        &mut self,
        connection: &ConnectionHandle,
        window: &Window,
        game: &mut GameState,
        message: Option<String>,
    ) {
        self.open_full_screen(connection, window, game);
        if let Some(message) = message {
            game.death_message = message;
        }
        game.reset_death_screen();
        game.death_screen_open = true;
    }

    /// Vanilla `ClientPacketListener.handleGameEvent`'s `WIN_GAME`.
    pub(super) fn open_win_screen(
        &mut self,
        connection: &ConnectionHandle,
        window: &Window,
        game: &mut GameState,
    ) {
        self.open_full_screen(connection, window, game);
        game.respawn_sent = false;
        game.win_screen = Some(eternal_client_core::ui::win_screen::WinScreen::new(
            &self.resources,
            &self.user.username,
        ));
    }

    pub fn send_respawn(&mut self, connection: &ConnectionHandle, game: &mut GameState) {
        if game.respawn_sent {
            return;
        }
        connection
            .packet_tx
            .send(GamePacket::ClientCommand(ClientCommand::PerformRespawn));
        self.input.reset_toggle_keys();

        game.death_confirm = false;
        game.respawn_sent = true;
    }

    pub fn send_chat_message(&self, connection: &ConnectionHandle, msg: String) {
        connection.packet_tx.send_chat(msg);
    }
}
