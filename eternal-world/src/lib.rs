//! Eternal: the client's world core (2026-12-15 crate split): block states
//! and their per-state rules and shapes, block positions and directions,
//! chunk storage and the light engine.
//!
//! How to add:
//! - **A per-block rule** (shape, light, behaviour by state): `block/`, with
//!   collision shapes in `block_shape.rs`.
//! - **Chunk storage or reading**: `chunk/`, `chunk.rs`, `chunk_reader.rs`.
//! - **Light**: `light/` (vanilla `LevelLightEngine`); keep the random-world
//!   tests passing, they compare against the reference engine.
//!
//! Test with `cargo test -p eternal-world`.

pub mod block;
pub mod block_shape;
pub mod chunk;
pub mod chunk_reader;
pub mod compass;
pub mod light;
pub mod local_time;
pub mod position;
