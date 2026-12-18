//! Eternal: a grey separator line in chat when the client moves to a
//! different server, so chat (kept across servers, as vanilla keeps it) and
//! `latest.log` split cleanly. Joining a different address adds one; so does
//! a proxy moving you to another backend, seen as the `minecraft:brand`
//! changing across a reconfiguration. A world change on one backend adds
//! nothing.
//!
//! The lines are local system messages: they carry no signature, so they
//! never enter chat reporting or the signed-chat chain.

use std::sync::Mutex;

use pomme_protocol::codec::Reader;

const BRAND_ID: &str = "minecraft:brand";

#[derive(Default)]
struct State {
    /// The address (or "singleplayer") the last join was to.
    last: Option<String>,
    /// This session's brand, once the server has announced it.
    brand: Option<String>,
    /// Lines the game thread has yet to put in chat.
    pending: Vec<String>,
}

static STATE: Mutex<State> = Mutex::new(State {
    last: None,
    brand: None,
    pending: Vec::new(),
});

/// What a server is called in its separator: the saved name and the address,
/// or the address alone when unsaved.
pub fn label(name: &str, address: &str) -> String {
    if name.is_empty() || name == address {
        address.to_owned()
    } else {
        format!("{name} ({address})")
    }
}

/// The separator line for `label`.
pub fn line(label: &str) -> String {
    format!("──── {label} ────")
}

/// A join to `key` (the address), shown as `label`. Queues a separator when
/// it is not the server joined last, the first join of a launch included, so
/// the log marks every server it holds.
pub fn begin_join(key: &str, label: &str) {
    let mut state = STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.brand = None;
    let differs = state.last.as_deref() != Some(key);
    state.last = Some(key.to_owned());
    if differs {
        queue(&mut state, line(label));
    }
}

/// A `custom_payload`'s identifier and data, read from a configuration
/// packet; anything but the brand is ignored.
pub fn observe_payload(r: &mut Reader) {
    let Ok(id) = r.identifier() else { return };
    if id != BRAND_ID {
        return;
    }
    if let Ok(brand) = r.utf(1024) {
        observe_brand(brand);
    }
}

/// The server announced its brand. A different one than earlier in this
/// session means a proxy moved the player to another backend.
pub fn observe_brand(brand: &str) {
    let mut state = STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match state.brand.replace(brand.to_owned()) {
        Some(old) if old != brand => {
            let text = line(&format!("{old} → {brand}"));
            queue(&mut state, text);
        }
        _ => {}
    }
}

fn queue(state: &mut State, text: String) {
    // One line in `latest.log` that stands out, as in chat.
    tracing::info!("{text}");
    state.pending.push(text);
}

/// The lines to add to chat now.
pub fn drain() -> Vec<String> {
    let mut state = STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::mem::take(&mut state.pending)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_name_the_server_and_its_address() {
        assert_eq!(
            label("MineKeep", "play.minekeep.net"),
            "MineKeep (play.minekeep.net)"
        );
        assert_eq!(label("play.x.net", "play.x.net"), "play.x.net");
        assert_eq!(label("", "play.x.net"), "play.x.net");
    }

    #[test]
    fn the_line_is_framed() {
        assert_eq!(
            line("MineKeep (play.minekeep.net)"),
            "──── MineKeep (play.minekeep.net) ────"
        );
    }

    #[test]
    fn joins_and_brand_changes_queue_lines() {
        // One test, as the state is global.
        drain();
        begin_join("a.net", "A (a.net)");
        assert_eq!(drain(), vec![line("A (a.net)")], "the first join too");
        begin_join("a.net", "A (a.net)");
        assert!(drain().is_empty(), "the same server again");
        begin_join("b.net", "b.net");
        assert_eq!(drain(), vec![line("b.net")]);

        observe_brand("Velocity (3.4.0)");
        observe_brand("Velocity (3.4.0)");
        assert!(drain().is_empty());
        observe_brand("Paper");
        assert_eq!(drain(), vec![line("Velocity (3.4.0) → Paper")]);
    }
}
