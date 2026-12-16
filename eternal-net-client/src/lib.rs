//! Eternal: the client's server connection (split from eternal-client-core,
//! 2026-12-16): transport, encryption and compression, login and
//! configuration, decoding play packets into `NetworkEvent`s (`net/`), and
//! Simple Voice Chat's session, audio and HUD (`voice/`).
//!
//! How to add a clientbound packet's effect: decode it in
//! `net/<area>_wire.rs`, turn it into a `NetworkEvent` in `net/handler.rs`,
//! then apply that event in `pomme-client/src/app/core/network.rs`
//! (`drain_network_events`).

pub mod net;
pub mod voice;
