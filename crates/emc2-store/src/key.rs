use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use emc2_core::sha256_hex;

use crate::crypto::{DataKey, generate_key};
use crate::error::StoreError;

pub const DATABASE_FILE: &str = "mail.sqlite";
pub const LOCAL_KEY_FILE: &str = "key";
const KEYRING_SERVICE: &str = "dev.emc2.mail-store";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Explicit,
    Keyring,
    LocalFile,
}

fn database_path(data_dir: &Path) -> PathBuf {
    data_dir.join(DATABASE_FILE)
}

fn local_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join(LOCAL_KEY_FILE)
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

/// Resolve the data key for an isolated mail profile.
///
/// Precedence is explicit key (tests and `MAIL_DATA_KEY`), then an existing
/// local key file. A new local key file is created only when `mail.sqlite`
/// does not exist. If the database exists and its key is absent or malformed,
/// this function fails instead of resetting the profile. Desktop callers that
/// prefer OS credentials should use the explicit keyring helpers above before
/// falling back to this local-profile format.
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
