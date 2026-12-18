use super::*;

/// A tooltip at gui scale 1, where one gui unit is one framebuffer pixel.
fn unscaled_tooltip(x: f32, y: f32) -> McTooltipDraw {
    McTooltipDraw {
        x,
        y,
        scale: 8.0,
        screen_w: 1000.0,
        screen_h: 1000.0,
        widget: None,
        scrollable: false,
    }
}

#[test]
fn tooltip_box_insets_by_the_padding_and_margin() {
    let layout = tooltip_box(unscaled_tooltip(100.0, 100.0), 1.0, 40.0, 8.0);
    assert_eq!(layout.text_x, 112.0);
    assert_eq!(layout.text_y, 88.0);
    assert_eq!(layout.bg, [100.0, 76.0, 64.0, 32.0]);
}

#[test]
fn tooltip_flips_left_from_the_offset_position() {
    // `DefaultTooltipPositioner`: `x + 12`, then `max(x - 24 - w, 4)`.
    let flipped = tooltip_box(unscaled_tooltip(990.0, 100.0), 1.0, 40.0, 8.0);
    assert_eq!(flipped.text_x, 990.0 + 12.0 - 24.0 - 40.0);
    let clamped = tooltip_box(unscaled_tooltip(990.0, 100.0), 1.0, 995.0, 8.0);
    assert_eq!(clamped.text_x, 4.0);
}

#[test]
fn tooltip_positions_in_whole_gui_units() {
    // At gui scale 3 the 12-unit offset is 36px, from the truncated cursor.
    let draw = McTooltipDraw {
        scale: 24.0,
        ..unscaled_tooltip(100.0, 100.0)
    };
    let layout = tooltip_box(draw, 3.0, 120.0, 24.0);
    assert_eq!((layout.text_x, layout.text_y), (99.0 + 36.0, 99.0 - 36.0));
}

#[test]
fn a_widget_tooltip_sits_below_the_widget() {
    let draw = McTooltipDraw {
        widget: Some((40.0, 20.0)),
        ..unscaled_tooltip(100.0, 50.0)
    };
    let layout = tooltip_box(draw, 1.0, 40.0, 8.0);
    assert_eq!((layout.text_x, layout.text_y), (112.0, 62.0));
}

#[test]
fn a_widget_tooltip_goes_above_a_widget_near_the_bottom() {
    let position = menu_tooltip_position((100, 80), (1000, 100), (40, 8), (70, 20));
    assert_eq!(position, (112, 56));
}

#[test]
fn a_widget_tooltip_flips_left_of_the_cursor_at_the_right_edge() {
    let position = menu_tooltip_position((990, 50), (1000, 1000), (40, 8), (40, 20));
    assert_eq!(position.0, 990 - 12 - 40);
}

#[test]
fn tooltip_lines_after_the_first_drop_two_pixels() {
    let y = |i| tooltip_line_y(88.0, i, 10.0, 1.0);
    assert_eq!([y(0), y(1), y(2)], [88.0, 100.0, 110.0]);
}

#[test]
fn radius_zero_rects_are_hard_premultiplied_quads() {
    let mut verts = Vec::new();
    push_rect(&mut verts, 0.0, 0.0, 10.0, 10.0, 0.0, [1.0, 0.0, 0.0, 0.5]);
    assert_eq!(verts[0].mode, 10.0);
    assert_eq!(verts[0].color, [0.5, 0.0, 0.0, 0.5]);

    let mut rounded = Vec::new();
    push_rect(
        &mut rounded,
        0.0,
        0.0,
        10.0,
        10.0,
        4.0,
        [1.0, 0.0, 0.0, 0.5],
    );
    assert_eq!(rounded[0].mode, 0.0);
    assert_eq!(rounded[0].color, [1.0, 0.0, 0.0, 0.5]);
}

#[test]
fn abutting_effects_merge_into_one_quad() {
    let mut effects = Vec::new();
    add_mc_effect(&mut effects, [0.0, 8.0, 6.0, 9.0], [1.0; 4], None);
    add_mc_effect(&mut effects, [6.0, 8.0, 12.0, 9.0], [1.0; 4], None);
    add_mc_effect(&mut effects, [12.0, 8.0, 18.0, 9.0], [0.5; 4], None);
    assert_eq!(effects.len(), 2);
    assert_eq!(effects[0].rect, [0.0, 8.0, 12.0, 9.0]);
}

#[test]
fn italic_shear_matches_baked_sheet_glyph() {
    // An ASCII glyph spans y 0..8: vanilla shears the top edge by +1 and
    // the bottom by -1.
    let glyph = GlyphInfo {
        atlas_layer: 0,
        colored: false,
        atlas_x: 0,
        atlas_y: 0,
        pixel_w: 5,
        pixel_h: 8,
        draw_w: 5.0,
        draw_h: 8.0,
        left: 0.0,
        top: 0.0,
        advance: 6.0,
        bold_offset: 1.0,
        shadow_offset: 1.0,
    };
    let mut span = TextSpan::new("A".into(), [1.0; 4]);
    span.italic = true;
    let mut verts = Vec::new();
    push_mc_glyph_quads(&mut verts, &glyph, [0.0, 0.0], 1.0, &span, None);
    assert_eq!(verts.len(), 6);
    assert_eq!(verts[0].pos, [1.0, 0.0]);
    assert_eq!(verts[2].pos, [-1.0, 8.0]);
}

#[test]
fn obfuscation_rng_matches_java_random_bounded_sequence() {
    let mut rng = ObfuscationRng::new(0);
    let got: Vec<usize> = (0..10).map(|_| rng.next_int(1000)).collect();
    assert_eq!(got, [360, 948, 29, 447, 515, 53, 491, 761, 719, 854]);

    let mut rng = ObfuscationRng::new(0);
    let got: Vec<usize> = (0..10).map(|_| rng.next_int(16)).collect();
    assert_eq!(got, [11, 13, 3, 9, 10, 4, 8, 1, 9, 12]);
}

#[test]
fn bedrock_nine_slice_reads_the_number_form_only() {
    let dir = std::env::temp_dir().join(format!("pomme-nine-slice-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("assets/bedrock")).unwrap();
    for (stem, json) in [
        ("number", r#"{ "nineslice_size": 2, "base_size": [4, 4] }"#),
        ("array", r#"{ "nineslice_size": [1, 2, 1, 2] }"#),
    ] {
        std::fs::write(
            dir.join("assets/bedrock").join(format!("{stem}.json")),
            json,
        )
        .unwrap();
    }
    let resources = crate::test_util::test_resources(std::slice::from_ref(&dir));
    assert_eq!(bedrock_nine_slice(&resources, "number"), 2.0);
    assert_eq!(bedrock_nine_slice(&resources, "array"), 0.0);
    assert_eq!(bedrock_nine_slice(&resources, "missing"), 0.0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn downscale_keeps_colour_out_of_the_transparent_border() {
    // Opaque white against the transparent black an anti-aliased sprite
    // sits on; filtering straight alpha would leave the edge texels grey.
    let mut src = image::RgbaImage::new(16, 16);
    for (x, _, px) in src.enumerate_pixels_mut() {
        *px = if x < 8 {
            image::Rgba([255, 255, 255, 255])
        } else {
            image::Rgba([0, 0, 0, 0])
        };
    }

    let out = downscale_straight_alpha(&src, 4, 4);
    assert!(out.pixels().any(|px| px[3] > 0 && px[3] < 255));
    for px in out.pixels().filter(|px| px[3] > 0) {
        assert_eq!([px[0], px[1], px[2]], [255, 255, 255], "alpha {}", px[3]);
    }
}

/// Eternal: a geometry with a one-glyph plain font, one sprite and no
/// Minecraft fonts, so it builds without resources.
fn cache_test_geometry() -> MenuGeometry {
    let glyph = GlyphEntry {
        u0: 0.0,
        v0: 0.0,
        u1: 0.1,
        v1: 0.1,
        width_px: 20.0,
        height_px: 30.0,
        advance_px: 24.0,
        left_px: 1.0,
        top_px: 2.0,
    };
    let region = SpriteRegion {
        u0: 0.2,
        v0: 0.2,
        u1: 0.3,
        v1: 0.3,
        src_w: 16.0,
        src_h: 16.0,
        nine_slice_border: 0.0,
    };
    MenuGeometry {
        atlas: FontAtlas {
            glyphs: HashMap::from([('A', glyph)]),
        },
        sprite_atlas: SpriteAtlas {
            regions: HashMap::from([(SpriteId::TooltipBackground, region)]),
        },
        mc_glyph_map: None,
        obfuscation_rng: ObfuscationRng::new(1),
        favicon_regions: std::collections::HashMap::new(),
        drawn_inline_objects: std::collections::HashMap::new(),
        overlay_uvs: OverlayUvs {
            vignette: [0.0; 4],
            pumpkin: [0.0; 4],
            credits_vignette: [0.0; 4],
            powder_snow: [0.0; 4],
            spyglass: [0.0; 4],
            nausea: [0.0; 4],
        },
        mesh_cache: MeshCache::default(),
    }
}

fn cache_test_elements() -> Vec<MenuElement> {
    vec![
        MenuElement::Rect {
            x: 1.0,
            y: 2.0,
            w: 30.0,
            h: 10.0,
            corner_radius: 0.0,
            color: [0.0, 0.0, 0.0, 0.5],
        },
        MenuElement::ScissorPush {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
        },
        MenuElement::TextFlat {
            x: 4.0,
            y: 4.0,
            text: "AA".into(),
            scale: 16.0,
            color: [1.0; 4],
        },
        MenuElement::ScissorPop,
        MenuElement::ImageInvert {
            x: 50.0,
            y: 50.0,
            w: 15.0,
            h: 15.0,
            sprite: SpriteId::TooltipBackground,
            tint: [1.0; 4],
        },
        MenuElement::ItemIcon {
            x: 10.0,
            y: 80.0,
            w: 32.0,
            h: 32.0,
            item_name: "stone".into(),
            item_stack: None,
            owner: None,
            item_tints: vec![0x112233],
            tint: [1.0; 4],
        },
    ]
}

fn cache_test_item_uvs(uv: [f32; 4]) -> HashMap<String, [f32; 4]> {
    HashMap::from([(item_icon_atlas_key("stone", &[0x112233]), uv)])
}

fn mesh_bytes(mesh: &MenuMesh) -> &[u8] {
    bytemuck::cast_slice(mesh.vertices.as_slice())
}

#[test]
fn an_unchanged_element_list_reuses_its_mesh() {
    let uvs = cache_test_item_uvs([0.0, 0.0, 0.125, 0.125]);
    let mut geometry = cache_test_geometry();
    let first = geometry.build(&cache_test_elements(), &uvs);
    let second = geometry.build(&cache_test_elements(), &uvs);
    assert_ne!(first.id, 0);
    assert_eq!(first.id, second.id);
    assert!(std::sync::Arc::ptr_eq(&first.vertices, &second.vertices));

    // The reused mesh is exactly what building from scratch gives.
    let fresh = cache_test_geometry().build(&cache_test_elements(), &uvs);
    assert!(!fresh.vertices.is_empty());
    assert_eq!(mesh_bytes(&fresh), mesh_bytes(&second));
    assert_eq!(fresh.ops, second.ops);
}

#[test]
fn a_changed_element_or_item_uv_builds_again() {
    let uvs = cache_test_item_uvs([0.0, 0.0, 0.125, 0.125]);
    let mut geometry = cache_test_geometry();
    let first = geometry.build(&cache_test_elements(), &uvs);

    let mut changed = cache_test_elements();
    if let MenuElement::TextFlat { text, .. } = &mut changed[2] {
        text.push('A');
    }
    let rebuilt = geometry.build(&changed, &uvs);
    assert_ne!(rebuilt.id, first.id);
    let fresh = cache_test_geometry().build(&changed, &uvs);
    assert_eq!(mesh_bytes(&fresh), mesh_bytes(&rebuilt));

    // The same elements, with the icon baked into another slot.
    let moved = cache_test_item_uvs([0.125, 0.0, 0.25, 0.125]);
    let rebaked = geometry.build(&cache_test_elements(), &moved);
    assert_ne!(rebaked.id, first.id);
    let fresh = cache_test_geometry().build(&cache_test_elements(), &moved);
    assert_eq!(mesh_bytes(&fresh), mesh_bytes(&rebaked));

    // A replaced atlas drops every mesh.
    let again = geometry.build(&cache_test_elements(), &moved);
    assert_eq!(again.id, rebaked.id);
    geometry.mesh_cache.clear();
    assert_ne!(
        geometry.build(&cache_test_elements(), &moved).id,
        rebaked.id
    );
}

#[test]
fn tooltips_are_never_cached() {
    let mut elements = cache_test_elements();
    elements.push(MenuElement::Tooltip {
        x: 10.0,
        y: 10.0,
        text: "A".into(),
        scale: 16.0,
        screen_w: 200.0,
        screen_h: 200.0,
        widget: None,
    });
    let mut geometry = cache_test_geometry();
    let uvs = cache_test_item_uvs([0.0; 4]);
    assert_eq!(geometry.build(&elements, &uvs).id, 0);
    assert_eq!(geometry.build(&elements, &uvs).id, 0);
}
