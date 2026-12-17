//! Runtime loading of the Vulkan loader, behind the `loaded` feature.
//!
//! Without it, `vkGetInstanceProcAddr` is linked, so a machine without a
//! Vulkan loader can't even start the program. With it, nothing is linked:
//! the program calls [`load`] (or [`load_from`]) first and handles the error.

use std::ffi::{OsStr, c_char};
use std::sync::{Mutex, RwLock};

use crate::vk;

type GetInstanceProcAddr =
    unsafe extern "system" fn(vk::vkInstance, *const c_char) -> vk::PFN_vkVoidFunction;

/// The entry point every command is found through.
/// Eternal: replaceable by [`load_icd`], so a program can fall back to a
/// driver of its own after the system's failed.
static ENTRY: RwLock<Option<GetInstanceProcAddr>> = RwLock::new(None);

/// Every library opened, kept open for the rest of the program: objects
/// made through one may outlive the switch to another.
static LIBRARIES: Mutex<Vec<libloading::Library>> = Mutex::new(Vec::new());

fn entry() -> Option<GetInstanceProcAddr> {
    *ENTRY.read().unwrap_or_else(|e| e.into_inner())
}

fn keep(library: libloading::Library, entry: GetInstanceProcAddr) {
    LIBRARIES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(library);
    *ENTRY.write().unwrap_or_else(|e| e.into_inner()) = Some(entry);
}

#[cfg(windows)]
const LIBRARY_NAMES: &[&str] = &["vulkan-1.dll"];
#[cfg(target_os = "android")]
const LIBRARY_NAMES: &[&str] = &["libvulkan.so"];
#[cfg(target_vendor = "apple")]
const LIBRARY_NAMES: &[&str] = &["libvulkan.1.dylib", "libvulkan.dylib", "libMoltenVK.dylib"];
#[cfg(all(unix, not(target_os = "android"), not(target_vendor = "apple")))]
const LIBRARY_NAMES: &[&str] = &["libvulkan.so.1", "libvulkan.so"];

/// Opening the Vulkan loader, or finding its entry point, failed.
#[derive(Debug)]
pub struct LoadError(libloading::Error);

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "failed to load the Vulkan loader: {}", self.0)
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// Loads the platform's Vulkan loader by its usual names. Loading again once
/// it succeeded does nothing.
pub fn load() -> Result<(), LoadError> {
    let mut last = None;
    for name in LIBRARY_NAMES {
        // SAFETY: the Vulkan loader's initialisers are safe to run.
        match unsafe { load_from(name) } {
            Ok(()) => return Ok(()),
            Err(error) => last = Some(error),
        }
    }
    Err(last.expect("every platform names at least one library"))
}

/// Loads the Vulkan loader at `path`. Loading again once it succeeded does
/// nothing.
///
/// # Safety
///
/// `path` must be a Vulkan loader: opening a library runs its initialisers,
/// and its `vkGetInstanceProcAddr` is trusted to have Vulkan's signature.
pub unsafe fn load_from(path: impl AsRef<OsStr>) -> Result<(), LoadError> {
    if entry().is_some() {
        return Ok(());
    }
    // SAFETY: the caller guarantees `path` is a Vulkan loader.
    let library = unsafe { libloading::Library::new(path.as_ref()) }.map_err(LoadError)?;
    // SAFETY: Vulkan defines `vkGetInstanceProcAddr` with this signature.
    let entry = *unsafe { library.get::<GetInstanceProcAddr>(b"vkGetInstanceProcAddr\0") }
        .map_err(LoadError)?;
    keep(library, entry);
    Ok(())
}

/// Eternal: uses the driver (ICD) library at `path` directly, with no
/// Vulkan loader, in place of whatever was loaded before: its
/// `vk_icdGetInstanceProcAddr` becomes the entry point, after agreeing the
/// loader-driver interface version 5 with it (the driver makes its own
/// surfaces). The Windows loader ignores `VK_DRIVER_FILES` in elevated
/// processes, which is every process in Windows Sandbox.
///
/// # Safety
///
/// `path` must be a Vulkan driver library, and nothing made through the
/// previous entry point may be used with the new one.
pub unsafe fn load_icd(path: impl AsRef<OsStr>) -> Result<(), LoadError> {
    type Negotiate = unsafe extern "system" fn(*mut u32) -> i32;
    // SAFETY: the caller guarantees `path` is a Vulkan driver.
    let library = unsafe { libloading::Library::new(path.as_ref()) }.map_err(LoadError)?;
    // SAFETY: the driver interface defines these with these signatures.
    let entry = *unsafe { library.get::<GetInstanceProcAddr>(b"vk_icdGetInstanceProcAddr\0") }
        .map_err(LoadError)?;
    if let Ok(negotiate) = unsafe { library.get::<Negotiate>(b"vk_icdNegotiateLoaderICDInterfaceVersion\0") } {
        let mut version = 5u32;
        // SAFETY: the driver reads and lowers the version it supports.
        let _ = unsafe { negotiate(&mut version) };
    }
    keep(library, entry);
    Ok(())
}

/// <https://docs.vulkan.org/refpages/latest/refpages/source/vkGetInstanceProcAddr.html>,
/// named as the linked one is so the rest of the crate calls either.
///
/// # Safety
///
/// The arguments must meet Vulkan's valid usage for the command.
///
/// # Panics
///
/// When [`load`] or [`load_from`] hasn't succeeded yet.
#[allow(non_snake_case)]
pub unsafe fn vkGetInstanceProcAddr(
    instance: vk::vkInstance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    let entry = entry()
        .expect("Vulkan loader not loaded: call `pyronyx::load()` or `pyronyx::load_from()` and check that it returned Ok before making any Vulkan call");
    // SAFETY: forwarded unchanged to the loader's own entry point.
    unsafe { entry(instance, name) }
}
