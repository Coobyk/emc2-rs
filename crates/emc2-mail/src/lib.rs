#![forbid(unsafe_code)]
//! Provider access, local mail actions, safe sending, unsubscribe handling and
//! the loopback-only MCP server for Emc².

pub mod actions;
pub mod agent;
pub mod ai_sort;
pub mod error;
pub mod mcp;
pub mod mime;
pub mod provider;
pub mod remote_image;
pub mod unsubscribe;

pub use actions::MailService;
pub use error::{MailError, MailResult};
pub use mcp::{McpServerHandle, start_mcp_server, start_mcp_server_shared};
pub use mime::parse_raw_message;
pub use provider::{
    GmailTransport, ImapSmtpTransport, LiveTransport, MailTransport, MockCall, MockTransport,
    ProviderPresets, SendResult,
};
pub use remote_image::{REMOTE_IMAGE_BYTES, RemoteImage, fetch_remote_image};
