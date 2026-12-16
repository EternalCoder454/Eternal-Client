//! Eternal: the vanilla entity and block-entity models (2026-12-15 crate
//! split): part trees, poses and per-mob animation, independent of the
//! client's world and renderer.
//!
//! How to add:
//! - **A mob model**: a `bake_<mob>_model` in the `entity_model/` file for its
//!   family (e.g. `entity_model/golem_models.rs`), following vanilla's
//!   `<Mob>Model.createBodyLayer`.
//! - **A pose**: a rig in `rigs/<mob>.jpm`, written by `tools/rig-gen/gen.py`
//!   (`python3 tools/rig-gen/gen.py`), run by `rig.rs`. Keyframe animations
//!   (vanilla `KeyframeAnimation`) are JSON in `rigs/keyframes/`, listed in
//!   `entity_model/keyframes.rs`.
//! - **A block entity model**: `block_entity_model.rs` or
//!   `block_entity_model_more.rs`.
//!
//! Test with `cargo test -p eternal-models` (`rig::` compares every rig with
//! the reference poses), then `tests/ingame/entities/` scripts.

pub mod block_entity_model;
pub mod block_entity_model_more;
pub mod entity_model;
pub mod optifine_entity;
pub mod rig; // Eternal: vanilla poses as data
