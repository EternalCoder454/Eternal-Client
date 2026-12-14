//! A GPUI window that is a region of the game's own window.
//!
//! GPUI registers its frame and input callbacks here; the host calls them
//! through [`SharedWindow`]. Each presented scene is flattened into
//! [`DrawCmd`]s for the host to draw with its renderer.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyWindowHandle, Bounds, Capslock, DispatchEventResult, GpuSpecs, Modifiers, Pixels,
    PlatformAtlas, PlatformDisplay, PlatformInput, PlatformInputHandler, PlatformWindow, Point,
    PromptButton, PromptLevel, RequestFrameOptions, Scene, Size, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowParams, WindowVisibility,
};

use crate::atlas::EmbedAtlas;
use crate::scene::DrawCmd;

type FrameCallback = Box<dyn FnMut(RequestFrameOptions)>;
type InputCallback = Box<dyn FnMut(PlatformInput) -> DispatchEventResult>;
type ResizeCallback = Box<dyn FnMut(Size<Pixels>, f32)>;

struct State {
    handle: AnyWindowHandle,
    bounds: Bounds<Pixels>,
    scale: f32,
    mouse: Point<Pixels>,
    modifiers: Modifiers,
    title: String,
    input_handler: Option<PlatformInputHandler>,
    atlas: Arc<EmbedAtlas>,
    on_frame: Option<FrameCallback>,
    on_input: Option<InputCallback>,
    on_resize: Option<ResizeCallback>,
    on_close: Option<Box<dyn FnOnce()>>,
    drawn: Rc<Vec<DrawCmd>>,
    closed: bool,
}

pub(crate) struct EmbedWindow(Rc<RefCell<State>>);

/// The host's side of an [`EmbedWindow`].
#[derive(Clone)]
pub(crate) struct SharedWindow(Rc<RefCell<State>>);

impl EmbedWindow {
    pub(crate) fn new(handle: AnyWindowHandle, params: WindowParams) -> Self {
        Self(Rc::new(RefCell::new(State {
            handle,
            bounds: params.bounds,
            scale: 1.0,
            mouse: Point::default(),
            modifiers: Modifiers::default(),
            title: String::new(),
            input_handler: None,
            atlas: Arc::default(),
            on_frame: None,
            on_input: None,
            on_resize: None,
            on_close: None,
            drawn: Rc::default(),
            closed: false,
        })))
    }

    pub(crate) fn shared(&self) -> SharedWindow {
        SharedWindow(self.0.clone())
    }
}

impl SharedWindow {
    pub(crate) fn handle(&self) -> AnyWindowHandle {
        self.0.borrow().handle
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.0.borrow().closed
    }

    /// Resizes to `width` x `height` device pixels at `scale` device pixels
    /// per GPUI pixel.
    pub(crate) fn set_viewport(&self, width: f32, height: f32, scale: f32) {
        let logical = Size {
            width: gpui::px(width / scale),
            height: gpui::px(height / scale),
        };
        let changed = {
            let mut state = self.0.borrow_mut();
            let changed = state.bounds.size != logical || state.scale != scale;
            state.bounds.size = logical;
            state.scale = scale;
            changed
        };
        if changed {
            // Taken out while it runs: GPUI re-enters the window from it.
            let callback = self.0.borrow_mut().on_resize.take();
            if let Some(mut callback) = callback {
                callback(logical, scale);
                self.0.borrow_mut().on_resize.get_or_insert(callback);
            }
        }
    }

    /// Lets GPUI draw if anything changed, and present.
    pub(crate) fn request_frame(&self) {
        let callback = self.0.borrow_mut().on_frame.take();
        if let Some(mut callback) = callback {
            callback(RequestFrameOptions {
                require_presentation: true,
                ..Default::default()
            });
            self.0.borrow_mut().on_frame.get_or_insert(callback);
        }
    }

    pub(crate) fn dispatch(&self, input: PlatformInput) -> DispatchEventResult {
        {
            let mut state = self.0.borrow_mut();
            match &input {
                PlatformInput::MouseMove(event) => {
                    state.mouse = event.position;
                    state.modifiers = event.modifiers;
                }
                PlatformInput::MouseDown(event) => state.mouse = event.position,
                PlatformInput::MouseUp(event) => state.mouse = event.position,
                PlatformInput::ModifiersChanged(event) => state.modifiers = event.modifiers,
                _ => {}
            }
        }
        let callback = self.0.borrow_mut().on_input.take();
        let Some(mut callback) = callback else {
            return DispatchEventResult::default();
        };
        let result = callback(input);
        self.0.borrow_mut().on_input.get_or_insert(callback);
        result
    }

    /// The commands of the last presented frame.
    pub(crate) fn drawn(&self) -> Rc<Vec<DrawCmd>> {
        self.0.borrow().drawn.clone()
    }
}

impl raw_window_handle::HasWindowHandle for EmbedWindow {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::NotSupported)
    }
}

impl raw_window_handle::HasDisplayHandle for EmbedWindow {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::NotSupported)
    }
}

impl PlatformWindow for EmbedWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        self.0.borrow().bounds
    }

    fn is_maximized(&self) -> bool {
        true
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Windowed(self.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.bounds().size
    }

    fn resize(&mut self, size: Size<Pixels>) {
        self.0.borrow_mut().bounds.size = size;
    }

    fn scale_factor(&self) -> f32 {
        self.0.borrow().scale
    }

    fn appearance(&self) -> WindowAppearance {
        WindowAppearance::Dark
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        None
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.0.borrow().mouse
    }

    fn modifiers(&self) -> Modifiers {
        self.0.borrow().modifiers
    }

    fn capslock(&self) -> Capslock {
        Capslock::default()
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        self.0.borrow_mut().input_handler = Some(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.0.borrow_mut().input_handler.take()
    }

    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<futures::channel::oneshot::Receiver<usize>> {
        None
    }

    fn activate(&self) {}

    fn is_active(&self) -> bool {
        true
    }

    fn visibility(&self) -> WindowVisibility {
        WindowVisibility::Visible
    }

    fn is_hovered(&self) -> bool {
        true
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Transparent
    }

    fn set_title(&mut self, title: &str) {
        self.0.borrow_mut().title = title.to_owned();
    }

    fn get_title(&self) -> String {
        self.0.borrow().title.clone()
    }

    fn set_background_appearance(&self, _background: WindowBackgroundAppearance) {}

    fn minimize(&self) {}

    fn zoom(&self) {}

    fn toggle_fullscreen(&self) {}

    fn is_fullscreen(&self) -> bool {
        false
    }

    fn on_request_frame(&self, callback: FrameCallback) {
        self.0.borrow_mut().on_frame = Some(callback);
    }

    fn on_input(&self, callback: InputCallback) {
        self.0.borrow_mut().on_input = Some(callback);
    }

    fn on_active_status_change(&self, _callback: Box<dyn FnMut(bool)>) {}

    fn on_visibility_change(&self, _callback: Box<dyn FnMut(WindowVisibility)>) {}

    fn on_hover_status_change(&self, _callback: Box<dyn FnMut(bool)>) {}

    fn on_resize(&self, callback: ResizeCallback) {
        self.0.borrow_mut().on_resize = Some(callback);
    }

    fn on_moved(&self, _callback: Box<dyn FnMut()>) {}

    fn on_display_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn on_should_close(&self, _callback: Box<dyn FnMut() -> bool>) {}

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        self.0.borrow_mut().on_close = Some(callback);
    }

    fn on_hit_test_window_control(&self, _callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
    }

    fn on_appearance_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn draw(&self, scene: &Scene) {
        let mut state = self.0.borrow_mut();
        let viewport = (
            state.bounds.size.width.as_f32() * state.scale,
            state.bounds.size.height.as_f32() * state.scale,
        );
        state.drawn = Rc::new(crate::scene::convert(scene, &state.atlas, viewport));
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.0.borrow().atlas.clone()
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        None
    }
}

impl Drop for EmbedWindow {
    fn drop(&mut self) {
        let mut state = self.0.borrow_mut();
        state.closed = true;
        if let Some(on_close) = state.on_close.take() {
            drop(state);
            on_close();
        }
    }
}
