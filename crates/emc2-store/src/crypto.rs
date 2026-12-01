use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use rand::RngCore;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::StoreError;

/// The 32-byte local data key. Its `Debug` representation is redacted and it
/// is never serialized as part of a record.
#[derive(Clone, PartialEq, Eq)]
pub struct DataKey([u8; 32]);

impl DataKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn from_base64(value: &str) -> Result<Self, StoreError> {
        let bytes = BASE64.decode(value).map_err(|_| StoreError::InvalidKey)?;
        let bytes: [u8; 32] = bytes.try_into().map_err(|_| StoreError::InvalidKey)?;
        if BASE64.encode(bytes) != value {
            return Err(StoreError::InvalidKey);
        }
        Ok(Self(bytes))
    }

    pub fn to_base64(&self) -> String {
        BASE64.encode(self.0)
    }

    pub(crate) fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for DataKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DataKey(<redacted>)")
    }
}

pub fn generate_key() -> DataKey {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    DataKey(bytes)
}

fn nonce_bytes() -> [u8; 12] {
    let mut bytes = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes
}

fn encrypt_bytes_with_nonce(
    key: &DataKey,
    plaintext: &[u8],
    nonce: &[u8; 12],
) -> Result<String, StoreError> {
    let cipher = Aes256Gcm::new(key.bytes().into());
    // RustCrypto appends the 16-byte authentication tag to the ciphertext.
    // Emc²'s Node.js wire format is iv[12] || tag[16] || ciphertext.
    let encrypted = cipher
        .encrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: plaintext,
                aad: b"",
            },
        )
        .map_err(|_| StoreError::Crypto)?;
    if encrypted.len() < 16 {
        return Err(StoreError::Crypto);
    }
    let tag_at = encrypted.len() - 16;
    let mut wire = Vec::with_capacity(28 + tag_at);
    wire.extend_from_slice(nonce);
    wire.extend_from_slice(&encrypted[tag_at..]);
    wire.extend_from_slice(&encrypted[..tag_at]);
    Ok(BASE64.encode(wire))
}

pub(crate) fn encrypt_bytes(key: &DataKey, plaintext: &[u8]) -> Result<String, StoreError> {
    encrypt_bytes_with_nonce(key, plaintext, &nonce_bytes())
}

pub(crate) fn decrypt_bytes(key: &DataKey, value: &str) -> Result<Vec<u8>, StoreError> {
    let wire = BASE64.decode(value).map_err(|_| StoreError::Crypto)?;
    if wire.len() < 28 {
        return Err(StoreError::Crypto);
    }
    let (nonce, rest) = wire.split_at(12);
    let (tag, ciphertext) = rest.split_at(16);
    // RustCrypto expects ciphertext || tag, the inverse of the persisted
    // Node.js layout. Authentication failure rejects the complete payload.
    let mut encrypted = Vec::with_capacity(ciphertext.len() + 16);
    encrypted.extend_from_slice(ciphertext);
    encrypted.extend_from_slice(tag);
    let cipher = Aes256Gcm::new(key.bytes().into());
    cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: &encrypted,
                aad: b"",
            },
        )
        .map_err(|_| StoreError::Crypto)
}

pub fn encrypt_json<T: Serialize>(key: &DataKey, value: &T) -> Result<String, StoreError> {
    let plaintext = serde_json::to_vec(value)?;
    encrypt_bytes(key, &plaintext)
}

pub fn decrypt_json<T: DeserializeOwned>(key: &DataKey, value: &str) -> Result<T, StoreError> {
    let plaintext = decrypt_bytes(key, value)?;
    serde_json::from_slice(&plaintext).map_err(|_| StoreError::Crypto)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_wire_layout_round_trips_and_rejects_tampering() {
        // Generated with Node.js createCipheriv("aes-256-gcm") using the same
        // key, nonce and UTF-8 JSON plaintext, serialized as iv || tag || ciphertext.
        let key = DataKey::from_base64("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
        let nonce = [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
        let plaintext = br#"{"hello":"wire","n":1}"#;
        let encoded = encrypt_bytes_with_nonce(&key, plaintext, &nonce).unwrap();
        assert_eq!(
            encoded,
            "AAECAwQFBgcICQoLxMW4mEGydbhY3q7Zx7hpjDwgvn6pia05t2Pg4sOMWkGhuKUOwQY="
        );
        assert_eq!(decrypt_bytes(&key, &encoded).unwrap(), plaintext);

        let mut bytes = BASE64.decode(&encoded).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert!(decrypt_bytes(&key, &BASE64.encode(bytes)).is_err());
    }

    #[test]
    fn json_encryption_uses_fresh_nonces() {
        let key = generate_key();
        let first = encrypt_json(&key, &serde_json::json!({"a": 1})).unwrap();
        let second = encrypt_json(&key, &serde_json::json!({"a": 1})).unwrap();
        assert_ne!(first, second);
        let value: serde_json::Value = decrypt_json(&key, &first).unwrap();
        assert_eq!(value["a"], 1);
    }

    #[test]
    fn keys_must_be_canonical_32_byte_base64() {
        assert!(DataKey::from_base64("short").is_err());
        let key = generate_key();
        assert_eq!(DataKey::from_base64(&key.to_base64()).unwrap(), key);
    }
}
