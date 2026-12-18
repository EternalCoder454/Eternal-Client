//! MenuGeometry: the per-frame vertices for every menu element.

#[allow(unused_imports)]
use super::*;

/// RGBA8 pixels and their size.
pub(super) struct AtlasImage {
    pub(super) pixels: Vec<u8>,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// The pixel data [`MenuGeometry::new`] produces for the GPU side to upload.
pub(super) struct MenuAtlases {
    pub(super) font: AtlasImage,
    pub(super) sprites: AtlasImage,
    pub(super) camera_overlay: AtlasImage,
}

/// One frame's menu vertices and the draw batches over them.
pub struct MenuMesh {
    /// Eternal: shared with [`MeshCache`], which hands the same mesh to
    /// the next frame when nothing it was built from changed.
    pub(super) vertices: std::sync::Arc<Vec<Vertex>>,
    pub(super) ops: std::sync::Arc<Vec<DrawOp>>,
    /// Eternal: names these exact vertices, so a frame slot already holding
    /// them skips the copy; 0 for a mesh built for one frame only.
    pub(super) id: u64,
}

impl MenuMesh {
    /// A mesh no later frame reuses.
    pub(super) fn once(vertices: Vec<Vertex>, ops: Vec<DrawOp>) -> Self {
        Self {
            vertices: std::sync::Arc::new(vertices),
            ops: std::sync::Arc::new(ops),
            id: 0,
        }
    }

    pub(super) fn share(&self) -> Self {
        Self {
            vertices: std::sync::Arc::clone(&self.vertices),
            ops: std::sync::Arc::clone(&self.ops),
            id: self.id,
        }
    }
}

/// The CPU side of the menu overlay: atlas layouts, text and sprite
/// measurement, and vertex building.
pub struct MenuGeometry {
    pub(super) atlas: FontAtlas,
    pub(super) sprite_atlas: SpriteAtlas,
    pub(super) mc_glyph_map: Option<GlyphMap>,
    pub(super) obfuscation_rng: ObfuscationRng,
    pub(super) favicon_regions: std::collections::HashMap<String, [f32; 4]>,
    /// Inline objects drawn since the app last drained them, so the next
    /// frame's atlas holds what the text actually asked for.
    pub(super) drawn_inline_objects: std::collections::HashMap<String, InlineObject>,
    pub(super) overlay_uvs: OverlayUvs,
    /// Eternal: the last frames' meshes; cleared whenever an atlas, font or
    /// UV set above is replaced.
    pub(super) mesh_cache: MeshCache,
}

impl MenuGeometry {
    pub(super) fn new(
        font_sources: FontSources<'_>,
        pomme_logo: Option<&image::RgbaImage>,
        font_layer_limit: u32,
    ) -> Result<(Self, MenuAtlases), String> {
        let resources = font_sources.resources;
        let (atlas, font) = build_font_atlas(resources)?;
        let (sprite_atlas, sprites) = build_sprite_atlas(resources, pomme_logo);
        let mc_glyph_map = match GlyphMap::load(font_sources, font_layer_limit) {
            Ok(map) => Some(map),
            Err(error) => {
                tracing::warn!("Minecraft fonts unavailable: {error}");
                None
            }
        };
        let (camera_overlay, overlay_uvs) = build_camera_overlay_texture(resources);

        let obfuscation_seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;

        let geometry = Self {
            atlas,
            sprite_atlas,
            mc_glyph_map,
            obfuscation_rng: ObfuscationRng::new(obfuscation_seed),
            favicon_regions: std::collections::HashMap::new(),
            drawn_inline_objects: std::collections::HashMap::new(),
            overlay_uvs,
            mesh_cache: MeshCache::default(),
        };
        let atlases = MenuAtlases {
            font,
            sprites,
            camera_overlay,
        };
        Ok((geometry, atlases))
    }

    /// Builds the vertices and draw batches for `elements`.
    /// Eternal: or hands back last frame's, when the elements hash the same
    /// and the item UVs they read are unchanged.
    pub(super) fn build(
        &mut self,
        elements: &[MenuElement],
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
    ) -> MenuMesh {
        let key = mesh_key(elements, self.mc_glyph_map.as_ref().map(|gm| gm.id));
        if let Some(key) = key
            && let Some(mesh) =
                self.mesh_cache
                    .reuse(key, item_atlas_uvs, &mut self.drawn_inline_objects)
        {
            return mesh;
        }
        let rng_before = self.obfuscation_rng.seed;
        let built = self.build_mesh(elements, item_atlas_uvs);
        self.mesh_cache.built(built.vertices.len());
        for (object_key, object) in &built.drawn_objects {
            if !self.drawn_inline_objects.contains_key(object_key) {
                self.drawn_inline_objects
                    .insert(object_key.clone(), object.clone());
            }
        }
        // Obfuscated glyphs are drawn at random each time, so a mesh that
        // drew one is good for this frame only.
        match key.filter(|_| self.obfuscation_rng.seed == rng_before) {
            Some(key) => self.mesh_cache.store(key, built),
            None => MenuMesh::once(built.vertices, built.ops),
        }
    }

    fn build_mesh(
        &mut self,
        elements: &[MenuElement],
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
    ) -> BuiltMesh {
        // Eternal: a recycled buffer, sized from recent meshes.
        let mut vertices: Vec<Vertex> = self.mesh_cache.vertex_buffer(elements.len());
        // Separate from `self.drawn_inline_objects` so a cached mesh knows
        // the objects it draws.
        let mut drawn_objects = std::collections::HashMap::new();
        let mut item_lookups: Vec<(String, Option<[f32; 4]>)> = Vec::new();
        let mut deferred_tooltips: Vec<&MenuElement> = Vec::new();
        let mut draw_ops: Vec<DrawOp> = Vec::new();
        let mut scissor_stack: Vec<[f32; 4]> = Vec::new();
        let mut cmd_start: u32 = 0;
        let mut cur_blend = OverlayBlend::Over;
        let mut obfuscation_rng = self.obfuscation_rng;

        for elem in elements {
            if matches!(
                elem,
                MenuElement::Tooltip { .. }
                    | MenuElement::TooltipLines { .. }
                    | MenuElement::BundleTooltip { .. }
                    | MenuElement::ShulkerTooltip { .. }
            ) {
                deferred_tooltips.push(elem);
                continue;
            }
            if matches!(
                elem,
                MenuElement::ScissorPush { .. } | MenuElement::ScissorPop
            ) {
                flush_draw_op(
                    &mut draw_ops,
                    &mut cmd_start,
                    vertices.len() as u32,
                    scissor_stack.last().copied(),
                    cur_blend,
                );
                if let MenuElement::ScissorPush { x, y, w, h } = elem {
                    // Nested regions clip to the intersection with the
                    // enclosing one.
                    let rect = match scissor_stack.last() {
                        Some(outer) => {
                            let x0 = x.max(outer[0]);
                            let y0 = y.max(outer[1]);
                            let x1 = (x + w).min(outer[0] + outer[2]);
                            let y1 = (y + h).min(outer[1] + outer[3]);
                            [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
                        }
                        None => [*x, *y, *w, *h],
                    };
                    scissor_stack.push(rect);
                } else {
                    scissor_stack.pop();
                }
                continue;
            }
            // An element with another blend needs its own pipeline, so it
            // splits the batch the same way a scissor change does.
            let blend = OverlayBlend::of(elem);
            if blend != cur_blend {
                flush_draw_op(
                    &mut draw_ops,
                    &mut cmd_start,
                    vertices.len() as u32,
                    scissor_stack.last().copied(),
                    cur_blend,
                );
                cur_blend = blend;
            }
            match elem {
                MenuElement::Rect {
                    x,
                    y,
                    w,
                    h,
                    corner_radius,
                    color,
                } => {
                    push_rect(&mut vertices, *x, *y, *w, *h, *corner_radius, *color);
                }
                MenuElement::Text {
                    x,
                    y,
                    text,
                    scale,
                    color,
                    centered,
                } => {
                    let start_x = if *centered {
                        *x - self.mc_text_width(text, *scale) / 2.0
                    } else {
                        *x
                    };
                    let span = TextSpan::new(text.clone(), *color);
                    self.push_text_into(
                        &mut drawn_objects,
                        &mut vertices,
                        &[span],
                        McTextDraw {
                            x: start_x,
                            y: *y,
                            scale: *scale,
                            drop_shadow: true,
                        },
                        &mut obfuscation_rng,
                    );
                }
                MenuElement::TextFlat {
                    x,
                    y,
                    text,
                    scale,
                    color,
                } => {
                    let span = TextSpan::new(text.clone(), *color);
                    self.push_text_into(
                        &mut drawn_objects,
                        &mut vertices,
                        &[span],
                        McTextDraw {
                            x: *x,
                            y: *y,
                            scale: *scale,
                            drop_shadow: false,
                        },
                        &mut obfuscation_rng,
                    );
                }
                MenuElement::TextSpans {
                    x,
                    y,
                    spans,
                    scale,
                    centered,
                } => {
                    let start_x = if *centered {
                        *x - self.spans_width(spans, *scale) / 2.0
                    } else {
                        *x
                    };
                    self.push_text_into(
                        &mut drawn_objects,
                        &mut vertices,
                        spans,
                        McTextDraw {
                            x: start_x,
                            y: *y,
                            scale: *scale,
                            drop_shadow: true,
                        },
                        &mut obfuscation_rng,
                    );
                }
                MenuElement::Icon {
                    x,
                    y,
                    icon,
                    scale,
                    color,
                } => {
                    push_icon_glyph(&mut vertices, &self.atlas, *x, *y, *icon, *scale, *color);
                }
                MenuElement::Image {
                    x,
                    y,
                    w,
                    h,
                    sprite,
                    tint,
                }
                | MenuElement::ImageInvert {
                    x,
                    y,
                    w,
                    h,
                    sprite,
                    tint,
                } => {
                    if let Some(region) = self.sprite_atlas.regions.get(sprite) {
                        push_textured_quad(&mut vertices, *x, *y, *w, *h, region, *tint, 2.0);
                    }
                }
                MenuElement::SubImage {
                    x,
                    y,
                    w,
                    h,
                    sprite,
                    src_rect,
                    tint,
                } => {
                    if let Some(region) = self.sprite_atlas.regions.get(sprite) {
                        let u_span = region.u1 - region.u0;
                        let v_span = region.v1 - region.v0;
                        let sub = SpriteRegion {
                            u0: region.u0 + src_rect[0] * u_span,
                            v0: region.v0 + src_rect[1] * v_span,
                            u1: region.u0 + src_rect[2] * u_span,
                            v1: region.v0 + src_rect[3] * v_span,
                            src_w: region.src_w * (src_rect[2] - src_rect[0]),
                            src_h: region.src_h * (src_rect[3] - src_rect[1]),
                            nine_slice_border: 0.0,
                        };
                        push_textured_quad(&mut vertices, *x, *y, *w, *h, &sub, *tint, 2.0);
                    }
                }
                MenuElement::NineSlice {
                    x,
                    y,
                    w,
                    h,
                    sprite,
                    border,
                    tint,
                } => {
                    if let Some(region) = self.sprite_atlas.regions.get(sprite) {
                        push_nine_slice(&mut vertices, *x, *y, *w, *h, region, *border, *tint);
                    }
                }
                MenuElement::TiledImage {
                    x,
                    y,
                    w,
                    h,
                    sprite,
                    tile_size,
                    tint,
                } => {
                    if let Some(region) = self.sprite_atlas.regions.get(sprite) {
                        let tiles_x = (*w / *tile_size).ceil() as u32;
                        let tiles_y = (*h / *tile_size).ceil() as u32;
                        for ty in 0..tiles_y {
                            for tx in 0..tiles_x {
                                let qx = *x + tx as f32 * *tile_size;
                                let qy = *y + ty as f32 * *tile_size;
                                let qw = (*tile_size).min(*x + *w - qx);
                                let qh = (*tile_size).min(*y + *h - qy);
                                let u_frac = qw / *tile_size;
                                let v_frac = qh / *tile_size;
                                let clipped = SpriteRegion {
                                    u0: region.u0,
                                    v0: region.v0,
                                    u1: region.u0 + (region.u1 - region.u0) * u_frac,
                                    v1: region.v0 + (region.v1 - region.v0) * v_frac,
                                    src_w: region.src_w,
                                    src_h: region.src_h,
                                    nine_slice_border: region.nine_slice_border,
                                };
                                push_textured_quad(
                                    &mut vertices,
                                    qx,
                                    qy,
                                    qw,
                                    qh,
                                    &clipped,
                                    *tint,
                                    2.0,
                                );
                            }
                        }
                    }
                }
                MenuElement::ItemIcon {
                    x,
                    y,
                    w,
                    h,
                    item_name,
                    item_tints,
                    tint,
                    ..
                } => {
                    let atlas_key = item_icon_atlas_key(item_name, item_tints);
                    let found = item_atlas_uvs.get(&atlas_key).copied();
                    item_lookups.push((atlas_key, found));
                    if let Some(uv) = &found {
                        // Eternal: an icon baked over the slots around its own.
                        let (x, y, w, h) = spread_icon(uv, *x, *y, *w, *h);
                        push_quad(
                            &mut vertices,
                            x,
                            y,
                            w,
                            h,
                            uv[0],
                            uv[1],
                            uv[2],
                            uv[3],
                            *tint,
                            3.0,
                            [0.0, 0.0],
                            0.0,
                        );
                    }
                }
                MenuElement::McText {
                    x,
                    y,
                    spans,
                    scale,
                    centered,
                    shadow,
                } => {
                    let start_x = if *centered {
                        *x - self.spans_width(spans, *scale) / 2.0
                    } else {
                        *x
                    };
                    self.push_text_into(
                        &mut drawn_objects,
                        &mut vertices,
                        spans,
                        McTextDraw {
                            x: start_x,
                            y: *y,
                            scale: *scale,
                            drop_shadow: *shadow,
                        },
                        &mut obfuscation_rng,
                    );
                }
                MenuElement::McTextRotated {
                    x,
                    y,
                    pivot,
                    rotation,
                    spans,
                    scale,
                    shadow,
                } => {
                    let start = vertices.len();
                    self.push_text_into(
                        &mut drawn_objects,
                        &mut vertices,
                        spans,
                        McTextDraw {
                            x: *x,
                            y: *y,
                            scale: *scale,
                            drop_shadow: *shadow,
                        },
                        &mut obfuscation_rng,
                    );
                    rotate_verts(&mut vertices[start..], *pivot, *rotation);
                }
                MenuElement::GradientRect {
                    x,
                    y,
                    w,
                    h,
                    corner_radius,
                    color_top,
                    color_bottom,
                } => {
                    push_gradient_rect(
                        &mut vertices,
                        *x,
                        *y,
                        *w,
                        *h,
                        *corner_radius,
                        *color_top,
                        *color_bottom,
                    );
                }
                MenuElement::FrostedRect {
                    x,
                    y,
                    w,
                    h,
                    corner_radius,
                    tint,
                } => {
                    push_quad(
                        &mut vertices,
                        *x,
                        *y,
                        *w,
                        *h,
                        0.0,
                        0.0,
                        1.0,
                        1.0,
                        *tint,
                        5.0,
                        [*w, *h],
                        *corner_radius,
                    );
                }
                MenuElement::Favicon {
                    x,
                    y,
                    size,
                    address,
                } => {
                    push_atlas_image(
                        &mut vertices,
                        &self.favicon_regions,
                        &self.sprite_atlas,
                        address,
                        SpriteId::UnknownServer,
                        *x,
                        *y,
                        *size,
                        [1.0, 1.0, 1.0, 1.0],
                    );
                }
                MenuElement::SkinFace {
                    x,
                    y,
                    size,
                    uuid,
                    tint,
                } => {
                    push_atlas_image(
                        &mut vertices,
                        &self.favicon_regions,
                        &self.sprite_atlas,
                        uuid,
                        SpriteId::DefaultHead(
                            default_skin::for_profile(uuid.parse().ok(), None) as u8
                        ),
                        *x,
                        *y,
                        *size,
                        *tint,
                    );
                }
                MenuElement::Vignette {
                    w,
                    h,
                    brightness,
                    warning,
                } => {
                    // Clamps and colour mirror vanilla `Hud.extractVignette`:
                    // nearing the border takes red out of what the vignette
                    // subtracts and adds green and blue, so the edges redden.
                    let b = brightness.clamp(0.0, 1.0);
                    let warning = warning.clamp(0.0, 1.0);
                    let red = b * (1.0 - warning);
                    let green_blue = b + (1.0 - b) * warning;
                    let color = [red, green_blue, green_blue, 1.0];
                    push_fullscreen_quad(
                        &mut vertices,
                        *w,
                        *h,
                        self.overlay_uvs.vignette,
                        color,
                        8.0,
                    );
                }
                MenuElement::CreditsVignette { w, h } => {
                    push_fullscreen_quad(
                        &mut vertices,
                        *w,
                        *h,
                        self.overlay_uvs.credits_vignette,
                        [1.0; 4],
                        8.0,
                    );
                }
                MenuElement::CameraTexture {
                    which,
                    x,
                    y,
                    w,
                    h,
                    alpha,
                } => {
                    let uv = match which {
                        CameraTexture::PowderSnowOutline => self.overlay_uvs.powder_snow,
                        CameraTexture::SpyglassScope => self.overlay_uvs.spyglass,
                        CameraTexture::Nausea => self.overlay_uvs.nausea,
                    };
                    let [u0, v0, u1, v1] = uv;
                    push_quad(
                        &mut vertices,
                        *x,
                        *y,
                        *w,
                        *h,
                        u0,
                        v0,
                        u1,
                        v1,
                        match which {
                            // `extractConfusionOverlay`'s tint, drawn with
                            // alpha rather than vanilla's additive blend.
                            CameraTexture::Nausea => [0.5, 1.0, 0.5, *alpha],
                            _ => [1.0, 1.0, 1.0, *alpha],
                        },
                        7.0,
                        [0.0, 0.0],
                        0.0,
                    );
                }
                MenuElement::PumpkinOverlay { w, h } => {
                    push_fullscreen_quad(
                        &mut vertices,
                        *w,
                        *h,
                        self.overlay_uvs.pumpkin,
                        [1.0; 4],
                        7.0,
                    );
                }
                MenuElement::UnderwaterOverlay {
                    w,
                    h,
                    u0,
                    v0,
                    brightness,
                } => {
                    // Vanilla submitWater UVs: U decreases rightward, V
                    // increases downward.
                    push_fullscreen_quad(
                        &mut vertices,
                        *w,
                        *h,
                        [*u0 + 4.0, *v0, *u0, *v0 + 4.0],
                        [*brightness, *brightness, *brightness, 0.1],
                        9.0,
                    );
                }
                MenuElement::SleepOverlay { w, h, amount } => {
                    // Vanilla fills 0x101020 at (int)(220 * amount) alpha.
                    let a = (220.0 * amount).floor() / 255.0;
                    let [r, g, b] = [16.0f32, 16.0, 32.0].map(|c| c / 255.0 * a);
                    push_fullscreen_quad(&mut vertices, *w, *h, [0.0; 4], [r, g, b, a], 10.0);
                }
                _ => {}
            }
        }

        // Deferred tooltips always draw with the normal pipeline.
        if cur_blend != OverlayBlend::Over {
            flush_draw_op(
                &mut draw_ops,
                &mut cmd_start,
                vertices.len() as u32,
                scissor_stack.last().copied(),
                cur_blend,
            );
            cur_blend = OverlayBlend::Over;
        }

        for elem in &deferred_tooltips {
            if let MenuElement::BundleTooltip {
                x,
                y,
                title,
                items,
                item_icons,
                selected,
                weight,
                footer,
                scale,
                screen_w,
                screen_h,
            } = elem
            {
                let draw = McTooltipDraw {
                    x: *x,
                    y: *y,
                    scale: *scale,
                    screen_w: *screen_w,
                    screen_h: *screen_h,
                    widget: None,
                    scrollable: true,
                };
                self.push_bundle_tooltip(
                    &mut vertices,
                    &mut drawn_objects,
                    &mut obfuscation_rng,
                    item_atlas_uvs,
                    draw,
                    BundleImage {
                        title,
                        items,
                        item_icons,
                        selected: *selected,
                        weight: *weight,
                        footer,
                    },
                );
                continue;
            }
            // Eternal: the shulker box's contents.
            if let MenuElement::ShulkerTooltip {
                x,
                y,
                title,
                items,
                item_icons,
                tint,
                footer,
                scale,
                screen_w,
                screen_h,
            } = elem
            {
                let draw = McTooltipDraw {
                    x: *x,
                    y: *y,
                    scale: *scale,
                    screen_w: *screen_w,
                    screen_h: *screen_h,
                    widget: None,
                    scrollable: true,
                };
                self.push_shulker_tooltip(
                    &mut vertices,
                    &mut drawn_objects,
                    &mut obfuscation_rng,
                    item_atlas_uvs,
                    draw,
                    ShulkerImage {
                        title,
                        items,
                        item_icons,
                        tint: *tint,
                        footer,
                    },
                );
                continue;
            }
            let (MenuElement::Tooltip {
                x,
                y,
                scale,
                screen_w,
                screen_h,
                ..
            }
            | MenuElement::TooltipLines {
                x,
                y,
                scale,
                screen_w,
                screen_h,
                ..
            }) = elem
            else {
                continue;
            };
            let draw = McTooltipDraw {
                x: *x,
                y: *y,
                scale: *scale,
                screen_w: *screen_w,
                screen_h: *screen_h,
                widget: match elem {
                    MenuElement::Tooltip { widget, .. } => *widget,
                    _ => None,
                },
                scrollable: true,
            };
            // A plain-text tooltip wraps to its own lines first.
            let wrapped;
            let lines = match elem {
                MenuElement::Tooltip { text, .. } => {
                    wrapped = self
                        .wrap_tooltip_text(text, draw.scale, (draw.screen_w * 0.4).max(100.0))
                        .into_iter()
                        .map(|line| TooltipLine::new(line, [1.0; 4]))
                        .collect::<Vec<_>>();
                    &wrapped
                }
                MenuElement::TooltipLines { lines, .. } => lines,
                _ => continue,
            };
            self.push_tooltip(
                &mut vertices,
                &mut drawn_objects,
                &mut obfuscation_rng,
                draw,
                lines,
            );
        }

        self.obfuscation_rng = obfuscation_rng;

        flush_draw_op(
            &mut draw_ops,
            &mut cmd_start,
            vertices.len() as u32,
            scissor_stack.last().copied(),
            cur_blend,
        );

        BuiltMesh {
            vertices,
            ops: draw_ops,
            item_lookups,
            drawn_objects,
        }
    }

    pub fn text_width(&self, text: &str, scale: f32) -> f32 {
        self.mc_text_width(text, scale)
    }

    pub fn mc_text_width(&self, text: &str, scale: f32) -> f32 {
        self.text_width_in(text, scale, None)
    }

    /// Text width in the SGA (`minecraft:alt`) glyphs.
    pub fn mc_text_width_sga(&self, text: &str, scale: f32) -> f32 {
        self.text_width_in(text, scale, Some("minecraft:alt"))
    }

    pub(super) fn text_width_in(&self, text: &str, scale: f32, font: Option<&str>) -> f32 {
        let Some(ref gm) = self.mc_glyph_map else {
            return plain_text_width(&self.atlas, text, scale);
        };
        if text.contains(PREFIX_CODE) {
            let mut span = TextSpan::new(text.to_owned(), [1.0; 4]);
            span.font = font.map(str::to_owned);
            return self.spans_width(&[span], scale);
        }
        (run_advance(gm, text, font, false, false) * scale / gm.cell_h as f32).ceil()
    }

    /// Width of a multi-span line, honoring each span's font, bold and inline
    /// objects.
    pub fn spans_width(&self, spans: &[TextSpan], scale: f32) -> f32 {
        let Some(ref gm) = self.mc_glyph_map else {
            return 0.0;
        };
        let raw: f32 = font_spans(spans)
            .iter()
            .map(|s| {
                run_advance(
                    gm,
                    &s.text,
                    s.font.as_deref(),
                    s.bold,
                    s.inline_object.is_some(),
                )
            })
            .sum();
        (raw * scale / gm.cell_h as f32).ceil()
    }

    /// Greedy word-wrap of a plain tooltip string to `max_w`.
    pub(super) fn wrap_tooltip_text(&self, text: &str, scale: f32, max_w: f32) -> Vec<String> {
        let space_w = self.mc_text_width(" ", scale);
        let mut lines: Vec<String> = Vec::new();
        let mut current = String::new();
        for word in text.split_whitespace() {
            let word_w = self.mc_text_width(word, scale);
            let test_w = if current.is_empty() {
                word_w
            } else {
                self.mc_text_width(&current, scale) + space_w + word_w
            };
            if !current.is_empty() && test_w > max_w {
                lines.push(std::mem::take(&mut current));
                current = word.to_owned();
            } else {
                if !current.is_empty() {
                    current.push(' ');
                }
                current.push_str(word);
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
        lines
    }

    /// `GuiGraphicsExtractor.tooltip`, which draws nothing when it has no
    /// lines.
    pub(super) fn push_tooltip(
        &self,
        vertices: &mut Vec<Vertex>,
        drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
        obfuscation_rng: &mut ObfuscationRng,
        draw: McTooltipDraw,
        lines: &[TooltipLine],
    ) {
        let Some(gm) = &self.mc_glyph_map else {
            return;
        };
        if lines.is_empty() {
            return;
        }
        let scale = draw.scale;
        let px = scale / gm.cell_h as f32;
        let line_widths: Vec<f32> = lines
            .iter()
            .map(|line| self.spans_width(&line.spans, scale))
            .collect();
        let content_w = line_widths.iter().copied().fold(0.0f32, f32::max);
        let line_h = scale + 2.0 * px;
        let content_h = if lines.len() == 1 {
            scale
        } else {
            lines.len() as f32 * line_h
        };
        // Eternal: scrollable when taller than the screen.
        let sig = crate::renderer::tooltip_scroll::signature(
            lines
                .iter()
                .flat_map(|line| line.spans.iter().map(|span| span.text.as_str())),
        );
        let layout = scrolled_tooltip_box(draw, px, (content_w, content_h), sig);
        self.push_tooltip_frame(vertices, layout.bg, px);

        for (i, (line, line_w)) in lines.iter().zip(&line_widths).enumerate() {
            let line_x = if line.right_align {
                layout.text_x + content_w - line_w
            } else {
                layout.text_x
            };
            self.push_text_into(
                drawn_objects,
                vertices,
                &line.spans,
                McTextDraw {
                    x: line_x,
                    y: tooltip_line_y(layout.text_y, i, line_h, px),
                    scale,
                    drop_shadow: true,
                },
                obfuscation_rng,
            );
        }
    }

    /// `TooltipRenderUtil`'s background and frame over `bg`; 9 and 10 are the
    /// two sprites' own `.mcmeta` nine-slice borders.
    pub(super) fn push_tooltip_frame(
        &self,
        vertices: &mut Vec<Vertex>,
        [x, y, w, h]: [f32; 4],
        px: f32,
    ) {
        let white = [1.0f32; 4];
        if let Some(bg) = self.sprite_atlas.regions.get(&SpriteId::TooltipBackground) {
            push_nine_slice(vertices, x, y, w, h, bg, 9.0 * px, white);
        }
        if let Some(frame) = self.sprite_atlas.regions.get(&SpriteId::TooltipFrame) {
            push_nine_slice(vertices, x, y, w, h, frame, 10.0 * px, white);
        }
    }

    /// `GuiGraphicsExtractor.tooltip` over the bundle's name and its
    /// `ClientBundleTooltip`, all laid out in whole gui units.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_bundle_tooltip(
        &self,
        vertices: &mut Vec<Vertex>,
        drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
        obfuscation_rng: &mut ObfuscationRng,
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
        draw: McTooltipDraw,
        image: BundleImage<'_>,
    ) {
        let Some(gm) = &self.mc_glyph_map else {
            return;
        };
        let scale = draw.scale;
        let px = scale / gm.cell_h as f32;
        let gui_width = |width: f32| (width / px).round() as i32;
        let white = [1.0f32; 4];
        let text = |vertices: &mut Vec<Vertex>,
                    drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
                    obfuscation_rng: &mut ObfuscationRng,
                    spans: &[TextSpan],
                    x: f32,
                    y: f32| {
            self.push_text_into(
                drawn_objects,
                vertices,
                spans,
                McTextDraw {
                    x,
                    y,
                    scale,
                    drop_shadow: true,
                },
                obfuscation_rng,
            );
        };

        let items = image.items;
        let rows = items.len().min(12).div_ceil(4) as i32;
        let empty_lines = if items.is_empty() {
            let description =
                eternal_text::lang::translate("item.minecraft.bundle.empty.description")
                    .unwrap_or("Can hold a mixed stack of items");
            self.wrap_tooltip_text(description, scale, 96.0 * px)
        } else {
            Vec::new()
        };
        // `getHeight`: the grid or the wrapped description, then the bar.
        let body_h = if items.is_empty() {
            empty_lines.len() as i32 * 9
        } else {
            rows * 24
        };
        // The name line is 10 tall and the image follows a 2px first-line gap;
        // each line after the image is 10 more.
        let footer_w = image
            .footer
            .iter()
            .map(|line| gui_width(self.spans_width(&line.spans, scale)));
        let w = footer_w
            .fold(gui_width(self.spans_width(image.title, scale)), i32::max)
            .max(96);
        let image_h = body_h + 21;
        let h = 10 + image_h + 10 * image.footer.len() as i32;
        let sig = crate::renderer::tooltip_scroll::signature(
            image
                .title
                .iter()
                .chain(image.footer.iter().flat_map(|line| line.spans.iter()))
                .map(|span| span.text.as_str()),
        );
        let layout = scrolled_tooltip_box(draw, px, (w as f32 * px, h as f32 * px), sig);
        self.push_tooltip_frame(vertices, layout.bg, px);
        text(
            vertices,
            drawn_objects,
            obfuscation_rng,
            image.title,
            layout.text_x,
            layout.text_y,
        );

        // `getContentXOffset`.
        let left = layout.text_x + ((w - 96) / 2) as f32 * px;
        let top = layout.text_y + 12.0 * px;
        let centered = |label: &str, center_x: f32| {
            center_x - (gui_width(self.mc_text_width(label, scale)) / 2) as f32 * px
        };
        let sprite = |vertices: &mut Vec<Vertex>, id: SpriteId, x: f32, y: f32, size: f32| {
            if let Some(region) = self.sprite_atlas.regions.get(&id) {
                push_quad(
                    vertices,
                    x,
                    y,
                    size,
                    size,
                    region.u0,
                    region.v0,
                    region.u1,
                    region.v1,
                    white,
                    2.0,
                    [0.0, 0.0],
                    0.0,
                );
            }
        };

        if items.is_empty() {
            let grey = [0.6667, 0.6667, 0.6667, 1.0];
            for (i, line) in empty_lines.iter().enumerate() {
                let spans = [TextSpan::new(line.clone(), grey)];
                text(
                    vertices,
                    drawn_objects,
                    obfuscation_rng,
                    &spans,
                    left,
                    top + (i as i32 * 9) as f32 * px,
                );
            }
        } else {
            let shown_items = &items[..eternal_game::player::bundle::shown_count(items.len())];
            let mut slot_number = 1;
            for row in 1..=rows {
                for col in 1..=4 {
                    let x = left + (96 - col * 24) as f32 * px;
                    let y = top + ((rows - row) * 24) as f32 * px;
                    if items.len() > 12 && col == 1 && row == 1 {
                        let hidden: i32 =
                            items[shown_items.len()..].iter().map(|s| s.count()).sum();
                        let label = format!("+{hidden}");
                        let label_x = centered(&label, x + 12.0 * px);
                        let spans = [TextSpan::new(label, white)];
                        text(
                            vertices,
                            drawn_objects,
                            obfuscation_rng,
                            &spans,
                            label_x,
                            y + 10.0 * px,
                        );
                        continue;
                    }
                    if slot_number > shown_items.len() {
                        continue;
                    }
                    let visual = shown_items.len() - slot_number;
                    let highlighted = visual as i32 == image.selected;
                    let back = if highlighted {
                        SpriteId::BundleSlotHighlightBack
                    } else {
                        SpriteId::BundleSlotBackground
                    };
                    sprite(vertices, back, x, y, 24.0 * px);
                    if let pomme_item::ItemStack::Present(data) = &shown_items[visual] {
                        self.push_tooltip_item(
                            vertices,
                            drawn_objects,
                            obfuscation_rng,
                            item_atlas_uvs,
                            data,
                            image.item_icons.get(visual),
                            (x + 4.0 * px, y + 4.0 * px),
                            scale,
                            px,
                        );
                    }
                    if highlighted {
                        sprite(
                            vertices,
                            SpriteId::BundleSlotHighlightFront,
                            x,
                            y,
                            24.0 * px,
                        );
                    }
                    slot_number += 1;
                }
            }
            if let Some(pomme_item::ItemStack::Present(data)) = usize::try_from(image.selected)
                .ok()
                .and_then(|i| items.get(i))
            {
                // `extractSelectedItemTooltip`: its own tooltip, centred above.
                let name = eternal_game::item_display::styled_hover_name(data);
                let center = gui_width(layout.text_x) + w / 2 - 12;
                let anchor = center - gui_width(self.spans_width(&name, scale)) / 2;
                self.push_tooltip(
                    vertices,
                    drawn_objects,
                    obfuscation_rng,
                    McTooltipDraw {
                        x: anchor as f32 * px,
                        y: top - 15.0 * px,
                        scrollable: false,
                        ..draw
                    },
                    &[TooltipLine::from_spans(name)],
                );
            }
        }

        // `extractProgressbar`.
        let bar_y = top + (body_h + 4) as f32 * px;
        let fill = image.weight.mul_and_truncate(94).clamp(0, 94) as f32;
        let fill_id = if image.weight.is_full() {
            SpriteId::BundleProgressFull
        } else {
            SpriteId::BundleProgressFill
        };
        if fill > 0.0
            && let Some(region) = self.sprite_atlas.regions.get(&fill_id)
        {
            push_nine_slice(
                vertices,
                left + px,
                bar_y,
                fill * px,
                13.0 * px,
                region,
                2.0 * px,
                white,
            );
        }
        if let Some(region) = self
            .sprite_atlas
            .regions
            .get(&SpriteId::BundleProgressBorder)
        {
            push_nine_slice(
                vertices,
                left,
                bar_y,
                96.0 * px,
                13.0 * px,
                region,
                2.0 * px,
                white,
            );
        }
        let label = if image.weight.0 == 0 {
            eternal_text::lang::translate("item.minecraft.bundle.empty")
        } else if image.weight.is_full() {
            eternal_text::lang::translate("item.minecraft.bundle.full")
        } else {
            None
        };
        if let Some(label) = label {
            let label_x = centered(label, left + 48.0 * px);
            let spans = [TextSpan::new(label.to_owned(), white)];
            text(
                vertices,
                drawn_objects,
                obfuscation_rng,
                &spans,
                label_x,
                bar_y + 3.0 * px,
            );
        }
        for (i, line) in image.footer.iter().enumerate() {
            let y = top + (image_h + 10 * i as i32) as f32 * px;
            text(
                vertices,
                drawn_objects,
                obfuscation_rng,
                &line.spans,
                layout.text_x,
                y,
            );
        }
    }

    /// Eternal: a shulker box's name over its 9x3 grid, then the rest of its
    /// lines. The grid sits on a panel in the box's colour, subtle enough to
    /// leave the vanilla tooltip look alone.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_shulker_tooltip(
        &self,
        vertices: &mut Vec<Vertex>,
        drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
        obfuscation_rng: &mut ObfuscationRng,
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
        draw: McTooltipDraw,
        image: ShulkerImage<'_>,
    ) {
        use crate::renderer::gui::{SHULKER_COLUMNS as COLUMNS, SHULKER_ROWS as ROWS};
        let Some(gm) = &self.mc_glyph_map else {
            return;
        };
        let scale = draw.scale;
        let px = scale / gm.cell_h as f32;
        let gui_width = |width: f32| (width / px).round() as i32;
        let grid_w = COLUMNS as i32 * 18;
        let grid_h = ROWS as i32 * 18;
        let footer_w = image
            .footer
            .iter()
            .map(|line| gui_width(self.spans_width(&line.spans, scale)));
        let w = footer_w
            .fold(gui_width(self.spans_width(image.title, scale)), i32::max)
            .max(grid_w);
        // The name is 10 tall, a 2px gap, the grid, then 4px before any
        // further line.
        let footer_h = if image.footer.is_empty() {
            0
        } else {
            4 + 10 * image.footer.len() as i32
        };
        let h = 12 + grid_h + footer_h;
        let sig = crate::renderer::tooltip_scroll::signature(
            image
                .title
                .iter()
                .chain(image.footer.iter().flat_map(|line| line.spans.iter()))
                .map(|span| span.text.as_str()),
        ) ^ image
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| (i as u64 + 1) * (item.count() as u64 + 7))
            .sum::<u64>();
        let layout = scrolled_tooltip_box(draw, px, (w as f32 * px, h as f32 * px), sig);
        self.push_tooltip_frame(vertices, layout.bg, px);
        self.push_text_into(
            drawn_objects,
            vertices,
            image.title,
            McTextDraw {
                x: layout.text_x,
                y: layout.text_y,
                scale,
                drop_shadow: true,
            },
            obfuscation_rng,
        );

        let left = layout.text_x + ((w - grid_w) / 2) as f32 * px;
        let top = layout.text_y + 12.0 * px;
        let [r, g, b] = image.tint;
        // The panel, then each slot as a darker well with vanilla's inset
        // edges, all faintly the box's colour.
        push_rect(
            vertices,
            left,
            top,
            grid_w as f32 * px,
            grid_h as f32 * px,
            0.0,
            [r, g, b, 0.22],
        );
        for (index, item) in image.items.iter().enumerate() {
            let col = (index % COLUMNS) as f32;
            let row = (index / COLUMNS) as f32;
            let x = left + col * 18.0 * px;
            let y = top + row * 18.0 * px;
            let size = 18.0 * px;
            push_rect(vertices, x, y, size, size, 0.0, [0.0, 0.0, 0.0, 0.38]);
            push_rect(vertices, x, y, size, px, 0.0, [0.0, 0.0, 0.0, 0.30]);
            push_rect(vertices, x, y, px, size, 0.0, [0.0, 0.0, 0.0, 0.30]);
            push_rect(vertices, x, y + size - px, size, px, 0.0, [r, g, b, 0.20]);
            push_rect(vertices, x + size - px, y, px, size, 0.0, [r, g, b, 0.20]);
            if let pomme_item::ItemStack::Present(data) = item {
                self.push_tooltip_item(
                    vertices,
                    drawn_objects,
                    obfuscation_rng,
                    item_atlas_uvs,
                    data,
                    image.item_icons.get(index),
                    (x + px, y + px),
                    scale,
                    px,
                );
            }
        }
        for (i, line) in image.footer.iter().enumerate() {
            self.push_text_into(
                drawn_objects,
                vertices,
                &line.spans,
                McTextDraw {
                    x: layout.text_x,
                    y: top + (grid_h + 4 + 10 * i as i32) as f32 * px,
                    scale,
                    drop_shadow: true,
                },
                obfuscation_rng,
            );
        }
    }

    /// `GuiGraphicsExtractor.item` plus `itemDecorations` at `(x, y)`: the
    /// icon, then the stack's bar and count.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_tooltip_item(
        &self,
        vertices: &mut Vec<Vertex>,
        drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
        obfuscation_rng: &mut ObfuscationRng,
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
        data: &pomme_item::ItemStackData,
        icon: Option<&ItemIcon>,
        (x, y): (f32, f32),
        scale: f32,
        px: f32,
    ) {
        if let Some(uv) =
            icon.and_then(|(model, tints)| item_atlas_uvs.get(&item_icon_atlas_key(model, tints)))
        {
            let (x, y, w, h) = spread_icon(uv, x, y, 16.0 * px, 16.0 * px); // Eternal
            push_quad(
                vertices,
                x,
                y,
                w,
                h,
                uv[0],
                uv[1],
                uv[2],
                uv[3],
                [1.0; 4],
                3.0,
                [0.0, 0.0],
                0.0,
            );
        }
        // TODO: the cooldown overlay, as in `common::push_item_icon`.
        if let Some((width, color)) = eternal_game::item_display::item_bar(data) {
            push_rect(
                vertices,
                x + 2.0 * px,
                y + 13.0 * px,
                13.0 * px,
                2.0 * px,
                0.0,
                [0.0, 0.0, 0.0, 1.0],
            );
            push_rect(
                vertices,
                x + 2.0 * px,
                y + 13.0 * px,
                width as f32 * px,
                px,
                0.0,
                color,
            );
        }
        if data.count > 1 {
            let count = data.count.to_string();
            let count_x = x + 17.0 * px - self.mc_text_width(&count, scale);
            self.push_text_into(
                drawn_objects,
                vertices,
                &[TextSpan::new(count, [1.0; 4])],
                McTextDraw {
                    x: count_x,
                    y: y + 9.0 * px,
                    scale,
                    drop_shadow: true,
                },
                obfuscation_rng,
            );
        }
    }

    /// Pushes Minecraft-font text, or Montserrat before any Minecraft font
    /// has loaded (the first-run download screen).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_text_into(
        &self,
        drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
        vertices: &mut Vec<Vertex>,
        spans: &[TextSpan],
        draw: McTextDraw,
        obfuscation_rng: &mut ObfuscationRng,
    ) {
        let spans = &*font_spans(spans);
        if let Some(gm) = &self.mc_glyph_map {
            let sources = McTextSources {
                gm,
                dynamic_regions: &self.favicon_regions,
                sprite_atlas: &self.sprite_atlas,
            };
            push_mc_text(
                vertices,
                sources,
                spans,
                draw,
                obfuscation_rng,
                drawn_objects,
            );
        } else {
            let mut x = draw.x;
            for span in spans {
                x = push_plain_text(
                    vertices,
                    &self.atlas,
                    x,
                    draw.y,
                    &span.text,
                    draw.scale,
                    span.color,
                );
            }
        }
    }

    /// The inline objects drawn since the last call, which the app loads into
    /// the atlas for the next frame.
    pub fn drain_drawn_inline_objects(
        &mut self,
    ) -> std::collections::hash_map::Drain<'_, String, InlineObject> {
        self.drawn_inline_objects.drain()
    }

    /// Points an inline object's key at one of its animation frames, which
    /// were packed under their own keys.
    pub fn set_inline_object_frame(&mut self, key: &str, frame_key: &str) {
        if let Some(region) = self.favicon_regions.get(frame_key).copied()
            && self.favicon_regions.insert(key.to_owned(), region) != Some(region)
        {
            self.mesh_cache.clear();
        }
    }
}
