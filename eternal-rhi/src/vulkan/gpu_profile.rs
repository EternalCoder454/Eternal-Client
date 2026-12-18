//! Eternal: what kind of GPU this is, and the vendor-specific paths it takes.
//! Every path is chosen from what the driver reports, falls back cleanly, and
//! never changes what is drawn: only where memory lives and how frames are
//! paced.
//!
//! - **Small BAR** (a discrete GPU whose CPU-visible VRAM is a 256 MB window,
//!   as on NVIDIA without Resizable BAR): large CPU-written buffers (chunk
//!   staging) go to system memory, leaving the window to the small per-frame
//!   buffers.
//! - **Low latency**: NVIDIA Reflex (`VK_NV_low_latency2`) or AMD Anti-Lag
//!   (`VK_AMD_anti_lag`, also offered by Mesa's layer on Linux) keep the CPU
//!   from queueing frames ahead of a busy GPU.
//!
//! `ETERNAL_GPU_PROFILE=generic` turns every vendor path off;
//! `ETERNAL_LOW_LATENCY=0` only the low-latency one;
//! `ETERNAL_FORCE_SMALL_BAR=1` takes the small-BAR path on any GPU (to test
//! it).

use std::ffi::CStr;

use pyronyx::amd::anti_lag::AntiLagDevice;
use pyronyx::nv::low_latency2::LowLatency2Device;
use pyronyx::vk;

/// Extensions to enable for `profile`'s low-latency mode.
pub fn extensions(profile: &GpuProfile) -> &'static [&'static CStr] {
    match profile.low_latency {
        LowLatencyMode::Reflex => &[pyronyx::nv::low_latency2::NAME],
        LowLatencyMode::AntiLag => &[pyronyx::amd::anti_lag::NAME],
        LowLatencyMode::Off => &[],
    }
}

/// A CPU-visible VRAM window this size or smaller is the small one.
const SMALL_BAR: u64 = 512 * 1024 * 1024;
/// Uploads this big or bigger skip a small BAR window.
pub const LARGE_UPLOAD: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor {
    Amd,
    Nvidia,
    Intel,
    Other(u32),
}

impl Vendor {
    fn from_id(id: u32) -> Self {
        match id {
            0x1002 => Self::Amd,
            0x10DE => Self::Nvidia,
            0x8086 => Self::Intel,
            other => Self::Other(other),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowLatencyMode {
    Off,
    Reflex,
    AntiLag,
}

#[derive(Clone, Debug)]
pub struct GpuProfile {
    pub vendor: Vendor,
    /// Memory shared with the CPU: an integrated GPU, or a CPU driver.
    pub integrated: bool,
    /// Eternal: drawing on the CPU (lavapipe, or WARP through Dozen
    /// reports a GPU): named in the summary, which bug reports carry.
    pub cpu: bool,
    /// The heap behind the first device-local, host-visible memory type:
    /// the CPU-visible VRAM window (all of VRAM with Resizable BAR or SAM).
    pub bar_bytes: u64,
    /// A queue family that only transfers (NVIDIA's copy engines). Reported,
    /// not used yet.
    pub transfer_queue: bool,
    pub small_bar: bool,
    pub low_latency: LowLatencyMode,
    pub generic: bool,
}

fn env_is(name: &str, value: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v.eq_ignore_ascii_case(value))
}

impl GpuProfile {
    /// `extensions` is the device's extension list; `present_wait` whether
    /// present ids will be on (Reflex's markers need them).
    pub fn detect(device: &vk::PhysicalDevice, extensions: &[&CStr], present_wait: bool) -> Self {
        let props = device.get_properties();
        let vendor = Vendor::from_id(props.vendor_id);
        let cpu = props.device_type == vk::PhysicalDeviceType::Cpu;
        let integrated = cpu || props.device_type == vk::PhysicalDeviceType::IntegratedGpu;
        let memory = device.get_memory_properties();
        let bar_bytes = memory.memory_types[..memory.memory_type_count as usize]
            .iter()
            .find(|ty| {
                ty.property_flags.contains(
                    vk::MemoryPropertyFlags::DeviceLocal | vk::MemoryPropertyFlags::HostVisible,
                )
            })
            .map_or(0, |ty| memory.memory_heaps[ty.heap_index as usize].size);
        let transfer_queue = device.get_queue_family_properties().iter().any(|family| {
            family.queue_flags.contains(vk::QueueFlags::Transfer)
                && !family
                    .queue_flags
                    .intersects(vk::QueueFlags::Graphics | vk::QueueFlags::Compute)
        });
        let generic = env_is("ETERNAL_GPU_PROFILE", "generic");
        let has = |name: &CStr| extensions.contains(&name);
        let small_bar = !generic
            && (env_is("ETERNAL_FORCE_SMALL_BAR", "1")
                || (!integrated && bar_bytes > 0 && bar_bytes <= SMALL_BAR));
        let low_latency = if generic || env_is("ETERNAL_LOW_LATENCY", "0") {
            LowLatencyMode::Off
        } else if has(pyronyx::nv::low_latency2::NAME)
            && present_wait
            && props.api_version >= vk::API_VERSION_1_2
            && supports_timeline_semaphores(device)
        {
            LowLatencyMode::Reflex
        } else if has(pyronyx::amd::anti_lag::NAME)
            && supports_anti_lag(device)
            // Eternal: Anti-Lag only when asked for. Measured on RADV
            // (2026-12-17): +2.5% in a GPU-bound shader pack scene, but its
            // per-frame wait cost a busy hub 663 vs 871 fps and singleplayer
            // 1,318 vs 2,180. See PERF_DECISIONS.md.
            && env_is("ETERNAL_LOW_LATENCY", "1")
        {
            LowLatencyMode::AntiLag
        } else {
            LowLatencyMode::Off
        };
        Self {
            vendor,
            integrated,
            cpu,
            bar_bytes,
            transfer_queue,
            small_bar,
            low_latency,
            generic,
        }
    }

    /// One line for the log and F3, e.g. `NVIDIA · discrete · small BAR
    /// 256 MB · transfer queue · Reflex`.
    pub fn summary(&self) -> String {
        let vendor = match self.vendor {
            Vendor::Amd => "AMD".to_string(),
            Vendor::Nvidia => "NVIDIA".to_string(),
            Vendor::Intel => "Intel".to_string(),
            // `VK_VENDOR_ID_MESA`: lavapipe and other Mesa software drivers.
            Vendor::Other(0x10005) => "Mesa".to_string(),
            Vendor::Other(id) => format!("vendor {id:#06x}"),
        };
        let mut parts = vec![
            vendor,
            if self.cpu {
                "CPU"
            } else if self.integrated {
                "integrated"
            } else {
                "discrete"
            }
            .to_string(),
        ];
        let mb = self.bar_bytes / (1024 * 1024);
        parts.push(if self.small_bar {
            format!("small BAR {mb} MB")
        } else if self.integrated {
            "unified memory".to_string()
        } else {
            format!("ReBAR/SAM {mb} MB")
        });
        if self.transfer_queue {
            parts.push("transfer queue".to_string());
        }
        parts.push(
            match self.low_latency {
                LowLatencyMode::Reflex => "Reflex",
                LowLatencyMode::AntiLag => "Anti-Lag",
                LowLatencyMode::Off => "no low-latency",
            }
            .to_string(),
        );
        if self.generic {
            parts.push("generic".to_string());
        }
        parts.join(" · ")
    }

    /// The memory and latency paths in a few words, for F3's GPU card
    /// (after the vendor), e.g. `SAM · Anti-Lag`.
    pub fn short(&self) -> String {
        let memory = if self.small_bar {
            "small BAR"
        } else if self.integrated {
            "unified"
        } else if self.vendor == Vendor::Amd {
            "SAM"
        } else {
            "ReBAR"
        };
        match self.low_latency {
            LowLatencyMode::Reflex => format!("{memory} · Reflex"),
            LowLatencyMode::AntiLag => format!("{memory} · Anti-Lag"),
            LowLatencyMode::Off => memory.to_string(),
        }
    }
}

fn supports_timeline_semaphores(device: &vk::PhysicalDevice) -> bool {
    let mut vk12 = vk::PhysicalDeviceVulkan12Features::default();
    let mut features = vk::PhysicalDeviceFeatures2::default().next(&mut vk12);
    device.get_features2(&mut features);
    vk12.timeline_semaphore == vk::TRUE
}

fn supports_anti_lag(device: &vk::PhysicalDevice) -> bool {
    if device.fns().v1_1.get_physical_device_features2.is_none() {
        return false;
    }
    let mut anti_lag = vk::PhysicalDeviceAntiLagFeaturesAMD::default();
    let mut features = vk::PhysicalDeviceFeatures2::default().next(&mut anti_lag);
    device.get_features2(&mut features);
    anti_lag.anti_lag == vk::TRUE
}

/// The per-frame side of Reflex or Anti-Lag. The renderer calls
/// [`Self::input`] before it samples input for a frame and the `submit` /
/// `present` hooks around that frame's submit and present.
pub struct LowLatency {
    mode: LowLatencyMode,
    /// Anti-Lag's frame index, shared by a frame's input and present stages.
    frame: u64,
    /// Anti-Lag: this frame's input stage was sent. Mesa's layer crashes in
    /// `vkQueuePresentKHR` on a present it saw no input stage for (the
    /// splash screen presents before the game paces a frame).
    armed: bool,
    /// Reflex's sleep semaphore (timeline) and the value it waits for.
    semaphore: vk::Semaphore,
    value: u64,
}

/// How long a Reflex sleep may hold the CPU before we stop waiting on it.
const SLEEP_TIMEOUT_NS: u64 = 50_000_000;

impl LowLatency {
    pub fn new(device: &vk::Device, mode: LowLatencyMode) -> Self {
        let mut semaphore = vk::Semaphore::null();
        let mut mode = mode;
        if mode == LowLatencyMode::Reflex {
            let mut timeline = vk::SemaphoreTypeCreateInfo {
                semaphore_type: vk::SemaphoreType::Timeline,
                initial_value: 0,
                ..Default::default()
            };
            let info = vk::SemaphoreCreateInfo::default().next(&mut timeline);
            match device.create_semaphore(&info, None) {
                Ok(created) => semaphore = created,
                Err(error) => {
                    tracing::warn!("Reflex off: no timeline semaphore ({error})");
                    mode = LowLatencyMode::Off;
                }
            }
        }
        Self {
            mode,
            frame: 0,
            armed: false,
            semaphore,
            value: 0,
        }
    }

    /// Before the frame samples input; `present_id` is the id its present
    /// will carry.
    pub fn input(&mut self, device: &vk::Device, swapchain: vk::SwapchainKHR, present_id: u64) {
        match self.mode {
            LowLatencyMode::Off => {}
            LowLatencyMode::AntiLag => {
                self.frame += 1;
                self.armed = true;
                anti_lag(device, vk::AntiLagStageAMD::Input, self.frame);
            }
            LowLatencyMode::Reflex => {
                self.value += 1;
                let sleep = vk::LatencySleepInfoNV {
                    signal_semaphore: self.semaphore,
                    value: self.value,
                    ..Default::default()
                };
                if device.latency_sleep(swapchain, &sleep).is_ok() {
                    let wait = vk::SemaphoreWaitInfo {
                        semaphore_count: 1,
                        semaphores: &self.semaphore,
                        values: &self.value,
                        ..Default::default()
                    };
                    // Bounded: a sleep that never signals must not hang the
                    // game.
                    if device.wait_semaphores(&wait, SLEEP_TIMEOUT_NS).is_err() {
                        tracing::warn!("Reflex off: its sleep didn't signal");
                        self.mode = LowLatencyMode::Off;
                        return;
                    }
                }
                marker(
                    device,
                    swapchain,
                    present_id,
                    vk::LatencyMarkerNV::SimulationStart,
                );
                marker(
                    device,
                    swapchain,
                    present_id,
                    vk::LatencyMarkerNV::InputSample,
                );
            }
        }
    }

    /// Around the frame's queue submit.
    pub fn submit(
        &self,
        device: &vk::Device,
        swapchain: vk::SwapchainKHR,
        present_id: u64,
        end: bool,
    ) {
        if self.mode != LowLatencyMode::Reflex {
            return;
        }
        if end {
            marker(
                device,
                swapchain,
                present_id,
                vk::LatencyMarkerNV::RendersubmitEnd,
            );
        } else {
            marker(
                device,
                swapchain,
                present_id,
                vk::LatencyMarkerNV::SimulationEnd,
            );
            marker(
                device,
                swapchain,
                present_id,
                vk::LatencyMarkerNV::RendersubmitStart,
            );
        }
    }

    /// Around the frame's present.
    pub fn present(
        &mut self,
        device: &vk::Device,
        swapchain: vk::SwapchainKHR,
        present_id: u64,
        end: bool,
    ) {
        match self.mode {
            LowLatencyMode::Off => {}
            LowLatencyMode::AntiLag => {
                if !end {
                    if !self.armed {
                        self.frame += 1;
                        anti_lag(device, vk::AntiLagStageAMD::Input, self.frame);
                    }
                    anti_lag(device, vk::AntiLagStageAMD::Present, self.frame);
                    self.armed = false;
                }
            }
            LowLatencyMode::Reflex => {
                let which = if end {
                    vk::LatencyMarkerNV::PresentEnd
                } else {
                    vk::LatencyMarkerNV::PresentStart
                };
                marker(device, swapchain, present_id, which);
            }
        }
    }

    pub fn destroy(&mut self, device: &vk::Device) {
        if self.semaphore != vk::Semaphore::null() {
            device.destroy_semaphore(self.semaphore, None);
            self.semaphore = vk::Semaphore::null();
        }
    }
}

/// Reflex: chained into every swapchain's create info.
pub fn swapchain_latency_info(
    profile: &GpuProfile,
) -> Option<vk::SwapchainLatencyCreateInfoNV<'static>> {
    (profile.low_latency == LowLatencyMode::Reflex).then(|| vk::SwapchainLatencyCreateInfoNV {
        latency_mode_enable: vk::TRUE,
        ..Default::default()
    })
}

/// Reflex: low-latency mode on a new swapchain. A failure only logs: the
/// per-frame sleep then errors and is skipped.
pub fn on_swapchain(profile: &GpuProfile, device: &vk::Device, swapchain: vk::SwapchainKHR) {
    if profile.low_latency != LowLatencyMode::Reflex {
        return;
    }
    let info = vk::LatencySleepModeInfoNV {
        low_latency_mode: vk::TRUE,
        low_latency_boost: vk::FALSE,
        minimum_interval_us: 0,
        ..Default::default()
    };
    if let Err(error) = device.set_latency_sleep_mode(swapchain, &info) {
        tracing::warn!("Reflex: couldn't set the sleep mode ({error})");
    }
}

fn anti_lag(device: &vk::Device, stage: vk::AntiLagStageAMD, frame_index: u64) {
    let presentation = vk::AntiLagPresentationInfoAMD {
        stage,
        frame_index,
        ..Default::default()
    };
    let data = vk::AntiLagDataAMD {
        mode: vk::AntiLagModeAMD::On,
        max_fps: 0,
        presentation_info: &presentation,
        ..Default::default()
    };
    device.anti_lag_update(&data);
}

fn marker(
    device: &vk::Device,
    swapchain: vk::SwapchainKHR,
    present_id: u64,
    marker: vk::LatencyMarkerNV,
) {
    let info = vk::SetLatencyMarkerInfoNV {
        present_id,
        marker,
        ..Default::default()
    };
    device.set_latency_marker(swapchain, &info);
}

/// Mesa ships AMD Anti-Lag as an implicit Vulkan layer that only loads when
/// `ENABLE_LAYER_MESA_ANTI_LAG=1` is set, so without this RADV never lists
/// `VK_AMD_anti_lag`. Opted into here, before the Vulkan loader starts,
/// unless low latency is turned off (`ETERNAL_LOW_LATENCY=0`, the generic
/// profile) or the user already chose either way.
#[cfg(target_os = "linux")]
pub fn opt_into_mesa_anti_lag() {
    let set = |key: &str| std::env::var_os(key).is_some();
    let off = std::env::var("ETERNAL_LOW_LATENCY").is_ok_and(|v| v == "0")
        || std::env::var("ETERNAL_GPU_PROFILE").is_ok_and(|v| v == "generic");
    if off || set("ENABLE_LAYER_MESA_ANTI_LAG") || set("DISABLE_LAYER_MESA_ANTI_LAG") {
        return;
    }
    // SAFETY: called first thing in `run`, before any thread starts.
    unsafe { std::env::set_var("ENABLE_LAYER_MESA_ANTI_LAG", "1") };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_ids_map_to_vendors() {
        assert_eq!(Vendor::from_id(0x1002), Vendor::Amd);
        assert_eq!(Vendor::from_id(0x10DE), Vendor::Nvidia);
        assert_eq!(Vendor::from_id(0x8086), Vendor::Intel);
        assert_eq!(Vendor::from_id(0x5143), Vendor::Other(0x5143));
    }

    #[test]
    fn summary_names_the_small_bar_and_reflex() {
        let profile = GpuProfile {
            vendor: Vendor::Nvidia,
            integrated: false,
            cpu: false,
            bar_bytes: 256 * 1024 * 1024,
            transfer_queue: true,
            small_bar: true,
            low_latency: LowLatencyMode::Reflex,
            generic: false,
        };
        assert_eq!(
            profile.summary(),
            "NVIDIA · discrete · small BAR 256 MB · transfer queue · Reflex"
        );
    }
}
