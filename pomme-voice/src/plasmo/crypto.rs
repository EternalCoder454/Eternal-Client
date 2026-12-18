//! Plasmo Voice's encryption, from its public protocol: the client sends an
//! RSA public key (X.509) in its player info; the server answers with the
//! audio key wrapped by it (PKCS#1 v1.5). Audio frames are then AES/CBC
//! with PKCS#5 padding, each one a fresh 16-byte IV followed by the
//! ciphertext.

use aes_plasmo::Aes128;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use rand::Rng;
use rsa::Pkcs1v15Encrypt;

const IV_LEN: usize = 16;

/// The client's key pair for one connection.
pub struct KeyPair {
    private: rsa::PrivateKey,
    /// The public half as Java's `PublicKey.getEncoded()` gives it.
    pub public_der: Vec<u8>,
}

impl KeyPair {
    /// A 2048-bit key, as Plasmo's client makes. Takes a moment: call it off
    /// the main thread.
    pub fn generate() -> Option<Self> {
        use rsa::pkcs8::EncodePublicKey;
        let private = rsa::PrivateKey::new(&mut rand::rng(), 2048).ok()?;
        let public_der = private.to_public_key().to_public_key_der().ok()?.into_vec();
        Some(Self {
            private,
            public_der,
        })
    }

    /// The audio key the server wrapped with this key's public half.
    pub fn unwrap_key(&self, wrapped: &[u8]) -> Option<[u8; 16]> {
        let key = self.private.decrypt(Pkcs1v15Encrypt, wrapped).ok()?;
        key.try_into().ok()
    }
}

/// An AES-128 key, as Plasmo derives it from a random UUID (its two halves,
/// big-endian).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioKey(pub [u8; 16]);

impl AudioKey {
    pub fn encrypt(&self, data: &[u8]) -> Vec<u8> {
        let mut iv = [0u8; IV_LEN];
        rand::rng().fill_bytes(&mut iv);
        let cipher = cbc::Encryptor::<Aes128>::new(&self.0.into(), &iv.into());
        let sealed = cipher.encrypt_padded_vec::<cbc::cipher::block_padding::Pkcs7>(data);
        let mut out = Vec::with_capacity(IV_LEN + sealed.len());
        out.extend_from_slice(&iv);
        out.extend_from_slice(&sealed);
        out
    }

    pub fn decrypt(&self, data: &[u8]) -> Option<Vec<u8>> {
        if data.len() < IV_LEN * 2 || data.len() % IV_LEN != 0 {
            return None;
        }
        let (iv, body) = data.split_at(IV_LEN);
        let iv: [u8; IV_LEN] = iv.try_into().ok()?;
        let cipher = cbc::Decryptor::<Aes128>::new(&self.0.into(), &iv.into());
        cipher
            .decrypt_padded_vec::<cbc::cipher::block_padding::Pkcs7>(body)
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_round_trips_with_a_fresh_iv() {
        let key = AudioKey([7; 16]);
        let a = key.encrypt(b"opus frame");
        let b = key.encrypt(b"opus frame");
        assert_ne!(a, b, "each frame gets its own IV");
        assert_eq!(a.len(), 32);
        assert_eq!(key.decrypt(&a).unwrap(), b"opus frame");
        assert!(
            AudioKey([8; 16])
                .decrypt(&a)
                .is_none_or(|d| d != b"opus frame")
        );
        assert!(key.decrypt(&a[..20]).is_none());
    }

    #[test]
    fn the_wrapped_key_comes_back() {
        use rsa::pkcs8::DecodePublicKey;
        let pair = KeyPair::generate().unwrap();
        let public = rsa::PublicKey::from_public_key_der(&pair.public_der).unwrap();
        let wrapped = public
            .encrypt(&mut rand::rng(), Pkcs1v15Encrypt, &[3; 16])
            .unwrap();
        assert_eq!(pair.unwrap_key(&wrapped), Some([3; 16]));
    }
}
