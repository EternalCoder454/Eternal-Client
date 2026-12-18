//! Eternal: frame pacing on top of vanilla's `FramerateLimitTracker`.
//!
//! - Menus outside a world run at the monitor's refresh rate, not vanilla's 60,
//!   so they and their animations keep up with a fast monitor.
//! - With VSync on, a limit at, above or just under the refresh rate (within
//!   [`NEAR_REFRESH`]) is left to VSync: the swapchain already paces to the
//!   monitor, and a CPU limiter just under it (120 on a 144 Hz screen, the
//!   default; on a 165 or 180 Hz screen too) shows frames for one refresh or
//!   two by turns, which is what uneven frame times look like. A lower limit,
//!   chosen to save power, stays. With no refresh rate known yet (Wayland
//!   before the window is on an output), VSync paces the setting's limit.

/// How close under the refresh rate a limit is left to VSync: the default
/// 120 up to 185 Hz.
const NEAR_REFRESH: f32 = 0.65;

/// The limit to pace to, from vanilla's (`limit`). `menu` is whether that is
/// the out-of-level menu cap and nothing stricter (iconified, AFK);
/// `max_framerate` is the setting, `None` when Unlimited.
pub fn adjust(
    limit: Option<u32>,
    menu: bool,
    vsync: bool,
    refresh_hz: Option<f32>,
    max_framerate: Option<u32>,
) -> Option<u32> {
    let Some(refresh_hz) = refresh_hz.filter(|hz| *hz >= 1.0) else {
        // Only the setting's own limit: AFK and iconified limits stay.
        let own = !menu && limit.is_some() && limit == max_framerate;
        return if vsync && own { None } else { limit };
    };
    let refresh = refresh_hz.round() as u32;
    let limit = if menu {
        Some(
            max_framerate
                .map_or(refresh, |max| max.min(refresh))
                .max(60),
        )
    } else {
        limit
    };
    match limit {
        Some(fps) if vsync && fps as f32 >= refresh_hz * NEAR_REFRESH => None,
        limit => limit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_keep_up_with_the_monitor() {
        assert_eq!(
            adjust(Some(60), true, false, Some(144.0), Some(120)),
            Some(120)
        );
        assert_eq!(adjust(Some(60), true, false, Some(144.0), None), Some(144));
        // VSync paces them.
        assert_eq!(adjust(Some(60), true, true, Some(165.0), None), None);
        // Never below vanilla's 60.
        assert_eq!(
            adjust(Some(60), true, false, Some(30.0), Some(20)),
            Some(60)
        );
    }

    #[test]
    fn vsync_paces_a_limit_at_or_past_the_refresh_rate() {
        assert_eq!(adjust(Some(144), false, true, Some(143.9), Some(144)), None);
        assert_eq!(adjust(Some(260), false, true, Some(60.0), Some(260)), None);
        // Just under it, as the default 120 is on a 144 Hz screen, too, and
        // on the 165 and 180 Hz ones gaming screens often are.
        assert_eq!(adjust(Some(120), false, true, Some(144.0), Some(120)), None);
        assert_eq!(adjust(Some(120), false, true, Some(165.0), Some(120)), None);
        assert_eq!(adjust(Some(120), false, true, Some(180.0), Some(120)), None);
        // Every other refresh of 240 Hz is even already.
        assert_eq!(
            adjust(Some(120), false, true, Some(240.0), Some(120)),
            Some(120)
        );
        // Well under it, the limit is the player's choice.
        assert_eq!(
            adjust(Some(60), false, true, Some(144.0), Some(60)),
            Some(60)
        );
        assert_eq!(
            adjust(Some(120), false, false, Some(144.0), Some(120)),
            Some(120)
        );
        // AFK and iconified limits stay.
        assert_eq!(
            adjust(Some(10), false, true, Some(144.0), Some(120)),
            Some(10)
        );
        // No refresh rate known: vanilla's, but VSync paces the setting's.
        assert_eq!(adjust(Some(60), true, true, None, Some(120)), Some(60));
        assert_eq!(adjust(Some(120), false, true, None, Some(120)), None);
        assert_eq!(adjust(Some(10), false, true, None, Some(120)), Some(10));
        assert_eq!(adjust(Some(120), false, false, None, Some(120)), Some(120));
    }
}
