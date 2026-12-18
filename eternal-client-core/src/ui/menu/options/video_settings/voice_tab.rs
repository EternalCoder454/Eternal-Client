//! Eternal: Settings' Voice Chat tab: activation, devices, volumes, the
//! microphone test and what shows on screen. The state lives in
//! `eternal_net_client::voice`; these rows only read and change it.

use std::sync::Mutex;

use eternal_net_client::voice::{self, Mode};

use super::*;

const DEFAULT_DEVICE: &str = "Default";
const ACTIVATION: &str = "Activation:";
const MICROPHONE: &str = "Microphone:";
const MIC_VOLUME: &str = "Microphone Volume:";
const THRESHOLD: &str = "Voice Threshold:";
const TEST_MIC: &str = "Test Microphone:";
const MUTE_MIC: &str = "Mute Microphone:";
const OUTPUT: &str = "Output:";
const OUT_VOLUME: &str = "Voice Volume:";
const DEAFEN: &str = "Deafen:";
const HUD_ICON: &str = "HUD Icon:";
const HEAD_ICONS: &str = "Head Icons:";
const ENABLED: &str = "Voice Chat:";
const REFRESH: &str = "Refresh Devices";
const JOIN_GROUP: &str = "Join Group:";
const CREATE_GROUP: &str = "Create Group:";
const LEAVE_GROUP: &str = "Leave Group";
/// Groups listed at most; a server with more shows the first by name.
const MAX_LISTED_GROUPS: usize = 12;

/// Devices OpenAL listed, fetched once and again on Refresh.
static DEVICES: Mutex<Option<(Vec<String>, Vec<String>)>> = Mutex::new(None);

/// Eternal: a listing is under way on its own thread.
static LISTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Eternal: listed on a thread; a sound server that doesn't answer (a stuck
/// PulseAudio or PipeWire) froze the game on opening this page. Empty (the
/// default device only) until the list arrives.
fn devices() -> (Vec<String>, Vec<String>) {
    if let Some(devices) = DEVICES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
    {
        return devices;
    }
    if !LISTING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        let spawned = std::thread::Builder::new()
            .name("Voice devices".into())
            .spawn(|| {
                let listed = (
                    eternal_audio::voice_capture::input_devices(),
                    eternal_audio::voice_capture::output_devices(),
                );
                *DEVICES
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(listed);
                LISTING.store(false, std::sync::atomic::Ordering::Release);
            });
        if spawned.is_err() {
            LISTING.store(false, std::sync::atomic::Ordering::Release);
        }
    }
    (Vec::new(), Vec::new())
}

fn device_name(name: &str) -> String {
    if name.is_empty() {
        DEFAULT_DEVICE.to_owned()
    } else {
        name.to_owned()
    }
}

/// The device after `current` in the list headed by the default (empty).
fn next_device(list: &[String], current: &str) -> String {
    let at = list.iter().position(|d| d == current);
    match at {
        None if !list.is_empty() => list[0].clone(),
        Some(i) if i + 1 < list.len() => list[i + 1].clone(),
        _ => String::new(),
    }
}

fn percent(v: f32) -> String {
    format!("{}%", (v * 100.0).round() as i32)
}

/// Where a level sits on the meter: the threshold slider's scale, so the
/// meter's tick lines up with the slider's handle.
fn level_frac(db: f32) -> f32 {
    ((db + 90.0) / 90.0).clamp(0.0, 1.0)
}

fn row(label: impl Into<String>, description: impl Into<String>) -> Opt {
    let mut o = button(label, description, "Low");
    o.impact = None;
    o
}

fn row_slider(
    prefix: &'static str,
    label: impl Into<String>,
    value: f32,
    description: impl Into<String>,
) -> Opt {
    let mut o = slider(prefix, label, value, description, "Low");
    o.impact = None;
    o
}

fn head(text: &str) -> Opt {
    Opt {
        label: text.to_owned(),
        control: Control::Header,
        enabled: true,
        description: String::new(),
        impact: None,
        cycles: false,
    }
}

impl MainMenu {
    /// Whether Settings shows the Voice Chat tab, so the microphone is live
    /// for its level meter.
    pub fn voice_tab_open(&self) -> bool {
        matches!(self.screen, Screen::OptionsVideo) && self.video_tab == VideoTab::Voice
    }

    pub fn voice_groups(&mut self) -> Vec<Vec<Opt>> {
        let (s, status, level, error, test) = voice::with(|v| {
            (
                v.settings.clone(),
                v.status.clone(),
                v.mic_level_db(),
                v.mic_error(),
                v.test_mic,
            )
        });
        let status_text = match &status {
            voice::Status::Unavailable => "Not on this server".to_owned(),
            voice::Status::Connecting => "Connecting".to_owned(),
            voice::Status::Connected => "Connected".to_owned(),
            voice::Status::Failed(why) => format!("Failed: {why}"),
        };
        let mut state = row(
            format!("Voice Server: {status_text}"),
            "Whether this server runs Simple Voice Chat and this client joined its voice \
             channel. Servers without it need nothing from you.",
        );
        state.enabled = false;
        let master = row(
            format!("{ENABLED} {}", on_off(s.enabled)),
            "Turns voice chat off completely. The change applies when you next join a world.",
        );

        let mic_name = error.as_ref().map_or_else(
            || device_name(&s.input_device),
            |_| "Unavailable".to_owned(),
        );
        let mut meter = meter(
            format!("Level: {:.0} dB", level.max(-99.0)),
            level_frac(level),
            (s.mode == Mode::Voice).then(|| level_frac(s.threshold_db)),
            match &error {
                Some(e) => format!("No microphone could be opened: {e}"),
                None => "The microphone's current level. Voice activation opens above the \
                         threshold."
                    .to_owned(),
            },
        );
        meter.enabled = false;
        let mut threshold = row_slider(
            THRESHOLD,
            format!("{THRESHOLD} {:.0} dB", s.threshold_db),
            ((s.threshold_db + 90.0) / 90.0).clamp(0.0, 1.0),
            "How loud you have to be for voice activation to open the microphone.",
        );
        threshold.enabled = s.mode == Mode::Voice;
        let microphone = vec![
            head("Microphone"),
            row(
                format!("{ACTIVATION} {}", s.mode.name()),
                "Push to Talk sends while its key is held (bind it under Controls, Key Binds); \
                 Voice Activation sends when you speak above the threshold.",
            ),
            row(
                format!("{MICROPHONE} {mic_name}"),
                "The capture device. Click to try the next one.",
            ),
            row_slider(
                MIC_VOLUME,
                format!("{MIC_VOLUME} {}", percent(s.mic_volume)),
                s.mic_volume / 2.0,
                "How much your microphone is amplified before it is sent.",
            ),
            threshold,
            meter,
            row(
                format!("{TEST_MIC} {}", on_off(test)),
                "Plays your microphone back to you, as others would hear it.",
            ),
            row(
                format!("{MUTE_MIC} {}", on_off(s.muted)),
                "Stops sending your voice. Also on the Mute/Unmute Microphone key (M unless changed in Key Binds).",
            ),
        ];
        let playback = vec![
            head("Playback"),
            row_slider(
                OUT_VOLUME,
                format!("{OUT_VOLUME} {}", percent(s.output_volume)),
                s.output_volume / 2.0,
                "How loud other players are, on top of the Voice/Speech volume.",
            ),
            row(
                format!("{OUTPUT} {}", device_name(&s.output_device)),
                "The playback device for all game audio.",
            ),
            row(
                format!("{DEAFEN} {}", on_off(s.deafened)),
                "Silences everyone and tells the server you are not listening. Also on the Deafen/Undeafen Voice Chat key (N unless changed in Key Binds).",
            ),
            row(REFRESH, "Looks for microphones and speakers again."),
        ];
        let interface = vec![
            head("On Screen"),
            row(
                format!("{HUD_ICON} {}", on_off(s.show_hud_icon)),
                "A microphone icon when you are talking, muted or deafened.",
            ),
            row(
                format!("{HEAD_ICONS} {}", on_off(s.show_head_icons)),
                "A mark above players who are speaking.",
            ),
        ];
        let mut all = vec![vec![state, master], microphone, playback, interface];
        if let Some(groups) = self.voice_group_rows() {
            all.insert(1, groups);
        }
        all
    }

    /// The default name for a new group, as SVC's group screen offers.
    fn own_group_name(&self) -> String {
        let name: String = format!("{}'s Group", self.username)
            .chars()
            .take(24)
            .collect();
        if voice::valid_group_name(&name) {
            name
        } else {
            "Group".to_owned()
        }
    }

    /// Eternal: Simple Voice Chat's groups (its `GroupScreen`), shown while
    /// connected to a server running it.
    fn voice_group_rows(&self) -> Option<Vec<Opt>> {
        let (connected, current, wrong, mut listed) = voice::with(|v| {
            let current = v
                .group
                .and_then(|id| v.groups.get(&id))
                .map(|g| g.name.clone());
            let listed: Vec<(String, bool)> = v
                .groups
                .values()
                .filter(|g| !g.hidden && Some(g.id) != v.group)
                .map(|g| (g.name.clone(), g.has_password))
                .collect();
            (v.svc_groups(), current, v.wrong_password, listed)
        });
        if !connected {
            return None;
        }
        listed.sort();
        let mut now = row(
            format!("Group: {}", current.as_deref().unwrap_or("None")),
            if wrong {
                "That group's password was wrong."
            } else {
                "Players in the same group hear each other wherever they are."
            },
        );
        now.enabled = false;
        let mut rows = vec![head("Groups"), now];
        if current.is_some() {
            rows.push(row(LEAVE_GROUP, "Back to talking with players near you."));
        } else {
            rows.push(row(
                format!("{CREATE_GROUP} {}", self.own_group_name()),
                "Makes a group with no password that others can join.",
            ));
        }
        for (name, locked) in listed.into_iter().take(MAX_LISTED_GROUPS) {
            let mut join = row(
                format!("{JOIN_GROUP} {name}"),
                if locked {
                    "This group has a password; join it with Simple Voice Chat's \
                     /voicechat join command in chat, or from an invite."
                } else {
                    "Joins this group."
                },
            );
            join.enabled = !locked;
            rows.push(join);
        }
        Some(rows)
    }

    pub fn apply_voice_click(&mut self, label: &str) {
        let name = |prefix: &str| label.starts_with(prefix);
        voice::with(|v| {
            let (inputs, outputs) = devices();
            if name(ACTIVATION) {
                v.settings.mode = v.settings.mode.next();
            } else if name(MICROPHONE) {
                v.settings.input_device = next_device(&inputs, &v.settings.input_device);
            } else if name(TEST_MIC) {
                v.test_mic = !v.test_mic;
                return;
            } else if name(MUTE_MIC) {
                v.settings.muted = !v.settings.muted;
            } else if name(OUTPUT) {
                v.settings.output_device = next_device(&outputs, &v.settings.output_device);
                eternal_audio::voice_out::set_preferred_output(Some(
                    v.settings.output_device.clone(),
                ));
            } else if name(DEAFEN) {
                v.settings.deafened = !v.settings.deafened;
            } else if name(HUD_ICON) {
                v.settings.show_hud_icon = !v.settings.show_hud_icon;
            } else if name(HEAD_ICONS) {
                v.settings.show_head_icons = !v.settings.show_head_icons;
            } else if let Some(group) = label.strip_prefix(JOIN_GROUP) {
                let group = group.trim();
                if let Some(id) = v
                    .groups
                    .values()
                    .find(|g| g.name == group && !g.has_password)
                    .map(|g| g.id)
                {
                    v.group_action = Some(voice::GroupAction::Join { id, password: None });
                }
                return;
            } else if let Some(group) = label.strip_prefix(CREATE_GROUP) {
                let group = group.trim();
                if voice::valid_group_name(group) {
                    v.group_action = Some(voice::GroupAction::Create {
                        name: group.to_owned(),
                        password: None,
                    });
                }
                return;
            } else if label == LEAVE_GROUP {
                v.group_action = Some(voice::GroupAction::Leave);
                return;
            } else if name(ENABLED) {
                v.settings.enabled = !v.settings.enabled;
            } else if label == REFRESH {
                *DEVICES
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                return;
            } else {
                return;
            }
            v.save();
        });
    }

    pub fn apply_voice_slider(&mut self, prefix: &str, f: f32) {
        voice::with(|v| {
            match prefix {
                MIC_VOLUME => {
                    v.settings.mic_volume = ((f * 2.0 * 20.0).round() / 20.0).clamp(0.0, 2.0)
                }
                OUT_VOLUME => {
                    v.settings.output_volume = ((f * 2.0 * 20.0).round() / 20.0).clamp(0.0, 2.0);
                }
                THRESHOLD => v.settings.threshold_db = (f * 90.0).round() - 90.0,
                _ => return,
            }
            v.save();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_cycle_through_the_default() {
        let list = vec!["A".to_owned(), "B".to_owned()];
        assert_eq!(next_device(&list, ""), "A");
        assert_eq!(next_device(&list, "A"), "B");
        assert_eq!(next_device(&list, "B"), "");
        assert_eq!(next_device(&[], ""), "");
        assert_eq!(device_name(""), "Default");
    }

    #[test]
    fn group_names_follow_simple_voice_chats_rule() {
        assert!(voice::valid_group_name("Steve's Group"));
        assert!(!voice::valid_group_name(""));
        assert!(!voice::valid_group_name(" lead"));
        assert!(!voice::valid_group_name("a\tb"));
        assert!(!voice::valid_group_name(&"x".repeat(25)));
    }

    #[test]
    fn meter_and_percent() {
        assert_eq!(level_frac(-100.0), 0.0);
        assert_eq!(level_frac(0.0), 1.0);
        assert_eq!(level_frac(-45.0), 0.5);
        assert_eq!(percent(1.5), "150%");
    }
}
