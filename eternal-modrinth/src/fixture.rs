// Eternal: a tiny stand-in for api.modrinth.com and its CDN on 127.0.0.1, for
// tests, so nothing reaches the real service. It serves a small catalog in
// the shape of the real API's answers, packs it zips itself, and generated
// icons. GPL-3.0-or-later.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use sha1::Digest as _;

use super::api::Kind;

struct Proj {
    id: &'static str,
    slug: &'static str,
    title: &'static str,
    author: &'static str,
    description: &'static str,
    kind: Kind,
    categories: &'static [&'static str],
    downloads: u64,
    color: [u8; 3],
}

const CATALOG: &[Proj] = &[
    Proj {
        id: "fixpastel",
        slug: "fixture-pastel",
        title: "Fixture Pastel",
        author: "Pixel Pat",
        description: "Soft pastel blocks for a calm world.",
        kind: Kind::ResourcePack,
        categories: &["cartoon", "16x"],
        downloads: 2_345_678,
        color: [240, 170, 200],
    },
    Proj {
        id: "fixgothic",
        slug: "fixture-gothic",
        title: "Fixture Gothic",
        author: "Dark Dana",
        description: "Moody stone and iron, a castle in every build.",
        kind: Kind::ResourcePack,
        categories: &["medieval", "32x"],
        downloads: 987_654,
        color: [60, 50, 80],
    },
    Proj {
        id: "fixmeadow",
        slug: "fixture-meadow",
        title: "Fixture Meadow",
        author: "Green Gus",
        description: "Lush grass and flowers with a hand-painted feel.",
        kind: Kind::ResourcePack,
        categories: &["vanilla-like", "16x"],
        downloads: 456_789,
        color: [90, 180, 80],
    },
    Proj {
        id: "fixsand",
        slug: "fixture-sand",
        title: "Fixture Sand",
        author: "Dune Dee",
        description: "Warm desert tones.",
        kind: Kind::ResourcePack,
        categories: &["16x"],
        downloads: 12_345,
        color: [220, 200, 140],
    },
    Proj {
        id: "fixocean",
        slug: "fixture-ocean",
        title: "Fixture Ocean",
        author: "Wave Wes",
        description: "Clear blues for the seas.",
        kind: Kind::ResourcePack,
        categories: &["16x", "cartoon"],
        downloads: 1_234,
        color: [60, 120, 220],
    },
    Proj {
        id: "fixglow",
        slug: "fixture-glow",
        title: "Fixture Glow Shaders",
        author: "Bloom Bo",
        description: "Soft bloom and warm light.",
        kind: Kind::Shader,
        categories: &["cartoon", "low"],
        downloads: 3_000_000,
        color: [255, 200, 90],
    },
    Proj {
        id: "fixreal",
        slug: "fixture-realism",
        title: "Fixture Realism",
        author: "Ray Rae",
        description: "Realistic water and sky.",
        kind: Kind::Shader,
        categories: &["realistic", "high"],
        downloads: 700_000,
        color: [90, 140, 200],
    },
    // Eternal: a server-side Fabric mod, for a world's Server Mods.
    Proj {
        id: "fixspeed",
        slug: "fixture-speed",
        title: "Fixture Speed",
        author: "Tick Tam",
        description: "Faster ticks on the server.",
        kind: Kind::ServerMod,
        categories: &["fabric", "optimization"],
        downloads: 5_000_000,
        color: [120, 200, 120],
    },
];

fn proj(id: &str) -> Option<&'static Proj> {
    CATALOG.iter().find(|p| p.id == id || p.slug == id)
}

/// The zip a version's file holds: a `pack.mcmeta` and a tinted `pack.png`.
pub fn pack_zip(p: &Proj2, version: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("pack.mcmeta", opts).unwrap();
    let meta = json!({"pack": {"pack_format": 64, "min_format": 64, "max_format": 99, "supported_formats": {"min_inclusive": 64, "max_inclusive": 99}, "description": format!("{} {version}", p.title)}});
    zip.write_all(meta.to_string().as_bytes()).unwrap();
    zip.start_file("pack.png", opts).unwrap();
    zip.write_all(&png(p.color, 64)).unwrap();
    zip.finish().unwrap().into_inner()
}

/// What `pack_zip` needs of a project.
pub struct Proj2 {
    pub title: &'static str,
    pub color: [u8; 3],
}

fn png(color: [u8; 3], side: u32) -> Vec<u8> {
    let mut img = image::RgbaImage::new(side, side);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let shade = if (x / 8 + y / 8) % 2 == 0 { 1.0 } else { 0.8 };
        *px = image::Rgba([
            (f32::from(color[0]) * shade) as u8,
            (f32::from(color[1]) * shade) as u8,
            (f32::from(color[2]) * shade) as u8,
            255,
        ]);
    }
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn gallery_png(color: [u8; 3]) -> Vec<u8> {
    // 16:9, so the letterboxed thumbnail is visible.
    let mut img = image::RgbaImage::new(320, 180);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let t = x as f32 / 320.0;
        *px = image::Rgba([
            (f32::from(color[0]) * (0.4 + 0.6 * t)) as u8,
            (f32::from(color[1]) * (0.4 + 0.6 * (y as f32 / 180.0))) as u8,
            color[2],
            255,
        ]);
    }
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The version ids and the game version each lists, newest first.
fn versions_of(p: &Proj) -> [(String, &'static str, &'static str); 2] {
    [
        (format!("{}-v2", p.id), "26.4", "2.0"),
        (format!("{}-v1", p.id), "26.3", "1.0"),
    ]
}

fn file_name(p: &Proj, number: &str) -> String {
    format!("{}-{number}.zip", p.title.replace(' ', "-"))
}

/// The sha1 a fixture version's file has, for tests that place one locally.
pub fn sha1_of_version(project: &str, number: &str) -> String {
    let p = proj(project).expect("a fixture project");
    hex(&sha1::Sha1::digest(pack_zip(
        &Proj2 {
            title: p.title,
            color: p.color,
        },
        number,
    )))
}

#[cfg(any(test, feature = "test-util"))]
pub fn zip_bytes(project: &str, number: &str) -> Vec<u8> {
    let p = proj(project).expect("a fixture project");
    pack_zip(
        &Proj2 {
            title: p.title,
            color: p.color,
        },
        number,
    )
}

/// A running fixture. Dropping it stops the server.
pub struct Fixture {
    pub base: String,
    stop: Arc<AtomicBool>,
    /// Downloads of pack files served so far.
    #[allow(dead_code)]
    pub downloads: Arc<AtomicUsize>,
}

impl Fixture {
    pub fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("the fixture binds");
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let stop = Arc::new(AtomicBool::new(false));
        let downloads = Arc::new(AtomicUsize::new(0));
        let (stopped, counter, origin) = (stop.clone(), downloads.clone(), base.clone());
        std::thread::Builder::new()
            .name("modrinth-fixture".into())
            .spawn(move || {
                while !stopped.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let (counter, origin) = (counter.clone(), origin.clone());
                            std::thread::spawn(move || {
                                let _ = serve(stream, &origin, &counter);
                            });
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(10)),
                    }
                }
            })
            .expect("the fixture thread starts");
        Self {
            base,
            stop,
            downloads,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Deletes the packs an earlier run of the fixture installed from `dir`, so a
/// script that installs one starts from not having it.
#[cfg(feature = "test-harness")]
pub fn remove_stale_packs(dir: &std::path::Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("Fixture-") && (name.ends_with(".zip") || name.ends_with(".zip.part")) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The harness's fixture, kept running for the rest of the run.
#[cfg(feature = "test-harness")]
static GLOBAL: std::sync::Mutex<Option<Fixture>> = std::sync::Mutex::new(None);

/// The harness's `modrinth_api` option: `fixture` starts the local server
/// and points the browser at it, `""` goes back to the real API, anything
/// else is an API base to use as is.
#[cfg(feature = "test-harness")]
pub fn set_api_for_harness(value: &str) {
    let mut global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    match value {
        "" => {
            *global = None;
            super::client::set_api_base(None);
        }
        "fixture" => {
            let fixture = global.get_or_insert_with(Fixture::start);
            super::client::set_api_base(Some(fixture.base.clone()));
        }
        url => super::client::set_api_base(Some(url.to_owned())),
    }
}

fn serve(mut stream: TcpStream, origin: &str, downloads: &AtomicUsize) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut parts = request_line.split_whitespace();
    let (method, target) = (
        parts.next().unwrap_or("").to_owned(),
        parts.next().unwrap_or("/").to_owned(),
    );
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
        {
            length = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; length.min(1 << 20)];
    reader.read_exact(&mut body)?;
    let (status, content_type, payload) = route(&method, &target, &body, origin, downloads);
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    )?;
    stream.write_all(&payload)
}

fn json_ok(v: &Value) -> (&'static str, &'static str, Vec<u8>) {
    ("200 OK", "application/json", v.to_string().into_bytes())
}

fn not_found() -> (&'static str, &'static str, Vec<u8>) {
    (
        "404 Not Found",
        "application/json",
        br#"{"error":"not_found"}"#.to_vec(),
    )
}

fn project_json(p: &Proj, origin: &str) -> Value {
    json!({
        "id": p.id, "slug": p.slug, "project_type": p.kind.project_type(), "team": "t",
        "title": p.title, "description": p.description,
        "body": format!("# {}\n\n{}\n\n## Features\n\n- **Bold** colours and *soft* edges\n- Works with every block\n- Made for 26.4\n\nSee the [project page](https://modrinth.com/{}/{}) for more. Unlike the real thing, this one is only a test.\n\n> Fixture text, not a real pack.", p.title, p.description, p.kind.project_type(), p.slug),
        "icon_url": format!("{origin}/img/{}/icon.png", p.id),
        "downloads": p.downloads, "followers": p.downloads / 100,
        "categories": p.categories,
        "gallery": [
            {"url": format!("{origin}/img/{}/gallery0.png", p.id), "featured": true, "title": "Spawn", "description": null},
            {"url": format!("{origin}/img/{}/gallery1.png", p.id), "featured": false, "title": "Village", "description": null},
        ],
    })
}

fn version_json(p: &Proj, id: &str, game: &str, number: &str, origin: &str) -> Value {
    let zip = pack_zip(
        &Proj2 {
            title: p.title,
            color: p.color,
        },
        number,
    );
    let name = file_name(p, number);
    json!({
        "id": id, "project_id": p.id, "name": format!("{} {number}", p.title),
        "version_number": number, "game_versions": [game],
        "loaders": p.kind.loaders().iter().take(1).collect::<Vec<_>>(),
        "version_type": "release", "date_published": "2026-03-01T00:00:00Z", "downloads": 100,
        "files": [{
            "hashes": {"sha1": hex(&sha1::Sha1::digest(&zip)), "sha512": hex(&sha2::Sha512::digest(&zip))},
            "url": format!("{origin}/files/{}/{name}", p.id),
            "filename": name, "primary": true, "size": zip.len(),
        }],
    })
}

fn route(
    method: &str,
    target: &str,
    body: &[u8],
    origin: &str,
    downloads: &AtomicUsize,
) -> (&'static str, &'static str, Vec<u8>) {
    let Ok(url) = reqwest::Url::parse(&format!("{origin}{target}")) else {
        return not_found();
    };
    let query: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let q = |name: &str| {
        query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };
    let segs: Vec<&str> = url.path().trim_matches('/').split('/').collect();
    match (method, segs.as_slice()) {
        ("GET", ["v2", "tag", "category"]) => {
            let mut out = Vec::new();
            for (name, ty) in [
                ("cartoon", "resourcepack"),
                ("medieval", "resourcepack"),
                ("vanilla-like", "resourcepack"),
                ("16x", "resourcepack"),
                ("32x", "resourcepack"),
                ("cartoon", "shader"),
                ("realistic", "shader"),
                ("low", "shader"),
                ("high", "shader"),
                ("optimization", "mod"),
                ("utility", "mod"),
            ] {
                out.push(json!({"icon": "<svg/>", "name": name, "project_type": ty, "header": "categories"}));
            }
            // Modrinth files resolutions under their own heading.
            for name in ["16x", "32x"] {
                out.retain(|c| !(c["name"] == name && c["project_type"] == "resourcepack"));
                out.push(json!({"icon": "<svg/>", "name": name, "project_type": "resourcepack", "header": "resolutions"}));
            }
            json_ok(&Value::Array(out))
        }
        ("GET", ["v2", "search"]) => {
            let facets: Vec<Vec<String>> = q("facets")
                .and_then(|f| serde_json::from_str(&f).ok())
                .unwrap_or_default();
            let wants: Vec<&str> = facets.iter().flatten().map(String::as_str).collect();
            let ty = wants.iter().find_map(|f| f.strip_prefix("project_type:"));
            let cats: Vec<&str> = wants
                .iter()
                .filter_map(|f| f.strip_prefix("categories:"))
                .collect();
            let text = q("query").unwrap_or_default().to_lowercase();
            let mut hits: Vec<&Proj> = CATALOG
                .iter()
                .filter(|p| ty.is_none_or(|t| p.kind.project_type() == t))
                .filter(|p| cats.iter().all(|c| p.categories.contains(c)))
                .filter(|p| {
                    text.is_empty()
                        || p.title.to_lowercase().contains(&text)
                        || p.description.to_lowercase().contains(&text)
                })
                .collect();
            match q("index").as_deref() {
                Some("newest" | "updated") => hits.reverse(),
                _ => hits.sort_by_key(|p| std::cmp::Reverse(p.downloads)),
            }
            let total = hits.len();
            let offset = q("offset").and_then(|o| o.parse().ok()).unwrap_or(0usize);
            let limit = q("limit").and_then(|o| o.parse().ok()).unwrap_or(20usize);
            let page: Vec<Value> = hits
                .iter()
                .skip(offset)
                .take(limit)
                .map(|p| json!({
                    "project_id": p.id, "slug": p.slug, "title": p.title, "description": p.description,
                    "author": p.author, "downloads": p.downloads, "follows": p.downloads / 100,
                    "icon_url": format!("{origin}/img/{}/icon.png", p.id), "categories": p.categories,
                    "project_type": p.kind.project_type(),
                }))
                .collect();
            json_ok(&json!({"hits": page, "offset": offset, "limit": limit, "total_hits": total}))
        }
        ("GET", ["v2", "project", id]) => {
            proj(id).map_or_else(not_found, |p| json_ok(&project_json(p, origin)))
        }
        ("GET", ["v2", "project", id, "version"]) => {
            let Some(p) = proj(id) else {
                return not_found();
            };
            let only =
                q("game_versions").and_then(|g| serde_json::from_str::<Vec<String>>(&g).ok());
            let list: Vec<Value> = versions_of(p)
                .iter()
                .filter(|(_, game, _)| only.as_ref().is_none_or(|o| o.iter().any(|g| g == game)))
                .map(|(vid, game, number)| version_json(p, vid, game, number, origin))
                .collect();
            json_ok(&Value::Array(list))
        }
        ("POST", ["v2", "version_files", "update"]) => {
            let req: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
            let hashes: Vec<String> = req["hashes"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|h| h.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let mut out = serde_json::Map::new();
            for p in CATALOG {
                for (_, _, number) in versions_of(p) {
                    let h = sha1_of_version(p.id, number);
                    if hashes.contains(&h) {
                        let [(vid, game, num), _] = versions_of(p);
                        out.insert(h, version_json(p, &vid, game, num, origin));
                    }
                }
            }
            json_ok(&Value::Object(out))
        }
        ("GET", ["files", id, name]) => {
            let Some(p) = proj(id) else {
                return not_found();
            };
            for (_, _, number) in versions_of(p) {
                if file_name(p, number) == *name {
                    downloads.fetch_add(1, Ordering::Relaxed);
                    return (
                        "200 OK",
                        "application/zip",
                        pack_zip(
                            &Proj2 {
                                title: p.title,
                                color: p.color,
                            },
                            number,
                        ),
                    );
                }
            }
            not_found()
        }
        ("GET", ["img", id, name]) => {
            let Some(p) = proj(id) else {
                return not_found();
            };
            let bytes = if name.starts_with("gallery") {
                gallery_png(p.color)
            } else {
                png(p.color, 64)
            };
            ("200 OK", "image/png", bytes)
        }
        _ => not_found(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Kind, SearchQuery, Sort};
    use crate::client::{self, BASE_LOCK};
    use crate::install::{self, Progress};

    fn query(kind: Kind, text: &str, categories: &[&str]) -> SearchQuery {
        SearchQuery {
            kind,
            text: text.into(),
            sort: Sort::Downloads,
            categories: categories.iter().map(|c| (*c).to_owned()).collect(),
            game_version: Some("26.4".into()),
            offset: 0,
        }
    }

    #[test]
    fn the_client_talks_to_the_fixture_end_to_end() {
        let _g = BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::start();
        client::set_api_base(Some(fixture.base.clone()));

        let all = client::search(&query(Kind::ResourcePack, "", &[])).unwrap();
        assert_eq!(all.total_hits, 5);
        assert_eq!(all.hits[0].title, "Fixture Pastel");
        let shaders = client::search(&query(Kind::Shader, "", &[])).unwrap();
        assert_eq!(shaders.total_hits, 2);
        let found = client::search(&query(Kind::ResourcePack, "gothic", &[])).unwrap();
        assert_eq!(found.hits.len(), 1);
        let cat = client::search(&query(Kind::ResourcePack, "", &["32x"])).unwrap();
        assert_eq!(cat.hits[0].project_id, "fixgothic");

        let cats = client::categories(Kind::Shader).unwrap();
        assert!(cats.iter().all(|c| c.project_type == "shader") && !cats.is_empty());

        let project = client::project("fixpastel").unwrap();
        assert_eq!(project.gallery.len(), 2);
        let only = client::versions("fixpastel", Some("26.4")).unwrap();
        assert_eq!(only.len(), 1);
        assert_eq!(client::versions("fixpastel", None).unwrap().len(), 2);

        let icon =
            client::fetch_image(&format!("{}/img/fixpastel/icon.png", fixture.base)).unwrap();
        assert_eq!(client::decode_thumbnail(&icon, 64).unwrap().1, 64);
        assert!(client::fetch_image("https://evil.example/a.png").is_err());

        // Install the old version, check it, and see the update for it.
        let old = client::versions("fixpastel", None).unwrap().pop().unwrap();
        let dir = std::env::temp_dir().join(format!("eternal-modrinth-fix-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dest = install::download(
            old.primary_file().unwrap(),
            &dir,
            &std::sync::Arc::new(Progress::default()),
        )
        .unwrap();
        assert!(dest.exists());
        assert_eq!(fixture.downloads.load(Ordering::Relaxed), 1);
        let hashes = crate::hashes::hash_folder(&dir);
        assert_eq!(hashes.len(), 1);
        let updates =
            client::check_updates(&[hashes[0].1.clone()], Kind::ResourcePack, "26.4").unwrap();
        let newest = &updates[&hashes[0].1];
        assert_eq!(newest.project_id, "fixpastel");
        assert!(
            !newest.has_sha1(&hashes[0].1),
            "the file on disk is the old version"
        );

        // A tampered file is refused: serve v2's name with v1's hash.
        let mut bad = newest.primary_file().unwrap().clone();
        bad.hashes.sha512 = None;
        bad.hashes.sha1 = Some("0".repeat(40));
        let err =
            install::download(&bad, &dir, &std::sync::Arc::new(Progress::default())).unwrap_err();
        assert!(err.contains("checksum"), "{err}");
        assert!(!install::part_path(&dir.join(&bad.filename)).exists());

        client::set_api_base(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
