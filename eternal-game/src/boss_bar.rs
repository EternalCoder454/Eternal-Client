//! A boss bar change as the server sends it (Eternal: from the boss bar
//! overlay, 2026-12-15 crate split).

use eternal_text::text_span::TextSpan;
use pomme_protocol::hud::BossFlags;

/// A decoded `ClientboundBossEvent` operation, mirroring the packet's
/// `Handler` dispatch.
pub enum BossBarOp {
    Add {
        name: Vec<TextSpan>,
        progress: f32,
        color: u8,
        overlay: u8,
        flags: BossFlags,
    },
    Remove,
    UpdateProgress(f32),
    UpdateName(Vec<TextSpan>),
    UpdateStyle {
        color: u8,
        overlay: u8,
    },
    UpdateProperties(BossFlags),
}
