//! An example Eternal Client plugin: a small panel in the top left with the
//! player's coordinates, facing, frame rate and time in the world.
//!
//! Press H in game, or type `.hud` in chat, to show or hide it.
//!
//! Build it with `cargo build --release -p example-hud` and copy
//! `target/release/libexample_hud.so` into the game's `plugins` folder.

use eternal_plugin_api::{Ctx, Flow, Plugin, argb, export_plugin};

const TOGGLE_KEY: &str = "key.keyboard.h";
const COMMAND: &str = ".hud";

struct ExampleHud {
    shown: bool,
    /// Client ticks since joining: 20 a second.
    ticks: u64,
}

impl ExampleHud {
    fn toggle(&mut self, ctx: &mut Ctx) {
        self.shown = !self.shown;
        ctx.show_chat(if self.shown {
            "[Example HUD] shown"
        } else {
            "[Example HUD] hidden"
        });
    }
}

/// Vanilla's facing names: yaw 0 looks south, 90 west.
fn facing(yaw: f32) -> &'static str {
    match ((yaw / 90.0).round() as i32).rem_euclid(4) {
        0 => "South (+Z)",
        1 => "West (-X)",
        2 => "North (-Z)",
        _ => "East (+X)",
    }
}

impl Plugin for ExampleHud {
    const NAME: &'static str = "Example HUD";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    fn load(ctx: &mut Ctx) -> Self {
        ctx.info("ready: press H or type .hud");
        Self {
            shown: true,
            ticks: 0,
        }
    }

    fn join(&mut self, ctx: &mut Ctx) {
        self.ticks = 0;
        ctx.show_chat("[Example HUD] loaded: press H or type .hud to toggle");
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.ticks += 1;
    }

    fn hud(&mut self, ctx: &mut Ctx) {
        if !self.shown {
            return;
        }
        let Some(player) = ctx.player() else {
            return;
        };
        let screen = ctx.screen();
        let seconds = self.ticks / 20;
        let lines = [
            format!("XYZ {:.1} / {:.1} / {:.1}", player.x, player.y, player.z),
            format!("Facing {}", facing(player.yaw)),
            format!("{} FPS", screen.fps),
            format!("In world {}:{:02}", seconds / 60, seconds % 60),
        ];

        let width = lines
            .iter()
            .map(|line| ctx.text_width(line))
            .fold(0.0, f32::max);
        let (x, y, line_height) = (4.0, 4.0, 10.0);
        ctx.draw_rect(
            x - 2.0,
            y - 2.0,
            width + 4.0,
            lines.len() as f32 * line_height + 2.0,
            argb(0x90, 0, 0, 0),
        );
        for (i, line) in lines.iter().enumerate() {
            let color = if i == 0 {
                argb(0xFF, 0x55, 0xFF, 0xFF)
            } else {
                argb(0xFF, 0xFF, 0xFF, 0xFF)
            };
            ctx.draw_text(x, y + i as f32 * line_height, line, color);
        }
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, key: &str) -> Flow {
        if key == TOGGLE_KEY {
            self.toggle(ctx);
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn chat_send(&mut self, ctx: &mut Ctx, message: &str) -> Flow {
        if message.trim() == COMMAND {
            self.toggle(ctx);
            return Flow::Cancel;
        }
        Flow::Continue
    }
}

export_plugin!(ExampleHud);

#[cfg(test)]
mod tests {
    use super::facing;

    #[test]
    fn facing_matches_vanilla_yaw() {
        assert_eq!(facing(0.0), "South (+Z)");
        assert_eq!(facing(90.0), "West (-X)");
        assert_eq!(facing(-180.0), "North (-Z)");
        assert_eq!(facing(-90.0), "East (+X)");
        assert_eq!(facing(359.0), "South (+Z)");
    }
}
