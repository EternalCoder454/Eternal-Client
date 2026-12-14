//! Eternal: the VSync setting's three choices and the present mode each asks
//! the swapchain for.

use serde::{Deserialize, Deserializer, Serialize};

use super::rhi::PresentMode;

/// How frames are shown. Old settings files stored a plain on/off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VsyncMode {
    /// Immediate presents: lowest latency, may tear.
    Off,
    /// Mailbox: the newest finished frame is shown at each refresh. Low
    /// latency and no tearing, but frames are drawn as fast as allowed, so
    /// Max Framerate does the pacing.
    Mailbox,
    /// FIFO: one frame per refresh, waiting for the monitor.
    #[default]
    On,
}

impl<'de> Deserialize<'de> for VsyncMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Stored {
            Flag(bool),
            Name(String),
        }
        Ok(match Stored::deserialize(deserializer)? {
            Stored::Flag(true) => Self::On,
            Stored::Flag(false) => Self::Off,
            Stored::Name(name) => Self::from_name(&name).unwrap_or_default(),
        })
    }
}

impl VsyncMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "off" | "immediate" | "false" => Some(Self::Off),
            "mailbox" => Some(Self::Mailbox),
            "on" | "fifo" | "true" => Some(Self::On),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Mailbox => "Mailbox",
            Self::On => "ON",
        }
    }

    /// The next choice when the button is clicked.
    pub const fn next(self) -> Self {
        match self {
            Self::On => Self::Mailbox,
            Self::Mailbox => Self::Off,
            Self::Off => Self::On,
        }
    }

    /// Whether presenting waits for the monitor, so the frame limiter can
    /// leave pacing to it.
    pub const fn paces_frames(self) -> bool {
        matches!(self, Self::On)
    }

    /// The present modes this choice would like, best first. FIFO is last
    /// in every list: every device offers it.
    pub const fn preferences(self) -> &'static [PresentMode] {
        match self {
            Self::Off => &[PresentMode::Immediate, PresentMode::Mailbox],
            Self::Mailbox => &[PresentMode::Mailbox],
            Self::On => &[],
        }
    }

    /// The mode used where the device `offered` these.
    pub fn choose(self, offered: &[PresentMode]) -> PresentMode {
        self.preferences()
            .iter()
            .copied()
            .find(|mode| offered.contains(mode))
            .unwrap_or(PresentMode::Fifo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_what_the_device_offers() {
        let fifo_only = [PresentMode::Fifo];
        assert_eq!(VsyncMode::Off.choose(&fifo_only), PresentMode::Fifo);
        assert_eq!(VsyncMode::Mailbox.choose(&fifo_only), PresentMode::Fifo);
        let all = [
            PresentMode::Fifo,
            PresentMode::Mailbox,
            PresentMode::Immediate,
        ];
        assert_eq!(VsyncMode::Off.choose(&all), PresentMode::Immediate);
        assert_eq!(VsyncMode::Mailbox.choose(&all), PresentMode::Mailbox);
        assert_eq!(VsyncMode::On.choose(&all), PresentMode::Fifo);
        let no_immediate = [PresentMode::Fifo, PresentMode::Mailbox];
        assert_eq!(VsyncMode::Off.choose(&no_immediate), PresentMode::Mailbox);
    }

    #[test]
    fn old_boolean_settings_load() {
        #[derive(Deserialize)]
        struct S {
            v: VsyncMode,
        }
        let load = |text: &str| serde_json::from_str::<S>(text).unwrap().v;
        assert_eq!(load(r#"{"v":true}"#), VsyncMode::On);
        assert_eq!(load(r#"{"v":false}"#), VsyncMode::Off);
        assert_eq!(load(r#"{"v":"mailbox"}"#), VsyncMode::Mailbox);
    }
}
