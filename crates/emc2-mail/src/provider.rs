use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::net::ToSocketAddrs;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use emc2_core::{DraftAttachment, DraftContent, Mail, Provider, StoredAccount};
use lettre::address::{Address, Envelope};
use lettre::message::{Attachment, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use native_tls::TlsConnector;
use serde::Deserialize;

use crate::error::{MailError, MailResult};
use crate::mime::{decode_gmail_source, parse_raw_message};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Shared contract used by live providers and completely synthetic tests.
pub trait MailTransport: Send + Sync {
    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>>;
    /// Validate that the supplied account can authenticate before it is saved.
    /// Transports with a cheaper capability probe should override this; the
    /// fallback performs the smallest inbox sync.
    fn validate_account<'a>(&'a self, account: &'a StoredAccount) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            self.sync_inbox(account, 1).await?;
            Ok(())
        })
    }
    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>>;
    fn set_unread_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> BoxFuture<'a, MailResult<()>>;
    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>>;
    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> BoxFuture<'a, MailResult<SendResult>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderPreset {
    pub imap_host: &'static str,
    pub imap_port: u16,
    pub smtp_host: &'static str,
    pub smtp_port: u16,
}

pub struct ProviderPresets;

impl ProviderPresets {
    pub fn for_provider(provider: Provider) -> Option<ProviderPreset> {
        match provider {
            Provider::Gmail | Provider::GmailImap => Some(ProviderPreset {
                imap_host: "imap.gmail.com",
                imap_port: 993,
                smtp_host: "smtp.gmail.com",
                smtp_port: 465,
            }),
            Provider::Icloud => Some(ProviderPreset {
                imap_host: "imap.mail.me.com",
                imap_port: 993,
                smtp_host: "smtp.mail.me.com",
                smtp_port: 587,
            }),
            Provider::Fastmail => Some(ProviderPreset {
                imap_host: "imap.fastmail.com",
                imap_port: 993,
                smtp_host: "smtp.fastmail.com",
                smtp_port: 465,
            }),
            Provider::Yahoo => Some(ProviderPreset {
                imap_host: "imap.mail.yahoo.com",
                imap_port: 993,
                smtp_host: "smtp.mail.yahoo.com",
                smtp_port: 465,
            }),
            Provider::Imap => None,
        }
    }

    pub fn account_settings(account: &StoredAccount) -> MailResult<(String, u16, String, u16)> {
        if let Some(preset) = Self::for_provider(account.account.provider) {
            return Ok((
                account
                    .credentials
                    .imap_host
                    .clone()
                    .unwrap_or_else(|| preset.imap_host.into()),
                account.credentials.imap_port.unwrap_or(preset.imap_port),
                account
                    .credentials
                    .smtp_host
                    .clone()
                    .unwrap_or_else(|| preset.smtp_host.into()),
                account.credentials.smtp_port.unwrap_or(preset.smtp_port),
            ));
        }
        let imap_host = account
            .credentials
            .imap_host
            .clone()
            .ok_or_else(|| MailError::InvalidInput("missing IMAP host".into()))?;
        let imap_port = account
            .credentials
            .imap_port
            .ok_or_else(|| MailError::InvalidInput("missing IMAP port".into()))?;
        let smtp_host = account
            .credentials
            .smtp_host
            .clone()
            .ok_or_else(|| MailError::InvalidInput("missing SMTP host".into()))?;
        let smtp_port = account
            .credentials
            .smtp_port
            .ok_or_else(|| MailError::InvalidInput("missing SMTP port".into()))?;
        Ok((imap_host, imap_port, smtp_host, smtp_port))
    }
}

#[derive(Debug, Clone, Default)]
pub struct SendResult {
    pub message_id: Option<String>,
    pub sent_copy_warning: Option<String>,
}

fn remote_parts(mail: &Mail) -> MailResult<(u32, u32)> {
    let Some((validity, uid)) = mail.remote_id.split_once(':') else {
        return Err(MailError::InvalidInput(
            "remote id is not an IMAP UID".into(),
        ));
    };
    let validity = validity
        .parse::<u32>()
        .map_err(|_| MailError::InvalidInput("invalid IMAP UIDVALIDITY".into()))?;
    let uid = uid
        .parse::<u32>()
        .map_err(|_| MailError::InvalidInput("invalid IMAP UID".into()))?;
    Ok((validity, uid))
}

fn connect_imap_tls(
    host: &str,
    port: u16,
    tls: &TlsConnector,
) -> MailResult<imap::Client<native_tls::TlsStream<std::net::TcpStream>>> {
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(MailError::transport)?;
    let mut last_error = None;
    for address in addresses {
        let stream = match std::net::TcpStream::connect_timeout(&address, Duration::from_secs(15)) {
            Ok(stream) => stream,
            Err(error) => {
                last_error = Some(error);
                continue;
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .map_err(MailError::transport)?;
        stream
            .set_write_timeout(Some(Duration::from_secs(60)))
            .map_err(MailError::transport)?;
        let tls_stream = tls.connect(host, stream).map_err(MailError::transport)?;
        let mut client = imap::Client::new(tls_stream);
        client.read_greeting().map_err(MailError::transport)?;
        return Ok(client);
    }
    Err(MailError::transport(last_error.map_or_else(
        || "no IMAP server address resolved".to_string(),
        |error| error.to_string(),
    )))
}

fn imap_session(
    account: &StoredAccount,
) -> MailResult<imap::Session<native_tls::TlsStream<std::net::TcpStream>>> {
    let (host, port, _, _) = ProviderPresets::account_settings(account)?;
    let username = account
        .credentials
        .username
        .clone()
        .unwrap_or_else(|| account.account.email.clone());
    let password = account
        .credentials
        .password
        .clone()
        .ok_or_else(|| MailError::InvalidInput("missing IMAP password".into()))?;
    let tls = TlsConnector::builder()
        .build()
        .map_err(MailError::transport)?;
    let client = connect_imap_tls(host.as_str(), port, &tls)?;
    client
        .login(username, password)
        .map_err(|error| MailError::transport(error.0))
}

fn folder_attribute(name: &imap::types::Name) -> String {
    name.attributes()
        .iter()
        .map(|attribute| format!("{attribute:?}").to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

fn mailbox_names(
    session: &mut imap::Session<native_tls::TlsStream<std::net::TcpStream>>,
) -> MailResult<Vec<String>> {
    let names = session
        .list(Some(""), Some("*"))
        .map_err(MailError::transport)?;
    let mut exact: BTreeMap<String, String> = BTreeMap::new();
    let mut special: HashMap<String, String> = HashMap::new();
    let mut all = Vec::new();
    for name in names.iter() {
        let normalized = name.name().trim().to_ascii_lowercase();
        all.push(name.name().to_string());
        exact
            .entry(normalized)
            .or_insert_with(|| name.name().to_string());
        for attribute in name.attributes() {
            special.insert(
                format!("{attribute:?}").to_ascii_lowercase(),
                name.name().to_string(),
            );
        }
    }
    for key in [
        "sent",
        "junk",
        "spam",
        "trash",
        "bin",
        "archive",
        "allmail",
        "all mail",
        "[gmail]/sent mail",
        "[gmail]/trash",
        "[gmail]/spam",
        "[gmail]/all mail",
    ] {
        if let Some(value) = exact.get(key) {
            special.insert(format!("exact:{key}"), value.clone());
        }
    }
    let _ = folder_attribute;
    Ok(all)
}

fn special_mailbox(names: &[String], candidates: &[&str], contains: &[&str]) -> Option<String> {
    let lower: Vec<String> = names.iter().map(|name| name.to_ascii_lowercase()).collect();
    for candidate in candidates {
        if let Some(index) = lower.iter().position(|name| name == candidate) {
            return Some(names[index].clone());
        }
    }
    for needle in contains {
        if let Some(index) = lower.iter().position(|name| name.contains(needle)) {
            return Some(names[index].clone());
        }
    }
    None
}

fn mailbox_for_operation(mail: &Mail, fallback: &str) -> String {
    mail.mailbox
        .as_ref()
        .map(|mailbox| mailbox.path.clone())
        .unwrap_or_else(|| fallback.into())
}

fn validate_uid(mailbox: &imap::types::Mailbox, mail: &Mail) -> MailResult<u32> {
    let (expected, uid) = remote_parts(mail)?;
    if mailbox.uid_validity != Some(expected) {
        return Err(MailError::Conflict(
            "mailbox UIDVALIDITY changed; sync before mutating this message".into(),
        ));
    }
    Ok(uid)
}

fn select_mailbox(
    session: &mut imap::Session<native_tls::TlsStream<std::net::TcpStream>>,
    mailbox: &str,
) -> MailResult<imap::types::Mailbox> {
    session.select(mailbox).map_err(MailError::transport)
}

fn envelope_address(value: &str, field: &str) -> MailResult<Address> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 320 {
        return Err(MailError::InvalidInput(format!("invalid {field} address")));
    }
    trimmed
        .parse()
        .map_err(|_| MailError::InvalidInput(format!("invalid {field} address")))
}

fn compose_body(draft: &DraftContent) -> MailResult<MultiPart> {
    let body = match draft.html.as_deref().filter(|html| !html.trim().is_empty()) {
        Some(html) => MultiPart::alternative_plain_html(draft.body.clone(), html.to_string()),
        None => MultiPart::alternative().singlepart(SinglePart::plain(draft.body.clone())),
    };
    let attachments = draft.attachments.as_deref().unwrap_or(&[]);
    if attachments.is_empty() {
        return Ok(body);
    }
    let mut mixed = MultiPart::mixed().multipart(body);
    for attachment in attachments {
        match attachment {
            DraftAttachment::Inline {
                filename,
                content,
                content_type,
            } => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(content)
                    .map_err(|_| {
                        MailError::InvalidInput("attachment is not valid base64".into())
                    })?;
                mixed = mixed.singlepart(Attachment::new(filename.clone()).body(
                    bytes,
                    content_type.parse().map_err(|_| {
                        MailError::InvalidInput("invalid attachment content type".into())
                    })?,
                ));
            }
            DraftAttachment::Stored { .. } => {
                return Err(MailError::InvalidInput(
                    "stored attachments are unavailable in emc2-mail".into(),
                ));
            }
        }
    }
    Ok(mixed)
}

fn build_mime_message(
    account: &StoredAccount,
    draft: &DraftContent,
    include_bcc_header: bool,
) -> MailResult<Message> {
    if draft.to.is_empty() {
        return Err(MailError::InvalidInput("draft has no recipient".into()));
    }
    let mut builder = Message::builder()
        .from(
            format!(
                "{} <{}>",
                account
                    .account
                    .name
                    .as_deref()
                    .unwrap_or(&account.account.email),
                account.account.email
            )
            .parse()
            .map_err(|_| MailError::InvalidInput("invalid account address".into()))?,
        )
        .subject(draft.subject.clone())
        .message_id(None);
    for item in &draft.to {
        builder = builder.to(item
            .parse()
            .map_err(|_| MailError::InvalidInput("invalid To address".into()))?);
    }
    for item in draft.cc.iter().flatten() {
        builder = builder.cc(item
            .parse()
            .map_err(|_| MailError::InvalidInput("invalid Cc address".into()))?);
    }
    if include_bcc_header {
        for item in draft.bcc.iter().flatten() {
            builder = builder.bcc(
                item.parse()
                    .map_err(|_| MailError::InvalidInput("invalid Bcc address".into()))?,
            );
        }
    }
    if include_bcc_header {
        builder = builder.keep_bcc();
    }
    if let Some(value) = &draft.in_reply_to {
        builder = builder.in_reply_to(value.clone());
    }
    if let Some(values) = draft
        .references
        .as_ref()
        .filter(|values| !values.is_empty())
    {
        builder = builder.references(values.join(" "));
    }
    builder
        .multipart(compose_body(draft)?)
        .map_err(MailError::transport)
}

pub(crate) struct PreparedMessage {
    pub message: Message,
    pub smtp_raw: Vec<u8>,
    pub gmail_raw: Vec<u8>,
    pub envelope: Envelope,
}

/// Build distinct SMTP and Gmail wire forms. SMTP and local Sent copies never
/// contain a Bcc header; Bcc exists only in the SMTP envelope. Gmail's API has
/// no separate envelope, so its provider-specific raw form retains Bcc exactly
/// as the original Gmail path did and Gmail strips it for recipients.
fn build_message(account: &StoredAccount, draft: &DraftContent) -> MailResult<PreparedMessage> {
    let message = build_mime_message(account, draft, false)?;
    let gmail_message = build_mime_message(account, draft, true)?;
    let mut recipients = Vec::new();
    for item in &draft.to {
        recipients.push(envelope_address(item, "To")?);
    }
    for item in draft.cc.iter().flatten() {
        recipients.push(envelope_address(item, "Cc")?);
    }
    for item in draft.bcc.iter().flatten() {
        recipients.push(envelope_address(item, "Bcc")?);
    }
    let from = envelope_address(&account.account.email, "account")?;
    let envelope = Envelope::new(Some(from), recipients)
        .map_err(|_| MailError::InvalidInput("draft has no envelope recipient".into()))?;
    Ok(PreparedMessage {
        smtp_raw: message.formatted(),
        gmail_raw: gmail_message.formatted(),
        message,
        envelope,
    })
}

fn append_sent_copy(account: &StoredAccount, raw: &[u8]) -> MailResult<()> {
    let mut session = imap_session(account)?;
    let names = mailbox_names(&mut session)?;
    let folder = special_mailbox(
        &names,
        &["[gmail]/sent mail", "sent", "sent items"],
        &["sent"],
    )
    .ok_or_else(|| MailError::Unavailable("Sent folder not found".into()))?;
    session.append(folder, raw).map_err(MailError::transport)?;
    let _ = session.logout();
    Ok(())
}

fn smtp_error(error: lettre::transport::smtp::Error) -> MailError {
    if error.is_permanent() {
        MailError::rejected(error)
    } else {
        MailError::transport(error)
    }
}

fn smtp_transport(account: &StoredAccount) -> MailResult<AsyncSmtpTransport<Tokio1Executor>> {
    let (_, _, host, port) = ProviderPresets::account_settings(account)?;
    let username = account
        .credentials
        .username
        .clone()
        .unwrap_or_else(|| account.account.email.clone());
    let password = account
        .credentials
        .password
        .clone()
        .ok_or_else(|| MailError::InvalidInput("missing SMTP password".into()))?;
    let builder = if port == 465 {
        AsyncSmtpTransport::<Tokio1Executor>::relay(&host).map_err(MailError::transport)?
    } else {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host).map_err(MailError::transport)?
    };
    Ok(builder
        .port(port)
        .credentials(Credentials::new(username, password))
        .timeout(Some(Duration::from_secs(20)))
        .build())
}

type TlsSession = imap::Session<native_tls::TlsStream<std::net::TcpStream>>;
fn imap_move(session: &mut TlsSession, uid: u32, target: &str) -> MailResult<()> {
    // COPY + \Deleted + EXPUNGE is never a safe fallback: EXPUNGE can remove
    // unrelated messages in the selected mailbox.
    if !session
        .capabilities()
        .map(|caps| caps.has_str("MOVE"))
        .unwrap_or(false)
    {
        return Err(MailError::Unavailable(
            "This server does not support safe atomic MOVE. Change this email in your provider."
                .into(),
        ));
    }
    session
        .uid_mv(uid.to_string(), target)
        .map_err(MailError::transport)
}

pub struct ImapSmtpTransport;
impl ImapSmtpTransport {
    pub fn new() -> Self {
        Self
    }
}
impl Default for ImapSmtpTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl MailTransport for ImapSmtpTransport {
    fn validate_account<'a>(&'a self, account: &'a StoredAccount) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let imap_account = account.clone();
            tokio::task::spawn_blocking(move || {
                let mut session = imap_session(&imap_account)?;
                select_mailbox(&mut session, "INBOX")?;
                let _ = session.logout();
                Ok::<(), MailError>(())
            })
            .await
            .map_err(|_| MailError::Join)??;

            if !smtp_transport(account)?
                .test_connection()
                .await
                .map_err(smtp_error)?
            {
                return Err(MailError::Unavailable(
                    "SMTP server did not accept the connection".into(),
                ));
            }
            Ok(())
        })
    }

    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            let account = account.clone();
            tokio::task::spawn_blocking(move || {
                let mut session = imap_session(&account)?;
                let mailbox = select_mailbox(&mut session, "INBOX")?;
                let validity = mailbox
                    .uid_validity
                    .ok_or_else(|| MailError::Unavailable("IMAP UIDVALIDITY unavailable".into()))?;
                if mailbox.exists == 0 {
                    let _ = session.logout();
                    return Ok(Vec::new());
                }
                let metadata = session
                    .uid_fetch("1:*", "(UID FLAGS)")
                    .map_err(MailError::transport)?;
                let mut rows: Vec<_> = metadata.iter().filter_map(|fetch| fetch.uid).collect();
                rows.sort_unstable();
                rows.reverse();
                rows.truncate(limit.max(1));
                if rows.is_empty() {
                    let _ = session.logout();
                    return Ok(Vec::new());
                }
                let uid_set = rows
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let fetched = session
                    .uid_fetch(uid_set.as_str(), "(UID FLAGS RFC822)")
                    .map_err(MailError::transport)?;
                let mut fetched_rows: Vec<_> = fetched
                    .iter()
                    .filter_map(|fetch| fetch.uid.map(|uid| (uid, fetch)))
                    .collect();
                fetched_rows.sort_by_key(|(uid, _)| *uid);
                fetched_rows.reverse();
                let mut output = Vec::new();
                for (uid, fetch) in fetched_rows {
                    let Some(raw) = fetch.body() else { continue };
                    let mut mail = parse_raw_message(
                        raw,
                        &account.account.id,
                        &format!("{validity}:{uid}"),
                        Some("received"),
                    )?;
                    mail.unread = !fetch
                        .flags()
                        .iter()
                        .any(|flag| matches!(flag, imap::types::Flag::Seen));
                    mail.mailbox = Some(emc2_core::MailMailbox {
                        path: "INBOX".into(),
                        uid_validity: validity.to_string(),
                        uid: u64::from(uid),
                    });
                    output.push(mail);
                }
                let _ = session.logout();
                Ok(output)
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }
    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let (account, mail) = (account.clone(), mail.clone());
            tokio::task::spawn_blocking(move || {
                let mut session = imap_session(&account)?;
                let selected =
                    select_mailbox(&mut session, &mailbox_for_operation(&mail, "INBOX"))?;
                let uid = validate_uid(&selected, &mail)?;
                let names = mailbox_names(&mut session)?;
                let target = special_mailbox(
                    &names,
                    &["[gmail]/all mail", "archive", "archives"],
                    &["all mail", "archive"],
                )
                .ok_or_else(|| MailError::Unavailable("Archive folder not found".into()))?;
                imap_move(&mut session, uid, &target)?;
                let _ = session.logout();
                Ok(())
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }
    fn set_unread_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let (account, mail) = (account.clone(), mail.clone());
            tokio::task::spawn_blocking(move || {
                let mut session = imap_session(&account)?;
                let selected =
                    select_mailbox(&mut session, &mailbox_for_operation(&mail, "INBOX"))?;
                let uid = validate_uid(&selected, &mail)?;
                session
                    .uid_store(
                        uid.to_string(),
                        if unread {
                            "-FLAGS.SILENT (\\Seen)"
                        } else {
                            "+FLAGS.SILENT (\\Seen)"
                        },
                    )
                    .map_err(MailError::transport)?;
                let _ = session.logout();
                Ok(())
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }
    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let (account, mail) = (account.clone(), mail.clone());
            tokio::task::spawn_blocking(move || {
                let mut session = imap_session(&account)?;
                let selected =
                    select_mailbox(&mut session, &mailbox_for_operation(&mail, "INBOX"))?;
                let uid = validate_uid(&selected, &mail)?;
                let names = mailbox_names(&mut session)?;
                let target = special_mailbox(
                    &names,
                    &["[gmail]/trash", "trash", "deleted items", "bin"],
                    &["trash", "deleted", "bin"],
                )
                .ok_or_else(|| MailError::Unavailable("Trash folder not found".into()))?;
                imap_move(&mut session, uid, &target)?;
                let _ = session.logout();
                Ok(())
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }
    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> BoxFuture<'a, MailResult<SendResult>> {
        Box::pin(async move {
            let prepared = build_message(account, draft)?;
            let message_id = prepared
                .message
                .headers()
                .get_raw("Message-ID")
                .map(|v| v.to_string());
            smtp_transport(account)?
                .send_raw(&prepared.envelope, &prepared.smtp_raw)
                .await
                .map_err(smtp_error)?;
            let account_copy = account.clone();
            let raw = prepared.smtp_raw.clone();
            let warning =
                match tokio::task::spawn_blocking(move || append_sent_copy(&account_copy, &raw))
                    .await
                {
                    Ok(Ok(())) => None,
                    Ok(Err(error)) => Some(error.to_string()),
                    Err(_) => Some("Sent-copy append task did not finish".into()),
                };
            Ok(SendResult {
                message_id,
                sent_copy_warning: warning,
            })
        })
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
}
#[derive(Deserialize)]
struct GmailList {
    messages: Option<Vec<GmailId>>,
}
#[derive(Deserialize)]
struct GmailId {
    id: String,
}
#[derive(Deserialize)]
struct GmailMessage {
    id: String,
    #[serde(rename = "threadId")]
    thread_id: Option<String>,
    #[serde(rename = "labelIds")]
    label_ids: Option<Vec<String>>,
    raw: Option<String>,
}

pub struct GmailTransport {
    client: reqwest::Client,
}
impl GmailTransport {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::new(),
        }
    }
    fn api_error(status: reqwest::StatusCode, action: &str) -> MailError {
        if status.is_client_error() {
            MailError::rejected(format!("Gmail {action} rejected with HTTP {status}"))
        } else {
            MailError::Transport(format!("Gmail {action} failed with HTTP {status}"))
        }
    }
    async fn access_token(&self, account: &StoredAccount) -> MailResult<String> {
        let refresh = account
            .credentials
            .refresh_token
            .clone()
            .ok_or_else(|| MailError::InvalidInput("missing Gmail refresh token".into()))?;
        let client_id = std::env::var("EMC2_GOOGLE_CLIENT_ID")
            .map_err(|_| MailError::InvalidInput("missing Gmail OAuth client id".into()))?;
        let mut form = vec![
            ("client_id", client_id),
            ("refresh_token", refresh),
            ("grant_type", "refresh_token".into()),
        ];
        if let Some(secret) = std::env::var("EMC2_GOOGLE_CLIENT_SECRET")
            .ok()
            .filter(|value| !value.is_empty())
        {
            form.push(("client_secret", secret));
        }
        let response = self
            .client
            .post("https://oauth2.googleapis.com/token")
            .form(&form)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            return Err(Self::api_error(response.status(), "token exchange"));
        }
        Ok(response
            .json::<TokenResponse>()
            .await
            .map_err(MailError::transport)?
            .access_token)
    }
    async fn get_json<T: for<'de> Deserialize<'de>>(
        &self,
        token: &str,
        url: String,
    ) -> MailResult<T> {
        let response = self
            .client
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            return Err(Self::api_error(response.status(), "read"));
        }
        response.json().await.map_err(MailError::transport)
    }
    async fn modify(
        &self,
        account: &StoredAccount,
        mail: &Mail,
        add: &[&str],
        remove: &[&str],
    ) -> MailResult<()> {
        if mail.account_id != account.account.id {
            return Err(MailError::InvalidInput(
                "mail does not belong to account".into(),
            ));
        }
        let token = self.access_token(account).await?;
        let response = self
            .client
            .post(format!(
                "https://gmail.googleapis.com/gmail/v1/users/me/messages/{}/modify",
                mail.remote_id
            ))
            .bearer_auth(token)
            .json(&serde_json::json!({"addLabelIds":add,"removeLabelIds":remove}))
            .send()
            .await
            .map_err(MailError::transport)?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(Self::api_error(response.status(), "modify"))
        }
    }
}
impl Default for GmailTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl MailTransport for GmailTransport {
    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            let token = self.access_token(account).await?;
            let list: GmailList = self.get_json(&token, format!("https://gmail.googleapis.com/gmail/v1/users/me/messages?labelIds=INBOX&maxResults={}", limit.max(1))).await?;
            let mut output = Vec::new();
            for item in list.messages.unwrap_or_default() {
                let detail: GmailMessage = self
                    .get_json(
                        &token,
                        format!(
                            "https://gmail.googleapis.com/gmail/v1/users/me/messages/{}?format=raw",
                            item.id
                        ),
                    )
                    .await?;
                let Some(raw) = detail.raw else { continue };
                let bytes = decode_gmail_source(&raw)?;
                let mut mail =
                    parse_raw_message(&bytes, &account.account.id, &detail.id, Some("received"))?;
                let labels = detail.label_ids.unwrap_or_default();
                mail.unread = labels.iter().any(|label| label == "UNREAD");
                mail.thread_id = detail.thread_id.or(mail.thread_id);
                mail.label_ids = Some(labels);
                output.push(mail);
            }
            Ok(output)
        })
    }
    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move { self.modify(account, mail, &[], &["INBOX"]).await })
    }
    fn set_unread_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            if unread {
                self.modify(account, mail, &["UNREAD"], &[]).await
            } else {
                self.modify(account, mail, &[], &["UNREAD"]).await
            }
        })
    }
    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move { self.modify(account, mail, &["TRASH"], &["INBOX"]).await })
    }
    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> BoxFuture<'a, MailResult<SendResult>> {
        Box::pin(async move {
            let prepared = build_message(account, draft)?;
            let token = self.access_token(account).await?;
            let response = self.client.post("https://gmail.googleapis.com/gmail/v1/users/me/messages/send").bearer_auth(token).json(&serde_json::json!({"raw":base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(prepared.gmail_raw)})).send().await.map_err(MailError::transport)?;
            if !response.status().is_success() {
                return Err(Self::api_error(response.status(), "send"));
            }
            let body: serde_json::Value = response.json().await.map_err(MailError::transport)?;
            Ok(SendResult {
                message_id: body.get("id").and_then(|v| v.as_str()).map(str::to_owned),
                sent_copy_warning: None,
            })
        })
    }
}

pub enum LiveTransport {
    Gmail(GmailTransport),
    Imap(ImapSmtpTransport),
}
impl LiveTransport {
    pub fn for_account(account: &StoredAccount) -> Self {
        if account.account.provider == Provider::Gmail {
            Self::Gmail(GmailTransport::new())
        } else {
            Self::Imap(ImapSmtpTransport::new())
        }
    }
}
impl MailTransport for LiveTransport {
    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.sync_inbox(account, limit).await,
                Self::Imap(inner) => inner.sync_inbox(account, limit).await,
            }
        })
    }
    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.archive_remote(account, mail).await,
                Self::Imap(inner) => inner.archive_remote(account, mail).await,
            }
        })
    }
    fn set_unread_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.set_unread_remote(account, mail, unread).await,
                Self::Imap(inner) => inner.set_unread_remote(account, mail, unread).await,
            }
        })
    }
    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.trash_remote(account, mail).await,
                Self::Imap(inner) => inner.trash_remote(account, mail).await,
            }
        })
    }
    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> BoxFuture<'a, MailResult<SendResult>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.send_message(account, draft).await,
                Self::Imap(inner) => inner.send_message(account, draft).await,
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockCall {
    Sync { account_id: String, limit: usize },
    Archive { mail_id: String },
    Unread { mail_id: String, unread: bool },
    Trash { mail_id: String },
    Send { account_id: String, subject: String },
}

pub struct MockTransport {
    inner: Mutex<MockState>,
}
struct MockState {
    inbox: Vec<Mail>,
    calls: Vec<MockCall>,
    send_results: Vec<MailResult<SendResult>>,
    sync_error: Option<String>,
    archive_error: Option<String>,
}
impl MockTransport {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(MockState {
                inbox: Vec::new(),
                calls: Vec::new(),
                send_results: Vec::new(),
                sync_error: None,
                archive_error: None,
            }),
        }
    }
    pub fn with_inbox(messages: Vec<Mail>) -> Self {
        let this = Self::new();
        this.inner.lock().expect("mock transport lock").inbox = messages;
        this
    }
    pub fn push_send_result(&self, result: MailResult<SendResult>) {
        self.inner
            .lock()
            .expect("mock transport lock")
            .send_results
            .push(result);
    }
    pub fn set_sync_error(&self, error: Option<String>) {
        self.inner.lock().expect("mock transport lock").sync_error = error;
    }
    pub fn set_archive_error(&self, error: Option<String>) {
        self.inner
            .lock()
            .expect("mock transport lock")
            .archive_error = error;
    }
    pub fn calls(&self) -> Vec<MockCall> {
        self.inner
            .lock()
            .expect("mock transport lock")
            .calls
            .clone()
    }
    fn state(&self) -> std::sync::MutexGuard<'_, MockState> {
        self.inner.lock().expect("mock transport lock")
    }
}
impl Default for MockTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl MailTransport for MockTransport {
    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            let mut state = self.state();
            state.calls.push(MockCall::Sync {
                account_id: account.account.id.clone(),
                limit,
            });
            if let Some(error) = state.sync_error.clone() {
                return Err(MailError::transport(error));
            }
            Ok(state
                .inbox
                .iter()
                .filter(|mail| mail.account_id == account.account.id)
                .take(limit.max(1))
                .cloned()
                .collect())
        })
    }
    fn archive_remote<'a>(
        &'a self,
        _account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let mut state = self.state();
            state.calls.push(MockCall::Archive {
                mail_id: mail.id.clone(),
            });
            if let Some(error) = state.archive_error.clone() {
                Err(MailError::transport(error))
            } else {
                Ok(())
            }
        })
    }
    fn set_unread_remote<'a>(
        &'a self,
        _account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            self.state().calls.push(MockCall::Unread {
                mail_id: mail.id.clone(),
                unread,
            });
            Ok(())
        })
    }
    fn trash_remote<'a>(
        &'a self,
        _account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            self.state().calls.push(MockCall::Trash {
                mail_id: mail.id.clone(),
            });
            Ok(())
        })
    }
    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> BoxFuture<'a, MailResult<SendResult>> {
        Box::pin(async move {
            let mut state = self.state();
            state.calls.push(MockCall::Send {
                account_id: account.account.id.clone(),
                subject: draft.subject.clone(),
            });
            if state.send_results.is_empty() {
                Ok(SendResult::default())
            } else {
                state.send_results.remove(0)
            }
        })
    }
}

pub type SharedTransport = Arc<dyn MailTransport>;

#[cfg(test)]
mod tests {
    use super::*;
    use emc2_core::{Account, AccountCredentials};

    fn account() -> StoredAccount {
        StoredAccount {
            account: Account {
                id: "a".into(),
                email: "owner@example.com".into(),
                name: Some("Owner".into()),
                provider: Provider::Imap,
                error: None,
                sync_failure: None,
                sync_warning: None,
                sync_status: None,
            },
            has_synced: None,
            credentials: AccountCredentials::default(),
        }
    }

    fn draft() -> DraftContent {
        DraftContent {
            html: None,
            invitation: None,
            cc: Some(vec!["cc@example.com".into()]),
            bcc: Some(vec!["hidden@example.com".into()]),
            attachments: None,
            to: vec!["visible@example.com".into()],
            subject: "confidential".into(),
            body: "body".into(),
            in_reply_to: None,
            thread_id: None,
            references: None,
            send_unknown: None,
        }
    }

    #[test]
    fn smtp_wire_form_hides_bcc_but_envelope_includes_it() {
        let prepared = build_message(&account(), &draft()).unwrap();
        let raw = String::from_utf8(prepared.smtp_raw).unwrap();
        assert!(!raw.to_ascii_lowercase().contains("\nbcc:"), "{raw}");
        assert!(raw.to_ascii_lowercase().contains("\ncc: cc@example.com"));
        let recipients: Vec<_> = prepared
            .envelope
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert!(recipients.contains(&"hidden@example.com".into()));
        assert_eq!(
            prepared.envelope.from().map(ToString::to_string).as_deref(),
            Some("owner@example.com")
        );
    }

    #[test]
    fn gmail_wire_form_keeps_bcc_only_for_provider_envelope_semantics() {
        let prepared = build_message(&account(), &draft()).unwrap();
        let gmail = String::from_utf8(prepared.gmail_raw).unwrap();
        assert!(
            gmail
                .to_ascii_lowercase()
                .contains("\nbcc: hidden@example.com")
        );
    }
}
