//! Eternal: vanilla `EntityHitboxDebugRenderer` (F3+B) geometry, as world
//! space line segments the renderer draws: the white bounding box, a point
//! at the entity's position (a marker armor stand's zero-size box shows as
//! that point), the red eye-height slice of a living entity, the blue view
//! line from the eyes, and an ender dragon's part boxes.

use glam::DVec3;
use pomme_registry::builtin::EntityKind;

/// ARGB `-1`, `-65536`, `-16776961` and `colorFromFloat(1, .25, 1, 0)`.
pub const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
pub const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
pub const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
pub const DRAGON_PART: [f32; 4] = [0.25, 1.0, 0.0, 1.0];

/// One world-space line segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub a: DVec3,
    pub b: DVec3,
    pub color: [f32; 4],
}

/// What the renderer needs to know of one entity, at the frame's partial tick.
pub struct Subject {
    /// Interpolated feet position.
    pub position: DVec3,
    pub width: f32,
    pub height: f32,
    pub eye_height: f32,
    /// The view angles (`getViewYRot`, `getXRot`) in degrees.
    pub y_rot_deg: f32,
    pub x_rot_deg: f32,
    /// A `LivingEntity` also gets the eye-height slice.
    pub living: bool,
}

/// Vanilla `Entity.calculateViewVector`.
pub fn view_vector(y_rot_deg: f32, x_rot_deg: f32) -> DVec3 {
    let x = f64::from(x_rot_deg).to_radians();
    let y = -f64::from(y_rot_deg).to_radians();
    let (cy, sy) = (y.cos(), y.sin());
    let (cx, sx) = (x.cos(), x.sin());
    DVec3::new(sy * cx, -sx, cy * cx)
}

/// The twelve edges of a box.
pub fn box_lines(min: DVec3, max: DVec3, color: [f32; 4], out: &mut Vec<Line>) {
    let c = |x: bool, y: bool, z: bool| {
        DVec3::new(
            if x { max.x } else { min.x },
            if y { max.y } else { min.y },
            if z { max.z } else { min.z },
        )
    };
    for y in [false, true] {
        out.push(Line {
            a: c(false, y, false),
            b: c(true, y, false),
            color,
        });
        out.push(Line {
            a: c(false, y, true),
            b: c(true, y, true),
            color,
        });
        out.push(Line {
            a: c(false, y, false),
            b: c(false, y, true),
            color,
        });
        out.push(Line {
            a: c(true, y, false),
            b: c(true, y, true),
            color,
        });
    }
    for x in [false, true] {
        for z in [false, true] {
            out.push(Line {
                a: c(x, false, z),
                b: c(x, true, z),
                color,
            });
        }
    }
}

/// `Gizmos.point`: a small three-axis cross.
pub fn point_lines(at: DVec3, color: [f32; 4], out: &mut Vec<Line>) {
    const R: f64 = 0.03;
    for axis in [DVec3::X, DVec3::Y, DVec3::Z] {
        out.push(Line {
            a: at - axis * R,
            b: at + axis * R,
            color,
        });
    }
}

/// Vanilla `showHitboxes` for one entity.
pub fn entity_lines(s: &Subject, out: &mut Vec<Line>) {
    let half = f64::from(s.width) / 2.0;
    let min = s.position - DVec3::new(half, 0.0, half);
    let max = s.position + DVec3::new(half, f64::from(s.height), half);
    box_lines(min, max, WHITE, out);
    point_lines(s.position, WHITE, out);
    let eye = f64::from(s.eye_height);
    if s.living {
        let slice_min = DVec3::new(min.x, min.y + eye - f64::from(0.01_f32), min.z);
        let slice_max = DVec3::new(max.x, min.y + eye + f64::from(0.01_f32), max.z);
        box_lines(slice_min, slice_max, RED, out);
    }
    let from = s.position + DVec3::new(0.0, eye, 0.0);
    let to = from + view_vector(s.y_rot_deg, s.x_rot_deg) * 2.0;
    out.push(Line {
        a: from,
        b: to,
        color: BLUE,
    });
}

/// Entities further than this from the camera are left out.
const RANGE: f64 = 96.0;
/// Most vertices the hitbox pipeline holds (two per line).
pub const MAX_LINES: usize = 12_000;

fn lerp_deg(prev: f32, now: f32, t: f32) -> f32 {
    let mut d = (now - prev) % 360.0;
    if d >= 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    prev + d * t
}

/// Every loaded entity's lines at `partial`, nearest the cap first come
/// first served. Vanilla skips invisible entities; Eternal draws invisible
/// armor stands, display entities and area effect clouds (what server
/// holograms are made of) but never other invisible entities, so invisible
/// players and mobs stay hidden as in vanilla.
pub fn collect(
    entities: &super::EntityStore,
    non_living: &super::non_living::NonLivingStore,
    camera: DVec3,
    partial: f32,
    out: &mut Vec<Line>,
) {
    use super::living_entity_dimensions;
    let t = f64::from(partial);
    let near = |p: DVec3| p.distance_squared(camera) <= RANGE * RANGE;
    for entity in entities.living.values() {
        if out.len() >= MAX_LINES {
            return;
        }
        if entity.is_invisible && entity.entity_type != EntityKind::ArmorStand {
            continue;
        }
        let feet = *entity.prev_position.lerp(entity.position, t);
        if !near(feet) {
            continue;
        }
        let dims = living_entity_dimensions(entity);
        let eye = entity.eye_position(partial).y - feet.y;
        entity_lines(
            &Subject {
                position: feet,
                width: dims.width,
                height: dims.height,
                eye_height: eye as f32,
                y_rot_deg: lerp_deg(entity.prev_head_y_rot_deg, entity.head_y_rot_deg, partial),
                x_rot_deg: lerp_deg(
                    entity.prev_look_dir.x_rot_deg(),
                    entity.look_dir.x_rot_deg(),
                    partial,
                ),
                living: true,
            },
            out,
        );
    }
    for (_, part_pos, aabb) in entities.dragon_parts() {
        if near(part_pos) {
            dragon_part_lines(aabb.min, aabb.max, out);
        }
    }
    for (_, entity) in non_living.entities() {
        if out.len() >= MAX_LINES {
            return;
        }
        let hologram_carrier =
            entity.display.is_some() || entity.kind == EntityKind::AreaEffectCloud;
        if entity.is_invisible() && !hologram_carrier {
            continue;
        }
        let feet = *entity.prev_position.lerp(entity.position, t);
        if !near(feet) {
            continue;
        }
        if let Some(b) = entity.bounding_box() {
            // Paintings and item frames: their wall-hugging box.
            box_lines(b.min, b.max, WHITE, out);
            point_lines(feet, WHITE, out);
            continue;
        }
        let (width, height) = match entity.display.as_deref() {
            Some(d) => (d.width, d.height),
            None => entity.dimensions_size(),
        };
        let eye_height = if entity.display.is_some() || entity.kind == EntityKind::Interaction {
            height * 0.85
        } else {
            super::dimensions::EntityDimensions::eye_height(entity.kind)
        };
        entity_lines(
            &Subject {
                position: feet,
                width,
                height,
                eye_height,
                y_rot_deg: lerp_deg(entity.prev_y_rot, entity.y_rot, partial),
                x_rot_deg: lerp_deg(entity.prev_x_rot, entity.x_rot, partial),
                living: false,
            },
            out,
        );
    }
}

/// A dragon part's box, in its own colour.
pub fn dragon_part_lines(min: DVec3, max: DVec3, out: &mut Vec<Line>) {
    box_lines(min, max, DRAGON_PART, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subject(width: f32, height: f32, living: bool) -> Subject {
        Subject {
            position: DVec3::new(10.0, 64.0, -3.0),
            width,
            height,
            eye_height: height * 0.85,
            y_rot_deg: 0.0,
            x_rot_deg: 0.0,
            living,
        }
    }

    #[test]
    fn view_vector_matches_vanilla_axes() {
        assert!((view_vector(0.0, 0.0) - DVec3::Z).length() < 1e-9);
        assert!((view_vector(90.0, 0.0) - DVec3::NEG_X).length() < 1e-9);
        assert!((view_vector(0.0, 90.0) - DVec3::NEG_Y).length() < 1e-9);
    }

    #[test]
    fn living_cow_has_box_point_eye_slice_and_view_line() {
        let mut lines = Vec::new();
        entity_lines(&subject(0.9, 1.4, true), &mut lines);
        assert_eq!(lines.len(), 12 + 3 + 12 + 1);
        let count = |color| lines.iter().filter(|l| l.color == color).count();
        assert_eq!(count(RED), 12);
        assert_eq!(count(BLUE), 1);
        let view = lines.last().unwrap();
        assert!((view.a.y - (64.0 + f64::from(1.4_f32 * 0.85))).abs() < 0.01);
        assert!((view.b - view.a - DVec3::new(0.0, 0.0, 2.0)).length() < 1e-6);
    }

    #[test]
    fn non_living_has_no_eye_slice() {
        let mut lines = Vec::new();
        entity_lines(&subject(0.5, 0.5, false), &mut lines);
        assert_eq!(lines.iter().filter(|l| l.color == RED).count(), 0);
    }

    #[test]
    fn zero_size_marker_is_a_degenerate_box_plus_point() {
        let mut lines = Vec::new();
        entity_lines(&subject(0.0, 0.0, true), &mut lines);
        let whites: Vec<_> = lines.iter().filter(|l| l.color == WHITE).collect();
        assert_eq!(whites.len(), 12 + 3);
        assert!(whites[..12].iter().all(|l| l.a == l.b));
    }
}
