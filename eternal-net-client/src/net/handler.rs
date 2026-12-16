use crossbeam_channel::{Sender, TrySendError};
use eternal_audio::CATEGORY_BLOCKS;
use eternal_core::components::Position;
// Eternal: in `eternal_game::entity::variants` (2026-12-15 crate split).
pub use eternal_game::entity::variants::variant_index;
use eternal_game::net::registry_holder::RegistryHolder;
use eternal_game::particle::{ExplosionBlockParticle, ServerParticleKind, TrackedExplosion};
use eternal_world::block::BlockStateTable;
use pomme_protocol::codec::{DecodeResult, Reader};

use super::NetworkEvent;
use super::commands::SharedCommandTree;
use super::sender::PacketSender;
use crate::net::chunk_batch::ChunkBatchSizeCalculator;

/// Queues an event the game thread must not lose. The connection's queue is
/// unbounded, so this never waits on the game thread; the block below only
/// runs for the small bounded queues unit tests use.
pub fn send_ordered(event_tx: &Sender<NetworkEvent>, event: NetworkEvent) {
    if let Err(TrySendError::Full(event)) = event_tx.try_send(event) {
        let block = || {
            let _ = event_tx.send(event);
        };
        match tokio::runtime::Handle::try_current() {
            Ok(rt) if rt.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(block)
            }
            _ => block(),
        }
    }
}

/// Hands a native-layout game frame to the reader that owns its packet.
/// Returns whether one took it.
pub fn handle_raw_game_packet(
    raw: &[u8],
    block_state_table: BlockStateTable,
    registry_holder: &RegistryHolder,
    sender: &PacketSender,
    shared_tree: &SharedCommandTree,
    batch_size_calculator: &mut ChunkBatchSizeCalculator,
    event_tx: &Sender<NetworkEvent>,
) -> bool {
    let decoded = decode_raw_game_packet(
        raw,
        block_state_table,
        registry_holder,
        sender,
        shared_tree,
        batch_size_calculator,
        event_tx,
    );
    if let Some((packet, Err(e))) = &decoded {
        tracing::warn!("Skipping malformed {packet} packet: {e}");
    }
    decoded.is_some()
}

/// The raw decoder that took `raw`, if any, and how its read went.
pub type RawDecode = Option<(&'static str, Result<(), String>)>;

/// Runs `raw` through the first raw decoder that claims it.
pub fn decode_raw_game_packet(
    raw: &[u8],
    block_state_table: BlockStateTable,
    registry_holder: &RegistryHolder,
    sender: &PacketSender,
    shared_tree: &SharedCommandTree,
    batch_size_calculator: &mut ChunkBatchSizeCalculator,
    event_tx: &Sender<NetworkEvent>,
) -> RawDecode {
    fn claimed<E: std::fmt::Display>(
        packet: &'static str,
        result: Option<Result<(), E>>,
    ) -> RawDecode {
        result.map(|r| (packet, r.map_err(|e| e.to_string())))
    }

    let mut cur = std::io::Cursor::new(raw);
    let packet_id = Reader::on_cursor(&mut cur, Reader::varint).ok()?;
    if let Some(decoded) = claimed(
        "recipe",
        super::recipe_wire::handle_raw_recipe_packet(packet_id, &mut cur, event_tx),
    ) {
        return Some(decoded);
    }

    let payload = &raw[cur.position() as usize..];
    claimed(
        "container",
        super::container_wire::handle_raw_container_packet(packet_id, payload, event_tx),
    )
    .or_else(|| {
        claimed(
            "hud",
            super::hud_wire::handle_raw_hud_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "scoreboard",
            super::scoreboard_wire::handle_raw_scoreboard_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "player_info",
            super::player_info_wire::handle_raw_player_info_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "sound",
            super::sound_wire::handle_raw_sound_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "lifecycle",
            super::lifecycle_wire::handle_raw_lifecycle_packet(
                packet_id,
                payload,
                registry_holder,
                sender,
                event_tx,
            ),
        )
    })
    .or_else(|| {
        claimed(
            "set_entity_data",
            super::entity_data::handle_raw_entity_data(
                packet_id,
                payload,
                registry_holder,
                event_tx,
            ),
        )
    })
    // Eternal: statistics, for the Statistics screen.
    .or_else(|| {
        claimed(
            "award_stats",
            super::stats_wire::handle_raw_stats(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "update_advancements",
            super::advancement_wire::handle_raw_advancements(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "entity",
            super::entity_wire::handle_raw_entity_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "player",
            super::player_wire::handle_raw_player_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "resource_pack",
            super::resource_pack_wire::handle_raw_resource_pack_packet(
                packet_id, payload, event_tx,
            ),
        )
    })
    .or_else(|| {
        claimed(
            "waypoint",
            super::waypoint_wire::handle_raw_waypoint_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "commands",
            super::commands_wire::handle_raw_commands_packet(
                packet_id,
                payload,
                shared_tree,
                event_tx,
            ),
        )
    })
    .or_else(|| {
        claimed(
            "border",
            super::border_wire::handle_raw_border_packet(packet_id, payload, event_tx),
        )
    })
    // Eternal: filled maps' pictures.
    .or_else(|| {
        claimed(
            "map",
            super::map_wire::handle_raw_map_packet(packet_id, payload, event_tx),
        )
    })
    // Eternal: packets pomme used to skip.
    .or_else(|| {
        claimed(
            "misc",
            super::misc_wire::handle_raw_misc_packet(packet_id, payload, event_tx),
        )
    })
    // Eternal: Simple Voice Chat's plugin messages.
    .or_else(|| {
        claimed(
            "voice",
            super::voice_wire::handle_raw_voice_packet(packet_id, payload),
        )
    })
    // Eternal: the test harness's server round trip (`synced`).
    .or_else(|| {
        let table = pomme_protocol::PacketTable::native();
        (table.name_of(
            pomme_protocol::Phase::Game,
            pomme_protocol::Direction::Clientbound,
            packet_id,
        ) == Some("pong_response"))
        .then(|| {
            if let Ok(bytes) = <[u8; 8]>::try_from(payload.get(..8).unwrap_or_default()) {
                LAST_PONG.store(
                    i64::from_be_bytes(bytes),
                    std::sync::atomic::Ordering::Release,
                );
            }
            ("pong", Ok(()))
        })
    })
    .or_else(|| ignored(packet_id).then_some(("ignored", Ok(()))))
    .or_else(|| {
        claimed(
            "block",
            super::block_wire::handle_raw_block_packet(
                packet_id,
                payload,
                block_state_table,
                event_tx,
            ),
        )
    })
    .or_else(|| {
        claimed(
            "chunk",
            super::chunk_wire::handle_raw_chunk_packet(
                packet_id,
                payload,
                sender,
                batch_size_calculator,
                event_tx,
                super::chunk_wire::ChunkParse::new(
                    super::connection::biome_count(registry_holder),
                    block_state_table.state_count(),
                ),
            ),
        )
    })
    .or_else(|| {
        (packet_id == explode_packet_id())
            .then(|| {
                claimed(
                    "explode",
                    Some(handle_raw_explode(&mut Reader::new(payload), event_tx)),
                )
            })
            .flatten()
    })
    .or_else(|| {
        (packet_id == level_particles_packet_id())
            .then(|| {
                let parsed = parse_level_particles(&mut Reader::new(payload)).map(|event| {
                    if let Some(event) = event {
                        send_ordered(event_tx, event);
                    }
                });
                claimed("level_particles", Some(parsed))
            })
            .flatten()
    })
}

/// Packets the client doesn't act on yet, skipped by id without decoding.
// TODO: features pomme lacks (world border, maps, ticking state, debug
// renderers and more).
const IGNORED_PACKETS: &[&str] = &[
    "custom_payload",
    "custom_report_details",
    "debug/block_value",
    "debug/chunk_value",
    "debug/entity_value",
    "debug/event",
    "debug_sample",
    "game_test_highlight_pos",
    "low_disk_space_warning",
    "player_combat_end",
    "player_combat_enter",
    "projectile_power",
    "tag_query",
    "test_instance_block_status",
];

/// Eternal: the id of the last `pong_response`, which only the test
/// harness's ping asks for.
pub static LAST_PONG: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

fn ignored(packet_id: u32) -> bool {
    use pomme_protocol::{Direction, PacketTable, Phase};

    PacketTable::native()
        .name_of(Phase::Game, Direction::Clientbound, packet_id)
        .is_some_and(|name| IGNORED_PACKETS.contains(&name))
}

/// Runs `raw` through [`handle_raw_game_packet`] with fresh connection
/// state: whether a raw handler took it, and what it sent back.
#[cfg(test)]
pub fn handle_raw_for_test(
    raw: &[u8],
    block_state_table: BlockStateTable,
    event_tx: &Sender<NetworkEvent>,
) -> (
    bool,
    tokio::sync::mpsc::UnboundedReceiver<eternal_game::net::sender::Outbound>,
) {
    let (out_tx, out_rx) = tokio::sync::mpsc::unbounded_channel();
    let took = handle_raw_game_packet(
        raw,
        block_state_table,
        &RegistryHolder::default(),
        &PacketSender::new(out_tx),
        &SharedCommandTree::default(),
        &mut ChunkBatchSizeCalculator::default(),
        event_tx,
    );
    (took, out_rx)
}

/// The tail of a `ClientboundExplodePacket`: what `handleExplosion` plays
/// and spawns at the center.
struct ExplosionEffects {
    /// A `particle_type` registry id.
    particle: Option<u32>,
    sound: Option<pomme_protocol::sound::SoundEvent>,
    block_particles: Vec<ExplosionBlockParticle>,
}

/// `ClientboundExplodePacket.STREAM_CODEC` (26.4) after the block count: the
/// optional explosion particle, the optional sound (none plays none) and the
/// weighted block particles.
fn parse_explosion_effects(r: &mut Reader) -> DecodeResult<ExplosionEffects> {
    let particle = r.optional(particle_id)?;
    let sound = r.optional(pomme_protocol::sound::sound_event)?;
    // `WeightedList.streamCodec` over `ExplosionParticleInfo`: the particle,
    // its scaling and speed, then the weight.
    let mut block_particles = Vec::new();
    for _ in 0..r.varint()? {
        block_particles.push(ExplosionBlockParticle {
            kind: ServerParticleKind::from_id(particle_id(r)?),
            scaling: r.f32()?,
            speed: r.f32()?,
            weight: r.varint()? as i32,
        });
    }
    Ok(ExplosionEffects {
        particle,
        sound,
        block_particles,
    })
}

/// Vanilla `ClientPacketListener.handleExplosion`: the sound (volume 4,
/// pitch `(1 + (r - r) * 0.2) * 0.7`, as blocks), the particle with a speed of
/// `(1, 0, 0)`, then the block particles to track. 26.4 sends the player's
/// knockback ahead of it, as `add_entity_motion`.
fn handle_raw_explode(r: &mut Reader, event_tx: &Sender<NetworkEvent>) -> DecodeResult<()> {
    let center = r.vec3()?;
    let radius = r.f32()?;
    let block_count = r.i32()?;

    if let Ok(effects) = parse_explosion_effects(r) {
        if let Some(sound) = effects.sound.and_then(super::sound_wire::native_sound_ref) {
            send_ordered(
                event_tx,
                NetworkEvent::PlaySound {
                    sound,
                    category: CATEGORY_BLOCKS,
                    pos: Position::new(center.x, center.y, center.z),
                    volume: 4.0,
                    pitch: (1.0 + (fastrand::f32() - fastrand::f32()) * 0.2) * 0.7,
                    seed: fastrand::u64(..),
                },
            );
        }
        if let Some(kind) = effects.particle.and_then(ServerParticleKind::from_id) {
            send_ordered(
                event_tx,
                NetworkEvent::LevelParticles {
                    kind,
                    override_limiter: false,
                    pos: center,
                    x_dist: 1.0,
                    y_dist: 0.0,
                    z_dist: 0.0,
                    max_speed: 1.0,
                    count: 0,
                },
            );
        }
        send_ordered(
            event_tx,
            NetworkEvent::TrackExplosion(TrackedExplosion {
                center,
                radius,
                block_count,
                particles: effects.block_particles,
            }),
        );
    }
    Ok(())
}

/// The native version whose explode layout [`handle_raw_explode`] reads.
#[cfg(test)]
const RAW_EXPLODE_LAYOUT: (&str, i32) = ("26.4", 778);

fn explode_packet_id() -> u32 {
    use pomme_protocol::{Direction, PacketTable, Phase};

    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        PacketTable::native()
            .id(Phase::Game, Direction::Clientbound, "explode")
            .expect("explode in packet table")
    })
}

/// A `ParticleTypes.STREAM_CODEC` value's type id, its options skipped.
fn particle_id(r: &mut Reader) -> DecodeResult<u32> {
    let at = r.pos();
    pomme_protocol::item::ItemCodec::native().skip(r, &pomme_protocol::item::PARTICLE_26_4)?;
    Reader::new(r.since(at)).varint()
}

/// `ClientboundLevelParticlesPacket.STREAM_CODEC` (:24): the particle with
/// its options, the two flags, the position, the spread, a speed per axis,
/// the count and how the client randomizes them.
// TODO: only the x speed is used and the randomization type is read past;
// 26.3 gives each axis its own speed and has two other randomizations.
fn parse_level_particles(r: &mut Reader) -> DecodeResult<Option<NetworkEvent>> {
    let type_id = particle_id(r)?;
    let override_limiter = r.bool()?;
    let _always_show = r.bool()?;
    let pos = r.vec3()?;
    let x_dist = r.f32()?;
    let y_dist = r.f32()?;
    let z_dist = r.f32()?;
    let max_speed = r.f32()?;
    let _y_max_speed = r.f32()?;
    let _z_max_speed = r.f32()?;
    let count = r.varint()?;
    let _randomization = r.varint()?;
    let Some(kind) = ServerParticleKind::from_id(type_id) else {
        return Ok(None);
    };
    Ok(Some(NetworkEvent::LevelParticles {
        kind,
        override_limiter,
        pos,
        x_dist,
        y_dist,
        z_dist,
        max_speed,
        count,
    }))
}

/// `ClientboundLevelParticles`' packet id from the vanilla-derived table.
fn level_particles_packet_id() -> u32 {
    use pomme_protocol::{Direction, PacketTable, Phase};

    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        PacketTable::native()
            .id(Phase::Game, Direction::Clientbound, "level_particles")
            .expect("level_particles in packet table")
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier, mpsc as std_mpsc};
    use std::time::Duration;

    use pomme_protocol::serverbound::GamePacket;
    use pomme_protocol::wire;

    use super::*;

    fn handle_raw(raw: &[u8], event_tx: &Sender<NetworkEvent>) -> bool {
        handle_raw_for_test(raw, BlockStateTable::native(), event_tx).0
    }

    /// A frame holding just the native id of clientbound packet `name`.
    fn native_frame(name: &str) -> Vec<u8> {
        use pomme_protocol::{Direction, PacketTable, Phase};

        let mut raw = Vec::new();
        let id = PacketTable::native().id(Phase::Game, Direction::Clientbound, name);
        wire::write_varint(&mut raw, id.unwrap());
        raw
    }

    fn assert_event_backpressures(
        queue: impl FnOnce(Sender<NetworkEvent>) + Send,
        assert_event: impl FnOnce(NetworkEvent),
    ) {
        let (event_tx, event_rx) = crossbeam_channel::bounded(1);
        event_tx.send(NetworkEvent::Connected).unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let (done_tx, done_rx) = std_mpsc::channel();

        std::thread::scope(|scope| {
            let worker_barrier = Arc::clone(&barrier);
            scope.spawn(move || {
                worker_barrier.wait();
                queue(event_tx);
                done_tx.send(()).unwrap();
            });

            barrier.wait();
            assert!(
                done_rx.recv_timeout(Duration::from_millis(20)).is_err(),
                "authoritative event must wait for queue capacity instead of being dropped"
            );
            assert!(matches!(event_rx.recv().unwrap(), NetworkEvent::Connected));
            done_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            assert_event(event_rx.recv().unwrap());
        });
    }

    #[test]
    fn forced_player_rotation_backpressures_instead_of_being_dropped() {
        assert_event_backpressures(
            |event_tx| {
                let mut raw = native_frame("player_rotation");
                raw.extend(45f32.to_be_bytes());
                raw.push(0);
                raw.extend(20f32.to_be_bytes());
                raw.push(0);
                assert!(handle_raw(&raw, &event_tx));
            },
            |event| {
                assert!(matches!(
                    event,
                    NetworkEvent::PlayerRotation {
                        y_rot: 45.0,
                        x_rot: 20.0,
                        relative_y: false,
                        relative_x: false,
                    }
                ));
            },
        );
    }

    #[test]
    fn authoritative_entity_motion_backpressures_instead_of_being_dropped() {
        let expected = glam::DVec3::new(0.125, 0.75, -0.25);
        assert_event_backpressures(
            move |event_tx| {
                send_ordered(
                    &event_tx,
                    NetworkEvent::EntityMotion {
                        id: 42,
                        velocity: expected,
                    },
                )
            },
            |event| {
                assert!(matches!(
                    event,
                    NetworkEvent::EntityMotion { id: 42, velocity } if velocity == expected
                ));
            },
        );
    }

    #[test]
    fn send_ordered_blocks_in_place_on_a_multi_thread_runtime() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        assert_event_backpressures(
            move |event_tx| {
                rt.block_on(async {
                    tokio::spawn(async move {
                        send_ordered(&event_tx, NetworkEvent::BlockChangedAck { seq: 3 })
                    })
                    .await
                    .unwrap()
                })
            },
            |event| assert!(matches!(event, NetworkEvent::BlockChangedAck { seq: 3 })),
        );
    }

    #[test]
    fn raw_explode_layout_matches_native() {
        let native = pomme_protocol::version::NATIVE;
        assert_eq!(
            (native.name, native.protocol),
            RAW_EXPLODE_LAYOUT,
            "re-check handle_raw_explode against the new native ClientboundExplodePacket"
        );
    }

    #[test]
    fn explosion_knockback_backpressures_instead_of_being_dropped() {
        // 26.4 sends an explosion's knockback as `add_entity_motion`.
        let expected = glam::DVec3::new(0.25, 0.5, -0.125);
        assert_event_backpressures(
            move |event_tx| {
                let mut raw = native_frame("add_entity_motion");
                wire::write_varint(&mut raw, 7);
                wire::write_lp_vec3(&mut raw, expected);
                assert!(handle_raw(&raw, &event_tx));
            },
            |event| {
                assert!(matches!(
                    event,
                    NetworkEvent::EntityImpulse { id: 7, impulse }
                        if (impulse - expected).length() < 1e-3
                ));
            },
        );
    }

    #[test]
    fn block_change_ack_backpressures_instead_of_being_dropped() {
        assert_event_backpressures(
            |event_tx| {
                let mut raw = native_frame("block_changed_ack");
                wire::write_varint(&mut raw, 17);
                assert!(handle_raw(&raw, &event_tx));
            },
            |event| assert!(matches!(event, NetworkEvent::BlockChangedAck { seq: 17 })),
        );
    }

    #[test]
    fn play_ping_is_queued_for_ordered_app_thread_handling() {
        let (event_tx, event_rx) = crossbeam_channel::bounded(1);
        let mut raw = native_frame("ping");
        raw.extend(0x1234_5678i32.to_be_bytes());
        let (took, mut out_rx) = handle_raw_for_test(&raw, BlockStateTable::native(), &event_tx);
        assert!(took);

        assert!(matches!(
            event_rx.recv().unwrap(),
            NetworkEvent::Ping { id: 0x1234_5678 }
        ));
        assert!(
            out_rx.try_recv().is_err(),
            "network task must not pong immediately"
        );
    }

    #[test]
    fn chunk_batch_finished_acks_on_the_network_thread() {
        let (event_tx, _event_rx) = crossbeam_channel::bounded(1);
        let mut raw = native_frame("chunk_batch_finished");
        wire::write_varint(&mut raw, 16);
        let (took, mut out_rx) = handle_raw_for_test(&raw, BlockStateTable::native(), &event_tx);
        assert!(took);
        assert!(matches!(
            out_rx.try_recv(),
            Ok(eternal_game::net::sender::Outbound::Packet(packet))
                if matches!(*packet, GamePacket::ChunkBatchReceived { .. })
        ));
    }

    #[test]
    fn set_held_slot_emits_authoritative_hotbar_selection() {
        let (event_tx, event_rx) = crossbeam_channel::bounded(1);
        let receive = |slot| {
            let mut raw = native_frame("set_held_slot");
            wire::write_varint(&mut raw, slot);
            assert!(handle_raw(&raw, &event_tx));
        };

        receive(5);
        assert!(matches!(
            event_rx.recv().unwrap(),
            NetworkEvent::HeldSlot { slot: 5 }
        ));

        for invalid in [9, u32::MAX] {
            receive(invalid);
            assert!(matches!(
                event_rx.try_recv(),
                Err(crossbeam_channel::TryRecvError::Empty)
            ));
        }
    }

    /// A 26.4 `explode` up to its effects: center, radius, block count.
    fn explosion_prefix() -> Vec<u8> {
        let mut raw = Vec::new();
        wire::write_varint(&mut raw, explode_packet_id());
        for value in [12.5_f64, 64.0, -3.25] {
            raw.extend_from_slice(&value.to_be_bytes());
        }
        raw.extend_from_slice(&4.0_f32.to_be_bytes());
        raw.extend_from_slice(&7_i32.to_be_bytes());
        raw
    }

    #[test]
    fn raw_native_explosion_with_an_unreadable_tail_is_consumed_without_event() {
        let mut raw = explosion_prefix();
        raw.push(0xff);

        let (tx, rx) = crossbeam_channel::bounded(1);
        assert!(handle_raw(&raw, &tx));
        assert!(matches!(
            rx.try_recv(),
            Err(crossbeam_channel::TryRecvError::Empty)
        ));
    }
}
