//! Eternal: what keeps a local Fabric or Paper server bare but fast,
//! beyond the default mods ([`crate::addons::DEFAULTS`]): the `/mods`
//! command for Fabric, a few vanilla-safe Paper settings, and the Java and
//! `server.properties` defaults (`world.rs`, `process.rs`).

use std::path::Path;

/// `/mods` for Fabric servers: Paper's `/plugins`, with each name's
/// details on hover and click. Built from `server-mods/eternal-mods-command/`
/// by its `build.sh`.
pub const MODS_COMMAND_JAR: &[u8] = include_bytes!("../assets/eternal-mods-command.jar");
pub const MODS_COMMAND_FILE: &str = "eternal-mods-command.jar";

/// Puts the `/mods` jar in a Fabric server's `mods/`, replacing an older
/// build. It isn't a Modrinth add-on, so the add-on list doesn't show it.
pub fn write_mods_command(server_dir: &Path) -> Result<(), String> {
    let mods = server_dir.join("mods");
    std::fs::create_dir_all(&mods).map_err(|e| format!("{}: {e}", mods.display()))?;
    let path = mods.join(MODS_COMMAND_FILE);
    if std::fs::read(&path).is_ok_and(|b| b == MODS_COMMAND_JAR) {
        return Ok(());
    }
    std::fs::write(&path, MODS_COMMAND_JAR).map_err(|e| format!("{}: {e}", path.display()))
}

/// Paper settings that make it faster without changing how the game plays,
/// as `(key, Paper's default, ours)` in `config/paper-world-defaults.yml`:
/// explosions computed once per block instead of per entity ray, no
/// per-item event for hoppers (only plugins listen to it), and players
/// can't walk into chunks still loading.
const PAPER_WORLD: [(&str, &str, &str); 3] = [
    ("optimize-explosions", "false", "true"),
    ("disable-move-event", "false", "true"),
    ("prevent-moving-into-unloaded-chunks", "false", "true"),
];

/// Marks a Paper server whose settings [`tune_paper`] already changed.
const PAPER_TUNED: &str = ".eternal-tuned";

/// Applies [`PAPER_WORLD`] once Paper has written its config (its first
/// start), and only once: a setting the player changes back stays theirs.
pub fn tune_paper(server_dir: &Path) {
    let marker = server_dir.join(PAPER_TUNED);
    let path = server_dir.join("config").join("paper-world-defaults.yml");
    if marker.exists() {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let tuned = tune_yaml(&text);
    if (tuned == text || std::fs::write(&path, tuned).is_ok())
        && let Err(e) = std::fs::write(&marker, "")
    {
        tracing::warn!("{}: {e}", marker.display());
    }
}

/// [`PAPER_WORLD`]'s keys set to ours where they still have Paper's
/// default; each key appears once in Paper's file.
fn tune_yaml(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        let new = PAPER_WORLD.iter().find_map(|(key, default, ours)| {
            (trimmed == format!("{key}: {default}")).then(|| format!("{indent}{key}: {ours}"))
        });
        out.push(new.unwrap_or_else(|| line.to_owned()));
    }
    let mut s = out.join("\n");
    if text.ends_with('\n') {
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mods_command_jar_is_a_fabric_mod() {
        // A zip whose manifest names the command's id.
        assert_eq!(&MODS_COMMAND_JAR[..2], b"PK");
        let text = String::from_utf8_lossy(MODS_COMMAND_JAR);
        assert!(text.contains("fabric.mod.json"));
    }

    #[test]
    fn paper_defaults_are_tuned_and_player_choices_kept() {
        let text = "environment:\n  optimize-explosions: false\nhopper:\n  cooldown-when-full: true\n  disable-move-event: false\nchunks:\n  prevent-moving-into-unloaded-chunks: true\n";
        let tuned = tune_yaml(text);
        assert!(tuned.contains("  optimize-explosions: true\n"));
        assert!(tuned.contains("  disable-move-event: true\n"));
        assert!(tuned.contains("  cooldown-when-full: true\n"));
        assert!(tuned.ends_with('\n'));
    }

    #[test]
    fn paper_is_tuned_once() {
        let dir = std::env::temp_dir().join(format!("eternal-paper-tune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config")).unwrap();
        let path = dir.join("config").join("paper-world-defaults.yml");
        // Before Paper's first start there's nothing to change yet.
        tune_paper(&dir);
        assert!(!dir.join(PAPER_TUNED).exists());
        std::fs::write(&path, "environment:\n  optimize-explosions: false\n").unwrap();
        tune_paper(&dir);
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("optimize-explosions: true")
        );
        // The player turns it back off: it stays off.
        std::fs::write(&path, "environment:\n  optimize-explosions: false\n").unwrap();
        tune_paper(&dir);
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("optimize-explosions: false")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_mods_command_is_written_and_kept_current() {
        let dir = std::env::temp_dir().join(format!("eternal-mods-cmd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write_mods_command(&dir).unwrap();
        let path = dir.join("mods").join(MODS_COMMAND_FILE);
        assert_eq!(std::fs::read(&path).unwrap(), MODS_COMMAND_JAR);
        std::fs::write(&path, b"old").unwrap();
        write_mods_command(&dir).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), MODS_COMMAND_JAR);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
