#![forbid(unsafe_code)]
//! Wire-compatible AES-256-GCM encrypted SQLite persistence for Emc².

pub mod attachments;
pub mod backup;
pub mod crypto;
pub mod error;
pub mod key;
pub mod maintenance;
pub mod proposals;
pub mod store;
pub mod sync;

pub use attachments::{AttachmentHold, StoredUpload};
pub use backup::{
    BackupAccount, BackupExport, BackupManifest, BackupPreview, BackupRecordEnvelope, BackupReport,
    WorkspaceBackupPayload, WorkspaceMailState, backup_sha256,
};
pub use crypto::{DataKey, decrypt_json, encrypt_json, generate_key};
pub use error::StoreError;
pub use key::{
    CurrentKeyRecord, DesktopPlatform, KeySource, KeyringSafeStorage, SafeStorageAdapter,
    canonical_data_key, commit_current_key_record, encode_key_for_environment,
    explicit_key_from_env_value, load_keyring_key, load_or_create_keyring_key,
    parse_current_key_record, protected_key_digest, read_current_key_record, resolve_data_key,
    resolve_desktop_data_key, save_keyring_key,
};
pub use maintenance::{CompactionReport, MaintenanceState, StorageStats};
pub use proposals::proposal_content_digest;
pub use store::{MailStore, StoreSession, StoredMailSummary};
pub use sync::SyncUpsertOutcome;
