use pomme_protocol::KnownPack;
use pomme_text::Component;

/// Vanilla's textual pack identity, distinct from the existing opaque PackId.
#[derive(Clone)]
pub struct PackLocationInfo {
    pub id: String,
    pub title: Component,
    pub known_pack_info: Option<KnownPack>,
}

#[cfg(any(test, feature = "test-util"))]
impl PackLocationInfo {
    pub fn test(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            title: Component::text(id),
            known_pack_info: None,
        }
    }
}
