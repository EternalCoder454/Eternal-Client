//! Native plugins (Eternal Client): shared libraries in the data folder's
//! `plugins` directory, written against the `eternal-plugin-api` crate.
//!
//! The boundary is `#[repr(C)]` tables of `extern "C"` functions, so a call
//! into a plugin costs one indirect call, and the game pays nothing for the
//! hooks while no plugin is loaded. A plugin's draws and chat lines are
//! queued while it runs and applied after, so it never holds the game's
//! state across a call.

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use eternal_input::input::{Action, InputKey, InputQuery};
use eternal_plugin_api::{self as api, HostApi, HostCtx, PluginVTable, RStr, ViewTweaks};
use eternal_render::renderer::pipelines::menu_overlay::MenuElement;
use eternal_text::text::FONT_SIZE;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

/// The folder plugins load from: `plugins` in the game folder (the
/// profile), as Fabric keeps `mods` in `.minecraft`.
pub fn plugins_dir(game_dir: &Path) -> PathBuf {
    game_dir.join("plugins")
}

/// The plugins that ship inside the game, as if installed: each runs
/// through the same table a library's does, and can be turned off. None
/// now: Zoom, the one there was, is part of the game (`eternal_input::zoom`)
/// since 2026-12-15. Tests run a probe through it.
fn builtins() -> Vec<&'static PluginVTable> {
    #[cfg(test)]
    {
        static PROBE: PluginVTable = api::vtable::<tests::Probe>();
        vec![&PROBE]
    }
    #[cfg(not(test))]
    {
        Vec::new()
    }
}

/// The plugins the player turned off, by key, in `config/plugins.json`.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Saved {
    #[serde(default)]
    disabled: Vec<String>,
}

/// One row of the Plugins screen.
pub struct PluginEntry {
    /// What [`PluginHost::set_enabled`] takes.
    pub key: String,
    pub name: String,
    /// Empty until it has loaded.
    pub version: String,
    pub builtin: bool,
    pub enabled: bool,
    /// Why it isn't running though enabled: a crash or a failed load.
    pub problem: Option<String>,
}

/// Where a HUD event draws: the frame's element list, in window pixels.
pub struct Draw<'a> {
    pub elements: &'a mut Vec<MenuElement>,
    /// Window pixels per GUI pixel.
    pub gs: f32,
    /// Width of text at a font scale, in window pixels.
    pub text_width: &'a dyn Fn(&str, f32) -> f32,
}

/// What the game shares with plugins for one event.
#[derive(Default)]
pub struct Env<'a> {
    pub player: Option<api::PlayerInfo>,
    pub screen: api::ScreenInfo,
    pub draw: Option<Draw<'a>>,
    pub input: Option<&'a dyn InputQuery>,
}

/// Chat lines plugins asked for, applied once the event is done.
#[derive(Default)]
pub struct Outbox {
    /// Shown to the player only.
    pub show: Vec<String>,
    /// Sent to the server.
    pub send: Vec<String>,
}

impl Outbox {
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.show.is_empty() && self.send.is_empty()
    }
}

/// What `HostCtx` points at during a call.
struct Frame<'e, 'a> {
    env: &'e mut Env<'a>,
    out: &'e mut Outbox,
    name: &'e str,
    /// The calling plugin's view changes.
    view: &'e mut ViewTweaks,
    config_dir: &'e str,
}

/// A plugin the game knows of: built in, or a library in the plugins
/// folder, running or not.
struct Loaded {
    /// A built-in plugin's name, or a library's file name: stable across
    /// runs, and known before the library is opened.
    key: String,
    name: String,
    version: String,
    builtin: bool,
    /// `None` until loaded: a library turned off at start never is.
    vtable: Option<&'static PluginVTable>,
    /// Null while not running.
    state: *mut c_void,
    /// Panicked; never called again this run.
    crashed: bool,
    load_error: Option<String>,
    view: ViewTweaks,
    path: Option<PathBuf>,
    /// Eternal: a WebAssembly plugin, sandboxed (`eternal-wasm`); `None`
    /// for native ones and while stopped.
    wasm: Option<eternal_wasm::Plugin>,
    // Dropped last: the vtable and state live in it.
    library: Option<libloading::Library>,
}

impl Loaded {
    fn running(&self) -> bool {
        (!self.state.is_null() || self.wasm.is_some()) && !self.crashed
    }

    fn is_wasm(&self) -> bool {
        self.path
            .as_ref()
            .is_some_and(|p| p.extension().is_some_and(|ext| ext == "wasm"))
    }

    /// Ends its state, if it has one that is sound to end.
    fn stop(&mut self) {
        if let Some(vtable) = self.vtable
            && self.running()
        {
            // SAFETY: `state` came from this vtable's `create` and is
            // destroyed once, before the library unloads.
            unsafe { (vtable.destroy)(self.state) };
        }
        // Dropping it removes its UI edits.
        self.wasm = None;
        // A crashed plugin's half-updated state stays, unused, until exit.
        if !self.crashed {
            self.state = std::ptr::null_mut();
        }
        self.view = ViewTweaks::default();
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The plugins, built in and installed.
#[derive(Default)]
pub struct PluginHost {
    plugins: Vec<Loaded>,
    out: Outbox,
    in_world: bool,
    /// Keys a `KEY_PRESSED` already went out for and that are still held:
    /// OS key repeats don't fire it again.
    fired_keys: Vec<InputKey>,
    /// `config/plugins.json`, where the turned-off list lives; `None` in
    /// tests.
    saved_path: Option<PathBuf>,
    config_dir: String,
}

impl PluginHost {
    /// Starts the built-in plugins, then every library in the game folder's
    /// `plugins`, in file-name order, skipping those the player turned off.
    /// A plugin that fails to load is logged and listed with the error.
    pub fn load(game_dir: &Path) -> Self {
        let config = game_dir.join("config");
        let saved_path = config.join("plugins.json");
        // Eternal: a list that exists but can't be read leaves the
        // player's own plugins off: one turned off for crashing the game
        // would otherwise load again and crash it at every start.
        let (saved, unreadable) = match std::fs::read(&saved_path) {
            Ok(bytes) => match serde_json::from_slice::<Saved>(&bytes) {
                Ok(saved) => (saved, false),
                Err(e) => {
                    tracing::warn!(
                        "{} is damaged ({e}); leaving added plugins off",
                        saved_path.display()
                    );
                    (Saved::default(), true)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Saved::default(), false),
            Err(e) => {
                tracing::warn!(
                    "Couldn't read {}: {e}; leaving added plugins off",
                    saved_path.display()
                );
                (Saved::default(), true)
            }
        };
        let mut host = Self {
            saved_path: Some(saved_path),
            config_dir: config.to_string_lossy().into_owned(),
            ..Self::default()
        };
        for vtable in builtins() {
            // SAFETY: built-in names are static strings.
            let (name, version) = unsafe { (str_arg(vtable.name), str_arg(vtable.version)) };
            host.plugins.push(Loaded {
                key: name.to_owned(),
                name: name.to_owned(),
                version: version.to_owned(),
                builtin: true,
                vtable: Some(vtable),
                state: std::ptr::null_mut(),
                crashed: false,
                load_error: None,
                view: ViewTweaks::default(),
                path: None,
                wasm: None,
                library: None,
            });
        }
        let dir = plugins_dir(game_dir);
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext == std::env::consts::DLL_EXTENSION || ext == "wasm")
            })
            .collect();
        paths.sort();
        for path in paths {
            let key = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let name = path
                .file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
            host.plugins.push(Loaded {
                key,
                name: name.trim_start_matches("lib").to_owned(),
                version: String::new(),
                builtin: false,
                vtable: None,
                state: std::ptr::null_mut(),
                crashed: false,
                load_error: None,
                view: ViewTweaks::default(),
                path: Some(path),
                wasm: None,
                library: None,
            });
        }
        for index in 0..host.plugins.len() {
            let off = saved.disabled.contains(&host.plugins[index].key)
                || (unreadable && !host.plugins[index].builtin);
            if !off {
                host.start(index);
            }
        }
        host
    }

    /// Opens a library plugin's file if not yet open, then runs its `load`.
    fn start(&mut self, index: usize) {
        let plugin = &mut self.plugins[index];
        if plugin.running() || plugin.crashed {
            return;
        }
        if plugin.is_wasm() {
            let path = plugin.path.clone().expect("a wasm plugin is a file");
            let loaded = std::fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| {
                    eternal_wasm::Plugin::load(&bytes, &format!("wasm:{}", plugin.key))
                });
            match loaded {
                Ok(wasm) => {
                    plugin.wasm = Some(wasm);
                    plugin.version = "wasm".to_owned();
                    plugin.load_error = None;
                    tracing::info!(
                        "Started WebAssembly plugin {} from {}",
                        plugin.name,
                        path.display()
                    );
                    let requests = plugin.wasm.as_mut().expect("set above").take_requests();
                    self.out.show.extend(requests.show);
                    self.out.send.extend(requests.send);
                    if self.in_world {
                        self.dispatch_to(index, api::event::JOIN, "", 0.0, &mut Env::default());
                    }
                }
                Err(e) => {
                    tracing::error!("Plugin {} not loaded: {e}", path.display());
                    plugin.load_error = Some(e);
                }
            }
            return;
        }
        if plugin.vtable.is_none() {
            let path = plugin.path.clone().expect("only libraries load late");
            match open_library(&path) {
                Ok((library, vtable)) => {
                    // SAFETY: the plugin promises `'static` UTF-8 for these.
                    let (name, version) =
                        unsafe { (str_arg(vtable.name), str_arg(vtable.version)) };
                    plugin.name = name.to_owned();
                    plugin.version = version.to_owned();
                    plugin.vtable = Some(vtable);
                    plugin.library = Some(library);
                    plugin.load_error = None;
                }
                Err(e) => {
                    tracing::error!("Plugin {} not loaded: {e}", path.display());
                    plugin.load_error = Some(e);
                    return;
                }
            }
        }
        let vtable = plugin.vtable.expect("opened above");
        let mut env = Env::default();
        let mut frame = Frame {
            env: &mut env,
            out: &mut self.out,
            name: &plugin.name,
            view: &mut plugin.view,
            config_dir: &self.config_dir,
        };
        // SAFETY: `HOST_API` is static, `frame` outlives the call.
        let state = unsafe { (vtable.create)(&HOST_API, ctx_ptr(&mut frame)) };
        if state.is_null() {
            plugin.load_error = Some("it panicked while starting".into());
            tracing::error!(
                "Plugin {} failed to start (it panicked in load)",
                plugin.name
            );
            return;
        }
        plugin.state = state;
        tracing::info!(
            "Started plugin {} {}{}",
            plugin.name,
            plugin.version,
            plugin.path.as_ref().map_or_else(
                || " (built in)".to_owned(),
                |p| format!(" from {}", p.display())
            )
        );
        if self.in_world {
            self.dispatch_to(index, api::event::JOIN, "", 0.0, &mut Env::default());
        }
    }

    /// Every plugin, for the Plugins screen.
    pub fn entries(&self) -> Vec<PluginEntry> {
        self.plugins
            .iter()
            .map(|p| PluginEntry {
                key: p.key.clone(),
                name: p.name.clone(),
                version: p.version.clone(),
                builtin: p.builtin,
                enabled: p.running(),
                problem: if p.crashed {
                    Some("Stopped after a crash; restart the game to run it again".into())
                } else {
                    p.load_error.clone()
                },
            })
            .collect()
    }

    /// Starts or stops the plugin `key` now, and remembers the choice.
    pub fn set_enabled(&mut self, key: &str, enabled: bool) {
        let Some(index) = self.plugins.iter().position(|p| p.key == key) else {
            return;
        };
        if enabled {
            self.plugins[index].load_error = None;
            self.start(index);
        } else {
            if self.in_world && self.plugins[index].running() {
                self.dispatch_to(index, api::event::LEAVE, "", 0.0, &mut Env::default());
            }
            self.plugins[index].stop();
        }
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.saved_path else {
            return;
        };
        let saved = Saved {
            disabled: self
                .plugins
                .iter()
                .filter(|p| p.state.is_null() && p.load_error.is_none())
                .map(|p| p.key.clone())
                .collect(),
        };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let json = serde_json::to_vec_pretty(&saved).map_err(std::io::Error::other)?;
            eternal_core::util::write_atomic(path, &json)
        };
        if let Err(e) = write() {
            tracing::warn!("Couldn't save {}: {e}", path.display());
        }
    }

    /// The running plugins' view changes, multiplied together.
    pub fn view(&self) -> ViewTweaks {
        self.plugins
            .iter()
            .filter(|p| p.running())
            .fold(ViewTweaks::default(), |all, p| ViewTweaks {
                fov_scale: all.fov_scale * p.view.fov_scale,
                hand_fov_scale: all.hand_fov_scale * p.view.hand_fov_scale,
                look_scale: all.look_scale * p.view.look_scale,
                smooth_camera: all.smooth_camera.max(p.view.smooth_camera),
                bob_scale: all.bob_scale * p.view.bob_scale,
                hide_crosshair: all.hide_crosshair || p.view.hide_crosshair,
                ..all
            })
    }
}

/// Opens a plugin library and finds its table.
fn open_library(path: &Path) -> Result<(libloading::Library, &'static PluginVTable), String> {
    // SAFETY: loading a library runs its initialisers; a plugin is code
    // the player chose to install, as a mod is.
    let library = unsafe { libloading::Library::new(path) }.map_err(|e| e.to_string())?;
    // SAFETY: the symbol's type is the one `export_plugin!` defines.
    let vtable = unsafe {
        let entry = library
            .get::<unsafe extern "C" fn() -> *const PluginVTable>(api::ENTRY_SYMBOL.as_bytes())
            .map_err(|_| format!("no {} symbol: not an Eternal plugin", api::ENTRY_SYMBOL))?;
        entry().as_ref().ok_or("its entry returned nothing")?
    };
    // SAFETY: the vtable stays valid while `library` is loaded, and the
    // `Loaded` that keeps it drops the library last.
    let vtable: &'static PluginVTable = unsafe { &*std::ptr::from_ref(vtable) };
    if vtable.abi_version != api::ABI_VERSION {
        return Err(format!(
            "built for plugin ABI {}, this game speaks {}",
            vtable.abi_version,
            api::ABI_VERSION
        ));
    }
    Ok((library, vtable))
}

impl PluginHost {
    /// Whether no plugin runs: then the hooks cost nothing.
    pub fn is_empty(&self) -> bool {
        !self.plugins.iter().any(Loaded::running)
    }

    /// The game's own `.plugins` chat command: the lines it shows, or `None`
    /// for any other message.
    pub fn builtin_command(&self, message: &str, game_dir: &Path) -> Option<Vec<String>> {
        if message.trim() != ".plugins" {
            return None;
        }
        let mut lines = vec![format!("Plugins ({}):", self.plugins.len())];
        lines.extend(self.entries().iter().map(|p| {
            let state = match (&p.problem, p.enabled) {
                (Some(_), _) => " (not running)",
                (None, true) => "",
                (None, false) => " (off)",
            };
            let builtin = if p.builtin { " (built in)" } else { "" };
            format!("  {} {}{builtin}{state}", p.name, p.version)
        }));
        lines.push(format!(
            "Install more in {}; turn them on or off in Options > Plugins",
            plugins_dir(game_dir).display()
        ));
        Some(lines)
    }

    /// Sends `kind` to every running plugin; returns whether one cancelled
    /// it. Stops at the first cancel for events that can be cancelled.
    pub fn dispatch(&mut self, kind: u32, text: &str, env: &mut Env) -> bool {
        self.dispatch_value(kind, text, 0.0, env)
    }

    /// [`Self::dispatch`] for the events that carry a number.
    pub fn dispatch_value(&mut self, kind: u32, text: &str, value: f64, env: &mut Env) -> bool {
        let cancellable = matches!(
            kind,
            api::event::CHAT_RECEIVED
                | api::event::CHAT_SEND
                | api::event::KEY_PRESSED
                | api::event::SCROLL
        );
        for index in 0..self.plugins.len() {
            if self.dispatch_to(index, kind, text, value, env) && cancellable {
                return true;
            }
        }
        false
    }

    /// Sends one plugin an event, if it runs; returns whether it cancelled.
    fn dispatch_to(
        &mut self,
        index: usize,
        kind: u32,
        text: &str,
        value: f64,
        env: &mut Env,
    ) -> bool {
        let plugin = &mut self.plugins[index];
        if plugin.crashed {
            return false;
        }
        if let Some(wasm) = plugin.wasm.as_mut() {
            return match wasm.event(kind, text, value) {
                Ok(reply) => {
                    let requests = wasm.take_requests();
                    self.out.show.extend(requests.show);
                    self.out.send.extend(requests.send);
                    reply & api::reply::CANCEL != 0
                }
                Err(e) => {
                    tracing::error!("Plugin {} stopped: {e}", plugin.name);
                    plugin.crashed = true;
                    plugin.wasm = None;
                    false
                }
            };
        }
        let Some(vtable) = plugin.vtable.filter(|_| plugin.running()) else {
            return false;
        };
        let event = api::Event {
            kind,
            text: RStr::new(text),
            value,
        };
        let mut frame = Frame {
            env,
            out: &mut self.out,
            name: &plugin.name,
            view: &mut plugin.view,
            config_dir: &self.config_dir,
        };
        // SAFETY: `state` is this vtable's, `frame` and `event` outlive the
        // call.
        let reply =
            unsafe { (vtable.on_event)(plugin.state, &HOST_API, ctx_ptr(&mut frame), &event) };
        if reply & api::reply::PANICKED != 0 {
            tracing::error!("Plugin {} panicked and was stopped", plugin.name);
            plugin.crashed = true;
            plugin.view = ViewTweaks::default();
            return false;
        }
        reply & api::reply::CANCEL != 0
    }

    /// Chat lines plugins queued since the last take.
    pub fn take_outbox(&mut self) -> Outbox {
        std::mem::take(&mut self.out)
    }

    /// Sends `JOIN` the first time it is called after entering a world.
    pub fn enter_world(&mut self, env: &mut Env) {
        if !std::mem::replace(&mut self.in_world, true) {
            self.dispatch(api::event::JOIN, "", env);
        }
    }

    /// Sends `LEAVE` if a world was entered.
    pub fn leave_world(&mut self) {
        if std::mem::replace(&mut self.in_world, false) {
            self.fired_keys.clear();
            self.dispatch(api::event::LEAVE, "", &mut Env::default());
            for plugin in &mut self.plugins {
                plugin.view = ViewTweaks::default();
            }
            // Nowhere to show or send what was queued.
            self.out = Outbox::default();
        }
    }

    /// Sends `KEY_PRESSED` for each key or mouse button that went down this
    /// frame (OS repeats excluded); returns those a plugin cancelled.
    pub fn key_presses(
        &mut self,
        env: &mut Env,
        keys: &[KeyCode],
        buttons: &[MouseButton],
    ) -> Vec<InputKey> {
        let Some(input) = env.input else {
            return Vec::new();
        };
        self.fired_keys.retain(|key| input.input_pressed(key));
        let pressed = keys
            .iter()
            .map(|&code| InputKey::Keyboard(code))
            .chain(buttons.iter().map(|&button| InputKey::Mouse(button)));
        let mut cancelled = Vec::new();
        for key in pressed {
            if self.fired_keys.contains(&key) {
                continue;
            }
            self.fired_keys.push(key);
            let Some(id) = key.input_id() else {
                continue;
            };
            if self.dispatch(api::event::KEY_PRESSED, &id, env) {
                cancelled.push(key);
            }
        }
        cancelled
    }
}

fn ctx_ptr(frame: &mut Frame) -> *mut HostCtx {
    std::ptr::from_mut(frame).cast()
}

/// # Safety
/// `raw` must be the `HostCtx` of a call in progress.
unsafe fn frame<'c>(raw: *mut HostCtx) -> &'c mut Frame<'c, 'c> {
    // SAFETY: the caller's contract; the lifetimes only shrink.
    unsafe { &mut *raw.cast::<Frame<'c, 'c>>() }
}

/// A plugin's string, or empty when it isn't UTF-8.
///
/// # Safety
/// `s` must point at `len` readable bytes for `'a`.
unsafe fn str_arg<'a>(s: RStr) -> &'a str {
    if s.ptr.is_null() || s.len == 0 {
        return "";
    }
    // SAFETY: the caller's contract.
    let bytes = unsafe { std::slice::from_raw_parts(s.ptr, s.len) };
    std::str::from_utf8(bytes).unwrap_or("")
}

fn argb_to_rgba(argb: u32) -> [f32; 4] {
    let channel = |shift: u32| ((argb >> shift) & 0xFF) as f32 / 255.0;
    [channel(16), channel(8), channel(0), channel(24)]
}

static HOST_API: HostApi = HostApi {
    abi_version: api::ABI_VERSION,
    size: size_of::<HostApi>() as u32,
    log: host_log,
    show_chat: host_show_chat,
    send_chat: host_send_chat,
    draw_rect: host_draw_rect,
    draw_text: host_draw_text,
    text_width: host_text_width,
    player: host_player,
    screen: host_screen,
    key_down: host_key_down,
    action_down: host_action_down,
    set_view: host_set_view,
    config_dir: host_config_dir,
    action_pressed: host_action_pressed,
};

// The host functions below never panic: a panic can't unwind out of an
// `extern "C"` function, and would abort the game.

unsafe extern "C" fn host_log(raw: *mut HostCtx, level: u32, message: RStr) {
    // SAFETY: called by a plugin during a call, with its own string.
    let (frame, message) = unsafe { (frame(raw), str_arg(message)) };
    let name = frame.name;
    match level {
        api::level::ERROR => tracing::error!(target: "plugin", "[{name}] {message}"),
        api::level::WARN => tracing::warn!(target: "plugin", "[{name}] {message}"),
        api::level::DEBUG => tracing::debug!(target: "plugin", "[{name}] {message}"),
        _ => tracing::info!(target: "plugin", "[{name}] {message}"),
    }
}

unsafe extern "C" fn host_show_chat(raw: *mut HostCtx, message: RStr) {
    // SAFETY: as in `host_log`.
    let (frame, message) = unsafe { (frame(raw), str_arg(message)) };
    frame.out.show.push(message.to_owned());
}

unsafe extern "C" fn host_send_chat(raw: *mut HostCtx, message: RStr) {
    // SAFETY: as in `host_log`.
    let (frame, message) = unsafe { (frame(raw), str_arg(message)) };
    if !message.is_empty() {
        frame.out.send.push(message.to_owned());
    }
}

unsafe extern "C" fn host_draw_rect(raw: *mut HostCtx, x: f32, y: f32, w: f32, h: f32, argb: u32) {
    // SAFETY: as in `host_log`.
    let frame = unsafe { frame(raw) };
    if let Some(draw) = &mut frame.env.draw {
        let gs = draw.gs;
        draw.elements.push(MenuElement::Rect {
            x: x * gs,
            y: y * gs,
            w: w * gs,
            h: h * gs,
            corner_radius: 0.0,
            color: argb_to_rgba(argb),
        });
    }
}

unsafe extern "C" fn host_draw_text(
    raw: *mut HostCtx,
    x: f32,
    y: f32,
    text: RStr,
    argb: u32,
    shadow: bool,
) {
    // SAFETY: as in `host_log`.
    let (frame, text) = unsafe { (frame(raw), str_arg(text)) };
    let Some(draw) = &mut frame.env.draw else {
        return;
    };
    let gs = draw.gs;
    let (x, y, text, scale, color) = (
        x * gs,
        y * gs,
        text.to_owned(),
        FONT_SIZE * gs,
        argb_to_rgba(argb),
    );
    draw.elements.push(if shadow {
        MenuElement::Text {
            x,
            y,
            text,
            scale,
            color,
            centered: false,
        }
    } else {
        MenuElement::TextFlat {
            x,
            y,
            text,
            scale,
            color,
        }
    });
}

unsafe extern "C" fn host_text_width(raw: *mut HostCtx, text: RStr) -> f32 {
    // SAFETY: as in `host_log`.
    let (frame, text) = unsafe { (frame(raw), str_arg(text)) };
    frame.env.draw.as_ref().map_or(0.0, |draw| {
        (draw.text_width)(text, FONT_SIZE * draw.gs) / draw.gs
    })
}

unsafe extern "C" fn host_player(raw: *mut HostCtx, out: *mut api::PlayerInfo) -> bool {
    // SAFETY: as in `host_log`; `out` is the plugin's place to write.
    let frame = unsafe { frame(raw) };
    match frame.env.player {
        Some(player) if !out.is_null() => {
            // SAFETY: checked non-null; the plugin owns it.
            unsafe { out.write(player) };
            true
        }
        _ => false,
    }
}

unsafe extern "C" fn host_screen(raw: *mut HostCtx, out: *mut api::ScreenInfo) {
    // SAFETY: as in `host_player`.
    let frame = unsafe { frame(raw) };
    if !out.is_null() {
        // SAFETY: as in `host_player`.
        unsafe { out.write(frame.env.screen) };
    }
}

unsafe extern "C" fn host_key_down(raw: *mut HostCtx, key: RStr) -> bool {
    // SAFETY: as in `host_log`.
    let (frame, key) = unsafe { (frame(raw), str_arg(key)) };
    let (Some(input), Ok(key)) = (frame.env.input, InputKey::from_input_id(key)) else {
        return false;
    };
    input.input_pressed(&key)
}

unsafe extern "C" fn host_action_down(raw: *mut HostCtx, id: RStr) -> bool {
    // SAFETY: as in `host_log`.
    let (frame, id) = unsafe { (frame(raw), str_arg(id)) };
    let (Some(input), Some(action)) = (frame.env.input, Action::from_id(id)) else {
        return false;
    };
    input.action_held(action)
}

unsafe extern "C" fn host_action_pressed(raw: *mut HostCtx, id: RStr) -> bool {
    // SAFETY: as in `host_log`.
    let (frame, id) = unsafe { (frame(raw), str_arg(id)) };
    let (Some(input), Some(action)) = (frame.env.input, Action::from_id(id)) else {
        return false;
    };
    input.action_input_just_pressed(action)
}

unsafe extern "C" fn host_set_view(raw: *mut HostCtx, view: *const ViewTweaks) {
    // SAFETY: as in `host_log`.
    let frame = unsafe { frame(raw) };
    if view.is_null() {
        return;
    }
    // SAFETY: the plugin's, live for the call; its `size` says how much of
    // it the plugin wrote.
    let size = unsafe { (*view).size } as usize;
    let mut tweaks = ViewTweaks::default();
    let n = size.min(size_of::<ViewTweaks>());
    // SAFETY: both point at `n` valid bytes of the same layout prefix.
    unsafe {
        std::ptr::copy_nonoverlapping(
            view.cast::<u8>(),
            std::ptr::from_mut(&mut tweaks).cast::<u8>(),
            n,
        );
    }
    tweaks.size = size_of::<ViewTweaks>() as u32;
    let sane = |v: f32, lo: f32, hi: f32, default: f32| {
        if v.is_finite() {
            v.clamp(lo, hi)
        } else {
            default
        }
    };
    *frame.view = ViewTweaks {
        fov_scale: sane(tweaks.fov_scale, 0.01, 4.0, 1.0),
        hand_fov_scale: sane(tweaks.hand_fov_scale, 0.01, 4.0, 1.0),
        look_scale: sane(tweaks.look_scale, 0.0, 16.0, 1.0),
        smooth_camera: sane(tweaks.smooth_camera, 0.0, 32.0, 0.0),
        bob_scale: sane(tweaks.bob_scale, 0.0, 4.0, 1.0),
        ..tweaks
    };
}

unsafe extern "C" fn host_config_dir(raw: *mut HostCtx) -> RStr {
    // SAFETY: as in `host_log`.
    let frame = unsafe { frame(raw) };
    RStr::new(frame.config_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A built-in plugin that does nothing, for the host's tests.
    pub struct Probe;

    impl api::Plugin for Probe {
        const NAME: &'static str = "Probe";
        const VERSION: &'static str = "0";

        fn load(_ctx: &mut api::Ctx) -> Self {
            Probe
        }
    }

    #[test]
    fn argb_unpacks_to_rgba() {
        assert_eq!(argb_to_rgba(0x80FF0000), [1.0, 0.0, 0.0, 128.0 / 255.0]);
    }

    #[test]
    fn a_missing_folder_loads_only_the_builtins() {
        let host = PluginHost::load(Path::new("/nonexistent/eternal"));
        let names: Vec<_> = host
            .entries()
            .into_iter()
            .map(|e| (e.name, e.builtin, e.enabled))
            .collect();
        assert_eq!(names, [("Probe".to_owned(), true, true)]);
    }

    #[test]
    fn plugins_command_lists_and_points_at_the_folder() {
        let host = PluginHost::default();
        let lines = host
            .builtin_command(" .plugins ", Path::new("/game"))
            .expect("handled");
        assert_eq!(lines[0], "Plugins (0):");
        assert!(lines.last().unwrap().contains("/game/plugins"));
        assert!(host.builtin_command("hello", Path::new("/game")).is_none());
    }

    #[test]
    fn turning_a_plugin_off_resets_its_view_and_is_remembered() {
        let dir = std::env::temp_dir().join(format!("eternal-plugins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut host = PluginHost::load(&dir);
        host.plugins[0].view.fov_scale = 0.25;
        assert_eq!(host.view().fov_scale, 0.25);
        host.set_enabled("Probe", false);
        assert!(host.is_empty());
        assert_eq!(host.view(), ViewTweaks::default());
        let saved = std::fs::read_to_string(dir.join("config/plugins.json")).expect("saved");
        assert!(saved.contains("\"Probe\""));
        let again = PluginHost::load(&dir);
        assert!(!again.entries()[0].enabled);
        drop(again);
        host.set_enabled("Probe", true);
        assert!(!host.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn events_without_plugins_cost_nothing_and_cancel_nothing() {
        let mut host = PluginHost::default();
        assert!(!host.dispatch(api::event::CHAT_SEND, "hi", &mut Env::default()));
        assert!(host.take_outbox().is_empty());
    }
}
