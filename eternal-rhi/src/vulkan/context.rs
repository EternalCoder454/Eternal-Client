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

    /// Eternal: the system's driver failed its check in a child process
    /// ([`start_system_check`]), so this process never loaded it.
    #[error(
        "the system's Vulkan driver failed its check ({0}). Windows Sandbox, \
         Remote Desktop sessions and most virtual machines don't provide a \
         working one"
    )]
    SystemDriver(String),

    /// Eternal: the system's driver failed, then so did each bundled one.
    #[error("{first}; then the bundled drivers: {tried}")]
    Bundled {
        first: Box<ContextError>,
        tried: String,
    },

    /// Eternal: this run draws on the CPU ([`super::cpu_fallback`]).
    #[error("drawing on the CPU ({}=cpu)", super::cpu_fallback::CPU_DRIVER_ENV)]
    CpuOnly,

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
/// Eternal: the oldest device taken. Everything 1.2 adds is optional here
/// (indirect count, timeline semaphores, pack SPIR-V 1.5), so 1.1 drivers
/// (pre-2020 Intel laptop drivers, NVIDIA before 450, old Mesa) draw on the
/// GPU instead of falling to the CPU driver.
const VK_MIN_DEVICE_VERSION: u32 = vk::API_VERSION_1_1;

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
    /// Eternal: whether the device has Vulkan 1.2 (packs compile for 1.1
    /// otherwise).
    pub vulkan_1_2: bool,
    /// Eternal: the vendor paths this GPU takes ([`super::gpu_profile`]).
    pub gpu_profile: super::gpu_profile::GpuProfile,
    /// Eternal: F3's vendor row: the vendor and the profile's paths.
    pub gpu_vendor_line: String,
}

impl Context {
    pub fn new(window: &Window) -> Result<Self, ContextError> {
        // Eternal: on Windows the system's driver is checked in a child
        // first, and one that fails is never loaded here: in Windows Sandbox
        // NVIDIA's driver failed instance creation with an error, stayed
        // loaded, and crashed the game moments later inside `nvoglv64.dll`
        // while lavapipe ran (2026-12-17).
        let cpu_only = super::cpu_fallback::forced();
        let checked = if cpu_only {
            Err(None)
        } else {
            system_check_result().map_err(Some)
        };
        let error = match checked {
            Err(None) => ContextError::CpuOnly,
            Err(Some(why)) => ContextError::SystemDriver(why),
            Ok(()) => 'system: {
                // Eternal: no Vulkan loader at all (a minimal Linux install
                // without `libvulkan1`) leaves the drivers below, which
                // load with no loader, instead of ending here.
                #[cfg(vulkan_loaded)]
                if let Err(error) = pyronyx::load() {
                    break 'system ContextError::from(error);
                }
                super::cpu_fallback::starting_on_gpu(true);
                // Eternal: any failure of the system's driver falls back, not
                // only a missing one: in Windows Sandbox with a virtual GPU,
                // NVIDIA's driver makes an instance and then fails at the
                // device. A laptop's other graphics card is tried first: an
                // old NVIDIA or AMD driver beside a working Intel one fell
                // straight to drawing on the CPU.
                let mut first = None;
                loop {
                    match Self::create(window) {
                        Err(error @ ContextError::HandleError(_)) => return Err(error),
                        Err(error) => {
                            let picked = PICKED.lock().unwrap_or_else(|e| e.into_inner()).take();
                            let next = picked.filter(|_| {
                                first.is_none() || !matches!(error, ContextError::NoSuitableGpu)
                            });
                            match next {
                                Some(gpu)
                                    if SKIPPED.lock().unwrap_or_else(|e| e.into_inner()).len()
                                        < 3 =>
                                {
                                    tracing::warn!(
                                        "{gpu} failed ({error}); trying another graphics card"
                                    );
                                    SKIPPED.lock().unwrap_or_else(|e| e.into_inner()).push(gpu);
                                    first.get_or_insert(error);
                                }
                                _ => break 'system first.unwrap_or(error),
                            }
                        }
                        ok => return ok,
                    }
                }
            }
        };
        // Each bundled driver alone, in [`fallback_drivers`]' order: one
        // that can't run the renderer here gives way to the next.
        let first = error;
        // What happened to each bundled driver, for the error if none runs.
        let mut tried = Vec::new();
        for driver in fallback_drivers() {
            let cpu = is_cpu_driver(&driver);
            if cpu_only && !cpu {
                continue;
            }
            let name = driver.file_name().map_or_else(
                || driver.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            tracing::warn!("{first}; trying the fallback driver {}", driver.display());
            // A GPU driver that stopped the game last time is skipped. Never
            // lavapipe: it is the last resort, and the crash may have been
            // another driver's (NVIDIA's, loaded alongside it before 0.1.6).
            if !cpu && untested(&driver).exists() {
                tracing::warn!(
                    "Skipping the bundled {}: the game stopped with it last time \
                     before the renderer was ready",
                    driver.display()
                );
                tried.push(format!("{name} skipped (stopped the game last time)"));
                continue;
            }
            // A driver can crash the process rather than fail (Dozen does
            // in Windows Sandbox), and a crash can't be caught: the game
            // first runs itself with only this driver to see it survive.
            if let Err(why) = probe_in_child(&driver) {
                tracing::warn!("The bundled {} failed its check: {why}", driver.display());
                tried.push(format!("{name} failed its check ({why})"));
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
                tried.push(format!("{name} didn't load ({error})"));
                continue;
            }
            // Until the renderer is built (`fallback_driver_works`): a
            // driver can pass the check and still crash on a shader.
            if !cpu {
                let _ = std::fs::write(untested(&driver), "");
            }
            *IN_USE.lock().unwrap_or_else(|e| e.into_inner()) = Some(driver.clone());
            // A GPU driver that stops the game now restarts it on the CPU.
            super::cpu_fallback::starting_on_gpu(!cpu);
            match Self::create(window) {
                Ok(context) => return Ok(context),
                Err(error) => {
                    let _ = std::fs::remove_file(untested(&driver));
                    tracing::warn!("The bundled {} failed: {error}", driver.display());
                    tried.push(format!("{name} failed ({error})"));
                }
            }
        }
        if tried.is_empty() {
            return Err(first);
        }
        Err(ContextError::Bundled {
            first: Box::new(first),
            tried: tried.join("; "),
        })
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

        // Eternal: `ETERNAL_VK_MINIMAL=1` acts as a GPU with none of the
        // optional features, so their fallbacks are tested on any machine.
        let full = std::env::var_os("ETERNAL_VK_MINIMAL").is_none_or(|v| v != "1");
        if !full {
            tracing::warn!("ETERNAL_VK_MINIMAL: every optional Vulkan feature treated as missing");
        }
        let indirect_draw = IndirectDrawFeatures {
            count: full && supports_draw_indirect_count(&physical_device),
            multi_draw: full && physical_device.get_features().multi_draw_indirect == vk::TRUE,
            fragment_stores: full
                && physical_device.get_features().fragment_stores_and_atomics == vk::TRUE,
            vertex_stores: full
                && physical_device
                    .get_features()
                    .vertex_pipeline_stores_and_atomics
                    == vk::TRUE,
        };
        tracing::info!("Indirect draws: {indirect_draw:?}");
        // Eternal: anisotropic filtering, for Video Settings.
        let anisotropy = full && physical_device.get_features().sampler_anisotropy == vk::TRUE;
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
            full && features.contains(vk::FormatFeatureFlags::BlitSrc)
                && features.contains(vk::FormatFeatureFlags::BlitDst)
        };
        super::DEPTH_BLIT.store(depth_blit, std::sync::atomic::Ordering::Relaxed);
        let renderable = super::OPTIONAL_COLOR_FORMATS
            .iter()
            .enumerate()
            .filter(|(_, format)| {
                full && physical_device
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
        // Eternal: features a shader pack's SPIR-V may declare (`double`,
        // 64-bit ints, extended storage formats, per-target blending), on
        // where the device has them: using one not enabled is invalid even
        // where it happens to work. A device without one still fails that
        // pack's program, which is skipped as any failed program is.
        let available = physical_device.get_features();
        let enabled_features = vk::PhysicalDeviceFeatures {
            independent_blend: available.independent_blend,
            image_cube_array: available.image_cube_array,
            shader_float64: available.shader_float64,
            shader_int64: available.shader_int64,
            shader_int16: available.shader_int16,
            shader_clip_distance: available.shader_clip_distance,
            shader_image_gather_extended: available.shader_image_gather_extended,
            shader_storage_image_extended_formats: available.shader_storage_image_extended_formats,
            shader_storage_image_read_without_format: available
                .shader_storage_image_read_without_format,
            shader_storage_image_write_without_format: available
                .shader_storage_image_write_without_format,
            sampler_anisotropy: anisotropy.into(),
            multi_draw_indirect: indirect_draw.multi_draw.into(),
            draw_indirect_first_instance: vk::TRUE,
            depth_clamp: (full && physical_device.get_features().depth_clamp == vk::TRUE).into(),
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

        let present_wait = full && supports_present_wait(&physical_device);
        tracing::info!("VK_KHR_present_wait: {present_wait}");

        let optional_extensions = if present_wait {
            PRESENT_WAIT_EXTENSIONS
        } else {
            &[]
        };
        // Its struct chains on `vkGetPhysicalDeviceMemoryProperties2`, core in
        // 1.1.
        let memory_budget = full
            && physical_device.get_properties().api_version >= vk::API_VERSION_1_1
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
            // Eternal: blocks of at most 32 MB, so a session doesn't hold
            // mostly empty big ones. Doubling to 256 MB made the fourth block
            // (32 + 64 + 128 + 256 = 480 MB held) mostly empty past ~230 MB
            // of use; even at 64 MB a busy lobby's second block held 27 MB
            // of 64. At 32 MB the slack is under 32 MB a memory type;
            // anything bigger gets memory of its own, which goes back to the
            // driver when it is freed.
            allocation_sizes: {
                const MB: u64 = 1024 * 1024;
                pomme_gpu_allocator::AllocationSizes::new(32 * MB, 16 * MB)
                    .with_max_device_memblock_size(32 * MB)
                    .with_max_host_memblock_size(32 * MB)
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
            // `ETERNAL_TEST_VULKAN_1_1` (tests): as on a 1.1 device.
            vulkan_1_2: physical_device.get_properties().api_version >= vk::API_VERSION_1_2
                && std::env::var_os("ETERNAL_TEST_VULKAN_1_1").is_none(),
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
    // Dozen first: on a real GPU it draws far faster than lavapipe, which
    // draws on the CPU. Its check turns down Windows' software Direct3D 12
    // adapter, which couldn't build the chunk culling shader (Windows VM,
    // 2026-12-17); lavapipe runs there.
    #[cfg(windows)]
    let names = ["vulkan_dzn.dll", "vulkan_lvp.dll"];
    #[cfg(not(windows))]
    let names = ["libvulkan_dzn.so", "libvulkan_lvp.so"];
    let mut drivers: Vec<std::path::PathBuf> = names
        .iter()
        .map(|name| folder.join(name))
        .filter(|path| path.is_file())
        .collect();
    // Eternal: Linux releases ship no Mesa; most systems have lavapipe
    // installed with their Mesa, found through its loader manifest.
    #[cfg(target_os = "linux")]
    if !drivers.iter().any(|d| is_cpu_driver(d)) {
        drivers.extend(system_lavapipe());
    }
    drivers
}

/// Eternal: the system's lavapipe, from its Vulkan loader manifest in the
/// loader's search folders. The library's place differs by distribution
/// (Fedora's `dri-freeworld`, Debian's multiarch folder).
#[cfg(target_os = "linux")]
fn system_lavapipe() -> Option<std::path::PathBuf> {
    use std::path::{Path, PathBuf};
    let env_dirs = |var: &str, default: &str| -> Vec<PathBuf> {
        std::env::var(var)
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| default.to_owned())
            .split(':')
            .map(PathBuf::from)
            .collect()
    };
    let mut roots = env_dirs("XDG_CONFIG_DIRS", "/etc/xdg");
    roots.push("/etc".into());
    roots.extend(env_dirs("XDG_DATA_DIRS", "/usr/local/share:/usr/share"));
    let arch = std::env::consts::ARCH;
    roots.into_iter().find_map(|root| {
        let dir = root.join("vulkan/icd.d");
        let mut manifests: Vec<PathBuf> = std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                name.starts_with("lvp_icd") && name.ends_with(".json")
            })
            .collect();
        // This machine's architecture first (`lvp_icd.x86_64.json`, not
        // the i686 one beside it).
        manifests.sort_by_key(|path| !path.to_string_lossy().contains(arch));
        manifests.into_iter().find_map(|manifest| {
            let text = std::fs::read_to_string(&manifest).ok()?;
            let json: serde_json::Value = serde_json::from_str(&text).ok()?;
            let library = Path::new(json.get("ICD")?.get("library_path")?.as_str()?);
            let library = if library.is_absolute() {
                library.to_owned()
            } else if library.components().count() > 1 {
                manifest.parent()?.join(library)
            } else {
                // A bare name, for the dynamic linker's own folders.
                [
                    "/usr/lib64",
                    "/usr/lib",
                    &format!("/usr/lib/{arch}-linux-gnu"),
                ]
                .iter()
                .map(|dir| Path::new(dir).join(library))
                .find(|path| path.is_file())?
            };
            library.is_file().then_some(library)
        })
    })
}

/// Eternal: the bundled driver this run uses, until the renderer is built.
static IN_USE: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

/// Eternal: the marker of a bundled driver in use whose renderer isn't built
/// yet. Still there at the next start, the driver crashed the game, and is
/// skipped. In the temporary folder: the game's own may be read-only
/// (Program Files).
fn untested(driver: &std::path::Path) -> std::path::PathBuf {
    let name = driver.file_name().unwrap_or_default().to_string_lossy();
    std::env::temp_dir().join(format!("eternal-client-{name}.untested"))
}

/// Eternal: the graphics card the last `create` chose, by name.
static PICKED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// Eternal: cards that failed to start in this run.
static SKIPPED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// Eternal: the marker of the system GPU being started ([`note_starting`]).
static STARTING: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

/// Eternal: where startup markers last across restarts (temp on Linux is
/// often emptied at boot).
fn marker_dir() -> std::path::PathBuf {
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(cache) = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cache")))
    {
        let dir = cache.join("eternal-client");
        if std::fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
    }
    std::env::temp_dir()
}

/// Eternal: one card's startup marker, named by a hash of its name.
fn starting_marker(name: &str) -> std::path::PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    marker_dir().join(format!(
        "eternal-client-gpu-{:016x}.starting",
        hasher.finish()
    ))
}

/// Eternal: the marker's driver version and how many starts in a row it saw
/// end before the renderer ran.
fn read_marker(name: &str) -> Option<(u32, u32)> {
    let text = std::fs::read_to_string(starting_marker(name)).ok()?;
    let mut parts = text.trim().split(' ');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// Eternal: whether `name`'s driver, at this version, stopped the game twice
/// in a row while starting. A new driver version clears it.
fn crashed_last_time(name: &str, driver_version: u32) -> bool {
    match read_marker(name) {
        Some((version, count)) if version == driver_version => count >= 2,
        Some(_) => {
            let _ = std::fs::remove_file(starting_marker(name));
            false
        }
        None => false,
    }
}

/// Eternal: counts a start of `name`'s driver, cleared once the renderer
/// runs ([`renderer_ready`]); a marker still there at the next start means
/// the game stopped inside the driver.
fn note_starting(name: &str, driver_version: u32) {
    let count = match read_marker(name) {
        Some((version, count)) if version == driver_version => count + 1,
        _ => 1,
    };
    let path = starting_marker(name);
    let _ = std::fs::write(&path, format!("{driver_version} {count}"));
    *STARTING.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
}

/// Eternal: the renderer is built, so the driver in use runs the game: a
/// bundled one isn't skipped at the next start, and stopping from now on no
/// longer restarts the game on the CPU.
pub fn renderer_ready() {
    super::cpu_fallback::starting_on_gpu(false);
    if let Some(marker) = STARTING.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = std::fs::remove_file(marker);
    }
    if let Some(driver) = IN_USE.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = std::fs::remove_file(untested(&driver));
    }
}

/// Eternal: lavapipe, the bundled driver that draws on the CPU.
fn is_cpu_driver(driver: &std::path::Path) -> bool {
    driver.to_string_lossy().contains("lvp")
}

/// Eternal: the argument the game runs itself with to check one driver
/// ([`probe_driver`]); `main` looks for it before anything else.
pub const PROBE_ARG: &str = "--probe-vulkan-driver";

/// Eternal: the system driver's check, started at launch
/// ([`start_system_check`]) and read when the renderer starts.
#[cfg(windows)]
static SYSTEM_CHECK: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// Eternal: starts checking the system's Vulkan driver in a child process, so
/// the check runs while the game loads and is done by the time the renderer
/// needs it. Windows only: elsewhere no driver has been seen to crash a
/// process after failing, and the system's is used straight away.
pub fn start_system_check() {
    #[cfg(windows)]
    if let Ok(child) = spawn_probe(None) {
        *SYSTEM_CHECK.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
    }
}

/// Eternal: the system driver's check result: `Ok` where there is none.
fn system_check_result() -> Result<(), String> {
    #[cfg(windows)]
    {
        let started = SYSTEM_CHECK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let child = match started {
            Some(child) => child,
            None => spawn_probe(None)?,
        };
        wait_probe(child)
    }
    #[cfg(not(windows))]
    Ok(())
}

/// Eternal: this executable with [`PROBE_ARG`], and `driver` when it checks a
/// bundled one (none: the system's, through the Vulkan loader).
fn spawn_probe(driver: Option<&std::path::Path>) -> Result<std::process::Child, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = std::process::Command::new(exe);
    command.arg(PROBE_ARG);
    if let Some(driver) = driver {
        command.arg(driver);
    }
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("couldn't start the check: {e}"))
}

/// Eternal: runs this executable with [`PROBE_ARG`] and only `driver`, and
/// waits up to 30 seconds for it to exit cleanly.
fn probe_in_child(driver: &std::path::Path) -> Result<(), String> {
    wait_probe(spawn_probe(Some(driver))?)
}

/// Eternal: waits up to 30 seconds for a check to exit cleanly.
fn wait_probe(mut child: std::process::Child) -> Result<(), String> {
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

/// Microsoft's PCI vendor id: Windows' software Direct3D adapter, WARP.
const MICROSOFT_VENDOR: u32 = 0x1414;

fn probe(driver: Option<&std::path::Path>) -> Result<(), String> {
    let dozen = driver.is_some_and(|d| d.to_string_lossy().contains("dzn"));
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
        let wanted = std::env::var("ETERNAL_GPU")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let (device, family, _) = devices
            .into_iter()
            .enumerate()
            .filter_map(|(index, pd)| {
                let properties = pd.get_properties();
                if properties.api_version < VK_MIN_DEVICE_VERSION
                    || !supports_extensions(&pd, DEVICE_EXTENSIONS)
                    // Dozen on Windows' software Direct3D 12 adapter
                    // (Microsoft's vendor id) fails later, on a shader;
                    // lavapipe draws there instead.
                    || (dozen && properties.vendor_id == MICROSOFT_VENDOR)
                {
                    return None;
                }
                let family = pd.get_queue_family_properties().iter().position(|f| {
                    f.queue_flags
                        .contains(vk::QueueFlags::Graphics | vk::QueueFlags::Compute)
                })?;
                let score = card_score(&properties, index, wanted.as_deref());
                Some((pd, family as u32, score))
            })
            // The first of the best, as `pick_physical_device`'s stable sort.
            .rev()
            .max_by_key(|c| c.2)
            .ok_or("no GPU with Vulkan 1.1 and a swapchain (Dozen: on a real GPU)")?;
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

/// Eternal: how much a card is preferred: discrete, then integrated, then
/// others, a software driver (lavapipe) only when nothing else draws; and
/// `ETERNAL_GPU` (`integrated`, `discrete`, `cpu`, its number in the log's
/// list, or part of its name) above all. The Windows check child scores the
/// same, so it tests the card the game will use.
fn card_score(props: &vk::PhysicalDeviceProperties, index: usize, wanted: Option<&str>) -> u32 {
    let score = match props.device_type {
        vk::PhysicalDeviceType::DiscreteGpu => 100,
        vk::PhysicalDeviceType::IntegratedGpu => 50,
        vk::PhysicalDeviceType::Cpu => 1,
        _ => 10,
    };
    let chosen = wanted.is_some_and(|want| {
        let want = want.trim().to_lowercase();
        match want.as_str() {
            "integrated" => props.device_type == vk::PhysicalDeviceType::IntegratedGpu,
            "discrete" => props.device_type == vk::PhysicalDeviceType::DiscreteGpu,
            "cpu" => props.device_type == vk::PhysicalDeviceType::Cpu,
            _ => want.parse::<usize>().map_or_else(
                |_| device_name(props).to_lowercase().contains(&want),
                |n| n == index,
            ),
        }
    });
    score + if chosen { 1000 } else { 0 }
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

    let mut skipped = Vec::new();
    let wanted = std::env::var("ETERNAL_GPU")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let mut candidates: Vec<_> = devices
        .into_iter()
        .enumerate()
        .filter_map(|(index, pd)| {
            let (gf, pf) = find_queue_families(&pd, surface)?;
            let props = pd.get_properties();
            let name = device_name(&props);
            if SKIPPED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&name)
            {
                return None;
            }
            if crashed_last_time(&name, props.driver_version) {
                tracing::warn!(
                    "Skipping {name}: its driver stopped the game twice while starting; \
                     a driver update brings it back (or set ETERNAL_GPU to try it)"
                );
                if wanted.is_none() {
                    skipped.push(format!("{name} (stopped the game while starting)"));
                    return None;
                }
            }
            // The chunk pass indexes each section's meta by `firstInstance`.
            let missing = if props.api_version < VK_MIN_DEVICE_VERSION {
                Some("Vulkan 1.1")
            } else if !supports_extensions(&pd, DEVICE_EXTENSIONS) {
                Some("a required extension")
            } else if pd.get_features().draw_indirect_first_instance != vk::TRUE {
                Some("drawIndirectFirstInstance")
            } else {
                None
            };
            if let Some(missing) = missing {
                tracing::info!("Skipping {}: no {missing}", device_name(&props));
                skipped.push(format!("{} (no {missing})", device_name(&props)));
                return None;
            }
            tracing::info!("Graphics card {index}: {name}");
            Some((pd, gf, pf, card_score(&props, index, wanted.as_deref())))
        })
        .collect();

    candidates.sort_by_key(|c| std::cmp::Reverse(c.3));

    let chosen = candidates.into_iter().next();
    // Eternal: a graphics card passed over for the CPU driver is said
    // plainly, so a report of slow frames shows why (usually an old
    // graphics driver).
    if !skipped.is_empty()
        && chosen
            .as_ref()
            .is_none_or(|(pd, ..)| pd.get_properties().device_type == vk::PhysicalDeviceType::Cpu)
    {
        tracing::warn!(
            "Not drawing on {}; updating the graphics driver usually fixes this",
            skipped.join(", ")
        );
    }
    if let Some((pd, ..)) = &chosen {
        let props = pd.get_properties();
        let name = device_name(&props);
        *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(name.clone());
        // A system GPU driver, until the renderer runs: a crash inside it
        // can't be caught on Linux, so the next start learns of it here.
        if props.device_type != vk::PhysicalDeviceType::Cpu
            && IN_USE.lock().unwrap_or_else(|e| e.into_inner()).is_none()
        {
            note_starting(&name, props.driver_version);
        }
    }
    chosen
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
    // Eternal: the frame submits compute work (culling, shader pack compute)
    // to the graphics queue, so that family must run compute too.
    let draws =
        |flags: vk::QueueFlags| flags.contains(vk::QueueFlags::Graphics | vk::QueueFlags::Compute);
    let presents = |i: usize| {
        device
            .get_surface_support(i as u32, surface)
            .unwrap_or(false)
    };
    // Eternal: one family that both draws and presents first, which spares
    // sharing every swapchain image between two.
    if let Some(i) = (0..families.len()).find(|&i| draws(families[i].queue_flags) && presents(i)) {
        return Some((i as u32, i as u32));
    }
    let graphics = families.iter().position(|f| draws(f.queue_flags))?;
    let present = (0..families.len()).find(|&i| presents(i))?;
    Some((graphics as u32, present as u32))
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

#[cfg(test)]
mod startup_marker_tests {
    use super::*;

    #[test]
    fn a_card_that_stops_the_game_twice_is_skipped_until_its_driver_changes() {
        let name = format!("Test GPU {}", std::process::id());
        let _ = std::fs::remove_file(starting_marker(&name));
        // One start that never reached the renderer: tried again.
        note_starting(&name, 7);
        assert!(!crashed_last_time(&name, 7));
        // Two in a row: skipped.
        note_starting(&name, 7);
        assert!(crashed_last_time(&name, 7));
        // A new driver version is tried again, from a clean count.
        assert!(!crashed_last_time(&name, 8));
        assert!(!starting_marker(&name).exists());
        // A start that reaches the renderer clears its marker.
        note_starting(&name, 8);
        renderer_ready();
        assert!(!starting_marker(&name).exists());
    }
}
