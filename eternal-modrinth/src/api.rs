// Eternal: Modrinth API v2 types and request shapes. GPL-3.0-or-later.

use std::collections::HashMap;

use serde::Deserialize;

/// Where the API is unless [`API_ENV`] or the harness says otherwise.
pub const DEFAULT_API: &str = "https://api.modrinth.com";
/// Points the browser at another API, such as a local fixture server.
pub const API_ENV: &str = "ETERNAL_MODRINTH_API";
/// Search results per page.
pub const PAGE_SIZE: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    ResourcePack,
    Shader,
    /// Eternal: server-side Fabric mods for a singleplayer world's server.
    ServerMod,
    /// Eternal: Paper plugins for a singleplayer world's server.
    ServerPlugin,
}

impl Kind {
    /// Modrinth's `project_type`.
    pub fn project_type(self) -> &'static str {
        match self {
            Self::ResourcePack => "resourcepack",
            Self::Shader => "shader",
            Self::ServerMod => "mod",
            Self::ServerPlugin => "plugin",
        }
    }

    /// Eternal: a world server's add-ons, not the game's own packs.
    pub fn is_server(self) -> bool {
        matches!(self, Self::ServerMod | Self::ServerPlugin)
    }

    /// Eternal: what a search of this kind always narrows to besides the
    /// type: the loader, and for mods, ones that run on a server and that a
    /// vanilla client can join without.
    pub fn extra_facets(self) -> Vec<Vec<String>> {
        match self {
            Self::ResourcePack | Self::Shader => Vec::new(),
            Self::ServerMod => vec![
                vec!["categories:fabric".into()],
                vec!["server_side:required".into(), "server_side:optional".into()],
                vec![
                    "client_side:optional".into(),
                    "client_side:unsupported".into(),
                ],
            ],
            Self::ServerPlugin => vec![vec!["categories:paper".into()]],
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::ResourcePack => "Resource Packs",
            Self::Shader => "Shader Packs",
            Self::ServerMod => "Server Mods",
            Self::ServerPlugin => "Server Plugins",
        }
    }

    /// The loaders a version of this kind lists, for the update check.
    pub fn loaders(self) -> &'static [&'static str] {
        match self {
            Self::ResourcePack => &["minecraft"],
            Self::Shader => &["optifine", "iris", "canvas", "vanilla"],
            Self::ServerMod => &["fabric"],
            Self::ServerPlugin => &["paper"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sort {
    Relevance,
    Downloads,
    Follows,
    Newest,
    Updated,
}

impl Sort {
    pub const ALL: [Self; 5] = [
        Self::Relevance,
        Self::Downloads,
        Self::Follows,
        Self::Newest,
        Self::Updated,
    ];

    /// Modrinth's `index` value.
    pub fn index(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::Downloads => "downloads",
            Self::Follows => "follows",
            Self::Newest => "newest",
            Self::Updated => "updated",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Relevance => "Relevance",
            Self::Downloads => "Downloads",
            Self::Follows => "Follows",
            Self::Newest => "Newest",
            Self::Updated => "Updated",
        }
    }

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

/// What one search asks for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SearchQuery {
    pub kind: Kind,
    pub text: String,
    pub sort: Sort,
    pub categories: Vec<String>,
    /// A game version to filter to; `None` for every version.
    pub game_version: Option<String>,
    pub offset: u32,
}

impl SearchQuery {
    /// The `facets` parameter: groups are ANDed, entries within one ORed.
    /// Each chosen category is its own group, so chips narrow the result.
    pub fn facets(&self) -> String {
        let mut groups: Vec<Vec<String>> =
            vec![vec![format!("project_type:{}", self.kind.project_type())]];
        groups.extend(self.kind.extra_facets());
        if let Some(version) = &self.game_version {
            groups.push(vec![format!("versions:{version}")]);
        }
        for category in &self.categories {
            groups.push(vec![format!("categories:{category}")]);
        }
        serde_json::to_string(&groups).unwrap_or_default()
    }

    /// The query string pairs, before percent-encoding.
    pub fn params(&self) -> Vec<(&'static str, String)> {
        let mut params = vec![
            ("facets", self.facets()),
            ("index", self.sort.index().to_owned()),
            ("limit", PAGE_SIZE.to_string()),
            ("offset", self.offset.to_string()),
        ];
        let text = self.text.trim();
        if !text.is_empty() {
            params.push(("query", text.to_owned()));
        }
        params
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct SearchResponse {
    pub hits: Vec<Hit>,
    #[serde(default)]
    pub total_hits: u32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Hit {
    pub project_id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub follows: u64,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub categories: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GalleryImage {
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Project {
    pub id: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub gallery: Vec<GalleryImage>,
}

impl Project {
    /// The project's page on modrinth.com.
    pub fn page_url(&self, kind: Kind) -> String {
        let slug = if self.slug.is_empty() {
            &self.id
        } else {
            &self.slug
        };
        format!("https://modrinth.com/{}/{slug}", kind.project_type())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Hashes {
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub sha512: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct VersionFile {
    pub hashes: Hashes,
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Version {
    pub id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub version_type: String,
    #[serde(default)]
    pub date_published: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub files: Vec<VersionFile>,
    /// Eternal: what it needs installed with it.
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
}

/// A version's dependency: a project, or one version of it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Dependency {
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub version_id: Option<String>,
    /// `required`, `optional`, `incompatible` or `embedded`.
    #[serde(default)]
    pub dependency_type: String,
}

impl Dependency {
    /// Whether it has to be installed for the version to work.
    pub fn required(&self) -> bool {
        self.dependency_type == "required"
    }
}

impl Version {
    /// The file marked primary, else the first.
    pub fn primary_file(&self) -> Option<&VersionFile> {
        self.files
            .iter()
            .find(|f| f.primary)
            .or_else(|| self.files.first())
    }

    /// Whether some file of this version has this sha1.
    pub fn has_sha1(&self, sha1: &str) -> bool {
        self.files.iter().any(|f| {
            f.hashes
                .sha1
                .as_deref()
                .is_some_and(|h| h.eq_ignore_ascii_case(sha1))
        })
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Category {
    pub name: String,
    pub project_type: String,
    /// Eternal: the group Modrinth files it under (`categories`,
    /// `features`, `resolutions`, `performance impact`); the filter panel
    /// shows each group under its own heading.
    #[serde(default)]
    pub header: String,
}

/// `POST /v2/version_files/update` answers with the newest version for each
/// hash it knows, keyed by that hash.
pub type UpdateResponse = HashMap<String, Version>;

/// The body of `POST /v2/version_files/update`.
pub fn update_body(hashes: &[String], kind: Kind, game_version: &str) -> serde_json::Value {
    serde_json::json!({
        "hashes": hashes,
        "algorithm": "sha1",
        "loaders": kind.loaders(),
        "game_versions": [game_version],
    })
}

/// The `game_versions` parameter of the version list: a JSON array.
pub fn game_versions_param(game_version: &str) -> String {
    serde_json::to_string(&[game_version]).unwrap_or_default()
}

/// A count as 1.2K or 3.4M.
pub fn short_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}K", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

/// What a local pack file is on Modrinth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub project_id: String,
    /// The pack file's name in its folder.
    pub file_name: String,
    /// The newest version, when it isn't the file on disk.
    pub update: Option<Version>,
}

#[cfg(test)]
pub mod samples {
    pub const SEARCH: &str = r#"{"hits":[{"project_id":"AANobbMI","project_type":"resourcepack","slug":"faithful-32x","author":"Faithful","title":"Faithful 32x","description":"The classic look, doubled.","categories":["16x","vanilla-like"],"display_categories":["vanilla-like"],"versions":["1.20.4","26.4"],"downloads":1234567,"follows":4321,"icon_url":"https://cdn.modrinth.com/data/AANobbMI/icon.png","date_created":"2022-01-01T00:00:00Z","date_modified":"2026-02-02T00:00:00Z","latest_version":"26.4","license":"mit","client_side":"required","server_side":"unsupported","gallery":[],"featured_gallery":null,"color":123},{"project_id":"zzz","slug":"x","title":"No Icon","description":"d","author":"a","downloads":5,"follows":0,"icon_url":null,"categories":[]}],"offset":0,"limit":20,"total_hits":2}"#;
    pub const PROJECT: &str = r##"{"id":"AANobbMI","slug":"faithful-32x","project_type":"resourcepack","team":"t","title":"Faithful 32x","description":"The classic look, doubled.","body":"# Faithful\n\nSome **bold** text.","icon_url":"https://cdn.modrinth.com/data/AANobbMI/icon.png","downloads":1234567,"followers":4321,"categories":["vanilla-like"],"gallery":[{"url":"https://cdn.modrinth.com/data/AANobbMI/images/a.png","featured":true,"title":"Spawn","description":null,"created":"2022-01-01T00:00:00Z","ordering":0}],"license":{"id":"MIT","name":"MIT","url":null}}"##;
    pub const VERSIONS: &str = r#"[{"id":"v2","project_id":"AANobbMI","name":"26.4 build","version_number":"2.0","game_versions":["26.4"],"loaders":["minecraft"],"version_type":"release","date_published":"2026-02-02T00:00:00Z","downloads":10,"files":[{"hashes":{"sha1":"aa","sha512":"bb"},"url":"https://cdn.modrinth.com/data/AANobbMI/versions/v2/Faithful.zip","filename":"Faithful.zip","primary":true,"size":1024,"file_type":null}],"dependencies":[],"changelog":null,"featured":true,"status":"listed"}]"#;
    pub const UPDATE: &str = r#"{"deadbeef":{"id":"v2","project_id":"AANobbMI","name":"26.4 build","version_number":"2.0","game_versions":["26.4"],"loaders":["minecraft"],"version_type":"release","date_published":"2026-02-02T00:00:00Z","downloads":10,"files":[{"hashes":{"sha1":"aa","sha512":"bb"},"url":"https://cdn.modrinth.com/data/AANobbMI/versions/v2/Faithful.zip","filename":"Faithful.zip","primary":true,"size":1024}]}}"#;
    pub const CATEGORIES: &str = r#"[{"icon":"<svg/>","name":"vanilla-like","project_type":"resourcepack","header":"categories"},{"icon":"<svg/>","name":"fantasy","project_type":"shader","header":"categories"}]"#;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query() -> SearchQuery {
        SearchQuery {
            kind: Kind::ResourcePack,
            text: " cute ".into(),
            sort: Sort::Downloads,
            categories: vec!["fantasy".into(), "16x".into()],
            game_version: Some("26.4".into()),
            offset: 40,
        }
    }

    #[test]
    fn facets_and_the_type_version_and_each_category() {
        assert_eq!(
            query().facets(),
            r#"[["project_type:resourcepack"],["versions:26.4"],["categories:fantasy"],["categories:16x"]]"#
        );
    }

    #[test]
    fn facets_leave_the_version_out_for_all_versions() {
        let mut q = query();
        q.kind = Kind::Shader;
        q.game_version = None;
        q.categories.clear();
        assert_eq!(q.facets(), r#"[["project_type:shader"]]"#);
    }

    #[test]
    fn params_trim_the_text_and_page() {
        let params = query().params();
        assert!(params.contains(&("query", "cute".to_owned())));
        assert!(params.contains(&("index", "downloads".to_owned())));
        assert!(params.contains(&("offset", "40".to_owned())));
        let mut q = query();
        q.text = "  ".into();
        assert!(q.params().iter().all(|(k, _)| *k != "query"));
    }

    #[test]
    fn parses_a_search_response() {
        let r: SearchResponse = serde_json::from_str(samples::SEARCH).unwrap();
        assert_eq!(r.total_hits, 2);
        assert_eq!(r.hits[0].title, "Faithful 32x");
        assert_eq!(r.hits[0].downloads, 1_234_567);
        assert_eq!(r.hits[1].icon_url, None);
    }

    #[test]
    fn parses_a_project() {
        let p: Project = serde_json::from_str(samples::PROJECT).unwrap();
        assert_eq!(p.gallery.len(), 1);
        assert_eq!(p.gallery[0].title.as_deref(), Some("Spawn"));
        assert_eq!(
            p.page_url(Kind::ResourcePack),
            "https://modrinth.com/resourcepack/faithful-32x"
        );
    }

    #[test]
    fn parses_versions_and_picks_the_primary_file() {
        let v: Vec<Version> = serde_json::from_str(samples::VERSIONS).unwrap();
        let file = v[0].primary_file().unwrap();
        assert_eq!(file.filename, "Faithful.zip");
        assert_eq!(file.hashes.sha512.as_deref(), Some("bb"));
        assert!(v[0].has_sha1("AA"));
        assert!(!v[0].has_sha1("cc"));
    }

    #[test]
    fn parses_an_update_response() {
        let r: UpdateResponse = serde_json::from_str(samples::UPDATE).unwrap();
        assert_eq!(r["deadbeef"].project_id, "AANobbMI");
    }

    #[test]
    fn parses_categories() {
        let c: Vec<Category> = serde_json::from_str(samples::CATEGORIES).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[1].project_type, "shader");
    }

    #[test]
    fn update_body_names_the_hashes_and_version() {
        let b = update_body(&["ab".into()], Kind::ResourcePack, "26.4");
        assert_eq!(b["algorithm"], "sha1");
        assert_eq!(b["game_versions"][0], "26.4");
        assert_eq!(b["loaders"][0], "minecraft");
        assert_eq!(game_versions_param("26.4"), r#"["26.4"]"#);
    }

    #[test]
    fn counts_are_short() {
        assert_eq!(short_count(999), "999");
        assert_eq!(short_count(1_500), "1.5K");
        assert_eq!(short_count(2_000_000), "2.0M");
    }
}
