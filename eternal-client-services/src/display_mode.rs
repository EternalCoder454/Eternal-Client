//! Windowed, borderless or fullscreen (Eternal: from `app/core.rs`, 2026-12-15
//! crate split).

use winit::monitor::MonitorHandle;
use winit::window::Fullscreen;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DisplayMode {
    Windowed,
    Borderless,
    Fullscreen,
}

impl DisplayMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Windowed => Self::Borderless,
            Self::Borderless => Self::Fullscreen,
            Self::Fullscreen => Self::Windowed,
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            Self::Windowed => 0,
            Self::Borderless => 1,
            Self::Fullscreen => 2,
        }
    }

    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Borderless,
            2 => Self::Fullscreen,
            _ => Self::Windowed,
        }
    }

    /// Shared by window creation and the runtime switch so the two can't drift.
    pub fn fullscreen_for(self, monitor: Option<MonitorHandle>) -> Option<Fullscreen> {
        match self {
            Self::Windowed => None,
            Self::Borderless => Some(Fullscreen::Borderless(None)),
            // Eternal: Wayland has no exclusive fullscreen (winit ignores
            // it, leaving the window as it was): borderless is the nearest.
            Self::Fullscreen if on_wayland() => Some(Fullscreen::Borderless(None)),
            Self::Fullscreen => {
                // Vanilla `Monitor.getPreferredVidMode`: the mode the
                // desktop is in, so going fullscreen doesn't switch the
                // monitor (a blank screen for a second or two). Without it
                // listed, the monitor's own resolution at its highest
                // refresh rate; the highest refresh at any size put a 4K60
                // TV into 1080p for its 120 Hz mode.
                let video_mode = monitor.and_then(|m| {
                    let native = m.size();
                    let current = m.refresh_rate_millihertz();
                    m.video_modes().max_by_key(|v| {
                        (
                            v.size() == native,
                            Some(v.refresh_rate_millihertz()) == current,
                            v.refresh_rate_millihertz(),
                            u64::from(v.size().width) * u64::from(v.size().height),
                            v.bit_depth(),
                        )
                    })
                });
                Some(match video_mode {
                    Some(mode) => Fullscreen::Exclusive(mode),
                    None => Fullscreen::Borderless(None),
                })
            }
        }
    }
}

/// Eternal: the backend winit took, once the app knows it: 0 unknown,
/// 1 Wayland, 2 something else.
static WAYLAND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Records whether winit runs on Wayland (`ActiveEventLoopExtWayland`).
pub fn set_wayland(wayland: bool) {
    WAYLAND.store(
        if wayland { 1 } else { 2 },
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Eternal: whether winit drives this window through Wayland: as recorded,
/// else whether a Wayland display is named (winit prefers it then).
fn on_wayland() -> bool {
    match WAYLAND.load(std::sync::atomic::Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            cfg!(any(target_os = "linux", target_os = "freebsd"))
                && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        }
    }
}
