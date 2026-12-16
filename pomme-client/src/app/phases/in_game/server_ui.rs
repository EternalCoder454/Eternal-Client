//! Chat actions, unattended commands, screenshots, server dialogs and the
//! screens a server opens.

#[allow(unused_imports)]
use super::*;

pub(crate) fn handle_chat_ui_action(
    action: ChatUiAction,
    core: &mut AppCore,
    connection: &ConnectionHandle,
    game: &mut GameState,
) {
    match action {
        ChatUiAction::OpenUrl(url) => {
            let Ok(url) = pomme_text::parse_untrusted_url(url) else {
                return;
            };
            eternal_client_core::util::open_url(&url);
        }
        ChatUiAction::OpenChatSettings => {
            game.chat.close_for_settings();
            core.menu.open_chat_settings(&core.input.key_bindings);
            game.options_from_game = true;
            game.paused = true;
        }
        ChatUiAction::RunCommand(command) => {
            handle_unattended_command(&command, connection, game);
        }
        ChatUiAction::RunCommandUnsigned(command) => {
            connection
                .packet_tx
                .send_raw(eternal_net_client::net::chat::encode_outbound_command(
                    &command,
                ));
        }
        ChatUiAction::Custom { id, payload } => connection.packet_tx.send_custom_click(id, payload),
        // The chat screen stays as the dialog's `previousScreen`.
        ChatUiAction::ShowDialog(dialog) => {
            game.open_server_dialog(eternal_game::dialog::DialogReference::Holder(dialog));
        }
    }
}

pub(crate) fn handle_unattended_command(
    command: &str,
    connection: &ConnectionHandle,
    game: &mut GameState,
) {
    use eternal_client_core::ui::chat::CommandConfirmationKind;
    use eternal_net::commands::UnattendedCommandCheck;

    let command = command.strip_prefix('/').unwrap_or(command);
    let check = game
        .command_tree
        .as_ref()
        .map_or(UnattendedCommandCheck::ParseErrors, |tree| {
            tree.verify_unattended(command)
        });
    match CommandConfirmationKind::for_check(check) {
        Some(kind) => game
            .chat
            .request_command_confirmation(command.to_owned(), kind),
        None => {
            connection
                .packet_tx
                .send_raw(eternal_net_client::net::chat::encode_outbound_command(
                    command,
                ));
            // `setScreen(screenAfterCommand)` re-adds ChatScreen, whose
            // `removed` resets the scroll.
            game.chat.reset_chat_scroll();
        }
    }
}

/// Finished F2 captures announce in chat (vanilla `screenshot.success`: the
/// bare filename, underlined), on the connect screen as in game.
pub(crate) fn announce_screenshots(gfx: &mut Gfx, game: &mut GameState) {
    // TODO: vanilla makes the filename a clickable open-file link; pomme chat
    // has no click handling yet.
    use eternal_text::text_span::TextSpan;
    for result in gfx.renderer.take_screenshot_messages() {
        let spans = match result {
            Ok(name) => {
                let mut file = TextSpan::new(name, common::WHITE);
                file.underline = true;
                vec![
                    TextSpan::new("Saved screenshot as ".into(), common::WHITE),
                    file,
                ]
            }
            Err(err) => vec![TextSpan::new(
                format!("Couldn't save screenshot: {err}"),
                common::WHITE,
            )],
        };
        game.chat.push_message(spans);
    }
}

/// Drops the dialog if the input just handled finished it, then carries out
/// the action it reported.
pub(crate) fn settle_server_dialog(
    action: Option<eternal_client_core::ui::server_dialog::ServerDialogAction>,
    core: &mut AppCore,
    connection: &ConnectionHandle,
    game: &mut GameState,
) {
    use eternal_client_core::ui::server_dialog::ServerDialogAction;

    // Vanilla swaps in the after-action screen only where the click event
    // reaches `setScreen` (`DialogScreen.runAction`).
    let (activate, follow_up) = match action {
        None => (false, None),
        // `Screen.clickUrlAction`: the confirm screen replaces the dialog,
        // while opening the link straight away (or chat links being off)
        // leaves the screen alone.
        Some(ServerDialogAction::OpenUrl(url)) => match game.chat.request_open_url(url) {
            Some(action) => (false, Some(action)),
            None => (game.chat.has_pending_modal_prompt(), None),
        },
        // `ClientConfigurationPacketListenerImpl.createDialogAccess`.
        Some(ServerDialogAction::RunCommand(command)) if game.configuring => {
            tracing::warn!(
                "Commands are not supported in configuration phase, trying to run '{command}'"
            );
            (false, None)
        }
        Some(ServerDialogAction::RunCommand(command)) => {
            (true, Some(ChatUiAction::RunCommand(command)))
        }
        Some(ServerDialogAction::Custom { id, payload }) => {
            (true, Some(ChatUiAction::Custom { id, payload }))
        }
        // `showDialog` only warns when the dialog doesn't resolve, leaving the
        // current one up.
        Some(ServerDialogAction::ShowDialog(reference)) => {
            game.open_server_dialog(reference);
            (false, None)
        }
        // `Screen.defaultHandleClickEvent`: into the chat under the dialog
        // (if any), then the dialog's after-action.
        Some(ServerDialogAction::SuggestCommand(text)) => {
            game.chat.suggest(text);
            (true, None)
        }
        // `DialogScreen.WarningScreen`'s Disconnect.
        Some(ServerDialogAction::Disconnect(reason)) => {
            game.server_dialog = None;
            game.dialog_disconnect = Some(eternal_text::chat_component::ComponentText::plain_text(
                &reason,
            ));
            return;
        }
    };
    if activate && let Some(dialog) = game.server_dialog.as_mut() {
        dialog.activate();
    }
    if game
        .server_dialog
        .as_ref()
        .is_some_and(|dialog| dialog.is_finished())
    {
        game.server_dialog = None;
    }
    if let Some(action) = follow_up {
        handle_chat_ui_action(action, core, connection, game);
    }
}

/// The server dialog and the confirm screen a chat or dialog link opens over
/// it, with their clicks settled. The connecting screen shares it for
/// configuration-phase dialogs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_server_screens(
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    core: &mut AppCore,
    gfx: &Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    // The client tick count, or `None` where the phase runs no game ticks.
    tick: Option<u64>,
    text_events: &[eternal_client_core::ui::text_edit::TextInputEvent],
) {
    // The pack prompt replaces whatever screen was up until it's answered.
    if let Some(prompt) = game.pack_prompt.as_mut() {
        elements.push(MenuElement::BlurBackground);
        let cursor = core.input.cursor_pos();
        if prompt.build(
            elements,
            sw,
            sh,
            gs,
            cursor,
            core.input.left_just_pressed(),
            &|spans| gfx.renderer.menu_spans_width(spans, common::FONT_SIZE),
        ) {
            core.audio.play_ui_click();
        }
        core.input.clear_just_pressed_actions();
        core.apply_cursor_grab(&gfx.window, Some(game));
        return;
    }

    // Eternal: `CodeOfConductScreen`, which answers the configuration phase.
    if let Some(prompt) = game.code_of_conduct.as_mut() {
        elements.push(MenuElement::BlurBackground);
        let cursor = core.input.cursor_pos();
        let wheel = core.input.consume_menu_scroll();
        let before = prompt.answer;
        prompt.build(
            elements,
            sw,
            sh,
            gs,
            cursor,
            core.input.left_just_pressed(),
            wheel,
            &|spans| gfx.renderer.menu_spans_width(spans, common::FONT_SIZE),
        );
        if prompt.answer != before {
            core.audio.play_ui_click();
        }
        core.input.clear_just_pressed_actions();
        core.apply_cursor_grab(&gfx.window, Some(game));
        return;
    }

    let modal_open = game.chat.has_pending_modal_prompt();
    if let Some(dialog) = game.server_dialog.as_mut() {
        // The dialog types while it is the top screen; a confirm screen over
        // it takes the keyboard instead.
        if !modal_open {
            let fs = common::FONT_SIZE * gs;
            dialog.handle_text_input(text_events, gs, &|s| gfx.renderer.menu_text_width(s, fs));
        }
        let scroll = core.input.consume_menu_scroll();
        if scroll != 0.0 && !modal_open {
            dialog.handle_scroll(scroll);
        }
        // Vanilla's `DialogScreen` keeps `Screen`'s blurred background.
        elements.push(MenuElement::BlurBackground);
        let action = dialog.build(
            elements,
            sw,
            sh,
            gs,
            eternal_client_core::ui::server_dialog::WidgetInput {
                cursor: core.input.cursor_pos(),
                clicked: core.input.left_just_pressed() && !modal_open,
                held: core.input.left_held() && !modal_open,
                shift: core.input.shift_held(),
                activate: !modal_open
                    && (core.input.enter_pressed()
                        || core.input.key_just_pressed(winit::keyboard::KeyCode::Space)),
                arrow_steps: i32::from(
                    core.input
                        .key_just_pressed(winit::keyboard::KeyCode::ArrowRight),
                ) - i32::from(
                    core.input
                        .key_just_pressed(winit::keyboard::KeyCode::ArrowLeft),
                ),
                tick,
                advanced_tooltips: core.menu.advanced_item_tooltips,
            },
            &|t, s| gfx.renderer.menu_text_width(t, s),
            &|spans, s| gfx.renderer.menu_spans_width(spans, s),
        );
        if dialog.take_click_sound() {
            core.audio.play_ui_click();
        }
        settle_server_dialog(action, core, connection, game);
        core.input.clear_just_pressed_actions();
        core.apply_cursor_grab(&gfx.window, Some(game));
    }

    if game.chat.has_pending_modal_prompt() {
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed();
        // `AbstractButton.onClick` plays the click; this is the same
        // last-frame hit test the modal presses with.
        if clicked && game.chat.hovering_clickable(cursor, false) {
            core.audio.play_ui_click();
        }
        if let Some(action) =
            game.chat
                .build_modal_prompt(elements, sw, sh, gs, cursor, clicked, &|spans, s| {
                    gfx.renderer.menu_spans_width(spans, s)
                })
        {
            handle_chat_ui_action(action, core, connection, game);
        }
        core.input.clear_just_pressed_actions();
        core.apply_cursor_grab(&gfx.window, Some(game));
    }
}

/// A key press while a server dialog is the top screen: Escape cancels it,
/// Tab cycles its text fields, and anything else types. A confirm screen the
/// dialog raised sits above it and answers Escape first.
pub(crate) fn server_dialog_key(
    code: winit::keyboard::KeyCode,
    event: &winit::event::KeyEvent,
    core: &mut AppCore,
    window: &winit::window::Window,
    connection: &ConnectionHandle,
    game: &mut GameState,
) {
    use winit::keyboard::KeyCode;

    // Eternal: `CodeOfConductScreen.shouldCloseOnEsc` is false.
    if game.code_of_conduct.is_some() {
        core.input.clear_action(input::Action::OpenMenu);
        return;
    }
    if let Some(prompt) = game.pack_prompt.as_mut() {
        // `ConfirmScreen.keyPressed` answers Escape with `accept(false)`.
        if core.input.key_bindings.matches_key(Action::Close, code) {
            prompt.answer = Some(false);
            core.input.clear_action(input::Action::OpenMenu);
        } else {
            core.input.on_menu_key_event(event);
        }
        return;
    }
    if game.chat.has_pending_modal_prompt() {
        // `ConfirmScreen` answers Escape with `accept(false)`, which returns
        // to the screen under it.
        if core.input.key_bindings.matches_key(Action::Close, code) {
            game.escape_chat();
            core.input.clear_action(input::Action::OpenMenu);
            core.apply_cursor_grab(window, Some(game));
        } else {
            core.input.on_menu_key_event(event);
        }
        return;
    }
    match code {
        _ if core.input.key_bindings.matches_key(Action::Close, code) => {
            let action = game
                .server_dialog
                .as_mut()
                .and_then(|dialog| dialog.handle_escape());
            settle_server_dialog(action, core, connection, game);
            core.input.clear_action(input::Action::OpenMenu);
            core.apply_cursor_grab(window, Some(game));
        }
        KeyCode::Tab => {
            if let Some(dialog) = game.server_dialog.as_mut() {
                dialog.handle_tab(core.input.shift_held());
            }
        }
        _ => core.input.on_menu_key_event(event),
    }
}

/// Carry out the button/dismiss action a benchmark result overlay reported,
/// targeting the matching benchmark's result/upload fields.
pub(super) fn apply_result_action(
    action: common::ResultAction,
    kind: ResultKind,
    status: Option<UploadStatus>,
    json: String,
    core: &mut AppCore,
    gfx: &Gfx,
    game: &mut GameState,
) {
    match action {
        common::ResultAction::StartUpload => {
            let handle = Some(upload_result(&core.tokio_rt, json));
            match kind {
                ResultKind::Fps => game.benchmark_upload = handle,
                ResultKind::ChunkLoad => game.chunk_load_upload = handle,
            }
        }
        common::ResultAction::Recopy => {
            if let Some(UploadStatus::Done { url, .. }) = status {
                common::set_clipboard(&url);
            }
        }
        common::ResultAction::Dismiss => {
            match kind {
                ResultKind::Fps => {
                    game.benchmark_result = None;
                    game.benchmark_upload = None;
                }
                ResultKind::ChunkLoad => {
                    game.chunk_load_result = None;
                    game.chunk_load_upload = None;
                }
            }
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        common::ResultAction::None => {}
    }
}
