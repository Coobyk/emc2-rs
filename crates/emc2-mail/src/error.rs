use emc2_store::StoreError;

/// Errors produced by mail parsing, provider access, local actions and MCP tools.
/// Messages deliberately omit credentials and message secrets beyond the data
/// already supplied by the caller.
#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("email source could not be parsed")]
    Parse,
    #[error("decoded email limit exceeded")]
    ParseLimit,
    #[error("{0}")]
    InvalidInput(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("provider rejected the request before accepting it: {0}")]
    Rejected(String),
    #[error("provider operation outcome is uncertain: {0}")]
    Transport(String),
    #[error("provider operation is unavailable: {0}")]
    Unavailable(String),
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("background task failed to finish")]
    Join,
    #[error("operation cancelled")]
    Cancelled,
    #[error("MCP permission required")]
    Permission,
    #[error("MCP is disabled.")]
    McpDisabled,
}

impl MailError {
    pub fn transport(error: impl std::fmt::Display) -> Self {
        Self::Transport(error.to_string())
    }

    pub fn rejected(error: impl std::fmt::Display) -> Self {
        Self::Rejected(error.to_string())
    }

    /// Only an explicit protocol rejection may become a deterministic send
    /// failure. Network errors, timeouts and disconnects remain unknown.
    pub fn rejected_before_acceptance(&self) -> bool {
        matches!(self, Self::Rejected(_))
    }
}

pub type MailResult<T> = Result<T, MailError>;

#[cfg(test)]
mod tests {
    use super::MailError;

    #[test]
    fn only_explicit_rejection_is_a_definite_pre_acceptance_failure() {
        assert!(MailError::rejected("SMTP 550 recipient rejected").rejected_before_acceptance());
        assert!(!MailError::transport("connection dropped").rejected_before_acceptance());
        assert!(
            !MailError::Unavailable("provider unavailable".into()).rejected_before_acceptance()
        );
    }
}
