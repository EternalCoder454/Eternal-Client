//! Eternal: the particles and sounds of the combat entity events: a critical
//! hit's sparks (`ClientPacketListener.handleAnimate`), a mob's death poof
//! (event 60) and a firework's burst (event 17).

use eternal_audio::{AudioEngine, CATEGORY_AMBIENT, SoundRef};
use eternal_game::particle::CombatParticle;
use glam::{DVec3, dvec3};

use crate::app::phases::in_game::GameState;

/// An entity's feet, width and height, local player included.
fn entity_box(game: &GameState, id: i32) -> Option<(DVec3, f64, f64)> {
    if id == game.player.entity_id {
        return Some((game.player.position.into(), 0.6, game.player.height()));
    }
    let e = game.entity_store.living.get(&id)?;
    let dims = eternal_game::entity::living_entity_dimensions(e);
    Some((
        e.position.into(),
        f64::from(dims.width),
        f64::from(dims.height),
    ))
}

/// `handleAnimate`'s `CRITICAL_HIT` and `MAGIC_CRITICAL_HIT`.
pub fn combat_hit(game: &mut GameState, id: i32, magic: bool) {
    let Some((feet, width, height)) = entity_box(game, id) else {
        return;
    };
    let kind = if magic {
        CombatParticle::EnchantedHit
    } else {
        CombatParticle::Crit
    };
    game.particle_store
        .add_tracking_emitter(kind, feet, width, height);
}

/// `LivingEntity.makePoofParticles`.
pub fn death_poof(game: &mut GameState, id: i32, camera: DVec3) {
    if let Some((feet, width, height)) = entity_box(game, id) {
        game.particle_store
            .add_death_poof(feet, width, height, camera);
    }
}

fn rgb(color: i32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((color >> shift) & 255) as f32 / 255.0)
}

/// The explosions in a rocket's `fireworks` component (flight duration, then
/// the list).
fn explosions(stack: &pomme_item::ItemStackData) -> Vec<pomme_item::components::FireworkExplosion> {
    use pomme_item::components::{Component, FireworkExplosion};
    let Some(bytes) = stack.component_bytes(pomme_registry::builtin::DataComponentKind::Fireworks)
    else {
        return Vec::new();
    };
    let mut r = pomme_protocol::codec::Reader::new(bytes);
    if r.var_i32().is_err() {
        return Vec::new();
    }
    r.list(256, FireworkExplosion::read).unwrap_or_default()
}

/// `FireworkRocketEntity.handleEntityEvent(17)`, after
/// `FireworkParticles.Starter`: the blast sound, far or near by the camera's
/// distance, and each explosion's sparks in its colours and fade colours,
/// with the twinkle sound for a twinkling one.
// TODO: the star and creeper shapes draw as a large ball, a burst as a random
// sphere; trails and the twinkle flicker are not drawn, the twinkle sound
// plays with the blast rather than after it, and vanilla's `spark` sprite is
// the end rod's here.
pub fn firework_burst(game: &mut GameState, audio: &AudioEngine, id: i32, camera: DVec3) {
    use pomme_item::components::FireworkExplosionShape as Shape;
    let Some(rocket) = game.non_living_store.get(id) else {
        return;
    };
    let list = rocket.item.as_ref().map(explosions).unwrap_or_default();
    let pos: DVec3 = rocket.position.into();
    let position = rocket.position;
    let far = camera.distance_squared(pos) >= 256.0;
    let play = |name: &str| {
        audio.play_world_sound(
            &SoundRef::event(name),
            CATEGORY_AMBIENT,
            position,
            20.0,
            0.95 + fastrand::f32() * 0.1,
            fastrand::u64(..),
        );
    };
    let silent = game.silent_entities.contains(&id);
    if !silent && !list.is_empty() {
        let large = list.iter().any(|e| e.shape == Shape::LargeBall);
        play(match (large, far) {
            (true, true) => "entity.firework_rocket.large_blast_far",
            (true, false) => "entity.firework_rocket.large_blast",
            (false, true) => "entity.firework_rocket.blast_far",
            (false, false) => "entity.firework_rocket.blast",
        });
        if list.iter().any(|e| e.has_twinkle) {
            play(if far {
                "entity.firework_rocket.twinkle_far"
            } else {
                "entity.firework_rocket.twinkle"
            });
        }
    }
    for e in &list {
        let colors = if e.colors.is_empty() {
            vec![0x0002_0F0F]
        } else {
            e.colors.clone()
        };
        let mut spark = |vel: DVec3| {
            let c = colors[fastrand::usize(..colors.len())];
            let fade = (!e.fade_colors.is_empty())
                .then(|| rgb(e.fade_colors[fastrand::usize(..e.fade_colors.len())]));
            game.particle_store
                .add_firework_spark(pos, vel, rgb(c), fade, e.has_twinkle);
        };
        let (power, size) = match e.shape {
            Shape::SmallBall => (0.25, 2i32),
            _ => (0.5, 4),
        };
        if e.shape == Shape::Burst {
            for _ in 0..90 {
                let v = dvec3(
                    fastrand::f64() - 0.5,
                    fastrand::f64() - 0.5,
                    fastrand::f64() - 0.5,
                );
                if v.length_squared() > 1e-4 {
                    spark(v.normalize() * 0.5 * (0.5 + fastrand::f64() * 0.5));
                }
            }
            continue;
        }
        let jitter = || f64::from(fastrand::f32() - fastrand::f32()) * 0.5;
        for i in -size..=size {
            for j in -size..=size {
                for k in -size..=size {
                    if i.abs() != size && j.abs() != size && k.abs() != size {
                        continue;
                    }
                    let d = dvec3(
                        f64::from(j) + jitter(),
                        f64::from(i) + jitter(),
                        f64::from(k) + jitter(),
                    );
                    let len = d.length() / power + eternal_game::particle::next_gaussian() * 0.05;
                    if len.abs() > 1e-6 {
                        spark(d / len);
                    }
                }
            }
        }
    }
}
