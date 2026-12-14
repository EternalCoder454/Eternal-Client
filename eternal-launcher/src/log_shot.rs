//! A screenshot of the log view over a realistic sample, for looking at it.
//! It renders on the GPU without a window, so it only runs when asked for:
//!
//! `LOG_SHOT_DIR=/some/dir cargo test log_shot -- --nocapture`
//!
//! writes `log.png` (and `log-search.png`, with a search open) there. Under
//! `cage` with `WLR_BACKENDS=headless` it has a GPU to draw with.

use std::borrow::Cow;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{Entity, HeadlessAppContext, Window, div, px, rgb, size};

use crate::assets;
use crate::log_view::LogView;
use crate::theme::BACKGROUND;

fn sample() -> Vec<String> {
    let t = |s: u32, ms: u32| format!("2026-12-13T18:{:02}:{:02}.{ms:03}417Z", s / 60, s % 60);
    let v = std::cell::RefCell::new(Vec::<String>::new());
    let at = std::cell::Cell::new(12);
    let line = |level: &str, msg: &str| {
        at.set(at.get() + 1);
        let n = at.get();
        v.borrow_mut()
            .push(format!("{} {level:>5} {msg}", t(n, (n * 37) % 1000)));
    };
    line(
        " INFO",
        "pomme_client: Eternal Client 0.9.4 on Linux x86_64",
    );
    line(" INFO", "pomme_client::audio: OpenAL audio initialized");
    line(
        "DEBUG",
        "wgpu_hal::vulkan::instance: Instance version: 0x403000",
    );
    line(
        " INFO",
        "pomme_client::renderer: Vulkan: AMD Radeon RX 7900 XTX (RADV NAVI31)",
    );
    line(" WARN", "gilrs::gamepad: No mapping found for gamepad 0");
    v.borrow_mut()
        .push("    Default mapping will be used.".into());
    line(
        " INFO",
        "pomme_client::net::connection: Connecting to mc.hypixel.net:25565",
    );
    line(
        " INFO",
        "conn{addr=172.65.1.2:25565}:pomme_client::net::session: Logged in as a player",
    );
    for _ in 0..7 {
        line(
            " INFO",
            "pomme_client::net::handler: Joined world, view distance 12",
        );
    }
    line(
        " INFO",
        "pomme_client::chat: [CHAT] §6§lSKYBLOCK §r§7» §aYou found a §5Rare §acat!",
    );
    line(
        " INFO",
        "pomme_client::chat: [CHAT] §c[ADMIN] §fSteve§7: §ehello §ethere",
    );
    line(
        "DEBUG",
        "pomme_client::renderer::chunk: meshed 512 chunks in 41 ms",
    );
    line(
        " WARN",
        "pomme_client::net::chunk_wire: Chunk (4, -7) arrived out of order; waiting",
    );
    for _ in 0..3 {
        line(
            "DEBUG",
            "pomme_client::renderer::chunk: remeshing dirty section",
        );
    }
    line(
        "ERROR",
        "pomme_client::net::conn: lost connection: timed out",
    );
    v.borrow_mut().push("Caused by:".into());
    v.borrow_mut()
        .push("    0: connection reset by peer (os error 104)".into());
    v.borrow_mut().push("    1: io error".into());
    line(
        " INFO",
        "pomme_client::net::connection: Reconnecting (attempt 1)",
    );
    line(
        "ERROR",
        "pomme_client::app: thread 'main' panicked at src/app/mod.rs:10:5:",
    );
    v.borrow_mut()
        .push("    index out of bounds: the len is 3 but the index is 7".into());
    for i in 0..9 {
        v.borrow_mut().push(format!(
            "    {i}: pomme_client::renderer::frame::draw_{i}\n             at ./src/renderer/frame.rs:{}",
            40 + i
        ));
    }
    line(" INFO", "pomme_client::app: Shutting down");
    for i in 0..4 {
        line(
            " INFO",
            &format!("pomme_client::world: saved region r.{i}.0.mca"),
        );
    }
    // The "\n" above makes two lines out of one.
    v.into_inner()
        .into_iter()
        .flat_map(|l| l.split('\n').map(str::to_string).collect::<Vec<_>>())
        .collect()
}

#[test]
fn log_shot() {
    let Ok(dir) = std::env::var("LOG_SHOT_DIR") else {
        return;
    };
    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Open Sans"));
    text_system
        .add_fonts(vec![
            Cow::Borrowed(assets::OPEN_SANS_MEDIUM),
            Cow::Borrowed(assets::MONTSERRAT_SEMIBOLD),
            Cow::Borrowed(assets::JETBRAINS_MONO_REGULAR),
            Cow::Borrowed(assets::JETBRAINS_MONO_BOLD),
        ])
        .unwrap();
    use gpui::PlatformTextSystem;
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(assets::Icons),
        gpui_platform::current_headless_renderer,
    );
    let window = cx
        .open_window(size(px(1180.), px(980.)), |window, cx| {
            let view = cx.new(LogView::new);
            view.update(cx, |log, cx| {
                log.start(cx);
                log.running(cx);
                log.append(sample(), cx);
            });
            cx.new(|_| Shot {
                view,
                _w: window.window_handle(),
            })
        })
        .unwrap();
    cx.run_until_parked();
    let save = |cx: &mut HeadlessAppContext, name: &str| {
        cx.run_until_parked();
        let _ = cx.update_window(window.into(), |_, window, _| window.refresh());
        cx.run_until_parked();
        let image = cx.capture_screenshot(window.into()).unwrap();
        image.save(std::path::Path::new(&dir).join(name)).unwrap();
    };
    save(&mut cx, "log.png");
    let view = cx.update(|cx| {
        cx.windows()[0]
            .downcast::<Shot>()
            .unwrap()
            .read(cx)
            .unwrap()
            .view
            .clone()
    });
    cx.update(|cx| {
        view.update(cx, |log, cx| {
            log.show_for_shot("cat", 5, cx);
        });
    });
    save(&mut cx, "log-search.png");
}

struct Shot {
    view: Entity<LogView>,
    _w: gpui::AnyWindowHandle,
}

impl Render for Shot {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(BACKGROUND))
            .px(px(40.))
            .py(px(26.))
            .flex()
            .flex_col()
            .child(self.view.clone())
    }
}
