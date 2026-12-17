//! True End-to-End Encryption (E2EE) for Eternal Friends DMs and 10-person
//! group chats using X25519 + HKDF-SHA256 + AES-256-GCM.
//!
//! Security properties:
//! - **What the server sees**: `eternal-friends` only stores public X25519 keys
//!   and opaque `e2ee1:` / `e2eeg1:` authenticated ciphertexts, and the server
//!   binary doesn't link this module. It does hand out the public keys, so a
//!   compromised server could offer its own key for a player: the client pins
//!   the first key it sees for each player and tells the player when one
//!   changes (`eternal-client-core`'s `friends::chat::learn_key`).
//! - **No forward secrecy**: keys are long-lived identity keys, so whoever
//!   later steals a player's key file can read the history stored for them.
//! - **Fresh per-message randomness**: Every DM derives a unique AES-256-GCM
//!   key from `HKDF-SHA256(DH(sk, pk), random_32B_salt, conv_info)` with a
//!   fresh 96-bit random nonce. Both sender and recipient can decrypt history.
//! - **Multi-recipient group envelopes**: Each group message encrypts the
//!   plaintext once with a fresh random 256-bit CEK and wraps the CEK
//!   individually for each current member (up to [`crate::MAX_GROUP_MEMBERS`]).
//!   Kicked/former members are cryptographically locked out immediately without
//!   stateful key-rotation round trips, and offline members decrypt history on
//!   reconnect.
//! - **Tamper resistance**: AES-256-GCM AAD binds the protocol domain,
//!   conversation/group ID, and sender/recipient UUIDs. Nothing stops the
//!   server re-sending an old envelope as a new message.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::{
    E2EE_DM_PREFIX, E2EE_GROUP_PREFIX, MAX_DM_CHARS, MAX_GROUP_MEMBERS, hyphenate_uuid,
    is_valid_identity_key,
};

const DM_VERSION: u8 = 1;
const GROUP_VERSION: u8 = 1;
const GROUP_SLOT_BYTES: usize = 16 + 48; // 16B member UUID + (32B wrapped CEK + 16B GCM tag)

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum E2eeError {
    InvalidKey,
    LowOrderKey,
    RandomnessFailed,
    EmptyMessage,
    MessageTooLong,
    TooManyRecipients,
    InvalidEnvelope,
    NotARecipient,
    DecryptFailed,
}

impl std::fmt::Display for E2eeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidKey => write!(f, "invalid encryption key"),
            Self::LowOrderKey => write!(f, "weak or invalid peer public key"),
            Self::RandomnessFailed => write!(f, "OS random number generator failed"),
            Self::EmptyMessage => write!(f, "empty message"),
            Self::MessageTooLong => write!(f, "message too long"),
            Self::TooManyRecipients => write!(f, "too many group recipients"),
            Self::InvalidEnvelope => write!(f, "invalid encrypted message envelope"),
            Self::NotARecipient => write!(f, "message was not encrypted for this key"),
            Self::DecryptFailed => write!(f, "could not decrypt message"),
        }
    }
}

impl std::error::Error for E2eeError {}

/// A player's local X25519 static identity keypair. Private bytes never leave
/// the client device and are zeroized on drop.
pub struct IdentityKeyPair {
    secret: StaticSecret,
    public: PublicKey,
}

impl IdentityKeyPair {
    /// Generates a fresh X25519 keypair from the OS CSPRNG.
    pub fn generate() -> Result<Self, E2eeError> {
        let mut raw = Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut *raw).map_err(|_| E2eeError::RandomnessFailed)?;
        Ok(Self::from_secret_bytes(*raw))
    }

    /// Reconstructs a keypair from 32 persisted secret bytes.
    pub fn from_secret_bytes(bytes: [u8; 32]) -> Self {
        let secret = StaticSecret::from(bytes);
        let public = PublicKey::from(&secret);
        Self { secret, public }
    }

    /// Secret bytes for local `0600` disk persistence (zeroized on drop).
    pub fn secret_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.secret.to_bytes())
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        *self.public.as_bytes()
    }

    /// Lowercase 64-character hex representation for wire transport.
    pub fn public_key_hex(&self) -> String {
        hex_encode(self.public.as_bytes())
    }

    fn dh(&self, peer_pub: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>, E2eeError> {
        if peer_pub.iter().all(|&b| b == 0) {
            return Err(E2eeError::LowOrderKey);
        }
        let shared = self.secret.diffie_hellman(&PublicKey::from(*peer_pub));
        if !shared.was_contributory() {
            return Err(E2eeError::LowOrderKey);
        }
        Ok(Zeroizing::new(*shared.as_bytes()))
    }
}

/// Parses a 64-character lowercase hex X25519 public key.
pub fn parse_public_key_hex(s: &str) -> Option<[u8; 32]> {
    if !is_valid_identity_key(s) {
        return None;
    }
    let b = s.as_bytes();
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(b[i * 2])?;
        let lo = hex_nibble(b[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

/// Encrypts a direct message for `peer_uuid` (using `peer_pub`), producing an
/// `e2ee1:<base64url>` envelope that BOTH sender and recipient can decrypt.
pub fn encrypt_dm(
    my_key: &IdentityKeyPair,
    my_uuid: &str,
    peer_uuid: &str,
    peer_pub: &[u8; 32],
    plaintext: &str,
) -> Result<String, E2eeError> {
    validate_plaintext(plaintext)?;
    let from = hyphenate_uuid(my_uuid);
    let to = hyphenate_uuid(peer_uuid);
    let shared = my_key.dh(peer_pub)?;

    let mut msg_salt = [0u8; 32];
    let mut nonce_bytes = [0u8; 12];
    getrandom::fill(&mut msg_salt).map_err(|_| E2eeError::RandomnessFailed)?;
    getrandom::fill(&mut nonce_bytes).map_err(|_| E2eeError::RandomnessFailed)?;

    let msg_key = derive_dm_key(&shared, &msg_salt, &from, &to);
    let aad = dm_aad(&from, &to);
    let cipher = Aes256Gcm::new_from_slice(&*msg_key).map_err(|_| E2eeError::InvalidKey)?;
    let ct = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: plaintext.as_bytes(),
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| E2eeError::DecryptFailed)?;

    let mut raw = Vec::with_capacity(1 + 32 + 12 + ct.len());
    raw.push(DM_VERSION);
    raw.extend_from_slice(&msg_salt);
    raw.extend_from_slice(&nonce_bytes);
    raw.extend_from_slice(&ct);

    let mut out = String::with_capacity(E2EE_DM_PREFIX.len() + raw.len().div_ceil(3) * 4);
    out.push_str(E2EE_DM_PREFIX);
    b64url_encode_into(&raw, &mut out);
    Ok(out)
}

/// Decrypts an `e2ee1:<base64url>` direct message envelope. Works for both the
/// recipient (`peer_pub` = sender's public key) and the sender reading history
/// (`peer_pub` = recipient's public key).
pub fn decrypt_dm(
    my_key: &IdentityKeyPair,
    from_uuid: &str,
    to_uuid: &str,
    peer_pub: &[u8; 32],
    envelope: &str,
) -> Result<String, E2eeError> {
    let payload_b64 = envelope
        .strip_prefix(E2EE_DM_PREFIX)
        .ok_or(E2eeError::InvalidEnvelope)?;
    let raw = b64url_decode(payload_b64).ok_or(E2eeError::InvalidEnvelope)?;
    // 1B version + 32B salt + 12B nonce + >=1B plaintext + 16B tag
    if raw.len() < 1 + 32 + 12 + 17 || raw[0] != DM_VERSION {
        return Err(E2eeError::InvalidEnvelope);
    }
    let msg_salt = &raw[1..33];
    let nonce_bytes = &raw[33..45];
    let ct = &raw[45..];

    let from = hyphenate_uuid(from_uuid);
    let to = hyphenate_uuid(to_uuid);
    let shared = my_key.dh(peer_pub)?;
    let msg_key = derive_dm_key(&shared, msg_salt, &from, &to);
    let aad = dm_aad(&from, &to);

    let cipher = Aes256Gcm::new_from_slice(&*msg_key).map_err(|_| E2eeError::InvalidKey)?;
    let pt = cipher
        .decrypt(
            Nonce::from_slice(nonce_bytes),
            Payload {
                msg: ct,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| E2eeError::DecryptFailed)?;
    String::from_utf8(pt).map_err(|_| E2eeError::DecryptFailed)
}

/// Encrypts a group chat message for up to [`MAX_GROUP_MEMBERS`] members using
/// a fresh per-message AES-256-GCM content key individually wrapped for each
/// recipient (automatically including the sender so history stays readable).
pub fn encrypt_group(
    my_key: &IdentityKeyPair,
    my_uuid: &str,
    group_id: &str,
    recipients: &[(&str, [u8; 32])],
    plaintext: &str,
) -> Result<String, E2eeError> {
    validate_plaintext(plaintext)?;
    let from = hyphenate_uuid(my_uuid);
    let my_id_bytes = parse_uuid_bytes(&from).ok_or(E2eeError::InvalidKey)?;

    // Deduplicate recipient list and always include sender for own history
    // decryption.
    let mut unique: Vec<(String, [u8; 16], [u8; 32])> = Vec::with_capacity(MAX_GROUP_MEMBERS);
    unique.push((from.clone(), my_id_bytes, my_key.public_key_bytes()));
    for &(u, pk) in recipients {
        let canon = hyphenate_uuid(u);
        let id_bytes = parse_uuid_bytes(&canon).ok_or(E2eeError::InvalidKey)?;
        if !unique.iter().any(|(_, existing, _)| *existing == id_bytes) {
            unique.push((canon, id_bytes, pk));
        }
    }
    if unique.len() > MAX_GROUP_MEMBERS {
        return Err(E2eeError::TooManyRecipients);
    }

    let mut cek = Zeroizing::new([0u8; 32]);
    let mut wrap_salt = [0u8; 32];
    let mut msg_nonce = [0u8; 12];
    getrandom::fill(&mut *cek).map_err(|_| E2eeError::RandomnessFailed)?;
    getrandom::fill(&mut wrap_salt).map_err(|_| E2eeError::RandomnessFailed)?;
    getrandom::fill(&mut msg_nonce).map_err(|_| E2eeError::RandomnessFailed)?;

    let msg_aad = group_msg_aad(group_id, &from);
    let msg_cipher = Aes256Gcm::new_from_slice(&*cek).map_err(|_| E2eeError::InvalidKey)?;
    let ct = msg_cipher
        .encrypt(
            Nonce::from_slice(&msg_nonce),
            Payload {
                msg: plaintext.as_bytes(),
                aad: msg_aad.as_bytes(),
            },
        )
        .map_err(|_| E2eeError::DecryptFailed)?;

    let mut raw = Vec::with_capacity(1 + 32 + 12 + 1 + unique.len() * GROUP_SLOT_BYTES + ct.len());
    raw.push(GROUP_VERSION);
    raw.extend_from_slice(&wrap_salt);
    raw.extend_from_slice(&msg_nonce);
    raw.push(unique.len() as u8);

    for (recip_uuid, recip_bytes, recip_pub) in &unique {
        let shared = my_key.dh(recip_pub)?;
        let (wrap_key, wrap_nonce) =
            derive_group_wrap_key(&shared, &wrap_salt, group_id, recip_uuid);
        let wrap_aad = group_wrap_aad(group_id, &from, recip_uuid);
        let wrap_cipher =
            Aes256Gcm::new_from_slice(&*wrap_key).map_err(|_| E2eeError::InvalidKey)?;
        let wrapped = wrap_cipher
            .encrypt(
                Nonce::from_slice(&wrap_nonce),
                Payload {
                    msg: &*cek,
                    aad: wrap_aad.as_bytes(),
                },
            )
            .map_err(|_| E2eeError::DecryptFailed)?;
        debug_assert_eq!(wrapped.len(), 48);
        raw.extend_from_slice(recip_bytes);
        raw.extend_from_slice(&wrapped);
    }
    raw.extend_from_slice(&ct);

    let mut out = String::with_capacity(E2EE_GROUP_PREFIX.len() + raw.len().div_ceil(3) * 4);
    out.push_str(E2EE_GROUP_PREFIX);
    b64url_encode_into(&raw, &mut out);
    Ok(out)
}

/// Decrypts an `e2eeg1:<base64url>` group chat envelope addressed to `my_uuid`.
pub fn decrypt_group(
    my_key: &IdentityKeyPair,
    my_uuid: &str,
    group_id: &str,
    from_uuid: &str,
    sender_pub: &[u8; 32],
    envelope: &str,
) -> Result<String, E2eeError> {
    let payload_b64 = envelope
        .strip_prefix(E2EE_GROUP_PREFIX)
        .ok_or(E2eeError::InvalidEnvelope)?;
    let raw = b64url_decode(payload_b64).ok_or(E2eeError::InvalidEnvelope)?;
    if raw.len() < 1 + 32 + 12 + 1 + GROUP_SLOT_BYTES + 17 || raw[0] != GROUP_VERSION {
        return Err(E2eeError::InvalidEnvelope);
    }
    let wrap_salt = &raw[1..33];
    let msg_nonce = &raw[33..45];
    let count = raw[45] as usize;
    if count == 0 || count > MAX_GROUP_MEMBERS {
        return Err(E2eeError::InvalidEnvelope);
    }
    let slots_start = 46;
    let slots_end = slots_start + count * GROUP_SLOT_BYTES;
    if raw.len() < slots_end + 17 {
        return Err(E2eeError::InvalidEnvelope);
    }

    let me = hyphenate_uuid(my_uuid);
    let from = hyphenate_uuid(from_uuid);
    let my_bytes = parse_uuid_bytes(&me).ok_or(E2eeError::InvalidKey)?;

    let mut wrapped_cek = None;
    for chunk in raw[slots_start..slots_end]
        .as_chunks::<GROUP_SLOT_BYTES>()
        .0
    {
        if chunk[..16] == my_bytes {
            wrapped_cek = Some(&chunk[16..64]);
            break;
        }
    }
    let wrapped_cek = wrapped_cek.ok_or(E2eeError::NotARecipient)?;

    let shared = my_key.dh(sender_pub)?;
    let (wrap_key, wrap_nonce) = derive_group_wrap_key(&shared, wrap_salt, group_id, &me);
    let wrap_aad = group_wrap_aad(group_id, &from, &me);
    let wrap_cipher = Aes256Gcm::new_from_slice(&*wrap_key).map_err(|_| E2eeError::InvalidKey)?;
    let cek_vec = wrap_cipher
        .decrypt(
            Nonce::from_slice(&wrap_nonce),
            Payload {
                msg: wrapped_cek,
                aad: wrap_aad.as_bytes(),
            },
        )
        .map_err(|_| E2eeError::DecryptFailed)?;
    let cek = Zeroizing::new(cek_vec);
    if cek.len() != 32 {
        return Err(E2eeError::DecryptFailed);
    }

    let ct = &raw[slots_end..];
    let msg_aad = group_msg_aad(group_id, &from);
    let msg_cipher = Aes256Gcm::new_from_slice(&cek).map_err(|_| E2eeError::InvalidKey)?;
    let pt = msg_cipher
        .decrypt(
            Nonce::from_slice(msg_nonce),
            Payload {
                msg: ct,
                aad: msg_aad.as_bytes(),
            },
        )
        .map_err(|_| E2eeError::DecryptFailed)?;
    String::from_utf8(pt).map_err(|_| E2eeError::DecryptFailed)
}

fn validate_plaintext(plaintext: &str) -> Result<(), E2eeError> {
    if plaintext.is_empty() {
        return Err(E2eeError::EmptyMessage);
    }
    if plaintext.chars().count() > MAX_DM_CHARS {
        return Err(E2eeError::MessageTooLong);
    }
    Ok(())
}

fn derive_dm_key(shared: &[u8; 32], salt: &[u8], a: &str, b: &str) -> Zeroizing<[u8; 32]> {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let info = format!("eternal-dm-v1|{lo}|{hi}");
    let hk = Hkdf::<Sha256>::new(Some(salt), shared);
    let mut okm = Zeroizing::new([0u8; 32]);
    hk.expand(info.as_bytes(), &mut *okm)
        .expect("32-byte HKDF-SHA256 expand");
    okm
}

fn dm_aad(from: &str, to: &str) -> String {
    format!("eternal-dm-v1|{from}|{to}")
}

fn derive_group_wrap_key(
    shared: &[u8; 32],
    salt: &[u8],
    group_id: &str,
    recipient: &str,
) -> (Zeroizing<[u8; 32]>, [u8; 12]) {
    let info = format!("eternal-grp-wrap-v1|{group_id}|{recipient}");
    let hk = Hkdf::<Sha256>::new(Some(salt), shared);
    let mut okm = Zeroizing::new([0u8; 44]);
    hk.expand(info.as_bytes(), &mut *okm)
        .expect("44-byte HKDF-SHA256 expand");
    let mut key = Zeroizing::new([0u8; 32]);
    let mut nonce = [0u8; 12];
    key.copy_from_slice(&okm[..32]);
    nonce.copy_from_slice(&okm[32..44]);
    (key, nonce)
}

fn group_wrap_aad(group_id: &str, from: &str, recipient: &str) -> String {
    format!("eternal-grp-wrap-v1|{group_id}|{from}|{recipient}")
}

fn group_msg_aad(group_id: &str, from: &str) -> String {
    format!("eternal-grp-v1|{group_id}|{from}")
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn parse_uuid_bytes(s: &str) -> Option<[u8; 16]> {
    let b = s.as_bytes();
    if b.len() != 36 || b[8] != b'-' || b[13] != b'-' || b[18] != b'-' || b[23] != b'-' {
        return None;
    }
    const OFFSETS: [usize; 16] = [0, 2, 4, 6, 9, 11, 14, 16, 19, 21, 24, 26, 28, 30, 32, 34];
    let mut out = [0u8; 16];
    for (i, &pos) in OFFSETS.iter().enumerate() {
        let hi = hex_nibble(b[pos])?;
        let lo = hex_nibble(b[pos + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64url_encode_into(src: &[u8], out: &mut String) {
    let mut i = 0;
    while i + 3 <= src.len() {
        let n = ((src[i] as u32) << 16) | ((src[i + 1] as u32) << 8) | (src[i + 2] as u32);
        out.push(B64URL[((n >> 18) & 63) as usize] as char);
        out.push(B64URL[((n >> 12) & 63) as usize] as char);
        out.push(B64URL[((n >> 6) & 63) as usize] as char);
        out.push(B64URL[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = src.len() - i;
    if rem == 1 {
        let n = (src[i] as u32) << 16;
        out.push(B64URL[((n >> 18) & 63) as usize] as char);
        out.push(B64URL[((n >> 12) & 63) as usize] as char);
    } else if rem == 2 {
        let n = ((src[i] as u32) << 16) | ((src[i + 1] as u32) << 8);
        out.push(B64URL[((n >> 18) & 63) as usize] as char);
        out.push(B64URL[((n >> 12) & 63) as usize] as char);
        out.push(B64URL[((n >> 6) & 63) as usize] as char);
    }
}

fn b64url_val(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some((b - b'A') as u32),
        b'a'..=b'z' => Some((b - b'a' + 26) as u32),
        b'0'..=b'9' => Some((b - b'0' + 52) as u32),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

fn b64url_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((b.len() * 3) / 4);
    let mut i = 0;
    while i + 4 <= b.len() {
        let n = (b64url_val(b[i])? << 18)
            | (b64url_val(b[i + 1])? << 12)
            | (b64url_val(b[i + 2])? << 6)
            | b64url_val(b[i + 3])?;
        out.push(((n >> 16) & 0xff) as u8);
        out.push(((n >> 8) & 0xff) as u8);
        out.push((n & 0xff) as u8);
        i += 4;
    }
    let rem = b.len() - i;
    if rem == 2 {
        let v0 = b64url_val(b[i])?;
        let v1 = b64url_val(b[i + 1])?;
        if (v1 & 0x0f) != 0 {
            return None;
        }
        let n = (v0 << 18) | (v1 << 12);
        out.push(((n >> 16) & 0xff) as u8);
    } else if rem == 3 {
        let v0 = b64url_val(b[i])?;
        let v1 = b64url_val(b[i + 1])?;
        let v2 = b64url_val(b[i + 2])?;
        if (v2 & 0x03) != 0 {
            return None;
        }
        let n = (v0 << 18) | (v1 << 12) | (v2 << 6);
        out.push(((n >> 16) & 0xff) as u8);
        out.push(((n >> 8) & 0xff) as u8);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{is_valid_e2ee_dm, is_valid_e2ee_group};

    const ALICE: &str = "11111111-1111-1111-1111-111111111111";
    const BOB: &str = "22222222-2222-2222-2222-222222222222";

    #[test]
    fn dm_encrypt_decrypt_roundtrip_and_tamper_detection() {
        let alice = IdentityKeyPair::generate().unwrap();
        let bob = IdentityKeyPair::generate().unwrap();
        let carol = IdentityKeyPair::generate().unwrap();

        let env1 =
            encrypt_dm(&alice, ALICE, BOB, &bob.public_key_bytes(), "meet at spawn").unwrap();
        let env2 =
            encrypt_dm(&alice, ALICE, BOB, &bob.public_key_bytes(), "meet at spawn").unwrap();

        assert!(is_valid_e2ee_dm(&env1));
        assert!(!env1.contains("meet at spawn"));
        // Fresh random salt + nonce guarantees semantic security (distinct
        // ciphertexts).
        assert_ne!(env1, env2);

        // Recipient Bob decrypts cleanly.
        assert_eq!(
            decrypt_dm(&bob, ALICE, BOB, &alice.public_key_bytes(), &env1).unwrap(),
            "meet at spawn"
        );
        // Sender Alice can also decrypt her own history.
        assert_eq!(
            decrypt_dm(&alice, ALICE, BOB, &bob.public_key_bytes(), &env1).unwrap(),
            "meet at spawn"
        );
        // Eve / Carol cannot decrypt.
        assert!(decrypt_dm(&carol, ALICE, BOB, &alice.public_key_bytes(), &env1).is_err());
        // Sender spoofing (swapped AAD) fails authentication.
        assert!(decrypt_dm(&bob, BOB, ALICE, &alice.public_key_bytes(), &env1).is_err());
        // Bit flip in ciphertext fails authentication.
        let mut tampered = env1.into_bytes();
        let last = tampered.len() - 1;
        tampered[last] = if tampered[last] == b'A' { b'B' } else { b'A' };
        let tampered = String::from_utf8(tampered).unwrap();
        assert!(decrypt_dm(&bob, ALICE, BOB, &alice.public_key_bytes(), &tampered).is_err());
    }

    #[test]
    fn group_10_member_e2ee_roundtrip_and_kick_isolation() {
        let gid = "0123456789abcdef0123456789abcdef";
        let keys: Vec<IdentityKeyPair> = (0..11)
            .map(|_| IdentityKeyPair::generate().unwrap())
            .collect();
        let uuids: Vec<String> = (0..11)
            .map(|i| format!("00000000-0000-4000-8000-{i:012x}"))
            .collect();
        // Encrypt for members 0..10 (10 members max; member 10 is an outsider /
        // kicked user).
        let recipients: Vec<(&str, [u8; 32])> = (0..10)
            .map(|i| (uuids[i].as_str(), keys[i].public_key_bytes()))
            .collect();
        let env = encrypt_group(&keys[0], &uuids[0], gid, &recipients, "raid at 9pm").unwrap();

        assert!(is_valid_e2ee_group(&env));
        assert!(!env.contains("raid at 9pm"));

        // Every member (including sender 0) decrypts cleanly.
        for i in 0..10 {
            let pt = decrypt_group(
                &keys[i],
                &uuids[i],
                gid,
                &uuids[0],
                &keys[0].public_key_bytes(),
                &env,
            )
            .unwrap();
            assert_eq!(pt, "raid at 9pm");
        }
        // Outsider / kicked member 10 is cryptographically locked out.
        assert_eq!(
            decrypt_group(
                &keys[10],
                &uuids[10],
                gid,
                &uuids[0],
                &keys[0].public_key_bytes(),
                &env,
            ),
            Err(E2eeError::NotARecipient)
        );
        // Cross-group replay fails AAD check.
        assert!(
            decrypt_group(
                &keys[1],
                &uuids[1],
                "ffffffffffffffffffffffffffffffff",
                &uuids[0],
                &keys[0].public_key_bytes(),
                &env,
            )
            .is_err()
        );
    }

    #[test]
    fn plaintext_is_rejected_by_validators() {
        assert!(!is_valid_e2ee_dm("hello world"));
        assert!(!is_valid_e2ee_dm("e2ee1:too_short"));
        assert!(!is_valid_e2ee_group("hello group"));
        assert!(!is_valid_identity_key(&"0".repeat(64)));
        let kp = IdentityKeyPair::generate().unwrap();
        assert!(is_valid_identity_key(&kp.public_key_hex()));
        assert_eq!(
            parse_public_key_hex(&kp.public_key_hex()),
            Some(kp.public_key_bytes())
        );
    }
}
