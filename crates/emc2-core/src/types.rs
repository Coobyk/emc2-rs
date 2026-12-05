use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::inbox_tabs::{InboxTab, inbox_tab};
use crate::rules::Rule;
use crate::workspace::Unsubscribe;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    Gmail,
    GmailImap,
    Icloud,
    Fastmail,
    Yahoo,
    Imap,
}

pub fn provider_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Gmail | Provider::GmailImap => "Gmail",
        Provider::Icloud => "iCloud Mail",
        Provider::Fastmail => "Fastmail",
        Provider::Yahoo => "Yahoo Mail",
        Provider::Imap => "Custom IMAP",
    }
}

pub fn app_password_help(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::GmailImap => Some("https://support.google.com/accounts/answer/185833"),
        Provider::Icloud => Some("https://support.apple.com/102654"),
        Provider::Fastmail => {
            Some("https://www.fastmail.help/hc/en-us/articles/360058752854-App-passwords")
        }
        Provider::Yahoo => Some("https://help.yahoo.com/kb/SLN15241.html"),
        Provider::Gmail | Provider::Imap => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncFailureKind {
    Auth,
    Access,
    Transient,
    Message,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncFailurePhase {
    Auth,
    Connect,
    List,
    Read,
    Parse,
    Sync,
    Cleanup,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFailure {
    pub kind: SyncFailureKind,
    pub phase: SyncFailurePhase,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncStatus {
    Queued,
    Running,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub provider: Provider,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_failure: Option<SyncFailure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_warning: Option<SyncFailure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_status: Option<SyncStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AccountCredentials {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imap_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smtp_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imap_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smtp_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAccount {
    #[serde(flatten)]
    pub account: Account,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_synced: Option<bool>,
    pub credentials: AccountCredentials,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Important,
    Other,
}

mod nullable_string_field {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(value: &Option<Option<String>>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match value {
            None => serializer.serialize_none(),
            Some(None) => serializer.serialize_unit(),
            Some(Some(value)) => serializer.serialize_some(value),
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        Option::<String>::deserialize(deserializer).map(Some)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailAttachment {
    pub id: String,
    pub filename: String,
    pub content_type: String,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "nullable_string_field::serialize",
        deserialize_with = "nullable_string_field::deserialize"
    )]
    pub content_id: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_index: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_part: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_is_estimate: Option<bool>,
    /// Decoded bytes kept only while importing or serving one message. They are
    /// never serialized as part of the message metadata; encrypted attachment
    /// records own persistence instead.
    #[serde(skip)]
    pub content: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DraftAttachment {
    Inline {
        filename: String,
        #[serde(rename = "contentType")]
        content_type: String,
        content: String,
    },
    Stored {
        filename: String,
        #[serde(rename = "contentType")]
        content_type: String,
        id: String,
        size: u64,
    },
}

impl DraftAttachment {
    pub fn filename(&self) -> &str {
        match self {
            Self::Inline { filename, .. } | Self::Stored { filename, .. } => filename,
        }
    }

    pub fn content_type(&self) -> &str {
        match self {
            Self::Inline { content_type, .. } | Self::Stored { content_type, .. } => content_type,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleConditionTextField {
    #[serde(rename = "subject")]
    Subject,
    #[serde(rename = "body")]
    Body,
    #[serde(rename = "recipient")]
    Recipient,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleConditionFlagField {
    #[serde(rename = "hasAttachment")]
    HasAttachment,
    #[serde(rename = "directQuestion")]
    DirectQuestion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RuleCondition {
    Contains {
        field: RuleConditionTextField,
        contains: String,
    },
    Flag {
        field: RuleConditionFlagField,
    },
}

impl RuleCondition {
    pub fn field_name(&self) -> &'static str {
        match self {
            Self::Contains { field, .. } => match field {
                RuleConditionTextField::Subject => "subject",
                RuleConditionTextField::Body => "body",
                RuleConditionTextField::Recipient => "recipient",
            },
            Self::Flag { field } => match field {
                RuleConditionFlagField::HasAttachment => "hasAttachment",
                RuleConditionFlagField::DirectQuestion => "directQuestion",
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftContent {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cc: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bcc: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<DraftAttachment>>,
    pub to: Vec<String>,
    pub subject: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub references: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_unknown: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftCalendarContext {
    pub event_id: String,
    pub revision: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_mail_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar_context: Option<DraftCalendarContext>,
    pub id: String,
    pub account_id: String,
    pub revision: u32,
    pub updated_at: i64,
    pub send_unknown: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cc: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bcc: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<DraftAttachment>>,
    pub to: Vec<String>,
    pub subject: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub references: Option<Vec<String>>,
}

impl Draft {
    pub fn content(&self) -> DraftContent {
        DraftContent {
            html: self.html.clone(),
            invitation: self.invitation.clone(),
            cc: self.cc.clone(),
            bcc: self.bcc.clone(),
            attachments: self.attachments.clone(),
            to: self.to.clone(),
            subject: self.subject.clone(),
            body: self.body.clone(),
            in_reply_to: self.in_reply_to.clone(),
            thread_id: self.thread_id.clone(),
            references: self.references.clone(),
            send_unknown: Some(self.send_unknown),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftSummary {
    pub id: String,
    pub account_id: String,
    pub revision: u32,
    pub updated_at: i64,
    pub to: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cc: Option<Vec<String>>,
    pub subject: String,
    pub send_unknown: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment_count: Option<u32>,
}

impl From<&Draft> for DraftSummary {
    fn from(draft: &Draft) -> Self {
        Self {
            id: draft.id.clone(),
            account_id: draft.account_id.clone(),
            revision: draft.revision,
            updated_at: draft.updated_at,
            to: draft.to.clone(),
            cc: draft.cc.clone(),
            subject: draft.subject.clone(),
            send_unknown: draft.send_unknown,
            preview: Some(
                crate::content::preview_text(&draft.body)
                    .chars()
                    .take(160)
                    .collect(),
            ),
            attachment_count: draft.attachments.as_ref().map(|items| items.len() as u32),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutboxState {
    Pending,
    Submitting,
    Sent,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxStatus {
    pub id: String,
    pub account_id: String,
    pub source_draft_id: String,
    pub source_revision: u32,
    pub state: OutboxState,
    pub created_at: i64,
    pub updated_at: i64,
    pub due_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_for: Option<i64>,
    pub review: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendPayload {
    pub account_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cc: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bcc: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<DraftAttachment>>,
    pub to: Vec<String>,
    pub subject: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub references: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_unknown: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxRecord {
    #[serde(flatten)]
    pub status: OutboxStatus,
    pub payload: SendPayload,
    pub draft: Draft,
}

pub fn missed_schedule(entry: &OutboxStatus, now: i64) -> bool {
    entry.state == OutboxState::Pending
        && entry.review
        && entry
            .scheduled_for
            .is_some_and(|scheduled| scheduled <= now)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JevProvider {
    Typesafe,
    Vercel,
    Openrouter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JevProviderMetadata {
    pub name: &'static str,
    pub endpoint: &'static str,
    pub model: &'static str,
    pub console: &'static str,
}

impl JevProvider {
    pub fn id(self) -> &'static str {
        match self {
            Self::Typesafe => "typesafe",
            Self::Vercel => "vercel",
            Self::Openrouter => "openrouter",
        }
    }
}

pub fn jev_provider_metadata(provider: JevProvider) -> JevProviderMetadata {
    match provider {
        JevProvider::Typesafe => JevProviderMetadata {
            name: "TypeSafe",
            endpoint: "https://api.typesafe.ai/v1/systemone",
            model: "jev-latest",
            console: "Key from console.typesafe.ai",
        },
        JevProvider::Vercel => JevProviderMetadata {
            name: "Vercel AI Gateway",
            endpoint: "https://ai-gateway.vercel.sh/typesafe/v1/systemone",
            model: "typesafe-ai/jev",
            console: "Key from the Vercel AI Gateway",
        },
        JevProvider::Openrouter => JevProviderMetadata {
            name: "OpenRouter",
            endpoint: "https://openrouter.ai/api/alpha/decisions",
            model: "typesafe/jev-1.13",
            console: "Key from openrouter.ai/keys",
        },
    }
}

pub fn jev_provider_of(value: Option<&str>) -> JevProvider {
    match value {
        Some("vercel") => JevProvider::Vercel,
        Some("openrouter") => JevProvider::Openrouter,
        _ => JevProvider::Typesafe,
    }
}

const PERSONAL_MAIL_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "yahoo.com",
    "ymail.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "aol.com",
    "proton.me",
    "protonmail.com",
    "gmx.com",
    "gmx.de",
    "mail.com",
    "zoho.com",
    "fastmail.com",
    "hey.com",
    "yandex.com",
    "qq.com",
    "163.com",
    "126.com",
];

pub fn is_personal_mail_domain(domain: &str) -> bool {
    PERSONAL_MAIL_DOMAINS.contains(&domain.trim().to_ascii_lowercase().as_str())
}

pub fn logo_domain(value: &str) -> Option<String> {
    let domain = value
        .rsplit('@')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    static DOMAIN: OnceLock<regex::Regex> = OnceLock::new();
    let valid = DOMAIN.get_or_init(|| {
        regex::Regex::new(
            r"^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)*\.[a-z]{2,}$",
        )
        .unwrap()
    });
    if !valid.is_match(&domain) || is_personal_mail_domain(&domain) {
        return None;
    }
    Some(domain)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailImage {
    pub src: String,
    pub alt: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailHandledBy {
    You,
    Agent,
    Autopilot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailHandled {
    pub at: i64,
    pub by: MailHandledBy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailMailbox {
    pub path: String,
    pub uid_validity: String,
    pub uid: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailDirection {
    Received,
    Sent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum MailInvitation {
    Ok { invitation: serde_json::Value },
    Invalid { reason: String },
    Unsupported { reason: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsubscribe: Option<Unsubscribe>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_unavailable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation: Option<MailInvitation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<MailDirection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<MailAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mailbox: Option<MailMailbox>,
    pub id: String,
    pub account_id: String,
    pub remote_id: String,
    pub sender: String,
    pub address: String,
    pub to: String,
    pub subject: String,
    pub preview: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<MailImage>>,
    /// `None` means an older cache; `Some(None)` means no supported HTML source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<Option<String>>,
    pub date: i64,
    pub unread: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_ids: Option<Vec<String>>,
    pub category: Category,
    pub relevance: u8,
    pub reason: String,
    pub archived: bool,
    pub snoozed_until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handled: Option<MailHandled>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub references: Option<Vec<String>>,
}

impl Mail {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        account_id: impl Into<String>,
        remote_id: impl Into<String>,
        sender: impl Into<String>,
        address: impl Into<String>,
        to: impl Into<String>,
        subject: impl Into<String>,
        preview: impl Into<String>,
        body: impl Into<String>,
        date: i64,
    ) -> Self {
        Self {
            unsubscribe: None,
            body_unavailable: None,
            invitation: None,
            direction: Some(MailDirection::Received),
            in_reply_to: None,
            attachments: None,
            mailbox: None,
            id: id.into(),
            account_id: account_id.into(),
            remote_id: remote_id.into(),
            sender: sender.into(),
            address: address.into(),
            to: to.into(),
            subject: subject.into(),
            preview: preview.into(),
            body: body.into(),
            images: None,
            html: None,
            date,
            unread: false,
            pinned: None,
            label_ids: None,
            category: Category::Important,
            relevance: 2,
            reason: "Potential personal correspondence".into(),
            archived: false,
            snoozed_until: None,
            handled: None,
            message_id: None,
            thread_id: None,
            cc: None,
            reply_to: None,
            references: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailSummary {
    pub id: String,
    pub account_id: String,
    pub remote_id: String,
    pub sender: String,
    pub address: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    pub subject: String,
    pub preview: String,
    pub date: i64,
    pub unread: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_ids: Option<Vec<String>>,
    pub category: Category,
    pub relevance: u8,
    pub reason: String,
    pub archived: bool,
    pub snoozed_until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handled: Option<MailHandled>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub references: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<MailDirection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mailbox: Option<MailMailbox>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<MailAttachment>>,
    pub content_version: String,
    pub inbox_tab: InboxTab,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailBodyResponse {
    pub mail: Mail,
    pub content_version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GmailLabel {
    pub id: String,
    pub account_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub label_type: GmailLabelType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GmailLabelType {
    System,
    User,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSettings {
    pub enabled: bool,
    pub allow_sending: bool,
    pub token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeTemplate {
    pub id: String,
    pub name: String,
    pub subject: String,
    pub body: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposePreferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo_send_seconds: Option<u8>,
    pub templates: Vec<ComposeTemplate>,
    pub signatures: BTreeMap<String, String>,
}

pub fn sha256_hex(value: &[u8]) -> String {
    let digest = Sha256::digest(value);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Version fingerprint used by cached summaries. This uses the same compact JSON
/// representation as JSON.stringify for the wire-shaped record.
pub fn content_version(mail: &Mail) -> String {
    sha256_hex(serde_json::to_string(mail).unwrap_or_default().as_bytes())
}

pub fn mail_summary(mail: &Mail, rules: &[Rule]) -> MailSummary {
    MailSummary {
        id: mail.id.clone(),
        account_id: mail.account_id.clone(),
        remote_id: mail.remote_id.clone(),
        sender: mail.sender.clone(),
        address: mail.address.clone(),
        to: mail.to.clone(),
        cc: mail.cc.clone(),
        reply_to: mail.reply_to.clone(),
        subject: mail.subject.clone(),
        preview: mail.preview.clone(),
        date: mail.date,
        unread: mail.unread,
        pinned: mail.pinned,
        label_ids: mail.label_ids.clone(),
        category: mail.category,
        relevance: mail.relevance,
        reason: mail.reason.clone(),
        archived: mail.archived,
        snoozed_until: mail.snoozed_until,
        handled: mail.handled.clone(),
        message_id: mail.message_id.clone(),
        thread_id: mail.thread_id.clone(),
        references: mail.references.clone(),
        direction: mail.direction,
        in_reply_to: mail.in_reply_to.clone(),
        mailbox: mail.mailbox.clone(),
        attachments: mail.attachments.clone(),
        content_version: content_version(mail),
        inbox_tab: inbox_tab(mail, rules),
    }
}

/// Only explicit HTTPS URLs on public-looking DNS names can leave the reader.
pub fn image_source(value: &str) -> Option<String> {
    if value.len() > 2048
        || value
            .chars()
            .any(|ch| ch == '\\' || ch.is_whitespace() || ch.is_control() || ch == '\u{7f}')
    {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    if url.port().is_some() {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    static PUBLIC_HOST: OnceLock<regex::Regex> = OnceLock::new();
    let public_host = PUBLIC_HOST.get_or_init(|| {
        regex::Regex::new(r"^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,}$").unwrap()
    });
    static PRIVATE_TLD: OnceLock<regex::Regex> = OnceLock::new();
    let private_tld = PRIVATE_TLD.get_or_init(|| {
        regex::Regex::new(r"\.(?:localhost|local|internal|home|lan|onion)$").unwrap()
    });
    if !public_host.is_match(&host) || private_tld.is_match(&host) {
        return None;
    }
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_json_is_wire_compatible() {
        assert_eq!(
            serde_json::to_string(&Provider::GmailImap).unwrap(),
            "\"gmail-imap\""
        );
        let account: Account =
            serde_json::from_str(r#"{"id":"a","email":"a@example.com","provider":"fastmail"}"#)
                .unwrap();
        assert_eq!(account.provider, Provider::Fastmail);
        assert!(
            !serde_json::to_string(&account)
                .unwrap()
                .contains("syncFailure")
        );
    }

    #[test]
    fn logo_domain_matches_consumer_mail_rules() {
        assert_eq!(
            logo_domain("Person <person@corp.example.com>").as_deref(),
            None
        );
        assert_eq!(
            logo_domain("news@mail.example.com").as_deref(),
            Some("mail.example.com")
        );
        assert_eq!(logo_domain("a@gmail.com"), None);
        assert_eq!(logo_domain("bad host"), None);
    }

    #[test]
    fn image_source_admits_only_public_https_dns_names() {
        assert_eq!(
            image_source("https://images.example.com/a.png").as_deref(),
            Some("https://images.example.com/a.png")
        );
        assert_eq!(image_source("http://images.example.com/a.png"), None);
        assert_eq!(image_source("https://user@images.example.com/a.png"), None);
        assert_eq!(image_source("https://example.local/a.png"), None);
        assert_eq!(image_source("https://example.com:444/a.png"), None);
    }

    #[test]
    fn summary_contains_version_and_tab() {
        let mut mail = Mail::new(
            "m",
            "a",
            "r",
            "Sender",
            "sender@example.com",
            "me@example.com",
            "Hi",
            "Hi",
            "Hi",
            1,
        );
        mail.label_ids = Some(vec!["CATEGORY_PROMOTIONS".into()]);
        let summary = mail_summary(&mail, &[]);
        assert_eq!(summary.content_version.len(), 64);
        assert_eq!(summary.inbox_tab, InboxTab::Promotions);
        assert!(
            serde_json::to_string(&summary)
                .unwrap()
                .contains("contentVersion")
        );
    }

    #[test]
    fn missed_schedule_only_overdue_pending_reviews() {
        let entry = OutboxStatus {
            id: "o".into(),
            account_id: "a".into(),
            source_draft_id: "d".into(),
            source_revision: 1,
            state: OutboxState::Pending,
            created_at: 1,
            updated_at: 1,
            due_at: 2,
            scheduled_for: Some(2),
            review: true,
            warning: None,
        };
        assert!(missed_schedule(&entry, 2));
        assert!(!missed_schedule(&entry, 1));
        assert!(!missed_schedule(
            &OutboxStatus {
                review: false,
                ..entry.clone()
            },
            3
        ));
    }
}
