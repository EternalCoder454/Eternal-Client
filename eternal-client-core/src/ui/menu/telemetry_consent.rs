//! Eternal: the one-time question about telemetry
//! (`eternal_client_services::telemetry`). It opens on the first start
//! (after the crash screen, if a crash wasn't seen), with every part off;
//! the player turns on what they like and carries on. Settings > Telemetry
//! changes it later.

use eternal_client_services::telemetry::TelemetryOptions;

use super::*;

pub const CRASH: &str = "Crash Reports:";
pub const PERFORMANCE: &str = "Performance Stats:";
pub const HARDWARE: &str = "Hardware Info:";

/// Each part: its label, what it sends.
pub const PARTS: [(&str, &str); 3] = [
    (
        CRASH,
        "When the game crashes: the error, where it happened and the end of the log, \
         with your names and folders taken out.",
    ),
    (
        PERFORMANCE,
        "Frame rate, frame times and memory per session, with the main graphics settings.",
    ),
    (
        HARDWARE,
        "Your system, processor, memory, graphics card and driver, and screen size.",
    ),
];

pub const NEVER_SENT: &str =
    "Never sent: your account or name, servers, worlds, chat, or where you are.";

/// Flips the part `label` names; false when it names none.
pub fn flip(options: &mut TelemetryOptions, label: &str) -> bool {
    let flag = if label.starts_with(CRASH) {
        &mut options.crash_reports
    } else if label.starts_with(PERFORMANCE) {
        &mut options.performance
    } else if label.starts_with(HARDWARE) {
        &mut options.hardware
    } else {
        return false;
    };
    *flag = !*flag;
    true
}

pub fn is_on(options: &TelemetryOptions, label: &str) -> bool {
    match label {
        CRASH => options.crash_reports,
        PERFORMANCE => options.performance,
        _ => options.hardware,
    }
}

impl MainMenu {
    pub fn build_telemetry_consent(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        if input.escape {
            self.finish_telemetry_consent(key_bindings);
            return empty_result();
        }
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let line_h = common::LINE_HEIGHT as f32 * gs;
        let btn_h = common::BTN_H * gs;
        let btn_w = 200.0 * gs;
        let gap = 4.0 * gs;
        let max_w = (common::gui_size(screen_w, gs) - 40.0).min(320.0) * gs;
        let wrap = |text: &str| {
            eternal_text::text::wrap_plain(text, max_w, |ch| {
                text_width_fn(ch.encode_utf8(&mut [0; 4]), fs)
            })
        };
        let intro = wrap(
            "Eternal Client can send a few anonymous reports to its developers, to find \
             crashes and make it faster. It's entirely up to you: everything is off unless \
             you turn it on, and Settings > Telemetry changes it any time.",
        );
        let never = wrap(NEVER_SENT);
        let total_h = line_h * (2 + intro.len() + never.len()) as f32
            + (btn_h + gap) * 4.0
            + line_h * 3.0
            + 16.0 * gs;
        let mut y = common::gui_centered(screen_h, total_h / gs, gs).max(4.0 * gs);
        let cx = common::gui_half_width(screen_w, gs);
        let mut elements = vec![MenuElement::BlurBackground];
        common::push_menu_background(&mut elements, screen_w, screen_h);
        elements.push(MenuElement::Text {
            x: cx,
            y,
            text: "Help improve Eternal Client".into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        y += line_h * 2.0;
        for line in intro {
            elements.push(MenuElement::Text {
                x: cx,
                y,
                text: line,
                scale: fs,
                color: COL_DIM,
                centered: true,
            });
            y += line_h;
        }
        y += 8.0 * gs;

        self.focus_advance(input);
        let mut ctx = self.make_focus_ctx(input);
        let mut any_hovered = false;
        let left = common::gui_centered(screen_w, btn_w / gs, gs);
        let mut flipped = None;
        let mut described = None;
        for (label, what) in PARTS {
            let on = is_on(&self.telemetry, label);
            let text = format!("{label} {}", if on { "ON" } else { "OFF" });
            if common::hit_test(input.cursor, [left, y, btn_w, btn_h]) {
                described = Some(what);
            }
            if push_button_f(
                &mut elements,
                &mut ctx,
                &mut any_hovered,
                input.cursor,
                input.clicked,
                left,
                y,
                btn_w,
                btn_h,
                gs,
                &text,
                true,
            ) {
                flipped = Some(label);
            }
            y += btn_h + gap;
        }
        // What the hovered part sends, else what's never sent.
        let lines = match described {
            Some(what) => wrap(what),
            None => never,
        };
        let block = line_h * 3.0;
        let mut ty = y + 2.0 * gs;
        for line in lines.into_iter().take(3) {
            elements.push(MenuElement::Text {
                x: cx,
                y: ty,
                text: line,
                scale: fs,
                color: COL_DIM,
                centered: true,
            });
            ty += line_h;
        }
        y += block + 6.0 * gs;
        let done = push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            input.cursor,
            input.clicked,
            left,
            y,
            btn_w,
            btn_h,
            gs,
            "Done",
            true,
        );
        self.finish_focus(&ctx);
        if let Some(label) = flipped {
            flip(&mut self.telemetry, label);
            eternal_client_services::telemetry::set_options(&self.telemetry);
        }
        if done {
            self.finish_telemetry_consent(key_bindings);
        }
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: (input.clicked && any_hovered) || ctx.fired,
        }
    }

    /// Saves the answer: asked, with whatever parts were turned on.
    fn finish_telemetry_consent(&mut self, key_bindings: &KeyBindings) {
        self.telemetry.asked = true;
        eternal_client_services::telemetry::set_options(&self.telemetry);
        self.save_settings(key_bindings);
        if self.telemetry.crash_reports {
            eternal_client_services::telemetry::upload_crashes();
        }
        self.set_screen(Screen::Main, key_bindings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_flips_by_its_row_label() {
        let mut o = TelemetryOptions::default();
        assert!(flip(&mut o, "Crash Reports: OFF"));
        assert!(flip(&mut o, "Hardware Info: OFF"));
        assert!(!flip(&mut o, "Done"));
        assert!(o.crash_reports && o.hardware && !o.performance);
        assert!(is_on(&o, CRASH) && !is_on(&o, PERFORMANCE));
    }
}
