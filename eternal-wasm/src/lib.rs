//! WebAssembly plugins.
//!
//! A `.wasm` file in the profile's `plugins` folder runs in an interpreter
//! (wasmi) with no access to files, the network or the machine: all it can
//! do is call the game's functions below. Each call into it has a budget of
//! instructions; one that runs past it (a loop that never ends) is stopped,
//! and the plugin with it.
//!
//! The guest ABI (module `eternal`), all text UTF-8 as `(pointer, length)`:
//!
//! | import | does |
//! |---|---|
//! | `log(ptr, len)` | writes to the game's log |
//! | `show(ptr, len)` | a chat line only the player sees |
//! | `send(ptr, len)` | a chat line or `/command` sent to the server |
//! | `ui_edit(ptr, len) -> i32` | adds a UI edit (JSON, `eternal_gui::Edit`); 0, or -1 for bad JSON |
//! | `ui_clear()` | removes the plugin's UI edits |
//! | `ui_surfaces(ptr, cap) -> i32` | last frame's surfaces and their nodes as JSON; writes it if it fits in `cap`, returns its length |
//!
//! and its exports: `memory`, `eternal_alloc(len) -> ptr` (room for the
//! game to write an event's text), `eternal_on_event(kind, ptr, len, value)
//! -> reply` (the native plugin API's events and replies), and optionally
//! `eternal_on_load()`. The `eternal-wasm-sdk` crate wraps all of this.

use wasmi::{Caller, Config, Engine, Extern, Instance, Linker, Memory, Module, Store, TypedFunc};

/// Instructions one call may run: some tens of milliseconds at most.
const FUEL_PER_CALL: u64 = 20_000_000;
/// Linear memory a plugin may grow to.
const MAX_MEMORY_BYTES: usize = 64 << 20;

/// What a plugin asked for during a call, taken by the game after it.
#[derive(Default)]
pub struct Requests {
    pub show: Vec<String>,
    pub send: Vec<String>,
}

struct State {
    /// The plugin's UI edits are made under this owner.
    owner: String,
    requests: Requests,
    limits: wasmi::StoreLimits,
}

pub struct Plugin {
    store: Store<State>,
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    on_event: Option<TypedFunc<(i32, i32, i32, f64), i32>>,
}

fn read_str(caller: &Caller<'_, State>, ptr: i32, len: i32) -> Option<String> {
    let memory = caller.get_export("memory")?.into_memory()?;
    let data = memory.data(caller);
    let start = usize::try_from(ptr).ok()?;
    let end = start.checked_add(usize::try_from(len).ok()?)?;
    String::from_utf8(data.get(start..end)?.to_vec()).ok()
}

fn engine() -> Engine {
    let mut config = Config::default();
    config.consume_fuel(true);
    Engine::new(&config)
}

impl Plugin {
    /// Compiles and starts a plugin; `owner` names its UI edits.
    pub fn load(bytes: &[u8], owner: &str) -> Result<Self, String> {
        let engine = engine();
        let module = Module::new(&engine, bytes).map_err(|e| format!("not a valid plugin: {e}"))?;
        let mut store = Store::new(
            &engine,
            State {
                owner: owner.to_owned(),
                requests: Requests::default(),
                limits: wasmi::StoreLimitsBuilder::new()
                    .memory_size(MAX_MEMORY_BYTES)
                    .build(),
            },
        );
        store.limiter(|state| &mut state.limits);
        let mut linker = Linker::<State>::new(&engine);
        let wrap = |e: wasmi::errors::LinkerError| e.to_string();
        linker
            .func_wrap(
                "eternal",
                "log",
                |caller: Caller<'_, State>, ptr: i32, len: i32| {
                    if let Some(text) = read_str(&caller, ptr, len) {
                        tracing_log(&caller.data().owner, &text);
                    }
                },
            )
            .map_err(wrap)?
            .func_wrap(
                "eternal",
                "show",
                |mut caller: Caller<'_, State>, ptr: i32, len: i32| {
                    if let Some(text) = read_str(&caller, ptr, len) {
                        caller.data_mut().requests.show.push(text);
                    }
                },
            )
            .map_err(wrap)?
            .func_wrap(
                "eternal",
                "send",
                |mut caller: Caller<'_, State>, ptr: i32, len: i32| {
                    if let Some(text) = read_str(&caller, ptr, len) {
                        caller.data_mut().requests.send.push(text);
                    }
                },
            )
            .map_err(wrap)?
            .func_wrap(
                "eternal",
                "ui_edit",
                |caller: Caller<'_, State>, ptr: i32, len: i32| -> i32 {
                    let Some(text) = read_str(&caller, ptr, len) else {
                        return -1;
                    };
                    match serde_json::from_str::<eternal_gui::Edit>(&text) {
                        Ok(mut edit) => {
                            edit.owner = caller.data().owner.clone();
                            eternal_gui::edit::add(edit);
                            0
                        }
                        Err(e) => {
                            tracing_log(&caller.data().owner, &format!("bad UI edit: {e}"));
                            -1
                        }
                    }
                },
            )
            .map_err(wrap)?
            .func_wrap("eternal", "ui_clear", |caller: Caller<'_, State>| {
                eternal_gui::edit::clear_owner(&caller.data().owner);
            })
            .map_err(wrap)?
            .func_wrap(
                "eternal",
                "ui_surfaces",
                |mut caller: Caller<'_, State>, ptr: i32, cap: i32| -> i32 {
                    let json =
                        serde_json::to_vec(&eternal_gui::frame::surfaces()).unwrap_or_default();
                    let len = i32::try_from(json.len()).unwrap_or(i32::MAX);
                    if len <= cap
                        && let Some(memory) =
                            caller.get_export("memory").and_then(Extern::into_memory)
                    {
                        let _ = memory.write(&mut caller, ptr as u32 as usize, &json);
                    }
                    len
                },
            )
            .map_err(wrap)?;
        store.set_fuel(FUEL_PER_CALL).map_err(|e| e.to_string())?;
        let instance: Instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|e| format!("did not start: {e}"))?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or("exports no memory")?;
        let alloc = instance
            .get_typed_func::<i32, i32>(&store, "eternal_alloc")
            .map_err(|_| "exports no eternal_alloc")?;
        let on_event = instance
            .get_typed_func::<(i32, i32, i32, f64), i32>(&store, "eternal_on_event")
            .ok();
        let on_load = instance
            .get_typed_func::<(), ()>(&store, "eternal_on_load")
            .ok();
        let mut plugin = Self {
            store,
            memory,
            alloc,
            on_event,
        };
        if let Some(on_load) = on_load {
            plugin.refuel()?;
            on_load
                .call(&mut plugin.store, ())
                .map_err(|e| format!("failed in load: {e}"))?;
        }
        Ok(plugin)
    }

    fn refuel(&mut self) -> Result<(), String> {
        self.store
            .set_fuel(FUEL_PER_CALL)
            .map_err(|e| e.to_string())
    }

    /// Sends one event; returns the plugin's reply
    /// (`eternal_plugin_api::reply`). An error means it trapped or ran out of
    /// time: stop calling it.
    pub fn event(&mut self, kind: u32, text: &str, value: f64) -> Result<u32, String> {
        let Some(on_event) = self.on_event else {
            return Ok(0);
        };
        self.refuel()?;
        let len = i32::try_from(text.len()).map_err(|_| "text too long")?;
        let ptr = if len > 0 {
            let ptr = self
                .alloc
                .call(&mut self.store, len)
                .map_err(|e| e.to_string())?;
            self.memory
                .write(&mut self.store, ptr as u32 as usize, text.as_bytes())
                .map_err(|e| e.to_string())?;
            ptr
        } else {
            0
        };
        self.refuel()?;
        let reply = on_event
            .call(&mut self.store, (kind as i32, ptr, len, value))
            .map_err(|e| e.to_string())?;
        Ok(reply as u32)
    }

    /// Chat lines it asked for since the last take.
    pub fn take_requests(&mut self) -> Requests {
        std::mem::take(&mut self.store.data_mut().requests)
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        eternal_gui::edit::clear_owner(&self.store.data().owner);
    }
}

fn tracing_log(owner: &str, text: &str) {
    tracing::info!("[plugin {owner}] {text}");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plugin in the text format: edits the UI on load, shows the text of
    /// each event, and replies CANCEL to event 4.
    const WAT: &str = r#"
    (module
      (import "eternal" "show" (func $show (param i32 i32)))
      (import "eternal" "ui_edit" (func $ui_edit (param i32 i32) (result i32)))
      (memory (export "memory") 1)
      (data (i32.const 16) "{\"surface\":\"wasm_test\",\"target\":{\"id\":\"*/fps\"},\"action\":\"hide\"}")
      (global $next (mut i32) (i32.const 1024))
      (func (export "eternal_alloc") (param $len i32) (result i32)
        (local $at i32)
        (local.set $at (global.get $next))
        (global.set $next (i32.add (global.get $next) (local.get $len)))
        (local.get $at))
      (func (export "eternal_on_load")
        (drop (call $ui_edit (i32.const 16) (i32.const 63))))
      (func (export "eternal_on_event") (param $kind i32) (param $ptr i32) (param $len i32) (param $value f64) (result i32)
        (call $show (local.get $ptr) (local.get $len))
        (i32.eq (local.get $kind) (i32.const 4))))
    "#;

    #[test]
    fn a_plugin_edits_the_ui_shows_chat_and_cancels() {
        let bytes = wat::parse_str(WAT).unwrap();
        let mut plugin = Plugin::load(&bytes, "wasm:test").unwrap();
        assert_eq!(eternal_gui::edit::count_for("wasm:test"), 1);
        assert_eq!(plugin.event(3, "hello", 0.0).unwrap(), 0);
        assert_eq!(plugin.event(4, "/cmd", 0.0).unwrap(), 1);
        assert_eq!(plugin.take_requests().show, ["hello", "/cmd"]);
        drop(plugin);
        assert_eq!(eternal_gui::edit::count_for("wasm:test"), 0);
    }

    /// The example plugin, built by the SDK: every edit it makes parses,
    /// and its chat command toggles them. Build it first
    /// (`cargo build -p example-wasm-ui --release --target
    /// wasm32-unknown-unknown`); without the file the test says so and
    /// passes.
    #[test]
    fn the_sdk_example_plugin_runs() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../target/wasm32-unknown-unknown/release/example_wasm_ui.wasm"
        );
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("skipped: {path} not built");
            return;
        };
        let mut plugin = Plugin::load(&bytes, "wasm:example").unwrap();
        let count = || eternal_gui::edit::count_for("wasm:example");
        // Eight edits and one inserted label (`plugins/example-wasm-ui`).
        assert_eq!(count(), 9, "every edit parses");
        assert_eq!(plugin.event(6, "", 0.0).unwrap(), 0);
        assert_eq!(plugin.take_requests().show.len(), 1);
        assert_eq!(plugin.event(4, ".wasmui", 0.0).unwrap(), 1);
        assert_eq!(count(), 0);
        assert_eq!(plugin.event(4, "hello", 0.0).unwrap(), 0);
    }

    #[test]
    fn a_plugin_that_never_returns_is_stopped() {
        let bytes = wat::parse_str(
            r#"(module
              (memory (export "memory") 1)
              (func (export "eternal_alloc") (param i32) (result i32) (i32.const 0))
              (func (export "eternal_on_event") (param i32 i32 i32 f64) (result i32)
                (loop $l (br $l)) (i32.const 0)))"#,
        )
        .unwrap();
        let mut plugin = Plugin::load(&bytes, "wasm:loop").unwrap();
        assert!(plugin.event(1, "", 0.0).is_err());
    }
}
