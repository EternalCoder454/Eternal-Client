//! Eternal: opt-in telemetry. Off by default; the first start asks once
//! (the menu's consent screen) and Settings > Telemetry changes it later.
//! Three parts, each on its own switch:
//!
//! - **Crash reports**: the reports `crash_report` writes, sent at the next
//!   start, with the player's names and home folder taken out ([`scrub`]).
//! - **Performance stats**: frame rate and frame times per session (from
//!   [`record_frame`], a few atomics per frame), memory, and the main graphics
//!   settings.
//! - **Hardware info**: OS, CPU, memory, GPU and driver, screen size; once per
//!   start.
//!
//! Every report carries an anonymous install id (a random UUID in
//! `telemetry-id`), never the account, its name, servers, worlds or chat.
//! Sending is fire and forget on a thread of its own and never holds up the
//! game. The endpoint: `POST {url}/v1/events` with an [`Envelope`] as
//! JSON; `ETERNAL_TELEMETRY_URL` overrides the URL, and tests and
//! test-harness builds ([`no_default_url`]) send nothing without it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Where reports go.
pub const DEFAULT_URL: &str = "https://telemetry.eterneon.net";
/// The envelope's format; bump when a field changes meaning.
pub const SCHEMA: u32 = 1;
/// The most of one crash report sent.
const MAX_CRASH_BYTES: usize = 256 * 1024;
/// Crash reports older than this aren't sent.
const MAX_CRASH_AGE: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// Names the crash reports already sent.
const SENT_FILE: &str = ".telemetry-sent";

/// What the player agreed to send. All off until they turn a part on.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct TelemetryOptions {
    /// The first-start question was answered.
    pub asked: bool,
    pub crash_reports: bool,
    pub performance: bool,
    pub hardware: bool,
}

impl TelemetryOptions {
    pub fn any(&self) -> bool {
        self.crash_reports || self.performance || self.hardware
    }
}

/// One report, as the server receives it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Envelope {
    pub schema: u32,
    /// Random per install; `telemetry-id` in the game directory.
    pub install_id: String,
    pub client_version: String,
    /// `release` or `debug`.
    pub build: String,
    pub os: String,
    pub arch: String,
    /// `crash`, `performance` or `hardware`.
    pub kind: String,
    /// Unix seconds.
    pub sent_at: u64,
    pub data: serde_json::Value,
}

/// The machine, for [`report_hardware`].
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Hardware {
    pub os_version: String,
    pub cpu: String,
    pub cpu_threads: u32,
    pub ram_mb: u64,
    pub gpu: String,
    pub gpu_vendor: String,
    pub gpu_driver: String,
    /// Dedicated video memory, if known.
    pub vram_mb: u64,
    pub display: [u32; 2],
    pub refresh_hz: u32,
}

/// A session's numbers, for [`report_performance`]; [`take_frames`] fills
/// the frame part.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Performance {
    pub minutes: f32,
    pub frames: u64,
    pub avg_fps: f32,
    /// The frame rate the slowest 1% of frames ran at.
    pub low1_fps: f32,
    pub peak_ram_mb: u64,
    pub resolution: [u32; 2],
    pub render_distance: u32,
    pub shader_pack: bool,
    pub distant_terrain: bool,
    /// `singleplayer`, `multiplayer` or `menu`; never a server or world name.
    pub mode: String,
}

static OPTIONS: RwLock<TelemetryOptions> = RwLock::new(TelemetryOptions {
    asked: false,
    crash_reports: false,
    performance: false,
    hardware: false,
});
static GAME_DIR: OnceLock<PathBuf> = OnceLock::new();
/// Set by test-harness builds: only `ETERNAL_TELEMETRY_URL` is used.
static NO_DEFAULT_URL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Test-harness builds call this, so a test never reaches the real server.
pub fn no_default_url() {
    NO_DEFAULT_URL.store(true, Ordering::Relaxed);
}
/// Words a report must not carry: the player's names.
static PRIVATE: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// The options in force; the menu calls this on load and on every change.
pub fn set_options(options: &TelemetryOptions) {
    if let Ok(mut o) = OPTIONS.write() {
        *o = options.clone();
    }
    PERF_ON.store(options.performance, Ordering::Relaxed);
}

pub fn options() -> TelemetryOptions {
    OPTIONS.read().map(|o| o.clone()).unwrap_or_default()
}

pub fn set_game_dir(dir: PathBuf) {
    let _ = GAME_DIR.set(dir);
}

/// Names [`scrub`] takes out of reports (the profile name, say).
pub fn set_private_words(words: Vec<String>) {
    if let Ok(mut p) = PRIVATE.write() {
        *p = words.into_iter().filter(|w| w.len() >= 3).collect();
    }
}

fn url() -> Option<String> {
    if let Ok(url) = std::env::var("ETERNAL_TELEMETRY_URL") {
        return (!url.is_empty()).then(|| url.trim_end_matches('/').to_owned());
    }
    (!cfg!(test) && !NO_DEFAULT_URL.load(Ordering::Relaxed)).then(|| DEFAULT_URL.to_owned())
}

/// The install's anonymous id, made on first use.
pub fn install_id() -> Option<String> {
    let path = GAME_DIR.get()?.join("telemetry-id");
    if let Ok(id) = std::fs::read_to_string(&path) {
        let id = id.trim();
        if uuid::Uuid::parse_str(id).is_ok() {
            return Some(id.to_owned());
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    std::fs::write(&path, &id).ok()?;
    Some(id)
}

/// Forgets the install id; the next report makes a new one.
pub fn reset_install_id() {
    if let Some(dir) = GAME_DIR.get() {
        let _ = std::fs::remove_file(dir.join("telemetry-id"));
    }
}

fn envelope(kind: &str, data: serde_json::Value) -> Option<Envelope> {
    Some(Envelope {
        schema: SCHEMA,
        install_id: install_id()?,
        client_version: env!("CARGO_PKG_VERSION").to_owned(),
        build: if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
        .to_owned(),
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        kind: kind.to_owned(),
        sent_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        data,
    })
}

/// Posts one envelope; true on a 2xx answer. Blocking: call from a thread
/// of its own.
fn post(url: &str, envelope: &Envelope) -> bool {
    let Ok(client) = eternal_http::blocking_builder()
        .timeout(Duration::from_secs(15))
        .build()
    else {
        return false;
    };
    client
        .post(format!("{url}/v1/events"))
        .json(envelope)
        .send()
        .is_ok_and(|r| r.status().is_success())
}

/// Sends `data` as a `kind` report in the background.
fn send(kind: &'static str, data: serde_json::Value) {
    let Some(url) = url() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("telemetry".into())
        .spawn(move || {
            if let Some(e) = envelope(kind, data) {
                let ok = post(&url, &e);
                tracing::debug!("telemetry {kind} sent: {ok}");
            }
        });
}

/// Takes the player's names and home folder out of `text`.
pub fn scrub(text: &str) -> String {
    let mut out = text.to_owned();
    // Eternal: in any letter case (Windows paths are often written
    // `c:\users\...`), and the temp folder's form of it too, which is the
    // 8.3 short name (`C:\Users\JOSE~1`) where the volume keeps them.
    let mut homes: Vec<String> = ["HOME", "USERPROFILE"]
        .into_iter()
        .filter_map(|var| std::env::var(var).ok())
        .collect();
    for var in ["TEMP", "TMP"] {
        if let Ok(temp) = std::env::var(var)
            && let Some(at) = temp.to_ascii_lowercase().find("\\appdata")
        {
            homes.push(temp[..at].to_owned());
        }
    }
    for home in homes.into_iter().filter(|h| h.len() > 1) {
        out = replace_ignore_case(&out, &home, "~");
        out = replace_ignore_case(&out, &home.replace('\\', "/"), "~");
    }
    let mut words: Vec<String> = PRIVATE.read().map(|p| p.clone()).unwrap_or_default();
    for var in ["USER", "USERNAME", "LOGNAME"] {
        if let Ok(user) = std::env::var(var)
            && user.len() >= 3
        {
            words.push(user);
        }
    }
    for word in words {
        out = replace_ignore_case(&out, &word, "<player>");
    }
    out
}

fn replace_ignore_case(text: &str, word: &str, with: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let needle = word.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (i, _) in lower.match_indices(&needle) {
        out.push_str(&text[last..i]);
        out.push_str(with);
        last = i + needle.len();
    }
    out.push_str(&text[last..]);
    out
}

/// Sends the crash reports not sent yet (from the last two weeks), when
/// crash reports are on. Called once at start.
pub fn upload_crashes() {
    if !options().crash_reports {
        return;
    }
    let (Some(url), Some(dir)) = (url(), GAME_DIR.get().map(|d| d.join("crash-reports"))) else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("telemetry".into())
        .spawn(move || upload_crashes_now(&url, &dir));
}

fn upload_crashes_now(url: &str, dir: &Path) {
    let sent_path = dir.join(SENT_FILE);
    let sent = std::fs::read_to_string(&sent_path).unwrap_or_default();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("crash-") || !name.ends_with(".txt") || sent.lines().any(|l| l == name)
        {
            continue;
        }
        let fresh = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < MAX_CRASH_AGE);
        if !fresh {
            continue;
        }
        let Ok(report) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let mut report = scrub(&report);
        if report.len() > MAX_CRASH_BYTES {
            let mut end = MAX_CRASH_BYTES;
            while !report.is_char_boundary(end) {
                end -= 1;
            }
            report.truncate(end);
        }
        let summary = report
            .lines()
            .find(|l| l.contains("panicked at"))
            .unwrap_or_default()
            .to_owned();
        let data = serde_json::json!({ "file": name, "summary": summary, "report": report });
        if let Some(e) = envelope("crash", data)
            && post(url, &e)
        {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&sent_path)
            {
                let _ = writeln!(f, "{name}");
            }
        }
    }
}

/// Sends the machine's details, when hardware info is on.
pub fn report_hardware(hardware: &Hardware) {
    if options().hardware {
        send(
            "hardware",
            serde_json::to_value(hardware).unwrap_or_default(),
        );
    }
}

/// Sends a session's numbers, when performance stats are on.
pub fn report_performance(perf: &Performance) {
    if options().performance && perf.frames > 0 {
        send(
            "performance",
            serde_json::to_value(perf).unwrap_or_default(),
        );
    }
}

/// Frame times since [`take_frames`], bucketed by frame rate: 4 fps per
/// bucket to 1,020 fps, then one for anything faster. Lock-free, so a
/// frame costs three atomic adds.
const BUCKETS: usize = 256;
static FRAMES: AtomicU64 = AtomicU64::new(0);
static FRAME_US: AtomicU64 = AtomicU64::new(0);
static HISTOGRAM: [AtomicU32; BUCKETS] = [const { AtomicU32::new(0) }; BUCKETS];

/// Counts one frame of `dt` seconds (only while performance stats are on;
/// the check is one relaxed load).
pub fn record_frame(dt: f32) {
    if dt <= 0.0 || !PERF_ON.load(Ordering::Relaxed) {
        return;
    }
    FRAMES.fetch_add(1, Ordering::Relaxed);
    FRAME_US.fetch_add((dt * 1e6) as u64, Ordering::Relaxed);
    let bucket = ((1.0 / dt) / 4.0) as usize;
    HISTOGRAM[bucket.min(BUCKETS - 1)].fetch_add(1, Ordering::Relaxed);
}

/// Mirrors `performance` for [`record_frame`]'s cheap check.
static PERF_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The frames counted since the last call: (frames, average fps, 1% low
/// fps), and starts counting afresh.
pub fn take_frames() -> (u64, f32, f32) {
    let frames = FRAMES.swap(0, Ordering::Relaxed);
    let us = FRAME_US.swap(0, Ordering::Relaxed);
    let counts: Vec<u32> = HISTOGRAM
        .iter()
        .map(|b| b.swap(0, Ordering::Relaxed))
        .collect();
    if frames == 0 || us == 0 {
        return (0, 0.0, 0.0);
    }
    let avg = frames as f32 / (us as f32 / 1e6);
    // The slowest 1%: walk up from the lowest frame rates.
    let target = (frames as f32 * 0.01).ceil() as u64;
    let mut seen = 0u64;
    let mut low = 0.0;
    for (i, &n) in counts.iter().enumerate() {
        seen += u64::from(n);
        if seen >= target {
            low = (i as f32 + 0.5) * 4.0;
            break;
        }
    }
    (frames, avg, low)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_start_off_and_old_settings_read_as_off() {
        let o: TelemetryOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(o, TelemetryOptions::default());
        assert!(!o.any() && !o.asked);
    }

    #[test]
    fn scrub_takes_out_the_home_folder_in_any_case() {
        let Ok(home) = std::env::var("HOME") else {
            return;
        };
        let out = scrub(&format!("at {}/x", home.to_uppercase()));
        assert_eq!(out, "at ~/x");
    }

    #[test]
    fn scrub_takes_out_names_and_the_home_folder() {
        set_private_words(vec!["Steve123".into()]);
        let home = std::env::var("HOME").unwrap_or_else(|_| "/home/x".into());
        let text = format!("player steve123 at {home}/game/logs");
        let out = scrub(&text);
        assert!(!out.to_lowercase().contains("steve123"), "{out}");
        assert!(out.contains("~/game/logs"), "{out}");
        set_private_words(Vec::new());
    }

    #[test]
    fn frames_give_an_average_and_a_one_percent_low() {
        PERF_ON.store(true, Ordering::Relaxed);
        take_frames();
        for _ in 0..99 {
            record_frame(1.0 / 200.0);
        }
        record_frame(1.0 / 20.0);
        let (frames, avg, low) = take_frames();
        assert_eq!(frames, 100);
        assert!((150.0..200.0).contains(&avg), "{avg}");
        assert!((16.0..26.0).contains(&low), "{low}");
        PERF_ON.store(false, Ordering::Relaxed);
    }

    #[test]
    fn a_report_posts_its_envelope_to_the_events_endpoint() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = conn.read(&mut buf).unwrap();
                req.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&req);
                if let Some(head_end) = text.find("\r\n\r\n") {
                    let len = text
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if req.len() >= head_end + 4 + len {
                        break;
                    }
                }
            }
            conn.write_all(b"HTTP/1.1 204 No Content\r\ncontent-length: 0\r\n\r\n")
                .unwrap();
            String::from_utf8(req).unwrap()
        });
        let envelope = Envelope {
            schema: SCHEMA,
            install_id: "00000000-0000-4000-8000-000000000000".into(),
            client_version: "1".into(),
            build: "debug".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            kind: "hardware".into(),
            sent_at: 1,
            data: serde_json::json!({ "gpu": "Test GPU" }),
        };
        assert!(post(&url, &envelope));
        let req = server.join().unwrap();
        assert!(req.starts_with("POST /v1/events "), "{req}");
        let body = &req[req.find("\r\n\r\n").unwrap() + 4..];
        let got: Envelope = serde_json::from_str(body).unwrap();
        assert_eq!(got, envelope);
    }

    #[test]
    fn tests_send_nowhere_without_a_url() {
        if std::env::var("ETERNAL_TELEMETRY_URL").is_err() {
            assert_eq!(url(), None);
        }
    }
}
