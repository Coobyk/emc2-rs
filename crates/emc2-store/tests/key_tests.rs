use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Barrier, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use emc2_store::{
    DesktopPlatform, KeySource, SafeStorageAdapter, StoreError, generate_key,
    resolve_desktop_data_key,
};
use uuid::Uuid;

const FAKE_PREFIX: &[u8] = b"fake-safe-storage-v1:";

struct TempProfile {
    path: PathBuf,
}

impl TempProfile {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("emc2-key-test-{name}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempProfile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct FakeSafeStorage {
    available: bool,
    decrypt_error: bool,
}

impl FakeSafeStorage {
    fn available() -> Self {
        Self {
            available: true,
            decrypt_error: false,
        }
    }

    fn unavailable() -> Self {
        Self {
            available: false,
            decrypt_error: false,
        }
    }

    fn decrypt_fails() -> Self {
        Self {
            available: true,
            decrypt_error: true,
        }
    }
}

const RACE_PREFIX: &[u8] = b"race-safe-storage-v1:";

struct RacingSafeStorage {
    barrier: Barrier,
    next: Mutex<u64>,
}

impl RacingSafeStorage {
    fn pair() -> Self {
        Self {
            barrier: Barrier::new(2),
            next: Mutex::new(0),
        }
    }
}

impl SafeStorageAdapter for RacingSafeStorage {
    fn encryption_available(&self) -> bool {
        true
    }

    fn encrypt_string(&self, plaintext: &str) -> Result<Vec<u8>, StoreError> {
        // Hold both creators inside encryption until both have passed the
        // protected-file existence check. The write side must then decide the
        // race atomically rather than overwriting the winner.
        self.barrier.wait();
        let id = {
            let mut next = self.next.lock().unwrap();
            *next += 1;
            *next
        };
        let mut output = RACE_PREFIX.to_vec();
        output.extend(id.to_string().as_bytes());
        output.push(b':');
        output.extend(plaintext.bytes().map(|byte| byte ^ 0x5a));
        Ok(output)
    }

    fn decrypt_string(&self, ciphertext: &[u8]) -> Result<String, StoreError> {
        let encoded = ciphertext
            .strip_prefix(RACE_PREFIX)
            .ok_or(StoreError::InvalidKey)?;
        let separator = encoded
            .iter()
            .position(|byte| *byte == b':')
            .ok_or(StoreError::InvalidKey)?;
        let plaintext: Vec<u8> = encoded[separator + 1..]
            .iter()
            .map(|byte| *byte ^ 0x5a)
            .collect();
        String::from_utf8(plaintext).map_err(|_| StoreError::InvalidKey)
    }
}

impl SafeStorageAdapter for FakeSafeStorage {
    fn encryption_available(&self) -> bool {
        self.available
    }

    fn encrypt_string(&self, plaintext: &str) -> Result<Vec<u8>, StoreError> {
        if !self.available {
            return Err(StoreError::Keyring("unavailable".into()));
        }
        let mut output = FAKE_PREFIX.to_vec();
        output.extend(plaintext.bytes().map(|byte| byte ^ 0x5a));
        Ok(output)
    }

    fn decrypt_string(&self, ciphertext: &[u8]) -> Result<String, StoreError> {
        if !self.available || self.decrypt_error {
            return Err(StoreError::Keyring("decrypt failed".into()));
        }
        let encoded = ciphertext
            .strip_prefix(FAKE_PREFIX)
            .ok_or(StoreError::InvalidKey)?;
        let plaintext: Vec<u8> = encoded.iter().map(|byte| *byte ^ 0x5a).collect();
        String::from_utf8(plaintext).map_err(|_| StoreError::InvalidKey)
    }
}

#[test]
fn protected_key_creation_excludes_plaintext_and_never_rewrites_existing_file() {
    let profile = TempProfile::new("protected-round-trip");
    let storage = FakeSafeStorage::available();

    let (created, source) =
        resolve_desktop_data_key(&profile.path, DesktopPlatform::Windows, &storage).unwrap();
    assert_eq!(source, KeySource::Protected);
    let protected_before = fs::read(profile.path.join("key.protected")).unwrap();
    assert!(protected_before.starts_with(FAKE_PREFIX));
    assert!(!String::from_utf8_lossy(&protected_before).contains(created.to_base64().as_str()));

    let (reopened, source) =
        resolve_desktop_data_key(&profile.path, DesktopPlatform::Windows, &storage).unwrap();
    assert_eq!(source, KeySource::Protected);
    assert_eq!(reopened.to_base64(), created.to_base64());
    assert_eq!(
        fs::read(profile.path.join("key.protected")).unwrap(),
        protected_before
    );
    assert!(!profile.path.join("key").exists());
    assert!(!profile.path.join("key.local").exists());
}

#[test]
fn protected_key_resolution_fails_closed_without_rewriting() {
    let profile = TempProfile::new("protected-fail-closed");
    let storage = FakeSafeStorage::available();
    let (_, source) =
        resolve_desktop_data_key(&profile.path, DesktopPlatform::MacOS, &storage).unwrap();
    assert_eq!(source, KeySource::Protected);
    let protected_before = fs::read(profile.path.join("key.protected")).unwrap();

    let unavailable = FakeSafeStorage::unavailable();
    assert!(matches!(
        resolve_desktop_data_key(&profile.path, DesktopPlatform::MacOS, &unavailable),
        Err(StoreError::MissingKey)
    ));
    let decrypt_fails = FakeSafeStorage::decrypt_fails();
    assert!(
        resolve_desktop_data_key(&profile.path, DesktopPlatform::MacOS, &decrypt_fails).is_err()
    );
    assert_eq!(
        fs::read(profile.path.join("key.protected")).unwrap(),
        protected_before
    );
    assert!(!profile.path.join("key.local").exists());

    let database = TempProfile::new("database-without-key");
    fs::write(database.path.join("mail.sqlite"), b"sqlite-bytes").unwrap();
    assert!(matches!(
        resolve_desktop_data_key(&database.path, DesktopPlatform::Linux, &storage),
        Err(StoreError::MissingKey)
    ));
    assert!(!database.path.join("key.protected").exists());
    assert!(!database.path.join("key.local").exists());

    let orphan_current = TempProfile::new("orphan-current-record");
    fs::write(orphan_current.path.join("key.current.json"), b"{}").unwrap();
    assert!(matches!(
        resolve_desktop_data_key(
            &orphan_current.path,
            DesktopPlatform::Linux,
            &FakeSafeStorage::unavailable(),
        ),
        Err(StoreError::InvalidKey)
    ));
    assert!(!orphan_current.path.join("key.local").exists());
}

#[test]
fn linux_fallback_is_created_only_for_a_fresh_linux_profile() {
    let unavailable = FakeSafeStorage::unavailable();
    let linux = TempProfile::new("linux-fresh-fallback");
    let (fallback, source) =
        resolve_desktop_data_key(&linux.path, DesktopPlatform::Linux, &unavailable).unwrap();
    assert_eq!(source, KeySource::LinuxLocalFallback);
    assert_eq!(
        fs::read_to_string(linux.path.join("key.local")).unwrap(),
        fallback.to_base64()
    );
    assert!(!linux.path.join("key.protected").exists());
    assert!(!linux.path.join("key").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(linux.path.join("key.local"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    for platform in [DesktopPlatform::MacOS, DesktopPlatform::Windows] {
        let profile = TempProfile::new("no-nonlinux-fallback");
        assert!(matches!(
            resolve_desktop_data_key(&profile.path, platform, &unavailable),
            Err(StoreError::MissingKey)
        ));
        assert!(!profile.path.join("key.local").exists());
        assert!(!profile.path.join("key.protected").exists());
    }

    let unsupported = TempProfile::new("unsupported-platform");
    assert!(matches!(
        resolve_desktop_data_key(
            &unsupported.path,
            DesktopPlatform::Other,
            &FakeSafeStorage::available(),
        ),
        Err(StoreError::MissingKey)
    ));
    assert!(!unsupported.path.join("key.local").exists());
    assert!(!unsupported.path.join("key.protected").exists());
}

#[test]
fn existing_linux_local_key_is_reused_and_damage_fails_closed() {
    let profile = TempProfile::new("existing-linux-local");
    let key = generate_key();
    fs::write(profile.path.join("key.local"), key.to_base64()).unwrap();
    let (resolved, source) = resolve_desktop_data_key(
        &profile.path,
        DesktopPlatform::Linux,
        &FakeSafeStorage::available(),
    )
    .unwrap();
    assert_eq!(source, KeySource::LinuxLocalFallback);
    assert_eq!(resolved.to_base64(), key.to_base64());
    assert!(!profile.path.join("key.protected").exists());

    let damaged = TempProfile::new("damaged-linux-local");
    fs::write(damaged.path.join("key.local"), b"not canonical base64").unwrap();
    assert!(matches!(
        resolve_desktop_data_key(
            &damaged.path,
            DesktopPlatform::Linux,
            &FakeSafeStorage::available(),
        ),
        Err(StoreError::InvalidKey)
    ));
    assert!(!damaged.path.join("key.protected").exists());

    for platform in [DesktopPlatform::MacOS, DesktopPlatform::Windows] {
        let foreign = TempProfile::new("foreign-local-key");
        fs::write(foreign.path.join("key.local"), key.to_base64()).unwrap();
        assert!(matches!(
            resolve_desktop_data_key(&foreign.path, platform, &FakeSafeStorage::available()),
            Err(StoreError::MissingKey)
        ));
        assert!(!foreign.path.join("key.protected").exists());
    }
}

#[test]
fn concurrent_first_use_creation_has_one_winner_and_never_overwrites_identity() {
    let profile = TempProfile::new("protected-first-use-race");
    let storage = Arc::new(RacingSafeStorage::pair());
    let mut handles = Vec::new();
    for _ in 0..2 {
        let storage = Arc::clone(&storage);
        let path = profile.path.clone();
        handles.push(std::thread::spawn(move || {
            resolve_desktop_data_key(&path, DesktopPlatform::Windows, &*storage)
        }));
    }

    let mut winners = Vec::new();
    let mut failures = 0;
    for handle in handles {
        match handle.join().unwrap() {
            Ok((key, source)) => {
                assert_eq!(source, KeySource::Protected);
                winners.push(key.to_base64());
            }
            Err(_) => failures += 1,
        }
    }
    assert_eq!(winners.len(), 1);
    assert_eq!(failures, 1);
    let winning_payload = fs::read(profile.path.join("key.protected")).unwrap();

    let (reopened, source) =
        resolve_desktop_data_key(&profile.path, DesktopPlatform::Windows, &*storage).unwrap();
    assert_eq!(source, KeySource::Protected);
    assert_eq!(reopened.to_base64(), winners[0]);
    assert_eq!(
        fs::read(profile.path.join("key.protected")).unwrap(),
        winning_payload
    );
}

#[test]
fn desktop_resolution_never_uses_the_raw_local_key_file() {
    let profile = TempProfile::new("raw-key-not-production");
    let raw_key = [7u8; 32];
    fs::write(profile.path.join("key"), raw_key).unwrap();

    let (resolved, source) = resolve_desktop_data_key(
        &profile.path,
        DesktopPlatform::Windows,
        &FakeSafeStorage::available(),
    )
    .unwrap();
    assert_eq!(source, KeySource::Protected);
    assert_ne!(resolved.to_base64(), BASE64.encode(raw_key));
    assert!(profile.path.join("key.protected").exists());
}
