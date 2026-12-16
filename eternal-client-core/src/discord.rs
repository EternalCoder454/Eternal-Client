//! Eternal: Discord Rich Presence. Discord shows the application's name
//! ("Eternal Client") and logo as the title, then "Playing Minecraft" and
//! where the player is: the menus, a singleplayer world, or a server.
//! Settings' Discord page turns the whole thing or each piece off.
//!
//! Connecting to Discord can block for a long time, so a worker thread does
//! it and every update; the game only hands over what it wants shown. With
//! Discord closed the worker retries now and then, so starting Discord later
//! still picks the presence up.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use discord_rich_presence::activity::{Activity, ActivityType, Assets, Timestamps};
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};
use serde::{Deserialize, Serialize};

/// The "Eternal Client" application on Discord's developer portal, whose
/// name is the presence's title and whose art asset [`LOGO`] is its picture.
/// Empty until one is made; `ETERNAL_DISCORD_APP_ID` overrides it.
const APP_ID: &str = "";
/// The art asset's key on that application.
const LOGO: &str = "logo";
/// How long the worker waits before trying a closed Discord again.
const RETRY: Duration = Duration::from_secs(20);

/// What the presence shows, as Settings' Discord page sets it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscordOptions {
    /// Off hides the presence entirely.
    pub enabled: bool,
    /// The second line: menus, singleplayer or multiplayer.
    pub show_status: bool,
    /// The server's name from the server list, after "Multiplayer".
    pub show_server: bool,
    /// The world's name, after "Singleplayer".
    pub show_world: bool,
    /// How long the current session has run.
    pub show_time: bool,
    /// Minecraft's version after "Playing Minecraft".
    pub show_version: bool,
}

impl Default for DiscordOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            show_status: true,
            show_server: true,
            show_world: true,
            show_time: true,
            show_version: true,
        }
    }
}

/// Where the player is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresenceState {
    Loading,
    InMenu,
    Singleplayer { world: String },
    Multiplayer { server: String },
}

/// What the worker is asked to show.
#[derive(Clone, PartialEq)]
struct Wanted {
    state: PresenceState,
    options: DiscordOptions,
    /// When `state` began, in Unix seconds.
    since: i64,
}

struct Shared {
    wanted: Wanted,
    /// Bumped on every change, so the worker knows to send.
    generation: u64,
    stop: bool,
}

pub struct DiscordPresence {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    minecraft: String,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A server or world name safe to show: no bare IP addresses, and short.
fn tidy(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let host = name.rsplit_once(':').map_or(name, |(h, _)| h);
    if host.parse::<std::net::IpAddr>().is_ok()
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok()
    {
        return None;
    }
    Some(name.chars().take(64).collect())
}

/// The two lines under the title, and the logo's hover text.
fn lines(wanted: &Wanted, minecraft: &str) -> (String, Option<String>) {
    let o = &wanted.options;
    let details = if o.show_version {
        format!("Playing Minecraft {minecraft}")
    } else {
        "Playing Minecraft".to_owned()
    };
    if !o.show_status {
        return (details, None);
    }
    let state = match &wanted.state {
        PresenceState::Loading => "Starting up".to_owned(),
        PresenceState::InMenu => "In the menus".to_owned(),
        PresenceState::Singleplayer { world } => match tidy(world).filter(|_| o.show_world) {
            Some(world) => format!("Singleplayer: {world}"),
            None => "Singleplayer".to_owned(),
        },
        PresenceState::Multiplayer { server } => match tidy(server).filter(|_| o.show_server) {
            Some(server) => format!("Multiplayer: {server}"),
            None => "Multiplayer".to_owned(),
        },
    };
    (details, Some(state))
}

fn app_id() -> Option<String> {
    std::env::var("ETERNAL_DISCORD_APP_ID")
        .ok()
        .filter(|id| !id.trim().is_empty())
        .or_else(|| (!APP_ID.is_empty()).then(|| APP_ID.to_owned()))
}

fn worker(
    shared: Arc<(Mutex<Shared>, Condvar)>,
    app_id: String,
    client_version: String,
    minecraft: String,
) {
    let (lock, cvar) = &*shared;
    let mut client: Option<DiscordIpcClient> = None;
    let mut sent: Option<(u64, bool)> = None;
    loop {
        let (wanted, generation) = {
            let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
            // Wait for a change, or a while to retry a closed Discord.
            while !s.stop && sent.is_some_and(|(g, ok)| g == s.generation && ok) {
                s = cvar.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            if s.stop {
                break;
            }
            if sent.is_some_and(|(g, _)| g == s.generation) {
                // Last send failed: try again after a pause.
                let (next, _) = cvar
                    .wait_timeout(s, RETRY)
                    .unwrap_or_else(|e| e.into_inner());
                s = next;
                if s.stop {
                    break;
                }
            }
            (s.wanted.clone(), s.generation)
        };
        if !wanted.options.enabled {
            if let Some(mut c) = client.take() {
                let _ = c.clear_activity();
                let _ = c.close();
            }
            sent = Some((generation, true));
            continue;
        }
        if client.is_none() {
            let mut c = DiscordIpcClient::new(&app_id);
            if c.connect().is_ok() {
                client = Some(c);
            }
        }
        let ok = client.as_mut().is_some_and(|c| {
            let (details, state) = lines(&wanted, &minecraft);
            let large_text = format!("Eternal Client {client_version}");
            let mut activity = Activity::new()
                .activity_type(ActivityType::Playing)
                .details(details)
                .assets(Assets::new().large_image(LOGO).large_text(large_text));
            if let Some(state) = state {
                activity = activity.state(state);
            }
            if wanted.options.show_time {
                activity = activity.timestamps(Timestamps::new().start(wanted.since));
            }
            c.set_activity(activity).is_ok()
        });
        if !ok && let Some(mut c) = client.take() {
            let _ = c.close();
        }
        sent = Some((generation, ok));
    }
    if let Some(mut c) = client {
        let _ = c.clear_activity();
        let _ = c.close();
    }
}

impl DiscordPresence {
    /// Starts the worker, or `None` when there is no Discord application to
    /// show as.
    pub fn start(client_version: &str, minecraft: &str, options: DiscordOptions) -> Option<Self> {
        let Some(app_id) = app_id() else {
            tracing::info!("Discord rich presence: no application id set");
            return None;
        };
        let shared = Arc::new((
            Mutex::new(Shared {
                wanted: Wanted {
                    state: PresenceState::Loading,
                    options,
                    since: now(),
                },
                generation: 1,
                stop: false,
            }),
            Condvar::new(),
        ));
        let worker_shared = Arc::clone(&shared);
        let (client_version, mc) = (client_version.to_owned(), minecraft.to_owned());
        std::thread::Builder::new()
            .name("discord-presence".into())
            .spawn(move || worker(worker_shared, app_id, client_version, mc))
            .inspect_err(|e| tracing::warn!("Discord rich presence unavailable: {e}"))
            .ok()?;
        Some(Self {
            shared,
            minecraft: minecraft.to_owned(),
        })
    }

    fn update(&self, edit: impl FnOnce(&mut Wanted)) {
        let (lock, cvar) = &*self.shared;
        let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
        let before = s.wanted.clone();
        edit(&mut s.wanted);
        if s.wanted != before {
            s.generation += 1;
            cvar.notify_one();
        }
    }

    /// Shows `state`; the elapsed time restarts when it changes.
    pub fn set_state(&self, state: PresenceState) {
        self.update(|w| {
            if w.state != state {
                w.state = state;
                w.since = now();
            }
        });
    }

    pub fn set_in_menu(&self) {
        self.set_state(PresenceState::InMenu);
    }

    /// Applies Settings' choices at once; nothing is sent when unchanged.
    pub fn set_options(&self, options: &DiscordOptions) {
        self.update(|w| {
            if &w.options != options {
                w.options = options.clone();
            }
        });
    }

    /// The Minecraft version shown.
    pub fn minecraft(&self) -> &str {
        &self.minecraft
    }
}

impl Drop for DiscordPresence {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shared;
        lock.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
        cvar.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(state: PresenceState) -> Wanted {
        Wanted {
            state,
            options: DiscordOptions::default(),
            since: 0,
        }
    }

    #[test]
    fn lines_follow_the_state_and_options() {
        let w = wanted(PresenceState::Multiplayer {
            server: "Hypixel".into(),
        });
        assert_eq!(
            lines(&w, "26.4"),
            (
                "Playing Minecraft 26.4".into(),
                Some("Multiplayer: Hypixel".into())
            )
        );
        let mut w = wanted(PresenceState::Singleplayer {
            world: "New World".into(),
        });
        w.options.show_world = false;
        w.options.show_version = false;
        assert_eq!(
            lines(&w, "26.4"),
            ("Playing Minecraft".into(), Some("Singleplayer".into()))
        );
        w.options.show_status = false;
        assert_eq!(lines(&w, "26.4").1, None);
    }

    #[test]
    fn bare_addresses_are_never_shown() {
        for server in ["192.168.1.20", "10.0.0.5:25565", "[::1]:25565"] {
            let w = wanted(PresenceState::Multiplayer {
                server: server.into(),
            });
            assert_eq!(lines(&w, "26.4").1, Some("Multiplayer".into()), "{server}");
        }
    }
}
