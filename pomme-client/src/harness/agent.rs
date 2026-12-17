//! Eternal: what an AI agent driving the client reads besides the test
//! commands: the buttons on screen, the window and session, the crosshair's
//! target, a stream of events, and a discovery file per running client.

use std::path::PathBuf;
use std::sync::Mutex;

use crossbeam_channel::{Receiver, Sender, unbounded};
use eternal_game::player::interaction::HitResult;
use serde_json::{Value, json};

use crate::app::core::AppCore;
use crate::app::phases::AppPhase;
use crate::app::phases::in_game::GameState;

pub fn buttons() -> Value {
    Value::Array(
        super::buttons::all()
            .into_iter()
            .map(|(label, rect)| json!({ "label": label, "rect": rect }))
            .collect(),
    )
}

pub fn window_state(core: &AppCore, phase: &mut AppPhase) -> Value {
    let phase_name = super::exec::phase_name(phase);
    let screen = match &*phase {
        AppPhase::InGame { game, .. } => in_game_screen(game).to_owned(),
        _ => core.menu.screen_name(),
    };
    let window = phase.gfx_mut().map(|gfx| {
        let w = gfx.renderer.screen_width();
        let h = gfx.renderer.screen_height();
        json!({
            "size": [w, h],
            "gui_scale": core.menu.gui_scale(w as f32, h as f32),
            "minimized": gfx.window.is_minimized(),
            "title": gfx.window.title(),
        })
    });
    json!({
        "phase": phase_name,
        "screen": screen,
        "focused": core.unfocused_since.is_none(),
        "window": window,
        "server": eternal_net_client::net::connection::last_server(),
        "instance": crate::args::LaunchExtras::get().instance,
        "pid": std::process::id(),
    })
}

fn in_game_screen(game: &GameState) -> &'static str {
    if game.chat.is_open() {
        "chat"
    } else if game.paused {
        "pause"
    } else if game.open_menu_id().is_some() {
        "container"
    } else {
        "world"
    }
}

pub fn target(game: &GameState) -> Value {
    match game.interaction.target {
        Some(HitResult::Block(hit)) => {
            let p = hit.block_pos;
            let state = game.chunk_store.get_block_state(p.x, p.y, p.z);
            let data = game.block_registry.block_state_data(state);
            let properties: serde_json::Map<String, Value> = data
                .properties()
                .entries()
                .map(|(k, v)| (k.to_string(), json!(v.to_string())))
                .collect();
            json!({
                "kind": "block",
                "position": [p.x, p.y, p.z],
                "face": format!("{:?}", hit.face).to_lowercase(),
                "block": data.id().to_string(),
                "properties": properties,
            })
        }
        Some(HitResult::Entity(hit)) => {
            let kind = game
                .entity_store
                .living
                .get(&hit.entity_id)
                .map(|e| e.entity_type.to_str().to_owned())
                .or_else(|| {
                    game.non_living_store
                        .entities()
                        .find(|(id, _)| *id == hit.entity_id)
                        .map(|(_, e)| e.kind.to_str().to_owned())
                });
            let eye = game.player.position;
            json!({
                "kind": "entity",
                "id": hit.entity_id,
                "entity": kind,
                "position": [hit.entity_pos.x, hit.entity_pos.y, hit.entity_pos.z],
                "distance": eye.distance(hit.location),
            })
        }
        None => Value::Null,
    }
}

/// Connections that asked for events, and which (all when empty).
static SUBSCRIBERS: Mutex<Vec<(Vec<String>, Sender<Value>)>> = Mutex::new(Vec::new());

/// A new subscriber's events.
pub fn subscribe(events: Vec<String>) -> Receiver<Value> {
    let (tx, rx) = unbounded();
    SUBSCRIBERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push((events, tx));
    rx
}

fn emit(kind: &str, data: Value) {
    let mut subscribers = SUBSCRIBERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if subscribers.is_empty() {
        return;
    }
    let event = json!({ "event": kind, "data": data });
    subscribers.retain(|(wanted, tx)| {
        if !wanted.is_empty() && !wanted.iter().any(|w| w == kind) {
            return true;
        }
        tx.send(event.clone()).is_ok()
    });
}

fn anyone_listening() -> bool {
    !SUBSCRIBERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
}

/// What the last frame looked like, to emit events on changes.
#[derive(Default)]
pub struct Watch {
    phase: &'static str,
    screen: String,
    chat_lines: usize,
    health: Option<f32>,
}

impl Watch {
    /// Compares this frame with the last and emits what changed. Costs
    /// nothing until a connection subscribes.
    pub fn observe(&mut self, core: &AppCore, phase: &AppPhase) {
        if !anyone_listening() {
            return;
        }
        let name = super::exec::phase_name(phase);
        if name != self.phase {
            emit("phase", json!({ "from": self.phase, "to": name }));
            self.phase = name;
            if name != "in_game" {
                self.chat_lines = 0;
                self.health = None;
            }
        }
        let screen = match phase {
            AppPhase::InGame { game, .. } => in_game_screen(game).to_owned(),
            _ => core.menu.screen_name(),
        };
        if screen != self.screen {
            emit("screen", json!(screen));
            self.screen = screen;
        }
        let AppPhase::InGame { game, .. } = phase else {
            return;
        };
        let lines: Vec<String> = game.chat.message_texts().collect();
        if lines.len() > self.chat_lines {
            for line in &lines[self.chat_lines..] {
                emit("chat", json!(line));
            }
        }
        self.chat_lines = lines.len();
        let health = game.player.health;
        if self.health != Some(health) {
            if let Some(before) = self.health {
                emit("health", json!({ "from": before, "to": health }));
                if health <= 0.0 && before > 0.0 {
                    emit("death", Value::Null);
                }
            }
            self.health = Some(health);
        }
    }
}

/// Eternal: `<data folder>/instances/<pid>.json`, naming a client's harness
/// port so a tool can find every running client. Removed when the harness
/// is dropped; a tool skips files whose process is gone.
pub struct Discovery(PathBuf);

impl Discovery {
    pub fn write(port: u16) -> Option<Self> {
        let dir = pomme_dirs::layout().root().join("instances");
        std::fs::create_dir_all(&dir).ok()?;
        let path = dir.join(format!("{}.json", std::process::id()));
        let info = json!({
            "pid": std::process::id(),
            "port": port,
            "instance": crate::args::LaunchExtras::get().instance,
            "version": eternal_client_services::update::version(),
        });
        std::fs::write(&path, info.to_string()).ok()?;
        tracing::info!("Harness discovery file: {}", path.display());
        Some(Self(path))
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
