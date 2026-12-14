//! The login key exchange 26.4 (protocol 778) introduced, replacing the RSA +
//! shared-secret handshake (`crypt::key_exchange`) older servers use.
//!
//! Vanilla `SessionKeyExchange`: the server sends an X25519 public key in
//! `ClientboundKeyPacket`, the client answers with its own, and both derive
//! four keys from the agreed secret with HKDF-SHA256:
//!
//! - `a_to_b` / `b_to_a`: the AES-128 keys of each direction's AES/CFB8 stream
//!   (the server is side A, the client side B),
//! - `authenticate`: the HMAC key of the hash the session server is told,
//! - `verify`: the HMAC key of the integrity digest `ServerboundKeyPacket`
//!   carries.
//!
//! Each direction's IV comes from a `java.util.Random` seeded with
//! `Arrays.hashCode(integrityDigest)`.

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use rand::Rng;
use rand::rand_core::UnwrapErr;
use rand::rngs::SysRng;
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

type HmacSha256 = Hmac<Sha256>;

/// `SessionKeyExchange.SALT`: three big-endian longs after the server's salt.
const SALT_LONGS: [i64; 3] = [
    3195254534265565831,
    8302438179253405948,
    6794457759077931664,
];
/// `SessionKeys.DIGEST_SEPARATOR`.
const SEPARATOR: u8 = b'+';
/// The DER prefix of an X.509 `SubjectPublicKeyInfo` holding an X25519 key
/// (OID 1.3.101.110), which Java's `PublicKey.getEncoded()` writes.
const X25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00,
];

/// Both directions' AES/CFB8 keys and IVs, from the client's side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamKeys {
    /// Server to client (`a_to_b`).
    pub inbound_key: [u8; 16],
    pub inbound_iv: [u8; 16],
    /// Client to server (`b_to_a`).
    pub outbound_key: [u8; 16],
    pub outbound_iv: [u8; 16],
}

/// What the client makes of `ClientboundKeyPacket`.
#[derive(Clone, Debug)]
pub struct KeyExchange {
    /// The client's X25519 public key, X.509 encoded, for
    /// `ServerboundKeyPacket`.
    pub client_key: Vec<u8>,
    /// The integrity digest `ServerboundKeyPacket` carries.
    pub signature: [u8; 32],
    /// The `serverId` hash for the session server's `join`.
    pub server_hash: String,
    pub stream_keys: StreamKeys,
}

pub struct KeyExchangeParams<'a> {
    /// The client's peer name: the username it logged in with.
    pub username: &'a str,
    pub protocol: i32,
    pub salt: i64,
    pub should_authenticate: bool,
    /// The server's peer name, `ClientboundKeyPacket.serverId`.
    pub server_id: &'a str,
    /// `ClientboundKeyPacket`'s X.509-encoded X25519 key.
    pub server_key: &'a [u8],
}

/// The client's side of the exchange, with a fresh key pair.
pub fn key_exchange(params: &KeyExchangeParams) -> Result<KeyExchange, String> {
    let mut secret = [0u8; 32];
    UnwrapErr(SysRng).fill_bytes(&mut secret);
    key_exchange_with_secret(params, secret)
}

fn key_exchange_with_secret(
    params: &KeyExchangeParams,
    secret: [u8; 32],
) -> Result<KeyExchange, String> {
    let server_public = decode_spki(params.server_key)?;
    let secret = StaticSecret::from(secret);
    let client_public = PublicKey::from(&secret);
    let shared = secret.diffie_hellman(&server_public);
    if !shared.was_contributory() {
        return Err("the key agreement produced a weak shared secret".into());
    }

    let client_key = encode_spki(client_public.as_bytes());
    let (name_a, key_a) = (params.server_id, params.server_key);
    let (name_b, key_b) = (params.username, client_key.as_slice());
    let connection = format!("a={name_a};b={name_b};protocol={}", params.protocol);
    let peers = format!("a={name_a};b={name_b}");

    let mut salt = params.salt.to_be_bytes().to_vec();
    for l in SALT_LONGS {
        salt.extend_from_slice(&l.to_be_bytes());
    }
    let hkdf = Hkdf::<Sha256>::new(Some(&salt), shared.as_bytes());
    let expand = |info: String, out: &mut [u8]| {
        hkdf.expand(info.as_bytes(), out)
            .map_err(|_| "HKDF output too long".to_owned())
    };
    let mut a_to_b = [0u8; 16];
    let mut b_to_a = [0u8; 16];
    let mut authenticate = [0u8; 32];
    let mut verify = [0u8; 32];
    expand(format!("a_to_b;{connection}"), &mut a_to_b)?;
    expand(format!("b_to_a;{connection}"), &mut b_to_a)?;
    expand(format!("authenticate;{peers}"), &mut authenticate)?;
    expand(format!("verify;{peers}"), &mut verify)?;

    // `SessionKeys.computeIntegrityDigest`.
    let signature: [u8; 32] = hmac(
        &verify,
        &[
            &params.protocol.to_be_bytes(),
            &params.salt.to_be_bytes(),
            &[if params.should_authenticate { 1 } else { 2 }],
            name_a.as_bytes(),
            key_a,
            name_b.as_bytes(),
            key_b,
        ],
    );
    // `SessionKeys.computeKeysAuthenticationDigest`.
    let auth_digest = hmac(&authenticate, &[key_a, key_b]);
    let server_hash = base32_hex(&auth_digest[..25]);

    // `StreamCryptoUtils.IVGenerator(integrityDigest).generatePair()`.
    let mut random = JavaRandom::new(i64::from(java_array_hash(&signature)));
    let mut inbound_iv = [0u8; 16];
    let mut outbound_iv = [0u8; 16];
    random.next_bytes(&mut inbound_iv);
    random.next_bytes(&mut outbound_iv);

    Ok(KeyExchange {
        client_key,
        signature,
        server_hash,
        stream_keys: StreamKeys {
            inbound_key: a_to_b,
            inbound_iv,
            outbound_key: b_to_a,
            outbound_iv,
        },
    })
}

/// HMAC-SHA256 over `parts` joined by [`SEPARATOR`].
fn hmac(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key).expect("HMAC takes any key length");
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            mac.update(&[SEPARATOR]);
        }
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

fn decode_spki(der: &[u8]) -> Result<PublicKey, String> {
    let key: [u8; 32] = der
        .strip_prefix(&X25519_SPKI_PREFIX)
        .and_then(|k| k.try_into().ok())
        .ok_or("the server sent an invalid X25519 public key")?;
    Ok(PublicKey::from(key))
}

fn encode_spki(key: &[u8; 32]) -> Vec<u8> {
    let mut out = X25519_SPKI_PREFIX.to_vec();
    out.extend_from_slice(key);
    out
}

/// RFC 4648 base32hex, upper case and `=` padded, as Apache Commons Codec
/// writes it.
fn base32_hex(data: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
    let mut out = String::new();
    for chunk in data.chunks(5) {
        let mut buf = [0u8; 8];
        buf[3..3 + chunk.len()].copy_from_slice(chunk);
        let bits = u64::from_be_bytes(buf);
        let chars = (chunk.len() * 8).div_ceil(5);
        for i in 0..8 {
            out.push(if i < chars {
                ALPHABET[((bits >> (35 - i * 5)) & 31) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// `java.util.Arrays.hashCode(byte[])`.
fn java_array_hash(data: &[u8]) -> i32 {
    data.iter().fold(1i32, |h, &b| {
        h.wrapping_mul(31).wrapping_add(i32::from(b as i8))
    })
}

/// As much of `java.util.Random` as `nextBytes` needs.
struct JavaRandom {
    seed: i64,
}

impl JavaRandom {
    const MULTIPLIER: i64 = 0x5DEECE66D;
    const MASK: i64 = (1 << 48) - 1;

    fn new(seed: i64) -> Self {
        Self {
            seed: (seed ^ Self::MULTIPLIER) & Self::MASK,
        }
    }

    fn next_int(&mut self) -> i32 {
        self.seed = self.seed.wrapping_mul(Self::MULTIPLIER).wrapping_add(0xB) & Self::MASK;
        (self.seed >> 16) as i32
    }

    fn next_bytes(&mut self, out: &mut [u8]) {
        for chunk in out.chunks_mut(4) {
            let mut rnd = self.next_int();
            for byte in chunk {
                *byte = rnd as u8;
                rnd >>= 8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_random_matches() {
        // `new Random(42).nextInt()`
        assert_eq!(JavaRandom::new(42).next_int(), -1170105035);
    }

    #[test]
    fn base32_hex_matches_rfc_4648() {
        assert_eq!(base32_hex(b"foobar"), "CPNMUOJ1E8======");
        assert_eq!(base32_hex(b"fooba"), "CPNMUOJ1");
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// A second vanilla 26.4 run: private keys 01..20 (server) and 80..9f
    /// (client), salt 0x0123456789ABCDEF.
    #[test]
    fn matches_vanilla_26_4_second_run() {
        let server_key = hex(
            "302a300506032b656e03210007a37cbc142093c8b755dc1b10e86cb426374ad16aa853ed0bdfc0b2b86d1c7c",
        );
        let secret: [u8; 32] = std::array::from_fn(|i| 0x80 + i as u8);
        let exchange = key_exchange_with_secret(
            &KeyExchangeParams {
                username: "Steve",
                protocol: 778,
                salt: 0x0123_4567_89AB_CDEF,
                should_authenticate: true,
                server_id: "server",
                server_key: &server_key,
            },
            secret,
        )
        .unwrap();
        assert_eq!(
            exchange.client_key,
            hex(
                "302a300506032b656e032100493e82fc74464a59268817623d2053c5eb8e2cc4a988b4fee179ec6b010d531d"
            )
        );
        assert_eq!(
            exchange.signature.to_vec(),
            hex("8c2a14c13800550b4752285b97e76da759cd5b26489a28875155104e697bf8e0")
        );
        assert_eq!(
            exchange.server_hash,
            "1HK587CM5J55BLB6FQQ7BMCS2HD4DUTPDOQ1AA3M"
        );
        let k = &exchange.stream_keys;
        assert_eq!(
            k.inbound_key.to_vec(),
            hex("c0f6b687d6f3e3daf9f36d4e7ab5292f")
        );
        assert_eq!(
            k.outbound_key.to_vec(),
            hex("89d474f1bca828b8fe539f90432600ad")
        );
        assert_eq!(
            k.inbound_iv.to_vec(),
            hex("3f90c39e87ac39d1b20706809811d5fa")
        );
        assert_eq!(
            k.outbound_iv.to_vec(),
            hex("117fd739f3e2c4f36cebc268794fbf1b")
        );

        // The first bytes of each direction's stream.
        let (mut enc, mut dec) = super::super::crypt::stream_ciphers(k);
        let mut out = [1u8, 5];
        super::super::crypt::encrypt(&mut enc, &mut out);
        assert_eq!(out.to_vec(), hex("54bb"));
        let mut inbound = hex("c58d");
        super::super::crypt::decrypt(&mut dec, &mut inbound);
        assert_eq!(inbound, [1, 5]);
    }

    /// Vectors from 26.4's own `SessionKeyExchange` (client "Steve", server
    /// "server", protocol 778).
    #[test]
    fn matches_vanilla_26_4() {
        let server_key = [
            0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00, 0x3f, 0xe8,
            0x15, 0xaa, 0x55, 0x05, 0xe6, 0x58, 0x4b, 0x84, 0x11, 0x65, 0xf8, 0x4e, 0x09, 0x5a,
            0x8d, 0x2d, 0x25, 0xa8, 0x08, 0xf0, 0xa2, 0x66, 0x2d, 0xbe, 0x7c, 0x44, 0xaa, 0x30,
            0x6b, 0x03,
        ];
        let exchange = key_exchange_with_secret(
            &KeyExchangeParams {
                username: "Steve",
                protocol: 778,
                salt: -1234567890123456789,
                should_authenticate: true,
                server_id: "server",
                server_key: &server_key,
            },
            [
                0x0b, 0xc4, 0x33, 0x8c, 0xa8, 0x78, 0x91, 0x9d, 0xae, 0xf9, 0x97, 0x13, 0x72, 0x8e,
                0x39, 0xd7, 0x09, 0x65, 0x86, 0xf5, 0x4d, 0x48, 0xcc, 0x52, 0x61, 0xac, 0xb3, 0x47,
                0xe3, 0xf0, 0x0a, 0xc1,
            ],
        )
        .unwrap();
        assert_eq!(
            exchange.client_key,
            [
                0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00, 0x70, 0x75,
                0x28, 0x8f, 0x38, 0x12, 0x5d, 0x0a, 0xb4, 0xf5, 0x97, 0x28, 0x2c, 0x53, 0xa5, 0x60,
                0xa5, 0x2e, 0x08, 0xc3, 0x1a, 0x91, 0xdc, 0xb9, 0xcd, 0xc2, 0xb9, 0x11, 0x82, 0xc9,
                0xec, 0x5b,
            ]
        );
        assert_eq!(
            exchange.signature,
            [
                0x59, 0x17, 0x62, 0x27, 0x2f, 0x66, 0x18, 0x12, 0x8e, 0xbe, 0x4f, 0xa8, 0x48, 0xcb,
                0x56, 0xbd, 0x79, 0xb8, 0x0e, 0x9c, 0x73, 0x46, 0x67, 0xc2, 0x6a, 0x3d, 0x99, 0x05,
                0x79, 0xba, 0x1d, 0x54,
            ]
        );
        assert_eq!(
            exchange.server_hash,
            "2QGH51GLF27TJ7KUP3RVT7ETSCT7JCRFU8JR48QN"
        );
        assert_eq!(
            exchange.stream_keys,
            StreamKeys {
                inbound_key: [
                    0x75, 0xde, 0x92, 0x6e, 0x2e, 0xb0, 0xbe, 0xb6, 0x82, 0x73, 0x24, 0xfe, 0xf1,
                    0x9d, 0xa5, 0x51,
                ],
                inbound_iv: [
                    0x76, 0xb9, 0x01, 0xab, 0xe9, 0x27, 0xd2, 0x1d, 0x2e, 0xe6, 0xa7, 0x79, 0xe0,
                    0x8b, 0x9e, 0xbd,
                ],
                outbound_key: [
                    0x74, 0x21, 0x0d, 0x74, 0xf9, 0x35, 0x0c, 0x9e, 0x62, 0x72, 0xb2, 0x8a, 0x4a,
                    0x93, 0xb0, 0x86,
                ],
                outbound_iv: [
                    0x27, 0x58, 0x7c, 0xb1, 0x9a, 0x64, 0x70, 0xd1, 0xb7, 0x58, 0x4b, 0xbd, 0x9c,
                    0x67, 0x68, 0x9e,
                ],
            }
        );
    }
}
