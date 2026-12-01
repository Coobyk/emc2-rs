use std::path::PathBuf;

/// Errors produced by the encrypted mail store. Messages deliberately omit
/// record contents, credentials and key material.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("encrypted payload is malformed or failed authentication")]
    Crypto,
    #[error("the mail store key is invalid; restore the original 32-byte key")]
    InvalidKey,
    #[error(
        "the existing mail store key is unavailable; restore its original key before opening it"
    )]
    MissingKey,
    #[error("OS credential store error: {0}")]
    Keyring(String),
    #[error("record is corrupt or uses an incompatible shape: {kind}/{id}")]
    CorruptRecord { kind: String, id: String },
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error(
        "{kind} changed before the write could be committed (expected revision {expected}, found {actual})"
    )]
    RevisionConflict {
        kind: String,
        id: String,
        expected: u32,
        actual: u32,
    },
    #[error("{0}")]
    InvalidInput(String),
    #[error("{0}")]
    Backup(String),
    #[error("backup checksum mismatch; nothing was imported")]
    ChecksumMismatch,
    #[error("store lock is poisoned")]
    Poisoned,
}

impl StoreError {
    pub(crate) fn io(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> StoreError {
        let path = path.into();
        move |source| StoreError::Io { path, source }
    }

    pub(crate) fn conflict(message: impl Into<String>) -> StoreError {
        StoreError::Conflict(message.into())
    }

    pub(crate) fn not_found(message: impl Into<String>) -> StoreError {
        StoreError::NotFound(message.into())
    }

    pub(crate) fn invalid(message: impl Into<String>) -> StoreError {
        StoreError::InvalidInput(message.into())
    }

    pub(crate) fn backup(message: impl Into<String>) -> StoreError {
        StoreError::Backup(message.into())
    }
}
