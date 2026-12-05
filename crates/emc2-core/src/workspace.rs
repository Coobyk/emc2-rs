use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone, Timelike};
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleCalendarInfo {
    pub id: String,
    pub name: String,
    pub selected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GoogleCalendarError {
    NeedsConsent,
    ApiDisabled,
    SyncFailed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleCalendarConnection {
    pub account_id: String,
    pub access: bool,
    pub free_busy_access: bool,
    pub generation: String,
    pub calendars: Vec<GoogleCalendarInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<GoogleCalendarError>,
}

pub const GOOGLE_CALENDAR_EVENT_SCOPES: [&str; 2] = [
    "https://www.googleapis.com/auth/calendar.events",
    "https://www.googleapis.com/auth/calendar.calendarlist.readonly",
];
pub const GOOGLE_CALENDAR_FREEBUSY_SCOPE: &str =
    "https://www.googleapis.com/auth/calendar.freebusy";

pub fn google_calendar_access(scope: Option<&str>) -> bool {
    let granted: HashSet<&str> = scope.unwrap_or_default().split_whitespace().collect();
    GOOGLE_CALENDAR_EVENT_SCOPES
        .iter()
        .all(|scope| granted.contains(scope))
}

pub fn google_freebusy_access(scope: Option<&str>) -> bool {
    let granted: HashSet<&str> = scope.unwrap_or_default().split_whitespace().collect();
    [
        "calendar",
        "calendar.readonly",
        "calendar.freebusy",
        "calendar.events.freebusy",
    ]
    .iter()
    .any(|value| granted.contains(format!("https://www.googleapis.com/auth/{value}").as_str()))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleCalendarWindow {
    pub account_id: String,
    pub from: String,
    pub to: String,
    pub events: Vec<CalendarEvent>,
    pub synced_at: i64,
    pub stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<GoogleCalendarError>,
}

pub fn google_calendar_window_id(account_id: &str, from: &str, to: &str) -> String {
    sha256_hex(
        serde_json::to_string(&[account_id, from, to])
            .unwrap_or_default()
            .as_bytes(),
    )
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

pub fn valid_saved_view_name(name: &str) -> bool {
    use std::sync::OnceLock;
    static INVALID: OnceLock<regex::Regex> = OnceLock::new();
    let invalid = INVALID.get_or_init(|| {
        regex::Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]").expect("saved-view regex")
    });
    let trimmed = name.trim();
    !trimmed.is_empty() && trimmed.chars().count() <= 80 && !invalid.is_match(trimmed)
}

pub fn valid_saved_view_definition(definition: &SavedViewDefinition) -> bool {
    definition.query.chars().count() <= 4000
        && (1..=200).contains(&definition.account_filter.chars().count())
        && (1..=500).contains(&definition.label_filter.chars().count())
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

// ---------------------------------------------------------------------------
// Wave 8 workspace parity primitives. These are pure validation/projection
// helpers: durable execution still belongs to the store/backend transaction.
// ---------------------------------------------------------------------------

pub const WORKSPACE_LOAD_FAILURE_COPY: &str =
    "Workspace could not be loaded. Cached work may be stale. Refresh before editing.";
pub const WORKSPACE_REFRESH_AFTER_WRITE_COPY: &str = "Change was saved, but workspace refresh failed. Your input remains here. Refresh the workspace to inspect the saved result before making another change.";
pub const WORKSPACE_UNKNOWN_WRITE_COPY: &str = "Change was not confirmed. Your input is still here. Refresh and review saved work before retrying; the change may already have been saved.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceMutationBlock {
    Unloaded,
    Stale,
    Pending,
    ReviewRequired,
}

impl WorkspaceMutationBlock {
    pub fn copy(self) -> &'static str {
        match self {
            Self::Unloaded => "Workspace has not loaded. Refresh saved work before editing.",
            Self::Stale => "Workspace data may be stale. Refresh saved work before editing.",
            Self::Pending => "Another workspace change is still saving.",
            Self::ReviewRequired => {
                "A workspace change has an unknown outcome. Refresh and review saved work before retrying."
            }
        }
    }
}

pub fn workspace_mutation_block(
    loaded: bool,
    stale: bool,
    pending: bool,
    review_required: bool,
) -> Option<WorkspaceMutationBlock> {
    if !loaded {
        Some(WorkspaceMutationBlock::Unloaded)
    } else if stale {
        Some(WorkspaceMutationBlock::Stale)
    } else if pending {
        Some(WorkspaceMutationBlock::Pending)
    } else if review_required {
        Some(WorkspaceMutationBlock::ReviewRequired)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceWriteOutcome {
    Confirmed,
    ProvenRejected,
    Unknown,
}

pub fn classify_workspace_write_status(
    status: Option<u16>,
    single_request: bool,
) -> WorkspaceWriteOutcome {
    match status {
        Some(status) if (200..300).contains(&status) => WorkspaceWriteOutcome::Confirmed,
        Some(status) if single_request && (400..500).contains(&status) => {
            WorkspaceWriteOutcome::ProvenRejected
        }
        _ => WorkspaceWriteOutcome::Unknown,
    }
}

pub fn require_captured_revision(
    expected: u32,
    current: Option<u32>,
    noun: &str,
) -> Result<(), String> {
    match current {
        None => Err(format!("{noun} not found.")),
        Some(current) if current != expected => Err(format!(
            "{noun} changed. Read the current revision before saving."
        )),
        Some(_) => Ok(()),
    }
}

fn trimmed_len(value: &str) -> usize {
    value.trim().chars().count()
}

fn valid_date_only(value: &str) -> bool {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()
        .is_some_and(|date| date.year() >= 1970)
}

pub fn validate_commitment_text(text: &str) -> Result<String, String> {
    let value = text.trim();
    if value.is_empty() {
        return Err("Describe what needs to happen.".into());
    }
    if trimmed_len(value) > 1000 {
        return Err("Keep the work title under 1000 characters.".into());
    }
    Ok(value.to_string())
}

pub fn validate_commitment_reason(reason: &str) -> Result<String, String> {
    let value = reason.trim();
    if value.is_empty() {
        return Err("Say why this work is tracked or changed.".into());
    }
    if trimmed_len(value) > 2000 {
        return Err("Keep the reason under 2000 characters.".into());
    }
    Ok(value.to_string())
}

pub fn validate_evidence_ids(ids: &[String]) -> Result<(), String> {
    if ids.is_empty() {
        return Err("Choose at least one supporting email.".into());
    }
    if ids.len() > 200 {
        return Err("Choose at most 200 supporting emails.".into());
    }
    if ids
        .iter()
        .any(|id| id.trim().is_empty() || id.chars().count() > 300)
    {
        return Err("Supporting email identities are invalid.".into());
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CommitmentPatch {
    pub expected_revision: Option<u32>,
    pub text: Option<String>,
    pub reason: Option<String>,
    pub status: Option<CommitmentStatus>,
    pub due_date: Option<Option<String>>,
    pub follow_up_at: Option<Option<i64>>,
    pub evidence_mail_ids: Option<Vec<String>>,
    pub project_id: Option<Option<String>>,
}

fn deadline_from_date(value: &str) -> Option<i64> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()?
        .and_hms_opt(12, 0, 0)
        .map(|time| time.and_utc().timestamp_millis())
}

pub fn open_commitment(status: CommitmentStatus) -> bool {
    matches!(
        status,
        CommitmentStatus::NeedsReply | CommitmentStatus::NeedsWork | CommitmentStatus::Waiting
    )
}

/// Validate and apply a commitment edit with a captured revision. The helper is
/// pure; callers still need acknowledged exactly-once backend execution.
pub fn apply_commitment_patch(
    current: &Commitment,
    patch: CommitmentPatch,
    now: i64,
) -> Result<Commitment, String> {
    if let Some(expected) = patch.expected_revision {
        require_captured_revision(expected, Some(current.revision), "Commitment")?;
    }
    let mut next = current.clone();
    if let Some(text) = patch.text {
        next.text = validate_commitment_text(&text)?;
    }
    if let Some(reason) = patch.reason {
        next.reason = validate_commitment_reason(&reason)?;
    }
    if let Some(status) = patch.status {
        next.status = status;
    }
    if let Some(due_date) = patch.due_date {
        match due_date {
            Some(day) => {
                if !valid_date_only(&day) {
                    return Err("Choose a valid calendar date.".into());
                }
                next.due_at = deadline_from_date(&day);
                next.due_date = Some(day);
            }
            None => {
                next.due_at = None;
                next.due_date = None;
            }
        }
    }
    if let Some(follow_up_at) = patch.follow_up_at {
        if let Some(at) = follow_up_at {
            if !(0..=253_402_300_799_999).contains(&at) {
                return Err("Choose a valid reminder time.".into());
            }
            next.follow_up_at = Some(at);
        } else {
            next.follow_up_at = None;
        }
    }
    if let Some(evidence) = patch.evidence_mail_ids {
        validate_evidence_ids(&evidence)?;
        next.evidence_mail_ids = evidence;
    }
    if let Some(project_id) = patch.project_id {
        next.project_id = project_id.filter(|id| !id.trim().is_empty());
    }
    next.revision = current.revision.saturating_add(1);
    next.updated_at = now;
    next.history.push(CommitmentChange {
        at: now,
        status: next.status,
        due_at: next.due_at,
        due_date: next.due_date.clone(),
        follow_up_at: next.follow_up_at,
        reason: next.reason.clone(),
        text: next.text.clone(),
        evidence_mail_ids: next.evidence_mail_ids.clone(),
    });
    Ok(next)
}

pub fn validate_project_input(
    name: &str,
    source_mail_ids: &[String],
    account_ids: &[String],
    confirm_account_ids: Option<&[String]>,
    previously_confirmed: bool,
) -> Result<bool, String> {
    let name = name.trim();
    if name.is_empty() || trimmed_len(name) > 200 {
        return Err("Enter a project name up to 200 characters.".into());
    }
    validate_evidence_ids(source_mail_ids)?;
    let mut accounts = account_ids.to_vec();
    accounts.sort();
    accounts.dedup();
    if accounts.is_empty() {
        return Err("Select at least one source message.".into());
    }
    if accounts.len() > 1 && !previously_confirmed {
        let mut confirmed = confirm_account_ids.unwrap_or(&[]).to_vec();
        confirmed.sort();
        confirmed.dedup();
        if confirmed != accounts {
            return Err("Confirm the exact account set before combining these sources.".into());
        }
    }
    Ok(accounts.len() > 1)
}

pub fn validate_project_decision(
    text: &str,
    source_mail_ids: &[String],
    project_source_mail_ids: &[String],
) -> Result<String, String> {
    let value = text.trim();
    if value.is_empty() || trimmed_len(value) > 2000 {
        return Err("Record what was agreed in at most 2000 characters.".into());
    }
    validate_evidence_ids(source_mail_ids)?;
    if source_mail_ids
        .iter()
        .any(|id| !project_source_mail_ids.contains(id))
    {
        return Err("Decision sources must be explicitly selected project sources.".into());
    }
    Ok(value.to_string())
}

pub const AGENT_APP_ORIGIN_CUTOFF_MS: i64 = 1_794_070_125_000;

pub fn agent_tool_for_action(action: AgentAction) -> AgentTool {
    match action {
        AgentAction::Send => AgentTool::ReplyToEmail,
        AgentAction::Draft => AgentTool::ProposeDraft,
        AgentAction::Archive => AgentTool::ArchiveEmail,
        AgentAction::Read => AgentTool::MarkRead,
    }
}

pub fn agent_proposal_is_app_prepared(
    proposal: &AgentProposal,
    agent_provider_key_exists: bool,
) -> bool {
    proposal.origin.as_deref() == Some("app")
        || (proposal.origin.is_none()
            && proposal.action == AgentAction::Draft
            && proposal.created_at < AGENT_APP_ORIGIN_CUTOFF_MS
            && agent_provider_key_exists)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentApprovalBlocker {
    NotPending,
    DigestMismatch,
    PermissionMissing,
    AccountMissing,
    McpDisabled,
    SourceMissing,
    SourceChanged,
}

impl AgentApprovalBlocker {
    pub fn copy(self) -> &'static str {
        match self {
            Self::NotPending | Self::DigestMismatch => {
                "Proposal changed or has already been consumed."
            }
            Self::PermissionMissing => "This agent has no grant for that account and tool.",
            Self::AccountMissing => "The proposal account is unavailable.",
            Self::McpDisabled => "MCP is disabled. Agent approvals are revoked.",
            Self::SourceMissing => "Source unavailable. Refresh evidence before approval.",
            Self::SourceChanged => {
                "Evidence changed since this proposal. Reject it and request a fresh proposal."
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentApprovalAssessment {
    pub blockers: Vec<AgentApprovalBlocker>,
    pub required_tool: AgentTool,
    pub app_prepared: bool,
    pub creates_draft: bool,
    pub mutates_mail: bool,
}

impl AgentApprovalAssessment {
    pub fn can_approve(&self) -> bool {
        self.blockers.is_empty()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AgentApprovalContext<'a> {
    pub grant: Option<&'a AgentGrant>,
    pub account_exists: bool,
    pub source_exists: bool,
    pub current_source_fingerprint: Option<&'a str>,
    pub mcp_enabled: bool,
    pub agent_provider_key_exists: bool,
}

pub fn assess_agent_proposal_approval(
    proposal: &AgentProposal,
    submitted_digest: &str,
    context: AgentApprovalContext<'_>,
) -> AgentApprovalAssessment {
    let mut blockers = Vec::new();
    if proposal.status != AgentProposalStatus::Pending {
        blockers.push(AgentApprovalBlocker::NotPending);
    }
    if proposal.digest != submitted_digest {
        blockers.push(AgentApprovalBlocker::DigestMismatch);
    }
    if !context.account_exists {
        blockers.push(AgentApprovalBlocker::AccountMissing);
    }
    let required_tool = agent_tool_for_action(proposal.action);
    let permitted = context.grant.is_some_and(|grant| {
        grant.id == proposal.agent_id
            && grant.tools.contains(&required_tool)
            && grant.account_ids.contains(&proposal.account_id)
            && context.account_exists
    });
    if !permitted {
        blockers.push(AgentApprovalBlocker::PermissionMissing);
    }
    let app_prepared = agent_proposal_is_app_prepared(proposal, context.agent_provider_key_exists);
    if !app_prepared && !context.mcp_enabled {
        blockers.push(AgentApprovalBlocker::McpDisabled);
    }
    if proposal.source_mail_id.is_some() {
        if !context.source_exists {
            blockers.push(AgentApprovalBlocker::SourceMissing);
        } else if proposal.source_changed == Some(true)
            || proposal
                .source_fingerprint
                .as_deref()
                .is_some_and(|expected| context.current_source_fingerprint != Some(expected))
        {
            blockers.push(AgentApprovalBlocker::SourceChanged);
        }
    }
    AgentApprovalAssessment {
        blockers,
        required_tool,
        app_prepared,
        creates_draft: matches!(proposal.action, AgentAction::Draft | AgentAction::Send),
        mutates_mail: matches!(proposal.action, AgentAction::Archive | AgentAction::Read),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarEntryKind {
    Deadline,
    FollowUp,
    NoDeadline,
    Snoozed,
    Event,
}

impl CalendarEntryKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Deadline => "Deadline",
            Self::FollowUp => "Follow-up",
            Self::NoDeadline => "No deadline",
            Self::Snoozed => "Snoozed",
            Self::Event => "Event",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CalendarEntryItem<'a> {
    Commitment(&'a Commitment),
    Mail(&'a Mail),
    Event(&'a CalendarEvent),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CalendarEntry<'a> {
    pub item: CalendarEntryItem<'a>,
    pub day: String,
    pub kind: CalendarEntryKind,
    pub at: Option<i64>,
}

impl<'a> CalendarEntry<'a> {
    pub fn id(&self) -> &str {
        match self.item {
            CalendarEntryItem::Commitment(item) => &item.id,
            CalendarEntryItem::Mail(item) => &item.id,
            CalendarEntryItem::Event(item) => &item.id,
        }
    }
}

fn local_day_from_ms(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .with_timezone(&Local)
        .format("%Y-%m-%d")
        .to_string()
}

fn commitment_deadline_day(item: &Commitment) -> Option<String> {
    item.due_date
        .clone()
        .or_else(|| item.due_at.map(local_day_from_ms))
}

pub fn calendar_entries<'a>(
    commitments: &'a [Commitment],
    messages: &'a [Mail],
    now: i64,
    events: &'a [CalendarEvent],
    window: Option<(&str, &str)>,
) -> Vec<CalendarEntry<'a>> {
    let today = local_day_from_ms(now);
    let mut entries = Vec::new();
    for item in commitments
        .iter()
        .filter(|item| open_commitment(item.status))
    {
        let mut dated = false;
        if let Some(day) = commitment_deadline_day(item) {
            entries.push(CalendarEntry {
                item: CalendarEntryItem::Commitment(item),
                day,
                kind: CalendarEntryKind::Deadline,
                at: item.due_at,
            });
            dated = true;
        }
        if let Some(at) = item.follow_up_at {
            entries.push(CalendarEntry {
                item: CalendarEntryItem::Commitment(item),
                day: local_day_from_ms(at),
                kind: CalendarEntryKind::FollowUp,
                at: Some(at),
            });
            dated = true;
        }
        if !dated {
            entries.push(CalendarEntry {
                item: CalendarEntryItem::Commitment(item),
                day: today.clone(),
                kind: CalendarEntryKind::NoDeadline,
                at: None,
            });
        }
    }
    for mail in messages.iter().filter(|mail| {
        !mail.archived
            && mail.direction != Some(crate::types::MailDirection::Sent)
            && mail.snoozed_until.is_some_and(|at| at > now)
    }) {
        let at = mail.snoozed_until.unwrap_or_default();
        entries.push(CalendarEntry {
            item: CalendarEntryItem::Mail(mail),
            day: local_day_from_ms(at),
            kind: CalendarEntryKind::Snoozed,
            at: Some(at),
        });
    }
    for event in events.iter().filter(|event| {
        event
            .work_session
            .as_ref()
            .is_none_or(|session| session.status != WorkSessionStatus::Removed)
    }) {
        let at = (!event.all_day)
            .then(|| {
                chrono::DateTime::parse_from_rfc3339(&event.start)
                    .ok()
                    .map(|date| date.timestamp_millis())
            })
            .flatten();
        for day in event.event_days(window) {
            entries.push(CalendarEntry {
                item: CalendarEntryItem::Event(event),
                day,
                kind: CalendarEntryKind::Event,
                at,
            });
        }
    }
    entries.sort_by(|a, b| {
        a.day
            .cmp(&b.day)
            .then(a.at.unwrap_or(0).cmp(&b.at.unwrap_or(0)))
            .then(a.id().cmp(b.id()))
    });
    entries
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EventFields {
    pub title: String,
    pub all_day: bool,
    pub start_date: String,
    pub start_time: String,
    pub end_date: String,
    pub end_time: String,
    pub attendees: String,
    pub location: String,
    pub meet_link: String,
    pub notes: String,
    pub account_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_mail_id: Option<String>,
}

fn wrap_step(value: u32, min: u32, max: u32, delta: i32) -> u32 {
    let span = (max - min + 1) as i32;
    let zero = (value as i32) - (min as i32);
    (min as i32 + (zero + delta).rem_euclid(span)) as u32
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    NaiveDate::from_ymd_opt(next_year, next_month, 1)
        .and_then(|date| date.pred_opt())
        .map(|date| date.day())
        .unwrap_or(28)
}

/// Steps one browser-style date segment (`YYYY-MM-DD`) by caret position.
pub fn step_date_input_value(value: &str, caret: usize, delta: i32) -> Option<String> {
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
    if date.year() < 1970 {
        return None;
    }
    let next = if caret <= 4 {
        let year = (date.year() + delta).clamp(1970, 9999);
        let day = date.day().min(days_in_month(year, date.month()));
        NaiveDate::from_ymd_opt(year, date.month(), day)?
    } else if caret <= 7 {
        let month = wrap_step(date.month(), 1, 12, delta);
        let day = date.day().min(days_in_month(date.year(), month));
        NaiveDate::from_ymd_opt(date.year(), month, day)?
    } else {
        let day = wrap_step(
            date.day(),
            1,
            days_in_month(date.year(), date.month()),
            delta,
        );
        NaiveDate::from_ymd_opt(date.year(), date.month(), day)?
    };
    Some(format_day(next))
}

/// Steps one browser-style date segment while respecting inclusive ISO date bounds.
///
/// Like browser date controls, stepping beyond a declared bound leaves the value unchanged.
pub fn step_date_input_value_bounded(
    value: &str,
    caret: usize,
    delta: i32,
    min: &str,
    max: &str,
) -> Option<String> {
    let next = step_date_input_value(value, caret, delta)?;
    if next.as_str() < min || next.as_str() > max {
        return Some(value.to_string());
    }
    Some(next)
}

/// Steps one browser-style local datetime segment (`YYYY-MM-DDTHH:MM`) by caret position.
///
/// `min` is an inclusive lower bound in the same format; stepping below it leaves the value unchanged.
pub fn step_datetime_input_value(
    value: &str,
    caret: usize,
    delta: i32,
    min: &str,
) -> Option<String> {
    let (date, time) = value.split_once('T')?;
    let (date, time) = if caret <= 10 {
        (step_date_input_value(date, caret, delta)?, time.to_string())
    } else {
        (
            date.to_string(),
            step_time_input_value(time, caret.saturating_sub(11), delta)?,
        )
    };
    let next = format!("{date}T{time}");
    if next.as_str() < min {
        return Some(value.to_string());
    }
    Some(next)
}

/// Steps one browser-style time segment (`HH:MM`) by caret position.
pub fn step_time_input_value(value: &str, caret: usize, delta: i32) -> Option<String> {
    let time = chrono::NaiveTime::parse_from_str(value, "%H:%M").ok()?;
    let (hour, minute) = if caret <= 2 {
        (wrap_step(time.hour(), 0, 23, delta), time.minute())
    } else {
        (time.hour(), wrap_step(time.minute(), 0, 59, delta))
    };
    chrono::NaiveTime::from_hms_opt(hour, minute, 0).map(|time| time.format("%H:%M").to_string())
}

pub fn move_event_start(fields: &EventFields, start_date: &str, start_time: &str) -> EventFields {
    let mut next = fields.clone();
    next.start_date = start_date.into();
    next.start_time = start_time.into();
    if fields.all_day {
        let parse = |day: &str| NaiveDate::parse_from_str(day, "%Y-%m-%d").ok();
        if let (Some(before_start), Some(before_end), Some(after_start)) = (
            parse(&fields.start_date),
            parse(&fields.end_date),
            parse(start_date),
        ) {
            let length = (before_end - before_start).num_days().max(0);
            if let Some(end) = after_start.checked_add_signed(Duration::days(length)) {
                next.end_date = format_day(end);
            }
        }
        return next;
    }
    let parse = |date: &str, time: &str| parse_local_event_time(date, time, false);
    if let (Some(before_start), Some(before_end), Some(after_start)) = (
        parse(&fields.start_date, &fields.start_time),
        parse(&fields.end_date, &fields.end_time),
        parse(start_date, start_time),
    ) {
        let length = before_end.timestamp_millis() - before_start.timestamp_millis();
        if length > 0 {
            let end = after_start + Duration::milliseconds(length);
            next.end_date = end.format("%Y-%m-%d").to_string();
            next.end_time = end.format("%H:%M").to_string();
        }
    }
    next
}

pub fn blank_event_fields(
    now_ms: i64,
    selected_day: Option<&str>,
    account_id: &str,
) -> EventFields {
    let now = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Local::now);
    let today = now.format("%Y-%m-%d").to_string();
    let selected_differs = selected_day.is_some_and(|day| day != today);
    let (start_date, start_time) = if selected_differs {
        (
            selected_day.unwrap_or(&today).to_string(),
            "09:00".to_string(),
        )
    } else {
        let next = now + Duration::hours(1);
        let next = next
            .with_minute(0)
            .and_then(|value| value.with_second(0))
            .and_then(|value| value.with_nanosecond(0))
            .unwrap_or(next);
        (
            next.format("%Y-%m-%d").to_string(),
            next.format("%H:%M").to_string(),
        )
    };
    let naive = chrono::NaiveDateTime::parse_from_str(
        &format!("{start_date}T{start_time}:00"),
        "%Y-%m-%dT%H:%M:%S",
    )
    .ok()
    .and_then(|value| Local.from_local_datetime(&value).earliest())
    .unwrap_or(now);
    let end = naive + Duration::minutes(30);
    EventFields {
        start_date,
        start_time,
        end_date: end.format("%Y-%m-%d").to_string(),
        end_time: end.format("%H:%M").to_string(),
        account_id: account_id.into(),
        ..Default::default()
    }
}

pub fn event_fields(event: &CalendarEvent) -> EventFields {
    let base = EventFields {
        title: event.title.clone(),
        all_day: event.all_day,
        attendees: event
            .attendees
            .iter()
            .map(|person| person.email.clone())
            .collect::<Vec<_>>()
            .join(", "),
        location: event.location.clone().unwrap_or_default(),
        meet_link: event.meet_link.clone().unwrap_or_default(),
        notes: event.description.clone().unwrap_or_default(),
        account_id: event.account_id.clone().unwrap_or_default(),
        source_mail_id: event.source_mail_id.clone(),
        ..Default::default()
    };
    if event.all_day {
        return EventFields {
            start_date: event.start.clone(),
            start_time: "09:00".into(),
            end_date: add_days_to_date(&event.end, -1).unwrap_or_else(|| event.end.clone()),
            end_time: "09:30".into(),
            ..base
        };
    }
    let parse = |value: &str| chrono::DateTime::parse_from_rfc3339(value).ok();
    let start = parse(&event.start).map(|value| value.with_timezone(&Local));
    let end = parse(&event.end).map(|value| value.with_timezone(&Local));
    EventFields {
        start_date: start
            .map(|value| value.format("%Y-%m-%d").to_string())
            .unwrap_or_default(),
        start_time: start
            .map(|value| value.format("%H:%M").to_string())
            .unwrap_or_default(),
        end_date: end
            .map(|value| value.format("%Y-%m-%d").to_string())
            .unwrap_or_default(),
        end_time: end
            .map(|value| value.format("%H:%M").to_string())
            .unwrap_or_default(),
        ..base
    }
}

fn strip_reply_prefixes(subject: &str) -> String {
    static PREFIX: OnceLock<Regex> = OnceLock::new();
    let prefix = PREFIX
        .get_or_init(|| Regex::new(r"(?i)^\s*(?:re|fw|fwd|aw|sv|wg)(?:\s*\[\d+\])?\s*:").unwrap());
    let mut value = subject.chars().take(4096).collect::<String>();
    while let Some(found) = prefix.find(&value) {
        value = value[found.end()..].to_string();
    }
    value.trim().chars().take(300).collect()
}

pub fn meeting_fields(mail: &Mail, own_emails: &[String], now_ms: i64) -> EventFields {
    let own: HashSet<String> = own_emails
        .iter()
        .map(|email| email.to_lowercase())
        .collect();
    let combined = [
        mail.address.as_str(),
        mail.to.as_str(),
        mail.cc.as_deref().unwrap_or(""),
    ]
    .join(", ");
    let attendees = parse_attendee_list(&combined)
        .unwrap_or_default()
        .into_iter()
        .filter(|email| !own.contains(&email.to_lowercase()))
        .take(50)
        .collect::<Vec<_>>();
    EventFields {
        title: strip_reply_prefixes(&mail.subject),
        attendees: attendees.join(", "),
        account_id: mail.account_id.clone(),
        source_mail_id: Some(mail.id.clone()),
        ..blank_event_fields(now_ms, None, &mail.account_id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEventInput {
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
    pub attendees: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_mail_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkSessionInput {
    pub start: String,
    pub end: String,
    pub busy: bool,
    pub time_zone: String,
}

pub fn add_days_to_date(day: &str, days: i64) -> Option<String> {
    NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .ok()?
        .checked_add_signed(Duration::days(days))
        .map(format_day)
}

fn parse_local_event_time(
    date: &str,
    time: &str,
    unambiguous: bool,
) -> Option<chrono::DateTime<Local>> {
    if !valid_date_only(date) {
        return None;
    }
    let naive =
        chrono::NaiveDateTime::parse_from_str(&format!("{date}T{time}:00"), "%Y-%m-%dT%H:%M:%S")
            .ok()?;
    let resolved = Local.from_local_datetime(&naive);
    if unambiguous {
        resolved.single()
    } else {
        resolved.earliest()
    }
}

pub fn parse_attendee_list(value: &str) -> Result<Vec<String>, String> {
    let mut attendees = Vec::new();
    let mut seen = HashSet::new();
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut angle_depth = 0usize;
    let mut quoted = false;
    for ch in value.chars() {
        match ch {
            '"' => quoted = !quoted,
            '<' if !quoted => angle_depth += 1,
            '>' if !quoted => angle_depth = angle_depth.saturating_sub(1),
            ',' | ';' if !quoted && angle_depth == 0 => {
                parts.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(ch);
    }
    parts.push(current);
    for raw in parts {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let address = if let (Some(start), Some(end)) = (trimmed.rfind('<'), trimmed.rfind('>'))
            && start < end
        {
            &trimmed[start + 1..end]
        } else {
            trimmed
        }
        .trim();
        if !valid_email(address) {
            return Err("Check the attendee addresses. Separate them with commas.".into());
        }
        if seen.insert(address.to_lowercase()) {
            attendees.push(address.to_string());
        }
        if attendees.len() > 50 {
            return Err("Invite at most 50 attendees.".into());
        }
    }
    if !value.trim().is_empty() && attendees.is_empty() {
        return Err("Check the attendee addresses. Separate them with commas.".into());
    }
    Ok(attendees)
}

fn event_input_with_mode(
    fields: &EventFields,
    unambiguous: bool,
) -> Result<CalendarEventInput, String> {
    let title = fields.title.trim();
    if title.is_empty() {
        return Err("Add a title.".into());
    }
    if trimmed_len(title) > 300 {
        return Err("Keep the title under 300 characters.".into());
    }
    let (start, end, length_ms) = if fields.all_day {
        if !valid_date_only(&fields.start_date) || !valid_date_only(&fields.end_date) {
            return Err("Choose the first and last day.".into());
        }
        let Some(exclusive_end) = add_days_to_date(&fields.end_date, 1) else {
            return Err("Choose a valid calendar date.".into());
        };
        let start_ms = NaiveDate::parse_from_str(&fields.start_date, "%Y-%m-%d")
            .ok()
            .and_then(|day| day.and_hms_opt(0, 0, 0))
            .map(|time| time.and_utc().timestamp_millis())
            .unwrap_or_default();
        let end_ms = NaiveDate::parse_from_str(&exclusive_end, "%Y-%m-%d")
            .ok()
            .and_then(|day| day.and_hms_opt(0, 0, 0))
            .map(|time| time.and_utc().timestamp_millis())
            .unwrap_or_default();
        (fields.start_date.clone(), exclusive_end, end_ms - start_ms)
    } else {
        if fields.start_date.is_empty()
            || fields.end_date.is_empty()
            || fields.start_time.is_empty()
            || fields.end_time.is_empty()
        {
            return Err("Choose a start and end time.".into());
        }
        let error = || {
            if unambiguous {
                "This local time does not exist or occurs twice. Choose an unambiguous time."
                    .to_string()
            } else {
                "This local time does not exist. Choose another time.".to_string()
            }
        };
        let Some(start) =
            parse_local_event_time(&fields.start_date, &fields.start_time, unambiguous)
        else {
            return Err(error());
        };
        let Some(end) = parse_local_event_time(&fields.end_date, &fields.end_time, unambiguous)
        else {
            return Err(error());
        };
        (
            format!(
                "{}.000Z",
                start
                    .with_timezone(&chrono::Utc)
                    .format("%Y-%m-%dT%H:%M:%S")
            ),
            format!(
                "{}.000Z",
                end.with_timezone(&chrono::Utc).format("%Y-%m-%dT%H:%M:%S")
            ),
            end.timestamp_millis() - start.timestamp_millis(),
        )
    };
    if length_ms <= 0 {
        return Err("The event must end after it starts.".into());
    }
    if length_ms > (EVENT_MAX_DAYS as i64) * 86_400_000 {
        return Err(format!("Events can last at most {EVENT_MAX_DAYS} days."));
    }
    let attendees = parse_attendee_list(&fields.attendees)?;
    let meet_link = fields.meet_link.trim();
    if !meet_link.is_empty() {
        let valid = url::Url::parse(meet_link)
            .ok()
            .is_some_and(|url| url.scheme() == "https" && !url.host_str().unwrap_or("").is_empty());
        if !valid {
            return Err("Meeting links must start with https://.".into());
        }
    }
    if trimmed_len(&fields.location) > 300 {
        return Err("Keep the location under 300 characters.".into());
    }
    if trimmed_len(&fields.notes) > 5000 {
        return Err("Keep notes under 5000 characters.".into());
    }
    Ok(CalendarEventInput {
        title: title.to_string(),
        start,
        end,
        all_day: fields.all_day,
        account_id: (!fields.account_id.trim().is_empty())
            .then(|| fields.account_id.trim().to_string()),
        location: (!fields.location.trim().is_empty()).then(|| fields.location.trim().to_string()),
        description: (!fields.notes.trim().is_empty()).then(|| fields.notes.clone()),
        meet_link: (!meet_link.is_empty()).then(|| meet_link.to_string()),
        attendees,
        source_mail_id: fields.source_mail_id.clone(),
    })
}

pub fn event_input(fields: &EventFields) -> Result<CalendarEventInput, String> {
    event_input_with_mode(fields, false)
}

pub fn work_session_input(fields: &EventFields, busy: bool) -> Result<WorkSessionInput, String> {
    let mut session_fields = fields.clone();
    session_fields.title = "Work session".into();
    session_fields.all_day = false;
    session_fields.attendees.clear();
    session_fields.location.clear();
    session_fields.notes.clear();
    session_fields.meet_link.clear();
    let input = event_input_with_mode(&session_fields, true)?;
    Ok(WorkSessionInput {
        start: input.start,
        end: input.end,
        busy,
        time_zone: "local".into(),
    })
}

pub fn transition_work_session(
    event: &CalendarEvent,
    status: WorkSessionStatus,
    expected_revision: u32,
    now: i64,
) -> Result<CalendarEvent, String> {
    require_captured_revision(expected_revision, Some(event.revision), "Work session")?;
    let Some(session) = &event.work_session else {
        return Err("This event is not a local work session.".into());
    };
    if session.status == status {
        return Ok(event.clone());
    }
    if session.status == WorkSessionStatus::Removed {
        return Err("A removed work session cannot be changed.".into());
    }
    if session.status == WorkSessionStatus::Finished && status == WorkSessionStatus::Planned {
        return Err("A finished work session cannot be reopened.".into());
    }
    let mut next = event.clone();
    next.work_session = Some(WorkSession {
        status,
        ..session.clone()
    });
    next.revision = event.revision.saturating_add(1);
    next.updated_at = now;
    Ok(next)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvitationMethod {
    #[serde(rename = "REQUEST")]
    Request,
    #[serde(rename = "REPLY")]
    Reply,
    #[serde(rename = "CANCEL")]
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvitationResponse {
    #[serde(rename = "NEEDS-ACTION")]
    NeedsAction,
    #[serde(rename = "ACCEPTED")]
    Accepted,
    #[serde(rename = "TENTATIVE")]
    Tentative,
    #[serde(rename = "DECLINED")]
    Declined,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvitationAttendee {
    pub email: String,
    pub response: InvitationResponse,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub uid: String,
    pub sequence: u32,
    pub method: InvitationMethod,
    pub organizer: String,
    pub attendees: Vec<InvitationAttendee>,
    pub title: String,
    pub start: String,
    pub end: String,
    pub all_day: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meet_link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RsvpRequest {
    pub fingerprint: String,
    pub response: InvitationResponse,
    pub request_id: String,
    #[serde(default)]
    pub reconcile: bool,
}

pub fn invitation_fingerprint(mail: &Mail) -> String {
    sha256_hex(
        serde_json::to_string(&serde_json::json!([
            mail.id,
            mail.account_id,
            mail.remote_id,
            mail.message_id,
            mail.address,
            mail.invitation
        ]))
        .unwrap_or_default()
        .as_bytes(),
    )
}

pub fn invitation_review_token(fingerprint: &str, current: Option<&CalendarEvent>) -> String {
    sha256_hex(
        serde_json::to_string(&serde_json::json!([fingerprint, current]))
            .unwrap_or_default()
            .as_bytes(),
    )
}

pub fn invitation_response_name(response: InvitationResponse) -> &'static str {
    match response {
        InvitationResponse::Accepted => "ACCEPTED",
        InvitationResponse::Tentative => "TENTATIVE",
        InvitationResponse::Declined => "DECLINED",
        InvitationResponse::NeedsAction => "NEEDS-ACTION",
    }
}

pub fn invitation_local_response(response: InvitationResponse) -> CalendarResponse {
    match response {
        InvitationResponse::Accepted => CalendarResponse::Accepted,
        InvitationResponse::Tentative => CalendarResponse::Tentative,
        InvitationResponse::Declined => CalendarResponse::Declined,
        InvitationResponse::NeedsAction => CalendarResponse::NeedsAction,
    }
}

pub fn validate_rsvp_request(request: &RsvpRequest) -> Result<(), String> {
    if request.fingerprint.len() != 64
        || !request.fingerprint.chars().all(|ch| ch.is_ascii_hexdigit())
    {
        return Err("Invitation identity unavailable. Reopen the email before responding.".into());
    }
    if request.request_id.trim().is_empty() || request.request_id.chars().count() > 100 {
        return Err("Calendar request identity is invalid.".into());
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarOperation {
    pub id: String,
    pub account_id: String,
    pub event_id: String,
    pub revision: u32,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft_id: Option<String>,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response: Option<CalendarResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<CalendarEvent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_mail_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailabilitySettings {
    pub days: Vec<u8>,
    pub start: String,
    pub end: String,
    pub duration_minutes: u32,
    pub buffer_minutes: u32,
    pub time_zone: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BusyPeriod {
    pub start: String,
    pub end: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BusySelection {
    pub account_id: String,
    pub calendar_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarOffer {
    pub id: String,
    pub account_id: String,
    pub source_mail_id: String,
    pub source_fingerprint: String,
    pub recipient: String,
    pub settings: AvailabilitySettings,
    pub from: String,
    pub to: String,
    pub google: Vec<BusySelection>,
    pub slots: Vec<BusyPeriod>,
    pub input: String,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<Vec<usize>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub booking: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferSourceInfo {
    pub fingerprint: String,
    pub recipient: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferCheckInput {
    pub id: String,
    pub source_mail_id: String,
    pub fingerprint: String,
    pub first_day: String,
    pub last_day: String,
    pub google: Vec<BusySelection>,
}

pub fn offered_time(slot: &BusyPeriod, time_zone: &str) -> String {
    let Ok(zone) = time_zone.parse::<chrono_tz::Tz>() else {
        return format!("{} to {} ({time_zone})", slot.start, slot.end);
    };
    let endpoint = |value: &str| {
        chrono::DateTime::parse_from_rfc3339(value)
            .map(|instant| {
                instant
                    .with_timezone(&zone)
                    .format("%a, %b %-d, %Y, %I:%M %p UTC%:z")
                    .to_string()
            })
            .unwrap_or_else(|_| value.to_string())
    };
    format!(
        "{} to {} ({time_zone})",
        endpoint(&slot.start),
        endpoint(&slot.end)
    )
}

pub fn zoned_day_start_ms(day: &str, time_zone: &str) -> Result<i64, String> {
    let date = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map_err(|_| "Choose valid calendar dates.".to_string())?;
    let zone: chrono_tz::Tz = time_zone
        .parse()
        .map_err(|_| "Enter a valid IANA time zone.".to_string())?;
    let midnight = date
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| "This calendar date does not exist in the chosen time zone.".to_string())?;
    match zone.from_local_datetime(&midnight) {
        chrono::LocalResult::Single(value) => Ok(value.timestamp_millis()),
        _ => Err("This calendar date does not exist unambiguously in the chosen time zone.".into()),
    }
}

fn valid_clock_time(value: &str) -> bool {
    chrono::NaiveTime::parse_from_str(value, "%H:%M").is_ok()
}

pub fn validate_availability_settings(settings: &AvailabilitySettings) -> Result<(), String> {
    if settings.days.is_empty()
        || settings.days.len() > 7
        || settings.days.iter().any(|day| *day > 6)
        || settings.days.iter().collect::<HashSet<_>>().len() != settings.days.len()
    {
        return Err("Choose at least one distinct weekday.".into());
    }
    if !valid_clock_time(&settings.start)
        || !valid_clock_time(&settings.end)
        || settings.start >= settings.end
    {
        return Err("Working hours must end after they start on the same day.".into());
    }
    if !(5..=480).contains(&settings.duration_minutes) {
        return Err("Meeting length must be between 5 and 480 minutes.".into());
    }
    if settings.buffer_minutes > 120 {
        return Err("Buffer must be at most 120 minutes.".into());
    }
    if settings.time_zone.trim().is_empty()
        || settings.time_zone.chars().count() > 100
        || !settings
            .time_zone
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic())
        || !settings
            .time_zone
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '+' | '/' | '-'))
    {
        return Err("Enter a valid IANA time zone.".into());
    }
    Ok(())
}

pub fn validate_offer_selection(offer: &CalendarOffer, selected: &[usize]) -> Result<(), String> {
    if selected.is_empty() || selected.len() > 10 {
        return Err("Choose between one and ten offered times.".into());
    }
    if selected.iter().collect::<HashSet<_>>().len() != selected.len()
        || selected.iter().any(|index| *index >= offer.slots.len())
    {
        return Err("Choose valid distinct offered times.".into());
    }
    if offer.draft_id.is_some() {
        return Err("This offer already has a prepared reply draft.".into());
    }
    Ok(())
}

/// Compute bounded UTC availability slots in the selected IANA zone.
pub fn available_slots(
    settings: &AvailabilitySettings,
    from_ms: i64,
    to_ms: i64,
    busy: &[BusyPeriod],
) -> Result<Vec<BusyPeriod>, String> {
    validate_availability_settings(settings)?;
    let zone: chrono_tz::Tz = settings
        .time_zone
        .parse()
        .map_err(|_| "Enter a valid IANA time zone.".to_string())?;
    if to_ms <= from_ms || to_ms - from_ms > 32 * 86_400_000 {
        return Err("Choose a range of at most 31 local dates.".into());
    }
    if busy.len() > 10_000 {
        return Err("Too many busy periods.".into());
    }
    let buffer = i64::from(settings.buffer_minutes) * 60_000;
    let mut busy_ms = Vec::new();
    for period in busy {
        let start = chrono::DateTime::parse_from_rfc3339(&period.start)
            .map_err(|_| "A busy period must use a valid instant.".to_string())?
            .timestamp_millis();
        let end = chrono::DateTime::parse_from_rfc3339(&period.end)
            .map_err(|_| "A busy period must use a valid instant.".to_string())?
            .timestamp_millis();
        if end <= start {
            return Err("A busy period must end after it starts.".into());
        }
        busy_ms.push((start - buffer, end + buffer));
    }
    let local_date = |at: i64| {
        chrono::DateTime::from_timestamp_millis(at)
            .unwrap_or_default()
            .with_timezone(&zone)
            .date_naive()
    };
    let first_day = local_date(from_ms);
    let last_day = local_date(to_ms - 1);
    if (last_day - first_day).num_days() > 30 {
        return Err("Choose a range of at most 31 local dates.".into());
    }
    let resolve = |date: chrono::NaiveDate, minutes: i64| {
        let naive = date.and_hms_opt(0, 0, 0)? + chrono::Duration::milliseconds(minutes * 60_000);
        match zone.from_local_datetime(&naive) {
            chrono::LocalResult::Single(at) => Some((naive, at.timestamp_millis())),
            _ => None,
        }
    };
    let parse_minutes = |value: &str| -> i64 {
        value[..2].parse::<i64>().unwrap_or(0) * 60 + value[3..5].parse::<i64>().unwrap_or(0)
    };
    let duration = i64::from(settings.duration_minutes) * 60_000;
    let open_minutes = parse_minutes(&settings.start);
    let close_minutes = parse_minutes(&settings.end);
    let iso = |at: i64| {
        chrono::DateTime::from_timestamp_millis(at)
            .unwrap_or_default()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string()
    };
    let mut slots = Vec::new();
    for offset in 0..=(last_day - first_day).num_days() {
        let date = first_day + chrono::Duration::days(offset);
        if !settings
            .days
            .contains(&(date.weekday().num_days_from_sunday() as u8))
        {
            continue;
        }
        let Some((_, open)) = resolve(date, open_minutes) else {
            continue;
        };
        let Some((close_naive, close)) = resolve(date, close_minutes) else {
            continue;
        };
        if close <= from_ms || open >= to_ms {
            continue;
        }
        let mut wall =
            date.and_hms_opt(0, 0, 0).unwrap_or_default() + chrono::Duration::minutes(open_minutes);
        while wall + chrono::Duration::milliseconds(duration) <= close_naive && slots.len() < 200 {
            let end_wall = wall + chrono::Duration::milliseconds(duration);
            let start_at = match zone.from_local_datetime(&wall) {
                chrono::LocalResult::Single(at) => Some(at.timestamp_millis()),
                _ => None,
            };
            let end_at = match zone.from_local_datetime(&end_wall) {
                chrono::LocalResult::Single(at) => Some(at.timestamp_millis()),
                _ => None,
            };
            if let (Some(start), Some(end)) = (start_at, end_at)
                && end - start == duration
                && start >= from_ms
                && end <= to_ms
                && !busy_ms
                    .iter()
                    .any(|(busy_start, busy_end)| start < *busy_end && end > *busy_start)
            {
                slots.push(BusyPeriod {
                    start: iso(start),
                    end: iso(end),
                });
            }
            wall = end_wall;
        }
        if slots.len() == 200 {
            break;
        }
    }
    Ok(slots)
}

pub const MAX_SAVED_CONTACTS_PER_ACCOUNT: usize = 1000;
pub const MAX_RECENT_RECIPIENTS_PER_ACCOUNT: usize = 200;

pub fn valid_contact_input(name: &str, email: &str) -> bool {
    valid_contact_name(name.trim()) && valid_email(email.trim())
}

pub fn validate_contact_fields(name: &str, email: &str) -> Result<(String, String), String> {
    let name = name.trim();
    let email = email.trim();
    if name.is_empty() || !valid_contact_name(name) {
        return Err("Enter a valid single-line name.".into());
    }
    if !valid_email(email) {
        return Err("Enter a valid address.".into());
    }
    Ok((name.to_string(), email.to_string()))
}

pub fn reject_duplicate_contact(
    contacts: &[SavedContact],
    account_id: &str,
    email: &str,
    except_id: Option<&str>,
) -> Result<(), String> {
    if contacts.iter().any(|contact| {
        Some(contact.id.as_str()) != except_id
            && contact.account_id == account_id
            && contact.email.eq_ignore_ascii_case(email)
    }) {
        return Err("This account already has a contact with that address.".into());
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContactImportApplyPlan {
    pub preview: ContactImportPreview,
    pub additions: Vec<ContactImportSample>,
    pub renames: Vec<ContactNameChange>,
}

pub fn plan_contact_import_apply(
    content: &str,
    format: ContactImportFormat,
    account_id: &str,
    existing: &[SavedContact],
    update_names: bool,
    expected_revision: &str,
) -> Result<ContactImportApplyPlan, String> {
    let parsed = parse_contact_import(content, format)?;
    let existing_account: Vec<SavedContact> = existing
        .iter()
        .filter(|contact| contact.account_id == account_id)
        .cloned()
        .collect();
    let revision = contact_revision(&existing_account);
    if expected_revision != revision {
        return Err("Contacts changed since this preview. Preview the file again.".into());
    }
    let preview = preview_contact_import(content, format, account_id, existing, update_names)?;
    let by_address: HashMap<String, SavedContact> = existing_account
        .iter()
        .map(|contact| (contact.email.to_lowercase(), contact.clone()))
        .collect();
    let mut additions = Vec::new();
    let mut renames = Vec::new();
    for entry in &parsed.contacts {
        if let Some(saved) = by_address.get(&entry.email.to_lowercase()) {
            if update_names && !entry.name.is_empty() && entry.name != saved.name {
                renames.push(ContactNameChange {
                    email: saved.email.clone(),
                    name: entry.name.clone(),
                    previous_name: saved.name.clone(),
                });
            }
        } else {
            additions.push(ContactImportSample {
                name: entry.name.clone(),
                email: entry.email.clone(),
            });
        }
    }
    if existing_account.len() + additions.len() > MAX_SAVED_CONTACTS_PER_ACCOUNT {
        return Err("This import exceeds the 1000-contact limit for this account. Choose a smaller export or remove contacts first.".into());
    }
    Ok(ContactImportApplyPlan {
        preview,
        additions,
        renames,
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
    fn test_commitment() -> Commitment {
        Commitment {
            id: "c1".into(),
            account_id: "a1".into(),
            source_mail_id: "m1".into(),
            text: "Reply".into(),
            reason: "Because".into(),
            status: CommitmentStatus::NeedsReply,
            due_at: None,
            due_date: None,
            follow_up_at: None,
            evidence_mail_ids: vec!["m1".into()],
            project_id: None,
            revision: 2,
            updated_at: 10,
            history: Vec::new(),
            source_unavailable: None,
        }
    }

    fn test_event() -> CalendarEvent {
        CalendarEvent {
            id: "e1".into(),
            source: CalendarEventSource::Local,
            title: "Session".into(),
            start: "2026-03-10T09:00:00+00:00".into(),
            end: "2026-03-10T10:00:00+00:00".into(),
            all_day: false,
            account_id: None,
            location: None,
            description: None,
            meet_link: None,
            attendees: Vec::new(),
            source_mail_id: None,
            remote_id: None,
            calendar_id: Some("local".into()),
            calendar_name: Some("Local".into()),
            color: None,
            html_link: None,
            my_response: None,
            uid: None,
            sequence: None,
            organizer: None,
            cancelled: None,
            revision: 1,
            updated_at: 1,
            work_session: Some(WorkSession {
                commitment_id: "c1".into(),
                busy: true,
                status: WorkSessionStatus::Planned,
                creation_input: "test".into(),
            }),
        }
    }

    #[test]
    fn mutation_lifecycle_prioritizes_review_safe_states() {
        assert_eq!(
            workspace_mutation_block(false, true, true, true),
            Some(WorkspaceMutationBlock::Unloaded)
        );
        assert_eq!(
            workspace_mutation_block(true, true, true, false),
            Some(WorkspaceMutationBlock::Stale)
        );
        assert_eq!(
            workspace_mutation_block(true, false, true, true),
            Some(WorkspaceMutationBlock::Pending)
        );
        assert_eq!(
            workspace_mutation_block(true, false, false, true),
            Some(WorkspaceMutationBlock::ReviewRequired)
        );
        assert_eq!(workspace_mutation_block(true, false, false, false), None);
        assert_eq!(
            classify_workspace_write_status(Some(409), true),
            WorkspaceWriteOutcome::ProvenRejected
        );
        assert_eq!(
            classify_workspace_write_status(Some(409), false),
            WorkspaceWriteOutcome::Unknown
        );
        assert_eq!(
            classify_workspace_write_status(None, true),
            WorkspaceWriteOutcome::Unknown
        );
    }

    #[test]
    fn commitment_patch_checks_revision_normalizes_deadline_and_records_history() {
        let current = test_commitment();
        let patched = apply_commitment_patch(
            &current,
            CommitmentPatch {
                expected_revision: Some(2),
                status: Some(CommitmentStatus::Waiting),
                due_date: Some(Some("2026-03-11".into())),
                project_id: Some(Some("p1".into())),
                ..Default::default()
            },
            99,
        )
        .unwrap();
        assert_eq!(patched.revision, 3);
        assert_eq!(patched.updated_at, 99);
        assert_eq!(patched.due_date.as_deref(), Some("2026-03-11"));
        assert!(patched.due_at.is_some());
        assert_eq!(patched.project_id.as_deref(), Some("p1"));
        assert_eq!(patched.history.len(), 1);
        assert!(
            apply_commitment_patch(
                &current,
                CommitmentPatch {
                    expected_revision: Some(1),
                    ..Default::default()
                },
                99,
            )
            .unwrap_err()
            .contains("changed")
        );
        assert!(
            apply_commitment_patch(
                &current,
                CommitmentPatch {
                    due_date: Some(Some("2026-02-31".into())),
                    ..Default::default()
                },
                99,
            )
            .is_err()
        );
    }

    #[test]
    fn project_validation_requires_exact_cross_account_confirmation_and_project_sources() {
        assert!(
            validate_project_input(
                "Project",
                &["m1".into()],
                &["a1".into(), "a2".into()],
                Some(&["a2".into(), "a1".into()]),
                false,
            )
            .unwrap()
        );
        assert!(
            validate_project_input(
                "Project",
                &["m1".into()],
                &["a1".into(), "a2".into()],
                Some(&["a1".into()]),
                false,
            )
            .unwrap_err()
            .contains("exact account set")
        );
        assert!(
            validate_project_decision("Agreed", &["m2".into()], &["m1".into()])
                .unwrap_err()
                .contains("project sources")
        );
    }

    #[test]
    fn proposal_assessment_requires_digest_scope_account_source_and_mcp_state() {
        let proposal = AgentProposal {
            id: "p".into(),
            agent_id: "agent".into(),
            account_id: "a1".into(),
            action: AgentAction::Archive,
            payload: AgentProposalPayload::Mail {
                mail_id: "m1".into(),
            },
            source_mail_id: Some("m1".into()),
            source_fingerprint: Some("f".repeat(64)),
            source_changed: Some(false),
            origin: Some("mcp".into()),
            digest: "d".repeat(64),
            created_at: 1,
            status: AgentProposalStatus::Pending,
            receipt: None,
        };
        let grant = AgentGrant {
            id: "agent".into(),
            name: "Agent".into(),
            account_ids: vec!["a1".into()],
            tools: vec![AgentTool::ArchiveEmail],
            token: "token".into(),
            created_at: 1,
        };
        let ok = assess_agent_proposal_approval(
            &proposal,
            &proposal.digest,
            AgentApprovalContext {
                grant: Some(&grant),
                account_exists: true,
                source_exists: true,
                current_source_fingerprint: proposal.source_fingerprint.as_deref(),
                mcp_enabled: true,
                agent_provider_key_exists: false,
            },
        );
        assert!(ok.can_approve(), "{:?}", ok.blockers);
        let bad = assess_agent_proposal_approval(
            &proposal,
            "stale",
            AgentApprovalContext {
                grant: Some(&grant),
                account_exists: true,
                source_exists: true,
                current_source_fingerprint: Some("changed"),
                mcp_enabled: false,
                agent_provider_key_exists: false,
            },
        );
        assert!(bad.blockers.contains(&AgentApprovalBlocker::DigestMismatch));
        assert!(bad.blockers.contains(&AgentApprovalBlocker::SourceChanged));
        assert!(bad.blockers.contains(&AgentApprovalBlocker::McpDisabled));
    }
    #[test]
    fn calendar_projection_includes_commitment_states_and_events_in_order() {
        let mut undated = test_commitment();
        undated.id = "undated".into();
        let mut deadline = test_commitment();
        deadline.id = "deadline".into();
        deadline.due_date = Some("2026-03-10".into());
        deadline.due_at = Some(1_773_144_000_000);
        let commitments = [undated, deadline];
        let events = [test_event()];
        let entries = calendar_entries(&commitments, &[], 0, &events, None);
        assert!(
            entries
                .iter()
                .any(|entry| entry.kind == CalendarEntryKind::NoDeadline)
        );
        assert!(
            entries
                .iter()
                .any(|entry| entry.kind == CalendarEntryKind::Deadline)
        );
        assert!(
            entries
                .iter()
                .any(|entry| entry.kind == CalendarEntryKind::Event)
        );
        let mut sorted = entries.clone();
        sorted.sort_by(|a, b| {
            a.day
                .cmp(&b.day)
                .then(a.at.unwrap_or(0).cmp(&b.at.unwrap_or(0)))
                .then(a.id().cmp(b.id()))
        });
        assert_eq!(entries, sorted);
        let mut removed = test_event();
        removed.work_session.as_mut().unwrap().status = WorkSessionStatus::Removed;
        assert!(
            !calendar_entries(&[], &[], 0, &[removed], None)
                .iter()
                .any(|entry| entry.kind == CalendarEntryKind::Event)
        );
    }

    #[test]
    fn event_and_work_session_validation_match_local_time_contracts() {
        let fields = EventFields {
            title: "Offsite".into(),
            all_day: true,
            start_date: "2026-03-10".into(),
            end_date: "2026-03-11".into(),
            ..Default::default()
        };
        let input = event_input(&fields).unwrap();
        assert_eq!(input.start, "2026-03-10");
        assert_eq!(input.end, "2026-03-12");
        assert!(input.all_day);
        assert_eq!(strip_reply_prefixes("Re: FW[2]: Keep Case"), "Keep Case");
        let timed = EventFields {
            title: "Block".into(),
            start_date: "2026-03-10".into(),
            start_time: "09:00".into(),
            end_date: "2026-03-10".into(),
            end_time: "10:00".into(),
            attendees: "Ada <ada@example.com>, bob@example.com, ada@example.com".into(),
            meet_link: "https://meet.example.com/x".into(),
            ..Default::default()
        };
        let input = event_input(&timed).unwrap();
        assert_eq!(input.attendees, vec!["ada@example.com", "bob@example.com"]);
        assert!(work_session_input(&timed, true).is_ok());
        let reversed = EventFields {
            end_time: "08:00".into(),
            ..timed.clone()
        };
        assert!(event_input(&reversed).unwrap_err().contains("end after"));
        assert!(parse_attendee_list("not-an-address").is_err());

        let moved = move_event_start(&timed, "2026-03-11", "10:00");
        assert_eq!(moved.end_date, "2026-03-11");
        assert_eq!(moved.end_time, "11:00");
        let moved_day = move_event_start(&fields, "2026-03-12", "09:00");
        assert_eq!(moved_day.end_date, "2026-03-13");
        assert_eq!(
            step_date_input_value("2026-03-10", 9, 1).as_deref(),
            Some("2026-03-11")
        );
        assert_eq!(
            step_date_input_value("2026-03-31", 6, 1).as_deref(),
            Some("2026-04-30")
        );
        assert_eq!(
            step_date_input_value("2026-01-31", 6, 1).as_deref(),
            Some("2026-02-28")
        );
        assert_eq!(
            step_time_input_value("09:59", 4, 1).as_deref(),
            Some("09:00")
        );
        assert_eq!(
            step_time_input_value("23:30", 1, 1).as_deref(),
            Some("00:30")
        );
        assert!(step_date_input_value("1969-12-31", 1, 1).is_none());
        assert_eq!(
            step_datetime_input_value("2026-03-10T09:30", 9, 1, "2026-03-01T00:00").as_deref(),
            Some("2026-03-11T09:30")
        );
        assert_eq!(
            step_datetime_input_value("2026-03-10T09:59", 15, 1, "2026-03-01T00:00").as_deref(),
            Some("2026-03-10T09:00")
        );
        assert_eq!(
            step_datetime_input_value("2026-03-10T09:00", 9, -1, "2026-03-10T09:00").as_deref(),
            Some("2026-03-10T09:00")
        );
    }

    #[test]
    fn work_session_transitions_are_revision_checked_and_one_way() {
        let event = test_event();
        let finished = transition_work_session(&event, WorkSessionStatus::Finished, 1, 50).unwrap();
        assert_eq!(finished.revision, 2);
        assert_eq!(
            finished.work_session.as_ref().unwrap().status,
            WorkSessionStatus::Finished
        );
        assert!(
            transition_work_session(&event, WorkSessionStatus::Finished, 2, 50)
                .unwrap_err()
                .contains("changed")
        );
        assert!(
            transition_work_session(&finished, WorkSessionStatus::Planned, 2, 60)
                .unwrap_err()
                .contains("reopened")
        );
        assert!(transition_work_session(&finished, WorkSessionStatus::Removed, 2, 60).is_ok());
    }

    #[test]
    fn rsvp_offer_and_availability_models_validate_safety_bounds() {
        let good = RsvpRequest {
            fingerprint: "a".repeat(64),
            response: InvitationResponse::Accepted,
            request_id: "req".into(),
            reconcile: true,
        };
        assert!(validate_rsvp_request(&good).is_ok());
        assert!(
            validate_rsvp_request(&RsvpRequest {
                fingerprint: "bad".into(),
                ..good.clone()
            })
            .is_err()
        );
        let settings = AvailabilitySettings {
            days: vec![1, 2, 3, 4, 5],
            start: "09:00".into(),
            end: "17:00".into(),
            duration_minutes: 30,
            buffer_minutes: 15,
            time_zone: "UTC".into(),
        };
        assert!(validate_availability_settings(&settings).is_ok());
        assert!(
            validate_availability_settings(&AvailabilitySettings {
                days: vec![1, 1],
                ..settings.clone()
            })
            .is_err()
        );
        let offer = CalendarOffer {
            id: "o".into(),
            account_id: "a".into(),
            source_mail_id: "m".into(),
            source_fingerprint: "f".into(),
            recipient: "r@example.com".into(),
            settings,
            from: "2026-03-09".into(),
            to: "2026-03-10".into(),
            google: Vec::new(),
            slots: vec![BusyPeriod {
                start: "2026-03-09T09:00:00Z".into(),
                end: "2026-03-09T09:30:00Z".into(),
            }],
            input: "offer".into(),
            created_at: 1,
            selected: None,
            draft_id: None,
            booking: None,
        };
        assert!(validate_offer_selection(&offer, &[0]).is_ok());
        assert!(validate_offer_selection(&offer, &[1]).is_err());
        assert!(
            validate_offer_selection(
                &CalendarOffer {
                    draft_id: Some("d".into()),
                    ..offer.clone()
                },
                &[0]
            )
            .is_err()
        );
        let parse = |value: &str| {
            chrono::DateTime::parse_from_rfc3339(value)
                .unwrap()
                .timestamp_millis()
        };
        let slots = available_slots(
            &offer.settings,
            parse("2026-03-09T00:00:00Z"),
            parse("2026-03-10T00:00:00Z"),
            &[BusyPeriod {
                start: "2026-03-09T09:00:00Z".into(),
                end: "2026-03-09T09:30:00Z".into(),
            }],
        )
        .unwrap();
        assert_eq!(slots.len(), 14);
        assert!(slots[0].start.starts_with("2026-03-09T10:00:00"));
        assert!(available_slots(&offer.settings, 1, 0, &[]).is_err());
        let berlin = AvailabilitySettings {
            time_zone: "Europe/Berlin".into(),
            ..offer.settings.clone()
        };
        let berlin_slots = available_slots(
            &berlin,
            parse("2026-03-29T00:00:00Z"),
            parse("2026-03-31T00:00:00Z"),
            &[],
        )
        .unwrap();
        assert!(!berlin_slots.is_empty());
        assert!(berlin_slots.iter().all(|slot| {
            let start = parse(&slot.start);
            let end = parse(&slot.end);
            end - start == 30 * 60_000
        }));
        assert!(
            available_slots(
                &AvailabilitySettings {
                    time_zone: "Invalid/Zone".into(),
                    ..offer.settings.clone()
                },
                parse("2026-03-09T00:00:00Z"),
                parse("2026-03-10T00:00:00Z"),
                &[],
            )
            .is_err()
        );
    }

    #[test]
    fn contact_import_apply_plan_checks_revision_cap_and_rename_set() {
        let existing = vec![SavedContact {
            kind: SavedContactKind::Saved,
            id: "c".into(),
            account_id: "a".into(),
            name: "Old".into(),
            email: "old@example.com".into(),
            updated_at: 1,
        }];
        let revision = contact_revision(&existing);
        let plan = plan_contact_import_apply(
            "Name,Email
New Name,old@example.com
New,new@example.com
",
            ContactImportFormat::Csv,
            "a",
            &existing,
            true,
            &revision,
        )
        .unwrap();
        assert_eq!(plan.additions.len(), 1);
        assert_eq!(plan.renames.len(), 1);
        assert_eq!(plan.preview.added, 1);
        assert!(
            plan_contact_import_apply(
                "Name,Email
New,new@example.com
",
                ContactImportFormat::Csv,
                "a",
                &existing,
                true,
                "stale",
            )
            .unwrap_err()
            .contains("Preview the file again")
        );
        assert!(reject_duplicate_contact(&existing, "a", "OLD@example.com", None).is_err());
        assert!(validate_contact_fields("Ada", "ada@example.com").is_ok());
    }
}

#[cfg(test)]
mod google_calendar_scope_tests {
    use super::*;

    #[test]
    fn google_calendar_scope_checks_match_original_grant_rules() {
        let event_scope = GOOGLE_CALENDAR_EVENT_SCOPES.join(" ");
        assert!(google_calendar_access(Some(&format!(
            "https://www.googleapis.com/auth/gmail.modify {event_scope}"
        ))));
        assert!(!google_calendar_access(Some(
            "https://www.googleapis.com/auth/calendar.events"
        )));
        assert!(!google_calendar_access(None));
        assert!(google_freebusy_access(Some(
            "https://www.googleapis.com/auth/calendar.readonly"
        )));
        assert!(google_freebusy_access(Some(GOOGLE_CALENDAR_FREEBUSY_SCOPE)));
        assert!(!google_freebusy_access(Some(&event_scope)));
    }
}
