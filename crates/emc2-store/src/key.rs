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

const KEYRING_WRAPPED_KEY_PREFIX: &[u8] = b"emc2-keyring-aes256gcm-v1:";

/// Safe-storage implementation backed by the operating-system credential store.
///
/// The OS store holds only a random 32-byte wrapping key for this profile.
/// `encrypt_string` output is ASCII: the version prefix above, followed by
/// base64(iv[12] || tag[16] || ciphertext) for the plaintext encrypted with
/// AES-256-GCM under that wrapping key. The mail data key remains inside that
/// authenticated plaintext and is never written to `key.protected` directly.
pub struct KeyringSafeStorage {
    data_dir: PathBuf,
}

impl KeyringSafeStorage {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
        }
    }

    fn load_or_create_wrapping_key(&self) -> Result<DataKey, StoreError> {
        if let Some(key) = load_keyring_key(&self.data_dir)? {
            return Ok(key);
        }
        let key = generate_key();
        save_keyring_key(&self.data_dir, &key)?;
        match load_keyring_key(&self.data_dir)? {
            Some(saved) if saved == key => Ok(key),
            _ => Err(StoreError::Keyring(
                "OS credential-store readback did not return the saved wrapping key".into(),
            )),
        }
    }
}

fn encrypt_keyring_payload(wrapping_key: &DataKey, plaintext: &str) -> Result<Vec<u8>, StoreError> {
    let encrypted = encrypt_bytes(wrapping_key, plaintext.as_bytes())?;
    let mut output = Vec::with_capacity(KEYRING_WRAPPED_KEY_PREFIX.len() + encrypted.len());
    output.extend_from_slice(KEYRING_WRAPPED_KEY_PREFIX);
    output.extend_from_slice(encrypted.as_bytes());
    Ok(output)
}

fn decrypt_keyring_payload(
    wrapping_key: &DataKey,
    ciphertext: &[u8],
) -> Result<String, StoreError> {
    let encoded = ciphertext
        .strip_prefix(KEYRING_WRAPPED_KEY_PREFIX)
        .ok_or(StoreError::InvalidKey)?;
    let encoded = std::str::from_utf8(encoded).map_err(|_| StoreError::InvalidKey)?;
    let plaintext = decrypt_bytes(wrapping_key, encoded)?;
    String::from_utf8(plaintext).map_err(|_| StoreError::InvalidKey)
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
        let wrapping_key = self.load_or_create_wrapping_key()?;
        encrypt_keyring_payload(&wrapping_key, plaintext)
    }

    fn decrypt_string(&self, ciphertext: &[u8]) -> Result<String, StoreError> {
        let wrapping_key = load_keyring_key(&self.data_dir)?.ok_or_else(|| {
            StoreError::Keyring("the OS credential-store wrapping key is missing".into())
        })?;
        decrypt_keyring_payload(&wrapping_key, ciphertext)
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
pub fn load_keyring_key(data_dir: &Path) -> Result<Option<DataKey>, StoreError> {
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

/// Save a 32-byte key in the operating-system credential store for a desktop
/// profile. Callers choose their own profile-specific data directory.
pub fn save_keyring_key(data_dir: &Path, key: &DataKey) -> Result<(), StoreError> {
    keyring_entry(data_dir)?
        .set_secret(key.bytes())
        .map_err(|error| StoreError::Keyring(error.to_string()))
}

/// Desktop-profile helper: use an existing OS-credential key, or create one
/// only for a fresh profile. An existing `mail.sqlite` without its original
/// key is never replaced, reset or re-keyed silently.
pub fn load_or_create_keyring_key(data_dir: &Path) -> Result<(DataKey, KeySource), StoreError> {
    if let Some(key) = load_keyring_key(data_dir)? {
        return Ok((key, KeySource::Keyring));
    }
    if database_path(data_dir).exists() {
        return Err(StoreError::MissingKey);
    }
    let key = generate_key();
    save_keyring_key(data_dir, &key)?;
    Ok((key, KeySource::Keyring))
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
        if fail_if_exists && path.exists() {
            return Err(StoreError::conflict(
                "The protected-key identity record already exists.",
            ));
        }
        fs::rename(&temporary, path).map_err(StoreError::io(path.to_path_buf()))?;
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
    fn keyring_payload_format_round_trips_and_rejects_tampering() {
        let wrapping_key = generate_key();
        let plaintext = generate_key().to_base64();
        let payload = encrypt_keyring_payload(&wrapping_key, &plaintext).unwrap();
        assert!(payload.starts_with(KEYRING_WRAPPED_KEY_PREFIX));
        assert!(!String::from_utf8_lossy(&payload).contains(plaintext.as_str()));
        assert_eq!(
            decrypt_keyring_payload(&wrapping_key, &payload).unwrap(),
            plaintext
        );

        let encoded = std::str::from_utf8(&payload[KEYRING_WRAPPED_KEY_PREFIX.len()..]).unwrap();
        let mut wire = BASE64.decode(encoded).unwrap();
        let last = wire.len() - 1;
        wire[last] ^= 1;
        let mut tampered = KEYRING_WRAPPED_KEY_PREFIX.to_vec();
        tampered.extend_from_slice(BASE64.encode(wire).as_bytes());
        assert!(decrypt_keyring_payload(&wrapping_key, &tampered).is_err());
        assert!(decrypt_keyring_payload(&wrapping_key, &payload[1..]).is_err());
        assert!(decrypt_keyring_payload(&generate_key(), &payload).is_err());
    }
}
