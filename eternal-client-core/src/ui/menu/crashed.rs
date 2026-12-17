//! Eternal: the screen the game opens on after a crash, with the report
//! `crash_report` wrote: copy it, open its folder, or carry on.

use std::path::PathBuf;

use super::*;

/// The screen to open on: the crash screen when a crash wasn't seen yet,
/// else the telemetry question while it was never answered. Test-harness
/// builds skip both, so one script's crash can't hold up the next script's
/// title screen.
pub fn startup_screen(game_dir: &Path, telemetry_asked: bool) -> Screen {
    if cfg!(any(test, feature = "test-harness")) {
        return Screen::Main;
    }
    match eternal_client_services::crash_report::take_unseen(game_dir) {
        Some((path, summary)) => Screen::Crashed(path, summary),
        None if !telemetry_asked => Screen::TelemetryConsent,
        None => Screen::Main,
    }
}

impl MainMenu {
    pub fn build_crashed(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let (path, summary): (PathBuf, String) = match &self.screen {
            Screen::Crashed(path, summary) => (path.clone(), summary.clone()),
            _ => return empty_result(),
        };
        if input.escape {
            self.set_screen(Screen::Main, key_bindings);
            return empty_result();
        }
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let line_h = common::LINE_HEIGHT as f32 * gs;
        let btn_h = common::BTN_H * gs;
        let btn_w = 98.0 * gs;
        let gap = 4.0 * gs;
        let max_w = (common::gui_size(screen_w, gs) - 50.0) * gs;
        let mut lines = vec![
            ("Eternal Client crashed last time.".to_owned(), WHITE),
            (String::new(), WHITE),
        ];
        for line in eternal_text::text::wrap_plain(&summary, max_w, |ch| {
            text_width_fn(ch.encode_utf8(&mut [0; 4]), fs)
        }) {
            lines.push((line, [1.0, 0.45, 0.45, 1.0]));
        }
        lines.push((String::new(), WHITE));
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        lines.push((format!("The full report is crash-reports/{name}"), COL_DIM));
        let total_h = lines.len() as f32 * line_h + 12.0 * gs + btn_h;
        let mut y = common::gui_centered(screen_h, total_h / gs, gs);
        let cx = common::gui_half_width(screen_w, gs);
        let mut elements = vec![MenuElement::BlurBackground];
        common::push_menu_background(&mut elements, screen_w, screen_h);
        for (text, color) in lines {
            elements.push(MenuElement::Text {
                x: cx,
                y,
                text,
                scale: fs,
                color,
                centered: true,
            });
            y += line_h;
        }
        y += 12.0 * gs;

        self.focus_advance(input);
        let mut ctx = self.make_focus_ctx(input);
        let mut any_hovered = false;
        let row_w = btn_w * 3.0 + gap * 2.0;
        let left = common::gui_centered(screen_w, row_w / gs, gs);
        let mut pressed = None;
        for (i, label) in ["Copy Report", "Open Folder", "Continue"]
            .into_iter()
            .enumerate()
        {
            if push_button_f(
                &mut elements,
                &mut ctx,
                &mut any_hovered,
                input.cursor,
                input.clicked,
                left + i as f32 * (btn_w + gap),
                y,
                btn_w,
                btn_h,
                gs,
                label,
                true,
            ) {
                pressed = Some(label);
            }
        }
        self.finish_focus(&ctx);
        match pressed {
            Some("Copy Report") => {
                if let Ok(report) = std::fs::read_to_string(&path) {
                    common::set_clipboard(&report);
                }
            }
            Some("Open Folder") => {
                if let Some(dir) = path.parent() {
                    let _ = open::that_detached(dir);
                }
            }
            // Eternal: the telemetry question still waits its turn.
            Some("Continue") if !self.telemetry.asked => {
                self.set_screen(Screen::TelemetryConsent, key_bindings)
            }
            Some("Continue") => self.set_screen(Screen::Main, key_bindings),
            _ => {}
        }
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: (input.clicked && any_hovered) || ctx.fired,
        }
    }
}
