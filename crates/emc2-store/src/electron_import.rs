//! Read-only inspection and import planning for copied Electron profiles.
//!
//! The planner validates filesystem shape, key-artifact relationships and
//! ciphertext layout, then reports the external OS credential inputs needed
//! for a later keyed import. It never opens real OS credential stores and
//! never writes, rewrites or repairs Electron profile artifacts.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use emc2_core::sha256_hex;

use crate::electron_safe_storage::{
    CBC_DATA_KEY_CIPHERTEXT_LEN, WINDOWS_V10_DATA_KEY_CIPHERTEXT_LEN, ciphertext_prefix,
    parse_windows_local_state,
};
use crate::key::{
    CURRENT_KEY_FILE, CURRENT_KEY_NAME, DATABASE_FILE, LINUX_LOCAL_KEY_FILE, MAX_KEY_PAYLOAD,
    PROTECTED_KEY_FILE, canonical_data_key, parse_current_key_record,
};
use crate::migration::LEGACY_APP_NAME;

pub const KEYCHAIN_IDENTITY_FILE: &str = "keychain-identity.json";
pub const WINDOWS_LOCAL_STATE_FILE: &str = "Local State";
pub const MAX_WINDOWS_LOCAL_STATE_BYTES: u64 = 1024 * 1024;
pub const IMPORT_STORAGE_INVARIANT: &str = "The original OS-bound master secret, or a plaintext data key explicitly recovered and supplied outside this planner, is required. Without it the protected mail key cannot be imported without weakening storage. This planner never rewrites Electron key artifacts or secret-store items.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElectronImportPlatform {
    Windows,
    MacOS,
    Linux,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElectronProfileLayout {
    UserDataRoot,
    MailDirectory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactState {
    NotApplicable,
    Missing,
    Present,
    Invalid(&'static str),
    Unreadable(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArtifactObservation {
    pub state: ArtifactState,
    pub len: Option<u64>,
}

impl ArtifactObservation {
    fn not_applicable() -> Self {
        Self {
            state: ArtifactState::NotApplicable,
            len: None,
        }
    }

    fn missing() -> Self {
        Self {
            state: ArtifactState::Missing,
            len: None,
        }
    }

    pub fn occupied(&self) -> bool {
        matches!(
            self.state,
            ArtifactState::Present | ArtifactState::Invalid(_) | ArtifactState::Unreadable(_)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplicationIdentity {
    Current,
    Legacy,
}

impl ApplicationIdentity {
    pub fn app_name(self) -> &'static str {
        match self {
            Self::Current => CURRENT_KEY_NAME,
            Self::Legacy => LEGACY_APP_NAME,
        }
    }

    pub fn keychain_service(self) -> &'static str {
        match self {
            Self::Current => "Emc² Safe Storage",
            Self::Legacy => "Aggregate Mail Safe Storage",
        }
    }

    /// Electron writes the suffixed account in current versions. The
    /// unsuffixed form is a read-only legacy lookup candidate; import must not
    /// perform Chromium's copy/delete migration.
    pub fn keychain_account_candidates(self) -> [&'static str; 2] {
        match self {
            Self::Current => ["Emc² Key", "Emc²"],
            Self::Legacy => ["Aggregate Mail Key", "Aggregate Mail"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxSecretBackend {
    Libsecret,
    Kwallet,
    Kwallet5,
    Kwallet6,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequiredImportArtifact {
    WindowsLocalStateFile,
    WindowsDpapiUserContext,
    MacOsKeychainSecret {
        identity: ApplicationIdentity,
        service: &'static str,
        account_candidates: [&'static str; 2],
    },
    LinuxSecretStorePassword {
        applications: Vec<&'static str>,
        backends: Vec<LinuxSecretBackend>,
    },
    LinuxLocalFallbackKey,
}

impl RequiredImportArtifact {
    pub fn why_required(&self) -> &'static str {
        match self {
            Self::WindowsLocalStateFile => {
                "Windows safeStorage uses a random profile master key stored only in this file's DPAPI wrapper."
            }
            Self::WindowsDpapiUserContext => {
                "The DPAPI blob is bound to the original Windows user context; without that context or an already recovered master key, the ciphertext cannot be decrypted without weakening storage."
            }
            Self::MacOsKeychainSecret { .. } => {
                "macOS safeStorage derives its AES key from this Keychain secret; the secret is not part of the copied profile."
            }
            Self::LinuxSecretStorePassword { .. } => {
                "Linux v11 safeStorage derives its AES key from a libsecret or KWallet password; the ciphertext does not identify which backend holds it."
            }
            Self::LinuxLocalFallbackKey => {
                "This profile uses ADR 0027's weaker Linux local-key fallback; import may use the key only under an explicit policy and must rewrap it rather than preserving fallback storage."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportableArtifact {
    EncryptedMailDatabase,
    RecoverableMailDataKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportBlocker {
    MailDirectoryInvalid,
    MailDirectoryUnreadable,
    DatabaseInvalid,
    DatabaseUnreadable,
    ProtectedKeyMissing,
    ProtectedKeyInvalid,
    ProtectedKeyUnreadable,
    CiphertextMalformed,
    UnexpectedCiphertextPrefix,
    UnsupportedWindowsLegacyDpapi,
    UnsupportedLinuxBasicTextV10,
    WindowsLocalStateMissing,
    WindowsLocalStateInvalid,
    ConflictingKeyArtifacts,
    CurrentKeyRecordInvalid,
    LinuxLocalKeyInvalid,
}

impl ImportBlocker {
    pub fn explanation(self) -> &'static str {
        match self {
            Self::MailDirectoryInvalid => {
                "The Electron mail path is not a real directory; the importer does not follow symlinked or substitute profile directories."
            }
            Self::MailDirectoryUnreadable => {
                "The Electron mail directory exists but its metadata cannot be inspected."
            }
            Self::DatabaseInvalid => "mail.sqlite is not a regular file.",
            Self::DatabaseUnreadable => "mail.sqlite exists but cannot be inspected.",
            Self::ProtectedKeyMissing => {
                "The database exists but the protected Electron key wrapper is absent; inventing or replacing it would weaken storage."
            }
            Self::ProtectedKeyInvalid => {
                "key.protected is not a regular nonempty file within the bounded key-artifact size."
            }
            Self::ProtectedKeyUnreadable => "key.protected exists but cannot be read.",
            Self::CiphertextMalformed => {
                "The selected key ciphertext does not have the exact documented safeStorage layout for a canonical 32-byte data key."
            }
            Self::UnexpectedCiphertextPrefix => {
                "The selected key ciphertext uses a prefix that is invalid for the declared source platform."
            }
            Self::UnsupportedWindowsLegacyDpapi => {
                "Unprefixed Windows ciphertext requires direct legacy DPAPI decryption. Emc²'s Electron history uses profile-bound v10 AES-GCM, so this foundation does not weaken or broaden the import boundary for legacy DPAPI data."
            }
            Self::UnsupportedLinuxBasicTextV10 => {
                "Linux v10 is Chromium's hardcoded basic-text format, not a normal Emc² safeStorage profile. Accepting it as an ordinary protected profile would blur the ADR 0027 storage boundary."
            }
            Self::WindowsLocalStateMissing => {
                "Windows Local State is missing, so the random master key wrapper needed for v10 decryption is unavailable."
            }
            Self::WindowsLocalStateInvalid => {
                "Windows Local State does not contain the exact canonical DPAPI key wrapper layout."
            }
            Self::ConflictingKeyArtifacts => {
                "Both key.protected and key.local are present; the importer cannot choose between protected and weaker fallback semantics."
            }
            Self::CurrentKeyRecordInvalid => {
                "key.current.json is corrupt, orphaned or inconsistent with the original protected-key digest; Electron startup also fails closed for this state."
            }
            Self::LinuxLocalKeyInvalid => {
                "key.local is not canonical base64 encoding exactly 32 bytes."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportWarning {
    MacOsIdentityNotConfirmed,
    MacOsIdentityMetadataMalformed,
    MacOsIdentityMetadataStale,
    UnexpectedCurrentKeyRecord,
    LinuxLocalKeyWeakensSourceAtRest,
    OrphanedKeyMaterial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeychainIdentityAssessment {
    NotApplicable,
    Missing,
    Confirmed(ApplicationIdentity),
    Malformed,
    Stale,
    Unreadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurrentKeyRecordAssessment {
    NotApplicable,
    Missing,
    Valid,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElectronCipherFormat {
    WindowsV10Gcm,
    MacOsV10Cbc,
    LinuxV11Cbc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElectronCiphertextAssessment {
    NotApplicable,
    Missing,
    ValidExpectedShape(ElectronCipherFormat),
    UnexpectedPrefix,
    UnsupportedWindowsLegacyDpapi,
    UnsupportedLinuxBasicTextV10,
    Malformed(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySourceArtifact {
    None,
    ProtectedKey,
    CurrentKeyRecord,
    LinuxLocalFallbackKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElectronImportVerdict {
    /// File artifacts have the expected shape. A keyed import can be planned
    /// once the listed external master-secret input is supplied.
    ReadyWhenMasterSecretSupplied,
    /// Only the ADR 0027 weaker Linux local-key source is available. A future
    /// import must make that policy explicit and rewrap the key into Rune-native
    /// protected storage.
    RequiresWeakeningPolicy,
    /// Required artifacts are missing, invalid, conflicting or unsupported.
    Blocked,
    /// There is no mail database whose contents could be imported.
    NoImportableData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElectronImportPlan {
    pub platform: ElectronImportPlatform,
    pub layout: ElectronProfileLayout,
    pub supplied_path: PathBuf,
    pub mail_dir: PathBuf,
    pub mail_directory: ArtifactObservation,
    pub database: ArtifactObservation,
    pub protected_key: ArtifactObservation,
    pub protected_key_sha256: Option<String>,
    pub windows_local_state: ArtifactObservation,
    pub current_key_record: ArtifactObservation,
    pub current_key_record_assessment: CurrentKeyRecordAssessment,
    pub keychain_identity_file: ArtifactObservation,
    pub keychain_identity_assessment: KeychainIdentityAssessment,
    pub macos_keychain_identities: Vec<ApplicationIdentity>,
    pub linux_local_key: ArtifactObservation,
    pub selected_key_source: KeySourceArtifact,
    pub ciphertext: ElectronCiphertextAssessment,
    pub importable_artifacts: Vec<ImportableArtifact>,
    pub required_artifacts: Vec<RequiredImportArtifact>,
    pub blockers: Vec<ImportBlocker>,
    pub warnings: Vec<ImportWarning>,
    pub verdict: ElectronImportVerdict,
    pub storage_invariant: &'static str,
}

fn inspect_directory(path: &Path) -> ArtifactObservation {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => ArtifactObservation {
            state: ArtifactState::Present,
            len: None,
        },
        Ok(_) => ArtifactObservation {
            state: ArtifactState::Invalid("not-a-directory"),
            len: None,
        },
        Err(error) if error.kind() == ErrorKind::NotFound => ArtifactObservation::missing(),
        Err(_) => ArtifactObservation {
            state: ArtifactState::Unreadable("metadata-read-failed"),
            len: None,
        },
    }
}

fn inspect_file(path: &Path) -> ArtifactObservation {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => ArtifactObservation {
            state: ArtifactState::Present,
            len: Some(metadata.len()),
        },
        Ok(_) => ArtifactObservation {
            state: ArtifactState::Invalid("not-a-regular-file"),
            len: None,
        },
        Err(error) if error.kind() == ErrorKind::NotFound => ArtifactObservation::missing(),
        Err(_) => ArtifactObservation {
            state: ArtifactState::Unreadable("metadata-read-failed"),
            len: None,
        },
    }
}

fn read_file_artifact(
    path: &Path,
    max_len: u64,
    allow_empty: bool,
) -> (ArtifactObservation, Option<Vec<u8>>) {
    let mut observation = inspect_file(path);
    if observation.state != ArtifactState::Present {
        return (observation, None);
    }
    let expected_len = observation.len.unwrap_or(0);
    if (!allow_empty && expected_len == 0) || expected_len > max_len {
        observation.state = if expected_len == 0 {
            ArtifactState::Invalid("empty")
        } else {
            ArtifactState::Invalid("oversized")
        };
        return (observation, None);
    }
    match fs::read(path) {
        Ok(bytes) if bytes.len() as u64 == expected_len => (observation, Some(bytes)),
        Ok(_) => {
            observation.state = ArtifactState::Invalid("changed-while-reading");
            (observation, None)
        }
        Err(_) => {
            observation.state = ArtifactState::Unreadable("read-failed");
            (observation, None)
        }
    }
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn parse_identity_metadata(
    bytes: &[u8],
    protected_digest: Option<&str>,
) -> KeychainIdentityAssessment {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return KeychainIdentityAssessment::Malformed;
    };
    let Some(object) = value.as_object() else {
        return KeychainIdentityAssessment::Malformed;
    };
    let mut fields = object.keys().map(String::as_str).collect::<Vec<_>>();
    fields.sort_unstable();
    if fields != ["name", "protectedKeySha256"] {
        return KeychainIdentityAssessment::Malformed;
    }
    let Some(name) = object["name"].as_str() else {
        return KeychainIdentityAssessment::Malformed;
    };
    let Some(digest) = object["protectedKeySha256"].as_str() else {
        return KeychainIdentityAssessment::Malformed;
    };
    if !valid_digest(digest) {
        return KeychainIdentityAssessment::Malformed;
    }
    if Some(digest) != protected_digest {
        return KeychainIdentityAssessment::Stale;
    }
    if name == CURRENT_KEY_NAME {
        KeychainIdentityAssessment::Confirmed(ApplicationIdentity::Current)
    } else if name == LEGACY_APP_NAME {
        KeychainIdentityAssessment::Confirmed(ApplicationIdentity::Legacy)
    } else {
        KeychainIdentityAssessment::Malformed
    }
}

fn assess_ciphertext(
    platform: ElectronImportPlatform,
    ciphertext: Option<&[u8]>,
    source: KeySourceArtifact,
) -> ElectronCiphertextAssessment {
    if source == KeySourceArtifact::LinuxLocalFallbackKey {
        return ElectronCiphertextAssessment::NotApplicable;
    }
    let Some(ciphertext) = ciphertext else {
        return ElectronCiphertextAssessment::Missing;
    };
    match (platform, ciphertext_prefix(ciphertext)) {
        (
            ElectronImportPlatform::Windows,
            Some(crate::electron_safe_storage::ElectronCiphertextPrefix::V10),
        ) => {
            if ciphertext.len() == WINDOWS_V10_DATA_KEY_CIPHERTEXT_LEN {
                ElectronCiphertextAssessment::ValidExpectedShape(
                    ElectronCipherFormat::WindowsV10Gcm,
                )
            } else {
                ElectronCiphertextAssessment::Malformed("windows-v10-exact-length")
            }
        }
        (
            ElectronImportPlatform::Windows,
            Some(crate::electron_safe_storage::ElectronCiphertextPrefix::V11),
        ) => ElectronCiphertextAssessment::UnexpectedPrefix,
        (ElectronImportPlatform::Windows, None) => {
            ElectronCiphertextAssessment::UnsupportedWindowsLegacyDpapi
        }
        (
            ElectronImportPlatform::MacOS,
            Some(crate::electron_safe_storage::ElectronCiphertextPrefix::V10),
        ) => {
            if ciphertext.len() == CBC_DATA_KEY_CIPHERTEXT_LEN {
                ElectronCiphertextAssessment::ValidExpectedShape(ElectronCipherFormat::MacOsV10Cbc)
            } else {
                ElectronCiphertextAssessment::Malformed("macos-v10-exact-length")
            }
        }
        (
            ElectronImportPlatform::MacOS,
            Some(crate::electron_safe_storage::ElectronCiphertextPrefix::V11),
        ) => ElectronCiphertextAssessment::UnexpectedPrefix,
        (ElectronImportPlatform::MacOS, None) => {
            ElectronCiphertextAssessment::Malformed("missing-v10-prefix")
        }
        (
            ElectronImportPlatform::Linux,
            Some(crate::electron_safe_storage::ElectronCiphertextPrefix::V11),
        ) => {
            if ciphertext.len() == CBC_DATA_KEY_CIPHERTEXT_LEN {
                ElectronCiphertextAssessment::ValidExpectedShape(ElectronCipherFormat::LinuxV11Cbc)
            } else {
                ElectronCiphertextAssessment::Malformed("linux-v11-exact-length")
            }
        }
        (
            ElectronImportPlatform::Linux,
            Some(crate::electron_safe_storage::ElectronCiphertextPrefix::V10),
        ) => ElectronCiphertextAssessment::UnsupportedLinuxBasicTextV10,
        (ElectronImportPlatform::Linux, None) => {
            ElectronCiphertextAssessment::Malformed("missing-v11-prefix")
        }
    }
}

/// Inspect an Electron user-data root containing `mail/` and, on Windows,
/// `Local State`. The path is treated as untrusted input and is only read.
pub fn inspect_electron_user_data_root(
    root: &Path,
    platform: ElectronImportPlatform,
) -> ElectronImportPlan {
    inspect_profile(
        root.to_path_buf(),
        root.join("mail"),
        ElectronProfileLayout::UserDataRoot,
        platform,
    )
}

/// Inspect an already-selected Electron mail directory. This is explicit so
/// callers cannot accidentally make the planner guess whether a path is a
/// user-data root or its nested mail directory.
pub fn inspect_electron_mail_dir(
    mail_dir: &Path,
    platform: ElectronImportPlatform,
) -> ElectronImportPlan {
    inspect_profile(
        mail_dir.to_path_buf(),
        mail_dir.to_path_buf(),
        ElectronProfileLayout::MailDirectory,
        platform,
    )
}

fn inspect_profile(
    supplied_path: PathBuf,
    mail_dir: PathBuf,
    layout: ElectronProfileLayout,
    platform: ElectronImportPlatform,
) -> ElectronImportPlan {
    let mail_directory = inspect_directory(&mail_dir);
    if matches!(
        mail_directory.state,
        ArtifactState::Invalid(_) | ArtifactState::Unreadable(_)
    ) {
        let blocker = if matches!(mail_directory.state, ArtifactState::Invalid(_)) {
            ImportBlocker::MailDirectoryInvalid
        } else {
            ImportBlocker::MailDirectoryUnreadable
        };
        return ElectronImportPlan {
            platform,
            layout,
            supplied_path,
            mail_dir,
            mail_directory,
            database: ArtifactObservation::not_applicable(),
            protected_key: ArtifactObservation::not_applicable(),
            protected_key_sha256: None,
            windows_local_state: ArtifactObservation::not_applicable(),
            current_key_record: ArtifactObservation::not_applicable(),
            current_key_record_assessment: CurrentKeyRecordAssessment::NotApplicable,
            keychain_identity_file: ArtifactObservation::not_applicable(),
            keychain_identity_assessment: KeychainIdentityAssessment::NotApplicable,
            macos_keychain_identities: Vec::new(),
            linux_local_key: ArtifactObservation::not_applicable(),
            selected_key_source: KeySourceArtifact::None,
            ciphertext: ElectronCiphertextAssessment::NotApplicable,
            importable_artifacts: Vec::new(),
            required_artifacts: Vec::new(),
            blockers: vec![blocker],
            warnings: Vec::new(),
            verdict: ElectronImportVerdict::Blocked,
            storage_invariant: IMPORT_STORAGE_INVARIANT,
        };
    }
    let database = inspect_file(&mail_dir.join(DATABASE_FILE));
    let (protected_key, protected_bytes) = read_file_artifact(
        &mail_dir.join(PROTECTED_KEY_FILE),
        MAX_KEY_PAYLOAD as u64,
        false,
    );
    let protected_key_sha256 = protected_bytes.as_ref().map(|bytes| sha256_hex(bytes));

    let (windows_local_state, windows_local_state_bytes) = if platform
        == ElectronImportPlatform::Windows
        && layout == ElectronProfileLayout::UserDataRoot
    {
        read_file_artifact(
            &supplied_path.join(WINDOWS_LOCAL_STATE_FILE),
            MAX_WINDOWS_LOCAL_STATE_BYTES,
            false,
        )
    } else {
        (ArtifactObservation::not_applicable(), None)
    };
    let mut windows_local_state = windows_local_state;
    if windows_local_state.state == ArtifactState::Present {
        let malformed = match windows_local_state_bytes.as_ref() {
            Some(bytes) => parse_windows_local_state(bytes).is_err(),
            None => true,
        };
        if malformed {
            windows_local_state.state = ArtifactState::Invalid("malformed-local-state");
        }
    }

    let current_path = mail_dir.join(CURRENT_KEY_FILE);
    let unexpected_current =
        platform != ElectronImportPlatform::MacOS && inspect_file(&current_path).occupied();
    let (current_key_record, current_bytes) = if platform == ElectronImportPlatform::MacOS {
        read_file_artifact(&current_path, MAX_KEY_PAYLOAD as u64, false)
    } else {
        (ArtifactObservation::not_applicable(), None)
    };

    let mut current_record_value = None;
    let current_key_record_assessment = if platform != ElectronImportPlatform::MacOS {
        CurrentKeyRecordAssessment::NotApplicable
    } else if current_key_record.state == ArtifactState::Missing {
        CurrentKeyRecordAssessment::Missing
    } else if current_key_record.state != ArtifactState::Present {
        CurrentKeyRecordAssessment::Invalid
    } else {
        let parsed = current_bytes.as_ref().and_then(|bytes| {
            std::str::from_utf8(bytes)
                .ok()
                .and_then(|text| parse_current_key_record(text).ok())
        });
        match (parsed, protected_key_sha256.as_deref()) {
            (Some(record), Some(digest)) if record.source_protected_key_sha256 == digest => {
                current_record_value = Some(record);
                CurrentKeyRecordAssessment::Valid
            }
            _ => CurrentKeyRecordAssessment::Invalid,
        }
    };

    let (keychain_identity_file, keychain_identity_bytes) =
        if platform == ElectronImportPlatform::MacOS {
            read_file_artifact(&mail_dir.join(KEYCHAIN_IDENTITY_FILE), 1024, false)
        } else {
            (ArtifactObservation::not_applicable(), None)
        };
    let keychain_identity_assessment = if platform != ElectronImportPlatform::MacOS {
        KeychainIdentityAssessment::NotApplicable
    } else if keychain_identity_file.state == ArtifactState::Missing {
        KeychainIdentityAssessment::Missing
    } else if keychain_identity_file.state == ArtifactState::Unreadable("metadata-read-failed")
        || keychain_identity_file.state == ArtifactState::Unreadable("read-failed")
    {
        KeychainIdentityAssessment::Unreadable
    } else if let Some(bytes) = keychain_identity_bytes.as_ref() {
        parse_identity_metadata(bytes, protected_key_sha256.as_deref())
    } else {
        KeychainIdentityAssessment::Malformed
    };

    let mut macos_keychain_identities = Vec::new();
    if platform == ElectronImportPlatform::MacOS {
        if current_key_record_assessment == CurrentKeyRecordAssessment::Valid {
            macos_keychain_identities.push(ApplicationIdentity::Current);
        } else if let KeychainIdentityAssessment::Confirmed(identity) = keychain_identity_assessment
        {
            macos_keychain_identities.push(identity);
        } else {
            macos_keychain_identities.push(ApplicationIdentity::Current);
            macos_keychain_identities.push(ApplicationIdentity::Legacy);
        }
    }

    let (mut linux_local_key, linux_local_bytes) = if platform == ElectronImportPlatform::Linux {
        read_file_artifact(&mail_dir.join(LINUX_LOCAL_KEY_FILE), 1024, false)
    } else {
        (ArtifactObservation::not_applicable(), None)
    };
    let linux_local_valid = if linux_local_key.state == ArtifactState::Present {
        let valid = linux_local_bytes
            .as_ref()
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| canonical_data_key(text.trim()).ok())
            .is_some();
        if !valid {
            linux_local_key.state = ArtifactState::Invalid("not-canonical-32-byte-key");
        }
        valid
    } else {
        false
    };

    let mut selected_key_source = KeySourceArtifact::None;
    let selected_ciphertext = if current_key_record_assessment == CurrentKeyRecordAssessment::Valid
    {
        selected_key_source = KeySourceArtifact::CurrentKeyRecord;
        current_record_value
            .as_ref()
            .and_then(|record| BASE64.decode(&record.wrapped_key).ok())
    } else if protected_key.state == ArtifactState::Present {
        selected_key_source = KeySourceArtifact::ProtectedKey;
        protected_bytes
    } else {
        None
    };
    if selected_ciphertext.is_none()
        && platform == ElectronImportPlatform::Linux
        && linux_local_valid
        && !protected_key.occupied()
    {
        selected_key_source = KeySourceArtifact::LinuxLocalFallbackKey;
    }
    let ciphertext = assess_ciphertext(
        platform,
        selected_ciphertext.as_deref(),
        selected_key_source,
    );

    let mut importable_artifacts = Vec::new();
    let mut required_artifacts = Vec::new();
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();

    if unexpected_current {
        warnings.push(ImportWarning::UnexpectedCurrentKeyRecord);
    }
    if current_key_record_assessment != CurrentKeyRecordAssessment::Valid {
        match keychain_identity_assessment {
            KeychainIdentityAssessment::Malformed | KeychainIdentityAssessment::Unreadable => {
                warnings.push(ImportWarning::MacOsIdentityMetadataMalformed);
                warnings.push(ImportWarning::MacOsIdentityNotConfirmed);
            }
            KeychainIdentityAssessment::Stale => {
                warnings.push(ImportWarning::MacOsIdentityMetadataStale);
                warnings.push(ImportWarning::MacOsIdentityNotConfirmed);
            }
            KeychainIdentityAssessment::Missing => {
                warnings.push(ImportWarning::MacOsIdentityNotConfirmed);
            }
            KeychainIdentityAssessment::NotApplicable
            | KeychainIdentityAssessment::Confirmed(_) => {}
        }
    }
    if linux_local_valid {
        warnings.push(ImportWarning::LinuxLocalKeyWeakensSourceAtRest);
    }

    if database.state == ArtifactState::Missing {
        if protected_key.occupied() || linux_local_key.occupied() || current_key_record.occupied() {
            warnings.push(ImportWarning::OrphanedKeyMaterial);
        }
        return ElectronImportPlan {
            platform,
            layout,
            supplied_path,
            mail_dir,
            mail_directory,
            database,
            protected_key,
            protected_key_sha256,
            windows_local_state,
            current_key_record,
            current_key_record_assessment,
            keychain_identity_file,
            keychain_identity_assessment,
            macos_keychain_identities,
            linux_local_key,
            selected_key_source,
            ciphertext,
            importable_artifacts,
            required_artifacts,
            blockers,
            warnings,
            verdict: ElectronImportVerdict::NoImportableData,
            storage_invariant: IMPORT_STORAGE_INVARIANT,
        };
    }

    match database.state {
        ArtifactState::Invalid(_) => blockers.push(ImportBlocker::DatabaseInvalid),
        ArtifactState::Unreadable(_) => blockers.push(ImportBlocker::DatabaseUnreadable),
        ArtifactState::Present | ArtifactState::Missing | ArtifactState::NotApplicable => {}
    }

    if database.state == ArtifactState::Present {
        importable_artifacts.push(ImportableArtifact::EncryptedMailDatabase);
    }

    if protected_key.occupied() && linux_local_key.occupied() {
        blockers.push(ImportBlocker::ConflictingKeyArtifacts);
    }
    if current_key_record_assessment == CurrentKeyRecordAssessment::Invalid {
        blockers.push(ImportBlocker::CurrentKeyRecordInvalid);
    }

    match protected_key.state {
        ArtifactState::Missing => {
            if selected_key_source != KeySourceArtifact::LinuxLocalFallbackKey {
                blockers.push(ImportBlocker::ProtectedKeyMissing);
            }
        }
        ArtifactState::Invalid(_) => blockers.push(ImportBlocker::ProtectedKeyInvalid),
        ArtifactState::Unreadable(_) => blockers.push(ImportBlocker::ProtectedKeyUnreadable),
        ArtifactState::Present | ArtifactState::NotApplicable => {}
    }
    if platform == ElectronImportPlatform::Linux
        && linux_local_key.occupied()
        && !linux_local_valid
        && !protected_key.occupied()
    {
        blockers.push(ImportBlocker::LinuxLocalKeyInvalid);
    }

    match ciphertext {
        ElectronCiphertextAssessment::Malformed(_) => {
            blockers.push(ImportBlocker::CiphertextMalformed)
        }
        ElectronCiphertextAssessment::UnexpectedPrefix => {
            blockers.push(ImportBlocker::UnexpectedCiphertextPrefix)
        }
        ElectronCiphertextAssessment::UnsupportedWindowsLegacyDpapi => {
            blockers.push(ImportBlocker::UnsupportedWindowsLegacyDpapi)
        }
        ElectronCiphertextAssessment::UnsupportedLinuxBasicTextV10 => {
            blockers.push(ImportBlocker::UnsupportedLinuxBasicTextV10)
        }
        ElectronCiphertextAssessment::ValidExpectedShape(_)
        | ElectronCiphertextAssessment::Missing
        | ElectronCiphertextAssessment::NotApplicable => {}
    }

    if platform == ElectronImportPlatform::Windows && protected_key.occupied() {
        match windows_local_state.state {
            ArtifactState::Missing | ArtifactState::NotApplicable => {
                blockers.push(ImportBlocker::WindowsLocalStateMissing)
            }
            ArtifactState::Invalid(_) | ArtifactState::Unreadable(_) => {
                blockers.push(ImportBlocker::WindowsLocalStateInvalid)
            }
            ArtifactState::Present => {}
        }
    }

    if matches!(
        ciphertext,
        ElectronCiphertextAssessment::ValidExpectedShape(_)
    ) {
        importable_artifacts.push(ImportableArtifact::RecoverableMailDataKey);
        match platform {
            ElectronImportPlatform::Windows => {
                required_artifacts.push(RequiredImportArtifact::WindowsLocalStateFile);
                required_artifacts.push(RequiredImportArtifact::WindowsDpapiUserContext);
            }
            ElectronImportPlatform::MacOS => {
                for identity in &macos_keychain_identities {
                    required_artifacts.push(RequiredImportArtifact::MacOsKeychainSecret {
                        identity: *identity,
                        service: identity.keychain_service(),
                        account_candidates: identity.keychain_account_candidates(),
                    });
                }
            }
            ElectronImportPlatform::Linux => {
                required_artifacts.push(RequiredImportArtifact::LinuxSecretStorePassword {
                    applications: vec![
                        ApplicationIdentity::Current.app_name(),
                        ApplicationIdentity::Legacy.app_name(),
                    ],
                    backends: vec![
                        LinuxSecretBackend::Libsecret,
                        LinuxSecretBackend::Kwallet5,
                        LinuxSecretBackend::Kwallet6,
                        LinuxSecretBackend::Kwallet,
                    ],
                });
            }
        }
    } else if selected_key_source == KeySourceArtifact::LinuxLocalFallbackKey && linux_local_valid {
        importable_artifacts.push(ImportableArtifact::RecoverableMailDataKey);
        required_artifacts.push(RequiredImportArtifact::LinuxLocalFallbackKey);
    }

    importable_artifacts.dedup();
    required_artifacts.dedup();
    blockers.dedup();
    warnings.dedup();

    let verdict = if !blockers.is_empty() {
        ElectronImportVerdict::Blocked
    } else if matches!(
        ciphertext,
        ElectronCiphertextAssessment::ValidExpectedShape(_)
    ) {
        ElectronImportVerdict::ReadyWhenMasterSecretSupplied
    } else if selected_key_source == KeySourceArtifact::LinuxLocalFallbackKey && linux_local_valid {
        ElectronImportVerdict::RequiresWeakeningPolicy
    } else {
        ElectronImportVerdict::Blocked
    };

    ElectronImportPlan {
        platform,
        layout,
        supplied_path,
        mail_dir,
        mail_directory,
        database,
        protected_key,
        protected_key_sha256,
        windows_local_state,
        current_key_record,
        current_key_record_assessment,
        keychain_identity_file,
        keychain_identity_assessment,
        macos_keychain_identities,
        linux_local_key,
        selected_key_source,
        ciphertext,
        importable_artifacts,
        required_artifacts,
        blockers,
        warnings,
        verdict,
        storage_invariant: IMPORT_STORAGE_INVARIANT,
    }
}
