//! Eternal: the voice chat HUD, a small microphone icon (talking, muted or
//! deafened) near the hotbar, and a speaker icon over each speaking player.

use eternal_render::renderer::pipelines::menu_overlay::MenuElement;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudState {
    pub muted: bool,
    pub deafened: bool,
    pub talking: bool,
    pub ptt: bool,
}

const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 0.95];
const GREEN: [f32; 4] = [0.35, 0.95, 0.45, 1.0];
const RED: [f32; 4] = [0.95, 0.25, 0.25, 1.0];
const DIM: [f32; 4] = [0.75, 0.75, 0.75, 0.7];

fn rect(out: &mut Vec<MenuElement>, x: f32, y: f32, w: f32, h: f32, r: f32, color: [f32; 4]) {
    out.push(MenuElement::Rect {
        x,
        y,
        w,
        h,
        corner_radius: r,
        color,
    });
}

/// A microphone about 10 by 14 GUI pixels at `(x, y)`, `u` screen pixels
/// per GUI pixel.
pub fn push_mic(out: &mut Vec<MenuElement>, x: f32, y: f32, u: f32, color: [f32; 4]) {
    rect(out, x + 3.0 * u, y, 4.0 * u, 8.0 * u, 2.0 * u, color);
    rect(out, x + 1.0 * u, y + 5.0 * u, u, 3.0 * u, 0.0, color);
    rect(out, x + 8.0 * u, y + 5.0 * u, u, 3.0 * u, 0.0, color);
    rect(out, x + 2.0 * u, y + 8.0 * u, 6.0 * u, u, 0.0, color);
    rect(out, x + 4.5 * u, y + 9.0 * u, u, 3.0 * u, 0.0, color);
    rect(out, x + 2.5 * u, y + 12.0 * u, 5.0 * u, u, 0.0, color);
}

/// The slash drawn over a muted or deafened microphone.
fn push_slash(out: &mut Vec<MenuElement>, x: f32, y: f32, u: f32) {
    for i in 0..12 {
        let t = i as f32;
        rect(
            out,
            x + (1.0 + t * 0.75) * u,
            y + (1.0 + t) * u,
            1.6 * u,
            1.6 * u,
            0.0,
            RED,
        );
    }
}

/// The HUD icon with a short label, bottom left above the chat.
pub fn build(
    out: &mut Vec<MenuElement>,
    state: HudState,
    sh: f32,
    gs: f32,
    width_of: &dyn Fn(&str, f32) -> f32,
) {
    let u = gs;
    let x = 4.0 * u;
    let y = sh - 56.0 * u;
    rect(
        out,
        x - 2.0 * u,
        y - 2.0 * u,
        80.0 * u,
        18.0 * u,
        3.0 * u,
        [0.0, 0.0, 0.0, 0.45],
    );
    let (color, label) = if state.deafened {
        (RED, "Deafened")
    } else if state.muted {
        (RED, "Muted")
    } else if state.talking {
        (GREEN, "Talking")
    } else if state.ptt {
        (DIM, "Push to talk")
    } else {
        (DIM, "Listening")
    };
    push_mic(out, x, y, u, if state.talking { GREEN } else { color });
    if state.muted || state.deafened {
        push_slash(out, x, y, u);
    }
    let scale = eternal_text::text::FONT_SIZE * u;
    let _ = width_of;
    out.push(MenuElement::Text {
        x: x + 13.0 * u,
        y: y + 2.0 * u,
        text: label.to_owned(),
        scale,
        color: WHITE,
        centered: false,
    });
}

/// A small speaker mark centred on `(x, y)`.
pub fn push_speaking(out: &mut Vec<MenuElement>, x: f32, y: f32, u: f32) {
    rect(
        out,
        x - 7.0 * u,
        y - 7.0 * u,
        14.0 * u,
        14.0 * u,
        7.0 * u,
        [0.0, 0.0, 0.0, 0.55],
    );
    rect(
        out,
        x - 3.0 * u,
        y - 4.0 * u,
        3.0 * u,
        8.0 * u,
        1.0 * u,
        GREEN,
    );
    rect(
        out,
        x + 0.5 * u,
        y - 5.5 * u,
        2.0 * u,
        11.0 * u,
        1.0 * u,
        GREEN,
    );
    rect(
        out,
        x + 4.0 * u,
        y - 3.0 * u,
        2.0 * u,
        6.0 * u,
        1.0 * u,
        GREEN,
    );
}

/// Screen position of a world point, `None` behind the camera. `view_rot_proj`
/// is the rotation-only view-projection and `camera` the render position.
pub fn project(
    view_rot_proj: glam::Mat4,
    camera: glam::DVec3,
    point: glam::DVec3,
    sw: f32,
    sh: f32,
) -> Option<(f32, f32)> {
    let clip = view_rot_proj * (point - camera).as_vec3().extend(1.0);
    if clip.w <= 0.01 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if ndc.x.abs() > 1.2 || ndc.y.abs() > 1.2 {
        return None;
    }
    Some(((ndc.x * 0.5 + 0.5) * sw, (0.5 - ndc.y * 0.5) * sh))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_the_point_ahead_to_the_centre() {
        let proj = glam::Mat4::from_cols_array(&[
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, 0.0, 0.0, -0.2, 0.0,
        ]);
        let (x, y) = project(
            proj,
            glam::DVec3::ZERO,
            glam::DVec3::new(0.0, 0.0, -5.0),
            800.0,
            600.0,
        )
        .unwrap();
        assert!((x - 400.0).abs() < 1.0 && (y - 300.0).abs() < 1.0);
        assert!(
            project(
                proj,
                glam::DVec3::ZERO,
                glam::DVec3::new(0.0, 0.0, 5.0),
                800.0,
                600.0
            )
            .is_none()
        );
    }

    #[test]
    fn icon_adds_elements_for_each_state() {
        let mut out = Vec::new();
        let w = |_: &str, _: f32| 10.0;
        build(
            &mut out,
            HudState {
                muted: true,
                deafened: false,
                talking: false,
                ptt: true,
            },
            240.0,
            2.0,
            &w,
        );
        assert!(out.len() > 12);
    }
}
