// Eternal: some imports serve only the test reference for this mob's rig.
#![cfg_attr(not(test), allow(unused_imports))]

//! Eternal: tadpole, `TadpoleModel` and its `setupAnim`. It had no model, so
//! tadpoles drew nothing.

use eternal_core::util::mth_sin;
use glam::Vec3;

use super::{BakedEntityModel, PartAnim, bake_model, find_part, vbox, vpart};

/// Vanilla `TadpoleModel.createBodyLayer`, 16x16: a small body and a flat
/// tail behind it, both drawn from the sheet's corner.
pub fn bake_tadpole_model() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 22.0, -3.0),
            vec![vbox((0, 0), (-1.5, -1.0, 0.0), (3.0, 2.0, 3.0))],
        ),
        vpart(
            "tail",
            None,
            Vec3::new(0.0, 22.0, 0.0),
            vec![vbox((0, 0), (0.0, -1.0, 0.0), (0.0, 2.0, 7.0))],
        ),
    ];
    bake_model(parts, 16, 16)
}

/// Vanilla `TadpoleModel.setupAnim`: the tail sways, harder out of water.
/// Eternal: the reference the rig (`rigs/tadpole.jpm`) is tested against.
#[cfg(test)]
pub fn compute_tadpole_anim(
    model: &BakedEntityModel,
    age_in_ticks: f32,
    in_water: bool,
) -> PartAnim {
    let mut anim = PartAnim::default();
    if let Some(tail) = find_part(&model.parts, "tail") {
        let amplitude = if in_water { 1.0 } else { 1.5 };
        anim.rotation.push((
            tail,
            Vec3::new(0.0, -amplitude * 0.25 * mth_sin(0.3 * age_in_ticks), 0.0),
        ));
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_and_tail() {
        let model = bake_tadpole_model();
        assert_eq!(model.parts.len(), 2);
        // A box's six faces; the tail's zero-width faces still count.
        assert!(model.part_ranges.iter().all(|r| r.1 > 0));
        let anim = compute_tadpole_anim(&model, 5.0, false);
        let tail = anim.rotation[0].1.y;
        assert!((tail - (-1.5 * 0.25 * mth_sin(1.5))).abs() < 1e-6);
    }
}
