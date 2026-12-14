//! SVC 2.6's datagram encryption: AES-128-GCM with a random 12-byte IV
//! prepended to the ciphertext and a 16-byte tag appended, keyed with the
//! 16-byte secret the server hands out in `voicechat:secret`.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use rand::Rng;

pub const SECRET_LEN: usize = 16;
pub const IV_LEN: usize = 12;

pub fn encrypt(secret: &[u8; SECRET_LEN], plain: &[u8]) -> Vec<u8> {
    let mut iv = [0u8; IV_LEN];
    rand::rng().fill_bytes(&mut iv);
    encrypt_with_iv(secret, &iv, plain)
}

pub fn encrypt_with_iv(secret: &[u8; SECRET_LEN], iv: &[u8; IV_LEN], plain: &[u8]) -> Vec<u8> {
    let cipher = Aes128Gcm::new(secret.into());
    let body = cipher
        .encrypt(Nonce::from_slice(iv), plain)
        .expect("AES-GCM encryption of a bounded buffer");
    let mut out = Vec::with_capacity(IV_LEN + body.len());
    out.extend_from_slice(iv);
    out.extend_from_slice(&body);
    out
}

/// `None` for a wrong key, a damaged datagram or one too short to hold an IV.
pub fn decrypt(secret: &[u8; SECRET_LEN], payload: &[u8]) -> Option<Vec<u8>> {
    if payload.len() < IV_LEN {
        return None;
    }
    let (iv, body) = payload.split_at(IV_LEN);
    Aes128Gcm::new(secret.into())
        .decrypt(Nonce::from_slice(iv), body)
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_layout() {
        let key = [7u8; SECRET_LEN];
        let sealed = encrypt(&key, b"hello voice");
        assert_eq!(sealed.len(), IV_LEN + 11 + 16);
        assert_eq!(decrypt(&key, &sealed).as_deref(), Some(&b"hello voice"[..]));
        let fixed = encrypt_with_iv(&key, &[1; IV_LEN], b"x");
        assert_eq!(&fixed[..IV_LEN], &[1; IV_LEN]);
    }

    #[test]
    fn wrong_key_or_damage_is_rejected() {
        let key = [7u8; SECRET_LEN];
        let mut sealed = encrypt(&key, b"hello voice");
        assert!(decrypt(&[8u8; SECRET_LEN], &sealed).is_none());
        *sealed.last_mut().unwrap() ^= 1;
        assert!(decrypt(&key, &sealed).is_none());
        assert!(decrypt(&key, &[0; 5]).is_none());
    }
}
