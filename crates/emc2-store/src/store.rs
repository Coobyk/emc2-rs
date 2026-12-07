use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::TimeZone;
use emc2_core::{
    Account, AgentGrant, AgentProposal, AvailabilitySettings, BusyPeriod, CalendarEvent,
    CalendarEventSource, CalendarOffer, CalendarOperation, CalendarPerson, CalendarResponse,
    Commitment, CommitmentChange, ComposePreferences, ContactImportFormat, ContactImportPreview,
    Draft, DraftAttachment, DraftCalendarContext, DraftContent, DraftSummary, GmailLabel,
    InboxAutopilotSettings, Invitation, InvitationMethod, InvitationResponse, Mail, MailDirection,
    MailInvitation, MailSearchMatch, MailSearchResult, MailSummary, McpSettings, OfferCheckInput,
    OfferSourceInfo, OutboxRecord, OutboxState, OutboxStatus, PrivacyWords, Project,
    ProjectDecision, RecentRecipient, RecentRecipientKind, Rule, SavedContact, SavedView,
    SavedViewDefinition, SendPayload, SentCoverage, StoredAccount, SyntheticDataset, Workspace,
    available_slots, compile_mail_search, contact_revision, conversation_members, mail_summary,
    offered_time, parse_contact_import, rules_digest, sha256_hex, valid_saved_view_definition,
    valid_saved_view_name, validate_availability_settings, zoned_day_start_ms,
};
use rusqlite::{Connection, Transaction, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::crypto::{DataKey, decrypt_json, encrypt_json};
use crate::error::StoreError;
use crate::key::{DATABASE_FILE, resolve_data_key};

pub const KIND_ACCOUNT: &str = "account";
pub const KIND_MAIL: &str = "mail";
pub(crate) const KIND_ATTACHMENT: &str = "attachment";
pub(crate) const KIND_MAIL_SUMMARY: &str = "mailSummary";
pub(crate) const KIND_LABEL: &str = "label";
pub(crate) const KIND_RULE: &str = "rule";
pub(crate) const KIND_DRAFT: &str = "draft";
pub(crate) const KIND_OUTBOX: &str = "outbox";
pub(crate) const KIND_CONTACT: &str = "contact";
pub(crate) const KIND_RECENT_RECIPIENT: &str = "recentRecipient";
pub(crate) const KIND_SAVED_VIEW: &str = "savedView";
pub const KIND_COMMITMENT: &str = "commitment";
pub const KIND_PROJECT: &str = "project";
pub(crate) const KIND_DECISION: &str = "decision";
pub(crate) const KIND_COVERAGE: &str = "coverage";
pub(crate) const KIND_PROPOSAL: &str = "proposal";
pub const KIND_AGENT: &str = "agent";
pub(crate) const KIND_CALENDAR_EVENT: &str = "calendarEvent";
pub(crate) const KIND_CALENDAR_OPERATION: &str = "calendarOperation";
pub(crate) const KIND_AVAILABILITY: &str = "availability";
pub(crate) const KIND_CALENDAR_OFFER: &str = "calendarOffer";
pub(crate) const KIND_MCP: &str = "mcp";
pub(crate) const KIND_COMPOSE: &str = "compose";
pub(crate) const KIND_INBOX_AUTOPILOT: &str = "inboxAutopilot";
pub(crate) const KIND_PRIVACY_WORDS: &str = "privacyWords";
pub(crate) const KIND_CONFIG: &str = "config";
pub(crate) const KIND_META: &str = "meta";
pub(crate) const KIND_UPLOAD: &str = "upload";
pub(crate) const KIND_ATTACHMENT_HOLD: &str = "attachmentHold";
pub(crate) const KIND_MAINTENANCE: &str = "maintenance";

const MAX_DRAFTS_PER_ACCOUNT: usize = 100;
const MAX_OUTBOX_PER_ACCOUNT: usize = 100;
const MAX_SAVED_CONTACTS_PER_ACCOUNT: usize = 1000;
const MAX_RECENT_RECIPIENTS_PER_ACCOUNT: usize = 200;
const MAX_SAVED_VIEWS: usize = 100;
const MAX_DRAFT_RECIPIENTS: usize = 100;
const MAX_DRAFT_ATTACHMENT_COUNT: usize = 20;
const ATTACHMENT_TOTAL_BYTES: u64 = 25 * 1024 * 1024;
const INLINE_ATTACHMENT_BYTES: usize = 524_288;
const INLINE_ATTACHMENT_TOTAL_BYTES: u64 = 1_048_576;
const INLINE_ATTACHMENT_BASE64_LEN: usize = 699_052;
const COMPOSE_HTML_LIMIT: usize = 256_000;
const DAY_MS: i64 = 86_400_000;

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub(crate) fn lock(
    store: &Arc<Mutex<Connection>>,
) -> Result<MutexGuard<'_, Connection>, StoreError> {
    store.lock().map_err(|_| StoreError::Poisoned)
}

fn put_encrypted(
    conn: &Connection,
    kind: &str,
    id: &str,
    encrypted: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT OR REPLACE INTO records(kind, id, value) VALUES (?, ?, ?)",
        params![kind, id, encrypted],
    )?;
    Ok(())
}

fn known_top_level_fields(kind: &str) -> Option<&'static [&'static str]> {
    match kind {
        KIND_ACCOUNT => Some(&[
            "id",
            "email",
            "name",
            "provider",
            "error",
            "syncFailure",
            "syncWarning",
            "syncStatus",
            "hasSynced",
            "credentials",
        ]),
        KIND_MAIL => Some(&[
            "accountId",
            "remoteId",
            "id",
            "messageId",
            "receivedAt",
            "from",
            "address",
            "to",
            "cc",
            "subject",
            "preview",
            "body",
            "attachments",
            "labels",
            "direction",
            "archived",
            "threadId",
            "category",
            "relevance",
            "reason",
            "pinned",
            "snoozedUntil",
            "handled",
        ]),
        KIND_DRAFT => Some(&[
            "calendarContext",
            "id",
            "accountId",
            "revision",
            "updatedAt",
            "sendUnknown",
            "html",
            "invitation",
            "cc",
            "bcc",
            "attachments",
            "to",
            "subject",
            "body",
            "inReplyTo",
            "threadId",
            "references",
        ]),
        KIND_OUTBOX => Some(&[
            "id",
            "accountId",
            "sourceDraftId",
            "sourceRevision",
            "payload",
            "draft",
            "state",
            "review",
            "createdAt",
            "updatedAt",
            "dueAt",
            "scheduledFor",
            "providerReceipt",
        ]),
        KIND_PROPOSAL => Some(&[
            "id",
            "agentId",
            "accountId",
            "mailId",
            "digest",
            "status",
            "payload",
            "receipt",
            "updatedAt",
            "sourceFingerprint",
            "sourceChange",
            "sourceOrigin",
        ]),
        KIND_RULE => Some(&[
            "createdAt",
            "excludedMailIds",
            "accountId",
            "condition",
            "id",
            "sender",
            "instruction",
            "category",
            "relevance",
            "tab",
            "agentId",
        ]),
        KIND_ATTACHMENT_HOLD => Some(&["id", "accountId", "attachments"]),
        KIND_UPLOAD => Some(&[
            "accountId",
            "filename",
            "contentType",
            "size",
            "reservedBytes",
            "createdAt",
            "complete",
        ]),
        _ => None,
    }
}

fn merge_unknown_top_level_fields(
    conn: &Connection,
    key: &DataKey,
    kind: &str,
    id: &str,
    value: &serde_json::Value,
) -> Result<serde_json::Value, StoreError> {
    let Some(known) = known_top_level_fields(kind) else {
        return Ok(value.clone());
    };
    let Some(mut object) = value.as_object().cloned() else {
        return Ok(value.clone());
    };
    if let Some(encrypted) = raw_record(conn, kind, id)? {
        let previous: serde_json::Value = decrypt_json(key, &encrypted)?;
        if let Some(previous) = previous.as_object() {
            for (field, old_value) in previous {
                if !known.contains(&field.as_str()) && !object.contains_key(field) {
                    object.insert(field.clone(), old_value.clone());
                }
            }
        }
    }
    Ok(serde_json::Value::Object(object))
}

pub(crate) fn put_record_tx<T: Serialize>(
    conn: &Connection,
    key: &DataKey,
    kind: &str,
    id: &str,
    value: &T,
) -> Result<String, StoreError> {
    let plaintext = serde_json::to_value(value)?;
    let plaintext = merge_unknown_top_level_fields(conn, key, kind, id, &plaintext)?;
    let encrypted = encrypt_json(key, &plaintext)?;
    put_encrypted(conn, kind, id, &encrypted)?;
    Ok(encrypted)
}
fn raw_record(conn: &Connection, kind: &str, id: &str) -> Result<Option<String>, StoreError> {
    let mut statement = conn.prepare("SELECT value FROM records WHERE kind = ? AND id = ?")?;
    let mut rows = statement.query(params![kind, id])?;
    Ok(rows
        .next()?
        .map(|row| row.get::<_, String>(0))
        .transpose()?)
}

pub(crate) fn get_record_tx<T: DeserializeOwned>(
    conn: &Connection,
    key: &DataKey,
    kind: &str,
    id: &str,
) -> Result<Option<T>, StoreError> {
    raw_record(conn, kind, id)?
        .map(|value| decrypt_json(key, &value))
        .transpose()
}

pub(crate) fn list_records_tx<T: DeserializeOwned>(
    conn: &Connection,
    key: &DataKey,
    kind: &str,
) -> Result<Vec<T>, StoreError> {
    let mut statement = conn.prepare("SELECT value FROM records WHERE kind = ? ORDER BY id")?;
    let rows = statement.query_map(params![kind], |row| row.get::<_, String>(0))?;
    let mut values = Vec::new();
    for row in rows {
        values.push(decrypt_json(key, &row?)?);
    }
    Ok(values)
}

pub(crate) fn delete_record_tx(
    conn: &Connection,
    kind: &str,
    id: &str,
) -> Result<bool, StoreError> {
    Ok(conn.execute(
        "DELETE FROM records WHERE kind = ? AND id = ?",
        params![kind, id],
    )? > 0)
}

fn revision_conflict(kind: &str, id: &str, expected: u32, actual: u32) -> StoreError {
    StoreError::RevisionConflict {
        kind: kind.into(),
        id: id.into(),
        expected,
        actual,
    }
}

fn expect_revision(
    kind: &str,
    id: &str,
    expected: Option<u32>,
    current_revision: u32,
) -> Result<(), StoreError> {
    let expected = expected.ok_or_else(|| {
        StoreError::conflict(format!(
            "{kind} already exists; read its revision before replacing it"
        ))
    })?;
    if expected != current_revision {
        return Err(revision_conflict(kind, id, expected, current_revision));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredMailSummary {
    pub version: u8,
    pub source_digest: String,
    pub rules_digest: String,
    pub summary: MailSummary,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredAttachment {
    pub account_id: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct MetaSync {
    last_sync: i64,
}

/// A borrowed transactional view of the store. Domain methods use this
/// internally; callers can use `with_transaction` for multi-record writes.
pub struct StoreSession<'a, 'conn> {
    pub(crate) tx: &'a Transaction<'conn>,
    pub(crate) key: &'a DataKey,
}

fn create_draft_tx(
    session: &StoreSession<'_, '_>,
    account_id: &str,
    content: DraftContent,
    calendar_context: Option<DraftCalendarContext>,
) -> Result<Draft, StoreError> {
    let mut validation_content = content.clone();
    if calendar_context.is_some() {
        validation_content.invitation = None;
    }
    validate_draft_content(&validation_content, true)?;
    require_account_tx(session.tx, session.key, account_id)?;
    if let Some(attachments) = content.attachments.as_deref() {
        crate::attachments::validate_attachment_refs_tx(
            session.tx,
            session.key,
            account_id,
            attachments,
        )?;
    }
    let existing: Vec<Draft> = list_records_tx(session.tx, session.key, KIND_DRAFT)?;
    if existing
        .iter()
        .filter(|draft| draft.account_id == account_id)
        .count()
        >= MAX_DRAFTS_PER_ACCOUNT
    {
        return Err(StoreError::conflict(
            "Draft limit reached. Explicitly delete a draft before creating another.",
        ));
    }
    let draft = Draft {
        calendar_context,
        id: Uuid::new_v4().to_string(),
        account_id: account_id.into(),
        revision: 1,
        updated_at: now_ms(),
        send_unknown: content.send_unknown == Some(true),
        html: content.html,
        invitation: content.invitation,
        cc: content.cc,
        bcc: content.bcc,
        attachments: content.attachments,
        to: content.to,
        subject: content.subject,
        body: content.body,
        in_reply_to: content.in_reply_to,
        thread_id: content.thread_id,
        references: content.references,
    };
    session.put_record(KIND_DRAFT, &draft.id, &draft)?;
    Ok(draft)
}

fn invitation_hash(value: &serde_json::Value) -> String {
    sha256_hex(serde_json::to_string(value).unwrap_or_default().as_bytes())
}

fn invitation_ms(value: &str) -> Option<i64> {
    if let Ok(value) = chrono::DateTime::parse_from_rfc3339(value) {
        return Some(value.timestamp_millis());
    }
    chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()?
        .and_hms_opt(0, 0, 0)?
        .and_utc()
        .timestamp_millis()
        .into()
}

fn supported_invitation_tx(
    session: &StoreSession<'_, '_>,
    mail_id: &str,
    expected_fingerprint: &str,
) -> Result<(StoredAccount, Mail, Invitation), StoreError> {
    let mail: Mail = session
        .get_record(KIND_MAIL, mail_id)?
        .ok_or_else(|| StoreError::not_found("Receiving account or source email unavailable."))?;
    let account: StoredAccount = session
        .get_record(KIND_ACCOUNT, &mail.account_id)?
        .ok_or_else(|| StoreError::not_found("Receiving account or source email unavailable."))?;
    if mail.direction == Some(MailDirection::Sent) {
        return Err(StoreError::not_found(
            "Receiving account or source email unavailable.",
        ));
    }
    if emc2_core::invitation_fingerprint(&mail) != expected_fingerprint {
        return Err(StoreError::conflict(
            "Source email changed. Reopen it before responding.",
        ));
    }
    let Some(MailInvitation::Ok { invitation: value }) = &mail.invitation else {
        return Err(StoreError::conflict(
            "This calendar message is unsupported. No response was prepared.",
        ));
    };
    let invitation: Invitation = serde_json::from_value(value.clone()).map_err(|_| {
        StoreError::conflict("This calendar message is unsupported. No response was prepared.")
    })?;
    let own = account.account.email.to_ascii_lowercase();
    let organizer = invitation.organizer.to_ascii_lowercase();
    if invitation.method == InvitationMethod::Reply {
        if organizer != own
            || invitation.attendees.len() != 1
            || !invitation.attendees[0]
                .email
                .eq_ignore_ascii_case(&mail.address)
        {
            return Err(StoreError::conflict(
                "The response identity does not match this account and sender.",
            ));
        }
    } else if organizer != mail.address.to_ascii_lowercase()
        || !invitation
            .attendees
            .iter()
            .any(|person| person.email.to_ascii_lowercase() == own)
    {
        return Err(StoreError::conflict(
            "This account is not an identified attendee or the organizer does not match the sender.",
        ));
    }
    Ok((account, mail, invitation))
}

fn local_invitation_matches(
    session: &StoreSession<'_, '_>,
    account_id: &str,
    invitation: &Invitation,
) -> Result<Vec<CalendarEvent>, StoreError> {
    Ok(session
        .list_records::<CalendarEvent>(KIND_CALENDAR_EVENT)?
        .into_iter()
        .filter(|event| {
            event.work_session.is_none()
                && event.account_id.as_deref() == Some(account_id)
                && event.uid.as_deref() == Some(invitation.uid.as_str())
                && event
                    .organizer
                    .as_deref()
                    .is_some_and(|organizer| organizer.eq_ignore_ascii_case(&invitation.organizer))
        })
        .collect())
}

fn invitation_review_token_tx(
    session: &StoreSession<'_, '_>,
    mail_id: &str,
    fingerprint: &str,
) -> Result<String, StoreError> {
    let (account, _mail, invitation) = supported_invitation_tx(session, mail_id, fingerprint)?;
    let matches = local_invitation_matches(session, &account.account.id, &invitation)?;
    if matches.len() > 1 {
        return Err(StoreError::conflict(
            "More than one event matches. Review the calendar.",
        ));
    }
    Ok(emc2_core::invitation_review_token(
        fingerprint,
        matches.first(),
    ))
}

fn require_invitation_review(
    session: &StoreSession<'_, '_>,
    mail_id: &str,
    fingerprint: &str,
    token: Option<&str>,
) -> Result<(), StoreError> {
    if token != Some(invitation_review_token_tx(session, mail_id, fingerprint)?.as_str()) {
        return Err(StoreError::conflict(
            "Review the unverified sender, current event and proposed changes before confirming.",
        ));
    }
    Ok(())
}

fn rfc3339_ms(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn offer_fingerprint(mail: &Mail, account_email: &str) -> String {
    let value = serde_json::json!([
        mail.id,
        mail.account_id,
        account_email,
        mail.remote_id,
        mail.message_id,
        mail.thread_id,
        mail.in_reply_to,
        mail.references,
        mail.address,
        mail.reply_to,
        mail.to,
        mail.cc,
        mail.subject,
        mail.body,
    ]);
    sha256_hex(value.to_string().as_bytes())
}

fn header_addresses(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut angle_depth = 0usize;
    for ch in value.chars() {
        match ch {
            '"' => quoted = !quoted,
            '<' if !quoted => angle_depth += 1,
            '>' if !quoted => angle_depth = angle_depth.saturating_sub(1),
            ',' if !quoted && angle_depth == 0 => {
                out.push(std::mem::take(&mut current));
            }
            _ => {}
        }
        if !(ch == ',' && !quoted && angle_depth == 0) {
            current.push(ch);
        }
    }
    out.push(current);
    out.into_iter()
        .filter_map(|part| {
            let part = part.trim();
            if part.is_empty() {
                return None;
            }
            if let Some(start) = part.rfind('<')
                && let Some(end) = part[start + 1..].find('>')
            {
                return Some(part[start + 1..start + 1 + end].trim().to_string());
            }
            part.split_whitespace()
                .rfind(|token| token.contains('@'))
                .map(|token| {
                    token
                        .trim_matches(|ch| matches!(ch, '<' | '>' | '(' | ')' | ';'))
                        .to_string()
                })
        })
        .collect()
}

fn valid_offer_address(value: &str) -> bool {
    let Some((local, domain)) = value.rsplit_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && domain.contains('.')
        && value.chars().count() <= 320
        && value.chars().all(|ch| {
            !ch.is_control() && !ch.is_whitespace() && ch != ',' && ch != '<' && ch != '>'
        })
}

fn offer_source_tx(
    session: &StoreSession<'_, '_>,
    mail_id: &str,
    expected: Option<&str>,
) -> Result<(Mail, StoredAccount, String, String), StoreError> {
    let mail: Mail =
        get_record_tx(session.tx, session.key, KIND_MAIL, mail_id)?.ok_or_else(|| {
            StoreError::conflict(
                "Source email or account is unavailable. Reopen the source before continuing.",
            )
        })?;
    let account: StoredAccount =
        get_record_tx(session.tx, session.key, KIND_ACCOUNT, &mail.account_id)?.ok_or_else(
            || {
                StoreError::conflict(
                    "Source email or account is unavailable. Reopen the source before continuing.",
                )
            },
        )?;
    let fingerprint = offer_fingerprint(&mail, &account.account.email);
    if expected.is_some_and(|expected| expected != fingerprint) {
        return Err(StoreError::conflict(
            "Source email changed. Reopen it before continuing.",
        ));
    }
    let header = if mail.direction == Some(MailDirection::Sent) {
        mail.to.as_str()
    } else {
        mail.reply_to.as_deref().unwrap_or(&mail.address)
    };
    let recipients = header_addresses(header);
    let own = list_records_tx::<StoredAccount>(session.tx, session.key, KIND_ACCOUNT)?
        .iter()
        .map(|account| account.account.email.to_ascii_lowercase())
        .collect::<HashSet<_>>();
    if recipients.len() != 1
        || !valid_offer_address(&recipients[0])
        || own.contains(&recipients[0].to_ascii_lowercase())
    {
        return Err(StoreError::conflict(
            "Offer times needs one exact external reply address. No aliases are inferred.",
        ));
    }
    Ok((mail, account, fingerprint, recipients[0].clone()))
}

fn checked_offer_tx(
    session: &StoreSession<'_, '_>,
    offer_id: &str,
    source_mail_id: &str,
    fingerprint: &str,
) -> Result<(CalendarOffer, Mail), StoreError> {
    let offer: CalendarOffer =
        get_record_tx(session.tx, session.key, KIND_CALENDAR_OFFER, offer_id)?
            .ok_or_else(|| StoreError::not_found("Saved offer unavailable."))?;
    let (original_mail, original_account, _, original_recipient) = offer_source_tx(
        session,
        &offer.source_mail_id,
        Some(&offer.source_fingerprint),
    )?;
    let (current_mail, current_account, _, current_recipient) =
        offer_source_tx(session, source_mail_id, Some(fingerprint))?;
    if current_account.account.id != offer.account_id
        || original_account.account.id != offer.account_id
        || !current_recipient.eq_ignore_ascii_case(&offer.recipient)
        || !original_recipient.eq_ignore_ascii_case(&offer.recipient)
    {
        return Err(StoreError::conflict(
            "This offer belongs to a different source, conversation or account.",
        ));
    }
    let all_mail = list_records_tx::<Mail>(session.tx, session.key, KIND_MAIL)?;
    if !conversation_members(&current_mail, &all_mail)
        .iter()
        .any(|mail| mail.id == offer.source_mail_id)
    {
        return Err(StoreError::conflict(
            "This offer belongs to a different source, conversation or account.",
        ));
    }
    let settings: Option<AvailabilitySettings> =
        get_record_tx(session.tx, session.key, KIND_AVAILABILITY, "working")?;
    if settings.as_ref() != Some(&offer.settings) {
        return Err(StoreError::conflict(
            "Availability settings changed. Check and prepare a new offer.",
        ));
    }
    Ok((offer, original_mail))
}

fn local_busy_periods(
    events: &[CalendarEvent],
    time_zone: &str,
) -> Result<Vec<BusyPeriod>, StoreError> {
    if events.len() > 10_000 {
        return Err(StoreError::conflict(
            "Too many local events to check availability safely.",
        ));
    }
    let mut busy = Vec::new();
    for event in events {
        let included = if let Some(work) = &event.work_session {
            work.status == emc2_core::WorkSessionStatus::Planned && work.busy
        } else {
            event.cancelled != Some(true) && event.my_response != Some(CalendarResponse::Declined)
        };
        if !included {
            continue;
        }
        if event.all_day {
            busy.push(BusyPeriod {
                start: rfc3339_ms(
                    zoned_day_start_ms(&event.start, time_zone).map_err(StoreError::conflict)?,
                ),
                end: rfc3339_ms(
                    zoned_day_start_ms(&event.end, time_zone).map_err(StoreError::conflict)?,
                ),
            });
        } else {
            busy.push(BusyPeriod {
                start: event.start.clone(),
                end: event.end.clone(),
            });
        }
    }
    Ok(busy)
}

impl StoreSession<'_, '_> {
    pub fn put_record<T: Serialize>(
        &self,
        kind: &str,
        id: &str,
        value: &T,
    ) -> Result<(), StoreError> {
        put_record_tx(self.tx, self.key, kind, id, value)?;
        Ok(())
    }

    pub fn get_record<T: DeserializeOwned>(
        &self,
        kind: &str,
        id: &str,
    ) -> Result<Option<T>, StoreError> {
        get_record_tx(self.tx, self.key, kind, id)
    }

    pub fn get_json_record(
        &self,
        kind: &str,
        id: &str,
    ) -> Result<Option<serde_json::Value>, StoreError> {
        self.get_record(kind, id)
    }

    pub fn put_json_record(
        &self,
        kind: &str,
        id: &str,
        value: &serde_json::Value,
    ) -> Result<(), StoreError> {
        self.put_record(kind, id, value)
    }

    pub fn delete_record(&self, kind: &str, id: &str) -> Result<bool, StoreError> {
        delete_record_tx(self.tx, kind, id)
    }

    pub fn list_records<T: DeserializeOwned>(&self, kind: &str) -> Result<Vec<T>, StoreError> {
        list_records_tx(self.tx, self.key, kind)
    }

    pub fn list_record_ids(&self, kind: &str) -> Result<Vec<String>, StoreError> {
        let mut statement = self.tx.prepare("SELECT id FROM records WHERE kind = ?")?;
        let rows = statement.query_map(params![kind], |row| row.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }
}

/// Thread-safe handle to the encrypted SQLite store. Cloning shares the same
/// connection and key; clones do not create additional profile access.
#[derive(Clone)]
pub(crate) struct BackupPreviewState {
    pub token: String,
    pub digest: String,
    pub expires_at: i64,
}

pub struct MailStore {
    pub(crate) conn: Arc<Mutex<Connection>>,
    pub(crate) key: DataKey,
    pub(crate) active_uploads: Arc<Mutex<HashSet<String>>>,
    pub(crate) attachment_readers: Arc<Mutex<HashMap<String, usize>>>,
    pub(crate) backup_preview: Arc<Mutex<Option<BackupPreviewState>>>,
}

impl std::fmt::Debug for MailStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("MailStore(<encrypted>)")
    }
}

impl MailStore {
    pub fn open(data_dir: &Path) -> Result<Self, StoreError> {
        let (key, _) = resolve_data_key(data_dir, None)?;
        Self::open_with_key(data_dir, key)
    }

    pub fn open_with_base64_key(data_dir: &Path, key: &str) -> Result<Self, StoreError> {
        Self::open_with_key(data_dir, DataKey::from_base64(key)?)
    }

    pub fn open_with_key(data_dir: &Path, key: DataKey) -> Result<Self, StoreError> {
        std::fs::create_dir_all(data_dir).map_err(StoreError::io(data_dir.to_path_buf()))?;
        let database = data_dir.join(DATABASE_FILE);
        let conn = Connection::open(&database)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; CREATE TABLE IF NOT EXISTS records (kind TEXT, id TEXT, value TEXT NOT NULL, PRIMARY KEY(kind,id)); CREATE TABLE IF NOT EXISTS attachment_chunks (id TEXT, seq INTEGER, value TEXT NOT NULL, PRIMARY KEY(id,seq))",
        )?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            key,
            active_uploads: Arc::new(Mutex::new(HashSet::new())),
            attachment_readers: Arc::new(Mutex::new(HashMap::new())),
            backup_preview: Arc::new(Mutex::new(None)),
        })
    }

    pub fn data_key(&self) -> &DataKey {
        &self.key
    }

    pub fn with_transaction<T>(
        &self,
        work: impl FnOnce(&StoreSession<'_, '_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let mut guard = lock(&self.conn)?;
        let tx = guard.transaction()?;
        let session = StoreSession {
            tx: &tx,
            key: &self.key,
        };
        let result = work(&session)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn put_record<T: Serialize>(
        &self,
        kind: &str,
        id: &str,
        value: &T,
    ) -> Result<(), StoreError> {
        let guard = lock(&self.conn)?;
        put_record_tx(&guard, &self.key, kind, id, value)?;
        Ok(())
    }

    pub fn get_record<T: DeserializeOwned>(
        &self,
        kind: &str,
        id: &str,
    ) -> Result<Option<T>, StoreError> {
        let guard = lock(&self.conn)?;
        get_record_tx(&guard, &self.key, kind, id)
    }

    pub fn get_json_record(
        &self,
        kind: &str,
        id: &str,
    ) -> Result<Option<serde_json::Value>, StoreError> {
        self.get_record(kind, id)
    }

    pub fn put_json_record(
        &self,
        kind: &str,
        id: &str,
        value: &serde_json::Value,
    ) -> Result<(), StoreError> {
        self.put_record(kind, id, value)
    }

    pub fn delete_record(&self, kind: &str, id: &str) -> Result<bool, StoreError> {
        let guard = lock(&self.conn)?;
        delete_record_tx(&guard, kind, id)
    }

    pub fn list_records<T: DeserializeOwned>(&self, kind: &str) -> Result<Vec<T>, StoreError> {
        let guard = lock(&self.conn)?;
        list_records_tx(&guard, &self.key, kind)
    }

    pub fn list_record_ids(&self, kind: &str) -> Result<Vec<String>, StoreError> {
        let guard = lock(&self.conn)?;
        let mut statement = guard.prepare("SELECT id FROM records WHERE kind = ?")?;
        let rows = statement.query_map(params![kind], |row| row.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub fn delete_kind(&self, kind: &str) -> Result<usize, StoreError> {
        let guard = lock(&self.conn)?;
        Ok(guard.execute("DELETE FROM records WHERE kind = ?", params![kind])?)
    }

    // Accounts

    pub fn save_account(&self, account: &StoredAccount) -> Result<(), StoreError> {
        self.put_record(KIND_ACCOUNT, &account.account.id, account)
    }

    pub fn list_accounts(&self) -> Result<Vec<StoredAccount>, StoreError> {
        let mut accounts: Vec<StoredAccount> = self.list_records(KIND_ACCOUNT)?;
        accounts.sort_by(|a, b| a.account.id.cmp(&b.account.id));
        Ok(accounts)
    }

    pub fn get_account(&self, id: &str) -> Result<Option<StoredAccount>, StoreError> {
        self.get_record(KIND_ACCOUNT, id)
    }

    pub fn delete_account(&self, id: &str) -> Result<bool, StoreError> {
        self.with_transaction(|session| {
            let removed = session.delete_record(KIND_ACCOUNT, id)?;
            if removed {
                crate::attachments::remove_account_attachment_data_tx(session.tx, session.key, id)?;
                for mail in session.list_records::<Mail>(KIND_MAIL)? {
                    if mail.account_id == id {
                        delete_attachment_records(session, &mail)?;
                        session.delete_record(KIND_MAIL, &mail.id)?;
                        session.delete_record(KIND_MAIL_SUMMARY, &mail.id)?;
                    }
                }
                for label in session.list_records::<GmailLabel>(KIND_LABEL)? {
                    if label.account_id == id {
                        session
                            .delete_record(KIND_LABEL, &label_key(&label.account_id, &label.id))?;
                    }
                }
            }
            Ok(removed)
        })
    }

    // Mail and summaries

    pub fn save_mail(&self, mail: &Mail) -> Result<(), StoreError> {
        self.with_transaction(|session| put_mail_tx(session.tx, session.key, mail))
    }

    pub fn get_mail(&self, id: &str) -> Result<Option<Mail>, StoreError> {
        self.get_record(KIND_MAIL, id)
    }

    pub fn get_attachment_bytes(
        &self,
        mail_id: &str,
        attachment_id: &str,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        let key = attachment_key(mail_id, attachment_id);
        let Some(record) = self.get_record::<StoredAttachment>(KIND_ATTACHMENT, &key)? else {
            return Ok(None);
        };
        decode_stored_attachment(&key, record).map(Some)
    }

    pub fn get_attachment_bytes_for_account(
        &self,
        mail_id: &str,
        attachment_id: &str,
        account_id: &str,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        let key = attachment_key(mail_id, attachment_id);
        let Some(record) = self.get_record::<StoredAttachment>(KIND_ATTACHMENT, &key)? else {
            return Ok(None);
        };
        if record.account_id != account_id {
            return Ok(None);
        }
        decode_stored_attachment(&key, record).map(Some)
    }

    pub fn delete_mail(&self, id: &str) -> Result<bool, StoreError> {
        self.with_transaction(|session| {
            if let Some(mail) = session.get_record::<Mail>(KIND_MAIL, id)? {
                delete_attachment_records(session, &mail)?;
            }
            let removed = session.delete_record(KIND_MAIL, id)?;
            session.delete_record(KIND_MAIL_SUMMARY, id)?;
            Ok(removed)
        })
    }

    pub fn list_mails(&self) -> Result<Vec<Mail>, StoreError> {
        let mut mails: Vec<Mail> = self.list_records(KIND_MAIL)?;
        mails.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.id.cmp(&b.id)));
        Ok(mails)
    }

    pub fn list_mail_summaries(&self) -> Result<Vec<MailSummary>, StoreError> {
        let stored: Vec<StoredMailSummary> = self.list_records(KIND_MAIL_SUMMARY)?;
        let mut summaries: Vec<MailSummary> = stored.into_iter().map(|row| row.summary).collect();
        summaries.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.id.cmp(&b.id)));
        Ok(summaries)
    }

    /// Search cached mail and drafts. Exact matching is tried first; when it
    /// produces no matches and the query is eligible, a one-typo fuzzy pass is
    /// compiled and `typos` is set only if that pass finds results.
    pub fn search_cached_mail(&self, query: &str) -> Result<MailSearchResult, StoreError> {
        self.with_transaction(|session| {
            let stored_accounts = session.list_records::<StoredAccount>(KIND_ACCOUNT)?;
            let accounts: Vec<Account> = stored_accounts
                .into_iter()
                .map(|stored| stored.account)
                .collect();
            let connected: BTreeMap<String, Account> = accounts
                .iter()
                .cloned()
                .map(|account| (account.id.clone(), account))
                .collect();
            let stored_summaries = session.list_records::<StoredMailSummary>(KIND_MAIL_SUMMARY)?;
            let mut summaries: Vec<MailSummary> =
                stored_summaries.into_iter().map(|row| row.summary).collect();
            summaries.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.id.cmp(&b.id)));
            let drafts = session.list_records::<Draft>(KIND_DRAFT)?;
            let mail_cursor = sha256_hex(
                serde_json::to_string(
                    &summaries
                        .iter()
                        .map(|summary| [&summary.id, &summary.content_version])
                        .collect::<Vec<_>>(),
                )?
                .as_bytes(),
            );
            let draft_token = sha256_hex(
                serde_json::to_string(
                    &drafts
                        .iter()
                        .map(|draft| format!("{}:{}", draft.id, draft.revision))
                        .collect::<Vec<_>>(),
                )?
                .as_bytes(),
            );
            let exact = compile_mail_search(query, &accounts, false);
            let mut result = MailSearchResult {
                mail_cursor,
                draft_token,
                matches: Vec::new(),
                error: exact.error().map(str::to_string),
                typos: None,
            };
            if result.error.is_some() {
                return Ok(result);
            }

            let scan = |compiled: &emc2_core::CompiledMailSearch| -> Result<Vec<MailSearchMatch>, StoreError> {
                let mut matches = Vec::new();
                for summary in &summaries {
                    if !connected.contains_key(&summary.account_id) {
                        continue;
                    }
                    let matched = match compiled.matches_summary(summary) {
                        Some(value) => value,
                        None => session
                            .get_record::<Mail>(KIND_MAIL, &summary.id)?
                            .is_some_and(|mail| compiled.matches(&mail)),
                    };
                    if matched {
                        matches.push(MailSearchMatch::Mail {
                            id: summary.id.clone(),
                            account_id: summary.account_id.clone(),
                            content_version: summary.content_version.clone(),
                        });
                    }
                }
                for draft in &drafts {
                    if let Some(account) = connected.get(&draft.account_id)
                        && compiled.matches_draft(draft, account)
                    {
                        matches.push(MailSearchMatch::Draft(DraftSummary::from(draft)));
                    }
                }
                Ok(matches)
            };

            result.matches = scan(&exact)?;
            if result.matches.is_empty() && exact.typo_eligible() {
                let fuzzy = compile_mail_search(query, &accounts, true);
                result.matches = scan(&fuzzy)?;
                if !result.matches.is_empty() {
                    result.typos = Some(true);
                }
            }
            Ok(result)
        })
    }

    // Rules and labels

    pub fn save_rule(&self, rule: &Rule) -> Result<(), StoreError> {
        self.with_transaction(|session| {
            session.put_record(KIND_RULE, &rule.id, rule)?;
            refresh_summaries_tx(session.tx, session.key)
        })
    }

    pub fn list_rules(&self) -> Result<Vec<Rule>, StoreError> {
        self.list_records(KIND_RULE)
    }

    pub fn delete_rule(&self, id: &str) -> Result<bool, StoreError> {
        self.with_transaction(|session| {
            let removed = session.delete_record(KIND_RULE, id)?;
            refresh_summaries_tx(session.tx, session.key)?;
            Ok(removed)
        })
    }

    pub fn save_label(&self, label: &GmailLabel) -> Result<(), StoreError> {
        self.put_record(KIND_LABEL, &label_key(&label.account_id, &label.id), label)
    }

    pub fn list_labels(&self) -> Result<Vec<GmailLabel>, StoreError> {
        self.list_records(KIND_LABEL)
    }

    pub fn replace_account_labels(
        &self,
        account_id: &str,
        labels: &[GmailLabel],
    ) -> Result<(), StoreError> {
        self.with_transaction(|session| {
            for old in session.list_records::<GmailLabel>(KIND_LABEL)? {
                if old.account_id == account_id
                    && !labels
                        .iter()
                        .any(|label| label.account_id == account_id && label.id == old.id)
                {
                    session.delete_record(KIND_LABEL, &label_key(account_id, &old.id))?;
                }
            }
            for label in labels {
                if label.account_id == account_id {
                    session.put_record(KIND_LABEL, &label_key(account_id, &label.id), label)?;
                }
            }
            Ok(())
        })
    }

    // Drafts

    pub fn create_draft(
        &self,
        account_id: &str,
        content: DraftContent,
    ) -> Result<Draft, StoreError> {
        self.with_transaction(|session| create_draft_tx(session, account_id, content, None))
    }

    pub fn get_draft(&self, account_id: &str, id: &str) -> Result<Option<Draft>, StoreError> {
        let draft: Option<Draft> = self.get_record(KIND_DRAFT, id)?;
        Ok(draft.filter(|draft| draft.account_id == account_id))
    }

    pub fn list_drafts(&self, account_id: &str) -> Result<Vec<DraftSummary>, StoreError> {
        let mut drafts: Vec<Draft> = self.list_records(KIND_DRAFT)?;
        drafts.retain(|draft| draft.account_id == account_id);
        drafts.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(drafts.iter().map(DraftSummary::from).collect())
    }

    /// Save replacement draft content with an optimistic revision check. The
    /// stored revision is incremented only after every invariant passes.
    pub fn save_draft(
        &self,
        account_id: &str,
        id: &str,
        content: DraftContent,
        expected_revision: u32,
    ) -> Result<Draft, StoreError> {
        validate_draft_content(&content, false)?;
        self.with_transaction(|session| {
            require_account_tx(session.tx, session.key, account_id)?;
            if list_records_tx::<OutboxRecord>(session.tx, session.key, KIND_OUTBOX)?
                .iter()
                .any(|entry| entry.status.source_draft_id == id)
            {
                return Err(StoreError::conflict(
                    "Review this draft in the Outbox before editing or deleting it.",
                ));
            }
            let current: Draft = get_record_tx(session.tx, session.key, KIND_DRAFT, id)?
                .filter(|draft: &Draft| draft.account_id == account_id)
                .ok_or_else(|| StoreError::not_found("Draft not found."))?;
            if current.revision != expected_revision {
                return Err(revision_conflict("draft", id, expected_revision, current.revision));
            }
            if current.invitation != content.invitation {
                return Err(StoreError::conflict(
                    "Calendar details cannot be changed in the composer. Prepare from the event again.",
                ));
            }
            if current.invitation.is_some()
                && (current.to != content.to || current.cc != content.cc || current.bcc != content.bcc)
            {
                return Err(StoreError::conflict(
                    "Calendar recipients are bound to this reviewed invitation.",
                ));
            }
            if current.send_unknown && content.send_unknown == Some(false) {
                return Err(StoreError::conflict(
                    "Unknown send status cannot be cleared by editing.",
                ));
            }
            let draft = Draft {
                calendar_context: current.calendar_context.clone(),
                id: id.into(),
                account_id: account_id.into(),
                revision: expected_revision + 1,
                updated_at: now_ms(),
                send_unknown: current.send_unknown || content.send_unknown == Some(true),
                html: content.html,
                invitation: content.invitation,
                cc: content.cc,
                bcc: content.bcc,
                attachments: content.attachments,
                to: content.to,
                subject: content.subject,
                body: content.body,
                in_reply_to: content.in_reply_to,
                thread_id: content.thread_id,
                references: content.references,
            };
            session.put_record(KIND_DRAFT, id, &draft)?;
            Ok(draft)
        })
    }

    pub fn delete_draft(
        &self,
        account_id: &str,
        id: &str,
        expected_revision: u32,
        confirm_unknown: bool,
    ) -> Result<(), StoreError> {
        self.with_transaction(|session| {
            if list_records_tx::<OutboxRecord>(session.tx, session.key, KIND_OUTBOX)?
                .iter()
                .any(|entry| entry.status.source_draft_id == id)
            {
                return Err(StoreError::conflict(
                    "Review this draft in the Outbox before editing or deleting it.",
                ));
            }
            let current: Draft = get_record_tx(session.tx, session.key, KIND_DRAFT, id)?
                .filter(|draft: &Draft| draft.account_id == account_id)
                .ok_or_else(|| StoreError::not_found("Draft not found."))?;
            if current.revision != expected_revision {
                return Err(revision_conflict(
                    "draft",
                    id,
                    expected_revision,
                    current.revision,
                ));
            }
            if current.send_unknown && !confirm_unknown {
                return Err(StoreError::conflict(
                    "Confirm discarding a draft whose send status is unknown.",
                ));
            }
            session.delete_record(KIND_DRAFT, id)?;
            Ok(())
        })
    }

    // Outbox

    pub fn list_outbox(&self) -> Result<Vec<OutboxRecord>, StoreError> {
        let mut records: Vec<OutboxRecord> = self.list_records(KIND_OUTBOX)?;
        records.sort_by(|a, b| {
            a.status
                .created_at
                .cmp(&b.status.created_at)
                .then_with(|| a.status.id.cmp(&b.status.id))
        });
        Ok(records)
    }

    pub fn outbox_statuses(&self) -> Result<Vec<OutboxStatus>, StoreError> {
        Ok(self
            .list_outbox()?
            .into_iter()
            .map(|record| record.status)
            .collect())
    }

    pub fn get_outbox(&self, id: &str) -> Result<Option<OutboxRecord>, StoreError> {
        self.get_record(KIND_OUTBOX, id)
    }

    /// Queue the exact saved draft revision. Unscheduled mail uses the compose
    /// undo-send delay (defaulting to ten seconds); scheduled mail must be in
    /// the future and within one year.
    pub fn enqueue_outbox(
        &self,
        payload: SendPayload,
        source_draft_id: &str,
        source_revision: u32,
        schedule_at: Option<i64>,
    ) -> Result<OutboxStatus, StoreError> {
        self.with_transaction(|session| {
            let existing = list_records_tx::<OutboxRecord>(session.tx, session.key, KIND_OUTBOX)?;
            if let Some(current) = existing.iter().find(|entry| {
                entry.status.source_draft_id == source_draft_id
                    && entry.status.source_revision == source_revision
            }) {
                if current.payload != payload || current.status.scheduled_for != schedule_at {
                    return Err(StoreError::conflict(
                        "This draft revision already has a different send attempt.",
                    ));
                }
                return Ok(current.status.clone());
            }
            if existing
                .iter()
                .filter(|entry| entry.status.account_id == payload.account_id)
                .count()
                >= MAX_OUTBOX_PER_ACCOUNT
            {
                return Err(StoreError::conflict(
                    "Outbox limit reached. Review and dismiss old entries before sending.",
                ));
            }
            require_account_tx(session.tx, session.key, &payload.account_id)?;
            let draft: Draft = get_record_tx(session.tx, session.key, KIND_DRAFT, source_draft_id)?
                .filter(|draft: &Draft| draft.account_id == payload.account_id)
                .ok_or_else(|| StoreError::not_found("Draft not found."))?;
            if draft.revision != source_revision {
                return Err(revision_conflict(
                    "draft",
                    source_draft_id,
                    source_revision,
                    draft.revision,
                ));
            }
            if send_payload_from_draft(&draft) != payload {
                return Err(StoreError::conflict("Send must match the saved draft."));
            }
            if let Some(attachments) = payload.attachments.as_deref() {
                crate::attachments::validate_attachment_refs_tx(
                    session.tx,
                    session.key,
                    &payload.account_id,
                    attachments,
                )?;
            }
            if existing
                .iter()
                .any(|entry| entry.status.source_draft_id == draft.id)
            {
                return Err(StoreError::conflict(
                    "Review this draft's existing outbox entry first.",
                ));
            }
            let now = now_ms();
            if let Some(at) = schedule_at {
                require_future_schedule(at, now)?;
            }
            let delay = get_record_tx::<ComposePreferences>(
                session.tx,
                session.key,
                KIND_COMPOSE,
                "preferences",
            )?
            .and_then(|preferences| preferences.undo_send_seconds)
            .unwrap_or(10);
            let status = OutboxStatus {
                id: Uuid::new_v4().to_string(),
                account_id: payload.account_id.clone(),
                source_draft_id: draft.id.clone(),
                source_revision: draft.revision,
                state: OutboxState::Pending,
                created_at: now,
                updated_at: now,
                due_at: schedule_at.unwrap_or(now + i64::from(delay) * 1000),
                scheduled_for: schedule_at,
                review: false,
                warning: None,
            };
            let record = OutboxRecord {
                status: status.clone(),
                payload,
                draft,
            };
            session.put_record(KIND_OUTBOX, &status.id, &record)?;
            Ok(status)
        })
    }

    /// Restore a cancellable outbox entry to the composer. Pending, failed and
    /// unknown entries are removable; submitting and sent entries are not.
    pub fn cancel_outbox_to_draft(&self, id: &str) -> Result<Draft, StoreError> {
        self.with_transaction(|session| {
            let entry: OutboxRecord = get_record_tx(session.tx, session.key, KIND_OUTBOX, id)?
                .ok_or_else(|| {
                    StoreError::not_found("Outbox entry not found. Refresh before continuing.")
                })?;
            if matches!(
                entry.status.state,
                OutboxState::Submitting | OutboxState::Sent
            ) {
                return Err(StoreError::conflict("This send cannot be undone."));
            }
            let current: Draft = get_record_tx(
                session.tx,
                session.key,
                KIND_DRAFT,
                &entry.status.source_draft_id,
            )?
            .filter(|draft: &Draft| draft.revision == entry.status.source_revision)
            .ok_or_else(|| StoreError::conflict("Source draft changed. Recover it separately."))?;
            let restored = Draft {
                revision: current.revision + 1,
                updated_at: now_ms(),
                send_unknown: entry.status.state == OutboxState::Unknown
                    || entry.draft.send_unknown,
                ..entry.draft.clone()
            };
            session.put_record(KIND_DRAFT, &restored.id, &restored)?;
            session.delete_record(KIND_OUTBOX, id)?;
            Ok(restored)
        })
    }

    pub fn reschedule_outbox(&self, id: &str, at: i64) -> Result<OutboxStatus, StoreError> {
        self.with_transaction(|session| {
            require_future_schedule(at, now_ms())?;
            let mut entry: OutboxRecord = get_record_tx(session.tx, session.key, KIND_OUTBOX, id)?
                .ok_or_else(|| StoreError::not_found("Outbox entry not found. Refresh before continuing."))?;
            if entry.status.state != OutboxState::Pending {
                return Err(StoreError::conflict(
                    "Only pending mail can be rescheduled. Check uncertain outcomes with your provider.",
                ));
            }
            if entry.status.scheduled_for.is_none() {
                return Err(StoreError::conflict("Only scheduled mail can be rescheduled."));
            }
            entry.status.scheduled_for = Some(at);
            entry.status.due_at = at;
            entry.status.review = false;
            entry.status.updated_at = now_ms();
            session.put_record(KIND_OUTBOX, id, &entry)?;
            Ok(entry.status)
        })
    }

    pub fn mark_outbox_submitting(&self, id: &str) -> Result<OutboxStatus, StoreError> {
        self.with_transaction(|session| {
            let mut entry: OutboxRecord = get_record_tx(session.tx, session.key, KIND_OUTBOX, id)?
                .ok_or_else(|| {
                    StoreError::not_found("Outbox entry not found. Refresh before continuing.")
                })?;
            if entry.status.state != OutboxState::Pending {
                return Err(StoreError::conflict(
                    "Only pending mail can be sent. Check your provider for unknown outcomes.",
                ));
            }
            entry.status.state = OutboxState::Submitting;
            entry.status.updated_at = now_ms();
            session.put_record(KIND_OUTBOX, id, &entry)?;
            if let Some(mut draft) = get_record_tx::<Draft>(
                session.tx,
                session.key,
                KIND_DRAFT,
                &entry.status.source_draft_id,
            )?
            .filter(|draft: &Draft| draft.revision == entry.status.source_revision)
            {
                draft.send_unknown = true;
                session.put_record(KIND_DRAFT, &draft.id, &draft)?;
            }
            Ok(entry.status)
        })
    }

    pub fn mark_outbox_sent(
        &self,
        id: &str,
        warning: Option<String>,
    ) -> Result<OutboxStatus, StoreError> {
        self.finish_outbox(id, OutboxState::Sent, warning)
    }

    /// Fail a send before any provider submission. This is used only after
    /// local preflight proves the request itself invalid; transport attempts
    /// still use the in-flight completion path.
    pub fn fail_outbox_before_submission(
        &self,
        id: &str,
        warning: Option<String>,
    ) -> Result<OutboxStatus, StoreError> {
        self.with_transaction(|session| {
            let mut entry: OutboxRecord = get_record_tx(session.tx, session.key, KIND_OUTBOX, id)?
                .ok_or_else(|| {
                    StoreError::not_found("Outbox entry not found. Refresh before continuing.")
                })?;
            if entry.status.state != OutboxState::Pending {
                return Err(StoreError::conflict(
                    "Only pending mail can fail before submission.",
                ));
            }
            entry.status.state = OutboxState::Failed;
            entry.status.review = true;
            entry.status.warning = warning;
            entry.status.updated_at = now_ms();
            session.put_record(KIND_OUTBOX, id, &entry)?;
            Ok(entry.status)
        })
    }

    pub fn mark_outbox_failed(
        &self,
        id: &str,
        warning: Option<String>,
    ) -> Result<OutboxStatus, StoreError> {
        self.finish_outbox(id, OutboxState::Failed, warning)
    }

    pub fn mark_outbox_unknown(
        &self,
        id: &str,
        warning: Option<String>,
    ) -> Result<OutboxStatus, StoreError> {
        self.finish_outbox(id, OutboxState::Unknown, warning)
    }

    fn finish_outbox(
        &self,
        id: &str,
        state: OutboxState,
        warning: Option<String>,
    ) -> Result<OutboxStatus, StoreError> {
        self.with_transaction(|session| {
            let mut entry: OutboxRecord = get_record_tx(session.tx, session.key, KIND_OUTBOX, id)?
                .ok_or_else(|| {
                    StoreError::not_found("Outbox entry not found. Refresh before continuing.")
                })?;
            if entry.status.state != OutboxState::Submitting {
                return Err(StoreError::conflict(
                    "Only an in-flight send can be completed.",
                ));
            }
            entry.status.state = state;
            entry.status.review = true;
            entry.status.warning = warning;
            entry.status.updated_at = now_ms();
            session.put_record(KIND_OUTBOX, id, &entry)?;
            if state == OutboxState::Sent
                && let Some(draft) = get_record_tx::<Draft>(
                    session.tx,
                    session.key,
                    KIND_DRAFT,
                    &entry.status.source_draft_id,
                )?
                .filter(|draft: &Draft| draft.revision == entry.status.source_revision)
            {
                session.delete_record(KIND_DRAFT, &draft.id)?;
            }
            Ok(entry.status)
        })
    }

    /// Restart recovery never silently sends interrupted work. Pending items
    /// are held for review; interrupted submissions become unknown and also
    /// require review.
    pub fn recover_pending_on_restart(&self) -> Result<usize, StoreError> {
        self.with_transaction(|session| {
            let records = list_records_tx::<OutboxRecord>(session.tx, session.key, KIND_OUTBOX)?;
            let mut changed = 0usize;
            for mut entry in records {
                match entry.status.state {
                    OutboxState::Pending if !entry.status.review => {
                        entry.status.review = true;
                        entry.status.updated_at = now_ms();
                    }
                    OutboxState::Submitting => {
                        entry.status.state = OutboxState::Unknown;
                        entry.status.review = true;
                        entry.status.updated_at = now_ms();
                    }
                    _ => continue,
                }
                session.put_record(KIND_OUTBOX, &entry.status.id, &entry)?;
                changed += 1;
            }
            Ok(changed)
        })
    }

    pub fn discard_outbox(&self, id: &str, confirm_unknown: bool) -> Result<(), StoreError> {
        self.with_transaction(|session| {
            let entry: OutboxRecord = get_record_tx(session.tx, session.key, KIND_OUTBOX, id)?
                .ok_or_else(|| {
                    StoreError::not_found("Outbox entry not found. Refresh before continuing.")
                })?;
            if entry.status.state == OutboxState::Submitting {
                return Err(StoreError::conflict("Wait for the current send to finish."));
            }
            if entry.status.state == OutboxState::Unknown && !confirm_unknown {
                return Err(StoreError::conflict(
                    "Confirm discarding mail that may already have been sent.",
                ));
            }
            if entry.status.state != OutboxState::Sent
                && let Some(draft) = get_record_tx::<Draft>(
                    session.tx,
                    session.key,
                    KIND_DRAFT,
                    &entry.status.source_draft_id,
                )?
                .filter(|draft: &Draft| draft.revision == entry.status.source_revision)
            {
                session.delete_record(KIND_DRAFT, &draft.id)?;
            }
            session.delete_record(KIND_OUTBOX, id)?;
            Ok(())
        })
    }

    // Contacts and recent recipients

    pub fn save_contact(&self, contact: &SavedContact) -> Result<SavedContact, StoreError> {
        let name = contact.name.trim();
        if !valid_contact_name(name) || !valid_contact_email(&contact.email) {
            return Err(StoreError::invalid(
                "Enter a valid address and a single-line name.",
            ));
        }
        self.with_transaction(|session| {
            require_account_tx(session.tx, session.key, &contact.account_id)?;
            let contacts = list_records_tx::<SavedContact>(session.tx, session.key, KIND_CONTACT)?;
            if contacts.iter().any(|other| {
                other.id != contact.id
                    && other.account_id == contact.account_id
                    && other.email.eq_ignore_ascii_case(&contact.email)
            }) {
                return Err(StoreError::conflict(
                    "This account already has a contact with that address.",
                ));
            }
            if contacts.iter().filter(|other| other.account_id == contact.account_id).count()
                >= MAX_SAVED_CONTACTS_PER_ACCOUNT
                && !contacts.iter().any(|other| other.id == contact.id)
            {
                return Err(StoreError::conflict(
                    "Contact limit reached for this account. Delete a contact before adding another.",
                ));
            }
            let mut saved = contact.clone();
            saved.name = name.to_string();
            saved.updated_at = now_ms();
            session.put_record(KIND_CONTACT, &saved.id, &saved)?;
            Ok(saved)
        })
    }

    pub fn create_contact(
        &self,
        account_id: &str,
        name: impl Into<String>,
        email: impl Into<String>,
    ) -> Result<SavedContact, StoreError> {
        let contact = SavedContact {
            kind: emc2_core::SavedContactKind::Saved,
            id: Uuid::new_v4().to_string(),
            account_id: account_id.into(),
            name: name.into(),
            email: email.into(),
            updated_at: 0,
        };
        self.save_contact(&contact)
    }

    pub fn list_contacts(&self) -> Result<Vec<SavedContact>, StoreError> {
        let accounts: HashSet<String> = self
            .list_accounts()?
            .into_iter()
            .map(|account| account.account.id)
            .collect();
        let mut contacts: Vec<SavedContact> = self.list_records(KIND_CONTACT)?;
        contacts.retain(|contact| accounts.contains(&contact.account_id));
        fn sort_key(contact: &SavedContact) -> &str {
            if contact.name.is_empty() {
                contact.email.as_str()
            } else {
                contact.name.as_str()
            }
        }
        contacts.sort_by(|a, b| sort_key(a).cmp(sort_key(b)).then_with(|| a.id.cmp(&b.id)));
        Ok(contacts)
    }

    pub fn delete_contact(&self, id: &str) -> Result<bool, StoreError> {
        self.delete_record(KIND_CONTACT, id)
    }

    pub fn delete_recent_recipient(&self, id: &str) -> Result<bool, StoreError> {
        self.delete_record(KIND_RECENT_RECIPIENT, id)
    }

    pub fn record_recent_recipient(
        &self,
        account_id: &str,
        address: &str,
    ) -> Result<Option<RecentRecipient>, StoreError> {
        self.with_transaction(|session| {
            if get_record_tx::<StoredAccount>(session.tx, session.key, KIND_ACCOUNT, account_id)?
                .is_none()
            {
                return Ok(None);
            }
            let address = address.trim();
            if address.is_empty() {
                return Ok(None);
            }
            let accounts = list_records_tx::<StoredAccount>(session.tx, session.key, KIND_ACCOUNT)?;
            if accounts
                .iter()
                .any(|account| account.account.email.eq_ignore_ascii_case(address))
            {
                return Ok(None);
            }
            let mut recipients =
                list_records_tx::<RecentRecipient>(session.tx, session.key, KIND_RECENT_RECIPIENT)?
                    .into_iter()
                    .filter(|recipient| recipient.account_id == account_id)
                    .collect::<Vec<_>>();
            let last_sent_at = recipients
                .iter()
                .map(|recipient| recipient.last_sent_at + 1)
                .max()
                .unwrap_or(0)
                .max(now_ms());
            let entry = if let Some(position) = recipients
                .iter()
                .position(|recipient| recipient.email.eq_ignore_ascii_case(address))
            {
                let mut existing = recipients[position].clone();
                existing.last_sent_at = last_sent_at;
                recipients[position] = existing.clone();
                existing
            } else {
                let entry = RecentRecipient {
                    kind: RecentRecipientKind::Recent,
                    id: Uuid::new_v4().to_string(),
                    account_id: account_id.into(),
                    email: address.into(),
                    last_sent_at,
                };
                recipients.push(entry.clone());
                entry
            };
            session.put_record(KIND_RECENT_RECIPIENT, &entry.id, &entry)?;
            recipients.sort_by(|a, b| {
                b.last_sent_at
                    .cmp(&a.last_sent_at)
                    .then_with(|| a.id.cmp(&b.id))
            });
            for stale in recipients.iter().skip(MAX_RECENT_RECIPIENTS_PER_ACCOUNT) {
                session.delete_record(KIND_RECENT_RECIPIENT, &stale.id)?;
            }
            Ok(Some(entry))
        })
    }

    pub fn list_recent_recipients(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<RecentRecipient>, StoreError> {
        let accounts: HashSet<String> = self
            .list_accounts()?
            .into_iter()
            .map(|account| account.account.id)
            .collect();
        let mut recipients: Vec<RecentRecipient> = self.list_records(KIND_RECENT_RECIPIENT)?;
        recipients.retain(|recipient| {
            accounts.contains(&recipient.account_id)
                && account_id.is_none_or(|account| account == recipient.account_id)
        });
        recipients.sort_by(|a, b| {
            b.last_sent_at
                .cmp(&a.last_sent_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(recipients)
    }

    /// Apply a previously previewed contact import inside one transaction. The
    /// expected SHA-256 revision must fingerprint the exact pre-import contact
    /// set, and missing contacts are never deleted by an import.
    pub fn apply_contact_import(
        &self,
        content: &str,
        format: ContactImportFormat,
        account_id: &str,
        update_names: bool,
        expected_revision: &str,
    ) -> Result<ContactImportPreview, StoreError> {
        self.with_transaction(|session| {
            require_account_tx(session.tx, session.key, account_id)?;
            let parsed = parse_contact_import(content, format)
                .map_err(|_| StoreError::invalid("Could not read this contact file."))?;
            let existing: Vec<SavedContact> =
                list_records_tx::<SavedContact>(session.tx, session.key, KIND_CONTACT)?
                    .into_iter()
                    .filter(|contact| contact.account_id == account_id)
                    .collect();
            let revision = contact_revision(&existing);
            if expected_revision != revision {
                return Err(StoreError::conflict(
                    "Contacts changed since this preview. Preview the file again.",
                ));
            }
            let by_address: BTreeMap<String, SavedContact> = existing
                .iter()
                .map(|contact| (contact.email.to_lowercase(), contact.clone()))
                .collect();
            let mut fresh = Vec::new();
            let mut changes = Vec::new();
            for entry in &parsed.contacts {
                if let Some(saved) = by_address.get(&entry.email.to_lowercase()) {
                    if !entry.name.is_empty() && entry.name != saved.name {
                        changes.push((saved.clone(), entry.name.clone()));
                    }
                } else {
                    fresh.push(entry.clone());
                }
            }
            if existing.len() + fresh.len() > MAX_SAVED_CONTACTS_PER_ACCOUNT {
                return Err(StoreError::conflict(
                    "This import exceeds the 1000-contact limit for this account.",
                ));
            }
            let now = now_ms();
            for entry in &fresh {
                let contact = SavedContact {
                    kind: emc2_core::SavedContactKind::Saved,
                    id: Uuid::new_v4().to_string(),
                    account_id: account_id.into(),
                    name: entry.name.clone(),
                    email: entry.email.clone(),
                    updated_at: now,
                };
                session.put_record(KIND_CONTACT, &contact.id, &contact)?;
            }
            if update_names {
                for (mut contact, name) in changes {
                    contact.name = name;
                    contact.updated_at = now;
                    session.put_record(KIND_CONTACT, &contact.id, &contact)?;
                }
            }
            emc2_core::preview_contact_import(content, format, account_id, &existing, update_names)
                .map_err(StoreError::invalid)
        })
    }

    // Saved views

    pub fn create_view(
        &self,
        name: impl Into<String>,
        definition: SavedViewDefinition,
    ) -> Result<SavedView, StoreError> {
        let name = name.into();
        if !valid_saved_view_name(&name) {
            return Err(StoreError::invalid("Saved view name is invalid."));
        }
        if !valid_saved_view_definition(&definition) {
            return Err(StoreError::invalid("Saved view definition is invalid."));
        }
        if self.list_views()?.len() >= MAX_SAVED_VIEWS {
            return Err(StoreError::conflict(
                "Saved view limit reached. Delete a view before adding another.",
            ));
        }
        let view = SavedView {
            id: Uuid::new_v4().to_string(),
            name: name.trim().to_string(),
            definition,
            revision: 1,
        };
        self.put_record(KIND_SAVED_VIEW, &view.id, &view)?;
        Ok(view)
    }

    pub fn save_view(
        &self,
        view: &SavedView,
        expected_revision: u32,
    ) -> Result<SavedView, StoreError> {
        let mut view = view.clone();
        if view.definition.account_filter.is_empty() {
            view.definition.account_filter = "all".into();
        }
        if view.definition.label_filter.is_empty() {
            view.definition.label_filter = "all".into();
        }
        if !valid_saved_view_name(&view.name) || !valid_saved_view_definition(&view.definition) {
            return Err(StoreError::invalid("Saved view is invalid."));
        }
        view.name = view.name.trim().to_string();
        self.with_transaction(|session| {
            let current: SavedView =
                get_record_tx(session.tx, session.key, KIND_SAVED_VIEW, &view.id)?.ok_or_else(
                    || {
                        StoreError::not_found(
                            "This saved view no longer exists. Reopen Commands to refresh.",
                        )
                    },
                )?;
            if current.revision != expected_revision {
                return Err(revision_conflict(
                    "saved view",
                    &view.id,
                    expected_revision,
                    current.revision,
                ));
            }
            let mut next = view.clone();
            next.revision = current.revision + 1;
            session.put_record(KIND_SAVED_VIEW, &next.id, &next)?;
            Ok(next)
        })
    }

    pub fn list_views(&self) -> Result<Vec<SavedView>, StoreError> {
        self.list_records(KIND_SAVED_VIEW)
    }

    pub fn delete_view(&self, id: &str, expected_revision: u32) -> Result<(), StoreError> {
        self.with_transaction(|session| {
            let current: SavedView = get_record_tx(session.tx, session.key, KIND_SAVED_VIEW, id)?
                .ok_or_else(|| {
                StoreError::not_found(
                    "This saved view no longer exists. Reopen Commands to refresh.",
                )
            })?;
            if current.revision != expected_revision {
                return Err(revision_conflict(
                    "saved view",
                    id,
                    expected_revision,
                    current.revision,
                ));
            }
            session.delete_record(KIND_SAVED_VIEW, id)?;
            Ok(())
        })
    }

    // Workspace records

    pub fn save_commitment(
        &self,
        commitment: &Commitment,
        expected_revision: Option<u32>,
    ) -> Result<Commitment, StoreError> {
        self.with_transaction(|session| {
            let current: Option<Commitment> =
                get_record_tx(session.tx, session.key, KIND_COMMITMENT, &commitment.id)?;
            let mut next = commitment.clone();
            if let Some(current) = current {
                expect_revision("commitment", &next.id, expected_revision, current.revision)?;
                next.revision = current.revision + 1;
                next.updated_at = now_ms();
                next.history = current.history.clone();
                next.history.push(commitment_history(&next));
            } else {
                if expected_revision.is_some() {
                    return Err(StoreError::not_found("Commitment not found."));
                }
                next.revision = 1;
                next.updated_at = now_ms();
                if next.history.is_empty() {
                    next.history.push(commitment_history(&next));
                }
            }
            session.put_record(KIND_COMMITMENT, &next.id, &next)?;
            Ok(next)
        })
    }

    pub fn list_commitments(&self) -> Result<Vec<Commitment>, StoreError> {
        self.list_records(KIND_COMMITMENT)
    }

    pub fn delete_commitment(&self, id: &str) -> Result<bool, StoreError> {
        self.delete_record(KIND_COMMITMENT, id)
    }

    pub fn save_project(
        &self,
        project: &Project,
        expected_revision: Option<u32>,
    ) -> Result<Project, StoreError> {
        self.with_transaction(|session| {
            let current: Option<Project> =
                get_record_tx(session.tx, session.key, KIND_PROJECT, &project.id)?;
            let mut next = project.clone();
            if let Some(current) = current {
                expect_revision("project", &next.id, expected_revision, current.revision)?;
                next.revision = current.revision + 1;
            } else {
                if expected_revision.is_some() {
                    return Err(StoreError::not_found("Project not found."));
                }
                next.revision = 1;
            }
            next.updated_at = now_ms();
            session.put_record(KIND_PROJECT, &next.id, &next)?;
            Ok(next)
        })
    }

    pub fn list_projects(&self) -> Result<Vec<Project>, StoreError> {
        self.list_records(KIND_PROJECT)
    }

    pub fn delete_project(&self, id: &str) -> Result<bool, StoreError> {
        self.delete_record(KIND_PROJECT, id)
    }

    pub fn save_decision(&self, decision: &ProjectDecision) -> Result<(), StoreError> {
        self.put_record(KIND_DECISION, &decision.id, decision)
    }

    pub fn list_decisions(&self) -> Result<Vec<ProjectDecision>, StoreError> {
        self.list_records(KIND_DECISION)
    }

    pub fn delete_decision(&self, id: &str) -> Result<bool, StoreError> {
        self.delete_record(KIND_DECISION, id)
    }

    pub fn save_coverage(&self, coverage: &SentCoverage) -> Result<(), StoreError> {
        self.put_record(KIND_COVERAGE, &coverage.account_id, coverage)
    }

    pub fn list_coverage(&self) -> Result<Vec<SentCoverage>, StoreError> {
        self.list_records(KIND_COVERAGE)
    }

    pub fn save_agent_grant(&self, grant: &AgentGrant) -> Result<(), StoreError> {
        self.put_record(KIND_AGENT, &grant.id, grant)
    }

    pub fn list_agent_grants(&self) -> Result<Vec<AgentGrant>, StoreError> {
        self.list_records(KIND_AGENT)
    }

    pub fn delete_agent_grant(&self, id: &str) -> Result<bool, StoreError> {
        self.delete_record(KIND_AGENT, id)
    }

    pub fn save_agent_proposal(&self, proposal: &AgentProposal) -> Result<(), StoreError> {
        if proposal.digest != crate::proposals::proposal_content_digest(proposal) {
            return Err(StoreError::invalid(
                "Proposal digest does not match its immutable content.",
            ));
        }
        self.put_record(KIND_PROPOSAL, &proposal.id, proposal)
    }

    pub fn list_agent_proposals(&self) -> Result<Vec<AgentProposal>, StoreError> {
        self.list_records(KIND_PROPOSAL)
    }

    pub fn delete_agent_proposal(&self, id: &str) -> Result<bool, StoreError> {
        self.delete_record(KIND_PROPOSAL, id)
    }

    pub fn workspace(&self) -> Result<Workspace, StoreError> {
        Ok(Workspace {
            commitments: self.list_commitments()?,
            projects: self.list_projects()?,
            decisions: self.list_decisions()?,
            coverage: self.list_coverage()?,
            proposals: self.list_agent_proposals()?,
        })
    }

    // Availability settings and offered-times checks

    pub fn availability_settings(&self) -> Result<Option<AvailabilitySettings>, StoreError> {
        self.get_record(KIND_AVAILABILITY, "working")
    }

    pub fn save_availability_settings(
        &self,
        settings: &AvailabilitySettings,
    ) -> Result<(), StoreError> {
        validate_availability_settings(settings).map_err(StoreError::invalid)?;
        self.put_record(KIND_AVAILABILITY, "working", settings)
    }

    pub fn list_calendar_offers(&self) -> Result<Vec<CalendarOffer>, StoreError> {
        self.list_records(KIND_CALENDAR_OFFER)
    }

    pub fn offer_source_info(&self, mail_id: &str) -> Result<OfferSourceInfo, StoreError> {
        self.with_transaction(|session| {
            let (_, _, fingerprint, recipient) = offer_source_tx(session, mail_id, None)?;
            Ok(OfferSourceInfo {
                fingerprint,
                recipient,
            })
        })
    }

    pub fn check_calendar_offer(
        &self,
        input: &OfferCheckInput,
    ) -> Result<CalendarOffer, StoreError> {
        if !input.google.is_empty() {
            return Err(StoreError::conflict(
                "Google free/busy checks are not available in the native offer-times port yet. Use local-only mode.",
            ));
        }
        self.check_calendar_offer_with_google_busy(input, &[])
    }

    pub fn check_calendar_offer_with_google_busy(
        &self,
        input: &OfferCheckInput,
        google_busy: &[BusyPeriod],
    ) -> Result<CalendarOffer, StoreError> {
        if input.id.trim().is_empty()
            || input.id.chars().count() > 100
            || input.source_mail_id.trim().is_empty()
            || input.source_mail_id.chars().count() > 300
            || input.fingerprint.len() != 64
            || !input.fingerprint.chars().all(|ch| ch.is_ascii_hexdigit())
        {
            return Err(StoreError::invalid(
                "Invalid availability request. Check settings, dates and busy-data limits.",
            ));
        }
        let total = input
            .google
            .iter()
            .map(|item| item.calendar_ids.len())
            .sum::<usize>();
        if input.google.len() > 10
            || total > 50
            || input.google.iter().any(|item| {
                item.account_id.trim().is_empty()
                    || item.account_id.chars().count() > 200
                    || item.calendar_ids.is_empty()
                    || item.calendar_ids.len() > 20
                    || item
                        .calendar_ids
                        .iter()
                        .any(|id| id.trim().is_empty() || id.chars().count() > 1024)
                    || item.calendar_ids.iter().collect::<HashSet<_>>().len()
                        != item.calendar_ids.len()
            })
            || input
                .google
                .iter()
                .map(|item| &item.account_id)
                .collect::<HashSet<_>>()
                .len()
                != input.google.len()
        {
            return Err(StoreError::invalid(
                "Invalid availability request. Check settings, dates and busy-data limits.",
            ));
        }
        self.with_transaction(|session| {
            let settings: AvailabilitySettings =
                get_record_tx(session.tx, session.key, KIND_AVAILABILITY, "working")?.ok_or_else(|| {
                    StoreError::conflict("Save your availability settings first.")
                })?;
            validate_availability_settings(&settings).map_err(StoreError::conflict)?;
            let first = chrono::NaiveDate::parse_from_str(&input.first_day, "%Y-%m-%d")
                .map_err(|_| StoreError::invalid("Choose valid calendar dates."))?;
            let last = chrono::NaiveDate::parse_from_str(&input.last_day, "%Y-%m-%d")
                .map_err(|_| StoreError::invalid("Choose valid calendar dates."))?;
            let days = (last - first).num_days() + 1;
            if !(1..=31).contains(&days) {
                return Err(StoreError::invalid("Choose at most 31 local dates."));
            }
            let from_ms = zoned_day_start_ms(&input.first_day, &settings.time_zone)
                .map_err(StoreError::invalid)?;
            let end_day = last
                .checked_add_signed(chrono::Duration::days(1))
                .ok_or_else(|| StoreError::invalid("Choose valid calendar dates."))?;
            let end_day = end_day.format("%Y-%m-%d").to_string();
            let to_ms = zoned_day_start_ms(&end_day, &settings.time_zone)
                .map_err(StoreError::invalid)?;
            let input_json = serde_json::json!({
                "id": input.id,
                "sourceMailId": input.source_mail_id,
                "fingerprint": input.fingerprint,
                "firstDay": input.first_day,
                "lastDay": input.last_day,
                "google": input.google,
            });
            let identity = sha256_hex(
                serde_json::json!([input_json, settings]).to_string().as_bytes(),
            );
            if let Some(saved) = get_record_tx::<CalendarOffer>(
                session.tx,
                session.key,
                KIND_CALENDAR_OFFER,
                &input.id,
            )? {
                if saved.input == identity {
                    return Ok(saved);
                }
                return Err(StoreError::conflict(
                    "This availability request was already used. Review its saved offer or start a new check.",
                ));
            }
            if list_records_tx::<CalendarOffer>(session.tx, session.key, KIND_CALENDAR_OFFER)?.len()
                >= 500
            {
                return Err(StoreError::conflict(
                    "Saved offer limit reached. No new offer was created.",
                ));
            }
            let source = offer_source_tx(session, &input.source_mail_id, Some(&input.fingerprint))?;
            let events = list_records_tx::<CalendarEvent>(session.tx, session.key, KIND_CALENDAR_EVENT)?;
            let mut busy = local_busy_periods(&events, &settings.time_zone)?;
            busy.extend(google_busy.iter().cloned());
            let slots = available_slots(&settings, from_ms, to_ms, &busy)
                .map_err(StoreError::conflict)?
                .into_iter()
                .filter(|slot| {
                    chrono::DateTime::parse_from_rfc3339(&slot.start)
                        .map(|start| start.timestamp_millis() > now_ms())
                        .unwrap_or(false)
                })
                .collect();
            let offer = CalendarOffer {
                id: input.id.clone(),
                account_id: source.1.account.id.clone(),
                source_mail_id: source.0.id.clone(),
                source_fingerprint: source.2,
                recipient: source.3,
                settings,
                from: rfc3339_ms(from_ms),
                to: rfc3339_ms(to_ms),
                google: input.google.clone(),
                slots,
                input: identity.clone(),
                created_at: now_ms(),
                selected: None,
                draft_id: None,
                booking: None,
            };
            if let Some(raced) = get_record_tx::<CalendarOffer>(
                session.tx,
                session.key,
                KIND_CALENDAR_OFFER,
                &input.id,
            )? {
                if raced.input == identity {
                    return Ok(raced);
                }
                return Err(StoreError::conflict("Availability request changed."));
            }
            session.put_record(KIND_CALENDAR_OFFER, &offer.id, &offer)?;
            Ok(offer)
        })
    }

    pub fn prepare_offer_draft(
        &self,
        offer_id: &str,
        source_mail_id: &str,
        fingerprint: &str,
        selected: &[usize],
    ) -> Result<Draft, StoreError> {
        self.with_transaction(|session| {
            let (offer, original) = checked_offer_tx(
                session,
                offer_id,
                source_mail_id,
                fingerprint,
            )?;
            let mut selected = selected.to_vec();
            selected.sort_unstable();
            if selected.is_empty()
                || selected.len() > 10
                || selected.iter().collect::<HashSet<_>>().len() != selected.len()
                || selected.iter().any(|index| *index >= 200)
            {
                return Err(StoreError::invalid(
                    "Choose valid distinct offered times.",
                ));
            }
            if let Some(draft_id) = &offer.draft_id {
                if offer.selected.as_deref() != Some(selected.as_slice()) {
                    return Err(StoreError::conflict(
                        "This offer already has a reviewed draft with different slots. Start a new check.",
                    ));
                }
                let draft: Draft = get_record_tx(session.tx, session.key, KIND_DRAFT, draft_id)?
                    .filter(|draft: &Draft| draft.account_id == offer.account_id)
                    .ok_or_else(|| {
                        StoreError::conflict(
                            "The prepared draft was sent or removed. No replacement was created.",
                        )
                    })?;
                return Ok(draft);
            }
            if selected.iter().any(|index| {
                offer.slots.get(*index).is_none_or(|slot| {
                    chrono::DateTime::parse_from_rfc3339(&slot.start)
                        .map(|start| start.timestamp_millis() <= now_ms())
                        .unwrap_or(true)
                })
            }) {
                return Err(StoreError::conflict(
                    "An offered time is unavailable or past. Check again.",
                ));
            }
            let subject = if original.subject.to_ascii_lowercase().starts_with("re:") {
                original.subject.clone()
            } else {
                format!("Re: {}", original.subject)
            };
            let lines = selected
                .iter()
                .map(|index| offered_time(&offer.slots[*index], &offer.settings.time_zone))
                .collect::<Vec<_>>()
                .join("\n");
            let mut references = original.references.clone().unwrap_or_default();
            if let Some(message_id) = &original.message_id {
                references.push(message_id.clone());
            }
            if references.len() > 100 {
                references = references.split_off(references.len() - 100);
            }
            let content = DraftContent {
                html: None,
                invitation: None,
                cc: Some(vec![]),
                bcc: None,
                attachments: None,
                to: vec![offer.recipient.clone()],
                subject,
                body: format!(
                    "Would one of these times work for you?\nTime zone: {}\n\n{}\n\nPlease reply with your preferred time. These times are not reserved.",
                    offer.settings.time_zone, lines
                ),
                in_reply_to: original.message_id.clone(),
                thread_id: original.thread_id.clone(),
                references: Some(references),
                send_unknown: Some(false),
            };
            let draft = create_draft_tx(session, &offer.account_id, content, None)?;
            let mut saved = offer.clone();
            saved.selected = Some(selected);
            saved.draft_id = Some(draft.id.clone());
            session.put_record(KIND_CALENDAR_OFFER, &saved.id, &saved)?;
            Ok(draft)
        })
    }

    pub fn book_calendar_offer(
        &self,
        offer_id: &str,
        source_mail_id: &str,
        fingerprint: &str,
        slot_index: usize,
    ) -> Result<CalendarEvent, StoreError> {
        self.book_calendar_offer_with_google_busy(
            offer_id,
            source_mail_id,
            fingerprint,
            slot_index,
            &[],
        )
    }

    pub fn book_calendar_offer_with_google_busy(
        &self,
        offer_id: &str,
        source_mail_id: &str,
        fingerprint: &str,
        slot_index: usize,
        google_busy: &[BusyPeriod],
    ) -> Result<CalendarEvent, StoreError> {
        self.with_transaction(|session| {
            let (offer, original) = checked_offer_tx(
                session,
                offer_id,
                source_mail_id,
                fingerprint,
            )?;
            if offer.draft_id.is_none()
                || !offer
                    .selected
                    .as_deref()
                    .is_some_and(|selected| selected.contains(&slot_index))
            {
                return Err(StoreError::conflict(
                    "Choose a slot from the saved reviewed offer.",
                ));
            }
            if let Some(booking) = &offer.booking {
                let booked_slot = booking.get("slot").and_then(serde_json::Value::as_u64);
                let event_id = booking.get("eventId").and_then(serde_json::Value::as_str);
                if booked_slot != Some(slot_index as u64) {
                    return Err(StoreError::conflict(
                        "This offer was already booked for another slot.",
                    ));
                }
                let event: CalendarEvent = event_id
                    .and_then(|id| {
                        get_record_tx(session.tx, session.key, KIND_CALENDAR_EVENT, id).transpose()
                    })
                    .transpose()?
                    .ok_or_else(|| {
                        StoreError::conflict(
                            "The booked event was removed. No replacement was created.",
                        )
                    })?;
                return Ok(event);
            }
            let slot = offer.slots.get(slot_index).ok_or_else(|| {
                StoreError::conflict("Choose a slot from the saved reviewed offer.")
            })?;
            let events = list_records_tx::<CalendarEvent>(session.tx, session.key, KIND_CALENDAR_EVENT)?;
            let mut busy = local_busy_periods(&events, &offer.settings.time_zone)?;
            busy.extend(google_busy.iter().cloned());
            let from_ms = chrono::DateTime::parse_from_rfc3339(&offer.from)
                .map_err(|_| StoreError::conflict("Saved offer unavailable."))?
                .timestamp_millis();
            let to_ms = chrono::DateTime::parse_from_rfc3339(&offer.to)
                .map_err(|_| StoreError::conflict("Saved offer unavailable."))?
                .timestamp_millis();
            let free = available_slots(&offer.settings, from_ms, to_ms, &busy)
                .map_err(StoreError::conflict)?;
            if chrono::DateTime::parse_from_rfc3339(&slot.start)
                .map(|start| start.timestamp_millis() <= now_ms())
                .unwrap_or(true)
                || !free
                    .iter()
                    .any(|value| value.start == slot.start && value.end == slot.end)
            {
                return Err(StoreError::conflict(
                    "This slot is no longer free. Nothing was booked. Check and prepare a new offer.",
                ));
            }
            let mut title = original.subject.trim().to_string();
            loop {
                let lower = title.to_ascii_lowercase();
                let stripped = ["re:", "fw:", "fwd:"].iter().find_map(|prefix| {
                    lower.starts_with(prefix).then(|| {
                        title[prefix.len()..]
                            .trim_start_matches(|ch: char| ch.is_whitespace() || ch == ':')
                            .to_string()
                    })
                });
                if let Some(next) = stripped {
                    title = next;
                } else {
                    break;
                }
            }
            if title.chars().count() > 300 {
                title = title.chars().take(300).collect();
            }
            if title.is_empty() {
                title = "Meeting".into();
            }
            let event = CalendarEvent {
                id: Uuid::new_v4().to_string(),
                source: CalendarEventSource::Local,
                title,
                start: slot.start.clone(),
                end: slot.end.clone(),
                all_day: false,
                account_id: Some(offer.account_id.clone()),
                location: None,
                description: None,
                meet_link: None,
                attendees: vec![CalendarPerson {
                    email: offer.recipient.clone(),
                    name: None,
                    response: None,
                    self_person: None,
                    organizer: None,
                }],
                source_mail_id: Some(offer.source_mail_id.clone()),
                remote_id: None,
                calendar_id: None,
                calendar_name: None,
                color: None,
                html_link: None,
                my_response: None,
                uid: None,
                sequence: None,
                organizer: None,
                cancelled: None,
                revision: 1,
                updated_at: now_ms(),
                work_session: None,
            };
            validate_event_bounds(&event)?;
            check_work_session_conflicts_tx(session.tx, session.key, &event)?;
            session.put_record(KIND_CALENDAR_EVENT, &event.id, &event)?;
            let mut saved = offer.clone();
            saved.booking = Some(serde_json::json!({
                "slot": slot_index,
                "eventId": event.id,
            }));
            session.put_record(KIND_CALENDAR_OFFER, &saved.id, &saved)?;
            Ok(event)
        })
    }

    // Calendar events and local work sessions

    pub fn save_calendar_event(
        &self,
        event: &CalendarEvent,
        expected_revision: Option<u32>,
    ) -> Result<CalendarEvent, StoreError> {
        self.with_transaction(|session| {
            validate_event_bounds(event)?;
            let current: Option<CalendarEvent> =
                get_record_tx(session.tx, session.key, KIND_CALENDAR_EVENT, &event.id)?;
            let mut next = event.clone();
            if let Some(current) = current {
                expect_revision(
                    "calendar event",
                    &next.id,
                    expected_revision,
                    current.revision,
                )?;
                next.revision = current.revision + 1;
            } else {
                if expected_revision.is_some() {
                    return Err(StoreError::not_found("Event not found."));
                }
                next.revision = 1;
            }
            next.updated_at = now_ms();
            check_work_session_conflicts_tx(session.tx, session.key, &next)?;
            session.put_record(KIND_CALENDAR_EVENT, &next.id, &next)?;
            Ok(next)
        })
    }

    pub fn get_calendar_event(&self, id: &str) -> Result<Option<CalendarEvent>, StoreError> {
        self.get_record(KIND_CALENDAR_EVENT, id)
    }

    pub fn list_calendar_events(&self) -> Result<Vec<CalendarEvent>, StoreError> {
        let mut events: Vec<CalendarEvent> = self.list_records(KIND_CALENDAR_EVENT)?;
        events.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.cmp(&b.id)));
        Ok(events)
    }

    pub fn delete_calendar_event(
        &self,
        id: &str,
        expected_revision: u32,
    ) -> Result<(), StoreError> {
        self.with_transaction(|session| {
            let current: CalendarEvent =
                get_record_tx(session.tx, session.key, KIND_CALENDAR_EVENT, id)?
                    .ok_or_else(|| StoreError::not_found("Event not found."))?;
            if current.work_session.is_some() {
                return Err(StoreError::conflict(
                    "Use the work session controls. Sessions cannot be changed through ordinary events.",
                ));
            }
            if current.source != CalendarEventSource::Local {
                return Err(StoreError::conflict(
                    "Delete synced events in their own calendar.",
                ));
            }
            if current.revision != expected_revision {
                return Err(StoreError::conflict(
                    "Event changed. Refresh before deleting.",
                ));
            }
            session.delete_record(KIND_CALENDAR_EVENT, id)?;
            Ok(())
        })
    }

    pub fn transition_work_session(
        &self,
        id: &str,
        expected_revision: u32,
        status: emc2_core::WorkSessionStatus,
    ) -> Result<CalendarEvent, StoreError> {
        self.with_transaction(|session| {
            let current: CalendarEvent =
                get_record_tx(session.tx, session.key, KIND_CALENDAR_EVENT, id)?
                    .ok_or_else(|| StoreError::not_found("Work session not found."))?;
            if current.revision != expected_revision {
                return Err(revision_conflict(
                    "work session",
                    id,
                    expected_revision,
                    current.revision,
                ));
            }
            let Some(session_meta) = current.work_session.clone() else {
                return Err(StoreError::conflict(
                    "Work session metadata is unavailable.",
                ));
            };
            if session_meta.status == emc2_core::WorkSessionStatus::Removed
                || (status == emc2_core::WorkSessionStatus::Finished
                    && session_meta.status != emc2_core::WorkSessionStatus::Planned)
            {
                return Err(StoreError::conflict(
                    "This session is already finished or removed. Read its saved state.",
                ));
            }
            let mut next = current.clone();
            next.work_session = Some(emc2_core::WorkSession {
                status,
                ..session_meta
            });
            next.revision = current.revision + 1;
            next.updated_at = now_ms();
            session.put_record(KIND_CALENDAR_EVENT, id, &next)?;
            Ok(next)
        })
    }

    pub fn prepare_event_invitation(
        &self,
        id: &str,
        expected_revision: u32,
        method: InvitationMethod,
    ) -> Result<Draft, StoreError> {
        self.with_transaction(|session| {
            if method == InvitationMethod::Reply {
                return Err(StoreError::invalid(
                    "Event notifications use the request or cancellation method.",
                ));
            }
            let event: CalendarEvent = get_record_tx::<CalendarEvent>(session.tx, session.key, KIND_CALENDAR_EVENT, id)?
                .filter(|event| event.source == CalendarEventSource::Local)
                .ok_or_else(|| StoreError::not_found("Local event not found."))?;
            if event.work_session.is_some() {
                return Err(StoreError::conflict(
                    "Work sessions stay local and cannot prepare notifications.",
                ));
            }
            if event.revision != expected_revision {
                return Err(StoreError::conflict(
                    "Event changed. Refresh before preparing a draft.",
                ));
            }
            let Some(account_id) = event.account_id.as_deref() else {
                return Err(StoreError::conflict(
                    "Choose a connected account by editing this event before preparing an invitation.",
                ));
            };
            require_account_tx(session.tx, session.key, account_id)?;
            let account: StoredAccount =
                get_record_tx(session.tx, session.key, KIND_ACCOUNT, account_id)?
                    .ok_or_else(|| StoreError::not_found("Account not found."))?;
            if event.organizer.as_deref().is_some_and(|organizer| {
                !organizer.eq_ignore_ascii_case(&account.account.email)
            }) {
                return Err(StoreError::conflict(
                    "Only the organizer can prepare invitations or cancellations.",
                ));
            }
            let key = invitation_hash(&serde_json::json!([
                "draft",
                account.account.id,
                id,
                expected_revision,
                method
            ]));
            if let Some(old) = session.get_record::<CalendarOperation>(KIND_CALENDAR_OPERATION, &key)?
                && let Some(draft_id) = old.draft_id
            {
                return session
                    .get_record::<Draft>(KIND_DRAFT, &draft_id)?
                    .filter(|draft| draft.account_id == account.account.id)
                    .ok_or_else(|| StoreError::not_found("Draft not found."));
            }
            if event.cancelled == Some(true) {
                return Err(StoreError::conflict("This event was cancelled."));
            }
            let attendees: Vec<CalendarPerson> = event
                .attendees
                .iter()
                .filter(|person| !person.email.eq_ignore_ascii_case(&account.account.email))
                .cloned()
                .collect();
            if attendees.is_empty() {
                return Err(StoreError::invalid(
                    "Add an attendee before preparing an invitation.",
                ));
            }
            let sequence = event
                .revision
                .saturating_sub(1)
                .max(event.sequence.map(|value| value.saturating_add(1)).unwrap_or(0));
            let invitation = Invitation {
                uid: event
                    .uid
                    .clone()
                    .unwrap_or_else(|| format!("{}@emc2.invalid", event.id)),
                sequence,
                method,
                organizer: account.account.email.clone(),
                attendees: attendees
                    .iter()
                    .map(|person| emc2_core::InvitationAttendee {
                        email: person.email.clone(),
                        response: InvitationResponse::NeedsAction,
                    })
                    .collect(),
                title: event.title.clone(),
                start: event.start.clone(),
                end: event.end.clone(),
                all_day: event.all_day,
                location: event.location.clone(),
                notes: event.description.clone(),
                meet_link: event.meet_link.clone(),
            };
            let mut body = format!("{}\n{} to {}", event.title, event.start, event.end);
            if let Some(location) = event.location.as_deref().filter(|value| !value.is_empty()) {
                body.push('\n');
                body.push_str(location);
            }
            if let Some(description) = event.description.as_deref().filter(|value| !value.is_empty()) {
                body.push_str("\n\n");
                body.push_str(description);
            }
            let draft = create_draft_tx(
                session,
                &account.account.id,
                DraftContent {
                    html: None,
                    invitation: serde_json::to_value(&invitation).ok(),
                    cc: Some(attendees.iter().skip(1).map(|person| person.email.clone()).collect()),
                    bcc: None,
                    attachments: None,
                    to: vec![attendees[0].email.clone()],
                    subject: format!(
                        "{}{}",
                        if method == InvitationMethod::Cancel { "Cancelled: " } else { "Invitation: " },
                        event.title
                    ),
                    body,
                    in_reply_to: None,
                    thread_id: None,
                    references: None,
                    send_unknown: None,
                },
                Some(DraftCalendarContext {
                    event_id: event.id.clone(),
                    revision: expected_revision,
                    source_mail_id: None,
                    source_fingerprint: None,
                }),
            )?;
            session.put_record(
                KIND_CALENDAR_OPERATION,
                &key,
                &CalendarOperation {
                    id: key.clone(),
                    account_id: account.account.id.clone(),
                    event_id: event.id.clone(),
                    revision: expected_revision,
                    kind: if method == InvitationMethod::Cancel { "CANCEL" } else { "REQUEST" }.into(),
                    draft_id: Some(draft.id.clone()),
                    state: "complete".into(),
                    remote_id: None,
                    input: None,
                    request_id: None,
                    response: None,
                    result: None,
                    source_mail_id: None,
                    source_fingerprint: None,
                },
            )?;
            let mut next = event;
            next.uid = Some(invitation.uid);
            next.organizer = Some(invitation.organizer);
            next.sequence = Some(invitation.sequence);
            session.put_record(KIND_CALENDAR_EVENT, &next.id, &next)?;
            Ok(draft)
        })
    }

    pub fn prepare_invitation_reply(
        &self,
        mail_id: &str,
        fingerprint: &str,
        answer: InvitationResponse,
        review_token: Option<&str>,
    ) -> Result<Draft, StoreError> {
        self.with_transaction(|session| {
            let (account, mail, invitation) =
                supported_invitation_tx(session, mail_id, fingerprint)?;
            if invitation.method != InvitationMethod::Request {
                return Err(StoreError::conflict(
                    "Only an invitation request can receive an RSVP draft.",
                ));
            }
            let matches = local_invitation_matches(session, &account.account.id, &invitation)?;
            if matches.len() > 1 {
                return Err(StoreError::conflict(
                    "More than one event matches this invitation. Review the calendar.",
                ));
            }
            let current = matches.first();
            if current.is_some_and(|event| {
                event.cancelled == Some(true)
                    || event.sequence.unwrap_or(0) > invitation.sequence
            }) {
                return Err(StoreError::conflict(
                    "A newer invitation or cancellation is already saved.",
                ));
            }
            let local_answer = emc2_core::invitation_local_response(answer);
            let key = invitation_hash(&serde_json::json!([
                "reply",
                account.account.id,
                invitation.uid,
                invitation.sequence,
                fingerprint,
                answer
            ]));
            if let Some(old) = session.get_record::<CalendarOperation>(KIND_CALENDAR_OPERATION, &key)?
                && let Some(draft_id) = old.draft_id
            {
                if current.and_then(|event| event.my_response) != Some(local_answer) {
                    return Err(StoreError::conflict(
                        "A later response is already saved. Review the current event and drafts.",
                    ));
                }
                return session
                    .get_record::<Draft>(KIND_DRAFT, &draft_id)?
                    .filter(|draft| draft.account_id == account.account.id)
                    .ok_or_else(|| StoreError::not_found("Draft not found."));
            }
            if current.is_some() {
                require_invitation_review(session, mail_id, fingerprint, review_token)?;
            }
            let (Some(start), Some(end)) = (
                invitation_ms(&invitation.start),
                invitation_ms(&invitation.end),
            ) else {
                return Err(StoreError::conflict(
                    "This calendar message is unsupported. No response was prepared.",
                ));
            };
            if end - start > 14 * DAY_MS {
                return Err(StoreError::conflict(
                    "This invitation exceeds the local 14-day event limit.",
                ));
            }
            let own = invitation
                .attendees
                .iter()
                .find(|person| {
                    person.email.eq_ignore_ascii_case(&account.account.email)
                })
                .ok_or_else(|| {
                    StoreError::conflict(
                        "This account is not an identified attendee or the organizer does not match the sender.",
                    )
                })?;
            let mut reply = invitation.clone();
            reply.method = InvitationMethod::Reply;
            reply.attendees = vec![emc2_core::InvitationAttendee {
                email: own.email.clone(),
                response: answer,
            }];
            let event_id = current.map(|event| event.id.clone()).unwrap_or_else(|| {
                format!(
                    "invite:{}",
                    invitation_hash(&serde_json::json!([
                        account.account.id,
                        invitation.uid,
                        invitation.organizer.to_ascii_lowercase()
                    ]))
                )
            });
            let revision = current.map_or(0, |event| event.revision) + 1;
            let context = DraftCalendarContext {
                event_id: event_id.clone(),
                revision,
                source_mail_id: Some(mail.id.clone()),
                source_fingerprint: Some(fingerprint.to_string()),
            };
            let references = mail.message_id.as_ref().map(|id| vec![id.clone()]);
            let draft = create_draft_tx(
                session,
                &account.account.id,
                DraftContent {
                    html: None,
                    invitation: serde_json::to_value(&reply).ok(),
                    cc: Some(Vec::new()),
                    bcc: None,
                    attachments: None,
                    to: vec![invitation.organizer.clone()],
                    subject: format!(
                        "{}: {}",
                        emc2_core::invitation_response_name(answer),
                        invitation.title
                    ),
                    body: format!(
                        "{}: {}\n{}\n{} to {}",
                        account.account.email,
                        emc2_core::invitation_response_name(answer),
                        invitation.title,
                        invitation.start,
                        invitation.end
                    ),
                    in_reply_to: mail.message_id.clone(),
                    thread_id: mail.thread_id.clone(),
                    references,
                    send_unknown: None,
                },
                Some(context),
            )?;
            let attendees = invitation
                .attendees
                .iter()
                .map(|person| CalendarPerson {
                    email: person.email.clone(),
                    name: None,
                    response: Some(if person.email.eq_ignore_ascii_case(&own.email) {
                        local_answer
                    } else {
                        emc2_core::invitation_local_response(person.response)
                    }),
                    self_person: None,
                    organizer: None,
                })
                .collect();
            let event = CalendarEvent {
                id: event_id.clone(),
                source: CalendarEventSource::Local,
                title: invitation.title.clone(),
                start: invitation.start.clone(),
                end: invitation.end.clone(),
                all_day: invitation.all_day,
                account_id: Some(account.account.id.clone()),
                location: invitation.location.clone(),
                description: invitation.notes.clone(),
                meet_link: invitation.meet_link.clone(),
                attendees,
                source_mail_id: Some(mail.id.clone()),
                remote_id: None,
                calendar_id: None,
                calendar_name: None,
                color: None,
                html_link: None,
                my_response: Some(local_answer),
                uid: Some(invitation.uid.clone()),
                sequence: Some(invitation.sequence),
                organizer: Some(invitation.organizer.clone()),
                cancelled: None,
                revision,
                updated_at: now_ms(),
                work_session: None,
            };
            validate_event_bounds(&event)?;
            session.put_record(KIND_CALENDAR_EVENT, &event.id, &event)?;
            session.put_record(
                KIND_CALENDAR_OPERATION,
                &key,
                &CalendarOperation {
                    id: key.clone(),
                    account_id: account.account.id.clone(),
                    event_id,
                    revision,
                    kind: "REPLY".into(),
                    draft_id: Some(draft.id.clone()),
                    state: "complete".into(),
                    remote_id: None,
                    input: None,
                    request_id: None,
                    response: None,
                    result: None,
                    source_mail_id: None,
                    source_fingerprint: None,
                },
            )?;
            Ok(draft)
        })
    }

    pub fn apply_calendar_message(
        &self,
        mail_id: &str,
        fingerprint: &str,
        review_token: Option<&str>,
    ) -> Result<CalendarEvent, StoreError> {
        self.with_transaction(|session| {
            let (account, _mail, invitation) =
                supported_invitation_tx(session, mail_id, fingerprint)?;
            if invitation.method == InvitationMethod::Request {
                return Err(StoreError::conflict("Choose an RSVP instead."));
            }
            let matches = local_invitation_matches(session, &account.account.id, &invitation)?;
            if matches.len() != 1 {
                return Err(StoreError::conflict(
                    "No unique local event matches this message.",
                ));
            }
            let event = matches[0].clone();
            require_invitation_review(session, mail_id, fingerprint, review_token)?;
            if event.sequence.unwrap_or(0) > invitation.sequence
                || (invitation.method == InvitationMethod::Reply
                    && event.sequence != Some(invitation.sequence))
            {
                return Err(StoreError::conflict(
                    "This message does not match the current event sequence.",
                ));
            }
            let key = invitation_hash(&serde_json::json!([
                "apply",
                account.account.id,
                fingerprint
            ]));
            if session
                .get_record::<CalendarOperation>(KIND_CALENDAR_OPERATION, &key)?
                .is_some()
            {
                return Ok(event);
            }
            let mut next = event.clone();
            if invitation.method == InvitationMethod::Cancel {
                next.cancelled = Some(true);
                next.sequence = Some(invitation.sequence);
            } else {
                let Some(reply_person) = invitation.attendees.first() else {
                    return Err(StoreError::conflict(
                        "The sender is not an attendee of this event.",
                    ));
                };
                if !event
                    .attendees
                    .iter()
                    .any(|person| person.email.eq_ignore_ascii_case(&reply_person.email))
                {
                    return Err(StoreError::conflict(
                        "The sender is not an attendee of this event.",
                    ));
                }
                next.attendees = event
                    .attendees
                    .iter()
                    .map(|person| {
                        let mut person = person.clone();
                        if person.email.eq_ignore_ascii_case(&reply_person.email) {
                            person.response =
                                Some(emc2_core::invitation_local_response(reply_person.response));
                        }
                        person
                    })
                    .collect();
            }
            next.revision = event.revision + 1;
            next.updated_at = now_ms();
            validate_event_bounds(&next)?;
            session.put_record(KIND_CALENDAR_EVENT, &next.id, &next)?;
            session.put_record(
                KIND_CALENDAR_OPERATION,
                &key,
                &CalendarOperation {
                    id: key.clone(),
                    account_id: account.account.id.clone(),
                    event_id: event.id.clone(),
                    revision: event.revision,
                    kind: "apply".into(),
                    draft_id: None,
                    state: "complete".into(),
                    remote_id: None,
                    input: None,
                    request_id: None,
                    response: None,
                    result: None,
                    source_mail_id: None,
                    source_fingerprint: None,
                },
            )?;
            Ok(next)
        })
    }

    // Settings and metadata

    pub fn get_mcp_settings(&self) -> Result<McpSettings, StoreError> {
        Ok(self
            .get_record::<McpSettings>(KIND_MCP, "settings")?
            .unwrap_or(McpSettings {
                enabled: false,
                allow_sending: false,
                token: None,
                endpoint: None,
            }))
    }

    pub fn save_mcp_settings(&self, settings: &McpSettings) -> Result<(), StoreError> {
        self.put_record(KIND_MCP, "settings", settings)
    }

    pub fn get_compose_preferences(&self) -> Result<ComposePreferences, StoreError> {
        Ok(self
            .get_record::<ComposePreferences>(KIND_COMPOSE, "preferences")?
            .unwrap_or_default())
    }

    pub fn save_compose_preferences(
        &self,
        preferences: &ComposePreferences,
    ) -> Result<(), StoreError> {
        self.put_record(KIND_COMPOSE, "preferences", preferences)
    }

    pub fn get_inbox_autopilot_settings(&self) -> Result<InboxAutopilotSettings, StoreError> {
        Ok(self
            .get_record::<InboxAutopilotSettings>(KIND_INBOX_AUTOPILOT, "settings")?
            .unwrap_or_default())
    }

    pub fn save_inbox_autopilot_settings(
        &self,
        settings: &InboxAutopilotSettings,
    ) -> Result<(), StoreError> {
        self.put_record(KIND_INBOX_AUTOPILOT, "settings", settings)
    }

    pub fn get_privacy_words(&self) -> Result<PrivacyWords, StoreError> {
        Ok(self
            .get_record::<PrivacyWords>(KIND_PRIVACY_WORDS, "words")?
            .unwrap_or_default())
    }

    pub fn save_privacy_words(&self, words: &PrivacyWords) -> Result<(), StoreError> {
        self.put_record(KIND_PRIVACY_WORDS, "words", words)
    }

    pub fn get_config(&self) -> Result<BTreeMap<String, String>, StoreError> {
        Ok(self
            .get_record::<BTreeMap<String, String>>(KIND_CONFIG, "connection")?
            .unwrap_or_default())
    }

    pub fn save_config(&self, config: &BTreeMap<String, String>) -> Result<(), StoreError> {
        self.put_record(KIND_CONFIG, "connection", config)
    }

    pub fn get_last_sync(&self) -> Result<Option<i64>, StoreError> {
        Ok(self
            .get_record::<MetaSync>(KIND_META, "sync")?
            .map(|meta| meta.last_sync))
    }

    pub fn set_last_sync(&self, at: i64) -> Result<(), StoreError> {
        self.put_record(KIND_META, "sync", &MetaSync { last_sync: at })
    }

    /// Populate an isolated store with the synthetic dataset. This writes the
    /// fixture records directly and never touches a real profile directory.
    pub fn seed_dataset(&self, dataset: &SyntheticDataset) -> Result<(), StoreError> {
        self.with_transaction(|session| {
            for account in &dataset.accounts {
                let stored = StoredAccount {
                    account: account.clone(),
                    has_synced: Some(true),
                    credentials: Default::default(),
                };
                session.put_record(KIND_ACCOUNT, &account.id, &stored)?;
            }
            for rule in &dataset.rules {
                session.put_record(KIND_RULE, &rule.id, rule)?;
            }
            for mail in &dataset.messages {
                put_mail_tx(session.tx, session.key, mail)?;
            }
            for label in &dataset.labels {
                session.put_record(KIND_LABEL, &label_key(&label.account_id, &label.id), label)?;
            }
            for draft in &dataset.drafts {
                session.put_record(KIND_DRAFT, &draft.id, draft)?;
            }
            for entry in &dataset.outbox {
                session.put_record(KIND_OUTBOX, &entry.status.id, entry)?;
            }
            for commitment in &dataset.workspace.commitments {
                session.put_record(KIND_COMMITMENT, &commitment.id, commitment)?;
            }
            for project in &dataset.workspace.projects {
                session.put_record(KIND_PROJECT, &project.id, project)?;
            }
            for decision in &dataset.workspace.decisions {
                session.put_record(KIND_DECISION, &decision.id, decision)?;
            }
            for coverage in &dataset.workspace.coverage {
                session.put_record(KIND_COVERAGE, &coverage.account_id, coverage)?;
            }
            for proposal in &dataset.workspace.proposals {
                session.put_record(KIND_PROPOSAL, &proposal.id, proposal)?;
            }
            for event in &dataset.calendar_events {
                session.put_record(KIND_CALENDAR_EVENT, &event.id, event)?;
            }
            for contact in &dataset.contacts {
                session.put_record(KIND_CONTACT, &contact.id, contact)?;
            }
            for recipient in &dataset.recent_recipients {
                session.put_record(KIND_RECENT_RECIPIENT, &recipient.id, recipient)?;
            }
            for view in &dataset.saved_views {
                session.put_record(KIND_SAVED_VIEW, &view.id, view)?;
            }
            Ok(())
        })
    }
}

fn label_key(account_id: &str, label_id: &str) -> String {
    format!("{account_id}:{label_id}")
}

pub(crate) fn require_account_tx(
    conn: &Connection,
    key: &DataKey,
    account_id: &str,
) -> Result<(), StoreError> {
    if get_record_tx::<StoredAccount>(conn, key, KIND_ACCOUNT, account_id)?.is_none() {
        return Err(StoreError::not_found("Account not found."));
    }
    Ok(())
}

pub(crate) fn put_mail_tx(conn: &Connection, key: &DataKey, mail: &Mail) -> Result<(), StoreError> {
    let existing = get_record_tx::<Mail>(conn, key, KIND_MAIL, &mail.id)?;
    let existing_ids = existing
        .as_ref()
        .and_then(|mail| mail.attachments.as_ref())
        .map(|attachments| {
            attachments
                .iter()
                .map(|attachment| attachment.id.clone())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut stored_mail = mail.clone();
    if let Some(attachments) = stored_mail.attachments.as_mut() {
        for attachment in attachments {
            let key_id = attachment_key(&mail.id, &attachment.id);
            if let Some(bytes) = attachment.content.take() {
                if bytes.len() > 524_288 {
                    attachment.unavailable = Some(true);
                    delete_record_tx(conn, KIND_ATTACHMENT, &key_id)?;
                    continue;
                }
                put_record_tx(
                    conn,
                    key,
                    KIND_ATTACHMENT,
                    &key_id,
                    &StoredAttachment {
                        account_id: mail.account_id.clone(),
                        content: BASE64.encode(bytes),
                    },
                )?;
                attachment.unavailable = None;
            } else if raw_record(conn, KIND_ATTACHMENT, &key_id)?.is_some() {
                attachment.unavailable = None;
            } else {
                delete_record_tx(conn, KIND_ATTACHMENT, &key_id)?;
            }
        }
    }
    let incoming_ids = stored_mail
        .attachments
        .as_ref()
        .map(|attachments| {
            attachments
                .iter()
                .map(|attachment| attachment.id.as_str())
                .collect::<std::collections::HashSet<_>>()
        })
        .unwrap_or_default();
    for old_id in existing_ids {
        if !incoming_ids.contains(old_id.as_str()) {
            delete_record_tx(conn, KIND_ATTACHMENT, &attachment_key(&mail.id, &old_id))?;
        }
    }
    let plaintext = serde_json::to_value(&stored_mail)?;
    let plaintext = merge_unknown_top_level_fields(conn, key, KIND_MAIL, &mail.id, &plaintext)?;
    let encrypted = encrypt_json(key, &plaintext)?;
    put_encrypted(conn, KIND_MAIL, &mail.id, &encrypted)?;
    write_summary_tx(conn, key, &stored_mail, &encrypted)
}
fn decode_stored_attachment(key: &str, record: StoredAttachment) -> Result<Vec<u8>, StoreError> {
    let bytes = BASE64
        .decode(record.content)
        .map_err(|_| StoreError::CorruptRecord {
            kind: KIND_ATTACHMENT.into(),
            id: key.into(),
        })?;
    if bytes.len() > 524_288 {
        return Err(StoreError::CorruptRecord {
            kind: KIND_ATTACHMENT.into(),
            id: key.into(),
        });
    }
    Ok(bytes)
}

fn attachment_key(mail_id: &str, attachment_id: &str) -> String {
    format!("{mail_id}:{attachment_id}")
}

fn delete_attachment_records(
    session: &StoreSession<'_, '_>,
    mail: &Mail,
) -> Result<(), StoreError> {
    for attachment in mail.attachments.as_deref().unwrap_or(&[]) {
        session.delete_record(KIND_ATTACHMENT, &attachment_key(&mail.id, &attachment.id))?;
    }
    Ok(())
}

fn write_summary_tx(
    conn: &Connection,
    key: &DataKey,
    mail: &Mail,
    encrypted_source: &str,
) -> Result<(), StoreError> {
    let rules: Vec<Rule> = list_records_tx(conn, key, KIND_RULE)?;
    let stored = StoredMailSummary {
        version: 1,
        source_digest: sha256_hex(encrypted_source.as_bytes()),
        rules_digest: rules_digest(&rules),
        summary: mail_summary(mail, &rules),
    };
    put_record_tx(conn, key, KIND_MAIL_SUMMARY, &mail.id, &stored)?;
    Ok(())
}

fn refresh_summaries_tx(conn: &Connection, key: &DataKey) -> Result<(), StoreError> {
    let mails: Vec<Mail> = list_records_tx(conn, key, KIND_MAIL)?;
    for mail in mails {
        if let Some(encrypted) = raw_record(conn, KIND_MAIL, &mail.id)? {
            write_summary_tx(conn, key, &mail, &encrypted)?;
        }
    }
    Ok(())
}

fn valid_contact_email(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    let valid_part = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|ch| !ch.is_whitespace() && !"<>(),;:".contains(ch))
    };
    value.len() <= 320
        && valid_part(local)
        && valid_part(domain)
        && !domain.contains('@')
        && domain.rsplit_once('.').is_some_and(|(_, suffix)| {
            suffix.len() >= 2
                && suffix
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
        })
}

fn valid_contact_name(value: &str) -> bool {
    value.chars().count() <= 200
        && value
            .chars()
            .all(|ch| !ch.is_control() && ch != '\u{2028}' && ch != '\u{2029}')
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

fn joined_utf16_len(values: &[String]) -> usize {
    if values.is_empty() {
        0
    } else {
        values.iter().map(|value| utf16_len(value)).sum::<usize>() + values.len() - 1
    }
}

fn codepoint_len(value: &str) -> usize {
    value.chars().count()
}

fn valid_attachment_filename(value: &str) -> bool {
    utf16_len(value) <= 255
        && !value.is_empty()
        && value != "."
        && value != ".."
        && !value
            .chars()
            .any(|ch| matches!(ch, '\u{0}'..='\u{1f}' | '\u{7f}' | '/' | '\\' | ':'))
}

fn valid_attachment_type_part(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'_' | b'!' | b'#' | b'$' | b'&' | b'^' | b'.' | b'+' | b'-'
                )
        })
}

fn valid_attachment_content_type(value: &str) -> bool {
    utf16_len(value) <= 127
        && value.split_once('/').is_some_and(|(kind, subtype)| {
            valid_attachment_type_part(kind) && valid_attachment_type_part(subtype)
        })
}

fn canonical_base64_size(value: &str) -> Option<usize> {
    if !value.len().is_multiple_of(4)
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
    {
        return None;
    }
    let padding = if value.ends_with("==") {
        2
    } else if value.ends_with('=') {
        1
    } else {
        0
    };
    let end = value.len() - padding;
    if value[..end].contains('=') || (padding > 0 && end < 2) {
        return None;
    }
    if padding > 0 {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let last = value.as_bytes()[end - 1];
        let index = ALPHABET.iter().position(|candidate| *candidate == last)?;
        if index & (if padding == 2 { 15 } else { 3 }) != 0 {
            return None;
        }
    }
    Some(value.len() / 4 * 3 - padding)
}

fn valid_attachment_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn valid_draft_attachments(attachments: &[DraftAttachment]) -> bool {
    if attachments.len() > MAX_DRAFT_ATTACHMENT_COUNT {
        return false;
    }
    let mut total = 0_u64;
    let mut inline_total = 0_u64;
    for attachment in attachments {
        let size = match attachment {
            DraftAttachment::Inline {
                filename,
                content_type,
                content,
            } => {
                if !valid_attachment_filename(filename)
                    || !valid_attachment_content_type(content_type)
                    || content.len() > INLINE_ATTACHMENT_BASE64_LEN
                {
                    return false;
                }
                let Some(size) = canonical_base64_size(content) else {
                    return false;
                };
                if size > INLINE_ATTACHMENT_BYTES {
                    return false;
                }
                inline_total = inline_total.saturating_add(size as u64);
                size as u64
            }
            DraftAttachment::Stored {
                filename,
                content_type,
                id,
                size,
            } => {
                if !valid_attachment_filename(filename)
                    || !valid_attachment_content_type(content_type)
                    || !valid_attachment_uuid(id)
                    || *size > ATTACHMENT_TOTAL_BYTES
                {
                    return false;
                }
                *size
            }
        };
        total = total.saturating_add(size);
    }
    total <= ATTACHMENT_TOTAL_BYTES && inline_total <= INLINE_ATTACHMENT_TOTAL_BYTES
}

fn validate_draft_content(content: &DraftContent, creating: bool) -> Result<(), StoreError> {
    let invalid = || StoreError::invalid("Invalid draft request.");
    if creating && content.invitation.is_some() {
        return Err(StoreError::invalid(
            "Prepare calendar drafts from their event or source email.",
        ));
    }
    if content.to.len() > MAX_DRAFT_RECIPIENTS
        || content.to.iter().any(|value| codepoint_len(value) > 10_000)
        || joined_utf16_len(&content.to) > 10_000
        || content.cc.as_ref().is_some_and(|values| {
            values.len() > MAX_DRAFT_RECIPIENTS
                || values.iter().any(|value| codepoint_len(value) > 320)
        })
        || content.bcc.as_ref().is_some_and(|values| {
            values.len() > MAX_DRAFT_RECIPIENTS
                || values.iter().any(|value| codepoint_len(value) > 320)
        })
        || codepoint_len(&content.subject) > 998
        || codepoint_len(&content.body) > 1_000_000
        || content
            .html
            .as_ref()
            .is_some_and(|value| codepoint_len(value) > COMPOSE_HTML_LIMIT)
        || content
            .in_reply_to
            .as_ref()
            .is_some_and(|value| codepoint_len(value) > 998)
        || content
            .thread_id
            .as_ref()
            .is_some_and(|value| codepoint_len(value) > 100)
        || content.references.as_ref().is_some_and(|values| {
            values.len() > MAX_DRAFT_RECIPIENTS
                || values.iter().any(|value| codepoint_len(value) > 998)
        })
    {
        return Err(invalid());
    }
    if content
        .attachments
        .as_deref()
        .is_some_and(|attachments| !valid_draft_attachments(attachments))
    {
        return Err(invalid());
    }
    Ok(())
}

fn send_payload_from_draft(draft: &Draft) -> SendPayload {
    SendPayload {
        account_id: draft.account_id.clone(),
        html: draft.html.clone(),
        invitation: draft.invitation.clone(),
        cc: draft.cc.clone(),
        bcc: draft.bcc.clone(),
        attachments: draft.attachments.clone(),
        to: draft.to.clone(),
        subject: draft.subject.clone(),
        body: draft.body.clone(),
        in_reply_to: draft.in_reply_to.clone(),
        thread_id: draft.thread_id.clone(),
        references: draft.references.clone(),
        send_unknown: Some(draft.send_unknown),
    }
}

fn require_future_schedule(at: i64, now: i64) -> Result<(), StoreError> {
    if at <= now || at > now + 366 * DAY_MS {
        return Err(StoreError::invalid("Choose a future time within one year."));
    }
    Ok(())
}

fn commitment_history(commitment: &Commitment) -> CommitmentChange {
    CommitmentChange {
        at: commitment.updated_at,
        status: commitment.status,
        due_at: commitment.due_at,
        due_date: commitment.due_date.clone(),
        follow_up_at: commitment.follow_up_at,
        reason: commitment.reason.clone(),
        text: commitment.text.clone(),
        evidence_mail_ids: commitment.evidence_mail_ids.clone(),
    }
}

fn raw_event_span(event: &CalendarEvent) -> Option<(i64, i64)> {
    if event.all_day {
        Some((parse_day(&event.start)?, parse_day(&event.end)?))
    } else {
        Some((
            parse_event_instant(&event.start)?,
            parse_event_instant(&event.end)?,
        ))
    }
}

fn validate_event_bounds(event: &CalendarEvent) -> Result<(), StoreError> {
    let Some((start, end)) = raw_event_span(event) else {
        return Err(StoreError::invalid(if event.all_day {
            "All-day events need start and end dates."
        } else {
            "Timed events need start and end times."
        }));
    };
    if end <= start {
        return Err(StoreError::invalid("The event must end after it starts."));
    }
    if end - start > emc2_core::EVENT_MAX_DAYS as i64 * DAY_MS {
        return Err(StoreError::invalid(format!(
            "Events can last at most {} days.",
            emc2_core::EVENT_MAX_DAYS
        )));
    }
    Ok(())
}

fn parse_event_instant(value: &str) -> Option<i64> {
    if let Ok(date) = chrono::DateTime::parse_from_rfc3339(value) {
        return Some(date.timestamp_millis());
    }
    let naive = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    chrono::Local
        .from_local_datetime(&naive)
        .single()
        .map(|date| date.timestamp_millis())
}

fn parse_day(value: &str) -> Option<i64> {
    chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()?
        .and_hms_opt(0, 0, 0)?
        .and_utc()
        .timestamp_millis()
        .into()
}

fn event_span(event: &CalendarEvent) -> Option<(i64, i64)> {
    if event.all_day {
        Some((
            parse_day(&event.start)? - DAY_MS / 2,
            parse_day(&event.end)? + DAY_MS / 2,
        ))
    } else {
        Some((
            parse_event_instant(&event.start)?,
            parse_event_instant(&event.end)?,
        ))
    }
}

fn event_implies_busy(event: &CalendarEvent) -> bool {
    if event.source != CalendarEventSource::Local {
        return false;
    }
    if let Some(session) = &event.work_session {
        return session.status == emc2_core::WorkSessionStatus::Planned && session.busy;
    }
    event.cancelled != Some(true) && event.my_response != Some(CalendarResponse::Declined)
}

fn check_work_session_conflicts_tx(
    conn: &Connection,
    key: &DataKey,
    event: &CalendarEvent,
) -> Result<(), StoreError> {
    let Some(session) = &event.work_session else {
        return Ok(());
    };
    if event.source != CalendarEventSource::Local
        || event.all_day
        || session.status != emc2_core::WorkSessionStatus::Planned
        || !session.busy
    {
        return Ok(());
    }
    let Some((start, end)) = event_span(event) else {
        return Err(StoreError::invalid(
            "Work sessions need start and end times.",
        ));
    };
    for other in list_records_tx::<CalendarEvent>(conn, key, KIND_CALENDAR_EVENT)? {
        if other.id == event.id || !event_implies_busy(&other) {
            continue;
        }
        if let Some((other_start, other_end)) = event_span(&other)
            && other_start < end
            && other_end > start
        {
            return Err(StoreError::conflict(
                "This time overlaps a busy local event. Google calendars are excluded. Choose another time or Free.",
            ));
        }
    }
    Ok(())
}
