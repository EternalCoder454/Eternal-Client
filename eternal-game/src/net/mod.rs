//! The game state the network layer shares with the game: registries, item
//! encoding, the packet sender and the events it decodes.

pub mod chat_verify;
pub mod item_codec;
pub mod registry_holder;
pub mod sender;
pub mod server_event;

pub use eternal_http as http;
