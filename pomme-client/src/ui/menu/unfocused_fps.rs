//! Eternal: the "Unfocused FPS" video option. A windowed or borderless window
//! that has lost focus draws at most this many frames a second; it goes back
//! to the Max Framerate the moment focus returns.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UnfocusedFps {
    #[default]
    Off,
    #[serde(rename = "15")]
    Fps15,
    #[serde(rename = "30")]
    Fps30,
    #[serde(rename = "60")]
    Fps60,
}

pub(super) const LABEL: &str = "Unfocused FPS:";

impl UnfocusedFps {
    pub(super) fn cycle(self) -> Self {
        match self {
            Self::Off => Self::Fps15,
            Self::Fps15 => Self::Fps30,
            Self::Fps30 => Self::Fps60,
            Self::Fps60 => Self::Off,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Fps15 => "15",
            Self::Fps30 => "30",
            Self::Fps60 => "60",
        }
    }

    pub(super) fn tooltip(self) -> &'static str {
        "Limits the frames drawn each second while the game window is open but not in focus, \
         to save power and keep the graphics card free for the program you are using. Full \
         speed returns as soon as the window is focused again."
    }

    /// The cap, or `None` when this isn't limiting.
    pub fn cap(self) -> Option<u32> {
        match self {
            Self::Off => None,
            Self::Fps15 => Some(15),
            Self::Fps30 => Some(30),
            Self::Fps60 => Some(60),
        }
    }
}

/// `limit` (`None` uncapped) lowered to `unfocused`'s cap when the window
/// lacks focus.
pub fn apply(limit: Option<u32>, unfocused: bool, setting: UnfocusedFps) -> Option<u32> {
    match setting.cap() {
        Some(cap) if unfocused => Some(limit.map_or(cap, |l| l.min(cap))),
        _ => limit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cap_lowers_but_never_raises() {
        assert_eq!(apply(None, true, UnfocusedFps::Fps30), Some(30));
        assert_eq!(apply(Some(120), true, UnfocusedFps::Fps30), Some(30));
        assert_eq!(apply(Some(10), true, UnfocusedFps::Fps30), Some(10));
        assert_eq!(apply(Some(120), false, UnfocusedFps::Fps30), Some(120));
        assert_eq!(apply(None, true, UnfocusedFps::Off), None);
    }

    #[test]
    fn it_cycles_through_every_step() {
        let mut s = UnfocusedFps::Off;
        let mut seen = Vec::new();
        for _ in 0..4 {
            s = s.cycle();
            seen.push(s.label());
        }
        assert_eq!(seen, ["15", "30", "60", "Off"]);
    }

    #[test]
    fn it_defaults_to_off_and_round_trips() {
        assert_eq!(UnfocusedFps::default(), UnfocusedFps::Off);
        let json = serde_json::to_string(&UnfocusedFps::Fps15).unwrap();
        assert_eq!(json, r#""15""#);
        assert_eq!(
            serde_json::from_str::<UnfocusedFps>(r#""60""#).unwrap(),
            UnfocusedFps::Fps60
        );
    }
}
