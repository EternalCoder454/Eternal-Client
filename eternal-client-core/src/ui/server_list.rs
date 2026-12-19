use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use eternal_text::text::{
    TextSpan, component_from_json, format_component_spans, legacy_format_spans,
};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct ServerEntry {
    pub name: String,
    pub address: String,
    /// The protocol from this server's last successful ping, so a join
    /// before the current ping completes still skips the wire-version probe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<i32>,
    /// Vanilla `ServerData.packStatus`, stored as its `acceptTextures`.
    #[serde(
        rename = "acceptTextures",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub accept_textures: Option<bool>,
    /// Eternal: vanilla `ServerData.acceptedCodeOfConduct`, the Java hash of
    /// the code of conduct acknowledged with Do not notify again.
    #[serde(
        rename = "acceptedCodeOfConduct",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub accepted_code_of_conduct: Option<i32>,
    /// Fields other tools own (the launcher's category, ...), passed through
    /// untouched so a client save doesn't strip them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Vanilla `ServerData.ServerPackStatus`, in its order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ServerPackStatus {
    Enabled,
    Disabled,
    #[default]
    Prompt,
}

impl ServerPackStatus {
    /// `ServerPackStatus.FIELD_CODEC`: `acceptTextures`, absent to prompt.
    pub fn from_accept_textures(accept: Option<bool>) -> Self {
        match accept {
            Some(true) => Self::Enabled,
            Some(false) => Self::Disabled,
            None => Self::Prompt,
        }
    }

    pub fn accept_textures(self) -> Option<bool> {
        match self {
            Self::Enabled => Some(true),
            Self::Disabled => Some(false),
            Self::Prompt => None,
        }
    }

    /// `CycleButton.cycleValue`: the next value, or the one before.
    pub fn cycle(self, forward: bool) -> Self {
        match (self, forward) {
            (Self::Enabled, true) | (Self::Prompt, false) => Self::Disabled,
            (Self::Disabled, true) | (Self::Enabled, false) => Self::Prompt,
            (Self::Prompt, true) | (Self::Disabled, false) => Self::Enabled,
        }
    }

    pub fn lang_key(self) -> &'static str {
        match self {
            Self::Enabled => "manageServer.resourcePack.enabled",
            Self::Disabled => "manageServer.resourcePack.disabled",
            Self::Prompt => "manageServer.resourcePack.prompt",
        }
    }
}

/// The server a join targets, as vanilla's `ServerData`: its pack status,
/// and the entry the pack prompt saves its answer to.
#[derive(Clone, Debug)]
pub struct JoinedServer {
    pub name: String,
    pub address: String,
    pub pack_status: ServerPackStatus,
    /// `ServerData.acceptedCodeOfConduct`.
    pub accepted_code_of_conduct: Option<i32>,
}

impl JoinedServer {
    /// `ServerData.hasAcceptedCodeOfConduct`.
    pub fn has_accepted_code_of_conduct(&self, text: &str) -> bool {
        self.accepted_code_of_conduct == Some(crate::ui::code_of_conduct::java_hash(text))
    }

    pub fn from_entry(entry: &ServerEntry) -> Self {
        Self {
            name: entry.name.clone(),
            address: entry.address.clone(),
            pack_status: ServerPackStatus::from_accept_textures(entry.accept_textures),
            accepted_code_of_conduct: entry.accepted_code_of_conduct,
        }
    }

    /// A direct connection's fresh `ServerData`.
    pub fn unlisted(address: String) -> Self {
        Self {
            name: default_server_name().to_owned(),
            address,
            pack_status: ServerPackStatus::Prompt,
            accepted_code_of_conduct: None,
        }
    }
}

/// `I18n.get("selectServer.defaultName")`.
pub fn default_server_name() -> &'static str {
    eternal_text::lang::translate("selectServer.defaultName").unwrap_or("Minecraft Server")
}

/// How the client can speak to a pinged server.
#[derive(Clone, Copy, PartialEq)]
pub enum Compat {
    /// The version the client speaks natively: joined without translation.
    Native,
    /// Another protocol with embedded translation data: joinable, with the
    /// wire translated on the fly.
    Translated,
    /// A protocol without translation data: a join would be refused.
    Incompatible,
}

#[derive(Clone)]
pub enum PingState {
    Pinging,
    Success {
        motd: Vec<TextSpan>,
        /// Online and maximum players; `None` when the server reports neither.
        players: Option<(i32, i32)>,
        latency_ms: u64,
        version: String,
        /// The server's protocol number, reused at join time to skip the
        /// wire-version probe.
        protocol: i32,
        compat: Compat,
        favicon_rgba: Option<Vec<u8>>,
        player_names: Vec<String>,
    },
    Failed(String),
}

pub struct ServerList {
    pub servers: Vec<ServerEntry>,
    /// Eternal: entries this build can't read (a field of the wrong type,
    /// written by another tool or a newer build), kept as they were and
    /// written back after the rest, so one of them can't empty the list.
    unreadable: Vec<serde_json::Value>,
    path: PathBuf,
}

/// Eternal: `servers.json` read entry by entry: the ones this build can't
/// read come back separately. A file that isn't a JSON list at all (cut
/// short by a crash, or not readable) is copied to
/// `servers.json.unreadable` before anything can be saved over it, as
/// options do.
fn read_entries(path: &Path) -> (Vec<ServerEntry>, Vec<serde_json::Value>) {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Default::default(),
        Err(e) => {
            tracing::warn!("Couldn't read the server list {}: {e}", path.display());
            keep_unreadable(path);
            return Default::default();
        }
    };
    // Eternal: a BOM from a text editor isn't JSON.
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let Ok(list) = serde_json::from_slice::<Vec<serde_json::Value>>(json) else {
        if !bytes.iter().all(u8::is_ascii_whitespace) {
            tracing::warn!(
                "The server list {} isn't readable; keeping a copy",
                path.display()
            );
            keep_unreadable(path);
        }
        return Default::default();
    };
    let mut servers = Vec::with_capacity(list.len());
    let mut unreadable = Vec::new();
    for value in list {
        match serde_json::from_value::<ServerEntry>(value.clone()) {
            Ok(entry) => servers.push(entry),
            Err(e) => {
                tracing::warn!("Keeping a server list entry this version can't read: {e}");
                unreadable.push(value);
            }
        }
    }
    (servers, unreadable)
}

pub(crate) fn keep_unreadable(path: &Path) {
    let mut copy = path.as_os_str().to_owned();
    copy.push(".unreadable");
    let _ = std::fs::copy(path, copy);
}

/// Eternal: a small JSON file read as `T`; missing or empty gives `None`,
/// and one that can't be read or parsed is copied to `<file>.unreadable`
/// (with a warning naming `what`) before the caller saves over it.
pub(crate) fn read_json_or_keep<T: serde::de::DeserializeOwned>(
    path: &Path,
    what: &str,
) -> Option<T> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!("Couldn't read {what} ({}): {e}", path.display());
            keep_unreadable(path);
            return None;
        }
    };
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    if json.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    match serde_json::from_slice(json) {
        Ok(value) => Some(value),
        Err(e) => {
            tracing::warn!(
                "{what} ({}) isn't readable, keeping a copy: {e}",
                path.display()
            );
            keep_unreadable(path);
            None
        }
    }
}

pub type PingResults = Arc<RwLock<HashMap<String, PingState>>>;

/// Monotonic refresh counter. A ping discards its result if this advanced while
/// it was in flight (mirrors vanilla's `pinger.removeAll()` on refresh).
pub type PingGeneration = Arc<AtomicU64>;

impl ServerList {
    pub fn load(game_dir: &Path) -> Self {
        // Eternal: a save still queued lands before it's read back.
        eternal_client_services::disk_writer::flush();
        let path = game_dir.join("servers.json");
        let (servers, unreadable) = read_entries(&path);
        Self {
            servers,
            unreadable,
            path,
        }
    }

    /// Eternal: written whole through a temp file, as vanilla's
    /// `Util.safeReplaceFile` does, by the menus' writer thread, so the
    /// frame doesn't wait on the disk.
    pub fn save(&self) {
        let mut all: Vec<serde_json::Value> = self
            .servers
            .iter()
            .filter_map(|entry| serde_json::to_value(entry).ok())
            .collect();
        all.extend(self.unreadable.iter().cloned());
        match serde_json::to_string_pretty(&all) {
            Ok(json) => eternal_client_services::disk_writer::write(
                self.path.clone(),
                json.into_bytes(),
                "the server list",
            ),
            Err(e) => tracing::warn!("Failed to save server list: {e}"),
        }
    }

    pub fn add(&mut self, entry: ServerEntry) {
        self.servers.push(entry);
        self.save();
    }

    pub fn update(&mut self, index: usize, entry: ServerEntry) {
        if index < self.servers.len() {
            self.servers[index] = entry;
            self.save();
        }
    }

    pub fn swap(&mut self, a: usize, b: usize) {
        if a < self.servers.len() && b < self.servers.len() {
            self.servers.swap(a, b);
            self.save();
        }
    }

    /// Vanilla `ServerList.saveSingleServer`: the entry with the same name and
    /// address takes the server's pack status.
    pub fn save_pack_status(&mut self, server: &JoinedServer) {
        if let Some(entry) = self
            .servers
            .iter_mut()
            .find(|entry| entry.name == server.name && entry.address == server.address)
        {
            entry.accept_textures = server.pack_status.accept_textures();
            self.save();
        }
    }

    /// Vanilla `ServerList.saveSingleServer` after the code of conduct
    /// screen: the entry keeps the hash of an acknowledged text, or none.
    pub fn save_code_of_conduct(&mut self, server: &JoinedServer) {
        if let Some(entry) = self
            .servers
            .iter_mut()
            .find(|entry| entry.name == server.name && entry.address == server.address)
        {
            entry.accepted_code_of_conduct = server.accepted_code_of_conduct;
            self.save();
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.servers.len() {
            self.servers.remove(index);
            self.save();
        }
    }
}

pub fn ping_all_servers(
    rt: &tokio::runtime::Runtime,
    servers: &[ServerEntry],
    results: &PingResults,
    generation: &PingGeneration,
) {
    let spawned_gen = generation.load(Ordering::Acquire);
    for server in servers {
        let address = server.address.clone();
        results.write().insert(address.clone(), PingState::Pinging);
        rt.spawn(ping_server(
            address,
            Arc::clone(results),
            Arc::clone(generation),
            spawned_gen,
        ));
    }
}

/// Eternal: how long one server's ping may take in all.
const PING_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// Vanilla's text for a ping that got no answer; short enough that the list
/// shows it as is.
const TIMED_OUT: &str = "Can't connect to server";

/// Eternal: pings at once, as vanilla's pinger pool of 5 threads. All at
/// once (each several DNS queries) overran cheap routers' resolvers, and
/// random entries in long lists showed "Can't connect to server".
static PING_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);

async fn ping_server(
    address: String,
    results: PingResults,
    generation: PingGeneration,
    spawned_gen: u64,
) {
    // The deadline starts once a slot is free.
    let Ok(_slot) = PING_SLOTS.acquire().await else {
        return;
    };
    if generation.load(Ordering::Acquire) != spawned_gen {
        return;
    }
    ping_server_within(PING_TIMEOUT, address, results, generation, spawned_gen).await;
}

async fn ping_server_within(
    timeout: std::time::Duration,
    address: String,
    results: PingResults,
    generation: PingGeneration,
    spawned_gen: u64,
) {
    // Eternal: the whole ping (resolve, connect, status, pong) has a deadline,
    // so a server that accepts and goes quiet can't leave the entry on
    // "Pinging" until the next refresh. Vanilla's pinger gives up the same way.
    let result = tokio::time::timeout(timeout, async {
        let server_addr = eternal_net_client::net::address::ServerAddr::parse(&address)
            .ok_or_else(|| format!("Invalid address: {address}"))?;
        let status_start = Instant::now();
        let (status, mut conn) = eternal_net_client::net::resolve::request_status(&server_addr)
            .await
            .map_err(|e| format!("{address}: {e}"))?;

        let ping_start = Instant::now();
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        // Vanilla `ServerStatusPinger`: the status answer is the success; a
        // server that then drops the ping still shows its MOTD. Its latency
        // is then the status round trip.
        let pong = match conn
            .writer
            .write(&pomme_protocol::status::encode_ping_request(time as i64))
            .await
        {
            Ok(()) => eternal_net_client::net::resolve::read_status(&mut conn)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let latency_ms = match pong {
            Ok(()) => ping_start.elapsed().as_millis() as u64,
            Err(e) => {
                tracing::debug!("{address}: no pong after the status ({e})");
                status_start.elapsed().as_millis() as u64
            }
        };

        let motd = motd_spans(&status.description);
        // Vanilla `ServerStatusPinger`: a status without a version is "Old",
        // protocol 0.
        let (version, protocol) = status
            .version
            .map_or_else(|| ("Old".to_owned(), 0), |v| (v.name, v.protocol));
        // Keyed to the native version, not the launched one.
        let compat = if protocol == pomme_protocol::version::NATIVE.protocol {
            Compat::Native
        } else if pomme_protocol::version::joinable(protocol) {
            tokio::task::spawn_blocking(move || eternal_net::translate::prewarm(protocol));
            Compat::Translated
        } else {
            Compat::Incompatible
        };

        let favicon_rgba = status.favicon.as_deref().and_then(decode_favicon);
        let players = status.players.as_ref().map(|p| (p.online, p.max));
        let player_names: Vec<String> = status
            .players
            .into_iter()
            .flat_map(|p| p.sample)
            .map(|p| p.name)
            .collect();

        Ok(PingState::Success {
            motd,
            players,
            latency_ms,
            version,
            protocol,
            compat,
            favicon_rgba,
            player_names,
        })
    })
    .await
    .unwrap_or_else(|_| Err(TIMED_OUT.to_owned()));

    // Vanilla shows "Can't connect to server" whatever went wrong; the
    // cause (refused, unknown host, a bad answer) goes to the log.
    let state = match result {
        Ok(s) => s,
        Err(e) => {
            if e != TIMED_OUT {
                tracing::debug!("Server list ping failed: {e}");
            }
            PingState::Failed(TIMED_OUT.to_owned())
        }
    };
    if generation.load(Ordering::Acquire) == spawned_gen {
        results.write().insert(address, state);
    }
}

/// A server's list icon as 64x64 RGBA. Vanilla `ServerData.validateIcon`
/// drops any other size; the list draws the icon square, its side taken
/// from the byte count, so another size would be drawn wrong.
fn decode_favicon(data: &str) -> Option<Vec<u8>> {
    let b64 = data.strip_prefix("data:image/png;base64,").unwrap_or(data);
    let png_bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).ok()?;
    // Eternal: the size is read first, so a server can't make the client
    // decode a huge image only to drop it.
    let (width, height) = image::ImageReader::new(std::io::Cursor::new(&png_bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    if (width, height) != (64, 64) {
        tracing::warn!("Server icon is {width}x{height}, not 64x64; not shown");
        return None;
    }
    let img = image::load_from_memory(&png_bytes).ok()?.to_rgba8();
    Some(img.into_raw())
}

/// Eternal: what joining accepts ([`ServerAddr::parse`]); a bare `::1` was
/// refused here, and `host:99999` or a pasted `https://` accepted, then
/// failed to connect.
///
/// [`ServerAddr::parse`]: eternal_net_client::net::address::ServerAddr::parse
pub fn is_valid_address(address: &str) -> bool {
    eternal_net_client::net::address::ServerAddr::parse(address).is_some()
}

/// Vanilla's MOTD base color, 0x808080.
const MOTD_COLOR: [f32; 4] = [0.5, 0.5, 0.5, 1.0];

/// A status description as the list draws it. Legacy codes are applied here,
/// over each component's whole text, so one carries across the lines the
/// entry later wraps it into (`StringSplitter.splitLines` keeps the style at
/// a break).
fn motd_spans(description: &serde_json::Value) -> Vec<TextSpan> {
    let spans = format_component_spans(&component_from_json(description), MOTD_COLOR);
    legacy_format_spans(&spans, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(width: u32, height: u32) -> String {
        let mut png = Vec::new();
        image::RgbaImage::new(width, height)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, png);
        format!("data:image/png;base64,{b64}")
    }

    #[test]
    fn only_64_square_icons_are_kept() {
        assert_eq!(
            decode_favicon(&icon(64, 64)).map(|v| v.len()),
            Some(64 * 64 * 4)
        );
        assert_eq!(decode_favicon(&icon(64, 32)), None);
        assert_eq!(decode_favicon(&icon(128, 128)), None);
        assert_eq!(decode_favicon("data:image/png;base64,!!!"), None);
    }

    #[test]
    fn an_unreadable_entry_keeps_the_rest_and_is_written_back() {
        let dir = std::env::temp_dir().join(format!("servers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("servers.json");
        std::fs::write(
            &path,
            r#"[{"name":"A","address":"a.example"},{"name":"B","protocol":"765"}]"#,
        )
        .unwrap();
        let (servers, unreadable) = read_entries(&path);
        assert_eq!(servers.len(), 1);
        assert_eq!(unreadable.len(), 1);
        let list = ServerList {
            servers,
            unreadable,
            path: path.clone(),
        };
        list.save();
        eternal_client_services::disk_writer::flush();
        let (servers, unreadable) = read_entries(&path);
        assert_eq!((servers.len(), unreadable.len()), (1, 1));
        // A file cut short is copied aside before anything replaces it.
        std::fs::write(&path, r#"[{"name":"A","addr"#).unwrap();
        assert_eq!(read_entries(&path).0.len(), 0);
        assert!(dir.join("servers.json.unreadable").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `CycleButton` steps through the values in order, either way.
    #[test]
    fn pack_status_cycles_both_ways() {
        let order = [
            ServerPackStatus::Enabled,
            ServerPackStatus::Disabled,
            ServerPackStatus::Prompt,
        ];
        for (i, &status) in order.iter().enumerate() {
            assert_eq!(status.cycle(true), order[(i + 1) % 3]);
            assert_eq!(status.cycle(false), order[(i + 2) % 3]);
        }
    }

    /// `acceptTextures` is absent to prompt, as vanilla's codec writes it.
    #[test]
    fn pack_status_round_trips_through_accept_textures() {
        for status in [
            ServerPackStatus::Enabled,
            ServerPackStatus::Disabled,
            ServerPackStatus::Prompt,
        ] {
            let entry = ServerEntry {
                name: "Server".into(),
                address: "example.com".into(),
                protocol: None,
                accept_textures: status.accept_textures(),
                accepted_code_of_conduct: None,
                extra: Default::default(),
            };
            let json = serde_json::to_value(&entry).unwrap();
            assert_eq!(
                json.get("acceptTextures").is_some(),
                status != ServerPackStatus::Prompt
            );
            let read: ServerEntry = serde_json::from_value(json).unwrap();
            assert_eq!(JoinedServer::from_entry(&read).pack_status, status);
        }
    }

    /// `ServerList.set` matches the name as well as the address.
    #[test]
    fn a_pack_answer_saves_to_the_entry_with_its_name_and_address() {
        let dir = std::env::temp_dir().join(format!("pomme-servers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut list = ServerList::load(&dir);
        for name in ["Other", "Server"] {
            list.add(ServerEntry {
                name: name.into(),
                address: "example.com".into(),
                protocol: None,
                accept_textures: None,
                accepted_code_of_conduct: None,
                extra: Default::default(),
            });
        }
        let mut joined = JoinedServer::from_entry(&list.servers[1]);
        joined.pack_status = ServerPackStatus::Enabled;
        list.save_pack_status(&joined);
        eternal_client_services::disk_writer::flush();
        let saved = ServerList::load(&dir);
        assert_eq!(saved.servers[0].accept_textures, None);
        assert_eq!(saved.servers[1].accept_textures, Some(true));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_motds_legacy_code_carries_past_its_line_break() {
        const GREEN: [f32; 4] = [85.0 / 255.0, 1.0, 85.0 / 255.0, 1.0];
        let spans = motd_spans(&serde_json::json!("\u{a7}aWelcome\nto the server"));
        let [span] = spans.as_slice() else {
            panic!("one span, got {spans:?}");
        };
        assert_eq!(span.text, "Welcome\nto the server");
        assert_eq!(span.color, GREEN);

        // Each component's text resets to its own style, as in vanilla.
        let spans = motd_spans(&serde_json::json!([
            {"text": "\u{a7}aone "},
            {"text": "two", "color": "red"},
            " three"
        ]));
        let colors: Vec<_> = spans.iter().map(|s| (s.text.as_str(), s.color)).collect();
        assert_eq!(colors[0], ("one ", GREEN));
        assert_eq!(colors[1].0, "two");
        assert_eq!(colors[2], (" three", MOTD_COLOR));
    }

    /// The launcher writes fields the client doesn't model (category); a
    /// client save must pass them through, not strip them.
    #[test]
    fn entry_round_trip_keeps_unknown_fields() {
        let json = r#"{"name":"a","address":"b:25565","protocol":775,"category":"Modded"}"#;
        let entry: ServerEntry = serde_json::from_str(json).unwrap();
        assert_eq!(entry.protocol, Some(775));
        assert_eq!(
            entry.extra.get("category").and_then(|v| v.as_str()),
            Some("Modded")
        );
        let back: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_value(&entry).unwrap(), back);
    }

    /// Entries without the optional fields load and save without gaining any.
    #[test]
    fn entry_round_trip_minimal() {
        let json = r#"{"name":"a","address":"b"}"#;
        let entry: ServerEntry = serde_json::from_str(json).unwrap();
        assert_eq!(entry.protocol, None);
        assert_eq!(serde_json::to_string(&entry).unwrap(), json);
    }
}

#[cfg(test)]
mod ping_timeout_tests {
    use super::*;

    /// A server that accepts and never answers ends as "Can't connect".
    #[tokio::test]
    async fn a_silent_server_times_out() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let _accepting = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });
        let results: PingResults = Default::default();
        let generation: PingGeneration = Default::default();
        results.write().insert(address.clone(), PingState::Pinging);
        let timeout = std::time::Duration::from_millis(300);
        ping_server_within(timeout, address.clone(), results.clone(), generation, 0).await;
        assert!(matches!(
            results.read().get(&address),
            Some(PingState::Failed(e)) if e == TIMED_OUT
        ));
    }
}
