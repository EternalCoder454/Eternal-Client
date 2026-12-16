//! Quad, rect, gradient, text, icon and nine-slice vertex pushes.

#[allow(unused_imports)]
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn blit_image(
    dst: &mut [u8],
    dst_stride: u32,
    src: &[u8],
    src_stride: u32,
    dx: u32,
    dy: u32,
    w: u32,
    h: u32,
) {
    for py in 0..h {
        for px in 0..w {
            let si = util::rgba_offset(px, py, src_stride);
            let di = util::rgba_offset(dx + px, dy + py, dst_stride);
            if si + 4 <= src.len() && di + 4 <= dst.len() {
                dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
            }
        }
    }
}

/// Draw a quad from the string-keyed image atlas (favicons / friend faces),
/// falling back to a sprite-atlas sprite when the key hasn't loaded yet.
#[allow(clippy::too_many_arguments)]
pub(super) fn push_atlas_image(
    verts: &mut Vec<Vertex>,
    atlas_regions: &std::collections::HashMap<String, [f32; 4]>,
    sprite_atlas: &SpriteAtlas,
    key: &str,
    fallback: SpriteId,
    x: f32,
    y: f32,
    size: f32,
    tint: [f32; 4],
) {
    if let Some([u0, v0, u1, v1]) = atlas_regions.get(key) {
        push_quad(
            verts,
            x,
            y,
            size,
            size,
            *u0,
            *v0,
            *u1,
            *v1,
            tint,
            6.0,
            [size, size],
            0.0,
        );
    } else if let Some(r) = sprite_atlas.regions.get(&fallback) {
        push_quad(
            verts,
            x,
            y,
            size,
            size,
            r.u0,
            r.v0,
            r.u1,
            r.v1,
            tint,
            2.0,
            [size, size],
            0.0,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_quad(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    color: [f32; 4],
    mode: f32,
    rect_size: [f32; 2],
    corner_radius: f32,
) {
    let positions = [
        [x, y],
        [x + w, y],
        [x, y + h],
        [x + w, y],
        [x + w, y + h],
        [x, y + h],
    ];
    let uvs = [[u0, v0], [u1, v0], [u0, v1], [u1, v0], [u1, v1], [u0, v1]];
    for i in 0..6 {
        verts.push(Vertex {
            pos: positions[i],
            uv: uvs[i],
            color,
            mode,
            rect_size,
            corner_radius,
        });
    }
}

pub(super) fn push_fullscreen_quad(
    verts: &mut Vec<Vertex>,
    w: f32,
    h: f32,
    [u0, v0, u1, v1]: [f32; 4],
    color: [f32; 4],
    mode: f32,
) {
    push_quad(
        verts,
        0.0,
        0.0,
        w,
        h,
        u0,
        v0,
        u1,
        v1,
        color,
        mode,
        [0.0, 0.0],
        0.0,
    );
}

pub(super) fn push_rect(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: [f32; 4],
) {
    // `GuiGraphics.fill` is a hard integer quad. Radius 0 must not go through
    // the rounded-rect SDF: that softens every edge and adds a border band,
    // which seams adjacent chat rows and shifts translucent fill opacity.
    let (color, mode) = if radius <= 0.0 {
        (premultiplied(color), 10.0)
    } else {
        (color, 0.0)
    };
    push_quad(
        verts,
        x,
        y,
        w,
        h,
        0.0,
        0.0,
        1.0,
        1.0,
        color,
        mode,
        [w, h],
        radius,
    );
}

/// The premultiplied form mode 10 expects. The rounded-rect mode premultiplies
/// in the shader and converts no gamma, so neither does this.
pub(super) fn premultiplied([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    [r * a, g * a, b * a, a]
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_gradient_rect(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color_top: [f32; 4],
    color_bottom: [f32; 4],
) {
    let positions = [
        [x, y],
        [x + w, y],
        [x, y + h],
        [x + w, y],
        [x + w, y + h],
        [x, y + h],
    ];
    let uvs = [
        [0.0, 0.0],
        [1.0, 0.0],
        [0.0, 1.0],
        [1.0, 0.0],
        [1.0, 1.0],
        [0.0, 1.0],
    ];
    let mut colors = [
        color_top,
        color_top,
        color_bottom,
        color_top,
        color_bottom,
        color_bottom,
    ];
    let mode = if radius <= 0.0 {
        for color in &mut colors {
            *color = premultiplied(*color);
        }
        10.0
    } else {
        0.0
    };
    for i in 0..6 {
        verts.push(Vertex {
            pos: positions[i],
            uv: uvs[i],
            color: colors[i],
            mode,
            rect_size: [w, h],
            corner_radius: radius,
        });
    }
}

/// Montserrat text from `x`; returns where the pen ends.
pub(super) fn push_plain_text(
    verts: &mut Vec<Vertex>,
    atlas: &FontAtlas,
    mut x: f32,
    y: f32,
    text: &str,
    scale: f32,
    color: [f32; 4],
) -> f32 {
    let s = scale / RASTER_PX;
    for g in text.chars().filter_map(|ch| atlas.glyphs.get(&ch)) {
        if g.width_px > 0.0 {
            push_quad(
                verts,
                x + g.left_px * s,
                y + g.top_px * s,
                g.width_px * s,
                g.height_px * s,
                g.u0,
                g.v0,
                g.u1,
                g.v1,
                color,
                1.0,
                [0.0, 0.0],
                0.0,
            );
        }
        x += g.advance_px * s;
    }
    x
}

pub(super) fn plain_text_width(atlas: &FontAtlas, text: &str, scale: f32) -> f32 {
    text.chars()
        .filter_map(|ch| atlas.glyphs.get(&ch))
        .map(|g| g.advance_px * scale / RASTER_PX)
        .sum()
}

pub(super) fn push_icon_glyph(
    verts: &mut Vec<Vertex>,
    atlas: &FontAtlas,
    cx: f32,
    cy: f32,
    icon: char,
    scale: f32,
    color: [f32; 4],
) {
    let Some(g) = atlas.glyphs.get(&icon) else {
        return;
    };
    let s = scale / RASTER_PX;
    let gw = g.width_px * s;
    let gh = g.height_px * s;
    push_quad(
        verts,
        cx - gw / 2.0,
        cy - gh / 2.0,
        gw,
        gh,
        g.u0,
        g.v0,
        g.u1,
        g.v1,
        color,
        1.0,
        [0.0, 0.0],
        0.0,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_textured_quad(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    region: &SpriteRegion,
    tint: [f32; 4],
    mode: f32,
) {
    push_quad(
        verts,
        x,
        y,
        w,
        h,
        region.u0,
        region.v0,
        region.u1,
        region.v1,
        tint,
        mode,
        [0.0, 0.0],
        0.0,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_nine_slice(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    region: &SpriteRegion,
    border: f32,
    tint: [f32; 4],
) {
    let uv_w = region.u1 - region.u0;
    let uv_h = region.v1 - region.v0;
    let tex_border = if region.nine_slice_border > 0.0 {
        region.nine_slice_border
    } else {
        3.0
    };
    let bu = (tex_border / region.src_w) * uv_w;
    let bv = (tex_border / region.src_h) * uv_h;

    // Snap to integer pixels so NEAREST sampling stays inside the region.
    let x0 = x.round();
    let y0 = y.round();
    let x1 = (x + w).round();
    let y1 = (y + h).round();
    let border = border.round().max(0.0);
    let bx = border.min(((x1 - x0) / 2.0).floor());
    let by = border.min(((y1 - y0) / 2.0).floor());
    let xs = [x0, x0 + bx, x1 - bx, x1];
    let ys = [y0, y0 + by, y1 - by, y1];
    let us = [region.u0, region.u0 + bu, region.u1 - bu, region.u1];
    let vs = [region.v0, region.v0 + bv, region.v1 - bv, region.v1];

    for row in 0..3 {
        for col in 0..3 {
            let qx = xs[col];
            let qy = ys[row];
            let qw = xs[col + 1] - xs[col];
            let qh = ys[row + 1] - ys[row];
            if qw <= 0.0 || qh <= 0.0 {
                continue;
            }
            push_quad(
                verts,
                qx,
                qy,
                qw,
                qh,
                us[col],
                vs[row],
                us[col + 1],
                vs[row + 1],
                tint,
                2.0,
                [0.0, 0.0],
                0.0,
            );
        }
    }
}
