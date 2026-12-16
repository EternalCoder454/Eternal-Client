//! Eternal: `award_stats` decoding, for the Statistics screen. Each stat is
//! its type and the entry it counts, both by registry id, then the value
//! (`ClientboundAwardStatsPacket.STREAM_CODEC`, `Stat.STREAM_CODEC`).
//!
//! Items and mobs are named from the session version's own registry table.
//! Blocks and general statistics, which no table carries, use the native
//! lists, which 26.x shares; before 26.x those are left out.

use std::sync::OnceLock;

use crossbeam_channel::Sender;
use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::{ClientRegistry, Direction, PacketTable, Phase};
use pomme_registry::Registry;
use pomme_registry::builtin::{BlockKind, CustomStat, StatKind};

use super::NetworkEvent;
use super::handler::send_ordered;

/// One statistic: its type, the entry it counts (`minecraft:` dropped) and
/// its value.
#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub kind: StatKind,
    pub entry: String,
    pub value: i32,
}

fn award_stats_id() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    *ID.get_or_init(|| {
        PacketTable::native()
            .id(Phase::Game, Direction::Clientbound, "award_stats")
            .expect("award_stats in packet table")
    })
}

/// Decodes an `award_stats`; `None` for any other packet.
pub fn handle_raw_stats(
    packet_id: u32,
    payload: &[u8],
    event_tx: &Sender<NetworkEvent>,
) -> Option<DecodeResult<()>> {
    if packet_id != award_stats_id() {
        return None;
    }
    Some(read(payload).map(|stats| {
        send_ordered(event_tx, NetworkEvent::Stats(stats));
    }))
}

fn read(payload: &[u8]) -> DecodeResult<Vec<Stat>> {
    let mut r = Reader::new(payload);
    let stats = r.list(usize::MAX, |r| {
        let kind = r.varint()?;
        let entry = r.varint()?;
        let value = r.varint()? as i32;
        Ok((kind, entry, value))
    })?;
    r.ensure_eof()?;
    Ok(stats
        .into_iter()
        .filter_map(|(kind, entry, value)| {
            let kind = StatKind::from_u32(kind)?;
            Some(Stat {
                kind,
                entry: entry_name(kind, entry)?,
                value,
            })
        })
        .collect())
}

/// The name of the entry a stat of `kind` counts.
fn entry_name(kind: StatKind, id: u32) -> Option<String> {
    let protocol = eternal_core::version::session_protocol();
    let native = |registry| {
        pomme_protocol::RegistryTable::for_protocol(protocol)?
            .name_of(registry, id)
            .map(|name| name.trim_start_matches("minecraft:").to_owned())
    };
    // 26.1's protocol, the first 26.x.
    let shares_native = protocol >= 775;
    match kind {
        StatKind::Mined | StatKind::Custom if !shares_native => None,
        StatKind::Mined => {
            BlockKind::from_u32(id).map(|b| b.to_str().trim_start_matches("minecraft:").to_owned())
        }
        StatKind::Killed | StatKind::KilledBy => native(ClientRegistry::EntityType),
        StatKind::Custom => {
            CustomStat::from_u32(id).map(|s| s.to_str().trim_start_matches("minecraft:").to_owned())
        }
        _ => native(ClientRegistry::Item),
    }
}
