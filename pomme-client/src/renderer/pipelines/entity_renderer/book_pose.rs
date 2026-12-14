//! Eternal: the reading pose. A player holding a written book or a book and
//! quill in the main hand holds it up in front of the chest, as the Scholar
//! mod's reading animation does; the local player with a book and quill's
//! screen open (seen from F5) also scribbles a little. Our own pose, applied
//! to the vanilla model's arm; a custom (CEM) player model is left alone.

use glam::Vec3;
use pomme_registry::builtin::ItemKind;

use super::EntityRenderInfo;
use crate::renderer::entity_model::PartAnim;

/// How far the book arm rises, forward (negative is up and forward).
const RAISE: f32 = -0.72;
/// How far the hand turns in toward the chest.
const INWARD: f32 = 0.42;

/// Whether `kind` is a book held up to read or write.
pub(super) fn is_book(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::WrittenBook | ItemKind::WritableBook)
}

/// The arm (0 right, 1 left) holding the book in the main hand, if the
/// pose applies: nothing else swinging or being used in the other hand.
pub(super) fn book_arm(info: &EntityRenderInfo) -> Option<usize> {
    let main = info.main_hand.filter(|&kind| is_book(kind))?;
    if info.swing_animation() > 0.0
        || info.entity_kind != pomme_registry::builtin::EntityKind::Player
    {
        return None;
    }
    let arm = info
        .held_items
        .iter()
        .position(|stack| stack.as_ref().is_some_and(|stack| stack.kind == main))?;
    // A bow, shield or the like in the other hand is the one being used.
    let other = info.held_items[1 - arm].as_ref().map(|stack| stack.kind);
    if other.is_some_and(|kind| {
        matches!(
            kind,
            ItemKind::Bow
                | ItemKind::Crossbow
                | ItemKind::Trident
                | ItemKind::Shield
                | ItemKind::Spyglass
                | ItemKind::GoatHorn
                | ItemKind::Brush
        )
    }) {
        return None;
    }
    Some(arm)
}

/// The book arm's `(xRot, yRot, zRot)`: `arm` is its walk swing, which the
/// pose keeps a third of. `writing` adds a small scribble over `ticks`.
pub(super) fn arm_rotation(arm: Vec3, right_arm: bool, writing: bool, ticks: f32) -> Vec3 {
    let side = if right_arm { -1.0 } else { 1.0 };
    let (dx, dy) = if writing {
        (
            (ticks * 0.5).sin() * 0.035,
            (ticks * 0.9).sin() * 0.03 * side,
        )
    } else {
        (0.0, 0.0)
    };
    Vec3::new(RAISE + arm.x * 0.3 + dx, side * INWARD + dy, arm.z)
}

impl super::EntityRenderer {
    /// Whether a custom (CEM) model draws `info`'s player, whose own
    /// animation sets the arms.
    fn custom_player_model(&self, info: &EntityRenderInfo) -> bool {
        let Some(entry) = self.mobs.get(&pomme_registry::builtin::EntityKind::Player) else {
            return false;
        };
        let variant = entry.base_variant(info.is_baby, self.effective_variant_index(info));
        variant.cem.is_some() && self.features.cem_shown
    }

    /// Poses the book arm of `anim`, a vanilla player's.
    pub(super) fn pose_book_arm(
        &self,
        model: &crate::renderer::entity_model::BakedEntityModel,
        info: &EntityRenderInfo,
        anim: &mut PartAnim,
    ) {
        if book_arm(info).is_some() && !self.custom_player_model(info) {
            apply(model, info, anim);
        }
    }
}

/// Poses `anim`'s book arm, if `info` holds a book to read.
pub(super) fn apply(
    model: &crate::renderer::entity_model::BakedEntityModel,
    info: &EntityRenderInfo,
    anim: &mut PartAnim,
) {
    let Some(arm) = book_arm(info) else {
        return;
    };
    let name = ["right_arm", "left_arm"][arm];
    let Some(part) = model.parts.iter().position(|p| p.name == name) else {
        return;
    };
    let writing = info.writing_book
        && info.held_items[arm]
            .as_ref()
            .is_some_and(|s| s.kind == ItemKind::WritableBook);
    match anim.rotation.iter_mut().find(|(i, _)| *i == part) {
        Some((_, rot)) => *rot = arm_rotation(*rot, arm == 0, writing, info.age_in_ticks),
        None => anim.rotation.push((
            part,
            arm_rotation(Vec3::ZERO, arm == 0, writing, info.age_in_ticks),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_book_arm_rises_and_turns_toward_the_chest() {
        let right = arm_rotation(Vec3::ZERO, true, false, 0.0);
        let left = arm_rotation(Vec3::ZERO, false, false, 0.0);
        assert!(right.x < -0.5 && left.x < -0.5);
        assert!(right.y < 0.0 && left.y > 0.0);
    }

    #[test]
    fn writing_moves_the_arm_a_little_and_reading_does_not() {
        let still = arm_rotation(Vec3::ZERO, true, false, 3.0);
        assert_eq!(still, arm_rotation(Vec3::ZERO, true, false, 9.0));
        let moved = arm_rotation(Vec3::ZERO, true, true, 3.0);
        assert!((moved - still).length() < 0.1);
        assert_ne!(moved, still);
    }

    #[test]
    fn only_a_held_book_in_the_main_hand_poses_an_arm() {
        let stack = |kind| pomme_item::ItemStackData::new(kind, 1);
        let mut info = EntityRenderInfo {
            entity_kind: pomme_registry::builtin::EntityKind::Player,
            main_hand: Some(ItemKind::WrittenBook),
            held_items: [Some(stack(ItemKind::WrittenBook)), None],
            attack_time: 1.0,
            ..EntityRenderInfo::default()
        };
        assert_eq!(book_arm(&info), Some(0));
        info.attack_time = 0.4;
        assert_eq!(book_arm(&info), None, "mid-swing");
        info.attack_time = 1.0;
        info.held_items[1] = Some(stack(ItemKind::Bow));
        assert_eq!(book_arm(&info), None, "using the other hand");
        info.held_items = [None, Some(stack(ItemKind::WritableBook))];
        info.held_items[0] = None;
        info.main_hand = Some(ItemKind::Stick);
        assert_eq!(book_arm(&info), None);
    }
}
