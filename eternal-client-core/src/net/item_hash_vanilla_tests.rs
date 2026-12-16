// Eternal: click hashes against vanilla's. `item_hash_vanilla_data.rs` holds
// what 26.4's `HashedStack.create` gives for a broad set of GUI-style stacks,
// each as the 26.4 wire stack the harness wrote; it goes through the same
// 26.4-to-native item translation a joined server's stacks do.

use std::io::Cursor;

use pomme_item::ItemStack;
use pomme_protocol::codec::Reader;
use pomme_protocol::item::ItemCodec;
use pomme_registry::Identifier;
use pomme_registry::builtin::DataComponentKind;

use super::item_hash_vanilla_data::{CASES, REGISTRIES};
use super::translate::Translation;
use crate::net::item_codec::hashed_stack;
use crate::net::registry_holder::RegistryHolder;

fn holder() -> RegistryHolder {
    let mut holder = RegistryHolder::default();
    for (registry, names) in REGISTRIES {
        let entries = names
            .split(',')
            .map(|name| (Identifier::new(name), Some(Default::default())))
            .collect();
        holder.append(Identifier::new(format!("minecraft:{registry}")), entries);
    }
    holder
}

fn unhex(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn name(id: u32) -> String {
    DataComponentKind::try_from(id)
        .map(|kind| Identifier::from(kind).path().to_owned())
        .unwrap_or_else(|()| format!("#{id}"))
}

#[test]
fn hashes_match_vanilla_for_gui_style_stacks() {
    let translation = Translation::for_protocol(778).unwrap();
    let items = translation.item_grammar().unwrap();
    let holder = holder();
    let mut failures = Vec::new();
    for (case, hex, added, removed) in CASES {
        // The 26.4 jar's own forms differ from the 26.3 ones hashed here
        // (consumable and equippable sounds became optional), and the
        // 26.4-to-native translation leaves a holder set's item ids alone.
        if ["consumable", "equippable", "repairable"]
            .iter()
            .any(|known| case.starts_with(known))
        {
            continue;
        }
        let bytes = unhex(hex);
        let mut native = Vec::new();
        if items
            .stack(&mut Cursor::new(&bytes[..]), &mut native)
            .is_none()
        {
            failures.push(format!("{case}: the 26.4 stack doesn't translate"));
            continue;
        }
        let mut reader = Reader::new(&native);
        let stack = match ItemCodec::native().read_stack(&mut reader) {
            Ok(stack) => stack,
            Err(e) => {
                failures.push(format!("{case}: undecodable: {e:?}"));
                continue;
            }
        };
        let stack = stack.map_or(ItemStack::Empty, |stack| ItemStack::from_wire(&stack));
        let Some(hashed) = hashed_stack(&stack, &holder) else {
            failures.push(format!("{case}: no stack"));
            continue;
        };
        let mut ours: Vec<_> = hashed.added.iter().map(|&(k, h)| (name(k), h)).collect();
        ours.sort();
        let mut want: Vec<_> = added.iter().map(|&(k, h)| (k.to_owned(), h)).collect();
        want.sort();
        let mut ours_removed: Vec<_> = hashed.removed.iter().map(|&k| name(k)).collect();
        ours_removed.sort();
        let mut want_removed: Vec<_> = removed.iter().map(|k| (*k).to_owned()).collect();
        want_removed.sort();
        if ours != want || ours_removed != want_removed {
            failures.push(format!(
                "{case}: ours {ours:?} removed {ours_removed:?}, vanilla {want:?} removed {want_removed:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
