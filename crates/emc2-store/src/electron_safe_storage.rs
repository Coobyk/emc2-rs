//! Pure decryptors for the Electron/Chromium synchronous `safeStorage` wire
//! formats used by Emc²'s Electron client.
//!
//! This module deliberately has no operating-system credential access. Master
//! keys, Keychain secrets and secret-store passwords are supplied by callers;
//! Windows DPAPI recovery is behind the [`WindowsDpapiUnprotector`] seam so a
//! later platform crate can provide the OS implementation without putting FFI
//! or shell-outs in `emc2-store`.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use cbc::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use pbkdf2::pbkdf2_hmac;
use sha1::Sha1;

use crate::crypto::DataKey;

pub const V10_PREFIX: &[u8; 3] = b"v10";
pub const V11_PREFIX: &[u8; 3] = b"v11";
pub const DPAPI_PREFIX: &[u8; 5] = b"DPAPI";
pub const CHROMIUM_PBKDF2_SALT: &[u8; 9] = b"saltysalt";
pub const MACOS_PBKDF2_ITERATIONS: u32 = 1003;
pub const LINUX_PBKDF2_ITERATIONS: u32 = 1;
pub const CHROMIUM_CBC_IV: [u8; 16] = [b' '; 16];

/// Exact byte length of a Windows `v10` wrapper around the canonical base64
/// encoding of a 32-byte data key: prefix || nonce[12] || plaintext[44] || tag[16].
pub const WINDOWS_V10_DATA_KEY_CIPHERTEXT_LEN: usize = 3 + 12 + 44 + 16;
/// Exact byte length of a macOS/Linux CBC wrapper around the same 44-byte
/// plaintext. PKCS#7 padding extends it to three 16-byte blocks.
pub const CBC_DATA_KEY_CIPHERTEXT_LEN: usize = 3 + 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ElectronKeyError {
    #[error("Electron safeStorage ciphertext has an unsupported or missing prefix")]
    UnsupportedPrefix,
    #[error("Electron safeStorage ciphertext layout is malformed")]
    InvalidCiphertext,
    #[error("Electron safeStorage CBC padding is invalid")]
    InvalidPadding,
    #[error("the supplied Electron master secret does not have the documented generated shape")]
    InvalidMasterSecret,
    #[error("Windows Local State is malformed or does not contain a DPAPI-wrapped key")]
    InvalidLocalState,
    #[error("the DPAPI seam did not recover exactly 32 bytes")]
    MasterKeyRecoveryFailed,
    #[error("the decrypted plaintext is not a canonical 32-byte data key")]
    InvalidDataKey,
    #[error("the OS credential backend needed for Electron key recovery is unavailable")]
    BackendUnavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElectronCiphertextPrefix {
    V10,
    V11,
}

pub fn ciphertext_prefix(ciphertext: &[u8]) -> Option<ElectronCiphertextPrefix> {
    if ciphertext.starts_with(V10_PREFIX) {
        Some(ElectronCiphertextPrefix::V10)
    } else if ciphertext.starts_with(V11_PREFIX) {
        Some(ElectronCiphertextPrefix::V11)
    } else {
        None
    }
}

/// Explicit read-only boundary for user-context Windows DPAPI recovery.
///
/// Implementations must call the operating system's equivalent of
/// `CryptUnprotectData` without optional entropy and without UI. This crate
/// intentionally ships no production implementation because the workspace
/// forbids unsafe code and because credential access must stay isolated in a
/// future platform crate.
pub trait WindowsDpapiUnprotector {
    fn unprotect(&self, blob: &[u8]) -> Result<Vec<u8>, ElectronKeyError>;
}

/// Parsed Windows `Local State` master-key wrapper. The blob is redacted in
/// `Debug`; it remains ciphertext, not the recovered master key.
#[derive(Clone, PartialEq, Eq)]
pub struct WindowsLocalState {
    dpapi_blob: Vec<u8>,
}

impl WindowsLocalState {
    pub fn dpapi_blob(&self) -> &[u8] {
        &self.dpapi_blob
    }
}

impl std::fmt::Debug for WindowsLocalState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("WindowsLocalState(<dpapi-blob-redacted>)")
    }
}

/// Parse the `os_crypt.encrypted_key` member of Windows `Local State`.
///
/// Other `Local State` members are ignored because Chromium writes many
/// unrelated preferences there. The key member itself is exact: a canonical
/// base64 string decoding to `DPAPI || nonempty-cryptprotect-blob`.
pub fn parse_windows_local_state(bytes: &[u8]) -> Result<WindowsLocalState, ElectronKeyError> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| ElectronKeyError::InvalidLocalState)?;
    let root = value
        .as_object()
        .ok_or(ElectronKeyError::InvalidLocalState)?;
    let os_crypt = root
        .get("os_crypt")
        .and_then(|value| value.as_object())
        .ok_or(ElectronKeyError::InvalidLocalState)?;
    let encoded = os_crypt
        .get("encrypted_key")
        .and_then(|value| value.as_str())
        .ok_or(ElectronKeyError::InvalidLocalState)?;
    let decoded = BASE64
        .decode(encoded)
        .map_err(|_| ElectronKeyError::InvalidLocalState)?;
    if encoded.is_empty()
        || BASE64.encode(&decoded) != encoded
        || decoded.len() <= DPAPI_PREFIX.len()
        || !decoded.starts_with(DPAPI_PREFIX)
    {
        return Err(ElectronKeyError::InvalidLocalState);
    }
    Ok(WindowsLocalState {
        dpapi_blob: decoded[DPAPI_PREFIX.len()..].to_vec(),
    })
}

/// Recover the Windows profile master key through an explicitly supplied
/// DPAPI seam. The seam receives only the DPAPI blob; the `DPAPI` prefix is a
/// serialization marker and is not part of the operating-system blob.
pub fn recover_windows_master_key(
    local_state: &WindowsLocalState,
    unprotector: &dyn WindowsDpapiUnprotector,
) -> Result<[u8; 32], ElectronKeyError> {
    let plaintext = unprotector.unprotect(local_state.dpapi_blob())?;
    plaintext
        .try_into()
        .map_err(|_| ElectronKeyError::MasterKeyRecoveryFailed)
}

/// Validate the shape Chromium normally generates for macOS Keychain and
/// Linux secret-store passwords: UTF-8 canonical base64 encoding exactly 16
/// random bytes. Pure decryptors accept arbitrary byte strings because
/// upstream known-answer tests and legacy fixtures use non-generated test
/// passwords; production OS providers should apply this stricter validation
/// before treating a discovered secret as an Emc² candidate.
pub fn validate_generated_secret_shape(secret: &[u8]) -> Result<(), ElectronKeyError> {
    let text = std::str::from_utf8(secret).map_err(|_| ElectronKeyError::InvalidMasterSecret)?;
    let decoded = BASE64
        .decode(text)
        .map_err(|_| ElectronKeyError::InvalidMasterSecret)?;
    if decoded.len() != 16 || BASE64.encode(&decoded) != text {
        return Err(ElectronKeyError::InvalidMasterSecret);
    }
    Ok(())
}

pub fn derive_macos_key(keychain_secret: &[u8]) -> [u8; 16] {
    let mut key = [0u8; 16];
    pbkdf2_hmac::<Sha1>(
        keychain_secret,
        CHROMIUM_PBKDF2_SALT,
        MACOS_PBKDF2_ITERATIONS,
        &mut key,
    );
    key
}

pub fn derive_linux_v11_key(secret_store_password: &[u8]) -> [u8; 16] {
    let mut key = [0u8; 16];
    pbkdf2_hmac::<Sha1>(
        secret_store_password,
        CHROMIUM_PBKDF2_SALT,
        LINUX_PBKDF2_ITERATIONS,
        &mut key,
    );
    key
}

/// Derivation helper for Chromium's documented Linux `v10` hardcoded password.
/// It exists for compatibility analysis and known-answer tests only; Emc²'s
/// import planner treats Linux `v10` protected keys as unsupported because the
/// normal Electron client uses the explicit ADR 0027 local-key fallback rather
/// than producing such files.
pub fn derive_linux_v10_basic_text_key() -> [u8; 16] {
    derive_linux_v11_key(b"peanuts")
}

/// Decrypt the Chromium Windows `v10` layout:
/// `v10 || nonce[12] || ciphertext || tag[16]` using AES-256-GCM, empty AAD.
pub fn decrypt_windows_v10(
    ciphertext: &[u8],
    master_key: &[u8; 32],
) -> Result<Vec<u8>, ElectronKeyError> {
    let body = ciphertext
        .strip_prefix(V10_PREFIX)
        .ok_or(ElectronKeyError::UnsupportedPrefix)?;
    if body.len() < 12 + 16 {
        return Err(ElectronKeyError::InvalidCiphertext);
    }
    let (nonce, encrypted) = body.split_at(12);
    let cipher = Aes256Gcm::new(master_key.into());
    cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: encrypted,
                aad: b"",
            },
        )
        .map_err(|_| ElectronKeyError::InvalidCiphertext)
}

type Aes128CbcDecryptor = cbc::Decryptor<aes::Aes128>;

fn decrypt_aes128_cbc(
    ciphertext: &[u8],
    prefix: &[u8; 3],
    key: &[u8; 16],
) -> Result<Vec<u8>, ElectronKeyError> {
    let body = ciphertext
        .strip_prefix(prefix)
        .ok_or(ElectronKeyError::UnsupportedPrefix)?;
    if body.is_empty() || body.len() % 16 != 0 {
        return Err(ElectronKeyError::InvalidCiphertext);
    }
    let decryptor = Aes128CbcDecryptor::new(key.into(), (&CHROMIUM_CBC_IV).into());
    decryptor
        .decrypt_padded_vec_mut::<Pkcs7>(body)
        .map_err(|_| ElectronKeyError::InvalidPadding)
}

/// Decrypt the Chromium macOS `v10` AES-128-CBC/PKCS#7 format after deriving
/// the key from a caller-supplied Keychain secret.
pub fn decrypt_macos_v10(
    ciphertext: &[u8],
    keychain_secret: &[u8],
) -> Result<Vec<u8>, ElectronKeyError> {
    let key = derive_macos_key(keychain_secret);
    decrypt_aes128_cbc(ciphertext, V10_PREFIX, &key)
}

/// Decrypt the Chromium Linux `v11` AES-128-CBC/PKCS#7 format after deriving
/// the key from a caller-supplied libsecret/KWallet password.
pub fn decrypt_linux_v11(
    ciphertext: &[u8],
    secret_store_password: &[u8],
) -> Result<Vec<u8>, ElectronKeyError> {
    let key = derive_linux_v11_key(secret_store_password);
    decrypt_aes128_cbc(ciphertext, V11_PREFIX, &key)
}

fn canonical_data_key_from_plaintext(plaintext: &[u8]) -> Result<DataKey, ElectronKeyError> {
    let text = std::str::from_utf8(plaintext).map_err(|_| ElectronKeyError::InvalidDataKey)?;
    DataKey::from_base64(text).map_err(|_| ElectronKeyError::InvalidDataKey)
}

pub fn decrypt_windows_v10_data_key(
    ciphertext: &[u8],
    master_key: &[u8; 32],
) -> Result<DataKey, ElectronKeyError> {
    let plaintext = decrypt_windows_v10(ciphertext, master_key)?;
    canonical_data_key_from_plaintext(&plaintext)
}

pub fn decrypt_macos_v10_data_key(
    ciphertext: &[u8],
    keychain_secret: &[u8],
) -> Result<DataKey, ElectronKeyError> {
    let plaintext = decrypt_macos_v10(ciphertext, keychain_secret)?;
    canonical_data_key_from_plaintext(&plaintext)
}

pub fn decrypt_linux_v11_data_key(
    ciphertext: &[u8],
    secret_store_password: &[u8],
) -> Result<DataKey, ElectronKeyError> {
    let plaintext = decrypt_linux_v11(ciphertext, secret_store_password)?;
    canonical_data_key_from_plaintext(&plaintext)
}
