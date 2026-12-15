//! Eternal: where the game hands input and the Plugins page's switches to
//! native plugins.

use super::core::AppCore;

/// The mouse wheel in a world with no screen: Zoom, then a plugin, may take
/// it, else it moves the hotbar.
pub(crate) fn scroll_world(core: &mut AppCore, scroll: f32) {
    if core.zoom.scroll(f64::from(scroll)) {
        return;
    }
    let taken = !core.plugins.is_empty() && scroll != 0.0 && {
        let mut env = crate::plugins::Env {
            input: Some(&core.input),
            ..Default::default()
        };
        core.plugins.dispatch_value(
            eternal_plugin_api::event::SCROLL,
            "",
            f64::from(scroll),
            &mut env,
        )
    };
    if !taken {
        core.input.on_scroll(scroll);
    }
}

/// Eternal: applies the switches made on the Plugins page, and keeps its list
/// current while it shows.
pub(crate) fn sync_plugins(core: &mut AppCore) {
    for (key, enabled) in std::mem::take(&mut core.menu.plugin_toggles) {
        core.plugins.set_enabled(&key, enabled);
    }
    if core.menu.showing_plugins() {
        core.menu.plugin_entries = core.plugins.entries();
    }
}
