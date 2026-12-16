//! Eternal: which world a server's distant terrain belongs to.
//!
//! A proxy network serves many backends (lobbies, minigame maps, the survival
//! world) behind one address, often with the same registries and the same
//! `minecraft:overworld`. Terrain kept under the address alone would draw one
//! backend's world in another, so a remote server's cache folder also names
//! the world the player is in.
//!
//! What tells worlds apart is what login and respawn send: the hashed seed
//! (26.3 and older; 26.4 dropped it, so it reads 0 there), the dimension
//! type, the flat flag and the sea level; then the default spawn and the
//! world border, which arrive right after. A seeded world is named by the
//! seed and shape, which never change. An unseeded one is named by the shape,
//! the spawn (to 64 blocks) and the border's centre and whether it is the
//! vanilla size, so a shrinking minigame border does not make a folder per
//! game. The same world revisited gets the same name and so its cache back.
//!
//! Until the spawn arrives the world has no name and its terrain is kept in
//! memory only (see [`Scope::Pending`]); the first chunk names it anyway, for
//! servers that never send a spawn.

/// Where the cache of a connection lives under the server's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// A singleplayer world: its own folder says it all.
    Whole,
    /// A remote world not yet told apart: nothing is read or written.
    Pending,
    /// A remote world, by the name [`WorldIdentity::name`] gave it.
    World(String),
}

/// What login and respawn say about the world just entered.
#[derive(Clone, Debug, Default)]
pub struct WorldIdentity {
    /// The hashed seed; 0 when the server sends none or zeroes it.
    pub seed: i64,
    pub dimension_type: String,
    pub flat: bool,
    pub sea_level: i32,
    /// The default spawn's dimension and block position.
    pub spawn: Option<(String, [i32; 3])>,
    /// The border's centre and whether it is vanilla's full size.
    pub border: Option<([i64; 2], bool)>,
}

/// Vanilla's default border: 59,999,968 blocks across.
const VANILLA_BORDER: f64 = 59_999_968.0;

impl WorldIdentity {
    /// The folder name: `s` plus a hash for a seeded world, `u` plus a hash
    /// for an unseeded one.
    pub fn name(&self) -> String {
        let mut hash = sha1_smol::Sha1::new();
        let mut text = |s: &str| {
            hash.update(s.as_bytes());
            hash.update(&[0]);
        };
        text(&self.dimension_type);
        text(&self.flat.to_string());
        text(&self.sea_level.to_string());
        let kind = if self.seed != 0 {
            text(&self.seed.to_string());
            's'
        } else {
            if let Some((dimension, pos)) = &self.spawn {
                text(dimension);
                for axis in pos {
                    text(&(axis >> 6).to_string());
                }
            }
            if let Some(([x, z], vanilla)) = &self.border {
                text(&format!("{x},{z},{vanilla}"));
            }
            'u'
        };
        format!("{kind}{}", &hash.digest().to_string()[..12])
    }
}

/// The world the game is in, as far as the cache key goes.
#[derive(Debug)]
pub struct WorldTracker {
    /// Remote servers key by world; a singleplayer world doesn't.
    remote: bool,
    current: Option<WorldIdentity>,
    settled: bool,
}

impl WorldTracker {
    pub fn new(remote: bool) -> Self {
        Self {
            remote,
            current: None,
            settled: false,
        }
    }

    /// A login or respawn: a world not yet known.
    pub fn begin(&mut self, identity: WorldIdentity) {
        self.current = Some(identity);
        self.settled = false;
    }

    /// The default spawn arrived. Returns whether the key changed.
    pub fn note_spawn(&mut self, dimension: &str, pos: [i32; 3]) -> bool {
        let Some(identity) = self.current.as_mut().filter(|_| !self.settled) else {
            return false;
        };
        identity.spawn = Some((dimension.to_owned(), pos));
        self.settled = true;
        true
    }

    /// The border was initialised: its centre and target size.
    pub fn note_border(&mut self, center_x: f64, center_z: f64, size: f64) {
        if let Some(identity) = self.current.as_mut().filter(|_| !self.settled) {
            identity.border = Some((
                [center_x.round() as i64, center_z.round() as i64],
                size >= VANILLA_BORDER,
            ));
        }
    }

    /// A column arrived: name the world as it stands if the spawn never came.
    /// Returns whether the key changed.
    pub fn note_chunk(&mut self) -> bool {
        if self.settled || self.current.is_none() {
            return false;
        }
        self.settled = true;
        true
    }

    pub fn scope(&self) -> Scope {
        if !self.remote {
            return Scope::Whole;
        }
        match (&self.current, self.settled) {
            (Some(identity), true) => Scope::World(identity.name()),
            _ => Scope::Pending,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(seed: i64) -> WorldIdentity {
        WorldIdentity {
            seed,
            dimension_type: "minecraft:overworld".into(),
            flat: false,
            sea_level: 63,
            spawn: Some(("minecraft:overworld".into(), [10, 70, -20])),
            border: Some(([0, 0], true)),
        }
    }

    #[test]
    fn seeded_worlds_differ_by_seed_not_spawn() {
        let a = identity(1);
        let b = identity(2);
        assert_ne!(a.name(), b.name());
        let mut moved = identity(1);
        moved.spawn = Some(("minecraft:overworld".into(), [5000, 70, 5000]));
        moved.border = None;
        assert_eq!(a.name(), moved.name());
        assert!(a.name().starts_with('s'));
    }

    #[test]
    fn unseeded_worlds_differ_by_spawn_and_border() {
        let lobby = identity(0);
        let mut map = identity(0);
        map.spawn = Some(("minecraft:overworld".into(), [500, 70, 500]));
        assert_ne!(lobby.name(), map.name());
        let mut walled = identity(0);
        walled.border = Some(([0, 0], false));
        assert_ne!(lobby.name(), walled.name());
        assert!(lobby.name().starts_with('u'));
    }

    #[test]
    fn same_world_same_name_and_small_spawn_jitter_is_ignored() {
        let mut again = identity(0);
        again.spawn = Some(("minecraft:overworld".into(), [12, 65, -18]));
        assert_eq!(identity(0).name(), again.name());
    }

    #[test]
    fn shape_separates_worlds_with_one_seed() {
        let mut flat = identity(7);
        flat.flat = true;
        assert_ne!(identity(7).name(), flat.name());
    }

    #[test]
    fn tracker_is_pending_until_spawn_or_chunk() {
        let mut tracker = WorldTracker::new(true);
        assert_eq!(tracker.scope(), Scope::Pending);
        tracker.begin(WorldIdentity {
            dimension_type: "minecraft:overworld".into(),
            ..Default::default()
        });
        assert_eq!(tracker.scope(), Scope::Pending);
        tracker.note_border(0.0, 0.0, 100.0);
        assert!(tracker.note_spawn("minecraft:overworld", [0, 64, 0]));
        let named = tracker.scope();
        assert!(matches!(named, Scope::World(_)));
        // A chunk after the spawn changes nothing.
        assert!(!tracker.note_chunk());
        // A respawn starts over.
        tracker.begin(WorldIdentity::default());
        assert_eq!(tracker.scope(), Scope::Pending);
        assert!(tracker.note_chunk());
        assert!(matches!(tracker.scope(), Scope::World(_)));
    }

    #[test]
    fn singleplayer_keeps_its_own_folder() {
        let mut tracker = WorldTracker::new(false);
        assert_eq!(tracker.scope(), Scope::Whole);
        tracker.begin(WorldIdentity::default());
        assert_eq!(tracker.scope(), Scope::Whole);
    }
}
