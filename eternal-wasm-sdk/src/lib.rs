//! Eternal Client plugins in Rust, compiled to WebAssembly.
//!
//! ```ignore
//! use eternal_wasm_sdk::{self as eternal, event, ui};
//!
//! #[derive(Default)]
//! struct Mine;
//!
//! impl eternal::Plugin for Mine {
//!     fn event(&mut self, kind: u32, text: &str, _value: f64) -> bool {
//!         if kind == event::JOIN {
//!             ui::edit("debug", ui::Target::Text("fps".into()), ui::Action::Color([0.4, 1.0, 0.4, 1.0]));
//!         }
//!         false
//!     }
//! }
//!
//! eternal::plugin!(Mine);
//! ```
//!
//! Build with `cargo build --release --target wasm32-unknown-unknown` and
//! put the `.wasm` file in the profile's `plugins` folder. The plugin runs
//! sandboxed: it reaches the game only through the functions here.
//!
//! # Surfaces
//!
//! Every part of the interface is a surface edits can name: `hud`, `chat`,
//! `tab_list`, `subtitles`, `toasts`, `voice`, `debug` (F3's columns),
//! `debug.eternal`, `hud.autosave`, `benchmark`, and each screen as
//! `screen.<name>` (`screen.pause`, `screen.inventory`, `screen.creative`,
//! `screen.options_video`, `screen.title`...). `*` matches any run of
//! characters. [`ui::surfaces`] lists what last frame drew, with node ids.

use serde::Serialize;

/// The events [`Plugin::event`] gets: the native plugin API's.
pub mod event {
    /// 20 times a second while in a world.
    pub const TICK: u32 = 1;
    /// Each frame with the HUD shown.
    pub const HUD: u32 = 2;
    /// A chat message arrived; return true to hide it.
    pub const CHAT_RECEIVED: u32 = 3;
    /// The player sent a chat line or command; return true to keep it from
    /// the server.
    pub const CHAT_SEND: u32 = 4;
    /// A key was pressed in a world (`key.keyboard.h`); return true to
    /// keep the game from acting on it.
    pub const KEY_PRESSED: u32 = 5;
    pub const JOIN: u32 = 6;
    pub const LEAVE: u32 = 7;
    /// Each frame in a world; the value is the partial tick.
    pub const FRAME: u32 = 8;
    /// The mouse wheel; return true to keep it from the hotbar.
    pub const SCROLL: u32 = 9;
}

pub trait Plugin: Default {
    /// Once, when the plugin starts.
    fn load(&mut self) {}
    /// An [`event`]; return true to cancel it where it can be cancelled.
    fn event(&mut self, kind: u32, text: &str, value: f64) -> bool {
        let _ = (kind, text, value);
        false
    }
}

#[cfg(target_arch = "wasm32")]
mod host {
    #[link(wasm_import_module = "eternal")]
    unsafe extern "C" {
        pub fn log(ptr: *const u8, len: usize);
        pub fn show(ptr: *const u8, len: usize);
        pub fn send(ptr: *const u8, len: usize);
        pub fn ui_edit(ptr: *const u8, len: usize) -> i32;
        pub fn ui_clear();
        pub fn ui_surfaces(ptr: *mut u8, cap: usize) -> i32;
    }
}

/// Off WebAssembly (tests, the workspace build) the game is not there.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::missing_safety_doc)]
mod host {
    pub unsafe fn log(_: *const u8, _: usize) {}
    pub unsafe fn show(_: *const u8, _: usize) {}
    pub unsafe fn send(_: *const u8, _: usize) {}
    pub unsafe fn ui_edit(_: *const u8, _: usize) -> i32 {
        0
    }
    pub unsafe fn ui_clear() {}
    pub unsafe fn ui_surfaces(_: *mut u8, _: usize) -> i32 {
        0
    }
}

/// Writes to the game's log.
pub fn log(text: &str) {
    // SAFETY: the game reads `len` bytes at `ptr` during the call.
    unsafe { host::log(text.as_ptr(), text.len()) }
}

/// A chat line only the player sees.
pub fn show(text: &str) {
    // SAFETY: as in `log`.
    unsafe { host::show(text.as_ptr(), text.len()) }
}

/// A chat line or `/command` sent to the server.
pub fn send(text: &str) {
    // SAFETY: as in `log`.
    unsafe { host::send(text.as_ptr(), text.len()) }
}

pub mod ui {
    //! Editing the interface. Edits last until [`clear`] or the plugin
    //! stops; the game applies them every frame without calling back.

    use serde::Serialize;

    pub type Color = [f32; 4];

    #[derive(Clone, Debug, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Target {
        /// Node ids (`debug/left/fps`), or elements of a surface still built
        /// as elements (`hud/#3`); `*` matches any run of characters.
        Id(String),
        /// What draws text containing this.
        Text(String),
        /// `text`, `rect`, `image`, `item` or `tooltip`.
        Kind(String),
        /// The whole surface.
        All,
    }

    #[derive(Clone, Debug, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Action {
        Hide,
        /// GUI pixels.
        Move {
            dx: f32,
            dy: f32,
        },
        Scale(f32),
        Color(Color),
        Text(String),
        /// Draws `Node` over the surface, placed against the screen.
        Insert(Node),
    }

    #[derive(Clone, Copy, Debug, Default, Serialize)]
    pub enum Size {
        #[default]
        Auto,
        Px(f32),
        Fill,
    }

    #[derive(Clone, Copy, Debug, Default, Serialize)]
    pub enum Axis {
        Row,
        #[default]
        Column,
    }

    #[derive(Clone, Copy, Debug, Default, Serialize)]
    pub enum Align {
        #[default]
        Start,
        Center,
        End,
    }

    #[derive(Clone, Copy, Debug, Serialize)]
    pub enum Anchor {
        TopLeft,
        Top,
        TopRight,
        Left,
        Center,
        Right,
        BottomLeft,
        Bottom,
        BottomRight,
    }

    #[derive(Clone, Debug, Serialize)]
    pub struct Style {
        pub axis: Axis,
        pub gap: f32,
        /// Left, top, right, bottom.
        pub padding: [f32; 4],
        pub width: Size,
        pub height: Size,
        pub align: Align,
        pub anchor: Option<Anchor>,
        pub offset: (f32, f32),
        pub scale: f32,
        pub background: Option<Color>,
        pub visible: bool,
    }

    impl Default for Style {
        fn default() -> Self {
            Self {
                axis: Axis::Column,
                gap: 0.0,
                padding: [0.0; 4],
                width: Size::Auto,
                height: Size::Auto,
                align: Align::Start,
                anchor: None,
                offset: (0.0, 0.0),
                scale: 1.0,
                background: None,
                visible: true,
            }
        }
    }

    #[derive(Clone, Debug, Serialize)]
    pub struct Span {
        pub text: String,
        pub color: Color,
    }

    #[derive(Clone, Debug, Default, Serialize)]
    pub enum Content {
        #[default]
        None,
        Text {
            spans: Vec<Span>,
            shadow: bool,
        },
        Rect {
            color: Color,
        },
        /// A GUI sprite by name, as `Hotbar` or `HeartFull`.
        Sprite {
            sprite: String,
            w: f32,
            h: f32,
            tint: Color,
        },
    }

    #[derive(Clone, Debug, Default, Serialize)]
    pub struct Node {
        pub id: String,
        pub style: Style,
        pub content: Content,
        pub children: Vec<Node>,
    }

    impl Node {
        pub fn new(id: &str) -> Self {
            Self {
                id: id.to_owned(),
                ..Self::default()
            }
        }

        /// A line of text.
        pub fn text(id: &str, text: &str, color: Color) -> Self {
            Self::new(id).content(Content::Text {
                spans: vec![Span {
                    text: text.to_owned(),
                    color,
                }],
                shadow: true,
            })
        }

        pub fn style(mut self, f: impl FnOnce(&mut Style)) -> Self {
            f(&mut self.style);
            self
        }

        pub fn content(mut self, content: Content) -> Self {
            self.content = content;
            self
        }

        pub fn child(mut self, child: Node) -> Self {
            self.children.push(child);
            self
        }
    }

    #[derive(Serialize)]
    struct Edit<'a> {
        surface: &'a str,
        target: Target,
        action: Action,
    }

    /// Adds an edit to the surfaces matching `surface`; false if the game
    /// refused it.
    pub fn edit(surface: &str, target: Target, action: Action) -> bool {
        let json = super::to_json(&Edit {
            surface,
            target,
            action,
        });
        // SAFETY: the game reads `len` bytes at `ptr` during the call.
        unsafe { super::host::ui_edit(json.as_ptr(), json.len()) == 0 }
    }

    /// Draws `node` over the surfaces matching `surface`.
    pub fn insert(surface: &str, node: Node) -> bool {
        edit(surface, Target::All, Action::Insert(node))
    }

    /// Removes every edit this plugin made.
    pub fn clear() {
        // SAFETY: no arguments.
        unsafe { super::host::ui_clear() }
    }

    /// Last frame's surfaces and their node ids, texts and places, as
    /// JSON: `[{"name":"debug","nodes":[{"id":..,"rect":[x,y,w,h],"text":..
    /// }]}]`.
    pub fn surfaces() -> String {
        let mut buffer = vec![0u8; 16 * 1024];
        loop {
            // SAFETY: the game writes at most `cap` bytes at `ptr`.
            let len = unsafe { super::host::ui_surfaces(buffer.as_mut_ptr(), buffer.len()) };
            let len = usize::try_from(len).unwrap_or(0);
            if len <= buffer.len() {
                buffer.truncate(len);
                return String::from_utf8(buffer).unwrap_or_default();
            }
            buffer.resize(len, 0);
        }
    }
}

fn to_json(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

#[doc(hidden)]
pub fn __alloc(len: i32) -> i32 {
    let len = usize::try_from(len).unwrap_or(0);
    let boxed = vec![0u8; len].into_boxed_slice();
    Box::into_raw(boxed) as *mut u8 as usize as i32
}

/// Takes back what [`__alloc`] gave the game, as text.
///
/// # Safety
/// `ptr` and `len` are one [`__alloc`]'s, taken once.
#[doc(hidden)]
pub unsafe fn __take(ptr: i32, len: i32) -> String {
    let len = usize::try_from(len).unwrap_or(0);
    if len == 0 {
        return String::new();
    }
    // SAFETY: the caller's promise.
    let boxed = unsafe {
        Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            ptr as usize as *mut u8,
            len,
        ))
    };
    String::from_utf8_lossy(&boxed).into_owned()
}

/// Exports `$ty` (a [`Plugin`]) to the game.
#[macro_export]
macro_rules! plugin {
    ($ty:ty) => {
        ::std::thread_local! {
            static __ETERNAL_PLUGIN: ::std::cell::RefCell<$ty> =
                ::std::cell::RefCell::new(<$ty as ::core::default::Default>::default());
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn eternal_alloc(len: i32) -> i32 {
            $crate::__alloc(len)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn eternal_on_load() {
            __ETERNAL_PLUGIN.with_borrow_mut(|p| $crate::Plugin::load(p));
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn eternal_on_event(kind: i32, ptr: i32, len: i32, value: f64) -> i32 {
            // SAFETY: the game passes what `eternal_alloc` gave it, once.
            let text = unsafe { $crate::__take(ptr, len) };
            __ETERNAL_PLUGIN
                .with_borrow_mut(|p| $crate::Plugin::event(p, kind as u32, &text, value) as i32)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::ui::*;

    #[test]
    fn edits_serialize_as_the_game_reads_them() {
        let node = Node::text("label", "hi", [1.0; 4]).style(|s| {
            s.anchor = Some(Anchor::Top);
            s.width = Size::Px(40.0);
        });
        let json = super::to_json(&Action::Insert(node));
        assert!(json.starts_with(r#"{"insert":{"id":"label""#), "{json}");
        assert!(json.contains(r#""width":{"Px":40.0}"#), "{json}");
        assert_eq!(super::to_json(&Action::Hide), r#""hide""#);
        assert_eq!(super::to_json(&Target::Id("a/*".into())), r#"{"id":"a/*"}"#);
    }
}
