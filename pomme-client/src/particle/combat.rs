//! Eternal: the combat particles, `CritParticle` (the `crit` and
//! `enchanted_hit` types) and `ParticleEngine.createTrackingEmitter`.

use glam::{DVec3, dvec3};

use super::{AtlasRegion, Kind, Particle, ParticleStore, beyond_particle_range, next_gaussian};

/// `assets/minecraft/particles/crit.json` and `enchanted_hit.json`'s texture.
pub const CRIT_SPRITE: &str = "particle/critical_hit";

/// `ParticleEngine.createTrackingEmitter`'s default lifetime in ticks.
const EMITTER_TICKS: u8 = 3;

/// What a tracking emitter sprays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CombatParticle {
    /// `ParticleTypes.CRIT` (`CritParticle.Provider`).
    Crit,
    /// `ParticleTypes.ENCHANTED_HIT` (`CritParticle.MagicProvider`).
    EnchantedHit,
}

/// `TrackingEmitter`: for three ticks, sixteen tries a tick at a particle in
/// the unit ball around the entity's box centre.
// TODO: vanilla follows the entity as it moves; this keeps where it was.
#[derive(Clone, Debug)]
pub struct TrackingEmitter {
    kind: CombatParticle,
    /// The entity's feet.
    feet: DVec3,
    width: f64,
    height: f64,
    ticks: u8,
}

impl Particle {
    /// `CritParticle`'s constructor (before its first tick): the 7-argument
    /// `Particle` jitter at a tenth plus 0.4 of the spawn velocity, a grey
    /// of 0.6 to 0.9, three quarters of the base size and a lifetime of
    /// `6 / (0.6..1.4)`. No collision; falls on gravity 0.5 with friction 0.7.
    pub(super) fn crit(pos: DVec3, velocity: DVec3, region: &AtlasRegion, magic: bool) -> Self {
        let vel = Self::jittered_velocity(DVec3::ZERO) * 0.1 + velocity * 0.4;
        let mut p = Self::base(Kind::Crit, pos, vel);
        p.friction = f64::from(0.7f32);
        p.gravity = f64::from(0.5f32);
        let grey = fastrand::f32() * 0.3 + 0.6;
        p.color = [grey; 3];
        if magic {
            p.color[0] *= 0.3;
            p.color[1] *= 0.8;
        }
        p.size *= 0.75;
        p.lifetime = ((6.0 / (f64::from(fastrand::f32()) * 0.8 + 0.6)) as i32).max(1);
        p.set_sprite(region);
        p
    }
}

impl Particle {
    /// `FireworkParticles.SparkParticle` on the end rod's sprites: a spark of
    /// `color` that drops on gravity 0.1 and fades to `fade` over 48 to 60
    /// ticks. `twinkle` sparks live longer.
    // TODO: vanilla's own `spark` sprite and its twinkle flicker.
    pub(super) fn firework_spark(
        pos: DVec3,
        vel: DVec3,
        color: [f32; 3],
        fade: Option<[f32; 3]>,
        frames: &[AtlasRegion; 8],
        twinkle: bool,
    ) -> Self {
        let mut p = Self::end_rod(pos, vel, frames);
        p.gravity = 0.1;
        p.lifetime = 48 + fastrand::i32(0..12) + if twinkle { 12 } else { 0 };
        p.color = color;
        if let Some(fade) = fade {
            p.fade = fade;
        } else {
            p.fade = color;
        }
        p
    }
}

impl ParticleStore {
    /// One firework spark; see [`Particle::firework_spark`].
    pub fn add_firework_spark(
        &mut self,
        pos: DVec3,
        vel: DVec3,
        color: [f32; 3],
        fade: Option<[f32; 3]>,
        twinkle: bool,
    ) {
        let frames = self.sprites.end_rod;
        self.push(Particle::firework_spark(
            pos, vel, color, fade, &frames, twinkle,
        ));
    }

    /// `ParticleEngine.createTrackingEmitter` for an entity whose feet are
    /// at `feet`, in a `width` by `height` box.
    pub fn add_tracking_emitter(
        &mut self,
        kind: CombatParticle,
        feet: DVec3,
        width: f64,
        height: f64,
    ) {
        self.tracking.push(TrackingEmitter {
            kind,
            feet,
            width,
            height,
            ticks: EMITTER_TICKS,
        });
    }

    /// One tick of every tracking emitter.
    pub(super) fn tick_tracking(&mut self, camera_pos: Option<DVec3>) {
        let mut emitters = std::mem::take(&mut self.tracking);
        emitters.retain_mut(|e| {
            for _ in 0..16 {
                let (xa, ya, za) = (
                    fastrand::f64() * 2.0 - 1.0,
                    fastrand::f64() * 2.0 - 1.0,
                    fastrand::f64() * 2.0 - 1.0,
                );
                if xa * xa + ya * ya + za * za > 1.0 {
                    continue;
                }
                let pos = dvec3(
                    e.feet.x + e.width * xa / 4.0,
                    e.feet.y + e.height * (0.5 + ya / 4.0),
                    e.feet.z + e.width * za / 4.0,
                );
                if camera_pos.is_some_and(|c| beyond_particle_range(c, pos)) {
                    continue;
                }
                let region = self.sprites.crit;
                let magic = e.kind == CombatParticle::EnchantedHit;
                self.push(Particle::crit(pos, dvec3(xa, ya + 0.2, za), &region, magic));
            }
            e.ticks -= 1;
            e.ticks > 0
        });
        self.tracking.append(&mut emitters);
    }

    /// `LivingEntity.makePoofParticles` (entity event 60): twenty poofs
    /// across the entity's box, each with a tiny gaussian velocity.
    pub fn add_death_poof(&mut self, feet: DVec3, width: f64, height: f64, camera_pos: DVec3) {
        for _ in 0..20 {
            let vel = dvec3(next_gaussian(), next_gaussian(), next_gaussian()) * 0.02;
            // The spawn point is backed up ten ticks of its own velocity.
            let pos = dvec3(
                feet.x + (2.0 * fastrand::f64() - 1.0) * width,
                feet.y + height * fastrand::f64(),
                feet.z + (2.0 * fastrand::f64() - 1.0) * width,
            ) - vel * 10.0;
            self.add_server_particle(super::ServerParticleKind::Poof, false, pos, vel, camera_pos);
        }
    }
}
