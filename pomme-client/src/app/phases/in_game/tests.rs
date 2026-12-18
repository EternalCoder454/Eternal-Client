use super::{
    MeshGate, detached_distance, has_red_overlay, scroll_wheel, section_bit, section_bits,
    tick_block_light_flicker, ticks_to_run, vehicle_chain,
};
use crate::app::TICK_RATE;

/// The chain climbs from a rider to its root vehicle, and a loop stops
/// after as many steps as there are riders.
#[test]
fn vehicle_chains_climb_to_the_root() {
    let stack = std::collections::HashMap::from([(1, 2), (2, 3)]);
    assert_eq!(vehicle_chain(&stack, 1).collect::<Vec<_>>(), [2, 3]);
    assert_eq!(vehicle_chain(&stack, 3).count(), 0);
    let looped = std::collections::HashMap::from([(1, 2), (2, 1)]);
    assert_eq!(vehicle_chain(&looped, 1).count(), 2);
}

#[test]
fn owed_ticks_run_and_keep_the_residual() {
    let mut acc = 2.5 * TICK_RATE;
    assert_eq!(ticks_to_run(&mut acc), 2);
    assert!((acc - 0.5 * TICK_RATE).abs() < 1e-4);
}

#[test]
fn owed_ticks_cap_at_ten_and_drop_the_rest() {
    let mut acc = 25.5 * TICK_RATE;
    assert_eq!(ticks_to_run(&mut acc), 10);
    assert!(acc < TICK_RATE);
}

#[test]
fn mesh_gate_counts_masks_and_takes_them_back() {
    let mut gate = MeshGate::default();
    gate.add(0b1011, 24);
    gate.add(0, 24);
    assert_eq!(
        gate,
        MeshGate {
            visible: 3,
            hidden: 45
        }
    );
    gate.remove(0b1011, 24);
    assert_eq!(
        gate,
        MeshGate {
            visible: 0,
            hidden: 24
        }
    );
}

#[test]
fn block_light_flicker_stays_within_its_steady_bound() {
    // Each step adds under 0.1 before the 0.9 decay, so it never passes
    // 0.9.
    let mut flicker = 0.0;
    for _ in 0..100_000 {
        flicker = tick_block_light_flicker(flicker);
        assert!(flicker.abs() < 0.9, "{flicker}");
    }
}

#[test]
fn third_person_distance_takes_the_further_of_player_and_mount() {
    assert_eq!(detached_distance(4.0, None), 4.0);
    assert_eq!(detached_distance(4.0, Some(8.0)), 8.0);
    assert_eq!(detached_distance(10.0, Some(8.0)), 10.0);
}

#[test]
fn scroll_wheel_matches_scroll_wheel_handler() {
    let mut acc = (0.0, 0.0);
    // Fractions accumulate into whole steps; vertical wins over horizontal.
    assert_eq!(scroll_wheel(&mut acc, (0.0, 0.6)), 0);
    assert_eq!(scroll_wheel(&mut acc, (0.0, 0.6)), 1);
    // A sign flip drops the leftover, and horizontal steps are negated.
    assert_eq!(scroll_wheel(&mut acc, (0.0, -1.0)), -1);
    assert_eq!(scroll_wheel(&mut acc, (1.0, 0.0)), -1);
    // `Math.signum(0)` is 0, so an idle axis clears its leftover.
    let mut acc = (0.5, 0.0);
    assert_eq!(scroll_wheel(&mut acc, (0.0, 0.0)), 0);
    assert_eq!(acc, (0.0, 0.0));
}

#[test]
fn section_bits_cover_the_indices_and_ignore_the_rest() {
    assert_eq!(section_bits(0..3), 0b111);
    assert_eq!(section_bits(0..0), 0);
    assert_eq!(section_bits([2, 5]), 0b100100);
    // A camera outside build height resolves to a section index no column
    // has; it must read as "not compiled", not shift out of range.
    assert_eq!(section_bit(-1), 0);
    assert_eq!(section_bit(32), 0);
    assert_eq!(section_bits(-3..-2), 0);
}

#[test]
fn red_overlay_matches_vanilla_hurt_and_death_timers() {
    assert!(has_red_overlay(1, 0));
    assert!(has_red_overlay(0, 1));
    assert!(!has_red_overlay(0, 0));
}

/// Eternal: text the same as last tick's keeps its shared copy, so the
/// renderer's layout cached by that copy still applies; new text gets a
/// new copy.
#[test]
fn unchanged_text_keeps_its_shared_copy() {
    use super::update::keep_shared;
    let old: std::sync::Arc<[u8]> = std::sync::Arc::from(&b"name"[..]);
    let same = keep_shared(Some(b"name".to_vec()), Some(old.clone())).unwrap();
    assert!(std::sync::Arc::ptr_eq(&same, &old));
    let new = keep_shared(Some(b"other".to_vec()), Some(old.clone())).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&new, &old));
    assert_eq!(&new[..], b"other");
    assert_eq!(&keep_shared(Some(b"x".to_vec()), None).unwrap()[..], b"x");
    assert!(keep_shared::<u8>(None, Some(old)).is_none());
}
