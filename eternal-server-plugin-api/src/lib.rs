//! Server plugins for Eternal Client's integrated server.
//!
//! A server plugin is a native library (`.so` on Linux, `.dll` on Windows)
//! that reshapes a singleplayer world: its terrain, its biome climate, and
//! anything that wants a tick. It is chosen when the world is created, saved
//! with the world, and loaded only by that world's integrated server. Joining
//! a multiplayer server never loads one, and leaving the world unloads it.
//!
//! This is a separate boundary from `eternal-plugin-api` (client plugins):
//! those run in the game's client, these run in the world's server.
//!
//! ```ignore
//! use eternal_server_plugin_api::{RouterEntry, Sampler, ServerPlugin, export_server_plugin};
//!
//! struct Tall;
//!
//! impl ServerPlugin for Tall {
//!     fn create(_host: &Host) -> Self { Tall }
//!     fn hooked_entries(&self) -> u32 { RouterEntry::FinalDensity.bit() }
//!     fn router(&self, _e: RouterEntry, _x: i32, y: i32, _z: i32, vanilla: f32, _s: &Sampler) -> f32 {
//!         vanilla + (y as f32 - 63.0) * -0.001
//!     }
//! }
//!
//! export_server_plugin!(Tall);
//! ```
//!
//! # The boundary
//!
//! Steel's density functions are compiled into the server, so a plugin does
//! not edit a function tree. It filters the values that come out of the noise
//! router: for each hooked [`RouterEntry`] it is handed the vanilla value at a
//! position and returns the value to use, and may read the other vanilla
//! entries at that position through [`Sampler`]. See [`RouterEntry`] for where
//! each entry applies.
//!
//! The ABI is versioned by [`SERVER_ABI_VERSION`]. Additions that old plugins
//! can ignore (new vtable functions at its end, new [`ServerHost`] fields at
//! its end) do not change it; each table carries its `size`, so either side
//! can tell which fields the other has. Never reorder or remove fields.
//!
//! Hooks run on many generation threads at once, so a plugin is `Send + Sync`
//! and keeps state behind its own locks. A panic is caught at the boundary:
//! the game logs it, stops calling that plugin and keeps going with vanilla
//! values. Don't build plugins with `panic = "abort"`.
//!
//! A plugin changes terrain, so the world remembers which plugins (and which
//! versions) made it. Remove one and the world refuses to open rather than
//! generate different terrain next to the old.

#![warn(missing_docs)]

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[cfg(feature = "host")]
pub mod manifest;

/// The version of the boundary. The game refuses a plugin built against
/// another version.
pub const SERVER_ABI_VERSION: u32 = 1;

/// The symbol every server plugin exports:
/// `extern "C" fn(abi_version: u32) -> *const ServerPluginVTable`. It
/// returns null for an ABI version it cannot serve.
pub const ENTRY_SYMBOL: &str = "eternal_server_plugin_entry";

/// A router entry a plugin can reshape or read.
///
/// - [`FinalDensity`](Self::FinalDensity) is terrain: positive is solid,
///   negative is air. It is applied per block when chunks fill and in the
///   column scans for surface height, with the vanilla air shortcut off. It is
///   the entry a terrain plugin hooks.
/// - [`Temperature`](Self::Temperature) to [`Ridges`](Self::Ridges) (and
///   [`Depth`](Self::Depth)) are the overworld biome source's climate inputs.
///   Hooking them changes which biomes generate, not the terrain shape (the
///   shape is baked into the compiled final density). Read them from
///   [`Sampler`] to shape terrain from the vanilla landscape instead.
///
/// Only the overworld is hooked.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouterEntry {
    /// Terrain density, positive is solid.
    FinalDensity = 0,
    /// Depth below the surface, used by terrain and biomes.
    Depth = 1,
    /// How far inland.
    Continentalness = 2,
    /// How worn down the land is: low is mountainous.
    Erosion = 3,
    /// Peaks and valleys (weirdness).
    Ridges = 4,
    /// Biome temperature.
    Temperature = 5,
    /// Biome humidity.
    Vegetation = 6,
}

impl RouterEntry {
    /// This entry's bit in [`ServerPlugin::hooked_entries`].
    #[must_use]
    pub const fn bit(self) -> u32 {
        1 << self as u32
    }

    /// The entry with this number, if there is one.
    #[must_use]
    pub const fn from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::FinalDensity),
            1 => Some(Self::Depth),
            2 => Some(Self::Continentalness),
            3 => Some(Self::Erosion),
            4 => Some(Self::Ridges),
            5 => Some(Self::Temperature),
            6 => Some(Self::Vegetation),
            _ => None,
        }
    }
}

/// A borrowed UTF-8 string, valid for the call it is passed to.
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
    #[must_use]
    pub const fn new(s: &str) -> Self {
        Self {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    /// The string again.
    ///
    /// # Safety
    ///
    /// `ptr` and `len` must describe valid UTF-8 that outlives `'a`.
    #[must_use]
    pub unsafe fn as_str<'a>(&self) -> &'a str {
        // SAFETY: the caller promises validity.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.ptr, self.len)) }
    }
}

/// How a plugin reads vanilla router values at a position. Valid for one
/// call to the router function only.
#[repr(C)]
pub struct RouterSampler {
    /// Pass back to `sample`.
    pub ctx: *mut c_void,
    /// The vanilla value of `entry` (a [`RouterEntry`] number) at the block
    /// position. [`RouterEntry::FinalDensity`] reads 0: it is what the hook
    /// is already filtering.
    pub sample: extern "C" fn(ctx: *mut c_void, entry: u32, x: i32, y: i32, z: i32) -> f32,
}

/// What the game gives a plugin when it is created. Append-only: `size`
/// says how much of it the game filled.
#[repr(C)]
pub struct ServerHostApi {
    /// `size_of` this struct as the game built it.
    pub size: u32,
    /// The game's [`SERVER_ABI_VERSION`].
    pub abi_version: u32,
    /// Writes a line to the game log: level 0 error, 1 warn, 2 info, 3 debug.
    pub log: extern "C" fn(level: u32, message: RStr),
    /// The world's folder, where a plugin may keep its own files.
    pub world_dir: RStr,
    /// The overworld's lowest block Y.
    pub min_y: i32,
    /// The overworld's height in blocks.
    pub height: i32,
    /// The overworld's sea level. Compiled into the server: read-only.
    pub sea_level: i32,
}

/// What a plugin hands the game. Append-only: `size` says how much of it the
/// plugin filled, and the game treats missing trailing functions as null.
#[repr(C)]
pub struct ServerPluginVTable {
    /// `size_of` this struct as the plugin built it.
    pub size: u32,
    /// The plugin's [`SERVER_ABI_VERSION`].
    pub abi_version: u32,
    /// Makes the plugin's state for one world session. Null on failure.
    pub create: extern "C" fn(host: *const ServerHostApi) -> *mut c_void,
    /// Drops the state. Called once, after the server has stopped.
    pub destroy: extern "C" fn(instance: *mut c_void),
    /// The [`RouterEntry::bit`]s the plugin filters.
    pub hooked_entries: extern "C" fn(instance: *mut c_void) -> u32,
    /// Filters one entry at a block position. Called from any thread.
    pub router: extern "C" fn(
        instance: *mut c_void,
        entry: u32,
        x: i32,
        y: i32,
        z: i32,
        vanilla: f32,
        sampler: *const RouterSampler,
    ) -> f32,
    /// A dimension's world loaded (its key, like `minecraft:overworld`).
    pub world_loaded: extern "C" fn(instance: *mut c_void, dimension: RStr, seed: i64),
    /// The server finished a tick (from 1, 20 a second).
    pub tick: extern "C" fn(instance: *mut c_void, tick: u64),
}

/// The log level numbers for [`ServerHostApi::log`].
#[derive(Clone, Copy, Debug)]
#[repr(u32)]
pub enum LogLevel {
    /// Something broke.
    Error = 0,
    /// Something is off.
    Warn = 1,
    /// Worth noting.
    Info = 2,
    /// For debugging.
    Debug = 3,
}

/// The host as a plugin sees it, while it is being created.
pub struct Host<'a> {
    api: &'a ServerHostApi,
}

impl<'a> Host<'a> {
    #[doc(hidden)]
    #[must_use]
    pub const fn new(api: &'a ServerHostApi) -> Self {
        Self { api }
    }

    /// Writes a line to the game log.
    pub fn log(&self, level: LogLevel, message: &str) {
        (self.api.log)(level as u32, RStr::new(message));
    }

    /// The world's folder.
    #[must_use]
    pub fn world_dir(&self) -> &str {
        // SAFETY: the game passes valid UTF-8 for the duration of `create`.
        unsafe { self.api.world_dir.as_str() }
    }

    /// The overworld's lowest block Y.
    #[must_use]
    pub const fn min_y(&self) -> i32 {
        self.api.min_y
    }

    /// The overworld's height in blocks.
    #[must_use]
    pub const fn height(&self) -> i32 {
        self.api.height
    }

    /// The overworld's sea level.
    #[must_use]
    pub const fn sea_level(&self) -> i32 {
        self.api.sea_level
    }
}

/// Reads vanilla router values during a hook.
pub struct Sampler<'a> {
    raw: &'a RouterSampler,
}

impl Sampler<'_> {
    /// The vanilla value of `entry` at a block position.
    #[must_use]
    pub fn get(&self, entry: RouterEntry, x: i32, y: i32, z: i32) -> f32 {
        (self.raw.sample)(self.raw.ctx, entry as u32, x, y, z)
    }
}

/// A server plugin. Implement it and pass the type to
/// [`export_server_plugin!`].
pub trait ServerPlugin: Send + Sync + Sized + 'static {
    /// Makes the plugin for one world session.
    fn create(host: &Host) -> Self;

    /// The [`RouterEntry::bit`]s this plugin filters, or'ed together. An
    /// entry outside it costs nothing.
    fn hooked_entries(&self) -> u32 {
        0
    }

    /// The value to use for `entry` at a block position, given the vanilla
    /// one. Called from many threads, for every block of new terrain.
    fn router(
        &self,
        _entry: RouterEntry,
        _x: i32,
        _y: i32,
        _z: i32,
        vanilla: f32,
        _sampler: &Sampler,
    ) -> f32 {
        vanilla
    }

    /// A dimension's world loaded.
    fn world_loaded(&self, _dimension: &str, _seed: i64) {}

    /// The server finished a tick.
    fn tick(&self, _tick: u64) {}
}

#[doc(hidden)]
// The host calls these through the vtable's `extern "C" fn` pointers with
// pointers it made, so they stay safe-typed for the table.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub mod glue {
    use super::*;

    pub extern "C" fn create<P: ServerPlugin>(host: *const ServerHostApi) -> *mut c_void {
        catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: the game passes a live table.
            let host = Host::new(unsafe { &*host });
            Box::into_raw(Box::new(P::create(&host))).cast()
        }))
        .unwrap_or(std::ptr::null_mut())
    }

    pub extern "C" fn destroy<P: ServerPlugin>(instance: *mut c_void) {
        // SAFETY: made by `create`.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            drop(unsafe { Box::from_raw(instance.cast::<P>()) })
        }));
    }

    pub extern "C" fn hooked_entries<P: ServerPlugin>(instance: *mut c_void) -> u32 {
        // SAFETY: made by `create`.
        let plugin = unsafe { &*instance.cast::<P>() };
        catch_unwind(AssertUnwindSafe(|| plugin.hooked_entries())).unwrap_or(0)
    }

    pub extern "C" fn router<P: ServerPlugin>(
        instance: *mut c_void,
        entry: u32,
        x: i32,
        y: i32,
        z: i32,
        vanilla: f32,
        sampler: *const RouterSampler,
    ) -> f32 {
        let Some(entry) = RouterEntry::from_u32(entry) else {
            return vanilla;
        };
        // SAFETY: made by `create`; the sampler lives for this call.
        let (plugin, sampler) = unsafe { (&*instance.cast::<P>(), &*sampler) };
        catch_unwind(AssertUnwindSafe(|| {
            plugin.router(entry, x, y, z, vanilla, &Sampler { raw: sampler })
        }))
        .unwrap_or(vanilla)
    }

    pub extern "C" fn world_loaded<P: ServerPlugin>(instance: *mut c_void, dim: RStr, seed: i64) {
        // SAFETY: made by `create`; the string lives for this call.
        let (plugin, dim) = unsafe { (&*instance.cast::<P>(), dim.as_str()) };
        let _ = catch_unwind(AssertUnwindSafe(|| plugin.world_loaded(dim, seed)));
    }

    pub extern "C" fn tick<P: ServerPlugin>(instance: *mut c_void, tick: u64) {
        // SAFETY: made by `create`.
        let plugin = unsafe { &*instance.cast::<P>() };
        let _ = catch_unwind(AssertUnwindSafe(|| plugin.tick(tick)));
    }

    /// The vtable for `P`.
    pub const fn vtable<P: ServerPlugin>() -> ServerPluginVTable {
        ServerPluginVTable {
            size: std::mem::size_of::<ServerPluginVTable>() as u32,
            abi_version: SERVER_ABI_VERSION,
            create: create::<P>,
            destroy: destroy::<P>,
            hooked_entries: hooked_entries::<P>,
            router: router::<P>,
            world_loaded: world_loaded::<P>,
            tick: tick::<P>,
        }
    }
}

/// Exports a [`ServerPlugin`] from the library.
#[macro_export]
macro_rules! export_server_plugin {
    ($plugin:ty) => {
        /// The entry point the game looks up.
        #[unsafe(no_mangle)]
        pub extern "C" fn eternal_server_plugin_entry(
            abi_version: u32,
        ) -> *const $crate::ServerPluginVTable {
            static VTABLE: $crate::ServerPluginVTable = $crate::glue::vtable::<$plugin>();
            if abi_version == $crate::SERVER_ABI_VERSION {
                &VTABLE
            } else {
                ::std::ptr::null()
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Doubler;
    impl ServerPlugin for Doubler {
        fn create(_host: &Host) -> Self {
            Doubler
        }
        fn hooked_entries(&self) -> u32 {
            RouterEntry::FinalDensity.bit()
        }
        fn router(
            &self,
            _e: RouterEntry,
            _x: i32,
            _y: i32,
            _z: i32,
            vanilla: f32,
            sampler: &Sampler,
        ) -> f32 {
            vanilla * 2.0 + sampler.get(RouterEntry::Erosion, 0, 0, 0)
        }
    }

    extern "C" fn sample(_ctx: *mut c_void, entry: u32, _x: i32, _y: i32, _z: i32) -> f32 {
        entry as f32
    }

    extern "C" fn log(_l: u32, _m: RStr) {}

    #[test]
    fn vtable_carries_its_size_and_version() {
        let table = glue::vtable::<Doubler>();
        assert_eq!(table.abi_version, SERVER_ABI_VERSION);
        assert_eq!(
            table.size as usize,
            std::mem::size_of::<ServerPluginVTable>()
        );
    }

    #[test]
    fn a_plugin_runs_through_the_table() {
        let host = ServerHostApi {
            size: size_of::<ServerHostApi>() as u32,
            abi_version: SERVER_ABI_VERSION,
            log,
            world_dir: RStr::new("/w"),
            min_y: -64,
            height: 384,
            sea_level: 63,
        };
        let table = glue::vtable::<Doubler>();
        let instance = (table.create)(&host);
        assert!(!instance.is_null());
        assert_eq!((table.hooked_entries)(instance), 1);
        let sampler = RouterSampler {
            ctx: std::ptr::null_mut(),
            sample,
        };
        // 3 * 2 + erosion's number, 3.
        let value = (table.router)(instance, 0, 1, 2, 3, 3.0, &sampler);
        assert!((value - 9.0).abs() < 1e-6);
        // An unknown entry passes the vanilla value through.
        assert!(((table.router)(instance, 99, 0, 0, 0, 5.0, &sampler) - 5.0).abs() < 1e-6);
        (table.destroy)(instance);
    }

    #[test]
    fn entry_bits_are_stable() {
        assert_eq!(RouterEntry::FinalDensity.bit(), 1);
        assert_eq!(RouterEntry::Vegetation.bit(), 64);
        assert_eq!(RouterEntry::from_u32(3), Some(RouterEntry::Erosion));
    }
}
