//! Credentials and secrets: argon2id password hashing, random tokens, and field encryption.
//!
//! Field encryption (on top of the SQLCipher-encrypted file): `seal` encrypts a value with
//! AES-256-GCM (random 96-bit nonce, authenticated); `mac` is a keyed HMAC-SHA256, used as a
//! blind index to look sealed values up and to store short codes. Both keys are derived from
//! DB_KEY. AES-256 and HMAC-SHA256 keep 128-bit security against quantum attacks (Grover).

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, Key, KeyInit, Nonce};
use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD as B64};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

struct Keys {
    seal: Aes256Gcm,
    mac: [u8; 32],
}

static KEYS: OnceLock<Keys> = OnceLock::new();

fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).expect("HMAC takes any key");
    m.update(data);
    m.finalize().into_bytes().into()
}

fn derive(secret: &str) -> Keys {
    let seal = hmac(secret.as_bytes(), b"chatice field encryption");
    Keys {
        seal: Aes256Gcm::new(&Key::<Aes256Gcm>::from(seal)),
        mac: hmac(secret.as_bytes(), b"chatice blind index"),
    }
}

/// Derives the field keys from DB_KEY; call once at startup, before any field is touched.
pub fn set_key(secret: &str) {
    let _ = KEYS.set(derive(secret));
}

fn keys() -> &'static Keys {
    KEYS.get_or_init(|| {
        #[cfg(not(test))]
        panic!("auth::set_key must run before fields are sealed");
        #[cfg(test)]
        derive("test key")
    })
}

/// Encrypts a field: base64(nonce || ciphertext || tag).
pub fn seal(plain: &str) -> String {
    let mut nonce = [0u8; 12];
    getrandom::fill(&mut nonce).expect("OS random number generator unavailable");
    let sealed = keys()
        .seal
        .encrypt(&Nonce::<Aes256Gcm>::from(nonce), plain.as_bytes())
        .expect("AES-GCM encryption of a short field cannot fail");
    B64.encode([&nonce[..], &sealed].concat())
}

/// Decrypts a sealed field; fails when it was tampered with or sealed under another key.
pub fn unseal(sealed: &str) -> Result<String, String> {
    let bytes = B64
        .decode(sealed)
        .map_err(|_| "not a sealed value".to_string())?;
    if bytes.len() < 12 {
        return Err("not a sealed value".into());
    }
    let (nonce, data) = bytes.split_at(12);
    let nonce = Nonce::<Aes256Gcm>::try_from(nonce).map_err(|_| "bad nonce".to_string())?;
    let plain = keys()
        .seal
        .decrypt(&nonce, data)
        .map_err(|_| "cannot decrypt the value (tampered or wrong DB_KEY)".to_string())?;
    String::from_utf8(plain).map_err(|e| e.to_string())
}

/// Keyed hash (HMAC-SHA256, hex): a blind index for lookups and the stored form of short codes.
pub fn mac(s: &str) -> String {
    hex(&hmac(&keys().mac, s.as_bytes()))
}

pub fn hash_password(password: &str) -> String {
    Argon2::default()
        .hash_password(password.as_bytes())
        .expect("argon2 hashing with OS randomness cannot fail")
        .to_string()
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|h| {
            Argon2::default()
                .verify_password(password.as_bytes(), &h)
                .is_ok()
        })
        .unwrap_or(false)
}

/// Burns the same time as a real check, so unknown usernames are not revealed by timing.
pub fn verify_dummy(password: &str) {
    static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let _ = verify_password(
        password,
        DUMMY.get_or_init(|| hash_password("dummy-password")),
    );
}

/// Six random decimal digits, for codes people type.
pub fn random_code() -> String {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).expect("OS random number generator unavailable");
    format!("{:06}", u32::from_le_bytes(bytes) % 1_000_000)
}

/// 256-bit random token, hex encoded.
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("OS random number generator unavailable");
    hex(&bytes)
}

pub fn sha256_hex(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_verify_and_are_salted() {
        let a = hash_password("secret");
        let b = hash_password("secret");
        assert!(a.starts_with("$argon2id$"));
        assert_ne!(a, b);
        assert!(verify_password("secret", &a));
        assert!(!verify_password("wrong", &a));
        assert!(!verify_password("secret", "not-a-hash"));
    }

    #[test]
    fn tokens_are_random_hex() {
        let t = random_token();
        assert_eq!(t.len(), 64);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(t, random_token());
    }

    #[test]
    fn sealed_fields_round_trip_and_never_repeat() {
        let a = seal("5511987654321");
        assert!(!a.contains("5511987654321"));
        assert_ne!(a, seal("5511987654321"), "a fresh nonce per value");
        assert_eq!(unseal(&a).unwrap(), "5511987654321");
        let mut tampered = a.clone().into_bytes();
        tampered[20] = if tampered[20] == b'A' { b'B' } else { b'A' };
        assert!(unseal(&String::from_utf8(tampered).unwrap()).is_err());
        assert!(unseal("not sealed").is_err());
    }

    #[test]
    fn macs_are_keyed_and_deterministic() {
        assert_eq!(mac("123456"), mac("123456"));
        assert_ne!(mac("123456"), mac("123457"));
        assert_ne!(mac("abc"), sha256_hex("abc"), "keyed, not a plain hash");
        assert_eq!(mac("x").len(), 64);
    }

    #[test]
    fn sha256_is_hex() {
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
