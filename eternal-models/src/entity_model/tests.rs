use super::*;

/// Every keyframe table in `rigs/keyframes/*.json` equals the Rust table
/// it replaced, value for value.
#[test]
fn keyframe_json_matches_the_rust_tables() {
    let cases: &[(&str, &KfAnim)] = &[
        (
            "armadillo_baby_peek",
            &super::armadillo::ARMADILLO_BABY_PEEK,
        ),
        (
            "armadillo_baby_roll_out",
            &super::armadillo::ARMADILLO_BABY_ROLL_OUT,
        ),
        (
            "armadillo_baby_roll_up",
            &super::armadillo::ARMADILLO_BABY_ROLL_UP,
        ),
        (
            "armadillo_baby_walk",
            &super::armadillo::ARMADILLO_BABY_WALK,
        ),
        ("armadillo_peek", &super::armadillo::ARMADILLO_PEEK),
        ("armadillo_roll_out", &super::armadillo::ARMADILLO_ROLL_OUT),
        ("armadillo_roll_up", &super::armadillo::ARMADILLO_ROLL_UP),
        ("armadillo_walk", &super::armadillo::ARMADILLO_WALK),
        ("axolotl_walk_floor", &super::axolotl::AXOLOTL_WALK_FLOOR),
        (
            "baby_axolotl_idle_floor",
            &super::axolotl::BABY_AXOLOTL_IDLE_FLOOR,
        ),
        (
            "baby_axolotl_play_dead",
            &super::axolotl::BABY_AXOLOTL_PLAY_DEAD,
        ),
        ("baby_axolotl_swim", &super::axolotl::BABY_AXOLOTL_SWIM),
        ("baby_rabbit_hop", &super::BABY_RABBIT_HOP),
        ("bat_flying", &super::BAT_FLYING),
        ("bat_resting", &super::BAT_RESTING),
        (
            "copper_golem_chest_interaction_item_drop",
            &super::copper_golem_anim::COPPER_GOLEM_CHEST_INTERACTION_ITEM_DROP,
        ),
        (
            "copper_golem_chest_interaction_item_nodrop",
            &super::copper_golem_anim::COPPER_GOLEM_CHEST_INTERACTION_ITEM_NODROP,
        ),
        (
            "copper_golem_chest_interaction_noitem_get",
            &super::copper_golem_anim::COPPER_GOLEM_CHEST_INTERACTION_NOITEM_GET,
        ),
        (
            "copper_golem_chest_interaction_noitem_noget",
            &super::copper_golem_anim::COPPER_GOLEM_CHEST_INTERACTION_NOITEM_NOGET,
        ),
        (
            "copper_golem_idle",
            &super::copper_golem_anim::COPPER_GOLEM_IDLE,
        ),
        (
            "copper_golem_walk",
            &super::copper_golem_anim::COPPER_GOLEM_WALK,
        ),
        (
            "copper_golem_walk_item",
            &super::copper_golem_anim::COPPER_GOLEM_WALK_ITEM,
        ),
        ("creaking_attack", &super::creaking_anim::CREAKING_ATTACK),
        ("creaking_death", &super::creaking_anim::CREAKING_DEATH),
        (
            "creaking_invulnerable",
            &super::creaking_anim::CREAKING_INVULNERABLE,
        ),
        ("creaking_walk", &super::creaking_anim::CREAKING_WALK),
        ("fox_baby_walk", &super::fox::FOX_BABY_WALK),
        (
            "idle_floor_underwater",
            &super::axolotl::IDLE_FLOOR_UNDERWATER,
        ),
        ("idle_underwater", &super::axolotl::IDLE_UNDERWATER),
        ("rabbit_hop", &super::RABBIT_HOP),
        ("sniffer_dig", &super::sniffer_anim::SNIFFER_DIG),
        ("sniffer_happy", &super::sniffer_anim::SNIFFER_HAPPY),
        ("sniffer_longsniff", &super::sniffer_anim::SNIFFER_LONGSNIFF),
        (
            "sniffer_sniff_search",
            &super::sniffer_anim::SNIFFER_SNIFF_SEARCH,
        ),
        (
            "sniffer_sniffsniff",
            &super::sniffer_anim::SNIFFER_SNIFFSNIFF,
        ),
        ("sniffer_stand_up", &super::sniffer_anim::SNIFFER_STAND_UP),
        ("sniffer_walk", &super::sniffer_anim::SNIFFER_WALK),
        (
            "walk_floor_underwater",
            &super::axolotl::WALK_FLOOR_UNDERWATER,
        ),
        ("warden_attack", &super::warden_anim::WARDEN_ATTACK),
        ("warden_dig", &super::warden_anim::WARDEN_DIG),
        ("warden_emerge", &super::warden_anim::WARDEN_EMERGE),
        ("warden_roar", &super::warden_anim::WARDEN_ROAR),
        ("warden_sniff", &super::warden_anim::WARDEN_SNIFF),
        ("warden_sonic_boom", &super::warden_anim::WARDEN_SONIC_BOOM),
    ];
    assert_eq!(cases.len(), 44);
    for (name, want) in cases {
        let got = kf_table(name);
        assert_eq!(got.length.to_bits(), want.length.to_bits(), "{name} length");
        assert_eq!(got.looping, want.looping, "{name} looping");
        assert_eq!(got.channels.len(), want.channels.len(), "{name} channels");
        for (g, w) in got.channels.iter().zip(want.channels) {
            assert_eq!(g.part, w.part, "{name}");
            assert_eq!(g.target as u8, w.target as u8, "{name} {}", w.part);
            assert_eq!(g.frames.len(), w.frames.len(), "{name} {}", w.part);
            for (a, b) in g.frames.iter().zip(w.frames) {
                let bits = |k: &Kf| [k.t, k.x, k.y, k.z].map(f32::to_bits);
                assert_eq!(bits(a), bits(b), "{name} {}", w.part);
                assert_eq!(a.i as u8, b.i as u8, "{name} {}", w.part);
            }
        }
    }
}

/// Eternal: one part's transform equals its entry in the whole set,
/// for posed models with parents, scales and both conventions.
#[test]
fn one_part_transform_matches_the_whole_set() {
    let models = [
        bake_player_model(false),
        bake_player_model(true),
        bake_skeleton_model(),
        bake_zombie_model(),
        bake_baby_zombie_model(),
        bake_pig_model(),
        bake_wolf_model(),
    ];
    for model in &models {
        let mut anim = PartAnim::default();
        for (i, _) in model.parts.iter().enumerate() {
            let f = i as f32;
            anim.rotation
                .push((i, Vec3::new(0.3 * f, -0.2 * f, 0.1 * f)));
            anim.translation.push((i, Vec3::new(0.5, -f, 0.25)));
            if i % 3 == 0 {
                anim.scale.push((i, Vec3::new(1.1, 0.9, 1.0)));
            }
        }
        for anim in [PartAnim::default(), anim] {
            let all = model.compute_part_transforms(&anim);
            for (i, &whole) in all.iter().enumerate() {
                assert_eq!(model.compute_part_transform(&anim, i), whole);
            }
        }
    }
}

/// One scaled root over the spider's parts, shifted down so the feet
/// stay on the ground.
#[test]
fn the_cave_spider_is_the_spider_under_a_scaled_root() {
    let spider = bake_spider_model();
    let cave = bake_cave_spider_model();
    assert_eq!(cave.parts.len(), spider.parts.len() + 1);
    assert_eq!(cave.part_scales[0], 0.7);
    assert!(cave.part_scales[1..].iter().all(|&s| s == 1.0));
    assert_eq!(
        cave.parts[0].offset,
        Vec3::new(0.0, MODEL_REBASE_Y * (1.0 - 0.7), 0.0)
    );
    let spider_names = spider.parts.iter().map(|p| p.name.as_str());
    let cave_names = cave
        .parts
        .iter()
        .map(|p| p.name.as_str())
        .filter(|&n| n != "root");
    assert!(cave_names.eq(spider_names));
}

/// `AnimationUtils.animateZombieArms`: arms out, unless a baby holds
/// something, which keeps them down.
#[test]
fn a_baby_zombie_holding_an_item_keeps_its_arms_down() {
    let model = bake_zombie_model();
    let anim = |raise| compute_zombie_anim(&model, 0.0, 0.0, 0.0, 0.0, false, raise, 0.0, 0.0);
    let bob_z = 0.1;
    assert_eq!(
        anim(true).rotation_of(&model, "right_arm"),
        Vec3::new(-std::f32::consts::PI / 2.25, -0.1, bob_z)
    );
    assert_eq!(
        anim(false).rotation_of(&model, "right_arm"),
        Vec3::new(0.0, 0.1, bob_z)
    );
}

/// `SkeletonModel.setupAnim`: an aggressive skeleton aims a bow, and
/// holds anything else out in front with the arms bobbing.
#[test]
fn an_aggressive_skeleton_aims_only_a_bow() {
    use std::f32::consts::FRAC_PI_2;
    let model = bake_wither_skeleton_model();
    let anim = |bow| compute_skeleton_anim(&model, 0.0, 0.0, 0.0, 0.0, true, bow, 0.0, 0.0);
    let bow = anim(true);
    assert_eq!(
        bow.rotation_of(&model, "right_arm"),
        Vec3::new(-FRAC_PI_2, -0.1, 0.1)
    );
    let sword = anim(false);
    assert_eq!(
        sword.rotation_of(&model, "right_arm"),
        Vec3::new(-FRAC_PI_2, -0.1, 0.1)
    );
    assert_eq!(
        sword.rotation_of(&model, "left_arm"),
        Vec3::new(-FRAC_PI_2, 0.1, -0.1)
    );
}

#[test]
fn an_enderman_carrying_a_block_reaches_both_arms_forward() {
    let model = bake_enderman_model();
    let anim = |carrying| compute_enderman_anim(&model, 0.0, 0.0, 3.0, 1.0, 10.0, false, carrying);
    let carrying = anim(true);
    assert_eq!(
        carrying.rotation_of(&model, "right_arm"),
        Vec3::new(-0.5, 0.0, 0.05)
    );
    assert_eq!(
        carrying.rotation_of(&model, "left_arm"),
        Vec3::new(-0.5, 0.0, -0.05)
    );
    // Empty-handed, the arms swing with the walk instead.
    assert_ne!(anim(false).rotation_of(&model, "right_arm").x, -0.5);
}

/// Every face's normal points from the cube's centre to the face's, in
/// both y conventions and mirrored.
#[test]
fn cube_normals_point_outward() {
    for y_down in [false, true] {
        for mirror in [false, true] {
            let cube = ModelCube {
                origin: Vec3::new(-2.0, -3.0, -4.0),
                size: Vec3::new(4.0, 5.0, 6.0),
                tex_offset: (0, 0),
                deformation: 0.0,
                mirror,
            };
            let mut vertices = Vec::new();
            generate_cube_vertices(&cube, 64, 64, FACE_ALL, y_down, &mut vertices);
            let centre = vertices
                .iter()
                .map(|v| Vec3::from(v.position))
                .sum::<Vec3>()
                / vertices.len() as f32;
            for face in vertices.chunks(6) {
                let face_centre = face.iter().map(|v| Vec3::from(v.position)).sum::<Vec3>() / 6.0;
                let [x, y, z, _] = face[0].normal;
                let normal = Vec3::new(x.into(), y.into(), z.into()) / 127.0;
                assert!(
                    normal.dot(face_centre - centre) > 0.0,
                    "y_down {y_down}, mirror {mirror}: {normal} at {face_centre}"
                );
            }
        }
    }
}

#[test]
fn each_player_overlay_is_its_own_part_on_its_base() {
    for slim in [false, true] {
        let model = bake_player_model(slim);
        for overlay in &PLAYER_OVERLAY_PARTS {
            let name = overlay.name;
            let part = part_index(&model.parts, name);
            assert_eq!(model.parts[part].cubes.len(), 1, "{name}");
            let base = model.parts[part].parent.expect(name);
            assert_eq!(model.parts[base].name, overlay.base);
            let (cube, base_cube) = (&model.parts[part].cubes[0], &model.parts[base].cubes[0]);
            assert_eq!(
                (cube.origin, cube.size),
                (base_cube.origin, base_cube.size),
                "{name}"
            );
            assert!(model.part_ranges[part].1 > 0, "{name}");
        }
    }
}
