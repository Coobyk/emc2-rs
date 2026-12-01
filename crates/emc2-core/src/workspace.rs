use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::OnceLock;

use crate::inbox_tabs::InboxTab;
use crate::types::{DraftAttachment, Mail, sha256_hex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommitmentStatus {
    NeedsReply,
    NeedsWork,
    Waiting,
    Done,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitmentChange {
    pub at: i64,
    pub status: CommitmentStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow_up_at: Option<i64>,
    pub reason: String,
    pub text: String,
    pub evidence_mail_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Commitment {
    pub id: String,
    pub account_id: String,
    pub source_mail_id: String,
    pub text: String,
    pub reason: String,
    pub status: CommitmentStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow_up_at: Option<i64>,
    pub evidence_mail_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub revision: u32,
    pub updated_at: i64,
    pub history: Vec<CommitmentChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_unavailable: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub source_mail_ids: Vec<String>,
    pub account_ids: Vec<String>,
    pub cross_account_confirmed: bool,
    pub revision: u32,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDecision {
    pub id: String,
    pub project_id: String,
    pub text: String,
    pub source_mail_ids: Vec<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentCoverage {
    pub account_id: String,
    pub count: u32,
    pub bound: u32,
    pub observed_at: i64,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub earliest: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub account_id: String,
    pub messages: Vec<Mail>,
    pub gaps: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<SentCoverage>,
}

pub const LOCAL_EVIDENCE_CAVEAT: &str =
    "Local evidence only. Inbox and bounded Sent imports do not prove conversation completeness.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentTool {
    #[serde(rename = "list_accounts")]
    ListAccounts,
    #[serde(rename = "list_emails")]
    ListEmails,
    #[serde(rename = "search_emails")]
    SearchEmails,
    #[serde(rename = "read_email")]
    ReadEmail,
    #[serde(rename = "get_thread")]
    GetThread,
    #[serde(rename = "reply_to_email")]
    ReplyToEmail,
    #[serde(rename = "archive_email")]
    ArchiveEmail,
    #[serde(rename = "mark_read")]
    MarkRead,
    #[serde(rename = "propose_draft")]
    ProposeDraft,
    #[serde(rename = "list_projects")]
    ListProjects,
    #[serde(rename = "list_commitments")]
    ListCommitments,
    #[serde(rename = "create_project")]
    CreateProject,
    #[serde(rename = "track_commitment")]
    TrackCommitment,
    #[serde(rename = "mark_handled")]
    MarkHandled,
    #[serde(rename = "manage_inbox_rules")]
    ManageInboxRules,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentGrant {
    pub id: String,
    pub name: String,
    pub account_ids: Vec<String>,
    pub tools: Vec<AgentTool>,
    pub token: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentAction {
    Send,
    Draft,
    Archive,
    Read,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPayload {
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
#[serde(untagged)]
pub enum AgentProposalPayload {
    Draft(Box<AgentPayload>),
    Mail {
        #[serde(rename = "mailId")]
        mail_id: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentProposalStatus {
    Pending,
    Executing,
    Succeeded,
    Failed,
    Unknown,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentProposalReceipt {
    pub at: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentProposal {
    pub id: String,
    pub agent_id: String,
    pub account_id: String,
    pub action: AgentAction,
    pub payload: AgentProposalPayload,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_mail_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_fingerprint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_changed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    pub digest: String,
    pub created_at: i64,
    pub status: AgentProposalStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt: Option<AgentProposalReceipt>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub commitments: Vec<Commitment>,
    pub projects: Vec<Project>,
    pub decisions: Vec<ProjectDecision>,
    pub coverage: Vec<SentCoverage>,
    pub proposals: Vec<AgentProposal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CalendarResponse {
    #[serde(rename = "accepted")]
    Accepted,
    #[serde(rename = "tentative")]
    Tentative,
    #[serde(rename = "declined")]
    Declined,
    #[serde(rename = "needsAction")]
    NeedsAction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarPerson {
    pub email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response: Option<CalendarResponse>,
    #[serde(rename = "self", skip_serializing_if = "Option::is_none")]
    pub self_person: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organizer: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkSessionStatus {
    Planned,
    Finished,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkSession {
    pub commitment_id: String,
    pub busy: bool,
    pub status: WorkSessionStatus,
    pub creation_input: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CalendarEventSource {
    Local,
    Google,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub id: String,
    pub source: CalendarEventSource,
    pub title: String,
    pub start: String,
    pub end: String,
    pub all_day: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meet_link: Option<String>,
    pub attendees: Vec<CalendarPerson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_mail_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html_link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub my_response: Option<CalendarResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sequence: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organizer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<bool>,
    pub revision: u32,
    pub updated_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_session: Option<WorkSession>,
}

pub const CALENDAR_RANGE_DAYS: usize = 62;
pub const EVENT_MAX_DAYS: usize = 14;

fn format_day(date: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

fn parse_event_datetime(value: &str) -> Option<chrono::DateTime<Local>> {
    if let Ok(date) = chrono::DateTime::parse_from_rfc3339(value) {
        return Some(date.with_timezone(&Local));
    }
    let naive = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    Local.from_local_datetime(&naive).single()
}

fn parse_event_start(value: &str, all_day: bool) -> Option<NaiveDate> {
    if all_day {
        return NaiveDate::parse_from_str(value, "%Y-%m-%d").ok();
    }
    parse_event_datetime(value).map(|value| value.date_naive())
}

fn parse_event_end_day(event_start: &str, value: &str, all_day: bool) -> Option<NaiveDate> {
    if all_day {
        return NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .ok()?
            .checked_sub_days(chrono::Days::new(1));
    }
    let start = parse_event_datetime(event_start)?;
    let end = parse_event_datetime(value)?;
    let covered = start.timestamp_millis().max(end.timestamp_millis() - 1);
    chrono::DateTime::from_timestamp_millis(covered)
        .map(|date| date.with_timezone(&Local).date_naive())
}

/// Local calendar days an event covers, bounded so a malformed record cannot flood the grid.
pub fn event_days(
    event_start: &str,
    event_end: &str,
    all_day: bool,
    window: Option<(&str, &str)>,
) -> Vec<String> {
    let mut first = match parse_event_start(event_start, all_day) {
        Some(day) => day,
        None => return Vec::new(),
    };
    let mut last = match parse_event_end_day(event_start, event_end, all_day) {
        Some(day) => day,
        None => first,
    };
    if !all_day {
        let start_day = parse_event_start(event_start, false).unwrap_or(first);
        if last < start_day {
            last = start_day
        }
    }
    if let Some((from, to)) = window {
        if let Ok(to) = NaiveDate::parse_from_str(to, "%Y-%m-%d")
            && last > to
        {
            last = to
        }
        if let Ok(from) = NaiveDate::parse_from_str(from, "%Y-%m-%d")
            && first < from
        {
            first = from
        }
    }
    let limit = if window.is_some() {
        CALENDAR_RANGE_DAYS
    } else {
        EVENT_MAX_DAYS + 1
    };
    let mut days = Vec::new();
    let mut day = first;
    while day <= last && days.len() < limit {
        days.push(format_day(day));
        day += Duration::days(1);
    }
    if days.is_empty() && window.is_none() {
        days.push(format_day(first))
    }
    days
}

impl CalendarEvent {
    pub fn event_days(&self, window: Option<(&str, &str)>) -> Vec<String> {
        event_days(&self.start, &self.end, self.all_day, window)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedContact {
    pub kind: SavedContactKind,
    pub id: String,
    pub account_id: String,
    pub name: String,
    pub email: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedContactKind {
    #[serde(rename = "saved")]
    Saved,
}

impl Default for SavedContact {
    fn default() -> Self {
        Self {
            kind: SavedContactKind::Saved,
            id: String::new(),
            account_id: String::new(),
            name: String::new(),
            email: String::new(),
            updated_at: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentRecipient {
    pub kind: RecentRecipientKind,
    pub id: String,
    pub account_id: String,
    pub email: String,
    pub last_sent_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecentRecipientKind {
    #[serde(rename = "recent")]
    Recent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactImportFormat {
    Csv,
    Vcf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactNameChange {
    pub email: String,
    pub name: String,
    pub previous_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactImportSample {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactImportPreview {
    pub added: usize,
    pub changed: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub missing: usize,
    pub skipped: usize,
    pub sample: Vec<ContactImportSample>,
    pub changes: Vec<ContactNameChange>,
    pub revision: String,
}

pub const MAX_CONTACT_FILE_BYTES: usize = 512 * 1024;
const MAX_ENTRIES: usize = 5000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedContact {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedContactImport {
    pub contacts: Vec<ParsedContact>,
    pub skipped: usize,
}

fn csv_rows(text: &str) -> Result<Vec<Vec<String>>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut ended_quote = false;
    fn finish_field(
        row: &mut Vec<String>,
        cell: &mut String,
        ended_quote: &mut bool,
    ) -> Result<(), String> {
        row.push(std::mem::take(cell));
        *ended_quote = false;
        if row.len() > 128 {
            return Err("Too many CSV columns.".into());
        }
        Ok(())
    }
    fn finish_line(
        rows: &mut Vec<Vec<String>>,
        row: &mut Vec<String>,
        cell: &mut String,
        ended_quote: &mut bool,
    ) -> Result<(), String> {
        finish_field(row, cell, ended_quote)?;
        if row.iter().any(|value| !value.trim().is_empty()) {
            rows.push(std::mem::take(row));
        } else {
            row.clear();
        }
        if rows.len() > MAX_ENTRIES + 1 {
            return Err("Too many contacts.".into());
        }
        Ok(())
    }
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if quoted {
            if ch == '"' && chars.get(i + 1) == Some(&'"') {
                cell.push('"');
                i += 1;
            } else if ch == '"' {
                quoted = false;
                ended_quote = true;
            } else {
                cell.push(ch);
            }
        } else if ch == '"' && cell.is_empty() && !ended_quote {
            quoted = true;
        } else if ch == ',' {
            finish_field(&mut row, &mut cell, &mut ended_quote)?;
        } else if ch == '\r' || ch == '\n' {
            finish_line(&mut rows, &mut row, &mut cell, &mut ended_quote)?;
            if ch == '\r' && chars.get(i + 1) == Some(&'\n') {
                i += 1
            }
        } else if ended_quote || ch == '"' {
            return Err("Malformed CSV quoting.".into());
        } else {
            cell.push(ch);
        }
        i += 1;
    }
    if quoted {
        return Err("Incomplete CSV field.".into());
    }
    if !cell.is_empty() || !row.is_empty() || ended_quote {
        finish_line(&mut rows, &mut row, &mut cell, &mut ended_quote)?;
    }
    Ok(rows)
}

fn csv_entries(text: &str) -> Result<Vec<ParsedContact>, String> {
    let rows = csv_rows(text)?;
    let Some((header, rows)) = rows.split_first() else {
        return Err("The file is empty.".into());
    };
    let keys: Vec<String> = header
        .iter()
        .map(|value| {
            value
                .trim()
                .to_lowercase()
                .chars()
                .filter(|ch| ch.is_ascii_alphanumeric())
                .collect()
        })
        .collect();
    static EMAIL_KEY: OnceLock<Regex> = OnceLock::new();
    let email_key = EMAIL_KEY.get_or_init(|| Regex::new(r"^(email\d*(address|value)?|emailaddress\d*|secondaryemail|otheremail|alternateemail\d*)$").unwrap());
    let emails: Vec<usize> = keys
        .iter()
        .enumerate()
        .filter_map(|(index, key)| email_key.is_match(key).then_some(index))
        .collect();
    if emails.is_empty() {
        return Err("No email column found. Export a Google, Yahoo or Outlook CSV file.".into());
    }
    let mut entries = Vec::new();
    for row in rows {
        let value = |names: &[&str]| -> String {
            keys.iter()
                .position(|key| names.contains(&key.as_str()))
                .and_then(|index| row.get(index))
                .map(|value| value.trim().to_string())
                .unwrap_or_default()
        };
        let first = value(&["firstname", "givenname", "first"]);
        let middle = value(&["middlename", "additionalname", "middle"]);
        let last = value(&["lastname", "familyname", "last"]);
        let name = if !value(&["name", "fullname", "displayname"]).is_empty() {
            value(&["name", "fullname", "displayname"])
        } else {
            [first, middle, last]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let addresses: Vec<String> = emails
            .iter()
            .filter_map(|index| row.get(*index))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .collect();
        if addresses.is_empty() {
            entries.push(ParsedContact {
                name,
                email: String::new(),
            });
        } else {
            for email in addresses {
                entries.push(ParsedContact {
                    name: name.clone(),
                    email,
                });
            }
        }
        if entries.len() > MAX_ENTRIES {
            return Err("Too many email addresses. Export at most 5000 at a time.".into());
        }
    }
    Ok(entries)
}

fn unescape_card(value: &str) -> String {
    let mut output = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            output.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => output.push('\n'),
            Some(other @ (',' | ';' | '\\')) => output.push(other),
            Some(other) => {
                output.push('\\');
                output.push(other);
            }
            None => output.push('\\'),
        }
    }
    output
}

fn split_unescaped_semicolons(value: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut escaped = false;
    for ch in value.chars() {
        if escaped {
            current.push('\\');
            current.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == ';' {
            parts.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    parts.push(current);
    parts
}

fn card_entries(text: &str) -> Result<Vec<ParsedContact>, String> {
    let mut entries = Vec::new();
    let mut card: Option<(String, String, Vec<String>)> = None;
    let mut cards = 0usize;
    let unfolded = text
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "");
    for line in unfolded.split(['\r', '\n']) {
        if line.trim().is_empty() {
            continue;
        }
        if line.eq_ignore_ascii_case("BEGIN:VCARD") {
            if card.is_some() {
                return Err("Nested vCard.".into());
            }
            card = Some((String::new(), String::new(), Vec::new()));
            continue;
        }
        if line.eq_ignore_ascii_case("END:VCARD") {
            let Some((name, fallback, emails)) = card.take() else {
                return Err("Unexpected vCard ending.".into());
            };
            let entry_name = if !name.is_empty() { name } else { fallback };
            if emails.is_empty() {
                entries.push(ParsedContact {
                    name: entry_name,
                    email: String::new(),
                });
            } else {
                for email in emails {
                    entries.push(ParsedContact {
                        name: entry_name.clone(),
                        email,
                    });
                }
            }
            cards += 1;
            if cards > MAX_ENTRIES || entries.len() > MAX_ENTRIES {
                return Err("Too many contacts.".into());
            }
            continue;
        }
        let Some((ref mut name, ref mut fallback, ref mut emails)) = card else {
            return Err("Expected a vCard file.".into());
        };
        let Some(colon) = line.find(':') else {
            return Err("Malformed vCard field.".into());
        };
        let mut property_parts = line[..colon].split(';');
        let property = property_parts.next().unwrap_or("");
        let params: Vec<&str> = property_parts.collect();
        let key = property
            .rsplit('.')
            .next()
            .unwrap_or(property)
            .to_uppercase();
        if !matches!(key.as_str(), "FN" | "N" | "EMAIL") {
            continue;
        }
        if params.iter().any(|param| {
            let lower = param.to_lowercase();
            (lower.starts_with("encoding=") || lower.starts_with("charset="))
                && lower != "charset=utf-8"
        }) {
            return Err(
                "Export contacts as UTF-8 vCard or CSV; encoded vCard fields are unsupported."
                    .into(),
            );
        }
        let value = &line[colon + 1..];
        if key == "FN" {
            *name = unescape_card(value)
        }
        if key == "N" {
            let parts = split_unescaped_semicolons(value);
            *fallback = [1usize, 2, 0]
                .iter()
                .filter_map(|index| parts.get(*index))
                .map(|part| unescape_card(part))
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
        }
        if key == "EMAIL" {
            let unescaped = unescape_card(value);
            let trimmed = unescaped.trim();
            let address = trimmed
                .get(..7)
                .filter(|prefix| prefix.eq_ignore_ascii_case("mailto:"))
                .map(|_| trimmed[7..].to_string())
                .unwrap_or_else(|| trimmed.to_string());
            emails.push(address);
        }
    }
    if card.is_some() || cards == 0 {
        return Err("Incomplete or empty vCard file.".into());
    }
    Ok(entries)
}

fn control_format_or_separator(value: &str) -> bool {
    static INVALID: OnceLock<Regex> = OnceLock::new();
    let invalid = INVALID.get_or_init(|| Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]").unwrap());
    invalid.is_match(value)
}

fn valid_contact_name(value: &str) -> bool {
    value.chars().count() <= 200 && !control_format_or_separator(value)
}

fn valid_email(value: &str) -> bool {
    static EMAIL: OnceLock<Regex> = OnceLock::new();
    let email = EMAIL.get_or_init(|| {
        Regex::new(r"^[^\s@<>(),;:]+@[^\s@<>(),;:]+\.[^\s@<>(),;.:]{2,}$").unwrap()
    });
    value.len() <= 320 && email.is_match(value)
}

/// Parse CSV or vCard data only. No formulas, links, resources or attachments are executed.
pub fn parse_contact_import(
    content: &str,
    format: ContactImportFormat,
) -> Result<ParsedContactImport, String> {
    if content.len() > MAX_CONTACT_FILE_BYTES || content.contains('\0') {
        return Err("Unsupported contact file.".into());
    }
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    let raw = match format {
        ContactImportFormat::Csv => csv_entries(text)?,
        ContactImportFormat::Vcf => card_entries(text)?,
    };
    let mut contacts = Vec::new();
    let mut seen = HashSet::new();
    let mut skipped = 0usize;
    let mut names: HashMap<String, Option<String>> = HashMap::new();
    for entry in raw {
        let name = names
            .entry(entry.name.clone())
            .or_insert_with(|| {
                let trimmed = entry.name.trim();
                (valid_contact_name(trimmed)).then(|| trimmed.to_string())
            })
            .clone();
        let key = entry.email.to_lowercase();
        if name.is_none() || seen.contains(&key) {
            skipped += 1;
            continue;
        }
        if !valid_email(&entry.email) {
            skipped += 1;
            continue;
        }
        seen.insert(key);
        contacts.push(ParsedContact {
            name: name.unwrap_or_default(),
            email: entry.email,
        });
    }
    Ok(ParsedContactImport { contacts, skipped })
}

pub fn contact_revision(contacts: &[SavedContact]) -> String {
    let mut sorted: Vec<&SavedContact> = contacts.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let rows = sorted
        .into_iter()
        .map(|contact| {
            [
                contact.id.as_str(),
                contact.email.as_str(),
                contact.name.as_str(),
                &contact.updated_at.to_string(),
            ]
            .join("\0")
        })
        .collect::<Vec<_>>()
        .join("\n");
    sha256_hex(rows.as_bytes())
}

/// Classify a contact import against saved contacts before any write.
pub fn preview_contact_import(
    content: &str,
    format: ContactImportFormat,
    account_id: &str,
    existing: &[SavedContact],
    update_names: bool,
) -> Result<ContactImportPreview, String> {
    let parsed = parse_contact_import(content, format)?;
    let existing: Vec<&SavedContact> = existing
        .iter()
        .filter(|contact| contact.account_id == account_id)
        .collect();
    let revision = contact_revision(
        &existing
            .iter()
            .map(|contact| (*contact).clone())
            .collect::<Vec<_>>(),
    );
    let by_address: HashMap<String, &SavedContact> = existing
        .iter()
        .map(|contact| (contact.email.to_lowercase(), *contact))
        .collect();
    let file_addresses: HashSet<String> = parsed
        .contacts
        .iter()
        .map(|contact| contact.email.to_lowercase())
        .collect();
    let mut fresh = Vec::new();
    let mut changes = Vec::new();
    let mut unchanged = 0usize;
    for entry in &parsed.contacts {
        if let Some(saved) = by_address.get(&entry.email.to_lowercase()) {
            if !entry.name.is_empty() && entry.name != saved.name {
                changes.push(ContactNameChange {
                    email: saved.email.clone(),
                    name: entry.name.clone(),
                    previous_name: saved.name.clone(),
                });
            } else {
                unchanged += 1;
            }
        } else {
            fresh.push(entry);
        }
    }
    let missing = existing
        .iter()
        .filter(|contact| !file_addresses.contains(&contact.email.to_lowercase()))
        .count();
    Ok(ContactImportPreview {
        added: fresh.len(),
        changed: changes.len(),
        updated: if update_names { changes.len() } else { 0 },
        unchanged,
        missing,
        skipped: parsed.skipped,
        sample: fresh
            .iter()
            .take(5)
            .map(|entry| ContactImportSample {
                name: entry.name.clone(),
                email: entry.email.clone(),
            })
            .collect(),
        changes,
        revision,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SavedViewKind {
    Inbox,
    Snoozed,
    Handled,
    Archive,
    Sent,
    All,
    Drafts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadFilter {
    All,
    Unread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelevanceFilter {
    #[serde(rename = "all")]
    All,
    #[serde(rename = "1")]
    One,
    #[serde(rename = "2")]
    Two,
    #[serde(rename = "3")]
    Three,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SavedViewSort {
    Newest,
    Oldest,
    Relevance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedViewDefinition {
    pub view: SavedViewKind,
    pub tab: InboxTab,
    pub query: String,
    pub account_filter: String,
    pub label_filter: String,
    pub read_filter: ReadFilter,
    pub relevance_filter: RelevanceFilter,
    pub sort: SavedViewSort,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedView {
    pub id: String,
    pub name: String,
    pub definition: SavedViewDefinition,
    pub revision: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Unsubscribe {
    #[serde(rename = "post")]
    Post { url: String },
    #[serde(rename = "link")]
    Link { url: String },
    #[serde(rename = "mailto")]
    Mailto {
        address: String,
        subject: String,
        body: String,
    },
    #[serde(rename = "blocked")]
    Blocked { reason: UnsubscribeBlockedReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UnsubscribeBlockedReason {
    Headers,
    Destination,
}

/// Conservative global-unicast policy, also used for every DNS answer on the service.
pub fn public_unsubscribe_address(address: &str) -> bool {
    if address.contains(':') {
        let Ok(ip) = address.parse::<Ipv6Addr>() else {
            return false;
        };
        let segments = ip.segments();
        let first = segments[0];
        let second = segments[1];
        if !(0x2000..=0x3fff).contains(&first) {
            return false;
        }
        return !((first == 0x2001 && (second <= 0x01ff || second == 0x0db8))
            || first == 0x2002
            || (first == 0x3fff && second <= 0x0fff));
    }
    let Ok(ip) = address.parse::<Ipv4Addr>() else {
        return false;
    };
    let [a, b, c, _] = ip.octets();
    a > 0
        && a < 224
        && ![10, 127].contains(&a)
        && !(a == 100 && (64..=127).contains(&b))
        && !(a == 169 && b == 254)
        && !(a == 172 && (16..=31).contains(&b))
        && !(a == 192 && (b == 168 || b == 0 || b == 2 || (b == 88 && c == 99)))
        && !(a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
        && !(a == 203 && b == 0 && c == 113)
}

pub fn unsubscribe_url(value: &str) -> Option<url::Url> {
    if value.len() > 2048
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\' || ch == '\u{7f}')
    {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    if url.as_str().len() > 2048
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port().is_some_and(|port| port != 443)
    {
        return None;
    }
    let host = url.host_str()?.trim_matches(['[', ']']).to_lowercase();
    if host.contains(':') || host.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
        return public_unsubscribe_address(&host).then_some(url);
    }
    static PRIVATE_HOST: OnceLock<Regex> = OnceLock::new();
    let private = PRIVATE_HOST.get_or_init(|| {
        Regex::new(r"\.(localhost|local|internal|home|lan|test|invalid|example|onion)$").unwrap()
    });
    if !host.contains('.') || host.ends_with('.') || private.is_match(&host) {
        return None;
    }
    Some(url)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderLine {
    pub key: String,
    pub line: String,
}

fn header_value(line: &str) -> String {
    static FOLDING: OnceLock<Regex> = OnceLock::new();
    let folding = FOLDING.get_or_init(|| Regex::new(r"\r?\n[ \t]+").unwrap());
    let after = line.split_once(':').map(|(_, value)| value).unwrap_or(line);
    folding.replace_all(after, " ").trim().to_string()
}

fn parse_mailto(value: &str) -> Option<Unsubscribe> {
    let url = url::Url::parse(value).ok()?;
    if url.scheme() != "mailto"
        || url.fragment().is_some()
        || !url.host_str().unwrap_or("").is_empty()
    {
        return None;
    }
    let address = percent_encoding_decode(url.path());
    let mut subject = "Unsubscribe".to_string();
    let mut body = String::new();
    let mut keys = Vec::new();
    for (key, value) in url.query_pairs() {
        keys.push(key.to_string());
        match key.as_ref() {
            "subject" => subject = value.to_string(),
            "body" => body = value.to_string(),
            _ => return None,
        }
    }
    if keys.len() != keys.iter().collect::<HashSet<_>>().len() {
        return None;
    }
    if control_format_or_separator(&subject) {
        return None;
    }
    if body
        .chars()
        .any(|ch| (ch.is_control() && ch != '\n' && ch != '\r' && ch != '\t') || ch == '\u{7f}')
    {
        return None;
    }
    if !valid_email(&address) || subject.len() > 200 || body.len() > 2000 {
        return None;
    }
    Some(Unsubscribe::Mailto {
        address,
        subject,
        body,
    })
}

fn percent_encoding_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = Vec::new();
    let mut at = 0usize;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && at + 2 < bytes.len()
            && let Ok(hex) = u8::from_str_radix(&value[at + 1..at + 3], 16)
        {
            output.push(hex);
            at += 3;
            continue;
        }
        output.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

/// Parse raw List-Unsubscribe header lines conservatively.
pub fn parse_unsubscribe(headers: &[HeaderLine]) -> Option<Unsubscribe> {
    let list: Vec<&HeaderLine> = headers
        .iter()
        .filter(|header| header.key.eq_ignore_ascii_case("list-unsubscribe"))
        .collect();
    if list.is_empty() {
        return None;
    }
    let post: Vec<&HeaderLine> = headers
        .iter()
        .filter(|header| header.key.eq_ignore_ascii_case("list-unsubscribe-post"))
        .collect();
    if list.len() != 1
        || post.len() > 1
        || list
            .iter()
            .chain(post.iter())
            .any(|header| header.line.len() > 8192)
    {
        return Some(Unsubscribe::Blocked {
            reason: UnsubscribeBlockedReason::Headers,
        });
    }
    let raw = header_value(&list[0].line);
    static SHAPE: OnceLock<Regex> = OnceLock::new();
    let shape =
        SHAPE.get_or_init(|| Regex::new(r"^<[^<>\r\n]+>(?:\s*,\s*<[^<>\r\n]+>)*$").unwrap());
    if !shape.is_match(&raw) {
        return Some(Unsubscribe::Blocked {
            reason: UnsubscribeBlockedReason::Headers,
        });
    }
    static TOKEN: OnceLock<Regex> = OnceLock::new();
    let token_re = TOKEN.get_or_init(|| Regex::new(r"<[^<>\r\n]+>").unwrap());
    let tokens: Vec<&str> = token_re
        .find_iter(&raw)
        .map(|found| found.as_str())
        .collect();
    if tokens.len() > 10 {
        return Some(Unsubscribe::Blocked {
            reason: UnsubscribeBlockedReason::Headers,
        });
    }
    let targets: Vec<String> = tokens
        .iter()
        .map(|token| token[1..token.len() - 1].trim().to_string())
        .collect();
    let https: Vec<url::Url> = targets
        .iter()
        .filter_map(|target| unsubscribe_url(target))
        .collect();
    if !post.is_empty()
        && header_value(&post[0].line) == "List-Unsubscribe=One-Click"
        && https.len() == 1
        && targets
            .iter()
            .filter(|target| {
                target.to_ascii_lowercase().starts_with("http:")
                    || target.to_ascii_lowercase().starts_with("https:")
            })
            .count()
            == 1
    {
        return Some(Unsubscribe::Post {
            url: https[0].to_string(),
        });
    }
    for target in targets {
        if let Some(url) = unsubscribe_url(&target) {
            return Some(Unsubscribe::Link {
                url: url.to_string(),
            });
        }
        if let Some(mailto) = parse_mailto(&target) {
            return Some(mailto);
        }
    }
    Some(Unsubscribe::Blocked {
        reason: UnsubscribeBlockedReason::Destination,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_days_cover_all_day_exclusive_end_and_window() {
        assert_eq!(
            event_days("2026-03-10", "2026-03-12", true, None),
            vec!["2026-03-10", "2026-03-11"]
        );
        assert_eq!(
            event_days(
                "2026-03-10",
                "2026-03-20",
                true,
                Some(("2026-03-12", "2026-03-14"))
            ),
            vec!["2026-03-12", "2026-03-13", "2026-03-14"]
        );
        assert_eq!(
            event_days("2026-03-10T23:30:00", "2026-03-11T00:00:00", false, None),
            vec!["2026-03-10"]
        );
        assert_eq!(
            event_days("2026-03-10T23:30:00", "2026-03-11T00:30:00", false, None),
            vec!["2026-03-10", "2026-03-11"]
        );
    }

    #[test]
    fn csv_import_parses_google_style_columns() {
        let parsed = parse_contact_import("First Name,Last Name,E-mail Address,E-mail 2 Address\nAda,Example,ada@example.com,ada2@example.com\n", ContactImportFormat::Csv).unwrap();
        assert_eq!(parsed.contacts.len(), 2);
        assert_eq!(parsed.contacts[0].name, "Ada Example");
    }

    #[test]
    fn vcard_import_unfolds_and_unescapes() {
        let parsed = parse_contact_import("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Person\\,\r\n  A\r\nitem1.EMAIL;type=INTERNET:a@example.com\r\nEMAIL:b@example.com\r\nEND:VCARD\r\n", ContactImportFormat::Vcf).unwrap();
        assert_eq!(parsed.contacts.len(), 2);
        assert_eq!(parsed.contacts[0].name, "Person, A");
    }

    #[test]
    fn vcard_preserves_backslashes_before_unescaped_letters() {
        let parsed = parse_contact_import(
            r#"BEGIN:VCARD
FN:One\qTwo
EMAIL:c@example.com
END:VCARD"#,
            ContactImportFormat::Vcf,
        )
        .unwrap();
        assert_eq!(parsed.contacts[0].name, r"One\qTwo");
    }

    #[test]
    fn contact_import_skips_unicode_format_characters_in_names() {
        let parsed = parse_contact_import(
            "Name,Email
Bad\u{ad} Name,bad@example.com
",
            ContactImportFormat::Csv,
        )
        .unwrap();
        assert!(parsed.contacts.is_empty());
        assert_eq!(parsed.skipped, 1);
    }

    #[test]
    fn preview_classifies_contacts_without_writing() {
        let existing = vec![SavedContact {
            kind: SavedContactKind::Saved,
            id: "c".into(),
            account_id: "a".into(),
            name: "Old".into(),
            email: "old@example.com".into(),
            updated_at: 1,
        }];
        let preview = preview_contact_import(
            "Name,Email\nNew Name,old@example.com\nNew,new@example.com\n",
            ContactImportFormat::Csv,
            "a",
            &existing,
            true,
        )
        .unwrap();
        assert_eq!(preview.added, 1);
        assert_eq!(preview.changed, 1);
        assert_eq!(preview.updated, 1);
        assert_eq!(preview.missing, 0);
        assert_eq!(preview.revision.len(), 64);
    }

    #[test]
    fn public_ip_policy_rejects_private_and_documentation_ranges() {
        assert!(public_unsubscribe_address("8.8.8.8"));
        assert!(!public_unsubscribe_address("10.0.0.1"));
        assert!(!public_unsubscribe_address("192.168.1.1"));
        assert!(!public_unsubscribe_address("203.0.113.1"));
        assert!(public_unsubscribe_address("2606:4700:4700::1111"));
        assert!(!public_unsubscribe_address("2001:db8::1"));
    }

    #[test]
    fn unsubscribe_parser_prefers_one_click_then_link_then_mailto() {
        let headers = vec![
            HeaderLine {
                key: "List-Unsubscribe".into(),
                line: "List-Unsubscribe: <https://example.com/unsub?id=1>".into(),
            },
            HeaderLine {
                key: "List-Unsubscribe-Post".into(),
                line: "List-Unsubscribe-Post: List-Unsubscribe=One-Click".into(),
            },
        ];
        assert!(matches!(
            parse_unsubscribe(&headers),
            Some(Unsubscribe::Post { .. })
        ));
        let headers = vec![HeaderLine {
            key: "list-unsubscribe".into(),
            line: "List-Unsubscribe: <mailto:unsubscribe@example.com?subject=Unsubscribe>".into(),
        }];
        assert!(matches!(
            parse_unsubscribe(&headers),
            Some(Unsubscribe::Mailto { .. })
        ));
        assert!(unsubscribe_url("https://example.internal/x").is_none());
    }

    #[test]
    fn workspace_enums_use_wire_names() {
        assert_eq!(
            serde_json::to_string(&CommitmentStatus::NeedsReply).unwrap(),
            "\"needs-reply\""
        );
        assert_eq!(
            serde_json::to_string(&CalendarResponse::NeedsAction).unwrap(),
            "\"needsAction\""
        );
        assert_eq!(
            serde_json::to_string(&AgentTool::ListEmails).unwrap(),
            "\"list_emails\""
        );
    }
}
