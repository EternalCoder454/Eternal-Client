//! Eternal: Leaf Culling's modes, in the spirit of the More Culling mod.

use serde::{Deserialize, Deserializer, Serialize};

/// How leaf faces are culled against other leaves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LeafCulling {
    /// Vanilla: every face not hidden by an opaque block draws.
    Off,
    /// A face looking into the canopy goes once three leaves lie in front
    /// of it ([`crate::renderer::chunk::mesher::LEAF_CULL_DEPTH`]).
    #[default]
    Depth,
    /// A face goes where the leaf in front of it and the one behind it are
    /// both leaves.
    Check,
    /// Every face against another leaf goes.
    Fast,
}

impl LeafCulling {
    pub const ALL: [Self; 4] = [Self::Off, Self::Depth, Self::Check, Self::Fast];

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Depth => "Depth",
            Self::Check => "Check",
            Self::Fast => "Fast",
        }
    }

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name().eq_ignore_ascii_case(name))
    }
}

/// Settings saved before the modes held a plain on/off.
impl<'de> Deserialize<'de> for LeafCulling {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Flag(bool),
            Name(String),
        }
        Ok(match Saved::deserialize(deserializer)? {
            Saved::Flag(true) => Self::Depth,
            Saved::Flag(false) => Self::Off,
            Saved::Name(name) => Self::from_name(&name).unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_flags_and_names_load() {
        let load = |text: &str| serde_json::from_str::<LeafCulling>(text).unwrap();
        assert_eq!(load("true"), LeafCulling::Depth);
        assert_eq!(load("false"), LeafCulling::Off);
        assert_eq!(load("\"fast\""), LeafCulling::Fast);
        assert_eq!(load("\"nonsense\""), LeafCulling::Depth);
        assert_eq!(
            serde_json::to_string(&LeafCulling::Check).unwrap(),
            "\"check\""
        );
    }

    #[test]
    fn cycling_visits_every_mode() {
        let mut mode = LeafCulling::Off;
        let seen: Vec<_> = (0..4)
            .map(|_| {
                let at = mode;
                mode = mode.next();
                at
            })
            .collect();
        assert_eq!(seen, LeafCulling::ALL);
        assert_eq!(mode, LeafCulling::Off);
    }
}
