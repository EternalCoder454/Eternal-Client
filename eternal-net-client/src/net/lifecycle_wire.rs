//! Connection lifecycle packets (join, respawn, keep-alive, teleports, time),
//! decoded by pomme for every session: translated frames already carry the
//! native layout, and their registry ids index the session's own synced
//! registries.

use crossbeam_channel::Sender;
use eternal_game::net::registry_holder::RegistryHolder;
use eternal_game::world::block::model::CardinalLightType;
use eternal_text::chat_component::ComponentText;
use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::lifecycle::{self, LifecyclePacket, Login, SpawnInfo};
use pomme_protocol::serverbound::GamePacket;
use pomme_protocol::{Direction, PacketTable, Phase};
use pomme_registry::identifier::Identifier;
use simdnbt::owned::NbtCompound;

use super::chat_security::ProfileKeyServices;
use super::handler::send_ordered;
use super::sender::PacketSender;
use super::{DimensionInfo, NetworkEvent};

/// Decodes a lifecycle packet other than `login`, which the game loop reads
/// itself; `None` for any other packet.
pub fn handle_raw_lifecycle_packet(
    packet_id: u32,
    payload: &[u8],
    registry_holder: &RegistryHolder,
    sender: &PacketSender,
    event_tx: &Sender<NetworkEvent>,
) -> Option<DecodeResult<()>> {
    let read: super::RawRead<LifecyclePacket> = |name, r| match name {
        "login" => None,
        _ => lifecycle::read(name, r),
    };
    Some(
        super::read_raw_packet(packet_id, payload, read)?
            .map(|packet| handle(packet, registry_holder, sender, event_tx)),
    )
}

/// A native `login` frame, for the game loop; `None` for any other packet.
pub fn read_login(raw: &[u8]) -> Option<DecodeResult<Login>> {
    Some(read_native(raw, "login")?.map(|packet| match packet {
        LifecyclePacket::Login(login) => login,
        _ => unreachable!("a login frame decodes as Login"),
    }))
}

/// The reason of a native `disconnect` frame; `None` for any other packet.
pub fn read_disconnect(raw: &[u8]) -> Option<String> {
    match read_native(raw, "disconnect")? {
        Ok(LifecyclePacket::Disconnect(reason)) => Some(disconnect_reason(&reason)),
        _ => None,
    }
}

/// A native game frame of packet `name`; `None` for any other packet.
fn read_native(raw: &[u8], name: &str) -> Option<DecodeResult<LifecyclePacket>> {
    let mut r = Reader::new(raw);
    let id = r.varint().ok()?;
    if PacketTable::native().name_of(Phase::Game, Direction::Clientbound, id)? != name {
        return None;
    }
    super::read_raw_packet(id, &raw[r.pos()..], lifecycle::read)
}

/// A disconnect reason, a text component as NBT, as plain text. Legacy `§`
/// codes inside its text (common in plugin kicks) are taken out too, as the
/// login-phase reason's are, rather than drawn as characters.
pub fn disconnect_reason(nbt: &[u8]) -> String {
    super::chat::read_component(nbt, &mut 0)
        .map(|reason| eternal_text::text::strip_formatting(&reason.plain_text()))
        .unwrap_or_default()
}

/// The events a join sends, `online_mode` already settled by the game loop.
pub fn login_events(
    login: &Login,
    registry_holder: &RegistryHolder,
    event_tx: &Sender<NetworkEvent>,
) {
    spawn_events(&login.spawn, true, registry_holder, event_tx);
    send_ordered(
        event_tx,
        NetworkEvent::ServerViewDistance {
            distance: login.chunk_radius,
        },
    );
    send_ordered(
        event_tx,
        NetworkEvent::ServerSimulationDistance {
            distance: login.simulation_distance,
        },
    );
    send_ordered(
        event_tx,
        NetworkEvent::PlayerLogin {
            entity_id: login.player_id,
            hardcore: login.hardcore,
            show_death_screen: login.show_death_screen,
            online_mode: login.online_mode,
        },
    );
    send_secure_chat(login.enforces_secure_chat, event_tx);
}

/// Vanilla `ClientPacketListener.enforcesSecureChat`: the server's flag
/// counts only while profile keys can be validated.
pub fn send_secure_chat(server_enforces: bool, event_tx: &Sender<NetworkEvent>) {
    send_ordered(
        event_tx,
        NetworkEvent::SecureChatEnforced {
            enforced: ProfileKeyServices::get().is_some() && server_enforces,
        },
    );
}

fn handle(
    packet: LifecyclePacket,
    registry_holder: &RegistryHolder,
    sender: &PacketSender,
    event_tx: &Sender<NetworkEvent>,
) {
    match packet {
        LifecyclePacket::Login(_) => unreachable!("the game loop reads login"),
        LifecyclePacket::Respawn {
            spawn,
            data_to_keep,
        } => {
            send_ordered(
                event_tx,
                NetworkEvent::PlayerRespawned {
                    keep_entity_data: data_to_keep & 2 != 0,
                    keep_attribute_modifiers: data_to_keep & 1 != 0,
                },
            );
            spawn_events(&spawn, false, registry_holder, event_tx);
            // Vanilla recreates the player on respawn; the server re-sends any
            // effects kept across it.
            send_ordered(event_tx, NetworkEvent::ClearMobEffects);
        }
        LifecyclePacket::KeepAlive(id) => {
            sender.send(GamePacket::KeepAlive { id });
        }
        // Vanilla `handlePing` pongs from the main thread, in order with the
        // other main-thread packets.
        LifecyclePacket::Ping(id) => send_ordered(event_tx, NetworkEvent::Ping { id: id as u32 }),
        LifecyclePacket::Disconnect(reason) => {
            let reason = disconnect_reason(&reason);
            tracing::warn!("Disconnected: {reason}");
            send_ordered(event_tx, NetworkEvent::Disconnected { reason });
        }
        // Acknowledged on the game thread once the correction is applied.
        LifecyclePacket::PlayerPosition {
            id,
            change,
            relative,
        } => send_ordered(
            event_tx,
            NetworkEvent::PlayerPosition {
                id,
                change,
                relative,
            },
        ),
        LifecyclePacket::PlayerRotation {
            y_rot,
            relative_y,
            x_rot,
            relative_x,
        } => send_ordered(
            event_tx,
            NetworkEvent::PlayerRotation {
                y_rot,
                relative_y,
                x_rot,
                relative_x,
            },
        ),
        LifecyclePacket::SetTime { game_time, clocks } => {
            let names = registry_holder.get(&Identifier::new("minecraft:world_clock"));
            let clocks = clocks
                .into_iter()
                .filter_map(|(id, state)| {
                    let (name, _) = names?.map.get_index(id as usize)?;
                    Some((name.to_string(), state))
                })
                .collect();
            send_ordered(
                event_tx,
                NetworkEvent::TimeUpdate {
                    game_time: game_time as u64,
                    clocks,
                },
            );
        }
        LifecyclePacket::TickingState { tick_rate, frozen } => {
            send_ordered(event_tx, NetworkEvent::TickingState { tick_rate, frozen });
        }
        LifecyclePacket::TickingStep(ticks) => {
            send_ordered(event_tx, NetworkEvent::TickingStep { ticks });
        }
        LifecyclePacket::SimulationDistance(distance) => {
            send_ordered(
                event_tx,
                NetworkEvent::ServerSimulationDistance { distance },
            );
        }
    }
}

/// What login and respawn share: the dimension and the game modes.
fn spawn_events(
    spawn: &SpawnInfo,
    login: bool,
    registry_holder: &RegistryHolder,
    event_tx: &Sender<NetworkEvent>,
) {
    // Eternal: first, so the cache key is reset before the level is.
    let type_name = registry_holder
        .name(
            &super::environment_wire::DIMENSION_TYPE_REGISTRY.into(),
            spawn.dimension_type,
        )
        .map(ToString::to_string)
        .unwrap_or_else(|| spawn.dimension_type.to_string());
    send_ordered(
        event_tx,
        NetworkEvent::WorldIdentity {
            // 26.4 stopped sending the hashed seed; the world is told apart
            // as an unseeded one.
            seed: 0,
            dimension_type: type_name,
            flat: spawn.is_flat,
            sea_level: spawn.sea_level,
        },
    );
    match registry_holder.entry(
        &super::environment_wire::DIMENSION_TYPE_REGISTRY.into(),
        spawn.dimension_type,
    ) {
        Some((_, dim)) => {
            let info = dimension_info(dim, &spawn.dimension, spawn.is_flat, registry_holder);
            // Eternal: chunks behind this event parse with its shape.
            if let NetworkEvent::DimensionInfo(d) = &info {
                super::level_shape::set_dimension(d.height, d.min_y);
            }
            send_ordered(event_tx, info);
        }
        None => tracing::error!("Unknown dimension_type {}", spawn.dimension_type),
    }
    send_ordered(
        event_tx,
        NetworkEvent::DimensionName {
            name: spawn.dimension.clone(),
            login,
        },
    );
    send_ordered(
        event_tx,
        NetworkEvent::GameModeChanged {
            game_mode: super::game_type(spawn.game_type.into()),
            previous: Some(
                spawn
                    .previous_game_type
                    .map(|id| super::game_type(id.into())),
            ),
        },
    );
}

/// Dimension info from a login/respawn registry entry. Missing `has_skylight`
/// defaults to true; missing `cardinal_light` defaults to vanilla's `default`.
fn dimension_info(
    dim: &NbtCompound,
    dimension: &str,
    flat: bool,
    registries: &RegistryHolder,
) -> NetworkEvent {
    let string = |key: &str| {
        dim.get(key)
            .and_then(|tag| tag.string())
            .map(|value| value.to_str().into_owned())
    };
    let flag = |key: &str| dim.get(key).and_then(|tag| tag.byte()).map(|b| b != 0);
    let has_skylight = flag("has_skylight").unwrap_or(true);
    // Vanilla `Level.canHaveWeather`, which names the end.
    let has_weather =
        has_skylight && !flag("has_ceiling").unwrap_or(false) && dimension != "minecraft:the_end";
    let (height, min_y) = dimension_bounds(dim.int("height"), dim.int("min_y"));
    NetworkEvent::DimensionInfo(DimensionInfo {
        height,
        min_y,
        has_skylight,
        cardinal_light: match string("cardinal_light").as_deref() {
            Some("nether") => CardinalLightType::Nether,
            _ => CardinalLightType::Default,
        },
        ambient_light: dim
            .get("ambient_light")
            .and_then(|tag| tag.float())
            .unwrap_or(0.0),
        default_clock: string("default_clock"),
        flat,
        environment: Box::new(super::environment_wire::environment(
            dim,
            registries,
            has_weather,
        )),
    })
}

#[cfg(test)]
mod tests {
    use simdnbt::owned::NbtTag;

    use super::*;

    fn dimension(extra: &[(&str, NbtTag)]) -> NbtCompound {
        let mut dimension = NbtCompound::new();
        dimension.insert("height", 384);
        dimension.insert("min_y", -64);
        for (key, tag) in extra {
            dimension.insert(*key, tag.clone());
        }
        dimension
    }

    #[test]
    fn set_time_names_clocks_by_the_synced_registry() {
        use pomme_protocol::lifecycle::ClockState;
        use simdnbt::owned::NbtCompound;

        let mut registries = RegistryHolder::default();
        registries.append(
            Identifier::new("minecraft:world_clock"),
            ["minecraft:overworld", "minecraft:the_end"]
                .map(|name| (Identifier::new(name), Some(NbtCompound::new())))
                .into(),
        );
        let state = |total_ticks| ClockState {
            total_ticks,
            partial_tick: 0.0,
            rate: 1.0,
        };
        let (event_tx, event_rx) = crossbeam_channel::unbounded();
        let (out_tx, _out_rx) = tokio::sync::mpsc::unbounded_channel();
        handle(
            LifecyclePacket::SetTime {
                game_time: 10,
                clocks: vec![(1, state(300)), (0, state(6000)), (7, state(1))],
            },
            &registries,
            &PacketSender::new(out_tx),
            &event_tx,
        );
        let Ok(NetworkEvent::TimeUpdate { game_time, clocks }) = event_rx.try_recv() else {
            panic!("expected TimeUpdate");
        };
        assert_eq!(game_time, 10);
        assert_eq!(
            clocks,
            [
                ("minecraft:the_end".to_owned(), state(300)),
                ("minecraft:overworld".to_owned(), state(6000)),
            ]
        );
    }

    #[test]
    fn dimension_info_reads_vanilla_extras() {
        let NetworkEvent::DimensionInfo(DimensionInfo {
            height,
            min_y,
            has_skylight,
            cardinal_light,
            ambient_light,
            default_clock,
            ..
        }) = dimension_info(
            &dimension(&[
                ("has_skylight", NbtTag::Byte(1)),
                ("cardinal_light", NbtTag::String("nether".into())),
                ("ambient_light", NbtTag::Float(0.1)),
                (
                    "timelines",
                    NbtTag::String("#minecraft:in_overworld".into()),
                ),
                (
                    "default_clock",
                    NbtTag::String("minecraft:overworld".into()),
                ),
            ]),
            "minecraft:overworld",
            false,
            &RegistryHolder::default(),
        )
        else {
            panic!("dimension_info returned the wrong event variant");
        };
        assert_eq!((height, min_y, has_skylight), (384, -64, true));
        assert_eq!(cardinal_light, CardinalLightType::Nether);
        assert_eq!(ambient_light, 0.1);
        assert_eq!(default_clock.as_deref(), Some("minecraft:overworld"));
    }

    #[test]
    fn dimension_info_defaults_like_vanilla() {
        let NetworkEvent::DimensionInfo(DimensionInfo {
            has_skylight,
            cardinal_light,
            ambient_light,
            default_clock,
            ..
        }) = dimension_info(
            &dimension(&[]),
            "minecraft:overworld",
            false,
            &RegistryHolder::default(),
        )
        else {
            panic!("dimension_info returned the wrong event variant");
        };
        assert!(has_skylight);
        assert_eq!(cardinal_light, CardinalLightType::Default);
        assert_eq!(ambient_light, 0.0);
        assert_eq!(default_clock, None);
    }

    /// A frozen game thread must not stop keep-alives: the queue takes every
    /// event without a reader, keep-alives are answered on the spot, and
    /// the events stay in the order they arrived.
    #[test]
    fn keep_alive_is_answered_while_the_game_thread_never_drains() {
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (event_tx, event_rx) = crossbeam_channel::unbounded();
            let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel();
            let sender = PacketSender::new(out_tx);
            let registries = RegistryHolder::default();
            // Far past the old 256 slots, with keep-alives in the middle.
            for id in 0..2000i64 {
                if id % 500 == 250 {
                    handle(
                        LifecyclePacket::KeepAlive(id),
                        &registries,
                        &sender,
                        &event_tx,
                    );
                }
                handle(
                    LifecyclePacket::Ping(id as i32),
                    &registries,
                    &sender,
                    &event_tx,
                );
            }
            let mut answered = Vec::new();
            while let Ok(out) = out_rx.try_recv() {
                if let eternal_game::net::sender::Outbound::Packet(packet) = out
                    && let GamePacket::KeepAlive { id } = *packet
                {
                    answered.push(id);
                }
            }
            let queued: Vec<u32> = event_rx
                .try_iter()
                .map(|event| match event {
                    NetworkEvent::Ping { id } => id,
                    _ => panic!("only pings were sent"),
                })
                .collect();
            let _ = done_tx.send((answered, queued));
        });
        let (answered, queued) = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the network thread never blocks on the game thread");
        assert_eq!(answered, [250, 750, 1250, 1750]);
        assert_eq!(queued, (0..2000).collect::<Vec<u32>>());
    }
}

/// Eternal: vanilla `DimensionType`'s checks (height 16 to 4064 and min_y
/// -2032 to 2031, both multiples of 16, top at most 2032); anything else is
/// the overworld's 384 from -64. A negative height read as a u32 made one
/// light packet collect 268 million section entries (gigabytes).
fn dimension_bounds(height: Option<i32>, min_y: Option<i32>) -> (u32, i32) {
    match (height, min_y) {
        (Some(height), Some(min_y))
            if (16..=4064).contains(&height)
                && height % 16 == 0
                && (-2032..=2031).contains(&min_y)
                && min_y % 16 == 0
                && min_y + height <= 2032 =>
        {
            (height as u32, min_y)
        }
        _ => {
            if height.is_some() || min_y.is_some() {
                tracing::warn!(
                    "Dimension height {height:?} from {min_y:?} is out of range; using 384 from -64"
                );
            }
            (384, -64)
        }
    }
}

#[cfg(test)]
mod dimension_bounds_tests {
    use super::dimension_bounds;

    #[test]
    fn out_of_range_dimensions_fall_back_to_the_overworld() {
        assert_eq!(dimension_bounds(Some(384), Some(-64)), (384, -64));
        assert_eq!(dimension_bounds(Some(256), Some(0)), (256, 0));
        assert_eq!(dimension_bounds(Some(-16), Some(0)), (384, -64));
        assert_eq!(dimension_bounds(Some(4080), Some(0)), (384, -64));
        assert_eq!(dimension_bounds(Some(4064), Some(-2032)), (4064, -2032));
        assert_eq!(dimension_bounds(Some(24), Some(0)), (384, -64));
        assert_eq!(dimension_bounds(None, None), (384, -64));
    }
}
