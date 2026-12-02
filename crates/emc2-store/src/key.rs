use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use emc2_core::sha256_hex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::crypto::{DataKey, decrypt_bytes, encrypt_bytes, generate_key};
use crate::error::StoreError;

pub const DATABASE_FILE: &str = "mail.sqlite";
pub const LOCAL_KEY_FILE: &str = "key";
pub const PROTECTED_KEY_FILE: &str = "key.protected";
pub const LINUX_LOCAL_KEY_FILE: &str = "key.local";
pub const CURRENT_KEY_FILE: &str = "key.current.json";
pub const CURRENT_KEY_NAME: &str = "Emc²";
pub const MAX_KEY_PAYLOAD: usize = 16 * 1024;
const KEYRING_SERVICE: &str = "dev.emc2.mail-store";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Explicit,
    Keyring,
    LocalFile,
    Protected,
    LinuxLocalFallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopPlatform {
    Linux,
    MacOS,
    Windows,
    Other,
}

pub trait SafeStorageAdapter {
    fn encryption_available(&self) -> bool;
    fn encrypt_string(&self, plaintext: &str) -> Result<Vec<u8>, StoreError>;
    fn decrypt_string(&self, ciphertext: &[u8]) -> Result<String, StoreError>;
}

const KEYRING_WRAPPED_KEY_PREFIX_V1: &[u8] = b"emc2-keyring-aes256gcm-v1:";
const KEYRING_WRAPPED_KEY_PREFIX_V2: &[u8] = b"emc2-keyring-aes256gcm-v2:";

/// Safe-storage implementation backed by the operating-system credential store.
///
/// Every new protected payload receives a fresh random wrapping key in a fresh
/// random credential-store account. Version 2 embeds that public account
/// identifier in the payload, so concurrently started processes cannot
/// overwrite one another's wrapping key. `encrypt_string` output is ASCII:
/// the version prefix, the wrapping-key identifier, and base64(iv[12] ||
/// tag[16] || ciphertext) for plaintext encrypted with AES-256-GCM. The mail
/// data key remains inside that authenticated plaintext and is never written
/// to `key.protected` directly.
pub struct KeyringSafeStorage {
    data_dir: PathBuf,
}

impl KeyringSafeStorage {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
        }
    }

    fn create_wrapping_key(&self) -> Result<(String, DataKey), StoreError> {
        let account = format!("mail-wrap-{}", Uuid::new_v4().simple());
        let key = generate_key();
        save_keyring_key_for_account(&account, &key)?;
        match load_keyring_key_for_account(&account)? {
            Some(saved) if saved == key => Ok((account, key)),
            _ => Err(StoreError::Keyring(
                "OS credential-store readback did not return the saved wrapping key".into(),
            )),
        }
    }
}

fn valid_wrapping_key_account(account: &str) -> bool {
    account.len() == 42
        && account.starts_with("mail-wrap-")
        && account[10..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn encrypt_keyring_payload_v2(
    account: &str,
    wrapping_key: &DataKey,
    plaintext: &str,
) -> Result<Vec<u8>, StoreError> {
    if !valid_wrapping_key_account(account) {
        return Err(StoreError::InvalidKey);
    }
    let encrypted = encrypt_bytes(wrapping_key, plaintext.as_bytes())?;
    if KEYRING_WRAPPED_KEY_PREFIX_V2.len() + account.len() + 1 + encrypted.len() > MAX_KEY_PAYLOAD {
        return Err(StoreError::InvalidKey);
    }
    let mut payload = KEYRING_WRAPPED_KEY_PREFIX_V2.to_vec();
    payload.extend_from_slice(account.as_bytes());
    payload.push(b':');
    payload.extend_from_slice(encrypted.as_bytes());
    Ok(payload)
}

fn parse_keyring_payload_v2(ciphertext: &[u8]) -> Result<(&str, &str), StoreError> {
    let encoded = ciphertext
        .strip_prefix(KEYRING_WRAPPED_KEY_PREFIX_V2)
        .ok_or(StoreError::InvalidKey)?;
    let encoded = std::str::from_utf8(encoded).map_err(|_| StoreError::InvalidKey)?;
    let (account, payload) = encoded.split_once(':').ok_or(StoreError::InvalidKey)?;
    if !valid_wrapping_key_account(account) || payload.is_empty() || payload.len() > MAX_KEY_PAYLOAD
    {
        return Err(StoreError::InvalidKey);
    }
    Ok((account, payload))
}

fn decrypt_keyring_payload_with_key(
    wrapping_key: &DataKey,
    encoded: &str,
) -> Result<String, StoreError> {
    let plaintext = decrypt_bytes(wrapping_key, encoded)?;
    String::from_utf8(plaintext).map_err(|_| StoreError::InvalidKey)
}

fn decrypt_keyring_payload_v1(
    wrapping_key: &DataKey,
    ciphertext: &[u8],
) -> Result<String, StoreError> {
    let encoded = ciphertext
        .strip_prefix(KEYRING_WRAPPED_KEY_PREFIX_V1)
        .ok_or(StoreError::InvalidKey)?;
    let encoded = std::str::from_utf8(encoded).map_err(|_| StoreError::InvalidKey)?;
    decrypt_keyring_payload_with_key(wrapping_key, encoded)
}

impl SafeStorageAdapter for KeyringSafeStorage {
    fn encryption_available(&self) -> bool {
        if !cfg!(any(
            target_os = "linux",
            target_os = "macos",
            target_os = "windows"
        )) {
            return false;
        }
        let Ok(entry) = keyring_entry(&self.data_dir) else {
            return false;
        };
        match entry.get_secret() {
            Ok(_) | Err(keyring::Error::NoEntry) => true,
            Err(_) => false,
        }
    }

    fn encrypt_string(&self, plaintext: &str) -> Result<Vec<u8>, StoreError> {
        let (account, wrapping_key) = self.create_wrapping_key()?;
        encrypt_keyring_payload_v2(&account, &wrapping_key, plaintext)
    }

    fn decrypt_string(&self, ciphertext: &[u8]) -> Result<String, StoreError> {
        if ciphertext.starts_with(KEYRING_WRAPPED_KEY_PREFIX_V2) {
            let (account, encoded) = parse_keyring_payload_v2(ciphertext)?;
            let wrapping_key = load_keyring_key_for_account(account)?.ok_or_else(|| {
                StoreError::Keyring("the OS credential-store wrapping key is missing".into())
            })?;
            return decrypt_keyring_payload_with_key(&wrapping_key, encoded);
        }
        // Version 1 used one path-derived credential entry. It remains readable
        // for profiles created by early development builds, while all new
        // payloads use per-payload credential entries that concurrent creation
        // cannot overwrite.
        let wrapping_key = load_keyring_key(&self.data_dir)?.ok_or_else(|| {
            StoreError::Keyring("the OS credential-store wrapping key is missing".into())
        })?;
        decrypt_keyring_payload_v1(&wrapping_key, ciphertext)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentKeyRecord {
    pub version: u8,
    pub name: String,
    pub source_protected_key_sha256: String,
    pub wrapped_key: String,
}

fn database_path(data_dir: &Path) -> PathBuf {
    data_dir.join(DATABASE_FILE)
}

fn local_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join(LOCAL_KEY_FILE)
}

fn protected_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join(PROTECTED_KEY_FILE)
}

fn linux_local_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join(LINUX_LOCAL_KEY_FILE)
}

fn current_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join(CURRENT_KEY_FILE)
}

fn keyring_account(data_dir: &Path) -> String {
    // The path itself may be private. The stable digest is enough to separate
    // isolated profiles without writing machine paths into the OS keyring.
    let canonical = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    format!(
        "mail-data-{}",
        sha256_hex(canonical.to_string_lossy().as_bytes())
    )
}

fn keyring_entry(data_dir: &Path) -> Result<keyring::Entry, StoreError> {
    keyring::Entry::new(KEYRING_SERVICE, &keyring_account(data_dir))
        .map_err(|error| StoreError::Keyring(error.to_string()))
}

/// Read a key previously saved in the operating-system credential store.
/// `Ok(None)` means no entry exists; malformed entries are explicit errors.
fn load_keyring_key(data_dir: &Path) -> Result<Option<DataKey>, StoreError> {
    let entry = keyring_entry(data_dir)?;
    match entry.get_secret() {
        Ok(bytes) => {
            let bytes: [u8; 32] = bytes.try_into().map_err(|_| StoreError::InvalidKey)?;
            Ok(Some(DataKey::from_bytes(bytes)))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(StoreError::Keyring(error.to_string())),
    }
}

fn keyring_entry_for_account(account: &str) -> Result<keyring::Entry, StoreError> {
    keyring::Entry::new(KEYRING_SERVICE, account)
        .map_err(|error| StoreError::Keyring(error.to_string()))
}

fn load_keyring_key_for_account(account: &str) -> Result<Option<DataKey>, StoreError> {
    let entry = keyring_entry_for_account(account)?;
    match entry.get_secret() {
        Ok(bytes) => {
            let bytes: [u8; 32] = bytes.try_into().map_err(|_| StoreError::InvalidKey)?;
            Ok(Some(DataKey::from_bytes(bytes)))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(StoreError::Keyring(error.to_string())),
    }
}

fn save_keyring_key_for_account(account: &str, key: &DataKey) -> Result<(), StoreError> {
    keyring_entry_for_account(account)?
        .set_secret(key.bytes())
        .map_err(|error| StoreError::Keyring(error.to_string()))
}

fn read_local_key(path: &Path) -> Result<DataKey, StoreError> {
    let mut bytes = Vec::with_capacity(32);
    let mut file = fs::File::open(path).map_err(StoreError::io(path.to_path_buf()))?;
    file.read_to_end(&mut bytes)
        .map_err(StoreError::io(path.to_path_buf()))?;
    let bytes: [u8; 32] = bytes.try_into().map_err(|_| StoreError::InvalidKey)?;
    Ok(DataKey::from_bytes(bytes))
}

fn create_local_key(path: &Path) -> Result<DataKey, StoreError> {
    let key = generate_key();
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(key.bytes())
                .and_then(|_| file.sync_all())
                .map_err(StoreError::io(path.to_path_buf()))?;
            Ok(key)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => read_local_key(path),
        Err(error) => Err(StoreError::io(path.to_path_buf())(error)),
    }
}

pub fn canonical_base64_bytes(value: &str) -> Result<Vec<u8>, StoreError> {
    if value.is_empty() || value.len() > MAX_KEY_PAYLOAD {
        return Err(StoreError::InvalidKey);
    }
    let bytes = BASE64.decode(value).map_err(|_| StoreError::InvalidKey)?;
    if bytes.is_empty() || BASE64.encode(&bytes) != value {
        return Err(StoreError::InvalidKey);
    }
    Ok(bytes)
}

pub fn canonical_data_key(value: &str) -> Result<DataKey, StoreError> {
    let bytes = canonical_base64_bytes(value)?;
    let bytes: [u8; 32] = bytes.try_into().map_err(|_| StoreError::InvalidKey)?;
    Ok(DataKey::from_bytes(bytes))
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn protected_key_digest(data_dir: &Path) -> Result<String, StoreError> {
    let bytes = fs::read(protected_key_path(data_dir))
        .map_err(StoreError::io(protected_key_path(data_dir)))?;
    Ok(sha256_hex(&bytes))
}

pub fn parse_current_key_record(value: &str) -> Result<CurrentKeyRecord, StoreError> {
    let parsed: serde_json::Value =
        serde_json::from_str(value).map_err(|_| StoreError::InvalidKey)?;
    let object = parsed.as_object().ok_or(StoreError::InvalidKey)?;
    let mut fields = object.keys().map(String::as_str).collect::<Vec<_>>();
    fields.sort_unstable();
    if fields != ["name", "sourceProtectedKeySha256", "version", "wrappedKey"] {
        return Err(StoreError::InvalidKey);
    }
    let version = object["version"].as_u64().ok_or(StoreError::InvalidKey)?;
    let name = object["name"].as_str().ok_or(StoreError::InvalidKey)?;
    let digest = object["sourceProtectedKeySha256"]
        .as_str()
        .ok_or(StoreError::InvalidKey)?;
    let wrapped = object["wrappedKey"]
        .as_str()
        .ok_or(StoreError::InvalidKey)?;
    if version != 1 || name != CURRENT_KEY_NAME || !valid_digest(digest) {
        return Err(StoreError::InvalidKey);
    }
    canonical_base64_bytes(wrapped)?;
    Ok(CurrentKeyRecord {
        version: 1,
        name: name.into(),
        source_protected_key_sha256: digest.into(),
        wrapped_key: wrapped.into(),
    })
}

pub fn read_current_key_record(data_dir: &Path) -> Result<Option<CurrentKeyRecord>, StoreError> {
    let path = current_key_path(data_dir);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(StoreError::io(path)(error)),
    };
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_KEY_PAYLOAD as u64 {
        return Err(StoreError::InvalidKey);
    }
    let bytes = fs::read(&path).map_err(StoreError::io(path.clone()))?;
    if bytes.is_empty() || bytes.len() > MAX_KEY_PAYLOAD {
        return Err(StoreError::InvalidKey);
    }
    let text = String::from_utf8(bytes).map_err(|_| StoreError::InvalidKey)?;
    let record = parse_current_key_record(&text)?;
    if record.source_protected_key_sha256 != protected_key_digest(data_dir)? {
        return Err(StoreError::InvalidKey);
    }
    Ok(Some(record))
}

fn write_private_atomic(path: &Path, bytes: &[u8], fail_if_exists: bool) -> Result<(), StoreError> {
    let temporary = path.with_file_name(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        Uuid::new_v4().simple()
    ));
    let write_result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temporary)
            .map_err(StoreError::io(temporary.clone()))?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(StoreError::io(temporary.clone()))?;
        drop(file);
        if fail_if_exists {
            // A hard-link creation is the atomic no-replace operation available
            // in std on the supported desktop platforms. Unlike check-then-rename,
            // a concurrent loser cannot replace the winner's identity record.
            match fs::hard_link(&temporary, path) {
                Ok(()) => {
                    let _ = fs::remove_file(&temporary);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(StoreError::conflict(
                        "The protected-key identity record already exists.",
                    ));
                }
                Err(error) => return Err(StoreError::io(path.to_path_buf())(error)),
            }
        } else {
            fs::rename(&temporary, path).map_err(StoreError::io(path.to_path_buf()))?;
        }
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    write_result
}

pub fn commit_current_key_record(
    data_dir: &Path,
    record: &CurrentKeyRecord,
) -> Result<(), StoreError> {
    let text = serde_json::to_string(record)?;
    if text.len() > MAX_KEY_PAYLOAD || parse_current_key_record(&text)? != *record {
        return Err(StoreError::InvalidKey);
    }
    if protected_key_digest(data_dir)? != record.source_protected_key_sha256 {
        return Err(StoreError::InvalidKey);
    }
    let path = current_key_path(data_dir);
    write_private_atomic(&path, text.as_bytes(), true)?;
    let saved = fs::read_to_string(&path).map_err(StoreError::io(path.clone()))?;
    if saved != text || read_current_key_record(data_dir)?.as_ref() != Some(record) {
        return Err(StoreError::InvalidKey);
    }
    Ok(())
}

fn create_linux_local_key(path: &Path) -> Result<DataKey, StoreError> {
    let key = generate_key();
    write_private_atomic(path, key.to_base64().as_bytes(), true)?;
    Ok(key)
}

fn read_linux_local_key(path: &Path) -> Result<DataKey, StoreError> {
    let text = fs::read_to_string(path).map_err(StoreError::io(path.to_path_buf()))?;
    let key = canonical_data_key(text.trim())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(StoreError::io(path.to_path_buf()))?;
    }
    Ok(key)
}

pub fn resolve_desktop_data_key(
    data_dir: &Path,
    platform: DesktopPlatform,
    storage: &dyn SafeStorageAdapter,
) -> Result<(DataKey, KeySource), StoreError> {
    if platform == DesktopPlatform::Other {
        return Err(StoreError::MissingKey);
    }

    fs::create_dir_all(data_dir).map_err(StoreError::io(data_dir.to_path_buf()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700))
            .map_err(StoreError::io(data_dir.to_path_buf()))?;
    }

    let database_exists = database_path(data_dir).exists();
    let protected_path = protected_key_path(data_dir);
    let protected_exists = protected_path.exists();
    let current_exists = current_key_path(data_dir).exists();
    let local_path = linux_local_key_path(data_dir);
    let local_exists = local_path.exists();

    if local_exists && !protected_exists {
        if platform != DesktopPlatform::Linux {
            return Err(StoreError::MissingKey);
        }
        if current_exists {
            return Err(StoreError::InvalidKey);
        }
        return Ok((
            read_linux_local_key(&local_path)?,
            KeySource::LinuxLocalFallback,
        ));
    }

    if current_exists && !protected_exists {
        return Err(StoreError::InvalidKey);
    }

    if !storage.encryption_available() {
        if protected_exists
            || current_exists
            || database_exists
            || platform != DesktopPlatform::Linux
        {
            return Err(StoreError::MissingKey);
        }
        return Ok((
            create_linux_local_key(&local_path)?,
            KeySource::LinuxLocalFallback,
        ));
    }

    if protected_exists {
        let current = read_current_key_record(data_dir)?;
        let wrapped = if let Some(record) = current {
            canonical_base64_bytes(&record.wrapped_key)?
        } else {
            fs::read(&protected_path).map_err(StoreError::io(protected_path.clone()))?
        };
        let plaintext = storage.decrypt_string(&wrapped)?;
        return Ok((canonical_data_key(&plaintext)?, KeySource::Protected));
    }

    if database_exists {
        return Err(StoreError::MissingKey);
    }

    let key = generate_key();
    let wrapped = storage.encrypt_string(&key.to_base64())?;
    write_private_atomic(&protected_path, &wrapped, true)?;
    Ok((key, KeySource::Protected))
}

/// Resolve the data key for an isolated mail profile.
///
/// Precedence is explicit key (tests and `MAIL_DATA_KEY`), then an existing
/// local key file. A new local key file is created only when `mail.sqlite`
/// does not exist. If the database exists and its key is absent or malformed,
/// this function fails instead of resetting the profile. This raw local-profile
/// format is not a production desktop fallback; production startup must use
/// `resolve_desktop_data_key` with OS-backed safe storage.
pub fn resolve_data_key(
    data_dir: &Path,
    explicit_b64_key: Option<&str>,
) -> Result<(DataKey, KeySource), StoreError> {
    if let Some(value) = explicit_b64_key {
        return Ok((DataKey::from_base64(value)?, KeySource::Explicit));
    }

    fs::create_dir_all(data_dir).map_err(StoreError::io(data_dir.to_path_buf()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700))
            .map_err(StoreError::io(data_dir.to_path_buf()))?;
    }

    let key_path = local_key_path(data_dir);
    if key_path.exists() {
        return Ok((read_local_key(&key_path)?, KeySource::LocalFile));
    }
    if database_path(data_dir).exists() {
        return Err(StoreError::MissingKey);
    }
    Ok((create_local_key(&key_path)?, KeySource::LocalFile))
}

/// Decode `MAIL_DATA_KEY` exactly as the TypeScript service does: canonical
/// base64 encoding 32 bytes. This helper does not read the environment itself,
/// keeping tests and callers explicit about secret handling.
pub fn explicit_key_from_env_value(value: &str) -> Result<DataKey, StoreError> {
    DataKey::from_base64(value)
}

pub fn encode_key_for_environment(key: &DataKey) -> String {
    BASE64.encode(key.bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyring_v2_payload_round_trips_and_rejects_tampering() {
        let wrapping_key = generate_key();
        let plaintext = generate_key().to_base64();
        let account = format!("mail-wrap-{}", Uuid::new_v4().simple());
        let payload = encrypt_keyring_payload_v2(&account, &wrapping_key, &plaintext).unwrap();
        assert!(payload.starts_with(KEYRING_WRAPPED_KEY_PREFIX_V2));
        assert!(!String::from_utf8_lossy(&payload).contains(plaintext.as_str()));
        let (saved_account, encoded) = parse_keyring_payload_v2(&payload).unwrap();
        assert_eq!(saved_account, account);
        assert_eq!(
            decrypt_keyring_payload_with_key(&wrapping_key, encoded).unwrap(),
            plaintext
        );

        let mut tampered = payload.clone();
        let index = tampered.len() - 2;
        tampered[index] = if tampered[index] == b'A' { b'B' } else { b'A' };
        let (_, encoded) = parse_keyring_payload_v2(&tampered).unwrap();
        assert!(decrypt_keyring_payload_with_key(&wrapping_key, encoded).is_err());
        assert!(decrypt_keyring_payload_with_key(&generate_key(), encoded).is_err());
        assert!(parse_keyring_payload_v2(&payload[1..]).is_err());
        assert!(
            encrypt_keyring_payload_v2("mail-wrap-not-a-uuid", &wrapping_key, &plaintext).is_err()
        );
    }

    #[test]
    fn legacy_keyring_v1_payload_remains_decryptable() {
        let wrapping_key = generate_key();
        let plaintext = generate_key().to_base64();
        let encoded = encrypt_bytes(&wrapping_key, plaintext.as_bytes()).unwrap();
        let mut payload = KEYRING_WRAPPED_KEY_PREFIX_V1.to_vec();
        payload.extend_from_slice(encoded.as_bytes());
        assert_eq!(
            decrypt_keyring_payload_v1(&wrapping_key, &payload).unwrap(),
            plaintext
        );
        assert!(decrypt_keyring_payload_v1(&generate_key(), &payload).is_err());
    }
}
