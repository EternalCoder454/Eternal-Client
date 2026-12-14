//! Eternal: what the packets pomme used to skip leave on the client: other
//! players' block-breaking progress (`LevelRenderer.destructionProgress`),
//! entity leashes, the default spawn, difficulty, game rule values, the
//! server's MOTD and icon, and the server's custom chat completions.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use crate::net::misc_wire::{CompletionAction, RespawnData, ServerEvent};
use crate::position::BlockPos;

/// Vanilla `LevelRenderer.tick` drops a block's progress that long
/// (`ticks - updatedRenderTick > 400`) after its last update, checked every
/// 20 ticks.
const DESTROY_EXPIRY_TICKS: u64 = 400;

#[derive(Clone, Debug, PartialEq)]
pub struct BlockDestruction {
    pub pos: BlockPos,
    pub progress: u32,
    updated: u64,
}

#[derive(Default)]
pub struct ServerState {
    /// `None` until the server has sent one.
    pub difficulty: Option<u8>,
    pub difficulty_locked: bool,
    pub spawn: Option<RespawnData>,
    pub game_rules: HashMap<String, String>,
    pub motd: Option<String>,
    pub icon: Option<Vec<u8>>,
    /// `ClientSuggestionContext.customCompletionSuggestions`, in insertion
    /// order without repeats.
    pub completions: Vec<String>,
    /// Leashed entity -> its holder (`Mob.setDelayedLeashHolderId`); an
    /// entity absent from the map isn't leashed.
    pub leashes: HashMap<i32, i32>,
    destruction: BTreeMap<i32, BlockDestruction>,
    /// An `select_advancements_tab` waiting for the screen to open.
    pub pending_tab: Option<String>,
}

impl ServerState {
    /// Applies the events that only change this state; the caller handles
    /// `LookAt` itself.
    pub fn apply(&mut self, event: &ServerEvent, tick: u64) {
        match event {
            ServerEvent::BlockDestruction {
                breaker,
                pos,
                progress,
            } => self.block_destruction(*breaker, *pos, i32::from(*progress), tick),
            ServerEvent::EntityLink { source, dest } => {
                // `handleEntityLink`: a destination that isn't an entity
                // (id 0 on the wire for "none" in 26.4) unleashes.
                if *dest > 0 {
                    self.leashes.insert(*source, *dest);
                } else {
                    self.leashes.remove(source);
                }
            }
            ServerEvent::DefaultSpawn(spawn) => self.spawn = Some(spawn.clone()),
            ServerEvent::Difficulty { difficulty, locked } => {
                self.difficulty = Some(*difficulty % 4);
                self.difficulty_locked = *locked;
            }
            ServerEvent::GameRules(values) => {
                for (key, value) in values {
                    self.game_rules.insert(key.clone(), value.clone());
                }
            }
            ServerEvent::ServerData { motd, icon } => {
                self.motd = Some(motd.clone());
                self.icon = icon.clone();
            }
            ServerEvent::SelectAdvancementsTab(tab) => self.pending_tab = Some(tab.clone()),
            ServerEvent::CustomCompletions { action, entries } => {
                self.modify_completions(*action, entries)
            }
            ServerEvent::LookAt { .. } => {}
        }
    }

    /// `LevelRenderer.destroyBlockProgress`: 0..=9 sets the stage, anything
    /// else clears the breaker's block.
    pub fn block_destruction(&mut self, breaker: i32, pos: BlockPos, progress: i32, tick: u64) {
        if (0..=9).contains(&progress) {
            self.destruction.insert(
                breaker,
                BlockDestruction {
                    pos,
                    progress: progress as u32,
                    updated: tick,
                },
            );
        } else {
            self.destruction.remove(&breaker);
        }
    }

    /// `LevelRenderer.tick`'s cleanup, every 20th tick.
    pub fn tick(&mut self, tick: u64) {
        if tick % 20 == 0 {
            self.destruction
                .retain(|_, d| tick.saturating_sub(d.updated) <= DESTROY_EXPIRY_TICKS);
        }
    }

    /// The blocks other breakers are cracking, as `(pos, stage)`.
    pub fn destruction(&self) -> impl Iterator<Item = (BlockPos, u32)> + '_ {
        self.destruction.values().map(|d| (d.pos, d.progress))
    }

    /// `ClientSuggestionContext.modifyCustomCompletions`.
    pub fn modify_completions(&mut self, action: CompletionAction, entries: &[String]) {
        match action {
            CompletionAction::Add => {
                for entry in entries {
                    if !self.completions.contains(entry) {
                        self.completions.push(entry.clone());
                    }
                }
            }
            CompletionAction::Remove => self.completions.retain(|c| !entries.contains(c)),
            CompletionAction::Set => {
                self.completions.clear();
                self.modify_completions(CompletionAction::Add, entries);
            }
        }
    }

    /// The default spawn if it's in `dimension`: compasses ignore it in any
    /// other (`CompassItemModelProperty` checks `level.dimension()`).
    pub fn spawn_in(&self, dimension: &str) -> Option<BlockPos> {
        self.spawn
            .as_ref()
            .filter(|s| s.dimension == dimension)
            .map(|s| s.pos)
    }

    /// Vanilla's difficulty name, with a lock mark when the server fixed it.
    pub fn difficulty_label(&self) -> Option<String> {
        let name = ["Peaceful", "Easy", "Normal", "Hard"][usize::from(self.difficulty?)];
        Some(if self.difficulty_locked {
            format!("{name} (locked)")
        } else {
            name.to_owned()
        })
    }
}

/// Vanilla `SharedSuggestionProvider.matchesSubStr`: `pattern` starts the
/// input or any word after an underscore.
pub fn matches_sub_str(pattern: &str, input: &str) -> bool {
    let mut i = 0;
    loop {
        if input[i..].starts_with(pattern) {
            return true;
        }
        match input[i..].find('_') {
            Some(at) => i += at + 1,
            None => return false,
        }
    }
}

/// Vanilla `SharedSuggestionProvider.suggest` over the custom completions:
/// the entries matching `typed` (the last word), case-insensitively.
pub fn matching_completions<'a>(entries: &'a [String], typed: &str) -> Vec<&'a str> {
    let typed = typed.to_lowercase();
    entries
        .iter()
        .filter(|e| matches_sub_str(&typed, &e.to_lowercase()))
        .map(String::as_str)
        .collect()
}

/// What the compass item model reads, refreshed each frame by the renderer's
/// caller: the spawn to aim at, and where the player stands and faces.
#[derive(Clone, Copy)]
struct CompassView {
    spawn: Option<BlockPos>,
    player: glam::DVec3,
    yaw_deg: f32,
}

static COMPASS: Mutex<CompassView> = Mutex::new(CompassView {
    spawn: None,
    player: glam::DVec3::ZERO,
    yaw_deg: 0.0,
});

pub fn set_compass_view(spawn: Option<BlockPos>, player: glam::DVec3, yaw_deg: f32) {
    if let Ok(mut view) = COMPASS.lock() {
        *view = CompassView {
            spawn,
            player,
            yaw_deg,
        };
    }
}

/// The `compass` property aimed at the world spawn.
pub fn compass_angle() -> f32 {
    let view = *COMPASS.lock().unwrap_or_else(|e| e.into_inner());
    spawn_needle_angle(view.spawn, view.player, view.yaw_deg)
}

/// `CompassItemModelProperty.get` for a target: 0 where vanilla wobbles (no
/// target, or standing on it), else the needle's turn in `0..1`.
pub fn spawn_needle_angle(spawn: Option<BlockPos>, player: glam::DVec3, yaw_deg: f32) -> f32 {
    let Some(spawn) = spawn else { return 0.0 };
    let c = spawn.center();
    // `BlockPos.closerToCenterThan(position, 1e-5)`.
    if c.distance_squared(player) < 1e-10 {
        return 0.0;
    }
    let to_target = (c.z - player.z).atan2(c.x - player.x) - std::f64::consts::FRAC_PI_2;
    let yaw = (f64::from(yaw_deg) / 360.0).rem_euclid(1.0);
    let angle = 0.5 - (yaw - 0.25 - to_target / std::f64::consts::TAU);
    (angle as f32).rem_euclid(1.0)
}

/// `Entity.lookAt`: the (yaw, pitch) in degrees that face `target` from `eye`.
pub fn look_at_angles(eye: glam::DVec3, target: glam::DVec3) -> (f32, f32) {
    let d = target - eye;
    let horizontal = (d.x * d.x + d.z * d.z).sqrt();
    let pitch = -(d.y.atan2(horizontal)).to_degrees();
    let yaw = d.z.atan2(d.x).to_degrees() - 90.0;
    (yaw as f32, pitch as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destruction_is_kept_per_breaker_and_expires() {
        let mut s = ServerState::default();
        s.block_destruction(1, BlockPos::new(0, 64, 0), 3, 10);
        s.block_destruction(2, BlockPos::new(1, 64, 0), 9, 10);
        assert_eq!(s.destruction().count(), 2);
        s.block_destruction(1, BlockPos::new(0, 64, 0), 4, 20);
        assert_eq!(s.destruction().find(|d| d.0.x == 0).unwrap().1, 4);
        // Out of range clears (vanilla's -1).
        s.block_destruction(2, BlockPos::new(1, 64, 0), -1, 21);
        assert_eq!(s.destruction().count(), 1);
        s.tick(400);
        assert_eq!(s.destruction().count(), 1);
        s.tick(440);
        assert_eq!(s.destruction().count(), 0);
    }

    #[test]
    fn expiry_only_runs_every_twenty_ticks() {
        let mut s = ServerState::default();
        s.block_destruction(1, BlockPos::new(0, 0, 0), 0, 0);
        s.tick(421);
        assert_eq!(s.destruction().count(), 1);
        s.tick(440);
        assert_eq!(s.destruction().count(), 0);
    }

    #[test]
    fn completions_add_remove_and_set() {
        let mut s = ServerState::default();
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        s.modify_completions(CompletionAction::Add, &v(&["a", "b", "a"]));
        assert_eq!(s.completions, v(&["a", "b"]));
        s.modify_completions(CompletionAction::Remove, &v(&["a"]));
        assert_eq!(s.completions, v(&["b"]));
        s.modify_completions(CompletionAction::Set, &v(&["x", "y"]));
        assert_eq!(s.completions, v(&["x", "y"]));
        assert_eq!(matching_completions(&s.completions, "X"), vec!["x"]);
        assert_eq!(matching_completions(&s.completions, "").len(), 2);
        let words = v(&["super_man", "bat"]);
        assert_eq!(matching_completions(&words, "man"), vec!["super_man"]);
        assert!(matching_completions(&words, "uper").is_empty());
    }

    #[test]
    fn leash_follows_the_link_packet() {
        let mut s = ServerState::default();
        s.apply(&ServerEvent::EntityLink { source: 5, dest: 9 }, 0);
        assert_eq!(s.leashes.get(&5), Some(&9));
        s.apply(&ServerEvent::EntityLink { source: 5, dest: 0 }, 0);
        assert!(s.leashes.is_empty());
    }

    #[test]
    fn difficulty_rules_and_spawn_are_stored() {
        let mut s = ServerState::default();
        s.apply(
            &ServerEvent::Difficulty {
                difficulty: 3,
                locked: true,
            },
            0,
        );
        assert_eq!(s.difficulty_label().as_deref(), Some("Hard (locked)"));
        s.apply(
            &ServerEvent::GameRules(vec![("minecraft:reduced_debug_info".into(), "true".into())]),
            0,
        );
        assert_eq!(s.game_rules["minecraft:reduced_debug_info"], "true");
    }

    #[test]
    fn the_needle_turns_with_the_player_and_the_spawn() {
        let spawn = Some(BlockPos::new(0, 64, 10));
        let here = glam::dvec3(0.5, 64.0, 0.5);
        let ahead = spawn_needle_angle(spawn, here, 0.0);
        // Facing the spawn (south, yaw 0) and turned a quarter away differ
        // by a quarter turn.
        let turned = spawn_needle_angle(spawn, here, 90.0);
        let diff = (ahead - turned).rem_euclid(1.0);
        assert!((diff - 0.25).abs() < 1e-3 || (diff - 0.75).abs() < 1e-3);
        assert_eq!(spawn_needle_angle(None, here, 0.0), 0.0);
        assert_eq!(
            spawn_needle_angle(spawn, BlockPos::new(0, 64, 10).center(), 0.0),
            0.0
        );
        assert!((0.0..1.0).contains(&ahead));
    }

    #[test]
    fn look_at_matches_vanilla_conventions() {
        let o = glam::DVec3::ZERO;
        // South (+z) is yaw 0, west (-x) is 90, east is -90.
        assert!((look_at_angles(o, glam::dvec3(0.0, 0.0, 5.0)).0).abs() < 1e-4);
        assert!((look_at_angles(o, glam::dvec3(-5.0, 0.0, 0.0)).0 - 90.0).abs() < 1e-4);
        assert!((look_at_angles(o, glam::dvec3(5.0, 0.0, 0.0)).0 + 90.0).abs() < 1e-4);
        // Looking up is negative pitch.
        assert!((look_at_angles(o, glam::dvec3(0.0, 5.0, 5.0)).1 + 45.0).abs() < 1e-4);
    }
}
