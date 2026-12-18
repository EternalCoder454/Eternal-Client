use pomme_item::ItemStack;
use pomme_item::components::{DyedColor, EquipmentSlot, Equippable};
use pomme_registry::builtin::ItemKind;

use super::{
    ArmorDye, EquipmentClientInfoJson, OverlayKind, Route, Visibility, armor_layer_defs,
    armor_render_info, body_route, layer_route,
};

/// `LlamaDecorLayer` takes any equippable asset, whatever its slot.
#[test]
fn equipment_render_info_ignores_the_equippable_slot() {
    let carpet = ItemStack::new(ItemKind::LightBlueCarpet, 1);
    let info = super::equipment_render_info(&carpet).expect("carpets have an asset");
    assert_eq!(&*info.asset_id, "minecraft:light_blue_carpet");
    let helmet = ItemStack::new(ItemKind::DiamondHelmet, 1);
    assert_eq!(
        &*super::equipment_render_info(&helmet).unwrap().asset_id,
        "minecraft:diamond"
    );
    assert!(super::equipment_render_info(&ItemStack::new(ItemKind::Stone, 1)).is_none());
}

/// The trader llama's decor resolves through its `llama_body` layer
/// like a carpet's.
#[test]
fn llama_body_layers_resolve_their_own_texture_dir() {
    let info: EquipmentClientInfoJson =
        serde_json::from_str(r#"{"layers":{"llama_body":[{"texture":"minecraft:trader_llama"}]}}"#)
            .expect("valid equipment fixture");
    let layers = armor_layer_defs(&info.layers["llama_body"], "llama_body");
    assert_eq!(
        layers[0].texture_key,
        eternal_resources::resource_id!(
            "minecraft:textures/entity/equipment/llama_body/trader_llama.png"
        )
    );
    assert_eq!(layers[0].dye, ArmorDye::None);
}

fn invisible(visibility: Visibility, glowing: bool) -> EntityRenderInfo {
    EntityRenderInfo {
        visibility,
        outline_color: glowing.then_some(0xFFFFFF),
        ..Default::default()
    }
}

#[test]
fn invisible_bodies_route_like_get_render_type() {
    assert_eq!(
        body_route(&invisible(Visibility::Visible, false)),
        Route::Draw
    );
    assert_eq!(
        body_route(&invisible(Visibility::Seen, true)),
        Route::Translucent
    );
    assert_eq!(
        body_route(&invisible(Visibility::Hidden, true)),
        Route::OutlineOnly
    );
    assert_eq!(
        body_route(&invisible(Visibility::Hidden, false)),
        Route::Skip
    );
}

#[test]
fn invisible_layers_hide_but_eyes_stay_and_wool_outlines() {
    let hidden = invisible(Visibility::Hidden, true);
    let seen = invisible(Visibility::Seen, false);
    assert_eq!(
        layer_route(&hidden, OverlayKind::Opaque, false),
        Route::Skip
    );
    assert_eq!(layer_route(&seen, OverlayKind::Opaque, false), Route::Skip);
    assert_eq!(
        layer_route(&hidden, OverlayKind::EyesTranslucent, false),
        Route::Draw
    );
    assert_eq!(
        layer_route(&hidden, OverlayKind::SwirlAdditive, false),
        Route::Draw
    );
    assert_eq!(
        layer_route(&hidden, OverlayKind::Opaque, true),
        Route::OutlineOnly
    );
    assert_eq!(
        layer_route(&seen, OverlayKind::BodyTranslucent, true),
        Route::Skip
    );
    assert_eq!(
        layer_route(
            &invisible(Visibility::Visible, false),
            OverlayKind::Opaque,
            false
        ),
        Route::Draw
    );
}

#[test]
fn armor_render_info_uses_equippable_slot_asset_and_dye() {
    let diamond = ItemStack::new(ItemKind::DiamondHelmet, 1);
    let diamond_info = armor_render_info(Some(&diamond), EquipmentSlot::Head)
        .expect("diamond helmet should expose its default equippable asset");
    assert_eq!(&*diamond_info.asset_id, "minecraft:diamond");
    assert_eq!(diamond_info.dyed_color, None);
    assert!(armor_render_info(Some(&diamond), EquipmentSlot::Chest).is_none());

    let leather =
        ItemStack::new(ItemKind::LeatherChestplate, 1).with(&DyedColor { rgb: 0x12_34_56 });
    let leather_info = armor_render_info(Some(&leather), EquipmentSlot::Chest)
        .expect("leather chestplate should expose its default equippable asset");
    assert_eq!(&*leather_info.asset_id, "minecraft:leather");
    assert_eq!(leather_info.dyed_color, Some(0x12_34_56));
}

#[test]
fn armor_render_info_respects_explicit_equippable_removal() {
    let stripped = ItemStack::new(ItemKind::DiamondHelmet, 1).without::<Equippable>();
    assert!(armor_render_info(Some(&stripped), EquipmentSlot::Head).is_none());
}

#[test]
fn equipment_layers_preserve_order_dye_defaults_and_resource_ids() {
    let info: EquipmentClientInfoJson = serde_json::from_str(
        r#"{
            "layers": {
                "humanoid": [
                    {"texture":"minecraft:leather","dyeable":{"color_when_undyed":10511680}},
                    {"texture":"example:overlay"}
                ]
            }
        }"#,
    )
    .expect("valid equipment fixture");
    let layers = armor_layer_defs(&info.layers["humanoid"], "humanoid");
    assert_eq!(layers.len(), 2);
    assert_eq!(
        layers[0].texture_key,
        eternal_resources::resource_id!("minecraft:textures/entity/equipment/humanoid/leather.png")
    );
    assert_eq!(
        layers[0].dye,
        ArmorDye::Dyeable {
            color_when_undyed: Some(0xA0_65_40)
        }
    );
    assert_eq!(
        layers[1].texture_key,
        eternal_resources::resource_id!("example:textures/entity/equipment/humanoid/overlay.png")
    );
    assert_eq!(layers[1].dye, ArmorDye::None);
}

use pomme_registry::builtin::EntityKind;

use super::{EntityRenderInfo, EntityRenderer, FallFlyingPose, PLAYER_MODEL_SCALE};

#[test]
fn the_overlay_reads_the_hurt_row_then_the_white_row() {
    let info = |hurt| EntityRenderInfo {
        has_red_overlay: hurt,
        ..EntityRenderInfo::default()
    };
    // No white overlay leaves the base colour whole.
    assert_eq!(
        super::overlay_color(&info(false), 0.0),
        [1.0, 1.0, 1.0, 1.0]
    );
    // `OverlayTexture`'s u 15: a quarter of the base colour survives.
    assert_eq!(
        super::overlay_color(&info(false), 1.0),
        [1.0, 1.0, 1.0, 63.0 / 255.0]
    );
    // The hurt row is red whatever the white overlay's progress.
    assert_eq!(super::overlay_color(&info(true), 1.0), super::HURT_OVERLAY);
}

#[test]
fn player_matrix_applies_vanilla_avatar_scale() {
    let player = EntityRenderInfo {
        entity_kind: EntityKind::Player,
        ..Default::default()
    };
    let player_matrix = EntityRenderer::entity_matrix(&player, glam::DVec3::ZERO);
    assert!((player_matrix.x_axis.truncate().length() - PLAYER_MODEL_SCALE).abs() < 1e-6);
    assert!((player_matrix.y_axis.truncate().length() - PLAYER_MODEL_SCALE).abs() < 1e-6);
    assert!((player_matrix.z_axis.truncate().length() - PLAYER_MODEL_SCALE).abs() < 1e-6);

    let zombie = EntityRenderInfo {
        entity_kind: EntityKind::Zombie,
        ..Default::default()
    };
    let zombie_matrix = EntityRenderer::entity_matrix(&zombie, glam::DVec3::ZERO);
    assert!((zombie_matrix.x_axis.truncate().length() - 1.0).abs() < 1e-6);
}

#[test]
fn sleeping_player_matrix_uses_bed_facing_and_standing_eye_offset() {
    use eternal_core::components::Position;
    use eternal_world::block::BedDirection;

    let cases = [
        BedDirection::North,
        BedDirection::South,
        BedDirection::West,
        BedDirection::East,
    ];
    for direction in cases {
        let info = EntityRenderInfo {
            position: Position::new(10.0, 64.6875, -4.5),
            is_sleeping: true,
            sleeping_direction: Some(direction),
            sleeping_eye_height: 1.62,
            entity_kind: EntityKind::Player,
            ..Default::default()
        };
        let matrix = EntityRenderer::entity_matrix(&info, glam::DVec3::ZERO);
        let (step_x, step_z) = direction.step();
        let translation = matrix.w_axis.truncate();
        let expected_translation =
            glam::Vec3::new(10.0 - step_x * 1.52, 64.6875, -4.5 - step_z * 1.52);
        assert!(
            translation.abs_diff_eq(expected_translation, 1e-5),
            "sleeping translation mismatch for {direction:?}: {translation:?} != {expected_translation:?}"
        );

        let model_up = matrix.y_axis.truncate().normalize();
        let expected_axis = glam::Vec3::new(step_x, 0.0, step_z);
        assert!(
            model_up.abs_diff_eq(expected_axis, 1e-5),
            "sleeping body axis mismatch for {direction:?}: {model_up:?} != {expected_axis:?}"
        );
    }

    let baby_villager = EntityRenderInfo {
        position: Position::new(0.5, 64.6875, 0.5),
        is_sleeping: true,
        sleeping_direction: Some(BedDirection::South),
        sleeping_eye_height: 0.63,
        entity_kind: EntityKind::Villager,
        is_baby: true,
        ..Default::default()
    };
    let matrix = EntityRenderer::entity_matrix(&baby_villager, glam::DVec3::ZERO);
    assert!(
        matrix
            .w_axis
            .truncate()
            .abs_diff_eq(glam::Vec3::new(0.5, 64.6875, 0.5 - 0.53), 1e-5)
    );
}

#[test]
fn dying_sleeper_takes_the_death_fall_not_the_bed_rotation() {
    use eternal_core::components::Position;
    use eternal_world::block::BedDirection;

    let info = EntityRenderInfo {
        position: Position::new(2.0, 3.0, 4.0),
        is_sleeping: true,
        sleeping_direction: Some(BedDirection::North),
        sleeping_eye_height: 1.62,
        death_time: 5.0,
        entity_kind: EntityKind::Player,
        ..Default::default()
    };
    let actual = EntityRenderer::entity_matrix(&info, glam::DVec3::ZERO);
    // The bed offset still applies (`submit`), then only the death fall.
    let expected = glam::Mat4::from_translation(glam::Vec3::new(2.0, 3.0, 4.0 + 1.52))
        * glam::Mat4::from_rotation_z(
            crate::renderer::pipelines::entity_renderer::death_fall_degrees(
                5.0,
                EntityKind::Player,
            )
            .to_radians(),
        )
        * glam::Mat4::from_scale(glam::Vec3::splat(PLAYER_MODEL_SCALE));
    for (a, b) in actual
        .to_cols_array()
        .into_iter()
        .zip(expected.to_cols_array())
    {
        assert!((a - b).abs() < 1e-5, "{a} != {b}");
    }
}

#[test]
fn sleeping_matrix_falls_back_to_body_yaw_without_bed_direction() {
    use eternal_core::components::Position;

    let info = EntityRenderInfo {
        position: Position::new(2.0, 3.0, 4.0),
        body_y_rot_deg: 37.0,
        is_sleeping: true,
        sleeping_direction: None,
        entity_kind: EntityKind::Player,
        ..Default::default()
    };
    let actual = EntityRenderer::entity_matrix(&info, glam::DVec3::ZERO);
    let expected = glam::Mat4::from_translation(glam::Vec3::new(2.0, 3.0, 4.0))
        * glam::Mat4::from_rotation_y(37.0_f32.to_radians())
        * glam::Mat4::from_rotation_z(90.0_f32.to_radians())
        * glam::Mat4::from_rotation_y(270.0_f32.to_radians())
        * glam::Mat4::from_scale(glam::Vec3::splat(PLAYER_MODEL_SCALE));
    for (a, b) in actual
        .to_cols_array()
        .into_iter()
        .zip(expected.to_cols_array())
    {
        assert!((a - b).abs() < 1e-5, "{a} != {b}");
    }
}

#[test]
fn death_fall_matches_vanilla_boundaries_and_flip_overrides() {
    use pomme_registry::builtin::EntityKind;

    assert_eq!(super::death_fall_degrees(0.0, EntityKind::Zombie), 0.0);
    assert_eq!(super::death_fall_degrees(1.0, EntityKind::Zombie), 0.0);
    assert!(
        (super::death_fall_degrees(6.0, EntityKind::Zombie) - (0.4_f32.sqrt() * 90.0)).abs() < 1e-5
    );
    assert_eq!(super::death_fall_degrees(20.0, EntityKind::Zombie), 90.0);
    assert_eq!(super::death_fall_degrees(200.0, EntityKind::Zombie), 90.0);

    for kind in [
        EntityKind::Spider,
        EntityKind::CaveSpider,
        EntityKind::Endermite,
        EntityKind::Silverfish,
    ] {
        assert_eq!(
            super::death_fall_degrees(20.0, kind),
            180.0,
            "vanilla renderer override must use a 180-degree death flip for {kind:?}"
        );
    }
    for kind in [EntityKind::Squid, EntityKind::GlowSquid] {
        assert_eq!(
            super::death_fall_degrees(20.0, kind),
            0.0,
            "Vanilla SquidRenderer bypasses LivingEntityRenderer.setupRotations for {kind:?}"
        );
    }
}

/// Bakes every mob model; `generate_cube_vertices`' UV seam
/// `debug_assert!` fires for any mesh that straddles its sheet.
#[test]
fn all_mob_meshes_bake() {
    super::mob_definitions();
}

/// Eternal: texture variants share one mesh per distinct model
/// (`MeshCache`); prints the vertex bytes uploaded a copy per variant
/// against once per mesh (`-- --nocapture`).
#[test]
fn texture_variants_share_meshes() {
    use eternal_models::entity_model::{BakedEntityModel, EntityVertex};
    let bytes = |m: &BakedEntityModel| m.vertices.len() * size_of::<EntityVertex>();
    let (mut variants, mut copied) = (0, 0);
    let mut meshes: std::collections::HashMap<u64, Vec<BakedEntityModel>> = Default::default();
    for def in super::mob_definitions() {
        let defs = def
            .adult
            .into_iter()
            .chain(def.baby)
            .chain(def.adult_overlays)
            .chain(def.baby_overlays);
        for v in defs {
            variants += v.tex_variants.len();
            copied += v.tex_variants.len() * bytes(&v.model);
            let bucket = meshes.entry(super::mesh_hash(&v.model)).or_default();
            if !bucket.iter().any(|m| super::same_mesh(m, &v.model)) {
                bucket.push(v.model);
            }
        }
    }
    let distinct: Vec<&BakedEntityModel> = meshes.values().flatten().collect();
    let shared: usize = distinct.iter().map(|&m| bytes(m)).sum();
    eprintln!(
        "entity meshes: {variants} variants, {copied} vertex bytes a copy each; \
         {} meshes, {shared} bytes shared",
        distinct.len()
    );
    assert!(distinct.len() < variants && shared < copied);
    // A model is the same as itself, and not as another of other vertices.
    let wide = super::entity_model::bake_player_model(false);
    let slim = super::entity_model::bake_player_model(true);
    assert!(super::same_mesh(&wide, &wide.clone()));
    assert!(!super::same_mesh(&wide, &slim));
}

#[test]
fn a_glide_ramps_in_over_ten_ticks() {
    let pose =
        |ticks| FallFlyingPose::new(ticks, 0.0, (0.0, 0.0), glam::DVec3::ZERO, glam::DVec3::ZERO);
    assert_eq!(pose(5).scale(), 0.25);
    assert_eq!(pose(10).scale(), 1.0);
    assert_eq!(pose(40).scale(), 1.0);
}

#[test]
fn a_glider_turns_from_its_look_to_its_motion() {
    let south = glam::DVec3::new(0.0, -0.1, 1.0);
    let east = glam::DVec3::new(1.0, -0.1, 0.0);
    // Looking south (yaw 0): moving south is no turn, `Math.signum(0)`.
    let along = FallFlyingPose::new(0, 0.0, (0.0, 0.0), south, south);
    assert_eq!(along.y_rot, Some(0.0));
    let across = FallFlyingPose::new(0, 0.0, (0.0, 0.0), east, east);
    assert!((across.y_rot.unwrap() - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    // Looking straight down there's no horizontal look to turn from.
    assert_eq!(
        FallFlyingPose::new(0, 0.0, (90.0, 0.0), south, south).y_rot,
        None
    );
    // The motion eases from last tick's.
    let halfway = FallFlyingPose::new(0, 0.5, (0.0, 0.0), south, east);
    assert!((halfway.y_rot.unwrap() - std::f32::consts::FRAC_PI_4).abs() < 1e-3);
}

#[test]
fn a_fast_glider_swings_its_limbs_slower() {
    let pose = |v: glam::DVec3| FallFlyingPose::new(0, 0.0, (0.0, 0.0), v, v).speed_value;
    assert_eq!(pose(glam::DVec3::new(0.0, 0.0, 0.3)), 1.0);
    // (0.4 / 0.2) cubed.
    assert_eq!(pose(glam::DVec3::new(0.0, 0.0, 0.4_f64.sqrt())), 8.0);
}
