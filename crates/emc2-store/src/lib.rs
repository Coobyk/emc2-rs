#![forbid(unsafe_code)]
//! Wire-compatible AES-256-GCM encrypted SQLite persistence for Emc².

pub mod backup;
pub mod crypto;
pub mod error;
pub mod key;
pub mod store;

pub use backup::{
    BackupAccount, BackupExport, BackupManifest, BackupRecordEnvelope, BackupReport,
    WorkspaceBackupPayload, WorkspaceMailState, backup_sha256,
};
pub use crypto::{DataKey, decrypt_json, encrypt_json, generate_key};
pub use error::StoreError;
pub use key::{
    KeySource, encode_key_for_environment, explicit_key_from_env_value, load_keyring_key,
    load_or_create_keyring_key, resolve_data_key, save_keyring_key,
};
pub use store::{MailStore, StoreSession, StoredMailSummary};
