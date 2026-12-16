//! Eternal: OptiFine's part names that depend on the mob.
//!
//! OptiFine names some mobs' parts its own way, and the same name can mean
//! different vanilla parts on different mobs (`body` is a spider's `body1`,
//! a guardian's `head`, a slime's `cube`). A mob is told by a part only it
//! has. A pack's entry under a name we can't find loses its whole model,
//! which is how Fresh Animations' bee, spiders, guardians, slimes, blaze,
//! silverfish, endermite, magma cube, snow golem and turtle egg went
//! missing.

use crate::entity_model::EntityPart;

/// The vanilla part OptiFine's `name` means on this mob, if the mob names
/// it its own way.
pub fn by_mob(parts: &[EntityPart], name: &str) -> Option<usize> {
    let find = |n: &str| parts.iter().position(|p| p.name == n);
    let has = |n: &str| find(n).is_some();
    // `stick3` -> `part2`: OptiFine counts from 1 where vanilla counts from 0.
    let numbered = |prefix: &str, vanilla: &str| {
        let n: usize = name.strip_prefix(prefix)?.parse().ok()?;
        find(&format!("{vanilla}{}", n.checked_sub(1)?))
    };
    if has("stinger") && has("bone") {
        // Bee.
        return match name {
            "body" => find("bone"),
            "torso" => find("body"),
            _ => None,
        };
    }
    if has("spike0") {
        // Guardian.
        return match name {
            "body" => find("head"),
            _ => numbered("spine", "spike").or_else(|| numbered("tail", "tail")),
        };
    }
    if has("body1") && has("body0") {
        // Spider: its legs counted back to front, right before left.
        const LEGS: [&str; 8] = [
            "right_hind_leg",
            "left_hind_leg",
            "right_middle_hind_leg",
            "left_middle_hind_leg",
            "right_middle_front_leg",
            "left_middle_front_leg",
            "right_front_leg",
            "left_front_leg",
        ];
        if name == "body" {
            return find("body1");
        }
        let n: usize = name.strip_prefix("leg")?.parse().ok()?;
        return find(LEGS.get(n.checked_sub(1)?)?);
    }
    if has("segment0") {
        // Silverfish, endermite.
        return numbered("body", "segment").or_else(|| numbered("wing", "layer"));
    }
    if has("inside_cube") {
        // Magma cube.
        return match name {
            "core" => find("inside_cube"),
            _ => numbered("segment", "cube"),
        };
    }
    if has("cube") && name == "body" {
        // Slime.
        return find("cube");
    }
    if has("upper_body") && has("lower_body") {
        // Snow golem.
        return match name {
            "body" => find("upper_body"),
            "body_bottom" => find("lower_body"),
            "left_hand" => find("left_arm"),
            "right_hand" => find("right_arm"),
            _ => None,
        };
    }
    if has("egg_belly") && name == "body2" {
        // Turtle.
        return find("egg_belly");
    }
    if has("part0") {
        // Blaze.
        return numbered("stick", "part");
    }
    None
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;

    fn model(names: &[&str]) -> Vec<EntityPart> {
        names
            .iter()
            .map(|n| EntityPart {
                name: (*n).into(),
                offset: Vec3::ZERO,
                default_rotation: Vec3::ZERO,
                cubes: Vec::new(),
                parent: None,
            })
            .collect()
    }

    #[test]
    fn names_by_mob() {
        let bee = model(&["bone", "body", "stinger"]);
        assert_eq!(by_mob(&bee, "body"), Some(0));
        assert_eq!(by_mob(&bee, "torso"), Some(1));
        let guardian = model(&["head", "spike0", "spike1", "tail0", "tail1"]);
        assert_eq!(by_mob(&guardian, "body"), Some(0));
        assert_eq!(by_mob(&guardian, "spine2"), Some(2));
        assert_eq!(by_mob(&guardian, "tail1"), Some(3));
        assert_eq!(by_mob(&guardian, "spine0"), None);
        let spider = model(&[
            "head",
            "body0",
            "body1",
            "right_front_leg",
            "right_middle_hind_leg",
        ]);
        assert_eq!(by_mob(&spider, "body"), Some(2));
        assert_eq!(by_mob(&spider, "leg3"), Some(4));
        assert_eq!(by_mob(&spider, "leg7"), Some(3));
        let silverfish = model(&["segment0", "segment1", "layer0"]);
        assert_eq!(by_mob(&silverfish, "body2"), Some(1));
        assert_eq!(by_mob(&silverfish, "wing1"), Some(2));
        let blaze = model(&["head", "part0", "part1"]);
        assert_eq!(by_mob(&blaze, "stick2"), Some(2));
        assert_eq!(by_mob(&blaze, "head"), None);
        // A mob without its own names keeps vanilla's.
        let pig = model(&["head", "body"]);
        assert_eq!(by_mob(&pig, "body"), None);
    }
}
