use std::ffi::{CStr, c_char};

use pomme_gpu_allocator::vulkan::{Allocator, AllocatorCreateDesc};
#[cfg(debug_assertions)]
use pyronyx::ext::debug_utils::DebugUtilsInstance;
use pyronyx::khr::surface::{SurfaceInstance, SurfacePhysicalDevice};
#[cfg(not(mobile))]
use pyronyx::raw_window_handle::{create_surface, get_required_extensions};
use pyronyx::{khr, vk};
#[cfg(not(mobile))]
use raw_window_handle::HasDisplayHandle;
use raw_window_handle::HasWindowHandle;
use thiserror::Error;
use winit::window::Window;

use crate::IndirectDrawFeatures;

#[derive(Error, Debug)]
pub enum ContextError {
    #[error("Vulkan error: {0}")]
    Vulkan(#[from] vk::Error),

    #[error("no suitable GPU found")]
    NoSuitableGpu,

    /// Eternal: a step before any GPU was chosen failed, the usual sign of
    /// no working Vulkan driver (Windows Sandbox, Remote Desktop, most
    /// virtual machines), where the bare code reads like a memory problem.
    #[error(
        "{step} failed ({error}): no working Vulkan driver was found. \
         Windows Sandbox, Remote Desktop sessions and most virtual machines \
         don't provide one"
    )]
    NoDriver {
        step: &'static str,
        error: vk::Error,
    },

    /// Eternal: a named step after the instance failed, so a tester's log
    /// says where (a bare `ErrorOutOfHostMemory` says nothing).
    #[error("{step} failed: {error}")]
    Step {
        step: &'static str,
        error: vk::Error,
    },

    #[error("allocator error: {0}")]
    Allocator(#[from] pomme_gpu_allocator::AllocationError),

    #[error("{0}")]
    Texture(String),

    #[error("surface error: {0}")]
    HandleError(#[from] raw_window_handle::HandleError),

    #[cfg(vulkan_loaded)]
    #[error("{0}")]
    Loader(#[from] pyronyx::LoadError),
}

const VK_APP_NAME: &CStr = c"Eternal Client";
const VK_APP_VERSION: u32 = vk::make_api_version(0, 0, 1, 0);
const VK_ENGINE_NAME: &CStr = c"Pomme Engine";
const VK_ENGINE_VERSION: u32 = vk::make_api_version(0, 0, 1, 0);
// 1.2 is the highest feature set used; requesting higher makes injected layers
// (e.g. VK_LAYER_OBS_HOOK, capped at 1.3) warn about a version mismatch.
const VK_API_VERSION: u32 = vk::API_VERSION_1_2;

#[cfg(debug_assertions)]
const VALIDATION_LAYERS: &[&CStr] = &[c"VK_LAYER_KHRONOS_validation"];

const DEVICE_EXTENSIONS: &[&CStr] = &[
    khr::swapchain::NAME,
    #[cfg(target_vendor = "apple")]
    khr::portability_subset::NAME,
];

/// Optional, enabled only when the device supports both.
const PRESENT_WAIT_EXTENSIONS: &[&CStr] = &[khr::present_id::NAME, khr::present_wait::NAME];

pub struct Context {
    pub instance: vk::Instance,
    pub surface: vk::SurfaceKHR,

    pub physical_device: vk::PhysicalDevice,
    pub device: super::Device,

    pub graphics_family: u32,
    pub present_queue: vk::Queue,
    pub present_family: u32,

    pub present_wait: bool,
    pub indirect_draw: IndirectDrawFeatures,

    #[cfg(debug_assertions)]
    debug_messenger: vk::DebugUtilsMessengerEXT,

    pub gpu_name: String,
    pub api_version: String,
    /// Eternal: the vendor paths this GPU takes ([`super::gpu_profile`]).
    pub gpu_profile: super::gpu_profile::GpuProfile,
    /// Eternal: F3's vendor row: the vendor and the profile's paths.
    pub gpu_vendor_line: String,
}

impl Context {
    pub fn new(window: &Window) -> Result<Self, ContextError> {
        #[cfg(vulkan_loaded)]
        pyronyx::load()?;
        // Eternal: any failure of the system's driver falls back, not only
        // a missing one: in Windows Sandbox with a virtual GPU, NVIDIA's
        // driver makes an instance and then fails at the device.
        let error = match Self::create(window) {
            Err(error @ ContextError::HandleError(_)) => return Err(error),
            Err(error) => error,
            ok => return ok,
        };
        // Each bundled driver alone, in [`fallback_drivers`]' order: one
        // that can't run the renderer here gives way to the next.
        let mut last = error;
        for driver in fallback_drivers() {
            tracing::warn!("{last}; trying the bundled {}", driver.display());
            // A driver can crash the process rather than fail (Dozen does
            // in Windows Sandbox), and a crash can't be caught: the game
            // first runs itself with only this driver to see it survive.
            if let Err(why) = probe_in_child(&driver) {
                tracing::warn!("The bundled {} failed its check: {why}", driver.display());
                continue;
            }
            // The driver itself, with no loader: the Windows loader ignores
            // `VK_DRIVER_FILES` in elevated processes, and Windows Sandbox
            // runs every process elevated.
            // SAFETY: a bundled Mesa driver, and nothing made through the
            // system's loader is used again.
            #[cfg(vulkan_loaded)]
            if let Err(error) = unsafe { pyronyx::load_icd(&driver) } {
                tracing::warn!("Loading the bundled {} failed: {error}", driver.display());
                continue;
            }
            match Self::create(window) {
                Ok(context) => return Ok(context),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    fn create(window: &Window) -> Result<Self, ContextError> {
        #[cfg(target_os = "android")]
        let required = [
            khr::surface::NAME.as_ptr(),
            khr::android_surface::NAME.as_ptr(),
        ];
        #[cfg(target_os = "ios")]
        let required = [
            khr::surface::NAME.as_ptr(),
            pyronyx::ext::metal_surface::NAME.as_ptr(),
        ];
        #[cfg(not(mobile))]
        let required = get_required_extensions(window.display_handle()?.as_raw())?;
        #[allow(unused_mut)]
        let mut extensions = required.to_vec();

        // The loader only lists MoltenVK, a portability implementation, when
        // asked; iOS links MoltenVK directly, with no loader.
        #[cfg(target_os = "macos")]
        extensions.push(khr::portability_enumeration::NAME.as_ptr());

        #[cfg(debug_assertions)]
        let validation_available = check_validation_layer_support();

        #[cfg(debug_assertions)]
        if validation_available {
            use pyronyx::ext;

            extensions.push(ext::debug_utils::NAME.as_ptr());
        }

        #[cfg(debug_assertions)]
        let layers: &[&CStr] = if validation_available {
            VALIDATION_LAYERS
        } else {
            tracing::warn!(
                "Vulkan validation layers not available - install the Vulkan SDK for debug diagnostics"
            );
            &[]
        };

        #[cfg(not(debug_assertions))]
        let layers: &[&CStr] = &[];

        let layer_names: Vec<*const c_char> = layers.iter().map(|layer| layer.as_ptr()).collect();

        let app_info = vk::ApplicationInfo {
            application_name: VK_APP_NAME.as_ptr(),
            application_version: VK_APP_VERSION,
            engine_name: VK_ENGINE_NAME.as_ptr(),
            engine_version: VK_ENGINE_VERSION,
            api_version: VK_API_VERSION,
            ..Default::default()
        };

        let instance_info = vk::InstanceCreateInfo {
            application_info: &app_info,
            enabled_extension_count: extensions.len() as u32,
            enabled_extension_names: extensions.as_ptr(),

            #[cfg(target_os = "macos")]
            flags: vk::InstanceCreateFlags::EnumeratePortabilityKHR,

            enabled_layer_count: layer_names.len() as u32,
            enabled_layer_names: layer_names.as_ptr(),
            ..Default::default()
        };

        #[cfg(debug_assertions)]
        let mut debug_create_info = populate_debug_messenger_create_info();

        #[cfg(debug_assertions)]
        let instance_info = instance_info.next(&mut debug_create_info);

        let instance = unsafe { vk::Instance::create(&instance_info, None) }.map_err(|error| {
            ContextError::NoDriver {
                step: "Creating the Vulkan instance",
                error,
            }
        })?;

        #[cfg(debug_assertions)]
        let debug_messenger = if validation_available {
            instance.create_debug_utils_messenger(&populate_debug_messenger_create_info(), None)?
        } else {
            vk::DebugUtilsMessengerEXT::null()
        };

        let surface = window_surface(&instance, window).map_err(|error| match error {
            ContextError::Vulkan(error) => ContextError::Step {
                step: "Creating the window's Vulkan surface",
                error,
            },
            other => other,
        })?;

        let (physical_device, graphics_family, present_family) =
            pick_physical_device(&instance, surface)?;

        let vendor_id = physical_device.get_properties().vendor_id;
        let (gpu_name, api_version) = {
            let props = physical_device.get_properties();
            let name = device_name(&props);
            let v = props.api_version;
            let ver = format!(
                "Vulkan {}.{}.{}",
                vk::api_version_major(v),
                vk::api_version_minor(v),
                vk::api_version_patch(v)
            );
            (name, ver)
        };
        tracing::info!("GPU: {gpu_name} ({api_version})");

        let queue_priority = 1.0f32;

        let queue_create_infos: &[_] = if graphics_family == present_family {
            &[vk::DeviceQueueCreateInfo {
                queue_family_index: graphics_family,
                queue_priorities: &queue_priority,
                queue_count: 1,
                ..Default::default()
            }]
        } else {
            &[
                vk::DeviceQueueCreateInfo {
                    queue_family_index: graphics_family,
                    queue_priorities: &queue_priority,
                    queue_count: 1,
                    ..Default::default()
                },
                vk::DeviceQueueCreateInfo {
                    queue_family_index: present_family,
                    queue_priorities: &queue_priority,
                    queue_count: 1,
                    ..Default::default()
                },
            ]
        };

        let indirect_draw = IndirectDrawFeatures {
            count: supports_draw_indirect_count(&physical_device),
            multi_draw: physical_device.get_features().multi_draw_indirect == vk::TRUE,
            fragment_stores: physical_device.get_features().fragment_stores_and_atomics == vk::TRUE,
            vertex_stores: physical_device
                .get_features()
                .vertex_pipeline_stores_and_atomics
                == vk::TRUE,
        };
        tracing::info!("Indirect draws: {indirect_draw:?}");
        // Eternal: anisotropic filtering, for Video Settings.
        let anisotropy = physical_device.get_features().sampler_anisotropy == vk::TRUE;
        let max_anisotropy = if anisotropy {
            physical_device
                .get_properties()
                .limits
                .max_sampler_anisotropy
        } else {
            0.0
        };
        super::MAX_ANISOTROPY.store(
            max_anisotropy.to_bits(),
            std::sync::atomic::Ordering::Relaxed,
        );
        // Eternal: depth blits, for the flipped depth copy under a shader pack.
        let depth_blit = {
            let features = physical_device
                .get_format_properties(vk::Format::D32Sfloat)
                .optimal_tiling_features;
            features.contains(vk::FormatFeatureFlags::BlitSrc)
                && features.contains(vk::FormatFeatureFlags::BlitDst)
        };
        super::DEPTH_BLIT.store(depth_blit, std::sync::atomic::Ordering::Relaxed);
        let renderable = super::OPTIONAL_COLOR_FORMATS
            .iter()
            .enumerate()
            .filter(|(_, format)| {
                physical_device
                    .get_format_properties(super::texture_format(**format))
                    .optimal_tiling_features
                    .contains(
                        vk::FormatFeatureFlags::ColorAttachment
                            | vk::FormatFeatureFlags::ColorAttachmentBlend
                            | vk::FormatFeatureFlags::SampledImage
                            | vk::FormatFeatureFlags::SampledImageFilterLinear,
                    )
            })
            .fold(0u32, |mask, (bit, _)| mask | 1 << bit);
        super::set_renderable(renderable);
        let enabled_features = vk::PhysicalDeviceFeatures {
            sampler_anisotropy: anisotropy.into(),
            multi_draw_indirect: indirect_draw.multi_draw.into(),
            draw_indirect_first_instance: vk::TRUE,
            depth_clamp: physical_device.get_features().depth_clamp,
            fragment_stores_and_atomics: indirect_draw.fragment_stores.into(),
            // Eternal: a shader pack's shadow vertex shader writes its
            // voxel image (Solas, Rethinking Voxels).
            vertex_pipeline_stores_and_atomics: indirect_draw.vertex_stores.into(),
            ..Default::default()
        };
        let mut vk12_features = vk::PhysicalDeviceVulkan12Features {
            draw_indirect_count: indirect_draw.count.into(),
            ..Default::default()
        };

        let present_wait = supports_present_wait(&physical_device);
        tracing::info!("VK_KHR_present_wait: {present_wait}");

        let optional_extensions = if present_wait {
            PRESENT_WAIT_EXTENSIONS
        } else {
            &[]
        };
        // Its struct chains on `vkGetPhysicalDeviceMemoryProperties2`, core in
        // 1.1.
        let memory_budget = physical_device.get_properties().api_version >= vk::API_VERSION_1_1
            && supports_extensions(&physical_device, &[pyronyx::ext::memory_budget::NAME]);
        tracing::info!("VK_EXT_memory_budget: {memory_budget}");
        // Eternal: the GPU's profile picks the vendor paths.
        let gpu_profile = {
            let available = physical_device
                .enumerate_device_extension_properties(None)
                .unwrap_or_default();
            let names: Vec<&CStr> = available
                .iter()
                .map(|ext| unsafe { CStr::from_ptr(ext.extension_name.as_ptr()) })
                .collect();
            super::gpu_profile::GpuProfile::detect(&physical_device, &names, present_wait)
        };
        tracing::info!("GPU profile: {}", gpu_profile.summary());
        let low_latency_reflex =
            gpu_profile.low_latency == super::gpu_profile::LowLatencyMode::Reflex;
        let low_latency_anti_lag =
            gpu_profile.low_latency == super::gpu_profile::LowLatencyMode::AntiLag;
        let device_extension_names: Vec<*const c_char> = DEVICE_EXTENSIONS
            .iter()
            .chain(optional_extensions)
            .chain(memory_budget.then_some(&pyronyx::ext::memory_budget::NAME))
            .chain(super::gpu_profile::extensions(&gpu_profile))
            .map(|ext| ext.as_ptr())
            .collect();

        let mut present_id_features = vk::PhysicalDevicePresentIdFeaturesKHR {
            present_id: vk::TRUE,
            ..Default::default()
        };
        let mut present_wait_features = vk::PhysicalDevicePresentWaitFeaturesKHR {
            present_wait: vk::TRUE,
            ..Default::default()
        };

        let mut device_info = vk::DeviceCreateInfo {
            queue_create_info_count: queue_create_infos.len() as u32,
            queue_create_infos: queue_create_infos.as_ptr(),
            enabled_extension_count: device_extension_names.len() as u32,
            enabled_extension_names: device_extension_names.as_ptr(),
            enabled_features: &enabled_features,
            ..Default::default()
        };
        // Only a 1.2 device takes the struct, so it's chained only with the
        // count.
        // Eternal: Reflex's sleep waits on a timeline semaphore.
        if low_latency_reflex {
            vk12_features.timeline_semaphore = vk::TRUE;
        }
        if indirect_draw.count || low_latency_reflex {
            device_info = device_info.next(&mut vk12_features);
        }
        let mut anti_lag_features = vk::PhysicalDeviceAntiLagFeaturesAMD {
            anti_lag: vk::TRUE,
            ..Default::default()
        };
        if low_latency_anti_lag {
            device_info = device_info.next(&mut anti_lag_features);
        }
        if present_wait {
            device_info = device_info
                .next(&mut present_id_features)
                .next(&mut present_wait_features);
        }

        let device = unsafe { physical_device.create_device(&device_info, None, &instance) }
            .map_err(|error| ContextError::Step {
                step: "Creating the Vulkan device",
                error,
            })?;

        let graphics_queue = unsafe { device.get_device_queue(graphics_family, 0) };
        let present_queue = unsafe { device.get_device_queue(present_family, 0) };

        let mut allocator = Allocator::new(&AllocatorCreateDesc {
            instance: instance.clone(),
            device: device.clone(),
            physical_device,
            debug_settings: Default::default(),
            buffer_device_address: false,
            // Eternal: blocks start small and double as more are needed
            // (up to the old fixed 256 MB device / 64 MB host), so a session
            // doesn't hold mostly empty 256 MB blocks (~150 MB at render
            // distance 8).
            allocation_sizes: {
                const MB: u64 = 1024 * 1024;
                pomme_gpu_allocator::AllocationSizes::new(32 * MB, 16 * MB)
                    .with_max_device_memblock_size(256 * MB)
                    .with_max_host_memblock_size(64 * MB)
            },
        })?;
        // Eternal: on a small BAR window, staging-sized uploads live in
        // system memory.
        if gpu_profile.small_bar {
            allocator.set_large_host_outside_bar(Some(super::gpu_profile::LARGE_UPLOAD));
        }

        let pool_info = vk::CommandPoolCreateInfo {
            flags: vk::CommandPoolCreateFlags::ResetCommandBuffer,
            queue_family_index: graphics_family,
            ..Default::default()
        };
        let command_pool = device
            .create_command_pool(&pool_info, None)
            .map_err(|error| ContextError::Step {
                step: "Creating the command pool",
                error,
            })?;

        Ok(Self {
            instance,
            surface,
            physical_device,
            device: super::Device::new(
                device,
                &physical_device,
                allocator,
                graphics_queue,
                command_pool,
                memory_budget,
            ),
            graphics_family,
            present_queue,
            present_family,
            present_wait,
            indirect_draw,
            #[cfg(debug_assertions)]
            debug_messenger,
            gpu_name,
            gpu_vendor_line: format!(
                "{} · {}",
                crate::vendor_name(vendor_id),
                gpu_profile.short()
            ),
            gpu_profile,
            api_version,
        })
    }

    /// Destroys the surface while Android has taken the native window away.
    pub fn destroy_surface(&mut self) {
        self.instance.destroy_surface(self.surface, None);
        self.surface = vk::SurfaceKHR::null();
    }

    /// A surface for the native window Android hands back on resume.
    pub fn recreate_surface(&mut self, window: &Window) -> Result<(), ContextError> {
        self.surface = window_surface(&self.instance, window)?;
        Ok(())
    }

    pub(super) fn queues(&self) -> super::Queues {
        super::Queues {
            graphics: self.device.queue,
            present: self.present_queue,
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy();

            #[cfg(debug_assertions)]
            if self.debug_messenger != vk::DebugUtilsMessengerEXT::null() {
                self.instance
                    .destroy_debug_utils_messenger(self.debug_messenger, None);
            }

            self.instance.destroy_surface(self.surface, None);
            self.instance.destroy(None);
        }
    }
}

/// Eternal: Mesa's lavapipe (Vulkan on the CPU) and Dozen (Vulkan over
/// Direct3D 12) shipped beside the game's binary (release zips unpack flat), in
/// the order to try, for where the system has no working Vulkan driver:
/// Windows Sandbox, Remote Desktop, virtual machines with only a Direct3D
/// adapter. The driver libraries themselves, loaded with no Vulkan loader
/// ([`pyronyx::load_icd`]). `ETERNAL_VULKAN_FALLBACK` names another folder.
fn fallback_drivers() -> Vec<std::path::PathBuf> {
    let folder = match std::env::var_os("ETERNAL_VULKAN_FALLBACK") {
        Some(folder) => std::path::PathBuf::from(folder),
        None => match std::env::current_exe() {
            Ok(exe) => exe.parent().map(ToOwned::to_owned).unwrap_or_default(),
            Err(_) => return Vec::new(),
        },
    };
    // Lavapipe first: in a Windows VM with no GPU driver, Dozen got as far
    // as the device on the software Direct3D 12 adapter, then couldn't build
    // the chunk culling shader; lavapipe ran the game.
    #[cfg(windows)]
    let names = ["vulkan_lvp.dll", "vulkan_dzn.dll"];
    #[cfg(not(windows))]
    let names = ["libvulkan_lvp.so", "libvulkan_dzn.so"];
    names
        .iter()
        .map(|name| folder.join(name))
        .filter(|path| path.is_file())
        .collect()
}

/// Eternal: the argument the game runs itself with to check one driver
/// ([`probe_driver`]); `main` looks for it before anything else.
pub const PROBE_ARG: &str = "--probe-vulkan-driver";

/// Eternal: runs this executable with [`PROBE_ARG`] and only `driver`, and
/// waits up to 30 seconds for it to exit cleanly.
fn probe_in_child(driver: &std::path::Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = std::process::Command::new(exe)
        .arg(PROBE_ARG)
        .arg(driver)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("couldn't start the check: {e}"))?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("it exited with {status}")),
            Ok(None) if start.elapsed() > std::time::Duration::from_secs(30) => {
                let _ = child.kill();
                return Err("it hung".into());
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Eternal: the check [`probe_in_child`] runs: what the renderer does up to
/// its device, without a window (the instance with the surface extensions,
/// a GPU with Vulkan 1.2 and a graphics queue, a device with a swapchain).
/// Returns the process's exit code: 0 when the driver gets that far.
pub fn probe_driver() -> i32 {
    // No crash dialog in the child: its parent reads the exit code.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::SetErrorMode(
            windows_sys::Win32::System::Diagnostics::Debug::SEM_FAILCRITICALERRORS
                | windows_sys::Win32::System::Diagnostics::Debug::SEM_NOGPFAULTERRORBOX,
        );
    }
    let driver = std::env::args_os().nth(2).map(std::path::PathBuf::from);
    match probe(driver.as_deref()) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("{why}");
            1
        }
    }
}

fn probe(driver: Option<&std::path::Path>) -> Result<(), String> {
    #[cfg(vulkan_loaded)]
    match driver {
        // SAFETY: one of the game's bundled drivers.
        Some(driver) => unsafe { pyronyx::load_icd(driver) },
        None => pyronyx::load(),
    }
    .map_err(|e| e.to_string())?;
    #[cfg(not(vulkan_loaded))]
    let _ = driver;
    #[allow(unused_mut)]
    let mut extensions = vec![khr::surface::NAME.as_ptr()];
    #[cfg(windows)]
    extensions.push(khr::win32_surface::NAME.as_ptr());
    let app_info = vk::ApplicationInfo {
        application_name: VK_APP_NAME.as_ptr(),
        application_version: VK_APP_VERSION,
        engine_name: VK_ENGINE_NAME.as_ptr(),
        engine_version: VK_ENGINE_VERSION,
        api_version: VK_API_VERSION,
        ..Default::default()
    };
    let instance_info = vk::InstanceCreateInfo {
        application_info: &app_info,
        enabled_extension_count: extensions.len() as u32,
        enabled_extension_names: extensions.as_ptr(),
        ..Default::default()
    };
    let instance = unsafe { vk::Instance::create(&instance_info, None) }
        .map_err(|e| format!("instance: {e}"))?;
    let result = (|| {
        let devices = unsafe { instance.enumerate_physical_devices() }
            .map_err(|e| format!("devices: {e}"))?;
        let (device, family) = devices
            .into_iter()
            .find_map(|pd| {
                if pd.get_properties().api_version < VK_API_VERSION
                    || !supports_extensions(&pd, DEVICE_EXTENSIONS)
                {
                    return None;
                }
                let family = pd
                    .get_queue_family_properties()
                    .iter()
                    .position(|f| f.queue_flags.contains(vk::QueueFlags::Graphics))?;
                Some((pd, family as u32))
            })
            .ok_or("no GPU with Vulkan 1.2 and a swapchain")?;
        let priority = 1.0f32;
        let queue = vk::DeviceQueueCreateInfo {
            queue_family_index: family,
            queue_priorities: &priority,
            queue_count: 1,
            ..Default::default()
        };
        let names: Vec<*const c_char> = DEVICE_EXTENSIONS.iter().map(|e| e.as_ptr()).collect();
        let info = vk::DeviceCreateInfo {
            queue_create_info_count: 1,
            queue_create_infos: &queue,
            enabled_extension_count: names.len() as u32,
            enabled_extension_names: names.as_ptr(),
            ..Default::default()
        };
        let device = unsafe { device.create_device(&info, None, &instance) }
            .map_err(|e| format!("device: {e}"))?;
        device.destroy(None);
        Ok(())
    })();
    instance.destroy(None);
    result
}

fn pick_physical_device(
    instance: &vk::Instance,
    surface: vk::SurfaceKHR,
) -> Result<(vk::PhysicalDevice, u32, u32), ContextError> {
    let devices = unsafe { instance.enumerate_physical_devices() }.map_err(|error| {
        ContextError::NoDriver {
            step: "Listing the graphics cards",
            error,
        }
    })?;

    let mut candidates: Vec<_> = devices
        .into_iter()
        .filter_map(|pd| {
            let (gf, pf) = find_queue_families(&pd, surface)?;
            let props = pd.get_properties();
            // The chunk pass indexes each section's meta by `firstInstance`.
            let missing = if props.api_version < VK_API_VERSION {
                Some("Vulkan 1.2")
            } else if !supports_extensions(&pd, DEVICE_EXTENSIONS) {
                Some("a required extension")
            } else if pd.get_features().draw_indirect_first_instance != vk::TRUE {
                Some("drawIndirectFirstInstance")
            } else {
                None
            };
            if let Some(missing) = missing {
                tracing::info!("Skipping {}: no {missing}", device_name(&props));
                return None;
            }
            let score = match props.device_type {
                vk::PhysicalDeviceType::DiscreteGpu => 100,
                vk::PhysicalDeviceType::IntegratedGpu => 50,
                // Eternal: a software driver (lavapipe) only when nothing
                // else draws.
                vk::PhysicalDeviceType::Cpu => 1,
                _ => 10,
            };
            Some((pd, gf, pf, score))
        })
        .collect();

    candidates.sort_by_key(|c| std::cmp::Reverse(c.3));

    candidates
        .into_iter()
        .next()
        .map(|(pd, gf, pf, _)| (pd, gf, pf))
        .ok_or(ContextError::NoSuitableGpu)
}

fn device_name(props: &vk::PhysicalDeviceProperties) -> String {
    unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

fn supports_extensions(device: &vk::PhysicalDevice, names: &[&CStr]) -> bool {
    let available = device
        .enumerate_device_extension_properties(None)
        .unwrap_or_default();
    names.iter().all(|&required| {
        available
            .iter()
            .any(|ext| unsafe { CStr::from_ptr(ext.extension_name.as_ptr()) == required })
    })
}

fn window_surface(
    instance: &vk::Instance,
    window: &Window,
) -> Result<vk::SurfaceKHR, ContextError> {
    let window_handle = window.window_handle()?.as_raw();
    // TODO: pyronyx 0.5.0's Android arm of `create_surface` doesn't compile
    // (it passes the `c_void` window where `ANativeWindow` is expected), so
    // Android builds its surface here, without pyronyx's `rwh_06` feature.
    #[cfg(target_os = "android")]
    {
        use pyronyx::khr::android_surface::AndroidSurfaceInstance;
        let raw_window_handle::RawWindowHandle::AndroidNdk(handle) = window_handle else {
            return Err(raw_window_handle::HandleError::NotSupported.into());
        };
        let create_info = vk::AndroidSurfaceCreateInfoKHR {
            window: handle.a_native_window.as_ptr().cast(),
            ..Default::default()
        };
        Ok(instance.create_android_surface(&create_info, None)?)
    }
    // pyronyx 0.5.0's `create_surface` has no UiKit arm; this is its AppKit
    // one, on the view's Metal layer.
    #[cfg(target_os = "ios")]
    {
        use pyronyx::ext::metal_surface::MetalSurfaceInstance;
        let raw_window_handle::RawWindowHandle::UiKit(handle) = window_handle else {
            return Err(raw_window_handle::HandleError::NotSupported.into());
        };
        // SAFETY: winit's view is a live `UIView` while the window exists,
        // and `into_raw` hands the layer's ownership to the surface.
        let layer = unsafe { raw_window_metal::Layer::from_ui_view(handle.ui_view) };
        let create_info = vk::MetalSurfaceCreateInfoEXT {
            layer: layer.into_raw().as_ptr().cast(),
            ..Default::default()
        };
        Ok(instance.create_metal_surface(&create_info, None)?)
    }
    #[cfg(not(mobile))]
    Ok(create_surface(
        instance,
        window.display_handle()?.as_raw(),
        window_handle,
    )?)
}

fn supports_draw_indirect_count(device: &vk::PhysicalDevice) -> bool {
    if device.get_properties().api_version < vk::API_VERSION_1_2 {
        return false;
    }
    let mut vk12 = vk::PhysicalDeviceVulkan12Features::default();
    let mut features = vk::PhysicalDeviceFeatures2::default().next(&mut vk12);
    device.get_features2(&mut features);
    vk12.draw_indirect_count == vk::TRUE
}

fn supports_present_wait(device: &vk::PhysicalDevice) -> bool {
    if !supports_extensions(device, PRESENT_WAIT_EXTENSIONS) {
        return false;
    }
    if device.fns().v1_1.get_physical_device_features2.is_none() {
        return false;
    }

    let mut present_id = vk::PhysicalDevicePresentIdFeaturesKHR::default();
    let mut present_wait = vk::PhysicalDevicePresentWaitFeaturesKHR::default();
    let mut features = vk::PhysicalDeviceFeatures2::default()
        .next(&mut present_id)
        .next(&mut present_wait);
    device.get_features2(&mut features);

    present_id.present_id == vk::TRUE && present_wait.present_wait == vk::TRUE
}

fn find_queue_families(device: &vk::PhysicalDevice, surface: vk::SurfaceKHR) -> Option<(u32, u32)> {
    let families = device.get_queue_family_properties();

    let mut graphics = None;
    let mut present = None;

    for (i, family) in families.iter().enumerate() {
        let i = i as u32;

        if family.queue_flags.contains(vk::QueueFlags::Graphics) {
            graphics = Some(i);
        }

        if device.get_surface_support(i, surface).unwrap_or(false) {
            present = Some(i);
        }

        if graphics.is_some() && present.is_some() {
            break;
        }
    }

    match (graphics, present) {
        (Some(g), Some(p)) => Some((g, p)),
        _ => None,
    }
}

#[cfg(debug_assertions)]
fn check_validation_layer_support() -> bool {
    let available = vk::enumerate_instance_layer_properties().unwrap_or_default();
    VALIDATION_LAYERS.iter().all(|&layer| {
        available.iter().any(|props| {
            let name = unsafe { CStr::from_ptr(props.layer_name.as_ptr()) };
            name == layer
        })
    })
}

#[cfg(debug_assertions)]
fn populate_debug_messenger_create_info() -> vk::DebugUtilsMessengerCreateInfoEXT<'static> {
    vk::DebugUtilsMessengerCreateInfoEXT {
        message_severity: vk::DebugUtilsMessageSeverityFlagsEXT::Error
            | vk::DebugUtilsMessageSeverityFlagsEXT::Warning,
        message_type: vk::DebugUtilsMessageTypeFlagsEXT::General
            | vk::DebugUtilsMessageTypeFlagsEXT::Validation
            | vk::DebugUtilsMessageTypeFlagsEXT::Performance,
        pfn_user_callback: Some(vulkan_debug_callback),
        ..Default::default()
    }
}

#[cfg(debug_assertions)]
extern "system" fn vulkan_debug_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _ty: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT,
    _user_data: *mut std::ffi::c_void,
) -> u32 {
    let msg = unsafe { CStr::from_ptr((*data).message) }.to_string_lossy();
    match severity {
        vk::DebugUtilsMessageSeverityFlagsEXT::Error => tracing::error!("[Vulkan] {msg}"),
        vk::DebugUtilsMessageSeverityFlagsEXT::Warning => tracing::warn!("[Vulkan] {msg}"),
        _ => tracing::debug!("[Vulkan] {msg}"),
    }
    0
}
