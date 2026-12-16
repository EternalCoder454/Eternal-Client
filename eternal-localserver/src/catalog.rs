//! Which game versions each server offers, and where its server comes from.
//!
//! - Fabric: `meta.fabricmc.net` (game versions; a launcher jar that fetches
//!   the vanilla server and the loader on first start).
//! - Paper: `fill.papermc.io` v3 (versions; the latest build's jar).
//! - Pumpkin: its GitHub releases (one build, for the game version it targets).

use serde::Deserialize;

use crate::{ServerKind, get_json, sort_versions};

const FABRIC_META: &str = "https://meta.fabricmc.net/v2";
const PAPER_FILL: &str = "https://fill.papermc.io/v3/projects/paper";
const PUMPKIN_RELEASES: &str = "https://api.github.com/repos/Pumpkin-MC/Pumpkin/releases";

/// What to download for a server: the file, its checksum if known, and the
/// name it is kept under.
#[derive(Clone, Debug, PartialEq)]
pub struct Artifact {
    pub url: String,
    pub sha: Option<String>,
    pub file_name: String,
}

/// The game versions `kind` offers, newest first, 26.3 and later.
pub fn versions(kind: ServerKind) -> Result<Vec<String>, String> {
    match kind {
        ServerKind::Fabric => {
            let list: Vec<Entry> = get_json(&format!("{FABRIC_META}/versions/game"))?;
            Ok(fabric_versions(list))
        }
        ServerKind::Paper => {
            let project: PaperProject = get_json(PAPER_FILL)?;
            Ok(paper_versions(project))
        }
        // Pumpkin builds one game version at a time.
        ServerKind::Pumpkin => Ok(vec!["latest".to_owned()]),
        ServerKind::Steel => Ok(vec![crate::world::STEEL_VERSION.to_owned()]),
    }
}

/// The server to download for `kind` at `version`.
pub fn artifact(kind: ServerKind, version: &str) -> Result<Artifact, String> {
    match kind {
        ServerKind::Fabric => {
            let loaders: Vec<Entry> = get_json(&format!("{FABRIC_META}/versions/loader"))?;
            let installers: Vec<Entry> = get_json(&format!("{FABRIC_META}/versions/installer"))?;
            let loader = newest_stable(&loaders).ok_or("Fabric lists no loader")?;
            let installer = newest_stable(&installers).ok_or("Fabric lists no installer")?;
            Ok(fabric_artifact(version, &loader, &installer))
        }
        ServerKind::Paper => {
            let build: PaperBuild =
                get_json(&format!("{PAPER_FILL}/versions/{version}/builds/latest"))?;
            paper_artifact(build).ok_or_else(|| format!("Paper {version} has no server download"))
        }
        ServerKind::Pumpkin => {
            let releases: Vec<GithubRelease> = get_json(PUMPKIN_RELEASES)?;
            pumpkin_artifact(&releases, std::env::consts::OS, std::env::consts::ARCH)
                .ok_or_else(|| "Pumpkin has no build for this system".to_owned())
        }
        ServerKind::Steel => Err("SteelMC is built in".to_owned()),
    }
}

#[derive(Deserialize)]
struct Entry {
    version: String,
    #[serde(default)]
    stable: bool,
}

fn fabric_versions(list: Vec<Entry>) -> Vec<String> {
    let mut v: Vec<String> = list
        .into_iter()
        .filter(|e| e.stable)
        .map(|e| e.version)
        .collect();
    sort_versions(&mut v);
    v
}

fn newest_stable(list: &[Entry]) -> Option<String> {
    list.iter()
        .find(|e| e.stable)
        .or(list.first())
        .map(|e| e.version.clone())
}

fn fabric_artifact(version: &str, loader: &str, installer: &str) -> Artifact {
    Artifact {
        url: format!("{FABRIC_META}/versions/loader/{version}/{loader}/{installer}/server/jar"),
        sha: None,
        file_name: "server.jar".to_owned(),
    }
}

#[derive(Deserialize)]
struct PaperProject {
    /// Version family to its versions: `{"26.4": ["26.4.1", "26.4"]}`.
    versions: std::collections::BTreeMap<String, Vec<String>>,
}

fn paper_versions(project: PaperProject) -> Vec<String> {
    let mut v: Vec<String> = project.versions.into_values().flatten().collect();
    sort_versions(&mut v);
    v
}

#[derive(Deserialize)]
struct PaperBuild {
    downloads: std::collections::BTreeMap<String, PaperDownload>,
}

#[derive(Deserialize)]
struct PaperDownload {
    name: String,
    url: String,
    #[serde(default)]
    checksums: std::collections::BTreeMap<String, String>,
}

fn paper_artifact(build: PaperBuild) -> Option<Artifact> {
    let d = build.downloads.get("server:default")?;
    Some(Artifact {
        url: d.url.clone(),
        sha: d.checksums.get("sha256").map(|s| format!("sha256:{s}")),
        file_name: if d.name.ends_with(".jar") {
            "server.jar".to_owned()
        } else {
            d.name.clone()
        },
    })
}

#[derive(Deserialize)]
struct GithubRelease {
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

/// The newest release's build for this OS and CPU (`pumpkin-X64-Linux`,
/// `pumpkin-ARM64-macOS`, `pumpkin-X64-Windows.exe`, ...).
fn pumpkin_artifact(releases: &[GithubRelease], os: &str, arch: &str) -> Option<Artifact> {
    let os = match os {
        "linux" => "linux",
        "windows" => "windows",
        "macos" => "macos",
        _ => return None,
    };
    let arch = match arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return None,
    };
    releases.iter().find_map(|r| {
        r.assets.iter().find_map(|a| {
            let name = a.name.to_lowercase();
            (name.contains(os) && name.contains(arch) && !name.ends_with(".sha256")).then(|| {
                Artifact {
                    url: a.browser_download_url.clone(),
                    sha: None,
                    file_name: if os == "windows" {
                        "pumpkin.exe"
                    } else {
                        "pumpkin"
                    }
                    .to_owned(),
                }
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fabric_lists_stable_releases_from_26_3() {
        let list: Vec<Entry> = serde_json::from_str(
            r#"[{"version":"26.5-pre1","stable":false},{"version":"26.4","stable":true},
                {"version":"26.3","stable":true},{"version":"1.21.11","stable":true}]"#,
        )
        .unwrap();
        assert_eq!(fabric_versions(list), ["26.4", "26.3"]);
        let a = fabric_artifact("26.4", "0.18.1", "1.1.0");
        assert!(a.url.ends_with("/loader/26.4/0.18.1/1.1.0/server/jar"));
    }

    #[test]
    fn paper_reads_its_families_and_latest_build() {
        let p: PaperProject = serde_json::from_str(
            r#"{"project":{"id":"paper"},"versions":{"26.4":["26.4.1","26.4"],"1.21":["1.21.11"]}}"#,
        )
        .unwrap();
        assert_eq!(paper_versions(p), ["26.4.1", "26.4"]);
        let b: PaperBuild = serde_json::from_str(
            r#"{"id":12,"channel":"STABLE","downloads":{"server:default":{"name":"paper-26.4-12.jar",
               "checksums":{"sha256":"ab12"},"size":1,"url":"https://fill-data.papermc.io/x.jar"}}}"#,
        )
        .unwrap();
        let a = paper_artifact(b).unwrap();
        assert_eq!(a.sha.as_deref(), Some("sha256:ab12"));
        assert_eq!(a.file_name, "server.jar");
    }

    #[test]
    fn pumpkin_picks_this_systems_build() {
        let r: Vec<GithubRelease> = serde_json::from_str(
            r#"[{"assets":[{"name":"pumpkin-X64-Windows.exe","browser_download_url":"w"},
                           {"name":"pumpkin-X64-Linux","browser_download_url":"l"},
                           {"name":"pumpkin-ARM64-macOS","browser_download_url":"m"}]}]"#,
        )
        .unwrap();
        assert_eq!(pumpkin_artifact(&r, "linux", "x86_64").unwrap().url, "l");
        assert_eq!(
            pumpkin_artifact(&r, "windows", "x86_64").unwrap().file_name,
            "pumpkin.exe"
        );
        assert_eq!(pumpkin_artifact(&r, "macos", "aarch64").unwrap().url, "m");
        assert!(pumpkin_artifact(&r, "linux", "aarch64").is_none());
    }
}
