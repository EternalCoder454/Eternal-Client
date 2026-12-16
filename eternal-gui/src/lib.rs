//! The game's retained UI.
//!
//! Every frame the game's interface reaches the renderer as one list of
//! [`MenuElement`]s. This crate adds three things on top of that list:
//!
//! - **Surfaces** ([`frame`]): each part of the interface (the HUD, the F3
//!   overlay, a screen, the toasts...) marks where its elements start, so
//!   anything can name "the HUD" or "the pause screen".
//! - **A node tree** ([`tree`]): parts built as [`Node`]s get stable ids
//!   (`debug/left/fps`), flex-style layout in GUI pixels, and a per-surface
//!   cache that skips layout and lowering while nothing changed.
//! - **Edits** ([`edit`]): rules that hide, move, scale, recolour or retext a
//!   node or element, or insert new nodes, on any surface. Plugins (WASM, in
//!   `eternal-wasm`) make them; tree surfaces take them by id before layout,
//!   the others by element after they are built.
//!
//! Surfaces still built as element lists are edited by what they draw: their
//! elements' kinds, texts, positions and indices. Moving a surface onto
//! nodes gives it ids and layout without changing what edits can reach.

pub mod edit;
pub mod frame;
pub mod tree;

pub use edit::{Action, Edit, Target};
pub use eternal_render::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
pub use frame::{Metrics, group, group_end, mark, slug};
pub use tree::{Align, Anchor, Axis, Content, Node, Size, Style};
