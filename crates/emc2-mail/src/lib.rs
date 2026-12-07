#![forbid(unsafe_code)]
//! Provider access, local mail actions, safe sending, unsubscribe handling and
//! the loopback-only MCP server for Emc².

pub mod actions;
pub mod agent;
pub mod agent_work;
pub mod ai_sort;
pub mod bimi;
pub mod error;
pub mod google_calendar;
mod imap_special_use;
pub mod logos;
pub mod mcp;
pub mod mime;
pub mod provider;
mod remote_image;
pub mod unsubscribe;

pub use actions::MailService;
pub use error::{MailError, MailResult};
pub use google_calendar::{GoogleCalendarClient, classify_calendar_error};
pub use logos::{
    LogoImage, LogoStatus, LogoSummary, logo_domain_for_address, resolve_logo, sync_logos,
};
pub use mcp::{McpServerHandle, start_mcp_server, start_mcp_server_shared};
pub use mime::parse_raw_message;
pub use provider::{
    GOOGLE_CLIENT_ID_KEY, GOOGLE_CLIENT_SECRET_KEY, GmailOAuthConnector, GmailOAuthOutcome,
    GmailOAuthRequest, GmailTransport, GoogleOAuthConfig, ImapSmtpTransport, LiveTransport,
    LoopbackGmailOAuth, MailTransport, MockCall, MockTransport, ProviderPresets, SendResult,
    SentImport, valid_account_email,
};
pub use remote_image::{REMOTE_IMAGE_BYTES, RemoteImage, fetch_remote_image};
