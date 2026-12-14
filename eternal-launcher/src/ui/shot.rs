//! A screenshot of the launcher's main view, for looking at its layout. It
//! renders on the GPU without a window, so it only runs when asked for:
//!
//! `LAUNCHER_SHOT_DIR=/some/dir cargo test launcher_shot -- --nocapture`
//!
//! writes `launcher.png` there. Run it under `cage` with
//! `WLR_BACKENDS=headless`, and without the session bus, so no real account
//! is read; the data folder is an empty one under the output directory.

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{AppContext, HeadlessAppContext, PlatformTextSystem, px, size};

use super::{HEIGHT, Launcher, WIDTH};
use crate::assets;

#[test]
fn launcher_shot() {
    let Ok(dir) = std::env::var("LAUNCHER_SHOT_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    pomme_dirs::set_root(dir.join("data"));
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Open Sans"));
    text_system
        .add_fonts(vec![
            Cow::Borrowed(assets::OPEN_SANS_MEDIUM),
            Cow::Borrowed(assets::MONTSERRAT_SEMIBOLD),
            Cow::Borrowed(assets::JETBRAINS_MONO_REGULAR),
            Cow::Borrowed(assets::JETBRAINS_MONO_BOLD),
        ])
        .unwrap();
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(assets::Icons),
        gpui_platform::current_headless_renderer,
    );
    let window = cx
        .open_window(size(px(WIDTH), px(HEIGHT)), |_, cx| {
            cx.new(|cx| {
                let mut launcher = Launcher::new(cx);
                // Never a real account in a picture.
                launcher.accounts.clear();
                launcher.settings.account = None;
                launcher
            })
        })
        .unwrap();
    // Twice: images decode on the first frame and draw on a later one.
    for _ in 0..2 {
        cx.run_until_parked();
        let _ = cx.update_window(window.into(), |_, window, _| window.refresh());
        cx.run_until_parked();
    }
    let image = cx.capture_screenshot(window.into()).unwrap();
    image.save(dir.join("launcher.png")).unwrap();
}
