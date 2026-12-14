//! Vanilla `Crypt` as the client uses it: the login key exchange, and the
//! AES/CFB8 stream every packet goes through once the server asks for
//! encryption.

use aes::Aes128;
use aes::cipher::inout::InOutBuf;
use aes::cipher::{Block, BlockCipherEncrypt, BlockModeEncrypt, KeyInit, KeyIvInit};
use rand::Rng;
use rand::rand_core::UnwrapErr;
use rand::rngs::SysRng;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, PublicKey};

pub type Encryptor = cfb8::Encryptor<Aes128>;

/// Eternal: the inbound AES/CFB8 stream. CFB8 decryption is parallel: the
/// keystream byte for position `i` is the first byte of AES over the 16
/// ciphertext bytes before it, all of which are already known. So many
/// positions go through `encrypt_blocks` at once, which the `aes` crate
/// pipelines on AES-NI, instead of one dependent block per byte (as the
/// `cfb8` crate does, the only way to encrypt). Same bytes out.
pub struct Decryptor {
    cipher: Aes128,
    /// The last 16 ciphertext bytes seen (the IV before any), the feedback
    /// register the next byte is decrypted with.
    window: [u8; 16],
}

impl Decryptor {
    /// Positions decrypted per batch: 4 KiB of blocks on the stack.
    const BATCH: usize = 256;

    pub fn new(key: &[u8; 16], iv: &[u8; 16]) -> Self {
        Self {
            cipher: Aes128::new(key.into()),
            window: *iv,
        }
    }

    pub fn decrypt(&mut self, bytes: &mut [u8]) {
        let mut history = [0u8; 16 + Self::BATCH];
        let mut blocks = [Block::<Aes128>::default(); Self::BATCH];
        for piece in bytes.chunks_mut(Self::BATCH) {
            let n = piece.len();
            history[..16].copy_from_slice(&self.window);
            history[16..16 + n].copy_from_slice(piece);
            for (i, block) in blocks[..n].iter_mut().enumerate() {
                block.copy_from_slice(&history[i..i + 16]);
            }
            self.cipher.encrypt_blocks(&mut blocks[..n]);
            for (byte, block) in piece.iter_mut().zip(&blocks[..n]) {
                *byte ^= block[0];
            }
            self.window.copy_from_slice(&history[n..n + 16]);
        }
    }
}

/// What `ClientHandshakePacketListenerImpl.handleHello` makes of the server's
/// hello: a fresh shared secret, and it and the server's challenge encrypted
/// to the server's public key.
pub struct KeyExchange {
    pub secret_key: [u8; 16],
    pub encrypted_secret_key: Vec<u8>,
    pub encrypted_challenge: Vec<u8>,
}

/// `Crypt.generateSecretKey` and `Crypt.encryptUsingKey`: a 128-bit AES key,
/// with RSA and PKCS#1 v1.5 padding to the DER-encoded `public_key`.
pub fn key_exchange(public_key: &[u8], challenge: &[u8]) -> Result<KeyExchange, String> {
    let mut random = UnwrapErr(SysRng);
    let mut secret_key = [0u8; 16];
    random.fill_bytes(&mut secret_key);
    let public_key = PublicKey::from_public_key_der(public_key).map_err(|e| e.to_string())?;
    let mut encrypt = |bytes: &[u8]| {
        public_key
            .encrypt(&mut random, Pkcs1v15Encrypt, bytes)
            .map_err(|e| e.to_string())
    };
    Ok(KeyExchange {
        secret_key,
        encrypted_secret_key: encrypt(&secret_key)?,
        encrypted_challenge: encrypt(challenge)?,
    })
}

/// `Crypt.getCipher("AES/CFB8/NoPadding")` for each direction: the secret is
/// both the key and the initial vector.
pub fn ciphers(secret_key: &[u8; 16]) -> (Encryptor, Decryptor) {
    (
        Encryptor::new(secret_key.into(), secret_key.into()),
        Decryptor::new(secret_key, secret_key),
    )
}

/// 26.4's AES/CFB8 ciphers, keyed and seeded per direction.
pub fn stream_ciphers(keys: &super::session_keys::StreamKeys) -> (Encryptor, Decryptor) {
    (
        Encryptor::new((&keys.outbound_key).into(), (&keys.outbound_iv).into()),
        Decryptor::new(&keys.inbound_key, &keys.inbound_iv),
    )
}

/// CFB8 works a byte at a time, so any length is a whole number of blocks.
pub fn encrypt(cipher: &mut Encryptor, bytes: &mut [u8]) {
    let (blocks, _) = InOutBuf::from(bytes).into_chunks();
    cipher.encrypt_blocks_inout(blocks);
}

pub fn decrypt(cipher: &mut Decryptor, bytes: &mut [u8]) {
    cipher.decrypt(bytes);
}

/// The server's end of the key exchange, for tests.
#[cfg(test)]
pub(super) struct ServerKey {
    private_key: rsa::PrivateKey,
    /// DER-encoded, as the hello carries it.
    pub public_key: Vec<u8>,
}

#[cfg(test)]
impl ServerKey {
    pub fn new() -> Self {
        use rsa::pkcs8::EncodePublicKey;

        let private_key = rsa::PrivateKey::new(&mut rand::rng(), 1024).unwrap();
        let public_key = private_key.to_public_key().to_public_key_der().unwrap();
        Self {
            public_key: public_key.into_vec(),
            private_key,
        }
    }

    pub fn decrypt(&self, bytes: &[u8]) -> Vec<u8> {
        self.private_key.decrypt(Pkcs1v15Encrypt, bytes).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes `javax.crypto`'s AES/CFB8/NoPadding gives for the same key
    /// and input, the stream carrying on from one packet to the next.
    #[test]
    fn the_stream_matches_javas_cipher_across_packets() {
        let (mut encryptor, mut decryptor) = ciphers(b"1234567890123456");
        let mut first: Vec<u8> = (0..10).collect();
        let mut second: Vec<u8> = (10..20).collect();
        encrypt(&mut encryptor, &mut first);
        encrypt(&mut encryptor, &mut second);
        assert_eq!(first, FIRST);
        assert_eq!(second, SECOND);

        decrypt(&mut decryptor, &mut first);
        decrypt(&mut decryptor, &mut second);
        assert_eq!(first, (0..10).collect::<Vec<u8>>());
        assert_eq!(second, (10..20).collect::<Vec<u8>>());
    }

    #[test]
    fn the_server_can_decrypt_the_secret_and_the_challenge() {
        let server = ServerKey::new();
        let challenge = [7, 3, 9, 1];
        let exchange = key_exchange(&server.public_key, &challenge).unwrap();

        assert_eq!(
            server.decrypt(&exchange.encrypted_secret_key),
            exchange.secret_key
        );
        assert_eq!(server.decrypt(&exchange.encrypted_challenge), challenge);
    }

    /// The batched decryptor against the `cfb8` crate's, on noise cut at odd
    /// places, state carried from one call to the next.
    #[test]
    fn batched_decrypt_matches_the_cfb8_crate() {
        use aes::cipher::BlockModeDecrypt;

        let mut seed = 0x9e37_79b9_u32;
        let mut noise = |len: usize| -> Vec<u8> {
            (0..len)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    (seed >> 11) as u8
                })
                .collect()
        };
        let key: [u8; 16] = noise(16).try_into().unwrap();
        let iv: [u8; 16] = noise(16).try_into().unwrap();
        for total in [0, 1, 15, 16, 17, 255, 256, 257, 511, 4097, 100_003] {
            let cipher = noise(total);
            let mut reference = cipher.clone();
            let (blocks, _) = InOutBuf::from(&mut reference[..]).into_chunks();
            cfb8::Decryptor::<Aes128>::new(&key.into(), &iv.into()).decrypt_blocks_inout(blocks);

            let mut ours = Decryptor::new(&key, &iv);
            let mut got = cipher.clone();
            let mut rest = &mut got[..];
            let mut cut = 1;
            while !rest.is_empty() {
                let take = cut.min(rest.len());
                let (head, tail) = rest.split_at_mut(take);
                ours.decrypt(head);
                rest = tail;
                cut = cut * 3 % 1013 + 1;
            }
            assert_eq!(got, reference, "{total} bytes");
        }
    }

    /// Decrypting what `Encryptor` wrote gives the input back, across calls.
    #[test]
    fn encrypt_then_batched_decrypt_round_trips() {
        let (mut enc, mut dec) = ciphers(b"0123456789abcdef");
        let plain: Vec<u8> = (0..70_000u32).map(|i| ((i * 31) >> 3) as u8).collect();
        let mut wire = plain.clone();
        encrypt(&mut enc, &mut wire);
        assert_ne!(wire, plain);
        let (a, b) = wire.split_at_mut(12_345);
        decrypt(&mut dec, a);
        decrypt(&mut dec, b);
        assert_eq!(wire, plain);
    }

    const FIRST: [u8; 10] = [117, 151, 183, 45, 229, 232, 43, 181, 121, 16];
    const SECOND: [u8; 10] = [185, 223, 129, 153, 173, 140, 133, 239, 59, 168];
}
