//! Eternal: the user's own window icon. `scripts/install.sh` renders
//! `<data dir>/icon.svg`, if the user put one there, to `<data dir>/icon.png`.
//! The game uses that PNG for its window icon in place of the built-in one.
//! The picture stays in the user's data folder and is never part of the
//! repository.

use std::path::PathBuf;

/// `$XDG_DATA_HOME/eternal-client/icon.png` (or under `~/.local/share`).
fn user_icon_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("eternal-client").join("icon.png"))
}

/// The user's icon as RGBA, when there is one and it decodes.
pub(super) fn user_icon() -> Option<image::RgbaImage> {
    let bytes = std::fs::read(user_icon_path()?).ok()?;
    match image::load_from_memory(&bytes) {
        Ok(img) => Some(img.to_rgba8()),
        Err(error) => {
            tracing::warn!("Ignoring the custom window icon: {error}");
            None
        }
    }
}
