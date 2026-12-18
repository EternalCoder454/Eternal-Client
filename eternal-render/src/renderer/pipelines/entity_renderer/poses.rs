//! Poses: animation, entity matrices, hands, heads and part frames.

#[allow(unused_imports)]
use super::*;

impl EntityRenderer {
    pub(super) fn compute_anim(
        &self,
        anim_type: AnimationType,
        model: &BakedEntityModel,
        info: &EntityRenderInfo,
        inputs: &features::PoseInputs,
    ) -> entity_model::PartAnim {
        let mut anim = self.compute_base_anim(anim_type, model, info, inputs);
        if info.entity_kind == EntityKind::Player {
            // `PlayerModel.setupAnim`: an overlay part is only visible when
            // its `PlayerModelPart` is shown.
            for overlay in &entity_model::PLAYER_OVERLAY_PARTS {
                if !overlay.part.shown_in(info.skin_parts)
                    && let Some(part) = model.parts.iter().position(|p| p.name == overlay.name)
                {
                    anim.scale.push((part, glam::Vec3::ZERO));
                }
            }
            // Eternal: the reading pose.
            self.pose_book_arm(model, info, &mut anim);
        }
        anim
    }

    pub(super) fn compute_base_anim(
        &self,
        anim_type: AnimationType,
        model: &BakedEntityModel,
        info: &EntityRenderInfo,
        inputs: &features::PoseInputs,
    ) -> entity_model::PartAnim {
        // Vanilla `wrapDegrees(headRot - bodyRot)`; matters once a model
        // clamps it (equine +-20).
        let local_head_y =
            eternal_core::util::wrap_degrees(info.head_y_rot_deg - info.body_y_rot_deg);
        // Eternal: poses written as data (`eternal_models::rig`), run on the
        // same expression engine as a resource pack's.
        use eternal_models::optifine_entity::anim::{Inputs, Param};
        // A copy, for the few poses that read an input their own way.
        let rig_with = |name: &'static str, edit: &dyn Fn(&mut Inputs)| {
            let mut own = inputs.get().clone();
            edit(&mut own);
            eternal_models::rig::pose(name, model, &own)
        };
        let rig = |name: &'static str| eternal_models::rig::pose(name, model, inputs.get());
        match anim_type {
            AnimationType::Quadruped => rig("quadruped"),
            AnimationType::Chicken => rig("chicken"),
            AnimationType::Humanoid => rig_with("humanoid", &|inputs| {
                // `HumanoidModel.setupAnim` pins a glider's head at -45.
                inputs.set(
                    Param::RigHeadPitch,
                    info.fall_flying.map_or(info.head_x_rot_deg, |_| -45.0),
                );
                inputs.set(
                    Param::RigLimbSpeed,
                    info.walk_anim_speed / info.fall_flying.map_or(1.0, |glide| glide.speed_value),
                );
            }),
            AnimationType::Enderman => rig("enderman"),
            AnimationType::Zombie => rig("zombie"),
            AnimationType::Skeleton => rig("skeleton"),
            AnimationType::Spider => rig("spider"),
            AnimationType::EndCrystal => rig("end_crystal"),
            AnimationType::Endermite => rig("endermite"),
            AnimationType::Tadpole => rig("tadpole"),
            AnimationType::Silverfish => rig("silverfish"),
            AnimationType::Villager => rig("villager"),
            AnimationType::Witch => rig("witch"),
            AnimationType::Wolf => rig("wolf"),
            AnimationType::Feline => rig("feline"),
            AnimationType::Rabbit => entity_model::compute_rabbit_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.hop_elapsed_secs(),
                info.is_baby,
            ),
            AnimationType::Equine => rig("equine"),
            AnimationType::Squid => rig("squid"),
            AnimationType::Bat => entity_model::compute_bat_anim(
                model,
                local_head_y,
                info.bat_elapsed_secs(),
                info.bat_resting,
            ),
            AnimationType::Armadillo => entity_model::compute_armadillo_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.is_baby,
                &info.armadillo(),
            ),
            AnimationType::Breeze => {
                entity_model::compute_breeze_anim(model, info.age_in_ticks / 20.0)
            }
            AnimationType::Camel => entity_model::compute_camel_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.is_baby,
                info.is_sitting,
                info.age_in_ticks / 20.0,
            ),
            AnimationType::Frog => entity_model::compute_frog_anim(
                model,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.is_in_water,
                info.age_in_ticks / 20.0,
            ),
            AnimationType::Nautilus => entity_model::compute_nautilus_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
            ),
            AnimationType::Ravager => rig("ravager"),
            AnimationType::Vex => rig("vex"),
            AnimationType::Hoglin => rig("hoglin"),
            AnimationType::Goat => rig("goat"),
            AnimationType::Wither => rig("wither"),
            AnimationType::Blaze => rig("blaze"),
            AnimationType::Ghast => rig("ghast"),
            AnimationType::Piglin => rig("piglin"),
            AnimationType::Phantom => rig("phantom"),
            AnimationType::Warden => entity_model::compute_warden_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                &info.warden(),
            ),
            AnimationType::Creaking => entity_model::compute_creaking_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &info.creaking(),
            ),
            AnimationType::Guardian => rig("guardian"),
            AnimationType::Illager => rig("illager"),
            AnimationType::Strider => rig("strider"),
            // Eternal: the `ender_dragon` rig over its flight history.
            AnimationType::EnderDragon => eternal_models::rig::pose(
                "ender_dragon",
                model,
                &eternal_models::rig::dragon_inputs(info.ender_dragon()),
            ),
            AnimationType::Axolotl => entity_model::compute_axolotl_anim(
                model,
                info.is_baby,
                info.head_x_rot_deg,
                local_head_y,
                info.age_in_ticks,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &info.axolotl(),
            ),
            AnimationType::PolarBear => rig("polar_bear"),
            AnimationType::Fox => entity_model::compute_fox_anim(
                model,
                info.is_baby,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                &info.fox(),
            ),
            AnimationType::Panda => rig("panda"),
            AnimationType::Bee => rig("bee"),
            AnimationType::Parrot => rig("parrot"),
            AnimationType::Dolphin => rig("dolphin"),
            AnimationType::Turtle => rig("turtle"),
            AnimationType::Sniffer => entity_model::compute_sniffer_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &info.sniffer(),
            ),
            AnimationType::Allay => rig("allay"),
            AnimationType::SnowGolem => rig("snow_golem"),
            AnimationType::CopperGolem => entity_model::compute_copper_golem_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &info.copper_golem(),
            ),
            AnimationType::Fish => rig("fish"),
            AnimationType::Golem => rig("iron_golem"),
            AnimationType::Boat => rig("boat"),
            AnimationType::Arrow => rig("arrow"),
            // The stand's own mesh has the base plate; its armour doesn't.
            AnimationType::ArmorStand => {
                if model.parts.iter().any(|p| p.name == "base_plate") {
                    rig("armor_stand")
                } else {
                    rig("armor_stand_armor")
                }
            }
            AnimationType::MagmaCube => rig("magma_cube"),
            AnimationType::Static => entity_model::PartAnim::default(),
        }
    }

    /// The translation is anchor-relative, subtracted in f64 (see
    /// `Camera::anchor`).
    pub(super) fn entity_matrix(info: &EntityRenderInfo, anchor: glam::DVec3) -> glam::Mat4 {
        let mut body_y_rot_deg = info.body_y_rot_deg;
        if info.is_converting {
            // Vanilla `setupRotations` isShaking: a per-tick body-yaw jitter.
            // The addend is a radians-magnitude value applied to degrees —
            // vanilla's own unit mixing, ported literally (~±1.26 degrees).
            // Applied here, after the head-vs-body split, so the head shakes
            // with the body like vanilla.
            body_y_rot_deg += (info.age_in_ticks.floor() * 3.25).cos() * std::f32::consts::PI * 0.4;
        }
        let translation = info
            .gui_pose
            .as_deref()
            .copied()
            .unwrap_or(glam::Mat4::IDENTITY)
            * glam::Mat4::from_translation((*info.position - anchor).as_vec3());
        // Vanilla `LivingEntityRenderer.submit`'s bed offset, then
        // `setupRotations`: death wins over the sleeping pose.
        // TODO: vanilla keys these on `Pose.SLEEPING`; pomme on SLEEPING_POS,
        // since the handler reduces the pose to crouching.
        let bed = info.sleeping_direction.filter(|_| info.is_sleeping);
        let mut base = translation;
        if let Some(direction) = bed {
            let head_offset = info.sleeping_eye_height - 0.1;
            let (step_x, step_z) = direction.step();
            base *= glam::Mat4::from_translation(glam::Vec3::new(
                -step_x * head_offset,
                0.0,
                -step_z * head_offset,
            ));
        }
        if !info.is_sleeping {
            base *= glam::Mat4::from_rotation_y((180.0 - body_y_rot_deg).to_radians());
        }
        if info.death_time > 0.0 {
            base *= glam::Mat4::from_rotation_z(
                death_fall_degrees(info.death_time, info.entity_kind).to_radians(),
            );
        } else if info.is_sleeping {
            let angle = bed.map_or(body_y_rot_deg, BedDirection::render_yaw_deg);
            base *= glam::Mat4::from_rotation_y(angle.to_radians())
                * glam::Mat4::from_rotation_z(flip_degrees(info.entity_kind).to_radians())
                * glam::Mat4::from_rotation_y(270.0_f32.to_radians());
        }
        // `AvatarRenderer.setupRotations`: a gliding player leans into the
        // glide and turns toward where it moves.
        if let Some(glide) = info
            .fall_flying
            .filter(|_| info.entity_kind == EntityKind::Player)
        {
            base *= glam::Mat4::from_rotation_x(
                (glide.scale() * (-90.0 - info.head_x_rot_deg)).to_radians(),
            );
            if let Some(y_rot) = glide.y_rot {
                base *= glam::Mat4::from_rotation_y(y_rot);
            }
        }
        // body_transform sits before the parts (whose root transforms carry
        // the convention's X flip), matching vanilla's setupRotations order.
        let base = info.body_transform().map_or(base, |m| base * m);
        // AvatarRenderer applies its fixed player scale after setupRotations
        // and before the model's -1.501 Y translation. Pomme's part transforms
        // own that rebase, so the scale belongs immediately before the parts
        // here.
        if info.entity_kind == EntityKind::Player {
            base * glam::Mat4::from_scale(glam::Vec3::splat(PLAYER_MODEL_SCALE))
        } else {
            base
        }
    }

    /// Vanilla `ItemInHandLayer.submitArmWithItem` up to the item's display
    /// transform: the right then left hand, relative to `anchor`, for the
    /// kinds whose renderer has the layer (`in_hand_layer`).
    pub fn hand_poses(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
    ) -> Option<[glam::Mat4; 2]> {
        if !in_hand_layer(info) {
            return None;
        }
        let arms = self.part_frames(info, anchor, ARM_PARTS)?;
        Some(arms_to_items(info, arms))
    }

    /// Eternal: [`Self::hand_poses`], taken from what [`Self::pre_pose`]
    /// worked out on the posing threads when it had `info` and `anchor`.
    /// The holders of a busy lobby each spent a lock, a hash lookup and a
    /// pose search on the main thread every frame.
    pub fn posed_hands(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
    ) -> Option<[glam::Mat4; 2]> {
        let serial = self.frame_serial.load(std::sync::atomic::Ordering::Relaxed);
        let key = std::ptr::from_ref(info) as usize;
        match self.hand_frames.get(key, serial, anchor) {
            Some(hands) => hands,
            None => self.hand_poses(info, anchor),
        }
    }

    /// Eternal: vanilla `CustomHeadLayer.submit` up to the item: where a
    /// worn skull's item mesh (`skull`) or another head item's display
    /// transform starts, relative to `anchor`, for the kinds whose renderer
    /// has the layer.
    // TODO: the piglins' `horizontalScale` (1.002) and a skull's animation.
    pub fn head_item_pose(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
        skull: bool,
    ) -> Option<glam::Mat4> {
        use glam::{Mat4, Vec3};
        // `CustomHeadLayer.Transforms`: `yOffset` and `skullYOffset`.
        let (y_offset, skull_y_offset) = match info.entity_kind {
            EntityKind::Villager | EntityKind::WanderingTrader => (-0.1171875, -0.07421875),
            EntityKind::ArmorStand
            | EntityKind::Player
            | EntityKind::Zombie
            | EntityKind::Husk
            | EntityKind::Drowned
            | EntityKind::ZombieVillager
            | EntityKind::Skeleton
            | EntityKind::Stray
            | EntityKind::Bogged
            | EntityKind::WitherSkeleton
            | EntityKind::Piglin
            | EntityKind::PiglinBrute
            | EntityKind::ZombifiedPiglin
            | EntityKind::Giant
            | EntityKind::Pillager
            | EntityKind::Vindicator
            | EntityKind::Evoker
            | EntityKind::Illusioner => (0.0, 0.0),
            _ => return None,
        };
        let [head] = self.part_frames(info, anchor, ["head"])?;
        Some(if skull {
            // `scale(1.1875, -1.1875, -1.1875)`, `translate(-0.5, 0, -0.5)`,
            // onto the item mesh, which is centred on the block's middle.
            head * Mat4::from_translation(Vec3::new(0.0, skull_y_offset, 0.0))
                * Mat4::from_scale(Vec3::new(1.1875, -1.1875, -1.1875))
                * Mat4::from_translation(Vec3::new(0.0, 0.5, 0.0))
        } else {
            // `CustomHeadLayer.translateToHead`.
            head * Mat4::from_translation(Vec3::new(0.0, -0.25 + y_offset, 0.0))
                * Mat4::from_rotation_y(std::f32::consts::PI)
                * Mat4::from_scale(Vec3::new(0.625, -0.625, -0.625))
        })
    }

    /// Eternal: forgets the last frame's [`Self::anim_memo`].
    pub fn begin_frame(&self) {
        self.frame_serial
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.anim_memo
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Eternal: poses this frame's camera crowd across [`pose_pool`]'s
    /// threads, before the held items, worn heads and block layers ask for
    /// their holders' part frames: a lobby of armour stands and players
    /// holding items spent a quarter of its frame posing them one by one.
    /// Every mob the camera draws is posed, with its part transforms, and
    /// every one whose layers draw ([`camera_may_draw`], the test
    /// `with_mob_layers` culls them by). The holders' hands, relative to
    /// `anchor`, are worked out with their poses ([`Self::posed_hands`]).
    /// Call after [`Self::begin_frame`] with the camera draw's frustum, eye
    /// and cull distance.
    pub fn pre_pose(
        &mut self,
        entities: &[EntityRenderInfo],
        frustum: &[[f32; 4]; 6],
        eye: glam::DVec3,
        cull_dist: f32,
        anchor: glam::DVec3,
    ) {
        // Keyed by address: last frame's may name this frame's entities.
        let mut hands = std::mem::take(&mut self.hand_frames);
        hands.reset(
            self.frame_serial.load(std::sync::atomic::Ordering::Relaxed),
            anchor,
        );
        if entities.is_empty() {
            self.hand_frames = hands;
            return;
        }
        // The draw's own sync comes after these poses, which must be of the
        // models it shows.
        self.sync_custom_models();
        let mut pool = std::mem::take(&mut self.transform_pool);
        self.pose_crowd_with(
            entities,
            |info, entry| {
                if info.pack_shadow == PackShadow::FirstPersonPlayer
                    || !draw::camera_may_draw(info, frustum, eye, cull_dist)
                {
                    return None;
                }
                let drawn =
                    draw::drawn_in(info, entry, DrawTarget::Camera, frustum, eye, cull_dist);
                let layered = info.held_items.iter().any(Option::is_some)
                    || info.head_item.is_some()
                    || info.layer_block.is_some();
                (drawn || layered).then_some(drawn)
            },
            &mut pool,
            Some(&mut hands),
        );
        self.transform_pool = pool;
        self.hand_frames = hands;
        self.pre_posed = true;
    }

    /// Eternal: works out, across [`pose_pool`]'s threads, the poses of the
    /// mobs `wanted` picks that aren't in the memo yet, once they cost
    /// enough to pay for the threads. `wanted` says whether the mob's part
    /// transforms are worked out too, in a list from `pool`, for the
    /// camera's draw to take ([`Self::take_memo_pose`]).
    pub(super) fn pose_crowd(
        &self,
        entities: &[EntityRenderInfo],
        wanted: impl Fn(&EntityRenderInfo, &MobEntry) -> Option<bool>,
        pool: &mut Vec<Vec<glam::Mat4>>,
    ) {
        self.pose_crowd_with(entities, wanted, pool, None);
    }

    /// [`Self::pose_crowd`], working out with each pose the hands of every
    /// holder `wanted` picks whose renderer has an item layer, into `hands`
    /// ([`HandFrames::reset`] for the frame and anchor first). `hands` is
    /// left empty when the crowd is posed on the main thread: the hands are
    /// then worked out as `with_mob_layers` asks.
    fn pose_crowd_with(
        &self,
        entities: &[EntityRenderInfo],
        wanted: impl Fn(&EntityRenderInfo, &MobEntry) -> Option<bool>,
        pool: &mut Vec<Vec<glam::Mat4>>,
        mut hands: Option<&mut HandFrames>,
    ) {
        use rayon::prelude::*;
        let mut todo: Vec<PoseJob<'_>> = Vec::new();
        let mut cost = 0;
        {
            let memo = self.anim_memo.lock().unwrap_or_else(|e| e.into_inner());
            // Locked once for the crowd, not once a holder.
            let mut indices = hands.is_some().then(|| {
                self.part_indices
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            });
            for info in entities {
                let Some(entry) = self.mobs.get(&info.entity_kind) else {
                    continue;
                };
                let Some(with_transforms) = wanted(info, entry) else {
                    continue;
                };
                let key = std::ptr::from_ref(info) as usize;
                if memo.binary_search_by_key(&key, |(k, _)| *k).is_ok() {
                    continue;
                }
                let variant = entry.base_variant(info.is_baby, self.effective_variant_index(info));
                cost += if variant.cem_anim.is_some() {
                    PACK_POSE_COST
                } else {
                    1
                };
                let arms = indices
                    .as_deref_mut()
                    .filter(|_| info.held_items.iter().any(Option::is_some) && in_hand_layer(info))
                    .map(|cache| part_indices_in(cache, &variant.mesh.model, ARM_PARTS));
                todo.push(PoseJob {
                    key,
                    anim_type: entry.anim,
                    variant,
                    info,
                    transforms: with_transforms.then(Vec::new),
                    arms,
                });
            }
        }
        if cost < PARALLEL_POSES {
            return;
        }
        for transforms in todo.iter_mut().filter_map(|job| job.transforms.as_mut()) {
            if let Some(pooled) = pool.pop() {
                *transforms = pooled;
            }
        }
        let anchor = hands.as_deref().map(|hands| hands.anchor);
        let posed: Vec<(usize, Option<Posed>, Option<Option<[glam::Mat4; 2]>>)> = pose_pool()
            .install(|| {
                todo.into_par_iter()
                    .map(|job| {
                        let anim = self.compute_variant_anim(job.anim_type, job.variant, job.info);
                        let model = &job.variant.mesh.model;
                        let transforms = job.transforms.map(|mut transforms| {
                            model.compute_part_transforms_into(&anim, &mut transforms);
                            (std::ptr::from_ref(job.variant) as usize, transforms)
                        });
                        // What `hand_poses` gives for this pose: the same
                        // steps on the same pose and part transforms.
                        let held = job.arms.zip(anchor).map(|(arms, anchor)| {
                            frames_from_pose(
                                job.info,
                                Self::entity_matrix(job.info, anchor),
                                job.anim_type,
                                model,
                                arms,
                                &anim,
                                transforms.as_ref().map(|(_, t)| t.as_slice()),
                            )
                            .map(|arms| arms_to_items(job.info, arms))
                        });
                        (job.key, Some(Posed { anim, transforms }), held)
                    })
                    .collect()
            });
        let mut memo = self.anim_memo.lock().unwrap_or_else(|e| e.into_inner());
        memo.reserve(posed.len());
        for (key, pose, held) in posed {
            if let (Some(hands), Some(held)) = (hands.as_deref_mut(), held) {
                hands.frames.push((key, held));
            }
            memo.push((key, pose));
        }
        memo.sort_unstable_by_key(|(k, _)| *k);
        memo.dedup_by_key(|(k, _)| *k);
        if let Some(hands) = hands {
            hands.frames.sort_unstable_by_key(|(k, _)| *k);
        }
    }

    /// [`Self::compute_variant_anim`] for `info`, evaluated once per frame
    /// between [`Self::part_frames`] and the body's draw, and lent to `f`.
    pub(super) fn with_memo_anim<R>(
        &self,
        anim_type: AnimationType,
        variant: &MobVariant,
        info: &EntityRenderInfo,
        f: impl FnOnce(&entity_model::PartAnim) -> R,
    ) -> R {
        self.with_memo_pose(anim_type, variant, info, |anim, _| f(anim))
    }

    /// Eternal: [`Self::with_memo_anim`], with the pose's part transforms
    /// when [`Self::pose_crowd`] worked them out for `variant`'s model.
    pub(super) fn with_memo_pose<R>(
        &self,
        anim_type: AnimationType,
        variant: &MobVariant,
        info: &EntityRenderInfo,
        f: impl FnOnce(&entity_model::PartAnim, Option<&[glam::Mat4]>) -> R,
    ) -> R {
        let key = std::ptr::from_ref(info) as usize;
        let variant_key = std::ptr::from_ref(variant) as usize;
        // Eternal: kept sorted by key, searched in halves: a scan from the
        // front made a frame's lookups quadratic in its mobs.
        let mut memo = self.anim_memo.lock().unwrap_or_else(|e| e.into_inner());
        match memo.binary_search_by_key(&key, |(k, _)| *k) {
            Ok(at) => match &memo[at].1 {
                Some(posed) => {
                    let transforms = posed
                        .transforms
                        .as_ref()
                        .filter(|(posed_for, _)| *posed_for == variant_key)
                        .map(|(_, transforms)| transforms.as_slice());
                    f(&posed.anim, transforms)
                }
                None => f(&self.compute_variant_anim(anim_type, variant, info), None),
            },
            Err(at) => {
                let anim = self.compute_variant_anim(anim_type, variant, info);
                let out = f(&anim, None);
                let posed = Posed {
                    anim,
                    transforms: None,
                };
                memo.insert(at, (key, Some(posed)));
                out
            }
        }
    }

    /// The body's draw, the pose's last user in a frame: takes it from the
    /// memo (Eternal: lookups copied it, three lists a mob a frame), with
    /// its part transforms if [`Self::pose_crowd`] worked them out for
    /// `variant`'s model.
    pub(super) fn take_memo_pose(
        &self,
        anim_type: AnimationType,
        variant: &MobVariant,
        info: &EntityRenderInfo,
    ) -> (entity_model::PartAnim, Option<Vec<glam::Mat4>>) {
        let key = std::ptr::from_ref(info) as usize;
        let mut memo = self.anim_memo.lock().unwrap_or_else(|e| e.into_inner());
        let taken = match memo.binary_search_by_key(&key, |(k, _)| *k) {
            Ok(at) => memo[at].1.take(),
            Err(_) => None,
        };
        drop(memo);
        match taken {
            Some(Posed { anim, transforms }) => {
                // A player's skin that arrived since changes its model.
                let variant = std::ptr::from_ref(variant) as usize;
                let transforms = transforms
                    .filter(|(posed_for, _)| *posed_for == variant)
                    .map(|(_, transforms)| transforms);
                (anim, transforms)
            }
            None => (self.compute_variant_anim(anim_type, variant, info), None),
        }
    }

    /// `ModelPart.translateAndRotate` for each of `names`, posed as `info`
    /// draws: where a layer attached to that part starts, relative to
    /// `anchor`, in vanilla's frame.
    pub(super) fn part_frames<const N: usize>(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
        names: [&'static str; N],
    ) -> Option<[glam::Mat4; N]> {
        let entry = self.mobs.get(&info.entity_kind)?;
        let variant = entry.base_variant(info.is_baby, self.effective_variant_index(info));
        let entity = Self::entity_matrix(info, anchor);
        let model = &variant.mesh.model;
        let parts = part_indices_in(
            &mut self
                .part_indices
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            model,
            names,
        );
        self.with_memo_pose(entry.anim, variant, info, |memo, posed| {
            frames_from_pose(info, entity, entry.anim, model, parts, memo, posed)
        })
    }

    /// Vanilla's block layers (`CarriedBlockLayer`, `MushroomCowMushroomLayer`,
    /// `SnowGolemHeadLayer`): where each of `info`'s layer blocks sits, at the
    /// block's corner relative to `anchor`, and the overlay it takes.
    // TODO: an invisible glowing mooshroom's or snow golem's block as an
    // outline only (`submitOnlyOutline`); the item pipeline outlines only
    // what it draws.
    pub fn block_layer_poses(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
    ) -> (Vec<glam::Mat4>, [f32; 4]) {
        use glam::{Mat4, Vec3};
        let rot_y = |degrees: f32| Mat4::from_rotation_y(degrees.to_radians());
        // `LivingEntityRenderer.submit`'s model frame, which layers start in.
        let root = || {
            Self::entity_matrix(info, anchor)
                * Mat4::from_scale(Vec3::new(-1.0, -1.0, 1.0))
                * Mat4::from_translation(Vec3::new(0.0, -1.501, 0.0))
        };
        // The mushroom and pumpkin layers' last steps onto the block's corner.
        let to_corner =
            |scale: Vec3| Mat4::from_scale(scale) * Mat4::from_translation(Vec3::splat(-0.5));
        let mushroom = to_corner(Vec3::new(-1.0, -1.0, 1.0));
        let shown = info.visibility == Visibility::Visible;
        let poses = match info.entity_kind {
            EntityKind::Enderman => vec![
                root()
                    * Mat4::from_translation(Vec3::new(0.0, 0.6875, -0.75))
                    * Mat4::from_rotation_x(20.0f32.to_radians())
                    * rot_y(45.0)
                    * Mat4::from_translation(Vec3::new(0.25, 0.1875, 0.25))
                    * Mat4::from_scale(Vec3::new(-0.5, -0.5, 0.5))
                    * rot_y(90.0),
            ],
            EntityKind::Mooshroom if !info.is_baby && shown => {
                let body = root() * Mat4::from_translation(Vec3::new(0.2, -0.35, 0.5));
                let head = self.part_frames(info, anchor, ["head"]);
                [
                    Some(body * rot_y(-48.0) * mushroom),
                    Some(
                        body * rot_y(42.0)
                            * Mat4::from_translation(Vec3::new(0.1, 0.0, -0.6))
                            * rot_y(-48.0)
                            * mushroom,
                    ),
                    head.map(|[head]| {
                        head * Mat4::from_translation(Vec3::new(0.0, -0.7, -0.2))
                            * rot_y(-78.0)
                            * mushroom
                    }),
                ]
                .into_iter()
                .flatten()
                .collect()
            }
            // `IronGolemFlowerLayer`: half size, turned to lie along the
            // flower-holding (right) arm.
            EntityKind::IronGolem if shown => self
                .part_frames(info, anchor, ["right_arm"])
                .map(|[arm]| {
                    arm * Mat4::from_translation(Vec3::new(-1.1875, 1.0625, -0.9375))
                        * Mat4::from_translation(Vec3::splat(0.5))
                        * Mat4::from_rotation_x((-90.0f32).to_radians())
                        * to_corner(Vec3::splat(0.5))
                })
                .into_iter()
                .collect(),
            EntityKind::SnowGolem if shown => self
                .part_frames(info, anchor, ["head"])
                .map(|[head]| {
                    head * Mat4::from_translation(Vec3::new(0.0, -0.34375, 0.0))
                        * rot_y(180.0)
                        * to_corner(Vec3::new(0.625, -0.625, -0.625))
                })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        };
        // `getOverlayCoords(state, 0)`; the carried block takes none.
        let overlay = if info.entity_kind == EntityKind::Enderman {
            NO_OVERLAY
        } else {
            overlay_color(info, 0.0)
        };
        (poses, overlay)
    }
}

/// Eternal: a mob's pose for the frame, kept in [`EntityRenderer::anim_memo`]
/// between its layers and its body's draw.
pub(super) struct Posed {
    pub(super) anim: entity_model::PartAnim,
    /// The base model's part transforms, worked out with the pose on
    /// [`pose_pool`]'s threads, and the address of the variant whose model
    /// they are of.
    pub(super) transforms: Option<(usize, Vec<glam::Mat4>)>,
}

/// Eternal: one mob [`EntityRenderer::pose_crowd`] hands to a thread.
struct PoseJob<'a> {
    key: usize,
    anim_type: AnimationType,
    variant: &'a MobVariant,
    info: &'a EntityRenderInfo,
    /// The list to fill with its part transforms, for the camera's draw.
    transforms: Option<Vec<glam::Mat4>>,
    /// Eternal: its arms' part indices ([`ARM_PARTS`]), for a holder whose
    /// hands are worked out with its pose.
    arms: Option<[Option<usize>; 2]>,
}

/// Eternal: the least work, in vanilla rig poses, worth handing to
/// [`pose_pool`]; below it the threads' start costs more than they save.
/// 16 pack-animated mobs, as before vanilla poses were handed over too.
/// Also the fewest wearers whose equipment is posed there
/// ([`EntityRenderer::collect_armor_draws`]).
// TODO: re-measure with a crowd of vanilla mobs only.
pub(super) const PARALLEL_POSES: usize = 32;

/// Eternal: [`held_item::arm_to_item`] for the right then left arm, without
/// and with the baby offset, worked out once: each holder's frame took four
/// sines and cosines of constant angles.
fn arm_to_item(baby: bool) -> [glam::Mat4; 2] {
    static TABLE: std::sync::LazyLock<[[glam::Mat4; 2]; 2]> = std::sync::LazyLock::new(|| {
        [false, true].map(|baby| {
            [
                held_item::arm_to_item(true, baby),
                held_item::arm_to_item(false, baby),
            ]
        })
    });
    TABLE[usize::from(baby)]
}

/// The arms an `ItemInHandLayer` holds its items in, right then left.
const ARM_PARTS: [&str; 2] = ["right_arm", "left_arm"];

/// Whether `info`'s renderer has an `ItemInHandLayer` (vanilla
/// `HumanoidMobRenderer` and its kin, `ArmorStandRenderer`,
/// `PlayerItemInHandLayer`) and it draws this frame. Their arm pose stays
/// `EMPTY` while holding an item.
// TODO: players (`PlayerItemInHandLayer`, with the `ITEM` arm pose), the
// aggressive skeleton's `BOW_AND_ARROW` pose, and the renderers with
// their own item layers (witch, fox, panda, allay, dolphin).
fn in_hand_layer(info: &EntityRenderInfo) -> bool {
    // The vindicator's, evoker's and illusioner's `ItemInHandLayer`s
    // draw only while fighting or casting.
    let casting = || info.illager().arm_pose == entity_model::IllagerArmPose::Spellcasting;
    let shown = match info.entity_kind {
        EntityKind::Vindicator => info.aggressive,
        EntityKind::Evoker => casting(),
        EntityKind::Illusioner => info.aggressive || casting(),
        _ => true,
    };
    shown
        && matches!(
            info.entity_kind,
            EntityKind::Zombie
                | EntityKind::Husk
                | EntityKind::Drowned
                | EntityKind::ZombieVillager
                | EntityKind::Skeleton
                | EntityKind::Stray
                | EntityKind::Bogged
                | EntityKind::WitherSkeleton
                | EntityKind::Piglin
                | EntityKind::PiglinBrute
                | EntityKind::ZombifiedPiglin
                | EntityKind::Giant
                | EntityKind::Pillager
                | EntityKind::Vindicator
                | EntityKind::Evoker
                | EntityKind::Illusioner
                | EntityKind::ArmorStand
                // `PlayerItemInHandLayer`.
                | EntityKind::Player
        )
}

/// Vanilla `ItemInHandLayer.submitArmWithItem` after `translateToHand`:
/// the right and left arm frames on to where each hand's item starts.
fn arms_to_items(info: &EntityRenderInfo, [right, left]: [glam::Mat4; 2]) -> [glam::Mat4; 2] {
    // `ItemInHandLayer.useBabyOffset`: never for an armor stand.
    let baby_offset = info.is_baby && info.entity_kind != EntityKind::ArmorStand;
    let [right_item, left_item] = arm_to_item(baby_offset);
    [right * right_item, left * left_item]
}

/// Eternal: `names`' indices in `model`'s parts, from `cache` (by model
/// address and name) when it has them: each layer of each holder searched
/// the parts by name every frame. A cached index is checked against the
/// name: a model swapped in place, or freed and its address reused, is
/// searched again.
fn part_indices_in<const N: usize>(
    cache: &mut foldhash::HashMap<(usize, &'static str), Option<usize>>,
    model: &BakedEntityModel,
    names: [&'static str; N],
) -> [Option<usize>; N] {
    // Eternal: `from_fn`, not `names.map`, whose by-value walk of the
    // names was a measurable part of each holder's frame.
    std::array::from_fn::<_, N, _>(|k| {
        let name = names[k];
        let slot = cache
            .entry((std::ptr::from_ref(model) as usize, name))
            .or_insert(None);
        match *slot {
            Some(i) if model.parts.get(i).is_some_and(|p| p.name == name) => Some(i),
            _ => {
                *slot = model.parts.iter().position(|p| p.name == name);
                *slot
            }
        }
    })
}

/// `ModelPart.translateAndRotate` for each of `parts` in `model`, posed by
/// `anim` (with its part transforms `posed`, when worked out), under the
/// entity frame `entity`: [`EntityRenderer::part_frames`] once it has the
/// pose. None when a part is missing.
fn frames_from_pose<const N: usize>(
    info: &EntityRenderInfo,
    entity: glam::Mat4,
    anim_type: AnimationType,
    model: &BakedEntityModel,
    parts: [Option<usize>; N],
    anim: &entity_model::PartAnim,
    posed: Option<&[glam::Mat4]>,
) -> Option<[glam::Mat4; N]> {
    // Part frames are vanilla's with Y negated (the bake negates it), so
    // the layer's steps go through the mirror back to vanilla's frame.
    let y_mirror = glam::Mat4::from_scale(glam::Vec3::new(1.0, -1.0, 1.0));
    let frames = |anim: &entity_model::PartAnim, posed: Option<&[glam::Mat4]>| {
        let mut frames = [glam::Mat4::IDENTITY; N];
        for (frame, part) in frames.iter_mut().zip(parts) {
            let part = part?;
            // Eternal: the posing pass's transform when it made one (the
            // same chain); else only the parts asked for, not the whole
            // model.
            let transform = match posed.and_then(|posed| posed.get(part)) {
                Some(transform) => *transform,
                None => model.compute_part_transform(anim, part),
            };
            *frame = entity * transform * y_mirror;
        }
        Some(frames)
    };
    let armor_stand = info.entity_kind == EntityKind::ArmorStand;
    let skeleton = matches!(anim_type, AnimationType::Skeleton);
    // Eternal: an armour stand whose asked-for parts no zero scale hides
    // takes its posed transforms as they are: the shown arm's pose below
    // differs from the given one only in those scales. Stands in a lobby
    // hold items with their arms shown, and each copied its pose and posed
    // its arms again every frame.
    let hidden = || {
        parts
            .iter()
            .flatten()
            .any(|&part| chain_scaled_to_zero(part, |i| model.parts.get(i)?.parent, &anim.scale))
    };
    if !skeleton && (!armor_stand || !hidden()) {
        return frames(anim, posed);
    }
    let mut anim = anim.clone();
    // `ArmorStandModel.translateToHand` shows a hidden arm for the item.
    if armor_stand {
        anim.scale.retain(|&(_, scale)| scale != glam::Vec3::ZERO);
    }
    // `SkeletonModel.translateToHand` moves each thin arm a pixel in.
    if skeleton {
        for (name, x) in [("right_arm", 1.0), ("left_arm", -1.0)] {
            let Some(part) = model.parts.iter().position(|p| p.name == name) else {
                continue;
            };
            let shift = glam::Vec3::new(x, 0.0, 0.0);
            match anim.translation.iter_mut().find(|(i, _)| *i == part) {
                Some((_, moved)) => *moved += shift,
                None => anim.translation.push((part, shift)),
            }
        }
    }
    frames(&anim, None)
}

/// Eternal: the frame's held-item hands, worked out by
/// [`EntityRenderer::pre_pose`] with the holders' poses on [`pose_pool`],
/// for [`EntityRenderer::posed_hands`] to take.
#[derive(Default)]
pub(super) struct HandFrames {
    /// The [`EntityRenderer::begin_frame`] count they are of.
    serial: u64,
    /// The camera anchor they are relative to.
    anchor: glam::DVec3,
    /// [`EntityRenderer::hand_poses`] by `EntityRenderInfo` address,
    /// sorted by it.
    frames: Vec<(usize, Option<[glam::Mat4; 2]>)>,
}

impl HandFrames {
    /// Empties the list for frame `serial`'s hands relative to `anchor`.
    fn reset(&mut self, serial: u64, anchor: glam::DVec3) {
        self.serial = serial;
        self.anchor = anchor;
        self.frames.clear();
    }

    /// The hands of the entity at address `key` in frame `serial` relative
    /// to `anchor`, or none when they weren't worked out for that.
    fn get(&self, key: usize, serial: u64, anchor: glam::DVec3) -> Option<Option<[glam::Mat4; 2]>> {
        if serial != self.serial || anchor != self.anchor {
            return None;
        }
        let at = self.frames.binary_search_by_key(&key, |(k, _)| *k).ok()?;
        Some(self.frames[at].1)
    }
}

/// Eternal: whether `scale` sets part `part` or one of its ancestors
/// (`parent` gives each part's) to a zero scale, the way an armour stand's
/// pose hides an arm.
fn chain_scaled_to_zero(
    part: usize,
    parent: impl Fn(usize) -> Option<usize>,
    scale: &[(usize, glam::Vec3)],
) -> bool {
    let zeroed = |i: usize| scale.iter().any(|&(j, s)| j == i && s == glam::Vec3::ZERO);
    if !scale.iter().any(|&(_, s)| s == glam::Vec3::ZERO) {
        return false;
    }
    let mut at = Some(part);
    // Bounded, should a pack's model ever chain back on itself.
    for _ in 0..=MAX_PART_DEPTH {
        let Some(i) = at else {
            return false;
        };
        if zeroed(i) {
            return true;
        }
        at = parent(i);
    }
    true
}

/// Eternal: [`chain_scaled_to_zero`]'s longest walk up a model's parts; past
/// it the chain counts as hidden, the safe answer (posed again).
const MAX_PART_DEPTH: usize = 256;

/// Eternal: a pack-animated mob's pose against a vanilla one: its rig
/// runs, then the pack's expressions on top.
const PACK_POSE_COST: usize = 2;

/// Eternal: posing's own threads, kept apart from the pool that meshes
/// chunks so a frame never waits behind a chunk: half the cores, 2 to 8.
pub(super) fn pose_pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let threads = std::thread::available_parallelism()
            .map_or(4, |n| n.get() / 2)
            .clamp(2, 8);
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("eternal-pose-{i}"))
            .build()
            .expect("posing threads")
    })
}

#[cfg(test)]
mod hand_tests {
    use entity_model::{EntityPart, PartAnim};
    use glam::Vec3;

    use super::*;

    fn bits(m: glam::Mat4) -> [u32; 16] {
        m.to_cols_array().map(f32::to_bits)
    }

    /// The table holds exactly what `arm_to_item` gives.
    #[test]
    fn the_arm_to_item_table_matches_the_direct_matrices() {
        for baby in [false, true] {
            let [right, left] = arm_to_item(baby);
            assert_eq!(bits(right), bits(held_item::arm_to_item(true, baby)));
            assert_eq!(bits(left), bits(held_item::arm_to_item(false, baby)));
        }
    }

    /// A zero scale hides its part and the parts under it, nothing else.
    #[test]
    fn a_zero_scale_hides_only_its_own_chain() {
        // body <- right_arm, body <- left_arm; base_plate alone.
        let parents = [None, Some(0), Some(0), None];
        let parent = |i: usize| parents.get(i).copied().flatten();
        let plate_hidden = [(3, Vec3::ZERO), (1, Vec3::ONE)];
        assert!(!chain_scaled_to_zero(1, parent, &plate_hidden));
        assert!(!chain_scaled_to_zero(2, parent, &plate_hidden));
        assert!(chain_scaled_to_zero(3, parent, &plate_hidden));
        assert!(chain_scaled_to_zero(2, parent, &[(0, Vec3::ZERO)]));
        assert!(chain_scaled_to_zero(1, parent, &[(1, Vec3::ZERO)]));
        assert!(!chain_scaled_to_zero(2, parent, &[]));
        // A chain that loops counts as hidden.
        let looped = |i: usize| Some(i ^ 1);
        assert!(chain_scaled_to_zero(0, looped, &[(5, Vec3::ZERO)]));
    }

    /// The shortcut `part_frames` takes for an armour stand: with no zero
    /// scale on an arm's chain, the posed transform is the one the stand's
    /// shown-arm pose would give, bit for bit.
    #[test]
    fn an_unrelated_zero_scale_leaves_the_arms_alone() {
        let part = |name: &str, parent| EntityPart {
            name: name.into(),
            offset: Vec3::new(1.0, 2.0, 3.0),
            default_rotation: Vec3::new(0.1, 0.2, 0.3),
            cubes: Vec::new(),
            parent,
        };
        let model = BakedEntityModel::new(
            vec![
                part("body", None),
                part("right_arm", Some(0)),
                part("left_arm", Some(0)),
                part("base_plate", None),
            ],
            Vec::new(),
            vec![(0, 0); 4],
        );
        let anim = PartAnim {
            rotation: vec![(1, Vec3::new(0.5, 0.0, 0.0))],
            translation: vec![(2, Vec3::X)],
            scale: vec![(3, Vec3::ZERO), (2, Vec3::splat(2.0))],
        };
        let mut shown = anim.clone();
        shown.scale.retain(|&(_, scale)| scale != Vec3::ZERO);
        let posed = model.compute_part_transforms(&anim);
        for arm in [1, 2] {
            assert!(!chain_scaled_to_zero(
                arm,
                |i| model.parts.get(i)?.parent,
                &anim.scale
            ));
            assert_eq!(
                bits(model.compute_part_transform(&shown, arm)),
                bits(posed[arm])
            );
        }
    }

    fn arm_model() -> BakedEntityModel {
        let part = |name: &str, parent| EntityPart {
            name: name.into(),
            offset: Vec3::new(1.0, 2.0, 3.0),
            default_rotation: Vec3::new(0.1, 0.2, 0.3),
            cubes: Vec::new(),
            parent,
        };
        BakedEntityModel::new(
            vec![
                part("body", None),
                part("right_arm", Some(0)),
                part("left_arm", Some(0)),
                part("base_plate", None),
            ],
            Vec::new(),
            vec![(0, 0); 4],
        )
    }

    fn holder(entity_kind: EntityKind) -> EntityRenderInfo {
        EntityRenderInfo {
            entity_kind,
            ..EntityRenderInfo::default()
        }
    }

    /// The kinds with an `ItemInHandLayer`, and the illagers' only while
    /// fighting or casting.
    #[test]
    fn only_item_layer_kinds_hold_in_hand() {
        for kind in [
            EntityKind::Zombie,
            EntityKind::Skeleton,
            EntityKind::Piglin,
            EntityKind::Pillager,
            EntityKind::ArmorStand,
            EntityKind::Player,
        ] {
            assert!(in_hand_layer(&holder(kind)), "{kind:?}");
        }
        for kind in [EntityKind::Cow, EntityKind::Villager, EntityKind::Witch] {
            assert!(!in_hand_layer(&holder(kind)), "{kind:?}");
        }
        let mut vindicator = holder(EntityKind::Vindicator);
        assert!(!in_hand_layer(&vindicator));
        vindicator.aggressive = true;
        assert!(in_hand_layer(&vindicator));
        let mut evoker = holder(EntityKind::Evoker);
        assert!(!in_hand_layer(&evoker));
        evoker.aggressive = true;
        assert!(!in_hand_layer(&evoker));
        evoker.kind_data = KindData::Illager(entity_model::IllagerAnims {
            arm_pose: entity_model::IllagerArmPose::Spellcasting,
            ..Default::default()
        });
        assert!(in_hand_layer(&evoker));
        let mut illusioner = holder(EntityKind::Illusioner);
        assert!(!in_hand_layer(&illusioner));
        illusioner.aggressive = true;
        assert!(in_hand_layer(&illusioner));
    }

    /// A baby's hands take the baby offset, an armour stand's never.
    #[test]
    fn arms_to_items_offsets_babies_but_not_stands() {
        let arms = [
            glam::Mat4::from_translation(Vec3::X),
            glam::Mat4::from_rotation_y(0.5),
        ];
        let mut zombie = holder(EntityKind::Zombie);
        zombie.is_baby = true;
        let [right, left] = arm_to_item(true);
        let got = arms_to_items(&zombie, arms);
        assert_eq!(bits(got[0]), bits(arms[0] * right));
        assert_eq!(bits(got[1]), bits(arms[1] * left));
        let mut stand = holder(EntityKind::ArmorStand);
        stand.is_baby = true;
        let [right, left] = arm_to_item(false);
        let got = arms_to_items(&stand, arms);
        assert_eq!(bits(got[0]), bits(arms[0] * right));
        assert_eq!(bits(got[1]), bits(arms[1] * left));
    }

    /// Indices are cached by model and name, and a stale one (the model
    /// at that address changed) is searched again.
    #[test]
    fn part_indices_are_cached_and_checked() {
        let model = arm_model();
        let mut cache = foldhash::HashMap::default();
        assert_eq!(
            part_indices_in(&mut cache, &model, ["left_arm", "right_arm", "tail"]),
            [Some(2), Some(1), None]
        );
        assert_eq!(cache.len(), 3);
        let key = (std::ptr::from_ref(&model) as usize, "left_arm");
        cache.insert(key, Some(1));
        assert_eq!(part_indices_in(&mut cache, &model, ["left_arm"]), [Some(2)]);
        assert_eq!(cache[&key], Some(2));
    }

    /// The posing pass's part transforms give the frames the pose alone
    /// gives, bit for bit; and a stand's hidden arm is shown for its item.
    #[test]
    fn frames_from_a_posed_list_match_the_pose() {
        let model = arm_model();
        let entity = glam::Mat4::from_rotation_y(1.0) * glam::Mat4::from_translation(Vec3::Y);
        let anim = PartAnim {
            rotation: vec![(1, Vec3::new(0.5, 0.0, 0.0))],
            translation: vec![(2, Vec3::X)],
            scale: vec![(3, Vec3::ZERO)],
        };
        let posed = model.compute_part_transforms(&anim);
        let arms = [Some(1), Some(2)];
        for kind in [EntityKind::Zombie, EntityKind::ArmorStand] {
            let info = holder(kind);
            let alone = frames_from_pose(
                &info,
                entity,
                AnimationType::Zombie,
                &model,
                arms,
                &anim,
                None,
            )
            .unwrap();
            let listed = frames_from_pose(
                &info,
                entity,
                AnimationType::Zombie,
                &model,
                arms,
                &anim,
                Some(&posed),
            )
            .unwrap();
            assert_eq!(alone.map(bits), listed.map(bits), "{kind:?}");
        }
        assert!(
            frames_from_pose(
                &holder(EntityKind::Zombie),
                entity,
                AnimationType::Zombie,
                &model,
                [Some(1), None],
                &anim,
                None,
            )
            .is_none()
        );
        // The stand's left arm hidden: posed as if shown.
        let mut hidden = anim.clone();
        hidden.scale.push((2, Vec3::ZERO));
        let stand = holder(EntityKind::ArmorStand);
        let shown = frames_from_pose(
            &stand,
            entity,
            AnimationType::ArmorStand,
            &model,
            arms,
            &anim,
            None,
        );
        let unhidden = frames_from_pose(
            &stand,
            entity,
            AnimationType::ArmorStand,
            &model,
            arms,
            &hidden,
            Some(&model.compute_part_transforms(&hidden)),
        );
        assert_eq!(shown.map(|f| f.map(bits)), unhidden.map(|f| f.map(bits)));
    }

    /// Hands are found only for the frame and anchor they were worked out
    /// for.
    #[test]
    fn hand_frames_answer_only_their_frame_and_anchor() {
        let hands = [glam::Mat4::IDENTITY, glam::Mat4::from_translation(Vec3::Z)];
        let anchor = glam::DVec3::new(1.0, 2.0, 3.0);
        let mut frames = HandFrames::default();
        frames.reset(7, anchor);
        frames.frames = vec![(16, Some(hands)), (32, None)];
        assert_eq!(frames.get(16, 7, anchor), Some(Some(hands)));
        assert_eq!(frames.get(32, 7, anchor), Some(None));
        assert_eq!(frames.get(24, 7, anchor), None);
        assert_eq!(frames.get(16, 8, anchor), None);
        assert_eq!(frames.get(16, 7, glam::DVec3::ZERO), None);
        frames.reset(8, anchor);
        assert_eq!(frames.get(16, 8, anchor), None);
    }
}
