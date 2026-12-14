//! Eternal: per-world server plugins. A world lists plugins; this loads their
//! libraries for that world's integrated server and hands Steel the hooks.
//! The hooks, the plugin instances and the libraries all live in one
//! [`PluginSession`], so closing the world removes every trace of them and
//! nothing reaches a later world or a multiplayer connection.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eternal_server_plugin_api::{
    ENTRY_SYMBOL, RStr, RouterSampler as ApiSampler, SERVER_ABI_VERSION, ServerHostApi,
    ServerPluginVTable,
};
use steel_worldgen::eternal_hooks::{self, RouterEntry, RouterSampler, WorldgenHooks};

/// A plugin a world needs, resolved to its library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerPluginSpec {
    /// The plugin's id.
    pub id: String,
    /// The library file.
    pub library: PathBuf,
}

/// One loaded plugin.
struct Loaded {
    id: String,
    vtable: *const ServerPluginVTable,
    instance: *mut c_void,
    mask: u32,
    /// A panic in the plugin turns it off for the rest of the session.
    dead: AtomicBool,
    /// Declared last, so the library outlives everything above it.
    _library: libloading::Library,
}

// SAFETY: the plugin contract is `Send + Sync` state behind a vtable of plain
// functions; the pointers are only used through it.
unsafe impl Send for Loaded {}
// SAFETY: as above.
unsafe impl Sync for Loaded {}

impl Loaded {
    fn vtable(&self) -> &ServerPluginVTable {
        // SAFETY: points at the library's static table, which `_library` keeps
        // mapped.
        unsafe { &*self.vtable }
    }

    /// Runs a plugin call, turning the plugin off if it panics (a plugin's
    /// own glue catches panics, so this is a second net for a foreign one).
    fn guarded<T>(&self, fallback: T, call: impl FnOnce() -> T) -> T {
        if self.dead.load(Ordering::Relaxed) {
            return fallback;
        }
        catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| {
            if !self.dead.swap(true, Ordering::Relaxed) {
                tracing::error!("Server plugin {} panicked and was turned off", self.id);
            }
            fallback
        })
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        let destroy = self.vtable().destroy;
        let instance = self.instance;
        let _ = catch_unwind(AssertUnwindSafe(|| destroy(instance)));
    }
}

/// Steel's hooks, answered by the loaded plugins in the world's order.
struct Adapter {
    plugins: Vec<Loaded>,
    mask: u32,
}

extern "C" fn host_log(level: u32, message: RStr) {
    // SAFETY: the plugin passes valid UTF-8 for this call.
    let text = unsafe { message.as_str() };
    match level {
        0 => tracing::error!(target: "server_plugin", "{text}"),
        1 => tracing::warn!(target: "server_plugin", "{text}"),
        2 => tracing::info!(target: "server_plugin", "{text}"),
        _ => tracing::debug!(target: "server_plugin", "{text}"),
    }
}

extern "C" fn sample_trampoline(ctx: *mut c_void, entry: u32, x: i32, y: i32, z: i32) -> f32 {
    let Some(entry) = RouterEntry::from_u32(entry) else {
        return 0.0;
    };
    // SAFETY: `ctx` is the `&mut &mut dyn RouterSampler` set up in `router`,
    // alive for the plugin call.
    let sampler = unsafe { &mut *ctx.cast::<&mut dyn RouterSampler>() };
    catch_unwind(AssertUnwindSafe(|| sampler.sample(entry, x, y, z))).unwrap_or(0.0)
}

impl WorldgenHooks for Adapter {
    fn mask(&self) -> u32 {
        self.mask
    }

    fn router(
        &self,
        entry: RouterEntry,
        x: i32,
        y: i32,
        z: i32,
        vanilla: f32,
        sampler: &mut dyn RouterSampler,
    ) -> f32 {
        let mut dynamic: &mut dyn RouterSampler = sampler;
        let raw = ApiSampler {
            ctx: (&raw mut dynamic).cast(),
            sample: sample_trampoline,
        };
        let mut value = vanilla;
        for plugin in &self.plugins {
            if plugin.mask & (1 << entry as u32) != 0 {
                let router = plugin.vtable().router;
                value = plugin.guarded(value, || {
                    router(plugin.instance, entry as u32, x, y, z, value, &raw)
                });
            }
        }
        value
    }

    fn world_loaded(&self, dimension: &str, seed: i64) {
        for plugin in &self.plugins {
            let call = plugin.vtable().world_loaded;
            plugin.guarded((), || call(plugin.instance, RStr::new(dimension), seed));
        }
    }

    fn tick(&self, tick: u64) {
        for plugin in &self.plugins {
            let call = plugin.vtable().tick;
            plugin.guarded((), || call(plugin.instance, tick));
        }
    }
}

/// The server plugins of one world session. Dropping it removes the hooks,
/// then destroys the plugins and unloads their libraries, so run it after the
/// server has stopped.
pub struct PluginSession {
    adapter: Option<Arc<Adapter>>,
}

impl PluginSession {
    /// Loads `specs` for the world at `world_dir` and installs their hooks.
    /// With no specs this still removes any hooks left behind, so the world
    /// generates vanilla terrain.
    ///
    /// # Errors
    ///
    /// When a library will not load, is built for another ABI, or its plugin
    /// refuses to start. Nothing stays installed then.
    pub fn start(specs: &[ServerPluginSpec], world_dir: &Path) -> Result<Self, String> {
        eternal_hooks::clear();
        if specs.is_empty() {
            return Ok(Self { adapter: None });
        }
        let world_dir_text = world_dir.to_string_lossy().into_owned();
        let host = ServerHostApi {
            size: size_of::<ServerHostApi>() as u32,
            abi_version: SERVER_ABI_VERSION,
            log: host_log,
            world_dir: RStr::new(&world_dir_text),
            min_y: -64,
            height: 384,
            sea_level: 63,
        };
        let mut plugins = Vec::with_capacity(specs.len());
        for spec in specs {
            plugins.push(load(spec, &host)?);
        }
        let mask = plugins.iter().fold(0, |m, p| m | p.mask);
        let adapter = Arc::new(Adapter { plugins, mask });
        eternal_hooks::install(Arc::clone(&adapter) as Arc<dyn WorldgenHooks>);
        tracing::info!(
            "Server plugins loaded: {}",
            specs
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        Ok(Self {
            adapter: Some(adapter),
        })
    }
}

impl Drop for PluginSession {
    fn drop(&mut self) {
        if self.adapter.take().is_some() {
            eternal_hooks::clear();
        }
    }
}

fn load(spec: &ServerPluginSpec, host: &ServerHostApi) -> Result<Loaded, String> {
    let id = &spec.id;
    // SAFETY: loading a library runs its initializers; server plugins are
    // native code the player installed, like the client's.
    let library = unsafe { libloading::Library::new(&spec.library) }.map_err(|e| {
        format!(
            "server plugin {id}: cannot load {}: {e}",
            spec.library.display()
        )
    })?;
    // SAFETY: the symbol has the signature the API crate documents.
    let entry: libloading::Symbol<extern "C" fn(u32) -> *const ServerPluginVTable> =
        unsafe { library.get(ENTRY_SYMBOL.as_bytes()) }
            .map_err(|_| format!("server plugin {id}: not a server plugin (no {ENTRY_SYMBOL})"))?;
    let vtable = entry(SERVER_ABI_VERSION);
    if vtable.is_null() {
        return Err(format!(
            "server plugin {id}: built for another server ABI than {SERVER_ABI_VERSION}"
        ));
    }
    // SAFETY: non-null, a static in the library.
    let table = unsafe { &*vtable };
    if table.abi_version != SERVER_ABI_VERSION
        || (table.size as usize) < size_of::<ServerPluginVTable>()
    {
        return Err(format!(
            "server plugin {id}: its table is for another ABI version"
        ));
    }
    let instance = (table.create)(host);
    if instance.is_null() {
        return Err(format!("server plugin {id}: failed to start"));
    }
    let mask = (table.hooked_entries)(instance);
    Ok(Loaded {
        id: id.clone(),
        vtable,
        instance,
        mask: mask & 0x7f,
        dead: AtomicBool::new(false),
        _library: library,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_specs_means_no_hooks() {
        let session = PluginSession::start(&[], Path::new("/nonexistent")).unwrap();
        assert!(session.adapter.is_none());
        assert!(!eternal_hooks::active());
    }

    #[test]
    fn a_missing_library_is_an_error_and_installs_nothing() {
        let spec = ServerPluginSpec {
            id: "ghost".into(),
            library: PathBuf::from("/nonexistent/libghost.so"),
        };
        let err = PluginSession::start(&[spec], Path::new("/w"))
            .err()
            .unwrap();
        assert!(err.contains("ghost"), "{err}");
        assert!(!eternal_hooks::active());
    }
}
