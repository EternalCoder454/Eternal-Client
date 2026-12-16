//! An Eternal Client WebAssembly plugin: restyles the F3 screen and the
//! HUD, to show what UI edits reach. `.wasmui` in chat turns it on and off.
//!
//! Build: `cargo build -p example-wasm-ui --release --target
//! wasm32-unknown-unknown`, then copy
//! `target/wasm32-unknown-unknown/release/example_wasm_ui.wasm` into the
//! profile's `plugins` folder.

use eternal_wasm_sdk::{self as eternal, event, ui};

#[derive(Default)]
struct Restyle {
    on: bool,
}

const GREEN: ui::Color = [0.45, 1.0, 0.45, 1.0];
const GOLD: ui::Color = [1.0, 0.8, 0.25, 1.0];

impl Restyle {
    fn apply(&self) {
        ui::clear();
        if !self.on {
            return;
        }
        // F3: the FPS line in green, the right column a little smaller, and
        // the whole overlay moved off the corner.
        ui::edit(
            "debug",
            ui::Target::Text("fps".into()),
            ui::Action::Color(GREEN),
        );
        // Eternal's own debug cards (the other F3 style) are elements:
        // recolour the frame rate card's numbers and hide the network card.
        ui::edit(
            "debug.eternal",
            ui::Target::Text("FPS".into()),
            ui::Action::Color(GREEN),
        );
        ui::edit(
            "debug.eternal",
            ui::Target::Text("NETWORK".into()),
            ui::Action::Text("NET (edited by a plugin)".into()),
        );
        ui::edit(
            "debug",
            ui::Target::Id("debug/columns/right".into()),
            ui::Action::Scale(0.75),
        );
        ui::edit(
            "debug",
            ui::Target::Id("debug/columns/left".into()),
            ui::Action::Move { dx: 4.0, dy: 4.0 },
        );
        // The HUD, drawn as elements: tint its text gold.
        ui::edit(
            "hud",
            ui::Target::Kind("text".into()),
            ui::Action::Color(GOLD),
        );
        // Its pieces by name: the hotbar lifted 12 pixels,
        // the hunger bar hidden.
        ui::edit(
            "hud",
            ui::Target::Id("hud/hotbar".into()),
            ui::Action::Move { dx: 0.0, dy: -12.0 },
        );
        ui::edit(
            "hud",
            ui::Target::Id("hud/food".into()),
            ui::Action::Hide,
        );
        // And a label of the plugin's own at the top of the HUD.
        ui::insert(
            "hud",
            ui::Node::text("wasm_label", "WASM UI plugin", GOLD).style(|s| {
                s.anchor = Some(ui::Anchor::Top);
                s.offset = (0.0, 4.0);
                s.padding = [3.0, 2.0, 3.0, 1.0];
                s.background = Some([0.0, 0.0, 0.0, 0.5]);
            }),
        );
    }
}

impl eternal::Plugin for Restyle {
    fn load(&mut self) {
        self.on = true;
        self.apply();
        eternal::log("example-wasm-ui loaded");
    }

    fn event(&mut self, kind: u32, text: &str, _value: f64) -> bool {
        match kind {
            event::JOIN => {
                eternal::show("example-wasm-ui: type .wasmui to turn the restyle on or off");
                false
            }
            event::CHAT_SEND if text.trim() == ".wasmui" => {
                self.on = !self.on;
                self.apply();
                eternal::show(if self.on {
                    "UI restyle on"
                } else {
                    "UI restyle off"
                });
                true
            }
            _ => false,
        }
    }
}

eternal::plugin!(Restyle);
