//! A head's profile identity (Eternal: from `ui/common`, 2026-12-15 crate
//! split).

use pomme_item::ItemStackData;
use pomme_item::components::{Profile, ProfileContents, ProfileProperty};

/// The identity vanilla's `PlayerSkinRenderCache` keys on: a whole
/// `ResolvableProfile`, so two heads with the same id but different textures
/// are different entries.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HeadProfile {
    pub id: Option<uuid::Uuid>,
    pub name: Option<String>,
    pub textures: Option<String>,
    /// The `skinPatch`'s body texture, `namespace:path` under `textures/`,
    /// which replaces whatever skin the profile has.
    pub patch_texture: Option<String>,
}

impl HeadProfile {
    /// A player head item's `profile` component.
    pub fn of_stack(data: &ItemStackData) -> Option<Self> {
        // The `player_head` definition's `head` special model reads it.
        let definition = crate::world::block::render_assets::item_definition(data);
        if definition.as_deref() != Some("player_head") {
            return None;
        }
        let profile = data.component::<Profile>()?;
        Some(Self::of_profile(&profile))
    }

    /// Eternal: a `ResolvableProfile`, an item's or a mannequin's.
    pub fn of_profile(profile: &Profile) -> Self {
        let textures = |properties: &[ProfileProperty]| {
            properties
                .iter()
                .find(|property| property.name == "textures")
                .map(|property| property.value.clone())
        };
        let patch_texture = profile
            .skin_patch
            .body
            .as_ref()
            .map(|texture| format!("{}:{}", texture.namespace(), texture.path()));
        match &profile.contents {
            ProfileContents::Partial {
                name,
                id,
                properties,
            } => Self {
                id: id.map(uuid::Uuid::from_u128),
                name: name.clone(),
                textures: textures(properties),
                patch_texture,
            },
            ProfileContents::Full {
                id,
                name,
                properties,
            } => Self {
                id: Some(uuid::Uuid::from_u128(*id)),
                name: Some(name.clone()),
                textures: textures(properties),
                patch_texture,
            },
        }
    }

    /// `ResolvableProfile.create`: a profile carrying properties, or both or
    /// neither of id and name, is `Static` and never looks anything up; one
    /// with exactly one of them is `Dynamic` and resolves first.
    pub fn is_static(&self) -> bool {
        self.textures.is_some() || self.id.is_some() == self.name.is_some()
    }

    /// The skin from the game's assets it draws while its own loads, or
    /// when it has none: the `skinPatch` texture, which it always draws, else
    /// `DefaultPlayerSkin.get(partialProfile())`, picked by the partial
    /// profile's id (an offline id from the name when it has no id, else
    /// nil). A `namespace:path` under `textures/`.
    pub fn asset_skin(&self) -> std::borrow::Cow<'_, str> {
        if let Some(texture) = &self.patch_texture {
            return texture.into();
        }
        use crate::player::default_skin;
        default_skin::DEFAULT_SKINS[default_skin::for_profile(self.id, self.name.as_deref())].into()
    }

    /// The key an [`Self::asset_skin`] texture is held under.
    pub fn asset_skin_key(texture: &str) -> String {
        format!("asset:{texture}")
    }

    /// The keys of the skins it can draw, in preference order: its own,
    /// unless a `skinPatch` replaces it, then [`Self::asset_skin`].
    pub fn skin_keys(&self) -> impl Iterator<Item = String> {
        let own = self.patch_texture.is_none().then(|| self.skin_key());
        own.into_iter()
            .chain([Self::asset_skin_key(&self.asset_skin())])
    }

    /// The key its skin is held under: its id, else its skin textures, else
    /// its name.
    pub fn skin_key(&self) -> String {
        match (self.id, &self.textures, &self.name) {
            (Some(id), _, _) => id.to_string(),
            (None, Some(textures), _) => format!("textures:{textures}"),
            (None, None, name) => name.clone().unwrap_or_default(),
        }
    }
}
