//! Native plugins for Eternal Client.
//!
//! A plugin is a Rust crate built as a `cdylib` (`.so` on Linux, `.dll` on
//! Windows, `.dylib` on macOS) and dropped into the game's `plugins` folder.
//! The game loads every library there at start, calls into it through plain
//! function pointers, and never serializes anything: a plugin runs at the
//! same speed as the game's own code.
//!
//! ```ignore
//! use eternal_plugin_api::{Ctx, Flow, Plugin, export_plugin};
//!
//! #[derive(Default)]
//! struct Hello;
//!
//! impl Plugin for Hello {
//!     const NAME: &'static str = "hello";
//!     const VERSION: &'static str = env!("CARGO_PKG_VERSION");
//!
//!     fn load(_ctx: &mut Ctx) -> Self {
//!         Hello
//!     }
//!
//!     fn join(&mut self, ctx: &mut Ctx) {
//!         ctx.show_chat("Hello from a plugin!");
//!     }
//! }
//!
//! export_plugin!(Hello);
//! ```
//!
//! # The boundary
//!
//! Rust has no stable ABI, so nothing Rust-specific crosses between the game
//! and a plugin: the game hands the plugin a [`HostApi`] table of
//! `extern "C"` functions, the plugin hands back a [`PluginVTable`], and
//! events arrive as a `#[repr(C)]` [`Event`]. A plugin built with any Rust
//! version (or any language that speaks the C ABI) works with any game build
//! of the same [`ABI_VERSION`].
//!
//! A panic inside a plugin is caught at the boundary; the game then stops
//! calling that plugin and keeps running. Don't build plugins with
//! `panic = "abort"`: a panic would then close the game.

#![warn(missing_docs)]

use std::ffi::c_void;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The version of the boundary. The game refuses a plugin built against
/// another version. Additions that old plugins can ignore (new events, new
/// [`HostApi`] functions at its end) don't change it.
pub const ABI_VERSION: u32 = 1;

/// The symbol every plugin exports: `extern "C" fn() -> *const PluginVTable`.
pub const ENTRY_SYMBOL: &str = "eternal_plugin_entry";

/// A borrowed UTF-8 string: a pointer and a byte length, valid for the call
/// it is passed to.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RStr {
    /// The first byte.
    pub ptr: *const u8,
    /// The length in bytes.
    pub len: usize,
}

impl RStr {
    /// Borrows `s`.
    pub const fn new(s: &str) -> Self {
        Self {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    /// The string again.
    ///
    /// # Safety
    /// `self` must point at `len` bytes of valid UTF-8 that outlive `'a`.
    pub unsafe fn as_str<'a>(self) -> &'a str {
        if self.len == 0 {
            return "";
        }
        // SAFETY: the caller's contract.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.ptr, self.len)) }
    }
}

/// The local player, as of the event.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerInfo {
    /// Feet position, in blocks.
    pub x: f64,
    /// Feet position, in blocks.
    pub y: f64,
    /// Feet position, in blocks.
    pub z: f64,
    /// Degrees; 0 faces south (+Z), 90 west.
    pub yaw: f32,
    /// Degrees; -90 looks straight up.
    pub pitch: f32,
    /// Half-hearts.
    pub health: f32,
    /// Half-hearts.
    pub max_health: f32,
    /// 0 to 20.
    pub food: i32,
    /// Experience level.
    pub experience_level: i32,
    /// The player's entity id on this server.
    pub entity_id: i32,
    /// 0 survival, 1 creative, 2 adventure, 3 spectator.
    pub game_mode: u8,
    /// Standing on a block.
    pub on_ground: bool,
    /// In a singleplayer world rather than on a server.
    pub singleplayer: bool,
    /// Unused; keeps the layout explicit.
    pub _reserved: u8,
}

/// The screen, in GUI pixels: the units [`Ctx::draw_rect`] and
/// [`Ctx::draw_text`] take. One GUI pixel is `gui_scale` window pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenInfo {
    /// Width in GUI pixels.
    pub width: f32,
    /// Height in GUI pixels.
    pub height: f32,
    /// Window pixels per GUI pixel.
    pub gui_scale: f32,
    /// Frames per second, averaged the way the debug screen shows it.
    pub fps: u32,
}

/// What [`Event::kind`] holds. Values a plugin doesn't know are new events
/// it can ignore.
pub mod event {
    /// 20 times a second while in a world.
    pub const TICK: u32 = 1;
    /// Each frame while in a world with the HUD shown: draw here.
    pub const HUD: u32 = 2;
    /// A chat or system message arrived; `text` is its plain text.
    /// Cancelling hides it.
    pub const CHAT_RECEIVED: u32 = 3;
    /// The player sent a chat line or a `/command`; `text` is what they
    /// typed. Cancelling keeps it from the server, which makes client-side
    /// commands.
    pub const CHAT_SEND: u32 = 4;
    /// A key was pressed in a world with no screen open; `text` is its
    /// vanilla id, such as `key.keyboard.h`. Cancelling keeps the game from
    /// acting on it.
    pub const KEY_PRESSED: u32 = 5;
    /// The player entered a world or server.
    pub const JOIN: u32 = 6;
    /// The player left it.
    pub const LEAVE: u32 = 7;
    /// Each frame while in a world, before the camera is placed, screens
    /// open or not; [`Event::value`] is the partial tick (0 to 1, how far
    /// the frame is from the last tick to the next). Set [`ViewTweaks`]
    /// here for smooth effects.
    pub const FRAME: u32 = 8;
    /// The mouse wheel turned in a world with no screen open;
    /// [`Event::value`] is how far, positive away from the player.
    /// Cancelling keeps it from the hotbar.
    pub const SCROLL: u32 = 9;
}

/// One event, passed by pointer to [`PluginVTable::on_event`].
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event {
    /// One of [`event`]'s values.
    pub kind: u32,
    /// The event's text, or empty.
    pub text: RStr,
    /// The event's number, for the events that say they carry one. Read it
    /// for no others: a game older than those events sends a shorter
    /// [`Event`].
    pub value: f64,
}

/// How a plugin changes the view, through [`Ctx::set_view`]. It holds until
/// set again, the player leaves the world, or the plugin is turned off.
/// Several plugins' scales multiply.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewTweaks {
    /// `size_of::<ViewTweaks>()` in the plugin, so the game reads only the
    /// fields the plugin knows.
    pub size: u32,
    /// Multiplies the world's field of view: below 1 zooms in.
    pub fov_scale: f32,
    /// Multiplies the held items' field of view.
    pub hand_fov_scale: f32,
    /// Multiplies mouse look speed.
    pub look_scale: f32,
    /// Above 0 turns on the cinematic camera (vanilla's smooth camera), its
    /// value scaling how fast it catches up; 1 is vanilla's.
    pub smooth_camera: f32,
    /// Multiplies view bobbing.
    pub bob_scale: f32,
    /// Hides the crosshair.
    pub hide_crosshair: bool,
}

impl Default for ViewTweaks {
    /// No change to the view.
    fn default() -> Self {
        Self {
            size: size_of::<Self>() as u32,
            fov_scale: 1.0,
            hand_fov_scale: 1.0,
            look_scale: 1.0,
            smooth_camera: 0.0,
            bob_scale: 1.0,
            hide_crosshair: false,
        }
    }
}

/// What [`PluginVTable::on_event`] returns: bit flags.
pub mod reply {
    /// Carry on as normal.
    pub const CONTINUE: u32 = 0;
    /// Stop the game (and later plugins) from handling the event, where the
    /// event says it can be cancelled.
    pub const CANCEL: u32 = 1;
    /// The plugin panicked; the game stops calling it.
    pub const PANICKED: u32 = 2;
}

/// Opaque: the game's state for one call. Valid only during that call.
#[repr(C)]
pub struct HostCtx {
    _private: [u8; 0],
}

/// Log levels for [`HostApi::log`].
pub mod level {
    /// Errors.
    pub const ERROR: u32 = 1;
    /// Warnings.
    pub const WARN: u32 = 2;
    /// Information.
    pub const INFO: u32 = 3;
    /// Debugging detail.
    pub const DEBUG: u32 = 4;
}

/// The functions the game offers a plugin. New functions are only ever
/// added at the end; check [`HostApi::size`] before calling one newer than
/// your plugin's [`ABI_VERSION`] promises.
#[repr(C)]
pub struct HostApi {
    /// The game's [`ABI_VERSION`].
    pub abi_version: u32,
    /// `size_of::<HostApi>()` in the game.
    pub size: u32,
    /// Writes to the game's log, under the plugin's name.
    pub log: unsafe extern "C" fn(*mut HostCtx, level: u32, RStr),
    /// Shows a line in the player's own chat; nothing is sent.
    pub show_chat: unsafe extern "C" fn(*mut HostCtx, RStr),
    /// Sends a chat line, or a command when it starts with `/`.
    pub send_chat: unsafe extern "C" fn(*mut HostCtx, RStr),
    /// Fills a rectangle; `argb` is `0xAARRGGBB`. Only during [`event::HUD`].
    pub draw_rect: unsafe extern "C" fn(*mut HostCtx, x: f32, y: f32, w: f32, h: f32, argb: u32),
    /// Draws text in the game font, its top left at `(x, y)`. Only during
    /// [`event::HUD`].
    pub draw_text:
        unsafe extern "C" fn(*mut HostCtx, x: f32, y: f32, RStr, argb: u32, shadow: bool),
    /// Width of `text` in GUI pixels during [`event::HUD`]; 0 otherwise.
    pub text_width: unsafe extern "C" fn(*mut HostCtx, RStr) -> f32,
    /// Fills `out` and returns true when in a world.
    pub player: unsafe extern "C" fn(*mut HostCtx, out: *mut PlayerInfo) -> bool,
    /// Fills `out`.
    pub screen: unsafe extern "C" fn(*mut HostCtx, out: *mut ScreenInfo),
    /// Whether the key with this vanilla id (`key.keyboard.h`,
    /// `key.mouse.left`) is held.
    pub key_down: unsafe extern "C" fn(*mut HostCtx, RStr) -> bool,
    /// Whether a key bind is held, by its id in `options.txt`
    /// (`key.forward`, `key.eternal.zoom`), so it follows the player's
    /// Key Binds. Since the frame events.
    pub action_down: unsafe extern "C" fn(*mut HostCtx, RStr) -> bool,
    /// Sets the plugin's [`ViewTweaks`]. Since the frame events.
    pub set_view: unsafe extern "C" fn(*mut HostCtx, *const ViewTweaks),
    /// The folder for the plugin's settings: `config` in the game folder.
    /// Valid during the call. Since the frame events.
    pub config_dir: unsafe extern "C" fn(*mut HostCtx) -> RStr,
    /// Whether a key bind went down since the last frame, by its id, even if
    /// it is already back up. Since the frame events.
    pub action_pressed: unsafe extern "C" fn(*mut HostCtx, RStr) -> bool,
}

/// What a plugin hands the game.
#[repr(C)]
pub struct PluginVTable {
    /// The [`ABI_VERSION`] the plugin was built against.
    pub abi_version: u32,
    /// The plugin's name: `'static`.
    pub name: RStr,
    /// The plugin's version: `'static`.
    pub version: RStr,
    /// Builds the plugin's state; null when it failed.
    pub create: unsafe extern "C" fn(*const HostApi, *mut HostCtx) -> *mut c_void,
    /// Drops the state `create` returned.
    pub destroy: unsafe extern "C" fn(*mut c_void),
    /// Handles one event; returns [`reply`] flags.
    pub on_event:
        unsafe extern "C" fn(*mut c_void, *const HostApi, *mut HostCtx, *const Event) -> u32,
}

// SAFETY: the only pointers are to `'static` strings.
unsafe impl Sync for PluginVTable {}

/// Whether the game should carry on with an event a plugin saw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    /// Let the game (and other plugins) handle it as normal.
    #[default]
    Continue,
    /// Stop it here, where the event can be cancelled.
    Cancel,
}

/// A colour as `0xAARRGGBB`.
pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    (a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

/// The game, during one event. It can't be kept past the event.
pub struct Ctx<'a> {
    api: &'a HostApi,
    raw: *mut HostCtx,
    _event: PhantomData<&'a mut HostCtx>,
}

impl<'a> Ctx<'a> {
    /// # Safety
    /// `api` and `raw` must be what the game passed to this call.
    #[doc(hidden)]
    pub unsafe fn from_raw(api: &'a HostApi, raw: *mut HostCtx) -> Self {
        Self {
            api,
            raw,
            _event: PhantomData,
        }
    }

    /// Writes to the game's log at `level` (see [`level`]).
    pub fn log(&mut self, level: u32, message: &str) {
        // SAFETY: `raw` is live for this call; the string outlives it.
        unsafe { (self.api.log)(self.raw, level, RStr::new(message)) }
    }

    /// Writes an information line to the game's log.
    pub fn info(&mut self, message: &str) {
        self.log(level::INFO, message);
    }

    /// Shows a line in the player's chat, for them alone.
    pub fn show_chat(&mut self, message: &str) {
        // SAFETY: as in `log`.
        unsafe { (self.api.show_chat)(self.raw, RStr::new(message)) }
    }

    /// Sends a chat line to the server, or runs a command when it starts
    /// with `/`.
    pub fn send_chat(&mut self, message: &str) {
        // SAFETY: as in `log`.
        unsafe { (self.api.send_chat)(self.raw, RStr::new(message)) }
    }

    /// Fills a rectangle, in GUI pixels. Only draws during [`Plugin::hud`].
    pub fn draw_rect(&mut self, x: f32, y: f32, w: f32, h: f32, argb: u32) {
        // SAFETY: as in `log`.
        unsafe { (self.api.draw_rect)(self.raw, x, y, w, h, argb) }
    }

    /// Draws text with the game's drop shadow, its top left at `(x, y)` in
    /// GUI pixels. Only draws during [`Plugin::hud`].
    pub fn draw_text(&mut self, x: f32, y: f32, text: &str, argb: u32) {
        // SAFETY: as in `log`.
        unsafe { (self.api.draw_text)(self.raw, x, y, RStr::new(text), argb, true) }
    }

    /// [`Ctx::draw_text`] without the shadow.
    pub fn draw_text_flat(&mut self, x: f32, y: f32, text: &str, argb: u32) {
        // SAFETY: as in `log`.
        unsafe { (self.api.draw_text)(self.raw, x, y, RStr::new(text), argb, false) }
    }

    /// Width of `text` in GUI pixels. Only measures during [`Plugin::hud`];
    /// 0 elsewhere.
    pub fn text_width(&mut self, text: &str) -> f32 {
        // SAFETY: as in `log`.
        unsafe { (self.api.text_width)(self.raw, RStr::new(text)) }
    }

    /// The local player, when in a world.
    pub fn player(&mut self) -> Option<PlayerInfo> {
        let mut out = PlayerInfo::default();
        // SAFETY: as in `log`; `out` is a valid place to write.
        unsafe { (self.api.player)(self.raw, &mut out) }.then_some(out)
    }

    /// The screen size, GUI scale and frame rate.
    pub fn screen(&mut self) -> ScreenInfo {
        let mut out = ScreenInfo::default();
        // SAFETY: as in `player`.
        unsafe { (self.api.screen)(self.raw, &mut out) };
        out
    }

    /// Whether the key with this vanilla id (`key.keyboard.h`) is held.
    pub fn key_down(&mut self, key: &str) -> bool {
        // SAFETY: as in `log`.
        unsafe { (self.api.key_down)(self.raw, RStr::new(key)) }
    }

    /// Whether the game's table has the function at byte `offset`.
    fn has(&self, offset: usize) -> bool {
        self.api.size as usize >= offset + size_of::<usize>()
    }

    /// Whether a key bind is held, by its `options.txt` id
    /// (`key.eternal.zoom`). False in a game too old to say.
    pub fn action_down(&mut self, id: &str) -> bool {
        if !self.has(std::mem::offset_of!(HostApi, action_down)) {
            return false;
        }
        // SAFETY: as in `log`; the game's table has the function.
        unsafe { (self.api.action_down)(self.raw, RStr::new(id)) }
    }

    /// Whether a key bind went down since the last frame, by its
    /// `options.txt` id, so a tap quicker than a frame still counts. False
    /// in a game too old to say.
    pub fn action_pressed(&mut self, id: &str) -> bool {
        if !self.has(std::mem::offset_of!(HostApi, action_pressed)) {
            return false;
        }
        // SAFETY: as in `action_down`.
        unsafe { (self.api.action_pressed)(self.raw, RStr::new(id)) }
    }

    /// Changes the view until set again (see [`ViewTweaks`]). Does nothing
    /// in a game too old for it.
    pub fn set_view(&mut self, view: &ViewTweaks) {
        if self.has(std::mem::offset_of!(HostApi, set_view)) {
            // SAFETY: as in `action_down`; `view` lives for the call.
            unsafe { (self.api.set_view)(self.raw, view) }
        }
    }

    /// The folder for the plugin's settings, or `None` in a game too old to
    /// say.
    pub fn config_dir(&mut self) -> Option<std::path::PathBuf> {
        if !self.has(std::mem::offset_of!(HostApi, config_dir)) {
            return None;
        }
        // SAFETY: as in `action_down`; the string lives for the call.
        let dir = unsafe { (self.api.config_dir)(self.raw).as_str() };
        (!dir.is_empty()).then(|| dir.into())
    }
}

/// A plugin. Every method but [`Plugin::load`] has a default that does
/// nothing, so implement only the events you need.
pub trait Plugin: Sized + 'static {
    /// Shown in the log and the plugin list.
    const NAME: &'static str;
    /// Usually `env!("CARGO_PKG_VERSION")`.
    const VERSION: &'static str;

    /// Called once when the game starts.
    fn load(ctx: &mut Ctx) -> Self;

    /// 20 times a second while in a world.
    fn tick(&mut self, _ctx: &mut Ctx) {}

    /// Each frame while in a world with the HUD shown. Draw with
    /// [`Ctx::draw_rect`] and [`Ctx::draw_text`].
    fn hud(&mut self, _ctx: &mut Ctx) {}

    /// A chat or system message arrived. [`Flow::Cancel`] hides it.
    fn chat_received(&mut self, _ctx: &mut Ctx, _message: &str) -> Flow {
        Flow::Continue
    }

    /// The player is sending a chat line or `/command`. [`Flow::Cancel`]
    /// keeps it from the server: that is how to make a client command.
    fn chat_send(&mut self, _ctx: &mut Ctx, _message: &str) -> Flow {
        Flow::Continue
    }

    /// A key went down in a world with no screen open; `key` is its vanilla
    /// id (`key.keyboard.h`). [`Flow::Cancel`] keeps the game from acting
    /// on it.
    fn key_pressed(&mut self, _ctx: &mut Ctx, _key: &str) -> Flow {
        Flow::Continue
    }

    /// The player entered a world or server.
    fn join(&mut self, _ctx: &mut Ctx) {}

    /// The player left it.
    fn leave(&mut self, _ctx: &mut Ctx) {}

    /// Each frame in a world, before the camera is placed; `partial_tick`
    /// is how far the frame is between ticks (0 to 1).
    fn frame(&mut self, _ctx: &mut Ctx, _partial_tick: f32) {}

    /// The mouse wheel turned by `delta` (positive away from the player) in
    /// a world with no screen open. [`Flow::Cancel`] keeps it from the
    /// hotbar.
    fn scroll(&mut self, _ctx: &mut Ctx, _delta: f64) -> Flow {
        Flow::Continue
    }
}

/// Exports `$plugin` (a type that implements [`Plugin`]) as this library's
/// plugin. Use it once, in the crate root.
#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn eternal_plugin_entry() -> *const $crate::PluginVTable {
            static VTABLE: $crate::PluginVTable = $crate::vtable::<$plugin>();
            &VTABLE
        }
    };
}

/// The table [`export_plugin!`] exports.
#[doc(hidden)]
pub const fn vtable<P: Plugin>() -> PluginVTable {
    PluginVTable {
        abi_version: ABI_VERSION,
        name: RStr::new(P::NAME),
        version: RStr::new(P::VERSION),
        create: create::<P>,
        destroy: destroy::<P>,
        on_event: on_event::<P>,
    }
}

unsafe extern "C" fn create<P: Plugin>(api: *const HostApi, raw: *mut HostCtx) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the game passes its live table and context.
        let mut ctx = unsafe { Ctx::from_raw(&*api, raw) };
        Box::into_raw(Box::new(P::load(&mut ctx))).cast::<c_void>()
    }))
    .unwrap_or(std::ptr::null_mut())
}

unsafe extern "C" fn destroy<P: Plugin>(state: *mut c_void) {
    // A panicking Drop is swallowed: the plugin is going away regardless.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `state` came from `create::<P>` and is dropped once.
        drop(unsafe { Box::from_raw(state.cast::<P>()) });
    }));
}

unsafe extern "C" fn on_event<P: Plugin>(
    state: *mut c_void,
    api: *const HostApi,
    raw: *mut HostCtx,
    event: *const Event,
) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the game passes the state `create` made, its live table
        // and context, and an event valid for this call.
        let (plugin, mut ctx, event) =
            unsafe { (&mut *state.cast::<P>(), Ctx::from_raw(&*api, raw), &*event) };
        // SAFETY: the event's text lives for this call.
        let text = unsafe { event.text.as_str() };
        let flow = match event.kind {
            event::TICK => {
                plugin.tick(&mut ctx);
                Flow::Continue
            }
            event::HUD => {
                plugin.hud(&mut ctx);
                Flow::Continue
            }
            event::CHAT_RECEIVED => plugin.chat_received(&mut ctx, text),
            event::CHAT_SEND => plugin.chat_send(&mut ctx, text),
            event::KEY_PRESSED => plugin.key_pressed(&mut ctx, text),
            event::JOIN => {
                plugin.join(&mut ctx);
                Flow::Continue
            }
            event::LEAVE => {
                plugin.leave(&mut ctx);
                Flow::Continue
            }
            event::FRAME => {
                plugin.frame(&mut ctx, event.value as f32);
                Flow::Continue
            }
            event::SCROLL => plugin.scroll(&mut ctx, event.value),
            _ => Flow::Continue,
        };
        match flow {
            Flow::Continue => reply::CONTINUE,
            Flow::Cancel => reply::CANCEL,
        }
    }))
    .unwrap_or(reply::PANICKED)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    thread_local! {
        static SHOWN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    unsafe extern "C" fn log(_: *mut HostCtx, _: u32, _: RStr) {}
    unsafe extern "C" fn show_chat(_: *mut HostCtx, s: RStr) {
        // SAFETY: the plugin passes a live string.
        let s = unsafe { s.as_str() }.to_owned();
        SHOWN.with(|shown| shown.borrow_mut().push(s));
    }
    unsafe extern "C" fn send_chat(_: *mut HostCtx, _: RStr) {}
    unsafe extern "C" fn draw_rect(_: *mut HostCtx, _: f32, _: f32, _: f32, _: f32, _: u32) {}
    unsafe extern "C" fn draw_text(_: *mut HostCtx, _: f32, _: f32, _: RStr, _: u32, _: bool) {}
    unsafe extern "C" fn text_width(_: *mut HostCtx, s: RStr) -> f32 {
        s.len as f32 * 6.0
    }
    unsafe extern "C" fn player(_: *mut HostCtx, out: *mut PlayerInfo) -> bool {
        let info = PlayerInfo {
            y: 64.0,
            ..PlayerInfo::default()
        };
        // SAFETY: the plugin passes a place to write.
        unsafe { out.write(info) };
        true
    }
    unsafe extern "C" fn screen(_: *mut HostCtx, _: *mut ScreenInfo) {}
    unsafe extern "C" fn key_down(_: *mut HostCtx, _: RStr) -> bool {
        false
    }
    unsafe extern "C" fn action_down(_: *mut HostCtx, id: RStr) -> bool {
        // SAFETY: the plugin's string, live for the call.
        unsafe { id.as_str() == "key.eternal.zoom" }
    }
    unsafe extern "C" fn set_view(_: *mut HostCtx, view: *const ViewTweaks) {
        // SAFETY: the plugin's, live for the call.
        let fov = unsafe { (*view).fov_scale };
        SHOWN.with(|shown| shown.borrow_mut().push(format!("fov {fov}")));
    }
    unsafe extern "C" fn config_dir(_: *mut HostCtx) -> RStr {
        RStr::new("/game/config")
    }
    unsafe extern "C" fn action_pressed(_: *mut HostCtx, _: RStr) -> bool {
        false
    }

    static HOST: HostApi = HostApi {
        abi_version: ABI_VERSION,
        size: size_of::<HostApi>() as u32,
        log,
        show_chat,
        send_chat,
        draw_rect,
        draw_text,
        text_width,
        player,
        screen,
        key_down,
        action_down,
        set_view,
        config_dir,
        action_pressed,
    };

    struct Probe {
        ticks: u32,
    }

    impl Plugin for Probe {
        const NAME: &'static str = "probe";
        const VERSION: &'static str = "1.2.3";

        fn load(_ctx: &mut Ctx) -> Self {
            Probe { ticks: 0 }
        }

        fn tick(&mut self, ctx: &mut Ctx) {
            self.ticks += 1;
            let y = ctx.player().expect("in a world").y;
            ctx.show_chat(&format!("tick {} at y {y}", self.ticks));
        }

        fn chat_send(&mut self, ctx: &mut Ctx, message: &str) -> Flow {
            if message == ".boom" {
                panic!("asked to");
            }
            if message == ".probe" {
                let width = ctx.text_width("abc");
                ctx.show_chat(&format!("width {width}"));
                return Flow::Cancel;
            }
            Flow::Continue
        }

        fn frame(&mut self, ctx: &mut Ctx, partial_tick: f32) {
            let zoom = ctx.action_down("key.eternal.zoom");
            let dir = ctx.config_dir().expect("a new host has one");
            ctx.show_chat(&format!(
                "frame {partial_tick} zoom {zoom} in {}",
                dir.display()
            ));
            ctx.set_view(&ViewTweaks {
                fov_scale: 0.25,
                ..ViewTweaks::default()
            });
        }

        fn scroll(&mut self, _ctx: &mut Ctx, delta: f64) -> Flow {
            if delta > 0.0 {
                Flow::Cancel
            } else {
                Flow::Continue
            }
        }
    }

    export_plugin!(Probe);

    fn send(state: *mut c_void, kind: u32, text: &str) -> u32 {
        let table = vtable::<Probe>();
        let event = Event {
            kind,
            text: RStr::new(text),
            value: if kind == event::FRAME { 0.5 } else { 1.0 },
        };
        // SAFETY: `state` came from `create`, the host table is static.
        unsafe { (table.on_event)(state, &HOST, std::ptr::null_mut(), &event) }
    }

    #[test]
    fn events_cross_the_c_boundary() {
        // SAFETY: the export returns a pointer to a static table.
        let table = unsafe { &*eternal_plugin_entry() };
        assert_eq!(table.abi_version, ABI_VERSION);
        // SAFETY: static strings.
        assert_eq!(unsafe { table.name.as_str() }, "probe");
        assert_eq!(unsafe { table.version.as_str() }, "1.2.3");

        // SAFETY: the static host table; the fake functions ignore the context.
        let state = unsafe { (table.create)(&HOST, std::ptr::null_mut()) };
        assert!(!state.is_null());

        assert_eq!(send(state, event::TICK, ""), reply::CONTINUE);
        assert_eq!(send(state, event::CHAT_SEND, ".probe"), reply::CANCEL);
        assert_eq!(send(state, event::CHAT_SEND, "hello"), reply::CONTINUE);
        assert_eq!(send(state, 9999, "a new event"), reply::CONTINUE);
        SHOWN.with(|shown| {
            assert_eq!(*shown.borrow(), ["tick 1 at y 64", "width 18"]);
        });

        // SAFETY: as for `create`; dropped once.
        unsafe { (table.destroy)(state) };
    }
    #[test]
    fn frame_and_scroll_events_reach_the_new_functions() {
        let table = vtable::<Probe>();
        // SAFETY: as in `events_cross_the_c_boundary`.
        let state = unsafe { (table.create)(&HOST, std::ptr::null_mut()) };
        SHOWN.with(|shown| shown.borrow_mut().clear());
        assert_eq!(send(state, event::FRAME, ""), reply::CONTINUE);
        assert_eq!(send(state, event::SCROLL, ""), reply::CANCEL);
        SHOWN.with(|shown| {
            assert_eq!(
                *shown.borrow(),
                ["frame 0.5 zoom true in /game/config", "fov 0.25"]
            );
        });
        // SAFETY: made above, destroyed once.
        unsafe { (table.destroy)(state) };
    }

    #[test]
    fn a_game_without_the_new_functions_is_never_called_for_them() {
        let old = HostApi {
            size: std::mem::offset_of!(HostApi, action_down) as u32,
            ..HOST
        };
        // SAFETY: the fake functions ignore the context.
        let mut ctx = unsafe { Ctx::from_raw(&old, std::ptr::null_mut()) };
        assert!(!ctx.action_down("key.eternal.zoom"));
        assert!(ctx.config_dir().is_none());
    }

    #[test]
    fn a_panic_is_caught_and_reported() {
        let table = vtable::<Probe>();
        // SAFETY: as in `events_cross_the_c_boundary`.
        let state = unsafe { (table.create)(&HOST, std::ptr::null_mut()) };
        assert_eq!(send(state, event::CHAT_SEND, ".boom"), reply::PANICKED);
        // SAFETY: as in `events_cross_the_c_boundary`.
        unsafe { (table.destroy)(state) };
    }

    #[test]
    fn argb_packs_channels() {
        assert_eq!(argb(0x80, 0x12, 0x34, 0x56), 0x8012_3456);
    }
}
