//! What the server tells the client outside the game's own packets: the
//! events `misc_wire` decodes (Eternal, 2026-12-15 crate split).

use eternal_world::position::BlockPos;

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
