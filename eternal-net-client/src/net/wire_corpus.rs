//! Replays what each tested version's vanilla server sent during
//! `world/join` (`wire-fixtures/<version>/world/join.bin`, recorded by
//! `just wire-fixtures`) through the translation and the readers the
//! connection uses, in `connection.rs`'s order, so every version is checked
//! against bytes vanilla produced rather than hand-built frames.

use std::collections::BTreeSet;
use std::io::Read;

use eternal_world::block::BlockStateTable;
use pomme_protocol::chunk::ChunkPacket;
use pomme_protocol::configuration::ConfigPacket;
use pomme_protocol::section::Section;
use pomme_protocol::version::{ProtocolVersion, tested_versions};
use pomme_protocol::{Direction, PacketTable, Phase};

use super::chat::{ChatPacketError, InboundChat};
use super::chunk_batch::ChunkBatchSizeCalculator;
use super::config_wire::{ConfigFrame, Registries};
use super::sender::PacketSender;
use super::translate::TranslationSession;

/// Packets a version's join drops or misreads: the translation's deliberate
/// drops, and open bugs marked `TODO:`. A gap must still fail on every version
/// it names, so a fix forces its entry out.
const KNOWN_GAPS: &[Gap] = &[
    // TODO: one 26.3 registry element doesn't decode.
    gap("26.3", "26.4", "registry_data", "an element"),
    gap("1.20.1", "1.21.1", "recipe", "no native equivalent"),
    gap(
        "1.20.1",
        "1.21.1",
        "update_recipes",
        "no mechanical mapping",
    ),
    gap("1.20.1", "1.20.4", "update_advancements", "old-form icons"),
    gap("1.20.1", "1.20.2", "server_data", "never read"),
    gap("1.20.1", "1.20.1", "update_enabled_features", "never read"),
    gap("26.3", "26.4", "post_effects", "never read"),
];

struct Gap {
    /// Oldest and newest version it covers.
    versions: (&'static str, &'static str),
    /// The packet's name on the wire version.
    packet: &'static str,
    why: &'static str,
}

const fn gap(
    oldest: &'static str,
    newest: &'static str,
    packet: &'static str,
    why: &'static str,
) -> Gap {
    Gap {
        versions: (oldest, newest),
        packet,
        why,
    }
}

impl Gap {
    fn covers(&self, version: &ProtocolVersion, packet: &str) -> bool {
        let protocol = |name| ProtocolVersion::from_name(name).unwrap().protocol;
        let (oldest, newest) = (protocol(self.versions.0), protocol(self.versions.1));
        self.packet == packet && (oldest..=newest).contains(&version.protocol)
    }
}

#[test]
fn every_version_reads_its_join_traffic() {
    let _session = eternal_core::version::session_test_lock();
    let mut unexpected = Vec::new();
    let mut gaps_hit = BTreeSet::new();
    for version in tested_versions() {
        for (packet, error) in replay(&version) {
            match KNOWN_GAPS.iter().position(|g| g.covers(&version, &packet)) {
                Some(gap) => {
                    gaps_hit.insert((gap, version.name));
                }
                None => unexpected.push(format!("{} {packet}: {error}", version.name)),
            }
        }
    }
    for (i, gap) in KNOWN_GAPS.iter().enumerate() {
        for version in tested_versions() {
            if gap.covers(&version, gap.packet) && !gaps_hit.contains(&(i, version.name)) {
                unexpected.push(format!(
                    "{} {} ({}): reads now; drop it from KNOWN_GAPS",
                    version.name, gap.packet, gap.why
                ));
            }
        }
    }
    assert!(unexpected.is_empty(), "\n{}", unexpected.join("\n"));
}

/// Every frame of `version`'s fixture that the client would drop or misread,
/// as `(wire packet name, why)`.
fn replay(version: &ProtocolVersion) -> Vec<(String, String)> {
    let path = format!(
        "{}/src/net/wire-fixtures/{}/world/join.bin",
        env!("CARGO_MANIFEST_DIR"),
        version.name
    );
    let Ok(deflated) = std::fs::read(&path) else {
        let fix = format!("no fixture; run `just wire-fixtures {}`", version.name);
        return vec![("-".into(), fix)];
    };
    let mut bytes = Vec::new();
    flate2::read::DeflateDecoder::new(&deflated[..])
        .read_to_end(&mut bytes)
        .expect("fixture inflates");
    let records = pomme_protocol::capture::records(&bytes).expect("fixture records");

    let protocol = version.protocol;
    let wire = PacketTable::for_protocol(protocol).expect("wire table");
    let translation = TranslationSession::for_protocol(protocol);
    let mut session = Session::new(protocol);
    let mut failures = Vec::new();
    for (phase, frame) in records {
        let id = pomme_protocol::codec::Reader::new(frame).varint().unwrap();
        let packet = wire
            .name_of(phase, Direction::Clientbound, id)
            .unwrap_or("?")
            .to_owned();
        let read = match phase {
            Phase::Login => session.login(translation.as_ref(), frame),
            Phase::Configuration => session.config(translation.as_ref(), frame),
            _ => session.game(translation.as_ref(), frame),
        };
        if let Err(error) = read {
            failures.push((packet, error));
        }
    }
    let pre_1_20_5 = protocol <= ProtocolVersion::from_name("1.20.4").unwrap().protocol;
    if pre_1_20_5 && session.secure_chat.is_none() {
        failures.push(("server_data's secure-chat flag".into(), "not read".into()));
    }
    failures
}

/// The connection state the readers consult, built up as the frames arrive.
struct Session {
    protocol: i32,
    registries: Registries,
    inbound_chat: InboundChat,
    config_less_login: bool,
    sender: PacketSender,
    commands: super::commands::SharedCommandTree,
    batches: ChunkBatchSizeCalculator,
    events: crossbeam_channel::Sender<super::NetworkEvent>,
    events_rx: crossbeam_channel::Receiver<super::NetworkEvent>,
    /// The login dimension's section count, which every chunk must carry.
    sections: Option<u32>,
    /// The secure-chat flag a pre-1.20.5 `server_data` carried.
    secure_chat: Option<bool>,
    // Kept so the readers' sends succeed.
    _outbound: tokio::sync::mpsc::UnboundedReceiver<super::sender::Outbound>,
}

impl Session {
    fn new(protocol: i32) -> Self {
        let (out_tx, outbound) = tokio::sync::mpsc::unbounded_channel();
        let (events, events_rx) = crossbeam_channel::unbounded();
        Self {
            protocol,
            registries: Registries::default(),
            inbound_chat: InboundChat::for_protocol(protocol),
            config_less_login: true,
            sender: PacketSender::new(out_tx),
            commands: Default::default(),
            batches: ChunkBatchSizeCalculator::default(),
            events,
            events_rx,
            sections: None,
            secure_chat: None,
            _outbound: outbound,
        }
    }

    fn login(
        &mut self,
        translation: Option<&TranslationSession>,
        frame: &[u8],
    ) -> Result<(), String> {
        let mut frame = match translation {
            Some(t) => t.translate_login_frame(frame.into()),
            None => frame.into(),
        };
        // 26.4's `login_finished` ends with the options byte that
        // `login_sequence_778` reads; the classic reader stops before it.
        if translation.is_none() && self.protocol == 778 && frame.first() == Some(&2) {
            frame = frame[..frame.len() - 1].into();
        }
        pomme_protocol::login::read_frame(&frame)
            .map(drop)
            .map_err(|e| e.to_string())
    }

    fn config(
        &mut self,
        translation: Option<&TranslationSession>,
        frame: &[u8],
    ) -> Result<(), String> {
        let frames = match translation {
            Some(t) => t.translate_config_frame(frame.into()),
            None => vec![frame.into()],
        };
        for frame in frames {
            if !super::dialog::handle_raw_dialog_packet(Phase::Configuration, &frame, &self.events)
            {
                self.configure(&frame)?;
            }
        }
        Ok(())
    }

    /// The registry state `connection.rs`'s config loop keeps.
    fn configure(&mut self, frame: &[u8]) -> Result<(), String> {
        match super::config_wire::read(frame) {
            Some(Ok(ConfigFrame::Config(ConfigPacket::RegistryData(data)))) => {
                self.registries
                    .append(self.protocol, data)
                    .map_err(|e| e.to_string())?;
            }
            Some(Ok(ConfigFrame::Config(ConfigPacket::SelectKnownPacks(offered)))) => {
                self.registries.select_packs(self.protocol, &offered);
            }
            Some(Err(e)) => return Err(e.to_string()),
            _ => {}
        }
        Ok(())
    }

    fn game(
        &mut self,
        translation: Option<&TranslationSession>,
        frame: &[u8],
    ) -> Result<(), String> {
        // 1.20.1 carries the registries in its first game frame, `login`.
        if let Some(t) = translation.filter(|t| t.no_config_phase())
            && std::mem::take(&mut self.config_less_login)
        {
            let frames = t
                .split_login_registries(frame)
                .ok_or("no registries in the login frame")?;
            for frame in frames {
                self.configure(&frame)?;
            }
        }
        if let Some(flag) = translation.and_then(|t| t.server_data_secure_chat(frame)) {
            self.secure_chat = Some(flag);
        }
        let raw = match translation {
            Some(t) => t
                .translate_game_frame(frame.into())
                .ok_or("dropped by the translation")?,
            None => frame.into(),
        };

        let chat_types =
            super::connection::chat_types_from_registry_holder(&self.registries.holder);
        match super::chat::handle_raw_chat_packet(
            &raw,
            &self.events,
            &chat_types,
            &mut self.inbound_chat,
        ) {
            Some(Err(ChatPacketError::Malformed(e))) => return Err(e.to_string()),
            Some(Err(ChatPacketError::Disconnect(key))) => return Err(key.to_string()),
            Some(Ok(())) => return Ok(()),
            None => {}
        }
        if let Some(login) = super::lifecycle_wire::read_login(&raw) {
            self.inbound_chat.reset();
            let login = login.map_err(|e| e.to_string())?;
            super::lifecycle_wire::login_events(&login, &self.registries.holder, &self.events);
            self.sections = self.events_rx.try_iter().find_map(|event| match event {
                super::NetworkEvent::DimensionInfo(dimension) => Some(dimension.height / 16),
                _ => None,
            });
            return Ok(());
        }
        if super::dialog::handle_raw_dialog_packet(Phase::Game, &raw, &self.events) {
            return Ok(());
        }
        let blocks = BlockStateTable::for_protocol(self.protocol);
        if let Some((_, read)) = super::handler::decode_raw_game_packet(
            &raw,
            blocks,
            &self.registries.holder,
            &self.sender,
            &self.commands,
            &mut self.batches,
            &self.events,
        ) {
            read?;
            return self.chunk_sections(&raw, blocks);
        }
        if let Some(read) = super::read_raw_frame(&raw, super::connection::START_CONFIGURATION) {
            return read.map_err(|e| e.to_string());
        }
        if let Some(read) = super::read_raw_frame(&raw, pomme_protocol::tags::read) {
            return read.map(drop).map_err(|e| e.to_string());
        }
        Err("no reader claims it".into())
    }

    /// A chunk's sections as `Chunk::read` parses them once the world loads
    /// the column: exactly the login dimension's count, using up the buffer.
    /// A translation that misframes the sections still reads, just as garbage
    /// and more or fewer of them.
    fn chunk_sections(&self, raw: &[u8], blocks: BlockStateTable) -> Result<(), String> {
        let mut r = pomme_protocol::codec::Reader::new(raw);
        let id = r.varint().map_err(|e| e.to_string())?;
        let name = PacketTable::native()
            .name_of(Phase::Game, Direction::Clientbound, id)
            .unwrap_or_default();
        let Some(Ok(ChunkPacket::Level { sections, .. })) =
            pomme_protocol::chunk::read(name, &mut r)
        else {
            return Ok(());
        };
        let biomes = super::connection::biome_count(&self.registries.holder);
        let expected = self
            .sections
            .ok_or("a chunk before the login's dimension")?;
        let mut r = pomme_protocol::codec::Reader::new(&sections);
        let mut count = 0;
        while r.remaining() > 0 {
            Section::read(&mut r, blocks.state_count(), biomes).map_err(|e| e.to_string())?;
            count += 1;
        }
        if count != expected {
            return Err(format!("{count} sections, the dimension has {expected}"));
        }
        Ok(())
    }
}

/// Eternal: each game frame of every tested version's join, damaged as a
/// broken or hostile server might send it (cut short, bytes flipped, a
/// length made huge), read as the connection would, through the version's
/// translation: a malformed packet may be refused, never take the client
/// down.
#[test]
fn damaged_join_traffic_never_panics() {
    let _session = eternal_core::version::session_test_lock();
    let quiet = std::panic::take_hook();
    // Where each panic happened, for the failure message.
    static SITES: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());
    std::panic::set_hook(Box::new(|info| {
        let at = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| info.payload().downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        SITES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(format!("{at}: {message}"));
    }));
    let mut panics = BTreeSet::new();
    for version in tested_versions() {
        damage_join(&version, &mut panics);
    }
    std::panic::set_hook(quiet);
    let sites = SITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        panics.is_empty(),
        "damaged packets panicked the readers, at:\n{sites}\npackets:\n{}",
        panics.into_iter().collect::<Vec<_>>().join("\n")
    );
}

/// [`damaged_join_traffic_never_panics`] for one version, each panic noted
/// in `panics`.
fn damage_join(version: &ProtocolVersion, panics: &mut BTreeSet<String>) {
    let path = format!(
        "{}/src/net/wire-fixtures/{}/world/join.bin",
        env!("CARGO_MANIFEST_DIR"),
        version.name
    );
    let Ok(deflated) = std::fs::read(&path) else {
        return;
    };
    let mut bytes = Vec::new();
    flate2::read::DeflateDecoder::new(&deflated[..])
        .read_to_end(&mut bytes)
        .expect("fixture inflates");
    let records = pomme_protocol::capture::records(&bytes).expect("fixture records");
    let wire = PacketTable::for_protocol(version.protocol).expect("wire table");
    let translation = TranslationSession::for_protocol(version.protocol);
    let translation = translation.as_ref();

    // The state a real join builds, so damaged game frames meet the
    // registries and dimension they would.
    let mut session = Session::new(version.protocol);
    let mut games = Vec::new();
    for (phase, frame) in &records {
        let _ = match phase {
            Phase::Login => session.login(translation, frame),
            Phase::Configuration => session.config(translation, frame),
            _ => {
                games.push(frame.to_vec());
                session.game(translation, frame)
            }
        };
    }

    let mut seed = 0x2545_f491_u32 ^ version.protocol as u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for frame in &games {
        if frame.len() < 2 {
            continue;
        }
        let id = pomme_protocol::codec::Reader::new(frame)
            .varint()
            .unwrap_or(u32::MAX);
        let name = wire
            .name_of(Phase::Game, Direction::Clientbound, id)
            .unwrap_or("?");
        // The id's own bytes are kept, so the frame still goes to its reader.
        let id_len = frame.len() - {
            let mut r = pomme_protocol::codec::Reader::new(frame);
            let _ = r.varint();
            r.remaining()
        };
        for kind in 0..64u32 {
            let mut damaged = frame.clone();
            let body = damaged.len() - id_len;
            match kind % 4 {
                // Cut short.
                0 => damaged.truncate(id_len + (next() as usize % body.max(1))),
                // A few bytes flipped.
                1 => {
                    for _ in 0..1 + next() % 4 {
                        let at = id_len + next() as usize % body.max(1);
                        if let Some(b) = damaged.get_mut(at) {
                            *b ^= 1 << (next() % 8);
                        }
                    }
                }
                // A byte turned into the largest varint, as a count or length.
                2 => {
                    let at = id_len + next() as usize % body.max(1);
                    let end = (at + 1).min(damaged.len());
                    damaged.splice(at..end, [0xff, 0xff, 0xff, 0xff, 0x07]);
                }
                // Random bytes after the id.
                _ => {
                    damaged.truncate(id_len);
                    damaged.extend((0..next() % 64).map(|_| next() as u8));
                }
            }
            let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = session.game(translation, &damaged);
            }));
            if read.is_err() {
                panics.insert(format!("{} {name} (damage {})", version.name, kind % 4));
            }
            // What the readers sent on is dropped, as handled.
            while session.events_rx.try_recv().is_ok() {}
        }
    }
}
