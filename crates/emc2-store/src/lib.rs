#![forbid(unsafe_code)]
//! Wire-compatible AES-256-GCM encrypted SQLite persistence for Emc².

pub mod attachments;
pub mod backup;
pub mod crypto;
pub mod electron_import;
pub mod electron_safe_storage;
pub mod error;
pub mod key;
pub mod maintenance;
pub mod migration;
pub mod proposals;
pub mod store;
pub mod sync;

pub use attachments::{ATTACHMENT_CHUNK_BYTES, AttachmentHold, StoredUpload};
pub use backup::{
    BackupAccount, BackupExport, BackupManifest, BackupPreview, BackupRecordEnvelope, BackupReport,
    WorkspaceBackupPayload, WorkspaceMailState, backup_sha256,
};
pub use crypto::{DataKey, decrypt_json, encrypt_json, generate_key};
pub use electron_import::{
    ApplicationIdentity, ArtifactObservation, ArtifactState, CurrentKeyRecordAssessment,
    ElectronCipherFormat, ElectronCiphertextAssessment, ElectronImportPlan, ElectronImportPlatform,
    ElectronImportVerdict, ElectronProfileLayout, ImportBlocker, ImportWarning, ImportableArtifact,
    KeySourceArtifact, KeychainIdentityAssessment, LinuxSecretBackend, RequiredImportArtifact,
    inspect_electron_mail_dir, inspect_electron_user_data_root,
};
pub use electron_safe_storage::{
    ElectronCiphertextPrefix, ElectronKeyError, WindowsDpapiUnprotector, WindowsLocalState,
    ciphertext_prefix, decrypt_linux_v11, decrypt_linux_v11_data_key, decrypt_macos_v10,
    decrypt_macos_v10_data_key, decrypt_windows_v10, decrypt_windows_v10_data_key,
    derive_linux_v10_basic_text_key, derive_linux_v11_key, derive_macos_key,
    parse_windows_local_state, recover_windows_master_key, validate_generated_secret_shape,
};
pub use error::StoreError;
pub use key::{
    CurrentKeyRecord, DesktopPlatform, KeySource, KeyringSafeStorage, SafeStorageAdapter,
    canonical_data_key, commit_current_key_record, encode_key_for_environment,
    explicit_key_from_env_value, parse_current_key_record, protected_key_digest,
    read_current_key_record, resolve_data_key, resolve_desktop_data_key,
};
pub use maintenance::{CompactionReport, MaintenanceState, StorageStats};
pub use migration::{
    CARRIED_ENTRIES, LEGACY_APP_NAME, MIGRATION_MARKER, MigrationError, MigrationOutcome,
    MigrationSkipReason, migrate_legacy_user_data,
};
pub use proposals::proposal_content_digest;
pub use store::{MailStore, StoreSession, StoredMailSummary};
pub use sync::SyncUpsertOutcome;
