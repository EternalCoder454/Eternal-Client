//! GPUI, Zed's UI framework, running inside the game.
//!
//! GPUI normally owns an OS window, a GPU renderer and the run loop. Here the
//! game owns all three: [`UiHost`] runs GPUI on an embedded platform
//! (`Application::run_embedded`), feeds it the game's input, and each frame
//! hands back GPUI's scene as [`DrawCmd`]s the game draws with its own
//! renderer. Text is laid out by GPUI but drawn in the Minecraft font, and
//! images can stand for the game's own textures ([`sprites`]), so a GPUI UI
//! looks like Minecraft while getting flexbox layout, styling, focus,
//! hover states and animation from GPUI.

mod atlas;
mod platform;
mod scene;
pub mod sprites;
pub mod text;
mod window;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

pub use gpui;
use gpui::{
    AnyWindowHandle, App, Application, ApplicationHandle, Bounds, CursorStyle, Entity, Keystroke,
    Modifiers, MouseButton, Pixels, PlatformInput, PriorityQueueReceiver, Render, RunnableVariant,
    ScrollDelta, Window, WindowBounds, WindowHandle, WindowOptions, point, px, size,
};
use platform::{EmbedDispatcher, EmbedPlatform};
pub use scene::{DrawCmd, Rect, Rgba};
pub use text::{FAMILY, FLAT_FAMILY, FontStyle, Measure};
use window::SharedWindow;

/// Main-thread tasks run per frame at most, so a task that keeps
/// rescheduling itself cannot stall the game.
const TASKS_PER_FRAME: usize = 4096;

/// Game input for the UI, in device pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    MouseMove {
        x: f32,
        y: f32,
    },
    MouseDown {
        x: f32,
        y: f32,
        button: Button,
    },
    MouseUp {
        x: f32,
        y: f32,
        button: Button,
    },
    Scroll {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    },
    /// A key press in GPUI's names (`tab`, `enter`, `escape`, `up`, `a`).
    Key {
        key: String,
        shift: bool,
        control: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl From<Button> for MouseButton {
    fn from(button: Button) -> Self {
        match button {
            Button::Left => MouseButton::Left,
            Button::Right => MouseButton::Right,
            Button::Middle => MouseButton::Middle,
        }
    }
}

/// The viewport the UI covers: device pixels, and device pixels per GPUI
/// pixel (the game's GUI scale).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
}

pub struct UiHost {
    app: ApplicationHandle,
    platform: Rc<EmbedPlatform>,
    main_tasks: RefCell<PriorityQueueReceiver<RunnableVariant>>,
    window: Option<SharedWindow>,
    pressed: Option<MouseButton>,
    scale: f32,
}

impl UiHost {
    /// `open_url` opens links the UI follows in the user's browser.
    pub fn new(open_url: impl Fn(&str) + 'static) -> Self {
        let (dispatcher, main_tasks) = EmbedDispatcher::new();
        let platform = Rc::new(EmbedPlatform::new(
            Arc::new(dispatcher),
            Arc::new(text::MinecraftTextSystem),
            Box::new(open_url),
        ));
        let app = Application::new_inaccessible(platform.clone()).run_embedded(|_| {});
        Self {
            app,
            platform,
            main_tasks: RefCell::new(main_tasks),
            window: None,
            pressed: None,
            scale: 1.0,
        }
    }

    /// Opens `build`'s view over the whole viewport, closing any other.
    pub fn open<V: Render + 'static>(
        &mut self,
        measure: &Measure<'_>,
        viewport: Viewport,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    ) -> Option<WindowHandle<V>> {
        self.close();
        self.scale = viewport.scale;
        let bounds = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(
                px(viewport.width / viewport.scale),
                px(viewport.height / viewport.scale),
            ),
        };
        text::with_metrics(measure, || {
            let handle = self.app.update(|cx| {
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: None,
                        focus: true,
                        show: true,
                        ..Default::default()
                    },
                    build,
                )
            });
            let handle = match self.drive(handle) {
                Some(Ok(handle)) => handle,
                None => {
                    log::warn!("Opening a UI window never finished");
                    return None;
                }
                Some(Err(error)) => {
                    log::warn!("Failed to open a UI window: {error:#}");
                    return None;
                }
            };
            self.window = self.platform.windows.borrow().last().cloned();
            if let Some(window) = &self.window {
                window.set_viewport(viewport.width, viewport.height, viewport.scale);
            }
            Some(handle)
        })
    }

    pub fn is_open(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| !window.is_closed())
    }

    pub fn close(&mut self) {
        if let Some(window) = self.window.take() {
            let handle: AnyWindowHandle = window.handle();
            self.app.update(|cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
            self.platform
                .windows
                .borrow_mut()
                .retain(|w| !w.is_closed());
        }
        self.pressed = None;
    }

    /// Runs `f` with the app, for updating views from game state.
    pub fn update<R>(&self, measure: &Measure<'_>, f: impl FnOnce(&mut App) -> R) -> R {
        text::with_metrics(measure, || self.app.update(f))
    }

    /// One game frame: resize, deliver `input`, run due tasks and let GPUI
    /// draw. Returns the commands to draw, and whether any input event was
    /// handled by the UI.
    pub fn frame(
        &mut self,
        measure: &Measure<'_>,
        viewport: Viewport,
        input: &[Input],
    ) -> Rc<Vec<DrawCmd>> {
        text::with_metrics(measure, || {
            self.run_tasks();
            let Some(window) = self.window.clone().filter(|w| !w.is_closed()) else {
                return Rc::default();
            };
            self.scale = viewport.scale;
            window.set_viewport(viewport.width, viewport.height, viewport.scale);
            for event in input {
                if let Some(event) = self.platform_input(event) {
                    window.dispatch(event);
                }
                self.run_tasks();
            }
            window.request_frame();
            self.run_tasks();
            window.drawn()
        })
    }

    /// Whether the UI wants the pointing-hand cursor.
    pub fn cursor_pointer(&self) -> bool {
        matches!(*self.platform.cursor.lock(), CursorStyle::PointingHand)
    }

    /// Polls `task` to completion, running main-thread tasks between polls.
    fn drive<T: 'static>(&self, task: gpui::Task<T>) -> Option<T> {
        let mut task = std::pin::pin!(task);
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let mut cx = Context::from_waker(Waker::noop());
        for _ in 0..TASKS_PER_FRAME {
            if let Poll::Ready(value) = task.as_mut().poll(&mut cx) {
                return Some(value);
            }
            self.run_tasks();
        }
        None
    }

    fn run_tasks(&self) {
        let mut tasks = self.main_tasks.borrow_mut();
        for _ in 0..TASKS_PER_FRAME {
            match tasks.try_pop() {
                Ok(Some(runnable)) => {
                    runnable.run();
                }
                _ => break,
            }
        }
    }

    fn platform_input(&mut self, input: &Input) -> Option<PlatformInput> {
        let at = |x: f32, y: f32| -> gpui::Point<Pixels> {
            point(px(x / self.scale), px(y / self.scale))
        };
        Some(match *input {
            Input::MouseMove { x, y } => PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: at(x, y),
                pressed_button: self.pressed,
                modifiers: Modifiers::default(),
            }),
            Input::MouseDown { x, y, button } => {
                self.pressed = Some(button.into());
                PlatformInput::MouseDown(gpui::MouseDownEvent {
                    button: button.into(),
                    position: at(x, y),
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                })
            }
            Input::MouseUp { x, y, button } => {
                self.pressed = None;
                PlatformInput::MouseUp(gpui::MouseUpEvent {
                    button: button.into(),
                    position: at(x, y),
                    modifiers: Modifiers::default(),
                    click_count: 1,
                })
            }
            Input::Scroll { x, y, dx, dy } => PlatformInput::Scroll(gpui::ScrollEvent {
                position: at(x, y),
                delta: ScrollDelta::Lines(point(dx, dy)),
                modifiers: Modifiers::default(),
                touch_phase: gpui::TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
            }),
            Input::Key {
                ref key,
                shift,
                control,
            } => PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: Keystroke {
                    modifiers: Modifiers {
                        shift,
                        control,
                        ..Default::default()
                    },
                    key: key.clone(),
                    key_char: None,
                },
                is_held: false,
                prefer_character_input: false,
            }),
        })
    }
}

impl Drop for UiHost {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext, Context, InteractiveElement, IntoElement, ParentElement,
        StatefulInteractiveElement, Styled, div, rgb,
    };

    use super::*;

    struct Demo {
        clicks: usize,
    }

    impl Render for Demo {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .font_family(FAMILY)
                .text_size(px(8.0))
                .child(
                    div()
                        .id("button")
                        .absolute()
                        .left(px(10.0))
                        .top(px(20.0))
                        .w(px(100.0))
                        .h(px(20.0))
                        .bg(rgb(0x336699))
                        .child(format!("Hi {}", self.clicks))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clicks += 1;
                            cx.notify();
                        })),
                )
                .child(
                    gpui::img(sprites::sprite(7))
                        .absolute()
                        .left(px(0.0))
                        .top(px(50.0))
                        .w(px(16.0))
                        .h(px(16.0)),
                )
        }
    }

    fn glyphs(cmds: &[DrawCmd]) -> String {
        cmds.iter()
            .filter_map(|cmd| match cmd {
                DrawCmd::Glyph { ch, .. } => Some(*ch),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_view_draws_and_takes_clicks() {
        let measure = |ch: char, _bold: bool| if ch == 'i' { 2.0 } else { 6.0 };
        let viewport = Viewport {
            width: 640.0,
            height: 480.0,
            scale: 2.0,
        };
        let mut host = UiHost::new(|_| {});
        host.open(&measure, viewport, |_, cx| cx.new(|_| Demo { clicks: 0 }))
            .expect("the window opens");

        let cmds = host.frame(&measure, viewport, &[]);
        assert_eq!(glyphs(&cmds), "Hi0");
        let rect = cmds.iter().find_map(|cmd| match cmd {
            DrawCmd::Rect { rect, .. } => Some(*rect),
            _ => None,
        });
        assert_eq!(rect, Some([20.0, 40.0, 200.0, 40.0]), "{cmds:#?}");
        let first = cmds.iter().find_map(|cmd| match cmd {
            DrawCmd::Glyph { x, y, size, .. } => Some((*x, *y, *size)),
            _ => None,
        });
        assert_eq!(first.map(|g| g.0), Some(20.0), "{cmds:#?}");
        assert_eq!(first.map(|g| g.2), Some(16.0), "{cmds:#?}");
        // The game's advances: H 6, i 2, space 6, at 2 device pixels each.
        let xs: Vec<f32> = cmds
            .iter()
            .filter_map(|cmd| match cmd {
                DrawCmd::Glyph { x, .. } => Some(*x),
                _ => None,
            })
            .collect();
        assert_eq!(xs, [20.0, 32.0, 48.0]);
        assert!(
            cmds.iter().any(|cmd| matches!(cmd, DrawCmd::Sprite { tag: 7, rect, .. } if *rect == [0.0, 100.0, 32.0, 32.0])),
            "{cmds:#?}"
        );

        let click = [
            Input::MouseMove { x: 50.0, y: 50.0 },
            Input::MouseDown {
                x: 50.0,
                y: 50.0,
                button: Button::Left,
            },
            Input::MouseUp {
                x: 50.0,
                y: 50.0,
                button: Button::Left,
            },
        ];
        host.frame(&measure, viewport, &click);
        let cmds = host.frame(&measure, viewport, &[]);
        assert_eq!(glyphs(&cmds), "Hi1");
    }
}
