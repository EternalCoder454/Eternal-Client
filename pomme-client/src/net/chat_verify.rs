//! Checking other players' signed chat (vanilla `SignedMessageValidator`)
//! (Eternal: the half of `chat_security` the tab list keeps, 2026-12-15
//! crate split).

use rsa::PublicKey;
use rsa::pkcs1v15::Pkcs1v15Sign;
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

pub const PROFILE_KEY_EXPIRY_GRACE_MS: u64 = 8 * 60 * 60 * 1000;

/// Vanilla `SignedMessageBody`'s signed fields.
pub struct SignedBody<'a> {
    pub content: &'a str,
    pub timestamp_ms: i64,
    pub salt: i64,
    pub last_seen: &'a [[u8; 256]],
}

/// The bytes vanilla `SignedMessageLink.updateSignature` and
/// `SignedMessageBody.updateSignature` feed the signature.
pub fn signed_payload(
    sender: Uuid,
    session_id: Uuid,
    index: i32,
    body: &SignedBody<'_>,
) -> Option<Vec<u8>> {
    let content = body.content.as_bytes();
    let mut payload = Vec::with_capacity(64 + content.len() + body.last_seen.len() * 256);
    payload.extend_from_slice(&1_i32.to_be_bytes());
    payload.extend_from_slice(sender.as_bytes());
    payload.extend_from_slice(session_id.as_bytes());
    payload.extend_from_slice(&index.to_be_bytes());
    payload.extend_from_slice(&body.salt.to_be_bytes());
    payload.extend_from_slice(&body.timestamp_ms.div_euclid(1000).to_be_bytes());
    payload.extend_from_slice(&i32::try_from(content.len()).ok()?.to_be_bytes());
    payload.extend_from_slice(content);
    payload.extend_from_slice(&i32::try_from(body.last_seen.len()).ok()?.to_be_bytes());
    for signature in body.last_seen {
        payload.extend_from_slice(signature);
    }
    Some(payload)
}

#[derive(Clone, Debug)]
pub struct ValidatedChatSession {
    pub session_id: Uuid,
    pub expires_at_ms: u64,
    pub public_key: PublicKey,
}

impl ValidatedChatSession {
    pub fn expired_with_grace(&self, now_ms: u64) -> bool {
        now_ms
            > self
                .expires_at_ms
                .saturating_add(PROFILE_KEY_EXPIRY_GRACE_MS)
    }
}

#[derive(Clone, Debug)]
pub struct SignedChatBody {
    pub content: String,
    pub timestamp_ms: i64,
    pub salt: i64,
    pub last_seen: Vec<[u8; 256]>,
    pub message_index: i32,
    /// Unfiltered trust inputs, resolved with the receipt-time input bindings.
    pub decorated_content: Box<pomme_text::Component>,
    pub decorated_signed_content: Box<pomme_text::Component>,
    pub modified_style: bool,
    pub fully_filtered: bool,
}

pub fn verify_player_message(
    session: &ValidatedChatSession,
    sender: Uuid,
    body: &SignedChatBody,
    signature: &[u8; 256],
) -> bool {
    let Some(payload) = signed_payload(
        sender,
        session.session_id,
        body.message_index,
        &SignedBody {
            content: &body.content,
            timestamp_ms: body.timestamp_ms,
            salt: body.salt,
            last_seen: &body.last_seen,
        },
    ) else {
        return false;
    };
    let digest = Sha256::digest(&payload);
    session
        .public_key
        .verify(Pkcs1v15Sign::new::<Sha256>(), digest.as_ref(), signature)
        .is_ok()
}
