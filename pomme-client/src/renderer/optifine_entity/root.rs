//! Eternal: Fresh Animations' `root` part.
//!
//! In 26.x the player model's `root` parents every other part, and Fresh
//! Animations tilts, lifts, squashes and turns the whole player through
//! `root.rx/ry/rz`, `root.tx/ty/tz` and `root.sx/sy/sz` (the lean into a
//! run, the sneak drop, swimming and crawling). Our `root` was only a place
//! to keep those numbers, so none of it showed. When a model has one, the
//! parts that had no parent now hang from it.

use glam::Vec3;

use crate::renderer::entity_model::EntityPart;

/// The index of a bare animation-only `root` among `parts[n..]`, if any.
fn pseudo_root(parts: &[EntityPart], n: usize) -> Option<usize> {
    (n..parts.len()).find(|&i| {
        let p = &parts[i];
        p.name == "root" && p.parent.is_none() && p.cubes.is_empty()
    })
}

/// Makes the `parts[..n]` that have no parent children of the model's
/// pseudo `root`, which sits at the model origin.
pub fn adopt_into_root(parts: &mut [EntityPart], n: usize) {
    let Some(root) = pseudo_root(parts, n) else {
        return;
    };
    parts[root].offset = Vec3::ZERO;
    for p in parts[..n].iter_mut() {
        if p.parent.is_none() {
            p.parent = Some(root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &str, parent: Option<usize>) -> EntityPart {
        EntityPart {
            name: name.into(),
            offset: Vec3::new(0.0, 5.0, 0.0),
            default_rotation: Vec3::ZERO,
            cubes: Vec::new(),
            parent,
        }
    }

    #[test]
    fn parentless_parts_hang_from_root() {
        let mut parts = vec![
            part("body", None),
            part("head", Some(0)),
            part("root", None),
        ];
        adopt_into_root(&mut parts, 2);
        assert_eq!(parts[0].parent, Some(2));
        assert_eq!(parts[1].parent, Some(0));
        assert_eq!(parts[2].parent, None);
        assert_eq!(parts[2].offset, Vec3::ZERO);
    }

    #[test]
    fn no_root_changes_nothing() {
        let mut parts = vec![part("body", None)];
        adopt_into_root(&mut parts, 1);
        assert_eq!(parts[0].parent, None);
    }
}
