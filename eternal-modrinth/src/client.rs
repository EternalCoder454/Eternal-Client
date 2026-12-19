// Eternal: Modrinth's HTTP side. One blocking client, a User-Agent that names
// only the client, the 300 requests a minute limit kept under, a backoff on
// 429, and downloads only from Modrinth's CDN over https. Every call blocks,
// so callers run them on a worker thread. GPL-3.0-or-later.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use reqwest::Url;
use serde::de::DeserializeOwned;

use super::api::{
    API_ENV, Category, DEFAULT_API, Kind, Project, SearchQuery, SearchResponse, UpdateResponse,
    Version, game_versions_param, update_body,
};

pub type Result<T> = std::result::Result<T, String>;

/// Every request gives up this soon.
pub const TIMEOUT: Duration = Duration::from_secs(15);
/// The only host files and images come from.
pub const CDN_HOST: &str = "cdn.modrinth.com";
/// Modrinth allows 300 requests a minute; stay under it.
const RATE_PER_MINUTE: usize = 240;
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_JSON_BYTES: u64 = 16 * 1024 * 1024;

/// What the harness set the API base to, over the environment's.
static OVERRIDE: Mutex<Option<String>> = Mutex::new(None);

/// Points the browser at `base` (a fixture server) for the rest of the run.
#[cfg(any(test, feature = "test-harness", feature = "test-util"))]
pub fn set_api_base(base: Option<String>) {
    *OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) =
        base.map(|b| b.trim_end_matches('/').to_owned());
}

/// The API's base URL, without a trailing slash.
pub fn api_base() -> String {
    if let Some(base) = OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return base;
    }
    match std::env::var(API_ENV) {
        Ok(v) if !v.trim().is_empty() => v.trim().trim_end_matches('/').to_owned(),
        _ => DEFAULT_API.to_owned(),
    }
}

/// `EternalClient/<version> (eternal-client)`: no name, no account.
pub fn user_agent() -> String {
    format!(
        "EternalClient/{} (eternal-client)",
        env!("CARGO_PKG_VERSION")
    )
}

/// A local fixture server is the one place plain http is allowed: when the API
/// base is overridden to a loopback address, that origin may serve downloads.
fn loopback_origin() -> Option<(String, u16)> {
    let url = Url::parse(&api_base()).ok()?;
    let host = url.host_str()?.to_owned();
    let loopback = host == "localhost" || host == "127.0.0.1" || host == "[::1]" || host == "::1";
    let port = url.port_or_known_default()?;
    (loopback && url.scheme() == "http").then_some((host, port))
}

/// Whether `url` may be fetched: https on the CDN, or the loopback fixture.
pub fn host_allowed(url: &Url) -> bool {
    if url.scheme() == "https" && url.host_str() == Some(CDN_HOST) && url.port().is_none() {
        return true;
    }
    if let Some((host, port)) = loopback_origin() {
        return url.scheme() == "http"
            && url.host_str() == Some(host.as_str())
            && url.port_or_known_default() == Some(port);
    }
    false
}

/// `url` parsed and checked against [`host_allowed`].
pub fn checked_url(url: &str) -> Result<Url> {
    let parsed = Url::parse(url).map_err(|e| format!("bad address: {e}"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("refusing an address with credentials".into());
    }
    if host_allowed(&parsed) {
        Ok(parsed)
    } else {
        Err(format!(
            "refusing {}: files come only from {CDN_HOST} over https",
            parsed.host_str().unwrap_or("that host")
        ))
    }
}

fn http() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        eternal_http::blocking_builder()
            .user_agent(user_agent())
            .connect_timeout(TIMEOUT)
            .timeout(TIMEOUT)
            // A redirect only to a host files may come from.
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() < 3
                    && (host_allowed(attempt.url()) || api_host(attempt.url()))
                {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .expect("the HTTP client builds")
    })
}

/// A client for big downloads: no total timeout, only a stall one.
pub fn download_client() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        eternal_http::blocking_builder()
            .user_agent(user_agent())
            .connect_timeout(TIMEOUT)
            // No read timeout on the blocking client: a long total one instead.
            .timeout(Duration::from_secs(30 * 60))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() < 3 && host_allowed(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .expect("the HTTP client builds")
    })
}

fn api_host(url: &Url) -> bool {
    Url::parse(&api_base())
        .is_ok_and(|b| b.host_str() == url.host_str() && b.scheme() == url.scheme())
}

/// Sliding one-minute window of request times.
fn throttle() {
    static WINDOW: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());
    loop {
        let wait = {
            let mut window = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            while window
                .front()
                .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60))
            {
                window.pop_front();
            }
            if window.len() < RATE_PER_MINUTE {
                window.push_back(now);
                return;
            }
            Duration::from_secs(60).saturating_sub(now.duration_since(window[0]))
        };
        std::thread::sleep(wait.max(Duration::from_millis(50)));
    }
}

/// How long to wait after a 429: its `Retry-After` seconds, else a doubling
/// guess, never more than 20 s.
pub fn backoff(retry_after: Option<&str>, attempt: u32) -> Duration {
    let secs = retry_after
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(2u64 << attempt.min(4));
    Duration::from_secs(secs.clamp(1, 20))
}

/// Sends the request `make` builds, waiting out a 429 up to three times.
fn send(
    make: impl Fn() -> reqwest::blocking::RequestBuilder,
) -> Result<reqwest::blocking::Response> {
    let mut attempt = 0;
    loop {
        throttle();
        let response = make().send().map_err(|e| describe(&e))?;
        if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt < 3 {
            let after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok());
            let wait = backoff(after, attempt);
            tracing::info!("Modrinth is rate limiting; waiting {wait:?}");
            std::thread::sleep(wait);
            attempt += 1;
            continue;
        }
        if !response.status().is_success() {
            return Err(match response.status().as_u16() {
                429 => "Modrinth is rate limiting requests; try again in a minute".to_owned(),
                code => format!("Modrinth answered {code}"),
            });
        }
        return Ok(response);
    }
}

fn describe(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "Timed out reaching Modrinth".to_owned()
    } else if e.is_connect() {
        "Couldn't reach Modrinth".to_owned()
    } else {
        format!("Network error: {e}")
    }
}

/// Reads at most `max` bytes of a body.
pub fn read_capped(mut response: reqwest::blocking::Response, max: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    if response.content_length().is_some_and(|n| n > max) {
        return Err("the response is too large".into());
    }
    let mut out = Vec::new();
    (&mut response)
        .take(max + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("Network error: {e}"))?;
    if out.len() as u64 > max {
        return Err("the response is too large".into());
    }
    Ok(out)
}

fn get_json<T: DeserializeOwned>(path: &str, params: &[(&str, String)]) -> Result<T> {
    let url = format!("{}{path}", api_base());
    let url = Url::parse_with_params(&url, params).map_err(|e| format!("bad address: {e}"))?;
    let response = send(|| http().get(url.clone()))?;
    let body = read_capped(response, MAX_JSON_BYTES)?;
    serde_json::from_slice(&body).map_err(|e| format!("Unexpected answer from Modrinth: {e}"))
}

pub fn search(query: &SearchQuery) -> Result<SearchResponse> {
    get_json("/v2/search", &query.params())
}

/// Eternal: a search with facets the pack screens don't build, such as the
/// singleplayer server's add-ons (`project_type:mod`, `server_side:...`).
pub fn search_params(params: &[(&str, String)]) -> Result<SearchResponse> {
    get_json("/v2/search", params)
}

/// Eternal: a project's versions for one game version and loader, newest
/// first.
pub fn versions_for(id: &str, game_version: &str, loader: &str) -> Result<Vec<Version>> {
    let params = [
        ("game_versions", game_versions_param(game_version)),
        (
            "loaders",
            serde_json::to_string(&[loader]).unwrap_or_default(),
        ),
    ];
    get_json(
        &format!("/v2/project/{}/version", path_segment(id)),
        &params,
    )
}

pub fn project(id: &str) -> Result<Project> {
    get_json(&format!("/v2/project/{}", path_segment(id)), &[])
}

/// A project's versions, newest first; `game_version` limits them to one.
pub fn versions(id: &str, game_version: Option<&str>) -> Result<Vec<Version>> {
    versions_of(id, game_version, &[])
}

/// Eternal: [`versions`] limited to `loaders` too when it names any, so a
/// server mod lists only its Fabric builds.
pub fn versions_of(id: &str, game_version: Option<&str>, loaders: &[&str]) -> Result<Vec<Version>> {
    let mut params = Vec::new();
    if let Some(v) = game_version {
        params.push(("game_versions", game_versions_param(v)));
    }
    if !loaders.is_empty() {
        params.push((
            "loaders",
            serde_json::to_string(loaders).unwrap_or_default(),
        ));
    }
    get_json(
        &format!("/v2/project/{}/version", path_segment(id)),
        &params,
    )
}

pub fn categories(kind: Kind) -> Result<Vec<Category>> {
    let all: Vec<Category> = get_json("/v2/tag/category", &[])?;
    Ok(all
        .into_iter()
        // Eternal: plugins share the mod categories on Modrinth.
        .filter(|c| {
            c.project_type == kind.project_type()
                || (kind == Kind::ServerPlugin && c.project_type == "mod")
        })
        .collect())
}

/// For each of `hashes` (sha1) Modrinth knows, the newest version for
/// `game_version`, keyed by hash.
pub fn check_updates(
    hashes: &[String],
    kind: Kind,
    game_version: &str,
) -> Result<HashMap<String, Version>> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }
    let url = format!("{}/v2/version_files/update", api_base());
    let body = update_body(hashes, kind, game_version);
    let response = send(|| http().post(&url).json(&body))?;
    let bytes = read_capped(response, MAX_JSON_BYTES)?;
    let parsed: UpdateResponse = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Unexpected answer from Modrinth: {e}"))?;
    Ok(parsed)
}

/// An image's bytes from the CDN.
pub fn fetch_image(url: &str) -> Result<Vec<u8>> {
    let url = checked_url(url)?;
    let response = send(|| http().get(url.clone()))?;
    read_capped(response, MAX_IMAGE_BYTES)
}

/// An id or slug as one path segment.
fn path_segment(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect()
}

/// An image decoded and scaled to fit a `cell`-pixel square, centred on a
/// transparent square: RGBA with its side.
pub fn decode_thumbnail(bytes: &[u8], cell: u32) -> Result<(Vec<u8>, u32)> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| format!("bad image: {e}"))?;
    // Eternal: a small pixel-art icon grows with whole pixels, not blurred;
    // a large picture shrinks with a sharp filter.
    let filter = if img.width().max(img.height()) < cell {
        image::imageops::FilterType::Nearest
    } else {
        image::imageops::FilterType::CatmullRom
    };
    let small = img.resize(cell, cell, filter).to_rgba8();
    let mut canvas = image::RgbaImage::new(cell, cell);
    let dx = (cell - small.width()) / 2;
    let dy = (cell - small.height()) / 2;
    image::imageops::replace(&mut canvas, &small, i64::from(dx), i64::from(dy));
    Ok((canvas.into_raw(), cell))
}

/// The API override is process-wide, so tests that set it share a lock.
#[cfg(any(test, feature = "test-util"))]
pub static BASE_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn only_the_cdn_over_https_is_allowed() {
        let _g = BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_api_base(None);
        assert!(host_allowed(&url("https://cdn.modrinth.com/data/a/b.zip")));
        assert!(!host_allowed(&url("http://cdn.modrinth.com/data/a/b.zip")));
        assert!(!host_allowed(&url(
            "https://cdn.modrinth.com.evil.example/b.zip"
        )));
        assert!(!host_allowed(&url("https://evil.example/cdn.modrinth.com")));
        assert!(!host_allowed(&url("https://cdn.modrinth.com:8443/b.zip")));
        assert!(!host_allowed(&url("https://api.modrinth.com/v2/x")));
        assert!(!host_allowed(&url("http://127.0.0.1:9/x")));
        assert!(!host_allowed(&url("file:///etc/passwd")));
        assert!(checked_url("https://user:pw@cdn.modrinth.com/x").is_err());
        assert!(checked_url("not a url").is_err());
    }

    #[test]
    fn a_loopback_fixture_base_allows_only_its_own_origin() {
        let _g = BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_api_base(Some("http://127.0.0.1:4555/".into()));
        assert_eq!(api_base(), "http://127.0.0.1:4555");
        assert!(host_allowed(&url("http://127.0.0.1:4555/files/a.zip")));
        assert!(!host_allowed(&url("http://127.0.0.1:4556/files/a.zip")));
        assert!(!host_allowed(&url("http://localhost:4555/files/a.zip")));
        set_api_base(Some("https://example.com".into()));
        assert!(!host_allowed(&url("https://example.com/a.zip")));
        set_api_base(None);
    }

    #[test]
    fn the_user_agent_names_only_the_client() {
        let ua = user_agent();
        assert!(ua.starts_with("EternalClient/"));
        assert!(ua.ends_with(" (eternal-client)"));
    }

    #[test]
    fn backoff_follows_retry_after_within_bounds() {
        assert_eq!(backoff(Some("7"), 0), Duration::from_secs(7));
        assert_eq!(backoff(Some("999"), 0), Duration::from_secs(20));
        assert_eq!(backoff(None, 0), Duration::from_secs(2));
        assert_eq!(backoff(None, 2), Duration::from_secs(8));
        assert_eq!(backoff(Some("junk"), 1), Duration::from_secs(4));
    }

    #[test]
    fn path_segments_drop_separators() {
        assert_eq!(path_segment("../a/b?c"), "..abc");
        assert_eq!(path_segment("AANobbMI"), "AANobbMI");
    }

    #[test]
    fn thumbnails_fit_and_centre() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(40, 20, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (rgba, side) = decode_thumbnail(&png, 64).unwrap();
        assert_eq!(side, 64);
        assert_eq!(rgba.len(), 64 * 64 * 4);
        // Letterboxed: the top row is clear, the middle is red.
        assert_eq!(rgba[3], 0);
        assert_eq!(
            &rgba[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4],
            &[255, 0, 0, 255]
        );
        assert!(decode_thumbnail(b"not an image", 64).is_err());
    }

    /// One manual look at the real API; run it by hand, rarely:
    /// `cargo test -p pomme-client --lib real_modrinth_smoke -- --ignored`.
    #[test]
    #[ignore = "reaches the real Modrinth"]
    fn real_modrinth_smoke() {
        let _g = BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_api_base(None);
        let query = SearchQuery {
            kind: Kind::ResourcePack,
            text: "faithful".into(),
            sort: crate::api::Sort::Downloads,
            categories: Vec::new(),
            game_version: None,
            offset: 0,
        };
        let found = search(&query).unwrap();
        assert!(!found.hits.is_empty());
        let id = &found.hits[0].project_id;
        assert!(!project(id).unwrap().id.is_empty());
        assert!(!versions(id, None).unwrap().is_empty());
        assert!(!categories(Kind::Shader).unwrap().is_empty());
    }
}
