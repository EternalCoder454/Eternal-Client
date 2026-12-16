//! Eternal: vanilla 26.x's `minecraft:mannequin` (`Mannequin`,
//! `ClientMannequin`): a player model that isn't a player. It draws through
//! `AvatarRenderer` like one, with the skin of the profile it was given (or
//! the default skin), its custom name like a mob's, and its description
//! ("NPC" unless hidden or replaced) under that name.
//!
//! Its synched data, after `LivingEntity`'s 8-14: `Avatar`'s main hand (15)
//! and model parts (16), then `DATA_PROFILE` (17), `DATA_IMMOVABLE` (18) and
//! `DATA_DESCRIPTION` (19).

use eternal_text::text_span::TextSpan;
use pomme_registry::builtin::EntityKind;

use crate::player::head_profile::HeadProfile;

/// `Mannequin.DATA_PROFILE`'s index.
pub const PROFILE_INDEX: u8 = 17;
/// `Mannequin.DATA_DESCRIPTION`'s index.
pub const DESCRIPTION_INDEX: u8 = 19;
/// `Mannequin.DEFAULT_DESCRIPTION`'s key: "NPC".
const DEFAULT_DESCRIPTION_KEY: &str = "entity.minecraft.mannequin.label";
/// `EntityRenderer.extractNameTags`: the below-name text shows within 10
/// blocks.
pub const DESCRIPTION_DISTANCE: f64 = 10.0;
/// `EntityRenderer.submitNameDisplay`: the name sits a line over the text
/// under it, `9 * 1.15 * 0.025` blocks.
pub const DESCRIPTION_LIFT: f64 = 9.0 * 1.15 * 0.025;

/// The kind `kind` draws as: a mannequin through `AvatarRenderer`, as a
/// player.
pub fn render_kind(kind: EntityKind) -> EntityKind {
    match kind {
        EntityKind::Mannequin => EntityKind::Player,
        kind => kind,
    }
}

/// What a mannequin adds to a living entity.
#[derive(Clone, Debug, PartialEq)]
pub struct Mannequin {
    /// `DATA_PROFILE`; `None` is `DEFAULT_PROFILE`, the empty static one.
    pub profile: Option<HeadProfile>,
    /// `DATA_DESCRIPTION`: `None` when hidden; `Some(None)` is the default
    /// label, translated when drawn.
    pub description: Option<Option<Vec<TextSpan>>>,
}

impl Default for Mannequin {
    fn default() -> Self {
        Self {
            profile: None,
            description: Some(None),
        }
    }
}

impl Mannequin {
    /// The id its skin is held and picked under: the profile's id, else one
    /// made from what else names the skin (so two mannequins of the same
    /// profile share it), else nil, whose default skin is
    /// `ClientMannequin.DEFAULT_SKIN`'s.
    pub fn skin_uuid(&self) -> uuid::Uuid {
        let Some(profile) = &self.profile else {
            return uuid::Uuid::nil();
        };
        if let Some(id) = profile.id {
            return id;
        }
        match (&profile.textures, &profile.name) {
            (None, None) => uuid::Uuid::nil(),
            _ => named_uuid(&profile.skin_key()),
        }
    }

    /// What its skin is fetched from: the profile's textures, else its id,
    /// else its name; `None` draws the default skin. A `skinPatch` texture
    /// (a skin from the game's assets) isn't drawn yet.
    // TODO: the patch's body texture, cape and model.
    pub fn skin_request(&self) -> Option<SkinRequest> {
        let profile = self.profile.as_ref()?;
        if profile.patch_texture.is_some() {
            return None;
        }
        if let Some(textures) = &profile.textures {
            return Some(SkinRequest::Textures(textures.clone()));
        }
        if profile.id.is_some() {
            return Some(SkinRequest::Id);
        }
        profile.name.clone().map(SkinRequest::Name)
    }

    /// The text under its name: the description, or the default label.
    pub fn description_spans(&self) -> Option<Vec<TextSpan>> {
        match self.description.as_ref()? {
            Some(spans) => Some(spans.clone()),
            None => {
                let label = eternal_text::lang::translate(DEFAULT_DESCRIPTION_KEY).unwrap_or("NPC");
                Some(vec![TextSpan::new(label.to_owned(), [1.0; 4])])
            }
        }
    }
}

/// `EntityRenderer.extractNameTags`' `scoreText` for a living entity whose
/// name shows, `distance_sq` from the camera: a mannequin's description,
/// within 10 blocks.
// TODO: the scoreboard's below-name score for players.
pub fn below_name(entity: &super::LivingEntity, distance_sq: f64) -> Option<Vec<TextSpan>> {
    if distance_sq >= DESCRIPTION_DISTANCE * DESCRIPTION_DISTANCE {
        return None;
    }
    entity.mannequin.as_ref()?.description_spans()
}

/// Where a mannequin's skin comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkinRequest {
    Textures(String),
    /// A session lookup by the profile's id.
    Id,
    Name(String),
}

/// A stable version 8 id for `key`, so a profile without one still has its
/// own skin slot.
fn named_uuid(key: &str) -> uuid::Uuid {
    use std::hash::{Hash, Hasher};
    let mut bytes = [0u8; 16];
    for (half, seed) in [(0usize, 0x9E37_79B9u64), (8, 0x85EB_CA6B)] {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        seed.hash(&mut hasher);
        key.hash(&mut hasher);
        bytes[half..half + 8].copy_from_slice(&hasher.finish().to_le_bytes());
    }
    uuid::Builder::from_custom_bytes(bytes).into_uuid()
}

/// Reads `DATA_PROFILE`'s wire bytes as the `profile` item component they
/// share a codec with.
pub fn read_profile(bytes: &[u8]) -> Option<HeadProfile> {
    use pomme_item::components::Component as _;
    let mut reader = pomme_protocol::codec::Reader::new(bytes);
    let profile = pomme_item::components::Profile::read(&mut reader).ok()?;
    Some(HeadProfile::of_profile(&profile))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(id: Option<u128>, name: Option<&str>, textures: Option<&str>) -> HeadProfile {
        HeadProfile {
            id: id.map(uuid::Uuid::from_u128),
            name: name.map(str::to_owned),
            textures: textures.map(str::to_owned),
            patch_texture: None,
        }
    }

    #[test]
    fn a_mannequin_without_a_profile_draws_the_nil_profiles_default_skin() {
        let mannequin = Mannequin::default();
        assert_eq!(mannequin.skin_uuid(), uuid::Uuid::nil());
        assert_eq!(mannequin.skin_request(), None);
    }

    #[test]
    fn a_profiles_skin_comes_from_its_textures_then_id_then_name() {
        let with = |profile| Mannequin {
            profile: Some(profile),
            ..Default::default()
        };
        let textured = with(profile(Some(7), Some("Notch"), Some("abc")));
        assert_eq!(
            textured.skin_request(),
            Some(SkinRequest::Textures("abc".into()))
        );
        assert_eq!(textured.skin_uuid(), uuid::Uuid::from_u128(7));
        assert_eq!(
            with(profile(Some(7), None, None)).skin_request(),
            Some(SkinRequest::Id)
        );
        let named = with(profile(None, Some("Notch"), None));
        assert_eq!(
            named.skin_request(),
            Some(SkinRequest::Name("Notch".into()))
        );
        // A stable id of its own, not nil and not another name's.
        assert_eq!(named.skin_uuid(), named.skin_uuid());
        assert_ne!(named.skin_uuid(), uuid::Uuid::nil());
        assert_ne!(
            named.skin_uuid(),
            with(profile(None, Some("jeb_"), None)).skin_uuid()
        );
        let patched = with(HeadProfile {
            patch_texture: Some("minecraft:entity/player/wide/steve".into()),
            ..profile(None, Some("Notch"), None)
        });
        assert_eq!(patched.skin_request(), None);
    }

    #[test]
    fn the_description_defaults_to_the_label_and_can_be_hidden() {
        let shown = Mannequin::default().description_spans().unwrap();
        assert!(!shown[0].text.is_empty());
        let hidden = Mannequin {
            description: None,
            ..Default::default()
        };
        assert_eq!(hidden.description_spans(), None);
        let custom = Mannequin {
            description: Some(Some(vec![TextSpan::new("Shop".into(), [1.0; 4])])),
            ..Default::default()
        };
        assert_eq!(custom.description_spans().unwrap()[0].text, "Shop");
    }

    #[test]
    fn a_profile_reads_from_its_wire_bytes() {
        // A partial profile: name "Notch", no id, no properties, no patch.
        let mut bytes = vec![0, 1, 5];
        bytes.extend_from_slice(b"Notch");
        bytes.extend([0, 0, 0, 0, 0, 0]);
        let profile = read_profile(&bytes).unwrap();
        assert_eq!(profile.name.as_deref(), Some("Notch"));
        assert_eq!(profile.id, None);
    }
}
