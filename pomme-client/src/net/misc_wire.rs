//! Eternal: the clientbound packets pomme used to skip (`bundle_delimiter`,
//! `block_destruction`, `set_entity_link`, `player_look_at`,
//! `set_default_spawn_position`, `change_difficulty`, `game_rule_values`,
//! `server_data`, `select_advancements_tab`, `custom_chat_completions`),
//! decoded from their 26.4 `STREAM_CODEC`s.

use crossbeam_channel::Sender;
use pomme_protocol::codec::{DecodeResult, Reader};

use super::NetworkEvent;
use super::handler::send_ordered;
use crate::chat_component::ComponentText;
use crate::position::BlockPos;

const MAX_STRING: usize = 32767;

/// Where `player_look_at` aims.
#[derive(Clone, Debug, PartialEq)]
pub enum LookTarget {
    Position([f64; 3]),
    /// An entity, at its feet or eyes (`toAnchor`), with the packet's
    /// position as the fallback if the entity is unknown.
    Entity {
        id: i32,
        eyes: bool,
        fallback: [f64; 3],
    },
}

/// `ClientboundCustomChatCompletionsPacket.Action`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompletionAction {
    Add,
    Remove,
    Set,
}

/// `LevelData.RespawnData`.
#[derive(Clone, Debug, PartialEq)]
pub struct RespawnData {
    pub dimension: String,
    pub pos: BlockPos,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ServerEvent {
    BlockDestruction {
        breaker: i32,
        pos: BlockPos,
        progress: i8,
    },
    EntityLink {
        source: i32,
        dest: i32,
    },
    LookAt {
        from_eyes: bool,
        target: LookTarget,
    },
    DefaultSpawn(RespawnData),
    Difficulty {
        difficulty: u8,
        locked: bool,
    },
    GameRules(Vec<(String, String)>),
    ServerData {
        motd: String,
        icon: Option<Vec<u8>>,
    },
    SelectAdvancementsTab(String),
    CustomCompletions {
        action: CompletionAction,
        entries: Vec<String>,
    },
}

/// Decodes one of these packets; `None` for any other packet.
pub(super) fn handle_raw_misc_packet(
    packet_id: u32,
    payload: &[u8],
    event_tx: &Sender<NetworkEvent>,
) -> Option<DecodeResult<()>> {
    Some(
        super::read_raw_packet(packet_id, payload, read)?.map(|event| {
            send_ordered(event_tx, event);
        }),
    )
}

fn read(name: &str, r: &mut Reader) -> Option<DecodeResult<NetworkEvent>> {
    if name == "bundle_delimiter" {
        return Some(Ok(NetworkEvent::BundleDelimiter));
    }
    read_server_event(name, r).map(|e| e.map(NetworkEvent::Server))
}

pub(crate) fn read_server_event(name: &str, r: &mut Reader) -> Option<DecodeResult<ServerEvent>> {
    Some(match name {
        "block_destruction" => (|| {
            let breaker = r.var_i32()?;
            let (x, y, z) = r.block_pos()?;
            Ok(ServerEvent::BlockDestruction {
                breaker,
                pos: BlockPos::new(x, y, z),
                progress: r.i8()?,
            })
        })(),
        "set_entity_link" => (|| {
            Ok(ServerEvent::EntityLink {
                source: r.i32()?,
                dest: r.i32()?,
            })
        })(),
        "player_look_at" => read_look_at(r),
        "set_default_spawn_position" => (|| {
            let dimension = r.identifier()?.to_owned();
            let (x, y, z) = r.block_pos()?;
            Ok(ServerEvent::DefaultSpawn(RespawnData {
                dimension,
                pos: BlockPos::new(x, y, z),
                yaw: r.f32()?,
                pitch: r.f32()?,
            }))
        })(),
        "change_difficulty" => (|| {
            Ok(ServerEvent::Difficulty {
                // `ByIdMap.OutOfBoundsStrategy.WRAP` over four difficulties.
                difficulty: (r.varint()? % 4) as u8,
                locked: r.bool()?,
            })
        })(),
        "game_rule_values" => (|| {
            let n = r.len(usize::MAX)?;
            let mut values = Vec::new();
            for _ in 0..n {
                let key = r.identifier()?.to_owned();
                values.push((key, r.utf(MAX_STRING)?.to_owned()));
            }
            Ok(ServerEvent::GameRules(values))
        })(),
        "server_data" => (|| {
            let motd = match super::chat::read_component(r.nbt()?, &mut 0) {
                Ok(c) => c.plain_text(),
                Err(_) => String::new(),
            };
            let icon = r.optional(|r| Ok(r.byte_array(usize::MAX)?.to_vec()))?;
            Ok(ServerEvent::ServerData { motd, icon })
        })(),
        "select_advancements_tab" => r
            .identifier()
            .map(|id| ServerEvent::SelectAdvancementsTab(id.to_owned())),
        "custom_chat_completions" => (|| {
            let action = match r.varint()? {
                0 => CompletionAction::Add,
                1 => CompletionAction::Remove,
                2 => CompletionAction::Set,
                _ => return Err(r.error("unknown completion action")),
            };
            let entries = r.list(usize::MAX, |r| Ok(r.utf(MAX_STRING)?.to_owned()))?;
            Ok(ServerEvent::CustomCompletions { action, entries })
        })(),
        _ => return None,
    })
}

/// `ClientboundPlayerLookAtPacket(FriendlyByteBuf)`.
fn read_look_at(r: &mut Reader) -> DecodeResult<ServerEvent> {
    let from_eyes = r.varint()? == 1;
    let fallback = [r.f64()?, r.f64()?, r.f64()?];
    let target = if r.bool()? {
        let id = r.var_i32()?;
        LookTarget::Entity {
            id,
            eyes: r.varint()? == 1,
            fallback,
        }
    } else {
        LookTarget::Position(fallback)
    };
    Ok(ServerEvent::LookAt { from_eyes, target })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(out: &mut Vec<u8>, mut v: u32) {
        loop {
            if v < 0x80 {
                out.push(v as u8);
                return;
            }
            out.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
    }

    fn string(out: &mut Vec<u8>, s: &str) {
        varint(out, s.len() as u32);
        out.extend_from_slice(s.as_bytes());
    }

    fn decode(name: &str, bytes: &[u8]) -> ServerEvent {
        let mut r = Reader::new(bytes);
        let e = read_server_event(name, &mut r).unwrap().unwrap();
        r.ensure_eof().unwrap();
        e
    }

    #[test]
    fn block_destruction_reads_breaker_pos_and_stage() {
        let mut b = Vec::new();
        varint(&mut b, 7);
        let packed: i64 =
            ((3_i64 & 0x3FF_FFFF) << 38) | ((-5_i64 & 0x3FF_FFFF) << 12) | (64 & 0xFFF);
        b.extend_from_slice(&packed.to_be_bytes());
        b.push(4);
        assert_eq!(
            decode("block_destruction", &b),
            ServerEvent::BlockDestruction {
                breaker: 7,
                pos: BlockPos::new(3, 64, -5),
                progress: 4
            }
        );
    }

    #[test]
    fn entity_link_reads_two_plain_ints() {
        let mut b = Vec::new();
        b.extend_from_slice(&12_i32.to_be_bytes());
        b.extend_from_slice(&(-1_i32).to_be_bytes());
        assert_eq!(
            decode("set_entity_link", &b),
            ServerEvent::EntityLink {
                source: 12,
                dest: -1
            }
        );
    }

    #[test]
    fn look_at_a_position_and_an_entity() {
        let mut b = vec![1]; // eyes
        for v in [1.0_f64, 2.0, 3.0] {
            b.extend_from_slice(&v.to_be_bytes());
        }
        b.push(0);
        assert_eq!(
            decode("player_look_at", &b),
            ServerEvent::LookAt {
                from_eyes: true,
                target: LookTarget::Position([1.0, 2.0, 3.0])
            }
        );
        let mut b = vec![0];
        for v in [1.0_f64, 2.0, 3.0] {
            b.extend_from_slice(&v.to_be_bytes());
        }
        b.push(1);
        varint(&mut b, 9);
        varint(&mut b, 1);
        assert_eq!(
            decode("player_look_at", &b),
            ServerEvent::LookAt {
                from_eyes: false,
                target: LookTarget::Entity {
                    id: 9,
                    eyes: true,
                    fallback: [1.0, 2.0, 3.0]
                }
            }
        );
    }

    #[test]
    fn spawn_difficulty_rules_and_tab() {
        let mut b = Vec::new();
        string(&mut b, "minecraft:overworld");
        b.extend_from_slice(&((10_i64 << 38) | (20_i64 << 12) | 70).to_be_bytes());
        b.extend_from_slice(&90.0_f32.to_be_bytes());
        b.extend_from_slice(&0.0_f32.to_be_bytes());
        assert_eq!(
            decode("set_default_spawn_position", &b),
            ServerEvent::DefaultSpawn(RespawnData {
                dimension: "minecraft:overworld".into(),
                pos: BlockPos::new(10, 70, 20),
                yaw: 90.0,
                pitch: 0.0
            })
        );
        assert_eq!(
            decode("change_difficulty", &[3, 1]),
            ServerEvent::Difficulty {
                difficulty: 3,
                locked: true
            }
        );
        let mut b = Vec::new();
        varint(&mut b, 1);
        string(&mut b, "minecraft:reduced_debug_info");
        string(&mut b, "true");
        assert_eq!(
            decode("game_rule_values", &b),
            ServerEvent::GameRules(vec![("minecraft:reduced_debug_info".into(), "true".into())])
        );
        let mut b = Vec::new();
        string(&mut b, "minecraft:story/root");
        assert_eq!(
            decode("select_advancements_tab", &b),
            ServerEvent::SelectAdvancementsTab("minecraft:story/root".into())
        );
    }

    #[test]
    fn custom_completions_read_an_action_and_entries() {
        let mut b = Vec::new();
        varint(&mut b, 2);
        varint(&mut b, 2);
        string(&mut b, "alpha");
        string(&mut b, "beta");
        assert_eq!(
            decode("custom_chat_completions", &b),
            ServerEvent::CustomCompletions {
                action: CompletionAction::Set,
                entries: vec!["alpha".into(), "beta".into()]
            }
        );
    }
}
