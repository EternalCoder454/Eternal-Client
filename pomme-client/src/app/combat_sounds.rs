//! Eternal: the hurt and death sounds vanilla plays on the client. The
//! server sends no sound for a hit: `ClientboundDamageEventPacket` reaches
//! `LivingEntity.handleDamageEvent`, which plays `getHurtSound(source)` at
//! `getSoundVolume()` and a pitch of `(random - random) * 0.2 + 1`, and
//! entity event 3 plays `getDeathSound()` the same way. (A baby's higher
//! `getVoicePitch` is only for ambient sounds, not these.)

use eternal_audio::{AudioEngine, CATEGORY_PLAYERS, SoundRef};
use pomme_registry::builtin::EntityKind;

use crate::app::phases::in_game::GameState;

const GENERIC_HURT: &str = "entity.generic.hurt";
const GENERIC_DEATH: &str = "entity.generic.death";

/// `Player.getHurtSound`: the sound of the damage type's `effects`
/// (`DamageEffects`); an unset field is `hurt`. Thorns plays the plain hurt
/// sound too: the enchantment's own sound is its effect's.
pub fn player_hurt_sound(effects: Option<&str>) -> &'static str {
    match effects {
        Some("burning") => "entity.player.hurt_on_fire",
        Some("drowning") => "entity.player.hurt_drown",
        Some("freezing") => "entity.player.hurt_freeze",
        Some("poking") => "entity.player.hurt_sweet_berry_bush",
        _ => "entity.player.hurt",
    }
}

/// `#minecraft:no_hurt_sound`, as `damage_type` registry ids.
static NO_HURT_SOUND: std::sync::RwLock<Vec<u32>> = std::sync::RwLock::new(Vec::new());

pub fn set_no_hurt_sound(ids: Vec<i32>) {
    if let Ok(mut set) = NO_HURT_SOUND.write() {
        *set = ids
            .into_iter()
            .filter_map(|i| u32::try_from(i).ok())
            .collect();
    }
}

fn no_hurt_sound(damage_type: u32) -> bool {
    NO_HURT_SOUND
        .read()
        .is_ok_and(|set| set.contains(&damage_type))
}

/// The `effects` string of damage type `protocol_id` in the synced registry.
fn damage_effects(
    registries: &eternal_game::net::registry_holder::RegistryHolder,
    protocol_id: u32,
) -> Option<String> {
    let id = pomme_registry::identifier::Identifier::new("minecraft:damage_type");
    let (_, data) = registries.entry(&id, protocol_id)?;
    match data.get("effects")? {
        simdnbt::owned::NbtTag::String(s) => Some(s.to_string()),
        _ => None,
    }
}

/// The sound-name stem of a mob's `entity.<stem>.hurt` and `.death`, or
/// `None` for the kinds with no sound of their own to look up.
fn stem(kind: EntityKind, baby: bool) -> Option<&'static str> {
    use EntityKind as K;
    Some(match kind {
        K::Allay => "allay",
        K::Armadillo => "armadillo",
        K::Axolotl => "axolotl",
        K::Bat => "bat",
        K::Bee => "bee",
        K::Blaze => "blaze",
        K::Bogged => "bogged",
        K::Breeze => "breeze",
        K::Camel => "camel",
        K::CamelHusk => "camel_husk",
        K::Cat if baby => "baby_cat",
        K::Cat => "cat",
        K::CaveSpider | K::Spider => "spider",
        K::Chicken if baby => "baby_chicken",
        K::Chicken => "chicken",
        K::Cod => "cod",
        K::CopperGolem => "copper_golem",
        K::Cow | K::Mooshroom => "cow",
        K::Creeper => "creeper",
        K::Dolphin => "dolphin",
        K::Donkey => "donkey",
        K::Drowned => "drowned",
        K::ElderGuardian => "elder_guardian",
        K::EnderDragon => "ender_dragon",
        K::Enderman => "enderman",
        K::Endermite => "endermite",
        K::Evoker => "evoker",
        K::Fox => "fox",
        K::Frog => "frog",
        K::Ghast => "ghast",
        K::GlowSquid => "glow_squid",
        K::Goat => "goat",
        K::Guardian => "guardian",
        K::HappyGhast => "happy_ghast",
        K::Hoglin => "hoglin",
        K::Horse if baby => "baby_horse",
        K::Horse => "horse",
        K::Husk => "husk",
        K::Illusioner => "illusioner",
        K::IronGolem => "iron_golem",
        K::Llama | K::TraderLlama => "llama",
        K::MagmaCube => "magma_cube",
        K::Mule => "mule",
        K::Nautilus => "nautilus",
        K::Ocelot => "ocelot",
        K::Panda => "panda",
        K::Parched => "parched",
        K::Parrot => "parrot",
        K::Phantom => "phantom",
        K::Pig if baby => "baby_pig",
        K::Pig => "pig",
        K::Piglin => "piglin",
        K::PiglinBrute => "piglin_brute",
        K::Pillager => "pillager",
        K::PolarBear => "polar_bear",
        K::Pufferfish => "puffer_fish",
        K::Rabbit => "rabbit",
        K::Ravager => "ravager",
        K::Salmon => "salmon",
        K::Sheep => "sheep",
        K::Shulker => "shulker",
        K::Silverfish => "silverfish",
        K::Skeleton => "skeleton",
        K::SkeletonHorse => "skeleton_horse",
        K::Slime => "slime",
        K::Sniffer => "sniffer",
        K::SnowGolem => "snow_golem",
        K::SulfurCube => "sulfur_cube",
        K::Squid => "squid",
        K::Stray => "stray",
        K::Strider => "strider",
        K::Tadpole => "tadpole",
        K::TropicalFish => "tropical_fish",
        K::Vex => "vex",
        K::Villager => "villager",
        K::Vindicator => "vindicator",
        K::WanderingTrader => "wandering_trader",
        K::Warden => "warden",
        K::Witch => "witch",
        K::Wither => "wither",
        K::WitherSkeleton => "wither_skeleton",
        K::Wolf if baby => "baby_wolf",
        K::Wolf => "wolf",
        K::Zoglin => "zoglin",
        K::Zombie => "zombie",
        K::ZombieHorse => "zombie_horse",
        K::ZombieNautilus => "zombie_nautilus",
        K::ZombieVillager => "zombie_villager",
        K::ZombifiedPiglin => "zombified_piglin",
        _ => return None,
    })
}

/// `Monster.getHurtSound` and `getDeathSound` for a monster with none of its
/// own.
fn plain_monster(kind: EntityKind) -> bool {
    matches!(kind, EntityKind::Giant)
}

fn kind_sound(kind: EntityKind, baby: bool, suffix: &str) -> String {
    if kind == EntityKind::Turtle {
        let tail = if baby { "_baby" } else { "" };
        return format!("entity.turtle.{suffix}{tail}");
    }
    if plain_monster(kind) {
        return format!("entity.hostile.{suffix}");
    }
    match stem(kind, baby) {
        Some(stem) => format!("entity.{stem}.{suffix}"),
        None => match suffix {
            "hurt" => GENERIC_HURT.into(),
            _ => GENERIC_DEATH.into(),
        },
    }
}

/// `getHurtSound` for a mob (not a player), whatever hit it.
pub fn mob_hurt_sound(kind: EntityKind, baby: bool) -> String {
    kind_sound(kind, baby, "hurt")
}

/// `getDeathSound` for a mob.
pub fn mob_death_sound(kind: EntityKind, baby: bool) -> String {
    if kind == EntityKind::Player {
        return "entity.player.death".into();
    }
    kind_sound(kind, baby, "death")
}

/// `getSoundVolume`.
pub fn sound_volume(kind: EntityKind, baby: bool) -> f32 {
    use EntityKind as K;
    match kind {
        K::Bat => 0.1,
        K::Allay | K::Cow | K::Mooshroom | K::Bee | K::Squid | K::GlowSquid | K::Wolf => 0.4,
        K::Horse | K::Donkey | K::Mule | K::SkeletonHorse | K::ZombieHorse => 0.8,
        K::HappyGhast => {
            if baby {
                1.0
            } else {
                4.0
            }
        }
        K::Ghast | K::EnderDragon => 5.0,
        K::Warden => 4.0,
        K::Slime | K::MagmaCube => 0.4,
        _ => 1.0,
    }
}

fn pitch() -> f32 {
    (fastrand::f32() - fastrand::f32()) * 0.2 + 1.0
}

/// A `ClientboundDamageEventPacket` of damage type `damage_type` on `id`.
pub fn damaged(audio: &AudioEngine, game: &GameState, id: i32, damage_type: u32) {
    if game.silent_entities.contains(&id) || no_hurt_sound(damage_type) {
        return;
    }
    if id == game.player.entity_id {
        let effects = damage_effects(&game.registries, damage_type);
        let name = player_hurt_sound(effects.as_deref());
        play(audio, name, CATEGORY_PLAYERS, game.player.position, 1.0);
        return;
    }
    let Some(e) = game.entity_store.living.get(&id) else {
        return;
    };
    let name = if e.entity_type == EntityKind::Player {
        let effects = damage_effects(&game.registries, damage_type);
        player_hurt_sound(effects.as_deref()).to_string()
    } else {
        mob_hurt_sound(e.entity_type, e.is_baby)
    };
    play(
        audio,
        &name,
        super::equipment_break::sound_category(e.entity_type),
        e.position,
        sound_volume(e.entity_type, e.is_baby),
    );
}

/// Entity event 3 on `id`.
pub fn died(audio: &AudioEngine, game: &GameState, id: i32) {
    if game.silent_entities.contains(&id) {
        return;
    }
    if id == game.player.entity_id {
        play(
            audio,
            "entity.player.death",
            CATEGORY_PLAYERS,
            game.player.position,
            1.0,
        );
        return;
    }
    let Some(e) = game.entity_store.living.get(&id) else {
        return;
    };
    // The dragon's death plays from its own phase.
    if e.entity_type == EntityKind::EnderDragon {
        return;
    }
    play(
        audio,
        &mob_death_sound(e.entity_type, e.is_baby),
        super::equipment_break::sound_category(e.entity_type),
        e.position,
        sound_volume(e.entity_type, e.is_baby),
    );
}

fn play(
    audio: &AudioEngine,
    name: &str,
    category: u8,
    pos: eternal_core::components::Position,
    volume: f32,
) {
    audio.play_world_sound(
        &SoundRef::event(name),
        category,
        pos,
        volume,
        pitch(),
        fastrand::u64(..),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_effects_pick_the_player_sound() {
        assert_eq!(player_hurt_sound(None), "entity.player.hurt");
        assert_eq!(player_hurt_sound(Some("hurt")), "entity.player.hurt");
        assert_eq!(player_hurt_sound(Some("thorns")), "entity.player.hurt");
        assert_eq!(
            player_hurt_sound(Some("burning")),
            "entity.player.hurt_on_fire"
        );
        assert_eq!(
            player_hurt_sound(Some("drowning")),
            "entity.player.hurt_drown"
        );
        assert_eq!(
            player_hurt_sound(Some("freezing")),
            "entity.player.hurt_freeze"
        );
        assert_eq!(
            player_hurt_sound(Some("poking")),
            "entity.player.hurt_sweet_berry_bush"
        );
    }

    #[test]
    fn mobs_use_their_own_sounds() {
        assert_eq!(mob_hurt_sound(EntityKind::Cow, false), "entity.cow.hurt");
        assert_eq!(
            mob_death_sound(EntityKind::Mooshroom, false),
            "entity.cow.death"
        );
        assert_eq!(
            mob_hurt_sound(EntityKind::Pig, true),
            "entity.baby_pig.hurt"
        );
        assert_eq!(
            mob_death_sound(EntityKind::Turtle, true),
            "entity.turtle.death_baby"
        );
        assert_eq!(
            mob_hurt_sound(EntityKind::Pufferfish, false),
            "entity.puffer_fish.hurt"
        );
        assert_eq!(
            mob_hurt_sound(EntityKind::Giant, false),
            "entity.hostile.hurt"
        );
        assert_eq!(mob_hurt_sound(EntityKind::Cushion, false), GENERIC_HURT);
        assert_eq!(mob_death_sound(EntityKind::Cushion, false), GENERIC_DEATH);
    }

    #[test]
    fn volumes_follow_get_sound_volume() {
        assert_eq!(sound_volume(EntityKind::Zombie, false), 1.0);
        assert_eq!(sound_volume(EntityKind::Bat, false), 0.1);
        assert_eq!(sound_volume(EntityKind::Ghast, false), 5.0);
    }
}
