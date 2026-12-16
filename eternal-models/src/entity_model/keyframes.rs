//! The keyframe animation engine (vanilla KeyframeAnimation) and its tables.

#[allow(unused_imports)]
use super::*;

/// Keyframe interpolation mode; vanilla stores it per keyframe and uses the
/// NEXT keyframe's mode for each span.
#[derive(Clone, Copy)]
pub(super) enum Kfi {
    Lin,
    Cat,
}

/// One keyframe: timestamp (seconds) + raw vanilla values (rotation channels
/// in degrees, position channels in y-down model units).
pub(super) struct Kf {
    pub(super) t: f32,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) z: f32,
    pub(super) i: Kfi,
}

/// Vanilla `AnimationChannel.Targets`.
#[derive(Clone, Copy)]
pub(super) enum KfTarget {
    Rot,
    Pos,
    /// Raw `scaleVec` values (already `v - 1`), added onto the unit scale.
    Scale,
}

pub(super) struct KfChannel {
    pub(super) part: &'static str,
    pub(super) target: KfTarget,
    pub(super) frames: &'static [Kf],
}

pub(super) struct KfAnim {
    pub(super) length: f32,
    pub(super) looping: bool,
    pub(super) channels: &'static [KfChannel],
}

/// The keyframe tables in `rigs/keyframes/*.json` (Mojang's own
/// `AnimationDefinition` data, one file per mob), parsed once on first use.
pub(super) const KEYFRAME_FILES: &[&str] = &[
    include_str!("../../rigs/keyframes/armadillo.json"),
    include_str!("../../rigs/keyframes/axolotl.json"),
    include_str!("../../rigs/keyframes/bat.json"),
    include_str!("../../rigs/keyframes/breeze.json"),
    include_str!("../../rigs/keyframes/camel.json"),
    include_str!("../../rigs/keyframes/copper_golem.json"),
    include_str!("../../rigs/keyframes/creaking.json"),
    include_str!("../../rigs/keyframes/fox.json"),
    include_str!("../../rigs/keyframes/frog.json"),
    include_str!("../../rigs/keyframes/nautilus.json"),
    include_str!("../../rigs/keyframes/rabbit.json"),
    include_str!("../../rigs/keyframes/sniffer.json"),
    include_str!("../../rigs/keyframes/warden.json"),
];

#[derive(serde::Deserialize)]
pub(super) struct KfAnimFile {
    pub(super) length: f32,
    pub(super) looping: bool,
    pub(super) channels: Vec<KfChannelFile>,
}

#[derive(serde::Deserialize)]
pub(super) struct KfChannelFile {
    pub(super) part: String,
    pub(super) target: String,
    pub(super) keyframes: Vec<(f32, f32, f32, f32, String)>,
}

pub(super) fn parse_kf_file(src: &str) -> Vec<(String, KfAnim)> {
    let file: std::collections::BTreeMap<String, KfAnimFile> =
        serde_json::from_str(src).expect("rigs/keyframes json");
    file.into_iter()
        .map(|(name, a)| {
            let channels: Vec<KfChannel> = a
                .channels
                .into_iter()
                .map(|c| KfChannel {
                    part: Box::leak(c.part.into_boxed_str()),
                    target: match c.target.as_str() {
                        "rotation" => KfTarget::Rot,
                        "position" => KfTarget::Pos,
                        "scale" => KfTarget::Scale,
                        t => panic!("keyframe target {t}"),
                    },
                    frames: Box::leak(
                        c.keyframes
                            .into_iter()
                            .map(|(t, x, y, z, i)| Kf {
                                t,
                                x,
                                y,
                                z,
                                i: match i.as_str() {
                                    "linear" => Kfi::Lin,
                                    "catmullrom" => Kfi::Cat,
                                    i => panic!("keyframe interpolation {i}"),
                                },
                            })
                            .collect::<Vec<_>>()
                            .into_boxed_slice(),
                    ),
                })
                .collect();
            (
                name,
                KfAnim {
                    length: a.length,
                    looping: a.looping,
                    channels: Box::leak(channels.into_boxed_slice()),
                },
            )
        })
        .collect()
}

/// A keyframe animation by name (`armadillo_roll_up`); the tables live for
/// the whole run, like the statics they replaced.
pub(super) fn kf_table(name: &str) -> &'static KfAnim {
    static TABLES: std::sync::OnceLock<std::collections::HashMap<String, &'static KfAnim>> =
        std::sync::OnceLock::new();
    TABLES
        .get_or_init(|| {
            KEYFRAME_FILES
                .iter()
                .flat_map(|f| parse_kf_file(f))
                .map(|(n, a)| (n, &*Box::leak(Box::new(a))))
                .collect()
        })
        .get(name)
        .copied()
        .unwrap_or_else(|| panic!("no keyframe animation {name}"))
}

#[cfg(test)]
pub(super) const fn kf(t: f32, x: f32, y: f32, z: f32, i: Kfi) -> Kf {
    Kf { t, x, y, z, i }
}

/// Vanilla `Mth.catmullrom`.
pub(super) fn catmullrom(a: f32, p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3) -> Vec3 {
    0.5 * (2.0 * p1
        + (p2 - p0) * a
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * a * a
        + (3.0 * p1 - p0 - 3.0 * p2 + p3) * a * a * a)
}

/// Vanilla `KeyframeAnimation.apply` sampling: previous keyframe by binary
/// search, alpha clamped, interpolation taken from the next keyframe.
pub(super) fn kf_sample(frames: &[Kf], t: f32) -> Vec3 {
    let v = |k: &Kf| Vec3::new(k.x, k.y, k.z);
    let prev = frames.partition_point(|k| k.t < t).saturating_sub(1);
    let next = (prev + 1).min(frames.len() - 1);
    if next == prev {
        return v(&frames[prev]);
    }
    let alpha = ((t - frames[prev].t) / (frames[next].t - frames[prev].t)).clamp(0.0, 1.0);
    match frames[next].i {
        Kfi::Lin => v(&frames[prev]).lerp(v(&frames[next]), alpha),
        Kfi::Cat => catmullrom(
            alpha,
            v(&frames[prev.saturating_sub(1)]),
            v(&frames[prev]),
            v(&frames[next]),
            v(&frames[(next + 1).min(frames.len() - 1)]),
        ),
    }
}

/// Per-part keyframe offsets accumulated across animations, in vanilla space.
pub(super) struct KfDeltas {
    pub(super) rot: Vec<Vec3>,
    pub(super) pos: Vec<Vec3>,
    pub(super) scale: Vec<Vec3>,
    pub(super) touched_rot: Vec<bool>,
}

impl KfDeltas {
    pub(super) fn new(model: &BakedEntityModel) -> Self {
        let n = model.parts.len();
        Self {
            rot: vec![Vec3::ZERO; n],
            pos: vec![Vec3::ZERO; n],
            scale: vec![Vec3::ZERO; n],
            touched_rot: vec![false; n],
        }
    }

    /// A vanilla absolute `xRot`/`yRot` assignment (head look): replaces the
    /// part's rest rotation, with keyframes still adding on top.
    pub(super) fn set_rot(&mut self, model: &BakedEntityModel, idx: usize, rot: Vec3) {
        self.rot[idx] += rot - model.parts[idx].default_rotation;
        self.touched_rot[idx] = true;
    }

    /// Emit the accumulated offsets on top of each part's rest pose.
    pub(super) fn emit(&self, model: &BakedEntityModel) -> PartAnim {
        let mut anim = PartAnim::default();
        for (i, part) in model.parts.iter().enumerate() {
            if self.touched_rot[i] {
                let e = part.default_rotation + self.rot[i];
                anim.rotation.push((i, vanilla_rot(e.x, e.y, e.z)));
            }
            if self.pos[i] != Vec3::ZERO {
                anim.translation.push((i, self.pos[i]));
            }
            if self.scale[i] != Vec3::ZERO {
                anim.scale.push((i, Vec3::ONE + self.scale[i]));
            }
        }
        anim
    }
}

/// A vanilla `ModelPart` pose set, mutated in `setupAnim` order (absolute
/// assignments and `+=` alike, after `resetPose`), then emitted against the
/// rest pose. Hidden parts emit a zero scale, which also hides their
/// children like vanilla's `visible = false`.
pub(super) struct ModelPose {
    pub(super) pos: Vec<Vec3>,
    pub(super) rot: Vec<Vec3>,
    pub(super) scale: Vec<Vec3>,
    pub(super) visible: Vec<bool>,
}

impl ModelPose {
    /// Vanilla `resetPose`.
    pub(super) fn new(model: &BakedEntityModel) -> Self {
        let n = model.parts.len();
        Self {
            pos: model.parts.iter().map(|p| p.offset).collect(),
            rot: model.parts.iter().map(|p| p.default_rotation).collect(),
            scale: vec![Vec3::ONE; n],
            visible: vec![true; n],
        }
    }

    /// Adds keyframe offsets (`offsetRotation`/`offsetPos`/`offsetScale`).
    pub(super) fn add_kf(&mut self, d: &KfDeltas) {
        for i in 0..self.pos.len() {
            self.rot[i] += d.rot[i];
            self.pos[i] += d.pos[i];
            self.scale[i] += d.scale[i];
        }
    }

    /// The `QuadrupedModel.setupAnim` leg pattern over (right hind, left
    /// hind, right front, left front): diagonal pairs in phase.
    pub(super) fn swing_legs(&mut self, [rh, lh, rf, lf]: [usize; 4], swing: impl Fn(f32) -> f32) {
        use std::f32::consts::PI;
        self.rot[rh].x = swing(0.0);
        self.rot[lh].x = swing(PI);
        self.rot[rf].x = swing(PI);
        self.rot[lf].x = swing(0.0);
    }

    pub(super) fn emit(&self, model: &BakedEntityModel) -> PartAnim {
        let mut anim = PartAnim::default();
        for (i, part) in model.parts.iter().enumerate() {
            if self.rot[i] != part.default_rotation {
                anim.rotation.push((i, self.rot[i]));
            }
            let t = self.pos[i] - part.offset;
            if t != Vec3::ZERO {
                anim.translation.push((i, t));
            }
            if !self.visible[i] {
                anim.scale.push((i, Vec3::ZERO));
            } else if self.scale[i] != Vec3::ONE {
                anim.scale.push((i, self.scale[i]));
            }
        }
        anim
    }
}

/// Vanilla `KeyframeAnimation.apply(millisSinceStart, targetScale)`, adding
/// into the deltas (vanilla `offsetRotation`/`offsetPos`/`offsetScale`; the
/// position Y-negation of `KeyframeAnimations.posVec` is applied here).
/// Every sampled value is multiplied by `target_scale`.
pub(super) fn apply_kf_scaled(
    anim: &KfAnim,
    model: &BakedEntityModel,
    elapsed_secs: f32,
    target_scale: f32,
    d: &mut KfDeltas,
) {
    use std::f32::consts::PI;
    let t = if anim.looping {
        elapsed_secs % anim.length
    } else {
        elapsed_secs
    };
    for ch in anim.channels {
        let Some(idx) = find_part(&model.parts, ch.part) else {
            continue;
        };
        let v = kf_sample(ch.frames, t) * target_scale;
        match ch.target {
            KfTarget::Rot => {
                d.rot[idx] += v * (PI / 180.0);
                d.touched_rot[idx] = true;
            }
            KfTarget::Pos => d.pos[idx] += Vec3::new(v.x, -v.y, v.z),
            KfTarget::Scale => d.scale[idx] += v,
        }
    }
}

/// Vanilla `KeyframeAnimation.apply(AnimationState, ageInTicks)`; a stopped
/// state (`None`) applies nothing.
pub(super) fn apply_kf_anim(
    anim: &KfAnim,
    model: &BakedEntityModel,
    elapsed_secs: Option<f32>,
    d: &mut KfDeltas,
) {
    if let Some(elapsed) = elapsed_secs {
        apply_kf_scaled(anim, model, elapsed, 1.0, d);
    }
}

/// Vanilla `KeyframeAnimation.applyWalk`: the walk position drives the clock
/// (truncated to whole milliseconds) and the walk speed fades it in.
pub(super) fn apply_kf_walk(
    anim: &KfAnim,
    model: &BakedEntityModel,
    walk_pos: f32,
    walk_speed: f32,
    speed_factor: f32,
    scale_factor: f32,
    d: &mut KfDeltas,
) {
    let millis = (walk_pos * 50.0 * speed_factor) as i64;
    let scale = (walk_speed * scale_factor).min(1.0);
    apply_kf_scaled(anim, model, millis as f32 / 1000.0, scale, d);
}

/// Checks keyframe tables against their vanilla definitions: (table, length,
/// looping, channels, keyframes), with every channel's times in order.
#[cfg(test)]
pub(super) fn assert_kf_tables(cases: &[(&KfAnim, f32, bool, usize, usize)]) {
    for &(anim, length, looping, channels, frames) in cases {
        assert_eq!(anim.length, length);
        assert_eq!(anim.looping, looping);
        assert_eq!(anim.channels.len(), channels);
        let total: usize = anim.channels.iter().map(|c| c.frames.len()).sum();
        assert_eq!(total, frames);
        for c in anim.channels {
            assert!(c.frames.windows(2).all(|w| w[0].t <= w[1].t));
        }
    }
}

/// `RabbitAnimation.HOP` (0.75s, looping) — transcribed from the decompiled
/// definition; all-zero channels omitted. `kf_table("baby_rabbit_hop")` is the
/// `BabyRabbitAnimation` counterpart.
#[cfg(test)]
pub(super) static RABBIT_HOP: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 0.75,
        looping: true,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.2083, 4.0, 0.0, 0.0, Cat),
                    kf(0.2917, 32.5, 0.0, 0.0, Lin),
                    kf(0.4167, 33.0, 0.0, 0.0, Cat),
                    kf(0.5833, 18.0, 0.0, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.2083, -4.0, 0.0, 0.0, Lin),
                    kf(0.2917, -32.17, 0.0, 0.0, Lin),
                    kf(0.375, -34.58, 0.0, 0.0, Lin),
                    kf(0.5833, -20.0, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "backlegs",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 125.0, 0.0, 0.0, Lin),
                    kf(0.2917, 125.0, 0.0, 0.0, Lin),
                    kf(0.375, 120.0, 0.0, 0.0, Lin),
                    kf(0.4583, 95.0, 0.0, 0.0, Lin),
                    kf(0.5417, 42.0, 0.0, 0.0, Lin),
                    kf(0.6667, 0.0, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "frontlegs",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -0.17, 0.0, 0.0, Lin),
                    kf(0.125, -0.17, 0.0, 0.0, Lin),
                    kf(0.2083, 25.25, 0.0, 0.0, Lin),
                    kf(0.2917, -65.0, 0.0, 0.0, Cat),
                    kf(0.4583, -67.5, 0.0, 0.0, Cat),
                    kf(0.625, -1.25, 0.0, 0.0, Lin),
                    kf(0.749, -1.25, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "frontlegs",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.3333, 0.0, 0.5, 0.6, Lin),
                    kf(0.4167, 0.0, 0.9, 0.4, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(0.125, 0.0, 0.0, 0.0, Cat),
                    kf(0.2083, 0.0, 0.0, 0.0, Cat),
                    kf(0.3333, 0.0, 0.0, -17.5, Cat),
                    kf(0.5, 0.0, 0.0, -17.5, Cat),
                    kf(0.5833, 0.0, 0.0, -2.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(0.125, 0.0, 0.0, 0.0, Cat),
                    kf(0.2083, 0.0, 0.0, 0.0, Cat),
                    kf(0.3333, 0.0, 0.0, 20.0, Cat),
                    kf(0.5, 0.0, 0.0, 20.0, Cat),
                    kf(0.5833, 0.0, 0.0, 2.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(0.125, 2.5, 0.0, 0.0, Cat),
                    kf(0.375, -48.5, 0.0, 0.0, Cat),
                    kf(0.5417, -41.24, 0.0, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -0.025, 0.0, 0.0, Cat),
                    kf(0.2083, -0.025, -0.2, 0.0, Cat),
                    kf(0.375, -0.02, -0.3, 0.0, Cat),
                    kf(0.75, -0.025, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(0.125, 7.5, 0.0, 0.0, Cat),
                    kf(0.375, -31.5, 0.0, 0.0, Cat),
                    kf(0.5, -35.33, 0.0, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.025, 0.0, 0.0, Cat),
                    kf(0.2083, 0.025, -0.3, 0.0, Cat),
                    kf(0.375, 0.02, -0.23, 0.0, Cat),
                    kf(0.75, 0.025, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, -2.5, 0.0, Lin),
                    kf(0.1667, 0.0, -2.5, 0.0, Lin),
                    kf(0.2083, 47.5, 0.0, 0.0, Cat),
                    kf(0.4167, 47.5, 0.0, 0.0, Cat),
                    kf(0.4583, 0.0, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, -2.5, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.2083, 47.5, 0.0, 0.0, Lin),
                    kf(0.4167, 47.5, 0.0, 0.0, Cat),
                    kf(0.4583, 0.0, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, -25.0, 0.0, 0.0, Lin),
                    kf(0.3333, 15.0, 0.0, 0.0, Lin),
                    kf(0.375, 27.5, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
        ],
    }
};

#[cfg(test)]
pub(super) static BABY_RABBIT_HOP: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 0.75,
        looping: true,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.01, Lin),
                    kf(0.125, 0.0, 0.0, 0.01, Lin),
                    kf(0.2083, 3.75, 0.0, 0.0, Cat),
                    kf(0.2917, 32.5, 0.0, 0.0, Lin),
                    kf(0.4167, 33.0, 0.0, 0.0, Cat),
                    kf(0.5833, 18.0, 0.0, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.01, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.2083, -5.25, 0.0, 0.0, Cat),
                    kf(0.2917, -32.17, 0.0, 0.0, Cat),
                    kf(0.375, -34.58, 0.0, 0.0, Cat),
                    kf(0.5833, -20.0, 0.0, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "backlegs",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 125.0, 0.0, 0.0, Cat),
                    kf(0.375, 125.5, 0.0, 0.0, Cat),
                    kf(0.4583, 95.0, 0.0, 0.0, Lin),
                    kf(0.5417, 42.0, 0.0, 0.0, Lin),
                    kf(0.6667, 0.0, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "frontlegs",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -0.17, 0.0, 0.0, Lin),
                    kf(0.125, -0.17, 0.0, 0.0, Lin),
                    kf(0.2083, 14.61, 0.0, 0.0, Lin),
                    kf(0.3333, -74.37, 0.0, 0.0, Cat),
                    kf(0.5, -78.19, 0.0, 0.0, Cat),
                    kf(0.5417, -62.47, 0.0, 0.0, Cat),
                    kf(0.625, -1.25, 0.0, 0.0, Lin),
                    kf(0.749, -1.25, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "frontlegs",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.2083, 0.0, -0.16, 0.16, Lin),
                    kf(0.3333, 0.0, 0.1, -0.1, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.375, 0.0, 0.0, -8.45, Cat),
                    kf(0.4583, 0.0, 0.0, -8.48, Cat),
                    kf(0.5833, 0.0, 0.0, -2.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.2083, 0.0, 0.5, -0.5, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.375, 0.0, 0.0, 10.44, Cat),
                    kf(0.4583, 0.0, 0.0, 10.61, Cat),
                    kf(0.5833, 0.0, 0.0, 2.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.2083, 0.0, 0.5, -0.5, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.375, -48.5, 0.0, 0.0, Cat),
                    kf(0.5417, -41.24, 0.0, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -0.02, 0.0, 0.0, Lin),
                    kf(0.1667, -0.02, 0.0, 0.0, Lin),
                    kf(0.375, -0.025, -0.5, 0.0, Cat),
                    kf(0.5417, -0.02, -0.38, 0.0, Cat),
                    kf(0.75, -0.02, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.375, -44.95, 0.0, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.05, 0.0, 0.0, Lin),
                    kf(0.1667, 0.05, 0.0, 0.0, Lin),
                    kf(0.3333, 0.05, -0.475, 0.0, Lin),
                    kf(0.5417, 0.04, -0.385, 0.0, Cat),
                    kf(0.75, 0.05, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, -2.5, 0.0, Lin),
                    kf(0.0833, 0.0, -2.5, 0.0, Lin),
                    kf(0.25, -25.0, -22.5, -17.5, Cat),
                    kf(0.375, -25.0, -22.5, -17.5, Cat),
                    kf(0.5417, 0.0, -2.5, 0.0, Lin),
                    kf(0.75, 0.0, -2.5, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, -25.0, 25.0, 22.5, Cat),
                    kf(0.375, -25.0, 25.0, 22.5, Cat),
                    kf(0.5417, 0.0, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.0, 0.0, Lin),
                    kf(0.3333, 15.0, 0.0, 0.0, Cat),
                    kf(0.375, 47.5, 0.0, 0.0, Cat),
                    kf(0.5, 43.33, 0.0, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                ],
            },
        ],
    }
};
