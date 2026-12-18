//! Eternal: entity rigs, vanilla poses as data.
//!
//! A model is a rig of named bones ([`EntityPart`]s: pivot, rest rotation,
//! parent, cubes). A pose is a program over those bones in the expression
//! language resource packs use for custom entity models (OptiFine CEM, as
//! Fresh Animations writes it): `part.rx = expression`. Vanilla's own poses
//! live in `rigs/*.jpm` and run on the same engine as a pack's, so a mob's
//! pose is one pipeline: its vanilla rig program, then any pack program
//! over it. A new mob, or a pose fix, is a data file, not renderer code.
//!
//! In a rig, `tx ty tz` move a part from its rest pivot (in model units,
//! as vanilla's `ModelPart.x += ...`), unlike a pack's, which place it in
//! the pack's frames. Reading a part gives its rest, or what an earlier
//! line wrote. Besides the CEM inputs, rigs read `rig_head_pitch`,
//! `rig_head_y_offset`, `rig_flap` and `rig_flap_speed`.
//!
//! Each rig file is checked against the Rust pose it replaced (tests below)
//! for random inputs: the same part transforms, to float precision.

// Eternal: foldhash, not SipHash; these maps are looked up per entity per
// frame.
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use foldhash::HashMap;

use crate::entity_model::{BakedEntityModel, PartAnim};
use crate::optifine_entity::anim::{self, Animations, Inputs};

/// The rigs, by name, as shipped.
const RIGS: &[(&str, &str)] = &[
    ("quadruped", include_str!("../rigs/quadruped.jpm")),
    ("chicken", include_str!("../rigs/chicken.jpm")),
    ("spider", include_str!("../rigs/spider.jpm")),
    ("silverfish", include_str!("../rigs/silverfish.jpm")),
    ("endermite", include_str!("../rigs/endermite.jpm")),
    ("blaze", include_str!("../rigs/blaze.jpm")),
    ("tadpole", include_str!("../rigs/tadpole.jpm")),
    ("squid", include_str!("../rigs/squid.jpm")),
    ("magma_cube", include_str!("../rigs/magma_cube.jpm")),
    ("ghast", include_str!("../rigs/ghast.jpm")),
    ("phantom", include_str!("../rigs/phantom.jpm")),
    ("humanoid", include_str!("../rigs/humanoid.jpm")),
    ("zombie", include_str!("../rigs/zombie.jpm")),
    ("skeleton", include_str!("../rigs/skeleton.jpm")),
    ("villager", include_str!("../rigs/villager.jpm")),
    ("enderman", include_str!("../rigs/enderman.jpm")),
    ("iron_golem", include_str!("../rigs/iron_golem.jpm")),
    ("snow_golem", include_str!("../rigs/snow_golem.jpm")),
    ("dolphin", include_str!("../rigs/dolphin.jpm")),
    ("fish", include_str!("../rigs/fish.jpm")),
    ("hoglin", include_str!("../rigs/hoglin.jpm")),
    ("wither", include_str!("../rigs/wither.jpm")),
    ("goat", include_str!("../rigs/goat.jpm")),
    ("polar_bear", include_str!("../rigs/polar_bear.jpm")),
    ("witch", include_str!("../rigs/witch.jpm")),
    ("arrow", include_str!("../rigs/arrow.jpm")),
    ("allay", include_str!("../rigs/allay.jpm")),
    ("boat", include_str!("../rigs/boat.jpm")),
    ("parrot", include_str!("../rigs/parrot.jpm")),
    ("bee", include_str!("../rigs/bee.jpm")),
    ("ravager", include_str!("../rigs/ravager.jpm")),
    ("vex", include_str!("../rigs/vex.jpm")),
    ("turtle", include_str!("../rigs/turtle.jpm")),
    ("armor_stand", include_str!("../rigs/armor_stand.jpm")),
    ("wolf", include_str!("../rigs/wolf.jpm")),
    ("feline", include_str!("../rigs/feline.jpm")),
    ("strider", include_str!("../rigs/strider.jpm")),
    ("end_crystal", include_str!("../rigs/end_crystal.jpm")),
    ("guardian", include_str!("../rigs/guardian.jpm")),
    ("illager", include_str!("../rigs/illager.jpm")),
    ("piglin", include_str!("../rigs/piglin.jpm")),
    ("panda", include_str!("../rigs/panda.jpm")),
    ("equine", include_str!("../rigs/equine.jpm")),
    ("elytra", include_str!("../rigs/elytra.jpm")),
    ("ender_dragon", include_str!("../rigs/ender_dragon.jpm")),
    (
        "armor_stand_armor",
        include_str!("../rigs/armor_stand_armor.jpm"),
    ),
];

fn entries(name: &str) -> Option<Vec<(String, String)>> {
    let text = RIGS.iter().find(|(n, _)| *n == name)?.1;
    Some(
        anim::read_animations(text)
            .into_iter()
            .flat_map(|block| block.entries)
            .collect(),
    )
}

struct Cached {
    program: Option<Arc<Animations>>,
    /// The model's part names when compiled: a model freed and another
    /// made at its address is told apart by them.
    names: Vec<String>,
}

type Key = (&'static str, usize, usize);

/// Eternal: read-locked on the way in: every posing thread looks up every
/// entity's program each frame, and a busy hub's eight spent a tenth of
/// their time waiting on each other for a plain mutex here.
static CACHE: RwLock<Option<HashMap<Key, Cached>>> = RwLock::new(None);

/// Eternal: bumped when a model the cache holds a program for is freed, so
/// each thread's [`LOCAL`] cache starts over.
static GENERATION: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Eternal: this thread's programs, by [`Key`], as of [`GENERATION`]:
    /// looked up with no lock and no shared count touched. Even read-locked,
    /// [`CACHE`] (and the program's own reference count) were counters every
    /// posing thread bumped for every mob, their cache line bouncing between
    /// the cores.
    static LOCAL: RefCell<(u64, HashMap<Key, Option<Arc<Animations>>>)> =
        RefCell::new((u64::MAX, HashMap::default()));
}

/// Eternal: `model` is being freed: a program cached for its address must
/// not be found by a model made there later.
pub(crate) fn forget(model: &BakedEntityModel) {
    let at = model.parts.as_ptr() as usize;
    let held = CACHE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|cache| cache.keys().any(|key| key.1 == at));
    if held {
        if let Some(cache) = CACHE.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
            cache.retain(|key, _| key.1 != at);
        }
        GENERATION.fetch_add(1, Ordering::AcqRel);
    }
}

/// Eternal: `f` given the rig `name`'s program for `model` ([`program`]),
/// lent from this thread's cache.
fn with_program<R>(
    name: &'static str,
    model: &BakedEntityModel,
    f: impl FnOnce(Option<&Animations>) -> R,
) -> R {
    let key = (name, model.parts.as_ptr() as usize, model.parts.len());
    let generation = GENERATION.load(Ordering::Acquire);
    let found = LOCAL.with_borrow(|(at, map)| {
        if *at != generation {
            return None;
        }
        map.get(&key)
            .map(|program| program.as_ref().map(Arc::as_ptr))
    });
    if let Some(found) = found {
        // SAFETY: the `Arc` behind it stays in this thread's cache until this
        // thread inserts into it again, which only [`with_program`] does,
        // and `f` (a rig run) never calls it.
        return f(found.map(|program| unsafe { &*program }));
    }
    let program = self::program(name, model);
    let result = f(program.as_deref());
    // A nested call, if there ever were one, just doesn't keep its result.
    LOCAL.with(|local| {
        if let Ok(mut local) = local.try_borrow_mut() {
            let (at, map) = &mut *local;
            if *at != generation || map.len() > 512 {
                map.clear();
                *at = generation;
            }
            map.insert(key, program);
        }
    });
    result
}

/// The rig `name`'s program for `model`, compiled once per model.
pub fn program(name: &'static str, model: &BakedEntityModel) -> Option<Arc<Animations>> {
    let key = (name, model.parts.as_ptr() as usize, model.parts.len());
    let same = |c: &Cached| c.names.iter().zip(&model.parts).all(|(a, b)| *a == b.name);
    {
        let cache = CACHE.read().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.as_ref().and_then(|cache| cache.get(&key))
            && same(c)
        {
            return c.program.clone();
        }
    }
    let mut cache = CACHE.write().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::default);
    if let Some(c) = cache.get(&key)
        && same(c)
    {
        return c.program.clone();
    }
    let program = entries(name).and_then(|e| anim::compile_rig(&e, model));
    if cache.len() > 512 {
        cache.clear();
    }
    cache.insert(
        key,
        Cached {
            program: program.clone(),
            names: model.parts.iter().map(|p| p.name.clone()).collect(),
        },
    );
    program
}

/// Eternal: the `ender_dragon` rig's inputs from its render state.
pub fn dragon_inputs(dragon: &crate::entity_model::EnderDragonAnims) -> Inputs {
    use anim::Param;
    const YROT: [Param; 24] = [
        Param::RigHistYRot0,
        Param::RigHistYRot1,
        Param::RigHistYRot2,
        Param::RigHistYRot3,
        Param::RigHistYRot4,
        Param::RigHistYRot5,
        Param::RigHistYRot6,
        Param::RigHistYRot7,
        Param::RigHistYRot8,
        Param::RigHistYRot9,
        Param::RigHistYRot10,
        Param::RigHistYRot11,
        Param::RigHistYRot12,
        Param::RigHistYRot13,
        Param::RigHistYRot14,
        Param::RigHistYRot15,
        Param::RigHistYRot16,
        Param::RigHistYRot17,
        Param::RigHistYRot18,
        Param::RigHistYRot19,
        Param::RigHistYRot20,
        Param::RigHistYRot21,
        Param::RigHistYRot22,
        Param::RigHistYRot23,
    ];
    const Y: [Param; 24] = [
        Param::RigHistY0,
        Param::RigHistY1,
        Param::RigHistY2,
        Param::RigHistY3,
        Param::RigHistY4,
        Param::RigHistY5,
        Param::RigHistY6,
        Param::RigHistY7,
        Param::RigHistY8,
        Param::RigHistY9,
        Param::RigHistY10,
        Param::RigHistY11,
        Param::RigHistY12,
        Param::RigHistY13,
        Param::RigHistY14,
        Param::RigHistY15,
        Param::RigHistY16,
        Param::RigHistY17,
        Param::RigHistY18,
        Param::RigHistY19,
        Param::RigHistY20,
        Param::RigHistY21,
        Param::RigHistY22,
        Param::RigHistY23,
    ];
    let mut inputs = Inputs::default();
    inputs.set(Param::RigFlap, dragon.flap_time);
    inputs.set(
        Param::RigDragonLanding,
        f32::from(u8::from(dragon.is_landing_or_taking_off)),
    );
    inputs.set(Param::RigSit, f32::from(u8::from(dragon.is_sitting)));
    inputs.set(Param::RigEggDistance, dragon.distance_to_egg as f32);
    let y0 = dragon.history[0].y;
    for (d, sample) in dragon.history.iter().enumerate() {
        inputs.set(YROT[d], sample.y_rot);
        inputs.set(Y[d], (sample.y - y0) as f32);
    }
    inputs
}

/// `model` posed by the rig `name` with `inputs`.
pub fn pose(name: &'static str, model: &BakedEntityModel, inputs: &Inputs) -> PartAnim {
    let mut anim = PartAnim::default();
    with_program(name, model, |program| {
        if let Some(program) = program {
            program.apply_local(model, &mut anim, inputs);
        }
    });
    anim
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity_model as em;
    use crate::optifine_entity::anim::Param;

    /// A small deterministic generator for the inputs.
    struct Rng(u32);
    impl Rng {
        fn next(&mut self, lo: f32, hi: f32) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            lo + (self.0 as f32 / u32::MAX as f32) * (hi - lo)
        }
    }

    fn assert_same(rig: &str, model: &BakedEntityModel, ours: &PartAnim, theirs: &PartAnim) {
        assert_close(rig, model, ours, theirs, 1e-4);
    }

    /// As [`assert_same`], within `tolerance`: chains of bones, each placed
    /// off the last (the dragon's neck and tail), gather float error.
    fn assert_close(
        rig: &str,
        model: &BakedEntityModel,
        ours: &PartAnim,
        theirs: &PartAnim,
        tolerance: f32,
    ) {
        let a = model.compute_part_transforms(ours);
        let b = model.compute_part_transforms(theirs);
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            assert!(
                x.abs_diff_eq(*y, tolerance),
                "{rig}: part {} differs\nrig  {x:?}\nrust {y:?}",
                model.parts[i].name
            );
        }
    }

    struct Case {
        pitch: f32,
        yaw: f32,
        swing: f32,
        speed: f32,
        inputs: Inputs,
    }

    fn cases() -> Vec<Case> {
        let mut rng = Rng(0x1234_5678);
        (0..200)
            .map(|_| {
                let (pitch, yaw) = (rng.next(-90.0, 90.0), rng.next(-75.0, 75.0));
                let (swing, speed) = (rng.next(0.0, 500.0), rng.next(0.0, 1.0));
                let mut inputs = Inputs::default();
                inputs.set(Param::HeadPitch, pitch);
                inputs.set(Param::RigHeadPitch, pitch);
                inputs.set(Param::HeadYaw, yaw);
                inputs.set(Param::LimbSwing, swing);
                inputs.set(Param::LimbSpeed, speed);
                Case {
                    pitch,
                    yaw,
                    swing,
                    speed,
                    inputs,
                }
            })
            .collect()
    }

    #[test]
    fn the_quadruped_rig_poses_as_vanilla() {
        let mut rng = Rng(99);
        for model in [
            em::bake_pig_model(),
            em::bake_cow_model(),
            em::bake_sheep_model(),
            em::bake_baby_pig_model(),
        ] {
            for mut c in cases() {
                let eat = (rng.next(0.0, 1.0) > 0.5).then(|| rng.next(-40.0, 40.0));
                let y_off = if eat.is_some() {
                    rng.next(0.0, 9.0)
                } else {
                    0.0
                };
                c.inputs.set(Param::RigHeadPitch, eat.unwrap_or(c.pitch));
                c.inputs.set(Param::RigHeadYOffset, y_off);
                let rust = em::compute_quadruped_anim(
                    &model, c.pitch, c.yaw, c.swing, c.speed, y_off, eat,
                );
                assert_same(
                    "quadruped",
                    &model,
                    &pose("quadruped", &model, &c.inputs),
                    &rust,
                );
            }
        }
    }

    #[test]
    fn the_chicken_rig_poses_as_vanilla() {
        let mut rng = Rng(7);
        for model in [em::bake_chicken_model(), em::bake_baby_chicken_model()] {
            for mut c in cases() {
                let (flap, flap_speed) = (rng.next(0.0, 100.0), rng.next(0.0, 1.0));
                c.inputs.set(Param::RigFlap, flap);
                c.inputs.set(Param::RigFlapSpeed, flap_speed);
                let rust = em::compute_chicken_anim(
                    &model, c.pitch, c.yaw, c.swing, c.speed, flap, flap_speed,
                );
                assert_same(
                    "chicken",
                    &model,
                    &pose("chicken", &model, &c.inputs),
                    &rust,
                );
            }
        }
    }

    #[test]
    fn the_elytra_rig_poses_as_vanilla() {
        let mut rng = Rng(41);
        for model in [em::bake_elytra_model(false), em::bake_elytra_model(true)] {
            for _ in 0..200 {
                let rot = glam::Vec3::new(
                    rng.next(-1.0, 1.0),
                    rng.next(-1.0, 1.0),
                    rng.next(-3.0, 3.0),
                );
                let crouching = rng.next(0.0, 1.0) > 0.5;
                let mut inputs = Inputs::default();
                inputs.set(Param::RigWingX, rot.x);
                inputs.set(Param::RigWingY, rot.y);
                inputs.set(Param::RigWingZ, rot.z);
                inputs.set(Param::RigCrouching, f32::from(u8::from(crouching)));
                let rust = em::compute_elytra_anim(&model, rot, crouching);
                assert_same("elytra", &model, &pose("elytra", &model, &inputs), &rust);
            }
        }
    }

    #[test]
    fn the_ender_dragon_rig_poses_as_vanilla() {
        let model = em::bake_ender_dragon_model();
        let mut rng = Rng(77);
        for case in 0..300 {
            let mut dragon = em::EnderDragonAnims {
                flap_time: rng.next(0.0, 50.0),
                is_landing_or_taking_off: case % 5 == 1,
                is_sitting: case % 5 == 2,
                distance_to_egg: f64::from(rng.next(0.0, 4000.0)),
                ..Default::default()
            };
            let base_y = f64::from(rng.next(-60.0, 200.0));
            for sample in &mut dragon.history {
                sample.y = base_y + f64::from(rng.next(-6.0, 6.0));
                sample.y_rot = rng.next(-400.0, 400.0);
            }
            let inputs = super::dragon_inputs(&dragon);
            let rust = em::compute_ender_dragon_anim(&model, &dragon);
            assert_close(
                "ender_dragon",
                &model,
                &pose("ender_dragon", &model, &inputs),
                &rust,
                1e-3,
            );
        }
    }

    #[test]
    fn the_spider_rig_poses_as_vanilla() {
        for model in [em::bake_spider_model(), em::bake_cave_spider_model()] {
            for c in cases() {
                let rust = em::compute_spider_anim(&model, c.pitch, c.yaw, c.swing, c.speed);
                assert_same("spider", &model, &pose("spider", &model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_segmented_rigs_pose_as_vanilla() {
        let mut rng = Rng(3);
        let models = [
            ("silverfish", em::bake_silverfish_model()),
            ("endermite", em::bake_endermite_model()),
            ("blaze", em::bake_blaze_model()),
            ("tadpole", em::bake_tadpole_model()),
        ];
        for (name, model) in &models {
            for mut c in cases() {
                let age = rng.next(0.0, 24000.0);
                let water = rng.next(0.0, 1.0) > 0.5;
                c.inputs.set(Param::Age, age);
                c.inputs.set_bool(Param::IsInWater, water);
                let rust = match *name {
                    "silverfish" => em::compute_silverfish_anim(model, age),
                    "endermite" => em::compute_endermite_anim(model, age),
                    "blaze" => em::compute_blaze_anim(model, c.pitch, c.yaw, age),
                    _ => em::compute_tadpole_anim(model, age, water),
                };
                assert_same(name, model, &pose(name, model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_second_batch_poses_as_vanilla() {
        let mut rng = Rng(11);
        let models = [
            ("squid", em::bake_squid_model()),
            ("magma_cube", em::bake_magma_cube_model()),
            ("ghast", em::bake_ghast_model()),
            ("ghast", em::bake_happy_ghast_model()),
            ("ghast", em::bake_happy_ghast_harness_model(false)),
            ("phantom", em::bake_phantom_model()),
        ];
        for (name, model) in &models {
            for mut c in cases() {
                let (age, x) = (rng.next(0.0, 24000.0), rng.next(-1.5, 2.0));
                let (item, ridden) = (rng.next(0.0, 1.0) > 0.5, rng.next(0.0, 1.0) > 0.5);
                c.inputs.set(Param::Age, age);
                c.inputs.set(Param::RigTentacleAngle, x);
                c.inputs.set(Param::RigSquish, x);
                c.inputs.set(Param::RigFlap, age);
                c.inputs.set_bool(Param::RigBodyItem, item);
                c.inputs.set_bool(Param::RigRidden, ridden);
                let rust = match *name {
                    "squid" => em::compute_squid_anim(model, x),
                    "magma_cube" => em::compute_magma_cube_anim(model, x),
                    "ghast" => em::compute_ghast_anim(
                        model,
                        age,
                        &em::HappyGhastAnims {
                            has_body_item: item,
                            is_ridden: ridden,
                        },
                    ),
                    _ => em::compute_phantom_anim(model, age),
                };
                assert_same(name, model, &pose(name, model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_humanoid_rigs_pose_as_vanilla() {
        let mut rng = Rng(23);
        let flip = |rng: &mut Rng| rng.next(0.0, 1.0) > 0.5;
        let models = [
            ("humanoid", em::bake_player_model(false)),
            ("humanoid", em::bake_player_model(true)),
            ("humanoid", em::bake_zombie_model()),
            ("zombie", em::bake_zombie_model()),
            ("zombie", em::bake_husk_model()),
            ("skeleton", em::bake_skeleton_model()),
            ("skeleton", em::bake_bogged_model(false)),
        ];
        for (name, model) in &models {
            for mut c in cases() {
                let (age, attack) = (rng.next(0.0, 24000.0), rng.next(0.0, 1.0));
                let (crouch, ride, aggro, raise, bow) = (
                    flip(&mut rng),
                    flip(&mut rng),
                    flip(&mut rng),
                    flip(&mut rng),
                    flip(&mut rng),
                );
                c.inputs.set(Param::Age, age);
                c.inputs.set(Param::RigLimbSpeed, c.speed);
                c.inputs.set(Param::RigAttack, attack);
                c.inputs.set_bool(Param::RigCrouching, crouch);
                c.inputs.set_bool(Param::RigPassenger, ride);
                c.inputs.set_bool(Param::RigAggressive, aggro);
                c.inputs.set_bool(Param::RigRaiseArms, raise);
                c.inputs.set_bool(Param::RigHoldingBow, bow);
                let rust = match *name {
                    "humanoid" => em::compute_humanoid_anim(
                        model, c.pitch, c.yaw, c.swing, c.speed, crouch, ride,
                    ),
                    "zombie" => em::compute_zombie_anim(
                        model, c.pitch, c.yaw, c.swing, c.speed, aggro, raise, age, attack,
                    ),
                    _ => em::compute_skeleton_anim(
                        model, c.pitch, c.yaw, c.swing, c.speed, aggro, bow, age, attack,
                    ),
                };
                assert_same(name, model, &pose(name, model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_villager_and_golem_rigs_pose_as_vanilla() {
        let mut rng = Rng(31);
        let models = [
            ("villager", em::bake_villager_model(false)),
            ("villager", em::bake_villager_model(true)),
            ("enderman", em::bake_enderman_model()),
            ("iron_golem", em::bake_iron_golem_model()),
            ("snow_golem", em::bake_snow_golem_model()),
        ];
        for (name, model) in &models {
            for mut c in cases() {
                let age = rng.next(0.0, 24000.0);
                let (unhappy, creepy, carrying) = (
                    rng.next(0.0, 1.0) > 0.5,
                    rng.next(0.0, 1.0) > 0.5,
                    rng.next(0.0, 1.0) > 0.5,
                );
                // Each golem state half the time: idle, punching, offering.
                let attack = if rng.next(0.0, 1.0) > 0.5 {
                    rng.next(0.0, 10.0)
                } else {
                    0.0
                };
                let flower = if rng.next(0.0, 1.0) > 0.5 {
                    rng.next(0.0, 400.0) as u32
                } else {
                    0
                };
                c.inputs.set(Param::Age, age);
                c.inputs.set_bool(Param::RigUnhappy, unhappy);
                c.inputs.set_bool(Param::RigCreepy, creepy);
                c.inputs.set_bool(Param::RigCarrying, carrying);
                c.inputs.set(Param::RigAttackTicks, attack);
                c.inputs.set(Param::RigOfferFlower, flower as f32);
                let rust = match *name {
                    "villager" => em::compute_villager_anim(
                        model, c.pitch, c.yaw, c.swing, c.speed, unhappy, age,
                    ),
                    "enderman" => em::compute_enderman_anim(
                        model, c.pitch, c.yaw, c.swing, c.speed, age, creepy, carrying,
                    ),
                    "iron_golem" => em::compute_golem_anim(
                        model, c.pitch, c.yaw, c.swing, c.speed, attack, flower,
                    ),
                    _ => em::compute_snow_golem_anim(model, c.pitch, c.yaw),
                };
                assert_same(name, model, &pose(name, model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_water_and_nether_rigs_pose_as_vanilla() {
        let mut rng = Rng(47);
        let models = [
            ("dolphin", em::bake_dolphin_model()),
            ("fish", em::bake_cod_model()),
            ("fish", em::bake_salmon_model(1.0)),
            ("fish", em::bake_tropical_fish_model(true, 0.0)),
            ("fish", em::bake_pufferfish_model(2)),
            ("fish", em::bake_pufferfish_model(0)),
            ("hoglin", em::bake_hoglin_model()),
            ("wither", em::bake_wither_model()),
        ];
        for (name, model) in &models {
            for mut c in cases() {
                let age = rng.next(0.0, 24000.0);
                let (water, flag, baby) = (
                    rng.next(0.0, 1.0) > 0.5,
                    rng.next(0.0, 1.0) > 0.5,
                    rng.next(0.0, 1.0) > 0.5,
                );
                let attack = rng.next(0.0, 10.0);
                let heads = [rng.next(-60.0, 60.0), rng.next(-60.0, 60.0)];
                let yaws = [rng.next(-300.0, 300.0), rng.next(-300.0, 300.0)];
                let body = rng.next(-180.0, 180.0);
                c.inputs.set(Param::Age, age);
                c.inputs.set_bool(Param::IsInWater, water);
                c.inputs.set_bool(Param::IsChild, baby);
                c.inputs.set_bool(Param::RigMoving, flag);
                c.inputs.set_bool(Param::RigPufferfish, flag);
                c.inputs.set(Param::RigAttackTicks, attack);
                c.inputs.set(Param::RigSidePitchRight, heads[0]);
                c.inputs.set(Param::RigSidePitchLeft, heads[1]);
                c.inputs.set(Param::RigSideYawRight, yaws[0] - body);
                c.inputs.set(Param::RigSideYawLeft, yaws[1] - body);
                let rust = match *name {
                    "dolphin" => em::compute_dolphin_anim(model, c.pitch, c.yaw, age, flag),
                    "fish" => em::compute_fish_anim(model, age, water, flag),
                    "hoglin" => {
                        em::compute_hoglin_anim(model, c.yaw, c.swing, c.speed, baby, attack as i32)
                    }
                    _ => em::compute_wither_anim(
                        model,
                        c.pitch,
                        c.yaw,
                        body,
                        age,
                        &em::WitherAnims {
                            x_head_rots: heads,
                            y_head_rots: yaws,
                        },
                    ),
                };
                assert_same(name, model, &pose(name, model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_quadruped_and_villager_variants_pose_as_vanilla() {
        let mut rng = Rng(59);
        let flip = |rng: &mut Rng| rng.next(0.0, 1.0) > 0.5;
        let models = [
            ("goat", em::bake_goat_model()),
            ("polar_bear", em::bake_polar_bear_model()),
            ("witch", em::bake_witch_model()),
            ("arrow", em::bake_arrow_model()),
        ];
        for (name, model) in &models {
            for mut c in cases() {
                let age = rng.next(0.0, 24000.0);
                let (baby, left, right, holding) = (
                    flip(&mut rng),
                    flip(&mut rng),
                    flip(&mut rng),
                    flip(&mut rng),
                );
                let ram = if flip(&mut rng) {
                    rng.next(-1.0, 1.0)
                } else {
                    0.0
                };
                let stand = if flip(&mut rng) {
                    rng.next(0.0, 1.0)
                } else {
                    0.0
                };
                let nose = rng.next(0.0, 0.09);
                let shake = if flip(&mut rng) {
                    rng.next(0.0, 7.0)
                } else {
                    0.0
                };
                c.inputs.set(Param::Age, age);
                c.inputs.set_bool(Param::IsChild, baby);
                c.inputs.set(Param::RigRam, ram);
                c.inputs.set_bool(Param::RigLeftHorn, left);
                c.inputs.set_bool(Param::RigRightHorn, right);
                c.inputs.set(Param::RigStand, stand);
                c.inputs.set(Param::RigNoseSpeed, nose);
                c.inputs.set_bool(Param::RigHolding, holding);
                c.inputs.set(Param::RigShake, shake);
                let rust = match *name {
                    "goat" => em::compute_goat_anim(
                        model,
                        c.pitch,
                        c.yaw,
                        c.swing,
                        c.speed,
                        baby,
                        &em::GoatAnims {
                            has_left_horn: left,
                            has_right_horn: right,
                            ramming_x_head_rot: ram,
                        },
                    ),
                    "polar_bear" => em::compute_polar_bear_anim(
                        model,
                        c.pitch,
                        c.yaw,
                        c.swing,
                        c.speed,
                        stand,
                        if baby { 0.5 } else { 1.0 },
                    ),
                    "witch" => em::compute_witch_anim(
                        model, c.pitch, c.yaw, c.swing, c.speed, age, nose, holding,
                    ),
                    _ => em::compute_arrow_anim(model, shake),
                };
                assert_same(name, model, &pose(name, model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_allay_and_boat_rigs_pose_as_vanilla() {
        let mut rng = Rng(71);
        let flip = |rng: &mut Rng| rng.next(0.0, 1.0) > 0.5;
        use pomme_registry::builtin::EntityKind;
        let models = [
            ("allay", em::bake_allay_model()),
            ("boat", em::bake_boat(EntityKind::OakBoat).0),
            ("boat", em::bake_boat(EntityKind::BambooRaft).0),
        ];
        for (name, model) in &models {
            for mut c in cases() {
                let age = rng.next(0.0, 24000.0);
                let a = em::AllayAnims {
                    dancing: flip(&mut rng),
                    spinning: flip(&mut rng),
                    spinning_progress: rng.next(0.0, 1.0),
                    holding_progress: rng.next(0.0, 1.0),
                };
                let (left, right) = (rng.next(-50.0, 50.0), rng.next(-50.0, 50.0));
                c.inputs.set(Param::Age, age);
                c.inputs.set_bool(Param::RigDancing, a.dancing);
                c.inputs.set_bool(Param::RigSpinning, a.spinning);
                c.inputs.set(Param::RigSpinProgress, a.spinning_progress);
                c.inputs.set(Param::RigHoldingProgress, a.holding_progress);
                c.inputs.set(Param::RigRowLeft, left);
                c.inputs.set(Param::RigRowRight, right);
                let rust = match *name {
                    "allay" => {
                        em::compute_allay_anim(model, c.pitch, c.yaw, c.swing, c.speed, age, &a)
                    }
                    _ => em::compute_boat_anim(model, left, right),
                };
                assert_same(name, model, &pose(name, model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_parrot_and_bee_rigs_pose_as_vanilla() {
        use em::ParrotPose;
        let mut rng = Rng(83);
        let flip = |rng: &mut Rng| rng.next(0.0, 1.0) > 0.5;
        let poses = [
            ParrotPose::Flying,
            ParrotPose::Standing,
            ParrotPose::Sitting,
            ParrotPose::Party,
        ];
        let models = [
            ("parrot", em::bake_parrot_model()),
            ("bee", em::bake_bee_model()),
        ];
        for (name, model) in &models {
            for mut c in cases() {
                let age = rng.next(0.0, 24000.0);
                let pose_i = (rng.next(0.0, 4.0) as usize).min(3);
                let parrot = em::ParrotAnims {
                    flap_angle: rng.next(0.0, 2.0),
                    pose: poses[pose_i],
                };
                let bee = em::BeeAnims {
                    roll_amount: if flip(&mut rng) {
                        rng.next(0.0, 1.0)
                    } else {
                        0.0
                    },
                    has_stinger: flip(&mut rng),
                    is_on_ground: flip(&mut rng),
                    is_angry: flip(&mut rng),
                };
                c.inputs.set(Param::Age, age);
                c.inputs.set(Param::RigParrotPose, pose_i as f32);
                c.inputs.set(Param::RigFlapAngle, parrot.flap_angle);
                c.inputs.set_bool(Param::RigOnGround, bee.is_on_ground);
                c.inputs.set_bool(Param::RigAngry, bee.is_angry);
                c.inputs.set(Param::RigRoll, bee.roll_amount);
                c.inputs.set_bool(Param::RigStinger, bee.has_stinger);
                let rust = match *name {
                    "parrot" => em::compute_parrot_anim(
                        model, c.pitch, c.yaw, c.swing, c.speed, age, &parrot,
                    ),
                    _ => em::compute_bee_anim(model, age, &bee),
                };
                assert_same(name, model, &pose(name, model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_turtle_rig_poses_as_vanilla() {
        let mut rng = Rng(97);
        let flip = |rng: &mut Rng| rng.next(0.0, 1.0) > 0.5;
        for (baby, model) in [
            (false, em::bake_turtle_model()),
            (true, em::bake_baby_turtle_model()),
        ] {
            for mut c in cases() {
                let t = em::TurtleAnims {
                    on_land: flip(&mut rng),
                    laying_egg: flip(&mut rng),
                    // `!isBaby() && hasEgg()`.
                    has_egg: !baby && flip(&mut rng),
                };
                c.inputs.set_bool(Param::RigOnLand, t.on_land);
                c.inputs.set_bool(Param::RigLayingEgg, t.laying_egg);
                c.inputs.set_bool(Param::RigHasEgg, t.has_egg);
                let rust = em::compute_turtle_anim(&model, c.pitch, c.yaw, c.swing, c.speed, &t);
                assert_same("turtle", &model, &pose("turtle", &model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_armor_stand_rigs_pose_as_vanilla() {
        let mut rng = Rng(101);
        let models = [
            ("armor_stand", em::bake_armor_stand_model(false)),
            ("armor_stand", em::bake_armor_stand_model(true)),
            (
                "armor_stand_armor",
                em::bake_armor_stand_armor_model(em::HumanoidArmorSlot::Chest),
            ),
            (
                "armor_stand_armor",
                em::bake_armor_stand_armor_model(em::HumanoidArmorSlot::Legs),
            ),
        ];
        let limbs = [
            [
                Param::RigPoseHeadX,
                Param::RigPoseHeadY,
                Param::RigPoseHeadZ,
            ],
            [
                Param::RigPoseBodyX,
                Param::RigPoseBodyY,
                Param::RigPoseBodyZ,
            ],
            [
                Param::RigPoseLeftArmX,
                Param::RigPoseLeftArmY,
                Param::RigPoseLeftArmZ,
            ],
            [
                Param::RigPoseRightArmX,
                Param::RigPoseRightArmY,
                Param::RigPoseRightArmZ,
            ],
            [
                Param::RigPoseLeftLegX,
                Param::RigPoseLeftLegY,
                Param::RigPoseLeftLegZ,
            ],
            [
                Param::RigPoseRightLegX,
                Param::RigPoseRightLegY,
                Param::RigPoseRightLegZ,
            ],
        ];
        for (name, model) in &models {
            for mut c in cases() {
                let mut poses = [[0.0; 3]; 6];
                for (limb, params) in poses.iter_mut().zip(&limbs) {
                    for (v, p) in limb.iter_mut().zip(params) {
                        *v = rng.next(-180.0, 180.0);
                        c.inputs.set(*p, *v);
                    }
                }
                let stand = em::ArmorStandPose {
                    poses,
                    show_arms: rng.next(0.0, 1.0) > 0.5,
                    show_base_plate: rng.next(0.0, 1.0) > 0.5,
                    y_rot_deg: rng.next(-180.0, 180.0),
                };
                c.inputs.set(Param::RigStandYaw, stand.y_rot_deg);
                c.inputs.set_bool(Param::RigShowArms, stand.show_arms);
                c.inputs
                    .set_bool(Param::RigShowBasePlate, stand.show_base_plate);
                let rust = em::compute_armor_stand_anim(model, &stand);
                assert_same(name, model, &pose(name, model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_wolf_feline_and_strider_rigs_pose_as_vanilla() {
        let mut rng = Rng(103);
        let flip = |rng: &mut Rng| rng.next(0.0, 1.0) > 0.5;
        for (baby, model) in [
            (false, em::bake_wolf_model()),
            (true, em::bake_baby_wolf_model()),
        ] {
            for mut c in cases() {
                let w = em::WolfAnimInputs {
                    is_sitting: flip(&mut rng),
                    is_angry: flip(&mut rng),
                    is_baby: baby,
                    tail_angle: rng.next(0.0, 2.0),
                    head_roll_angle: rng.next(-0.5, 0.5),
                    shake_anim: if flip(&mut rng) {
                        rng.next(0.0, 2.0)
                    } else {
                        0.0
                    },
                };
                c.inputs.set_bool(Param::IsSitting, w.is_sitting);
                c.inputs.set_bool(Param::IsChild, baby);
                c.inputs.set_bool(Param::RigWolfAngry, w.is_angry);
                c.inputs.set(Param::RigTailAngle, w.tail_angle);
                c.inputs.set(Param::RigHeadRoll, w.head_roll_angle);
                c.inputs.set(Param::RigWetShake, w.shake_anim);
                let rust = em::compute_wolf_anim(&model, c.pitch, c.yaw, c.swing, c.speed, &w);
                assert_same("wolf", &model, &pose("wolf", &model, &c.inputs), &rust);
            }
        }
        for (baby, model) in [
            (false, em::bake_cat_model()),
            (true, em::bake_baby_cat_model()),
            (false, em::bake_ocelot_model()),
            (true, em::bake_baby_ocelot_model()),
        ] {
            for mut c in cases() {
                let lying = flip(&mut rng);
                let f = em::FelineAnimInputs {
                    is_crouching: flip(&mut rng),
                    is_sprinting: flip(&mut rng),
                    is_sitting: flip(&mut rng),
                    lie_down_amount: if lying { rng.next(0.0, 1.0) } else { 0.0 },
                    lie_down_amount_tail: if lying { rng.next(0.0, 1.0) } else { 0.0 },
                    relax_state_one_amount: if flip(&mut rng) {
                        rng.next(0.0, 1.0)
                    } else {
                        0.0
                    },
                    is_baby: baby,
                };
                c.inputs.set_bool(Param::IsSneaking, f.is_crouching);
                c.inputs.set_bool(Param::IsSprinting, f.is_sprinting);
                c.inputs.set_bool(Param::IsSitting, f.is_sitting);
                c.inputs.set_bool(Param::IsChild, baby);
                c.inputs.set(Param::RigLieDown, f.lie_down_amount);
                c.inputs.set(Param::RigLieDownTail, f.lie_down_amount_tail);
                c.inputs.set(Param::RigRelax, f.relax_state_one_amount);
                let rust = em::compute_feline_anim(&model, c.pitch, c.yaw, c.swing, c.speed, &f);
                assert_same("feline", &model, &pose("feline", &model, &c.inputs), &rust);
            }
        }
        for (baby, model) in [
            (false, em::bake_strider_model()),
            (true, em::bake_baby_strider_model()),
        ] {
            for mut c in cases() {
                let (age, ridden) = (rng.next(0.0, 24000.0), flip(&mut rng));
                c.inputs.set(Param::Age, age);
                c.inputs.set_bool(Param::IsChild, baby);
                c.inputs.set_bool(Param::IsRidden, ridden);
                let rust = em::compute_strider_anim(
                    &model, baby, c.pitch, c.yaw, c.swing, c.speed, age, ridden,
                );
                assert_same(
                    "strider",
                    &model,
                    &pose("strider", &model, &c.inputs),
                    &rust,
                );
            }
        }
    }

    #[test]
    fn the_end_crystal_and_guardian_rigs_pose_as_vanilla() {
        let mut rng = Rng(107);
        let flip = |rng: &mut Rng| rng.next(0.0, 1.0) > 0.5;
        let crystal = em::bake_end_crystal_model();
        for mut c in cases() {
            let (age, bottom) = (rng.next(0.0, 24000.0), flip(&mut rng));
            c.inputs.set(Param::Age, age);
            c.inputs.set_bool(Param::RigShowsBottom, bottom);
            let rust = em::compute_end_crystal_anim(&crystal, age, bottom);
            assert_same(
                "end_crystal",
                &crystal,
                &pose("end_crystal", &crystal, &c.inputs),
                &rust,
            );
        }
        for model in [
            em::bake_guardian_model(false),
            em::bake_guardian_model(true),
        ] {
            for mut c in cases() {
                let age = rng.next(0.0, 24000.0);
                let look = flip(&mut rng).then(|| {
                    let mut v = || {
                        glam::DVec3::new(
                            rng.next(-20.0, 20.0) as f64,
                            rng.next(-20.0, 20.0) as f64,
                            rng.next(-20.0, 20.0) as f64,
                        )
                    };
                    (v(), v(), v().normalize())
                });
                let guardian = em::GuardianAnims {
                    spikes: rng.next(0.0, 1.0),
                    tail: rng.next(0.0, 100.0),
                    look,
                    beam: None,
                };
                c.inputs.set(Param::Age, age);
                c.inputs.set(Param::RigSpikes, guardian.spikes);
                c.inputs.set(Param::RigGuardianTail, guardian.tail);
                if let Some((eye, at, dir)) = look {
                    let (up, side) = em::guardian_eye(eye, at, dir);
                    c.inputs.set_bool(Param::RigLooking, true);
                    c.inputs.set_bool(Param::RigEyeUp, up);
                    c.inputs.set(Param::RigEyeSide, side);
                }
                let rust = em::compute_guardian_anim(
                    &model,
                    &em::GuardianState {
                        head_x_rot_deg: c.pitch,
                        local_head_y_rot_deg: c.yaw,
                        age_in_ticks: age,
                        guardian,
                    },
                );
                assert_same(
                    "guardian",
                    &model,
                    &pose("guardian", &model, &c.inputs),
                    &rust,
                );
            }
        }
    }

    #[test]
    fn the_illager_piglin_and_panda_rigs_pose_as_vanilla() {
        let mut rng = Rng(109);
        let flip = |rng: &mut Rng| rng.next(0.0, 1.0) > 0.5;
        let illager_poses = [
            em::IllagerArmPose::Crossed,
            em::IllagerArmPose::Attacking,
            em::IllagerArmPose::Spellcasting,
            em::IllagerArmPose::BowAndArrow,
            em::IllagerArmPose::CrossbowHold,
            em::IllagerArmPose::CrossbowCharge,
            em::IllagerArmPose::Celebrating,
            em::IllagerArmPose::Neutral,
        ];
        for model in [em::bake_illager_model(false), em::bake_illager_model(true)] {
            for mut c in cases() {
                let n = (rng.next(0.0, 7.99)) as usize;
                let s = em::IllagerState {
                    head_x_rot_deg: c.pitch,
                    local_head_y_rot_deg: c.yaw,
                    walk_pos: c.swing,
                    walk_speed: c.speed,
                    age_in_ticks: rng.next(0.0, 24000.0),
                    swing_animation: if flip(&mut rng) {
                        rng.next(0.0, 1.0)
                    } else {
                        0.0
                    },
                    is_riding: flip(&mut rng),
                    has_main_hand_item: flip(&mut rng),
                    illager: em::IllagerAnims {
                        arm_pose: illager_poses[n],
                        left_handed: flip(&mut rng),
                        ticks_using_item: rng.next(0.0, 40.0),
                    },
                };
                c.inputs.set(Param::Age, s.age_in_ticks);
                c.inputs.set(Param::RigSwing, s.swing_animation);
                c.inputs.set_bool(Param::IsRiding, s.is_riding);
                c.inputs.set_bool(Param::RigHasItem, s.has_main_hand_item);
                c.inputs.set(Param::RigIllagerPose, n as f32);
                c.inputs
                    .set_bool(Param::RigLeftHanded, s.illager.left_handed);
                c.inputs
                    .set(Param::RigTicksUsing, s.illager.ticks_using_item);
                let rust = em::compute_illager_anim(&model, &s);
                assert_same(
                    "illager",
                    &model,
                    &pose("illager", &model, &c.inputs),
                    &rust,
                );
            }
        }
        let piglin_poses = [
            em::PiglinArmPose::AttackingWithMeleeWeapon,
            em::PiglinArmPose::CrossbowHold,
            em::PiglinArmPose::CrossbowCharge,
            em::PiglinArmPose::AdmiringItem,
            em::PiglinArmPose::Dancing,
            em::PiglinArmPose::Default,
        ];
        for (baby, model) in [
            (false, em::bake_piglin_model()),
            (true, em::bake_baby_piglin_model()),
        ] {
            for mut c in cases() {
                let n = (rng.next(0.0, 5.99)) as usize;
                let zombified = flip(&mut rng);
                let gliding = flip(&mut rng) && flip(&mut rng);
                let s = em::PiglinState {
                    head_x_rot_deg: c.pitch,
                    local_head_y_rot_deg: c.yaw,
                    walk_pos: c.swing,
                    walk_speed: c.speed,
                    speed_value: if gliding { rng.next(0.5, 1.0) } else { 1.0 },
                    is_fall_flying: gliding,
                    age_in_ticks: rng.next(0.0, 24000.0),
                    swing_animation: if flip(&mut rng) {
                        rng.next(0.0, 1.0)
                    } else {
                        0.0
                    },
                    is_baby: baby,
                    is_crouching: flip(&mut rng),
                    is_passenger: flip(&mut rng),
                    has_main_hand_item: flip(&mut rng),
                    zombified_aggressive: zombified.then(|| flip(&mut rng)),
                    piglin: em::PiglinAnims {
                        arm_pose: if zombified {
                            em::PiglinArmPose::Default
                        } else {
                            piglin_poses[n]
                        },
                        left_handed: flip(&mut rng),
                        ticks_using_item: rng.next(0.0, 40.0),
                    },
                };
                c.inputs.set(Param::Age, s.age_in_ticks);
                c.inputs.set(Param::RigSwing, s.swing_animation);
                c.inputs.set(Param::RigSpeedValue, s.speed_value);
                c.inputs.set_bool(Param::RigFallFlying, gliding);
                c.inputs.set_bool(Param::IsChild, baby);
                c.inputs.set_bool(Param::IsSneaking, s.is_crouching);
                c.inputs.set_bool(Param::IsRiding, s.is_passenger);
                c.inputs.set_bool(Param::RigHasItem, s.has_main_hand_item);
                c.inputs.set_bool(Param::RigZombified, zombified);
                c.inputs
                    .set_bool(Param::RigAggressive, s.zombified_aggressive == Some(true));
                c.inputs
                    .set(Param::RigPiglinPose, s.piglin.arm_pose as u8 as f32);
                c.inputs
                    .set_bool(Param::RigLeftHanded, s.piglin.left_handed);
                c.inputs
                    .set(Param::RigTicksUsing, s.piglin.ticks_using_item);
                let rust = em::compute_piglin_anim(&model, &s);
                assert_same("piglin", &model, &pose("piglin", &model, &c.inputs), &rust);
            }
        }
        for (baby, model) in [
            (false, em::bake_panda_model()),
            (true, em::bake_baby_panda_model()),
        ] {
            for mut c in cases() {
                let p = em::PandaAnims {
                    is_unhappy: flip(&mut rng),
                    is_sneezing: flip(&mut rng),
                    sneeze_time: rng.next(0.0, 25.0) as i32,
                    is_eating: flip(&mut rng),
                    is_scared: flip(&mut rng),
                    sit_amount: if flip(&mut rng) {
                        rng.next(0.0, 1.0)
                    } else {
                        0.0
                    },
                    lie_on_back_amount: if flip(&mut rng) {
                        rng.next(0.0, 1.0)
                    } else {
                        0.0
                    },
                    roll_amount: if !baby && flip(&mut rng) {
                        rng.next(0.0, 1.0)
                    } else {
                        0.0
                    },
                    roll_time: 0.0,
                };
                let age = rng.next(0.0, 24000.0);
                c.inputs.set(Param::Age, age);
                c.inputs.set_bool(Param::IsChild, baby);
                c.inputs.set_bool(Param::RigPandaUnhappy, p.is_unhappy);
                c.inputs.set_bool(Param::RigSneezing, p.is_sneezing);
                c.inputs.set(Param::RigSneezeTime, p.sneeze_time as f32);
                c.inputs.set_bool(Param::RigEating, p.is_eating);
                c.inputs.set_bool(Param::RigScared, p.is_scared);
                c.inputs.set(Param::RigSit, p.sit_amount);
                c.inputs.set(Param::RigLieOnBack, p.lie_on_back_amount);
                c.inputs.set(Param::RigRollAmount, p.roll_amount);
                let rust =
                    em::compute_panda_anim(&model, baby, c.pitch, c.yaw, c.swing, c.speed, age, &p);
                assert_same("panda", &model, &pose("panda", &model, &c.inputs), &rust);
            }
        }
    }

    #[test]
    fn the_equine_rig_poses_as_vanilla() {
        let mut rng = Rng(113);
        let flip = |rng: &mut Rng| rng.next(0.0, 1.0) > 0.5;
        for (kind, n, model) in [
            (em::EquineKind::Adult, 0.0, em::bake_horse_model()),
            (em::EquineKind::Adult, 0.0, em::bake_donkey_model(1.0, true)),
            (em::EquineKind::BabyHorse, 1.0, em::bake_baby_horse_model()),
            (
                em::EquineKind::BabyDonkey,
                2.0,
                em::bake_baby_donkey_model(),
            ),
        ] {
            for mut c in cases() {
                let e = em::EquineAnimInputs {
                    kind,
                    eat_anim: if flip(&mut rng) {
                        rng.next(0.0, 1.0)
                    } else {
                        0.0
                    },
                    stand_anim: if flip(&mut rng) {
                        rng.next(0.0, 1.0)
                    } else {
                        0.0
                    },
                    feeding_anim: rng.next(0.0, 1.0),
                    animate_tail: flip(&mut rng),
                };
                let age = rng.next(0.0, 24000.0);
                c.inputs.set(Param::Age, age);
                c.inputs.set(Param::RigEquineKind, n);
                c.inputs.set(Param::RigEat, e.eat_anim);
                c.inputs.set(Param::RigStandAnim, e.stand_anim);
                c.inputs.set(Param::RigFeeding, e.feeding_anim);
                c.inputs.set_bool(Param::RigTailSwish, e.animate_tail);
                let rust =
                    em::compute_equine_anim(&model, c.pitch, c.yaw, c.swing, c.speed, age, &e);
                assert_same("equine", &model, &pose("equine", &model, &c.inputs), &rust);
            }
        }
    }

    /// Every line of every rig compiles against the model it poses: a typo
    /// would otherwise only show as a part that stopped moving.
    #[test]
    fn every_rig_line_compiles() {
        let models = [
            ("squid", em::bake_squid_model()),
            ("magma_cube", em::bake_magma_cube_model()),
            ("ghast", em::bake_ghast_model()),
            ("phantom", em::bake_phantom_model()),
            ("humanoid", em::bake_player_model(false)),
            ("zombie", em::bake_zombie_model()),
            ("skeleton", em::bake_skeleton_model()),
            ("villager", em::bake_villager_model(false)),
            ("enderman", em::bake_enderman_model()),
            ("iron_golem", em::bake_iron_golem_model()),
            ("snow_golem", em::bake_snow_golem_model()),
            ("dolphin", em::bake_dolphin_model()),
            ("fish", em::bake_cod_model()),
            ("hoglin", em::bake_hoglin_model()),
            ("wither", em::bake_wither_model()),
            ("goat", em::bake_goat_model()),
            ("polar_bear", em::bake_polar_bear_model()),
            ("witch", em::bake_witch_model()),
            ("arrow", em::bake_arrow_model()),
            ("allay", em::bake_allay_model()),
            (
                "boat",
                em::bake_boat(pomme_registry::builtin::EntityKind::OakBoat).0,
            ),
            ("parrot", em::bake_parrot_model()),
            ("bee", em::bake_bee_model()),
            ("turtle", em::bake_turtle_model()),
            ("armor_stand", em::bake_armor_stand_model(false)),
            (
                "armor_stand_armor",
                em::bake_armor_stand_armor_model(em::HumanoidArmorSlot::Chest),
            ),
            ("quadruped", em::bake_pig_model()),
            ("chicken", em::bake_chicken_model()),
            ("spider", em::bake_spider_model()),
            ("silverfish", em::bake_silverfish_model()),
            ("endermite", em::bake_endermite_model()),
            ("blaze", em::bake_blaze_model()),
            ("tadpole", em::bake_tadpole_model()),
            ("wolf", em::bake_wolf_model()),
            ("feline", em::bake_cat_model()),
            ("strider", em::bake_strider_model()),
            ("end_crystal", em::bake_end_crystal_model()),
            ("guardian", em::bake_guardian_model(false)),
            ("illager", em::bake_illager_model(true)),
            ("piglin", em::bake_piglin_model()),
            ("panda", em::bake_panda_model()),
            ("equine", em::bake_horse_model()),
            ("elytra", em::bake_elytra_model(false)),
            ("ender_dragon", em::bake_ender_dragon_model()),
            ("ravager", em::bake_ravager_model()),
            ("vex", em::bake_vex_model()),
        ];
        assert_eq!(models.len(), RIGS.len(), "a rig without a model here");
        for (name, model) in &models {
            // Lines for parts this model lacks are left out on purpose.
            let lines = entries(name)
                .unwrap()
                .into_iter()
                .filter(|(key, _)| {
                    let part = key.rsplit_once('.').map_or("", |(part, _)| part);
                    part == "var" || model.parts.iter().any(|p| p.name == part)
                })
                .count();
            let program = program(name, model).unwrap();
            assert_eq!(program.step_count(), lines, "{name}: a line didn't compile");
        }
    }

    #[test]
    fn every_rig_compiles() {
        let model = em::bake_spider_model();
        for (name, _) in RIGS {
            assert!(
                entries(name).is_some_and(|e| !e.is_empty()),
                "{name} has no lines"
            );
        }
        assert!(program("spider", &model).is_some());
    }
}
