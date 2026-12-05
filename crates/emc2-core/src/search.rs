use chrono::NaiveDate;
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashSet;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

use crate::types::{Account, Draft, DraftSummary, Mail, MailSummary};

const SEARCH_ERROR: &str = "Invalid search. Check quotes, fields, and dates.";

#[derive(Debug, Clone, PartialEq, Eq)]
struct SearchDocument {
    canonical: Vec<String>,
    folded: Vec<String>,
}

fn non_ascii(value: &str) -> bool {
    !value.is_ascii()
}

fn canonical(value: &str) -> String {
    let lower = value.to_lowercase();
    let normalized: String = if non_ascii(&lower) {
        lower.nfc().collect()
    } else {
        lower
    };
    normalized.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fold_latin(value: &str) -> String {
    if !non_ascii(value) {
        return value.to_string();
    }
    static LATIN_MARKS: OnceLock<Regex> = OnceLock::new();
    let marks = LATIN_MARKS.get_or_init(|| Regex::new(r"(\p{Script=Latin})\p{M}+").unwrap());
    let decomposed: String = value.nfd().collect();
    let folded = marks.replace_all(&decomposed, "$1");
    folded.nfc().collect()
}

#[derive(Debug, Clone)]
struct SearchMail<'a> {
    account_id: &'a str,
    sender: &'a str,
    address: &'a str,
    to: &'a str,
    cc: &'a str,
    subject: &'a str,
    preview: &'a str,
    body: &'a str,
    date: i64,
    unread: bool,
    pinned: bool,
}

impl<'a> From<&'a Mail> for SearchMail<'a> {
    fn from(mail: &'a Mail) -> Self {
        Self {
            account_id: &mail.account_id,
            sender: &mail.sender,
            address: &mail.address,
            to: &mail.to,
            cc: mail.cc.as_deref().unwrap_or(""),
            subject: &mail.subject,
            preview: &mail.preview,
            body: &mail.body,
            date: mail.date,
            unread: mail.unread,
            pinned: mail.pinned == Some(true),
        }
    }
}

impl<'a> From<&'a MailSummary> for SearchMail<'a> {
    fn from(mail: &'a MailSummary) -> Self {
        Self {
            account_id: &mail.account_id,
            sender: &mail.sender,
            address: &mail.address,
            to: &mail.to,
            cc: mail.cc.as_deref().unwrap_or(""),
            subject: &mail.subject,
            preview: &mail.preview,
            body: "",
            date: mail.date,
            unread: mail.unread,
            pinned: mail.pinned == Some(true),
        }
    }
}

fn index_raw(raw: [&str; 7]) -> SearchDocument {
    let canonical: Vec<String> = raw.iter().map(|value| canonical(value)).collect();
    let folded = canonical.iter().map(|value| fold_latin(value)).collect();
    SearchDocument { canonical, folded }
}

fn index_mail(mail: &SearchMail<'_>) -> SearchDocument {
    index_raw([
        mail.sender,
        mail.address,
        mail.to,
        mail.cc,
        mail.subject,
        mail.preview,
        mail.body,
    ])
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    text: String,
    phrase: bool,
}

fn tokenize(query: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quoted = false;
    let mut phrase = false;
    let mut active = false;
    for ch in query.chars() {
        if ch == '"' {
            quoted = !quoted;
            phrase = true;
            active = true;
        } else if ch.is_whitespace() && !quoted {
            if active {
                tokens.push(Token {
                    text: std::mem::take(&mut token),
                    phrase,
                });
            }
            phrase = false;
            active = false;
        } else {
            token.push(ch);
            active = true;
        }
    }
    if quoted {
        return None;
    }
    if active {
        tokens.push(Token {
            text: token,
            phrase,
        });
    }
    Some(tokens)
}

fn one_typo(needle: &str, word: &str) -> bool {
    let a: Vec<char> = needle.chars().collect();
    let b: Vec<char> = word.chars().collect();
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let mut i = 0usize;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1
    }
    if i == a.len() && i == b.len() {
        return true;
    }
    if a.len() == b.len() {
        a[i + 1..] == b[i + 1..]
            || (i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..])
    } else if a.len() > b.len() {
        i < a.len() && a[i + 1..] == b[i..]
    } else {
        i < b.len() && a[i..] == b[i + 1..]
    }
}

fn date_value(value: &str) -> Option<i64> {
    static DATE: OnceLock<Regex> = OnceLock::new();
    let shape = DATE.get_or_init(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap());
    if !shape.is_match(value) {
        return None;
    }
    let mut parts = value.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    Some(
        NaiveDate::from_ymd_opt(year, month, day)?
            .and_hms_opt(0, 0, 0)?
            .and_utc()
            .timestamp_millis(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IsState {
    Read,
    Unread,
    Pinned,
}

#[derive(Debug, Clone, PartialEq)]
enum Term {
    Is {
        state: IsState,
        negative: bool,
    },
    Date {
        before: bool,
        at: i64,
        negative: bool,
    },
    Account {
        ids: HashSet<String>,
        negative: bool,
    },
    Text {
        indexes: Vec<usize>,
        needle: String,
        exact: bool,
        fuzzy: bool,
        negative: bool,
    },
}

impl Term {
    fn evaluate(&self, mail: &SearchMail<'_>, document: &SearchDocument) -> bool {
        match self {
            Self::Is { state, negative } => {
                let value = match state {
                    IsState::Read => !mail.unread,
                    IsState::Unread => mail.unread,
                    IsState::Pinned => mail.pinned,
                };
                value != *negative
            }
            Self::Date {
                before,
                at,
                negative,
            } => {
                let value = if *before {
                    mail.date < *at
                } else {
                    mail.date >= *at
                };
                value != *negative
            }
            Self::Account { ids, negative } => ids.contains(mail.account_id) != *negative,
            Self::Text {
                indexes,
                needle,
                exact,
                fuzzy,
                negative,
            } => {
                let value = indexes.iter().any(|index| {
                    let source = if *exact {
                        &document.canonical[*index]
                    } else {
                        &document.folded[*index]
                    };
                    if source.contains(needle) {
                        return true;
                    }
                    if *fuzzy {
                        static WORDS: OnceLock<Regex> = OnceLock::new();
                        let words = WORDS.get_or_init(|| Regex::new(r"[\p{L}\p{M}]+").unwrap());
                        for word in words.find_iter(source) {
                            if word.as_str().chars().count() >= 4 && one_typo(needle, word.as_str())
                            {
                                return true;
                            }
                        }
                    }
                    false
                });
                value != *negative
            }
        }
    }

    fn body_dependent(&self) -> bool {
        matches!(self, Self::Text { indexes, .. } if indexes.contains(&6))
    }

    fn evaluate_summary(&self, mail: &SearchMail<'_>, document: &SearchDocument) -> Option<bool> {
        if !self.body_dependent() {
            return Some(self.evaluate(mail, document));
        }
        // A header hit proves a positive plain term (or rejects its exclusion);
        // a header miss cannot rule out a body hit.
        match self {
            Self::Text { negative, .. } => {
                let mut positive = self.clone();
                if let Term::Text { negative: neg, .. } = &mut positive {
                    *neg = false
                }
                let hit = positive.evaluate(mail, document);
                if hit { Some(!*negative) } else { None }
            }
            _ => unreachable!(),
        }
    }
}

fn invalid() -> CompiledMailSearch {
    CompiledMailSearch {
        terms: Vec::new(),
        error: Some(SEARCH_ERROR.into()),
        typo_eligible: false,
        allows_drafts: false,
        needs_document: false,
    }
}

/// A compiled cached-mail search. `matches_summary` returns `None` when the
/// body must be opened to decide the row.
#[derive(Debug, Clone)]
pub struct CompiledMailSearch {
    terms: Vec<Term>,
    error: Option<String>,
    typo_eligible: bool,
    allows_drafts: bool,
    needs_document: bool,
}

impl CompiledMailSearch {
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn typo_eligible(&self) -> bool {
        self.typo_eligible
    }

    pub fn matches(&self, mail: &Mail) -> bool {
        if self.error.is_some() {
            return false;
        }
        let mail = SearchMail::from(mail);
        let empty = SearchDocument {
            canonical: Vec::new(),
            folded: Vec::new(),
        };
        let document = if self.needs_document {
            index_mail(&mail)
        } else {
            empty
        };
        self.terms
            .iter()
            .all(|term| term.evaluate(&mail, &document))
    }

    pub fn matches_summary(&self, mail: &MailSummary) -> Option<bool> {
        if self.error.is_some() {
            return Some(false);
        }
        let mail = SearchMail::from(mail);
        let empty = SearchDocument {
            canonical: Vec::new(),
            folded: Vec::new(),
        };
        let document = if self.needs_document {
            index_mail(&mail)
        } else {
            empty
        };
        let mut unknown = false;
        for term in &self.terms {
            match term.evaluate_summary(&mail, &document) {
                Some(false) => return Some(false),
                None => unknown = true,
                Some(true) => {}
            }
        }
        if unknown { None } else { Some(true) }
    }

    pub fn matches_draft(&self, draft: &Draft, account: &Account) -> bool {
        if self.error.is_some() || !self.allows_drafts || draft.account_id != account.id {
            return false;
        }
        let to = draft.to.join(", ");
        let cc = draft
            .cc
            .as_ref()
            .map(|items| items.join(", "))
            .unwrap_or_default();
        let mail = SearchMail {
            account_id: &draft.account_id,
            sender: account.name.as_deref().unwrap_or(""),
            address: &account.email,
            to: &to,
            cc: &cc,
            subject: &draft.subject,
            preview: "",
            body: &draft.body,
            date: draft.updated_at,
            unread: false,
            pinned: false,
        };
        let empty = SearchDocument {
            canonical: Vec::new(),
            folded: Vec::new(),
        };
        let document = if self.needs_document {
            index_mail(&mail)
        } else {
            empty
        };
        self.terms
            .iter()
            .all(|term| term.evaluate(&mail, &document))
    }
}

fn field_set(prefix: &str) -> bool {
    matches!(
        prefix,
        "from" | "to" | "subject" | "body" | "account" | "is" | "before" | "after"
    )
}

pub fn compile_mail_search(query: &str, accounts: &[Account], typos: bool) -> CompiledMailSearch {
    let Some(tokens) = tokenize(query) else {
        return invalid();
    };
    let mut terms = Vec::new();
    let mut needs_document = false;
    let mut allows_drafts = true;
    let mut typo_eligible = false;
    static LETTERS: OnceLock<Regex> = OnceLock::new();
    let letters = LETTERS.get_or_init(|| Regex::new(r"^\p{L}{4,32}$").unwrap());

    for Token { text: raw, phrase } in tokens {
        let mut token = raw.as_str();
        let mut negative = false;
        if let Some(rest) = token.strip_prefix('-') {
            negative = true;
            token = rest;
        }
        if token.is_empty() {
            return invalid();
        }
        let colon = token.find(':').map(|at| at as isize).unwrap_or(-1);
        let prefix = if colon < 0 {
            ""
        } else {
            &token[..colon as usize]
        }
        .to_lowercase();
        let value = if colon < 0 {
            ""
        } else {
            &token[colon as usize + 1..]
        };
        if field_set(&prefix) && value.is_empty() {
            return invalid();
        }

        let term = if prefix == "is" {
            allows_drafts = false;
            let state = match value.to_lowercase().as_str() {
                "read" => IsState::Read,
                "unread" => IsState::Unread,
                "pinned" => IsState::Pinned,
                _ => return invalid(),
            };
            Term::Is { state, negative }
        } else if prefix == "before" || prefix == "after" {
            let Some(date) = date_value(value) else {
                return invalid();
            };
            Term::Date {
                before: prefix == "before",
                at: date,
                negative,
            }
        } else if prefix == "account" {
            let needle = value.to_lowercase();
            let normalize_name = value.contains('@');
            let name_needle = if normalize_name {
                canonical(value)
            } else {
                fold_latin(&canonical(value))
            };
            let ids = accounts
                .iter()
                .filter(|account| {
                    account.id.to_lowercase() == needle
                        || account.email.to_lowercase() == needle
                        || account.name.as_ref().is_some_and(|name| {
                            let normalized = if normalize_name {
                                canonical(name)
                            } else {
                                fold_latin(&canonical(name))
                            };
                            normalized == name_needle
                        })
                })
                .map(|account| account.id.clone())
                .collect();
            Term::Account { ids, negative }
        } else {
            let text = if field_set(&prefix) { value } else { token };
            let exact = text.contains('@');
            let needle = if exact {
                canonical(text)
            } else {
                fold_latin(&canonical(text))
            };
            if needle.is_empty() {
                return invalid();
            }
            let indexes: Vec<usize> = match prefix.as_str() {
                "from" => vec![0, 1],
                "to" => vec![2, 3],
                "subject" => vec![4],
                "body" => vec![6],
                _ => vec![0, 1, 2, 3, 4, 5, 6],
            };
            needs_document = true;
            let eligible = !negative && !phrase && colon < 0 && letters.is_match(&needle);
            typo_eligible |= eligible;
            Term::Text {
                indexes,
                needle,
                exact,
                fuzzy: typos && eligible,
                negative,
            }
        };
        terms.push(term);
    }

    CompiledMailSearch {
        terms,
        error: None,
        typo_eligible,
        allows_drafts,
        needs_document,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderTextField {
    Any,
    From,
    To,
    Subject,
    Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderDateEdge {
    Before,
    After,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProviderSearchTerm {
    #[serde(rename = "text")]
    Text {
        field: ProviderTextField,
        value: String,
        exclude: bool,
    },
    #[serde(rename = "read")]
    Read { read: bool },
    #[serde(rename = "date")]
    Date { edge: ProviderDateEdge, at: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeviceOnlySearchTerm {
    #[serde(rename = "account:")]
    Account,
    #[serde(rename = "is:pinned")]
    Pinned,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSearchPlan {
    pub terms: Vec<ProviderSearchTerm>,
    pub device_only: Vec<DeviceOnlySearchTerm>,
}

/// Translate a valid cached-search query into provider-neutral terms.
pub fn provider_search_plan(query: &str) -> Result<ProviderSearchPlan, String> {
    if tokenize(query).is_none() || compile_mail_search(query, &[], false).error().is_some() {
        return Err(SEARCH_ERROR.into());
    }
    let tokens = tokenize(query).unwrap_or_default();
    let mut terms = Vec::new();
    let mut device_only: Vec<DeviceOnlySearchTerm> = Vec::new();
    for Token { text, .. } in tokens {
        let exclude = text.starts_with('-');
        let token = if exclude { &text[1..] } else { text.as_str() };
        let colon = token.find(':').map(|at| at as isize).unwrap_or(-1);
        let prefix = if colon < 0 {
            String::new()
        } else {
            token[..colon as usize].to_lowercase()
        };
        let value = if field_set(&prefix) {
            &token[colon as usize + 1..]
        } else {
            token
        };
        if prefix == "account" {
            if !device_only.contains(&DeviceOnlySearchTerm::Account) {
                device_only.push(DeviceOnlySearchTerm::Account);
            }
        } else if prefix == "is" {
            let state = value.to_lowercase();
            if state == "pinned" {
                if !device_only.contains(&DeviceOnlySearchTerm::Pinned) {
                    device_only.push(DeviceOnlySearchTerm::Pinned);
                }
            } else {
                terms.push(ProviderSearchTerm::Read {
                    read: (state == "read") != exclude,
                });
            }
        } else if prefix == "before" || prefix == "after" {
            terms.push(ProviderSearchTerm::Date {
                edge: if (prefix == "after") != exclude {
                    ProviderDateEdge::After
                } else {
                    ProviderDateEdge::Before
                },
                at: date_value(value).unwrap_or(0),
            });
        } else {
            let field = match prefix.as_str() {
                "from" => ProviderTextField::From,
                "to" => ProviderTextField::To,
                "subject" => ProviderTextField::Subject,
                "body" => ProviderTextField::Body,
                _ => ProviderTextField::Any,
            };
            terms.push(ProviderSearchTerm::Text {
                field,
                value: value.to_string(),
                exclude,
            });
        }
    }
    if terms.is_empty() {
        return Err("Add a search term the provider can match.".into());
    }
    Ok(ProviderSearchPlan { terms, device_only })
}

pub const PROVIDER_SEARCH_LIMIT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderSearchMailbox {
    Archive,
    All,
    Sent,
}

impl ProviderSearchMailbox {
    pub fn label(self) -> &'static str {
        match self {
            Self::Archive => "Archive",
            Self::All => "All Mail",
            Self::Sent => "Sent",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderSearchSource {
    Gmail,
    Imap,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderSearchResult {
    pub account_id: String,
    pub source: ProviderSearchSource,
    pub limit: usize,
    pub examined: usize,
    pub imported: usize,
    pub complete: bool,
    pub mailboxes: Vec<ProviderSearchMailbox>,
    pub narrowed: Vec<&'static str>,
}

pub fn provider_search_coverage(result: &ProviderSearchResult) -> String {
    let label = if result.source == ProviderSearchSource::Gmail {
        "Gmail search".to_string()
    } else if result.mailboxes.is_empty() {
        "IMAP search".to_string()
    } else {
        format!(
            "IMAP search of {}",
            result
                .mailboxes
                .iter()
                .map(|mailbox| mailbox.label())
                .collect::<Vec<_>>()
                .join(" and ")
        )
    };
    let coverage = if result.examined == 0 && result.complete {
        format!("{label}: no matches.")
    } else if result.complete {
        format!(
            "{label}: all {} {}, {} new.",
            result.examined,
            if result.examined == 1 {
                "match"
            } else {
                "matches"
            },
            result.imported
        )
    } else {
        format!(
            "{label}, first {} matches, {} new. More remain on the server.",
            result.examined, result.imported
        )
    };
    if result.narrowed.is_empty() {
        coverage
    } else {
        format!(
            "{coverage} Applied after import: {}.",
            result.narrowed.join(", ")
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailSearchMatchKind {
    Mail,
    Draft,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MailSearchMatch {
    Mail {
        id: String,
        account_id: String,
        content_version: String,
    },
    Draft(DraftSummary),
}

impl Serialize for MailSearchMatch {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Mail { id, account_id, content_version } => serde_json::json!({
                "kind": "mail", "id": id, "accountId": account_id, "contentVersion": content_version,
            }).serialize(serializer),
            Self::Draft(summary) => {
                let mut value = serde_json::to_value(summary).map_err(serde::ser::Error::custom)?;
                value.as_object_mut().expect("draft summary serializes as object").insert("kind".into(), "draft".into());
                value.serialize(serializer)
            }
        }
    }
}

impl<'de> Deserialize<'de> for MailSearchMatch {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut value = serde_json::Value::deserialize(deserializer)?;
        let kind = value
            .get("kind")
            .and_then(|kind| kind.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(object) = value.as_object_mut() {
            object.remove("kind");
        }
        match kind.as_str() {
            "mail" => {
                let object = value
                    .as_object()
                    .ok_or_else(|| serde::de::Error::custom("mail match must be an object"))?;
                Ok(Self::Mail {
                    id: object
                        .get("id")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| serde::de::Error::missing_field("id"))?
                        .into(),
                    account_id: object
                        .get("accountId")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| serde::de::Error::missing_field("accountId"))?
                        .into(),
                    content_version: object
                        .get("contentVersion")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| serde::de::Error::missing_field("contentVersion"))?
                        .into(),
                })
            }
            "draft" => serde_json::from_value(value)
                .map(Self::Draft)
                .map_err(serde::de::Error::custom),
            _ => Err(serde::de::Error::custom("unknown search match kind")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailSearchResult {
    pub mail_cursor: String,
    pub draft_token: String,
    pub matches: Vec<MailSearchMatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typos: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Provider;

    fn account() -> Account {
        Account {
            id: "a".into(),
            email: "owner@example.com".into(),
            name: Some("José Owner".into()),
            provider: Provider::Fastmail,
            error: None,
            sync_failure: None,
            sync_warning: None,
            sync_status: None,
        }
    }

    fn mail(subject: &str, body: &str) -> Mail {
        Mail::new(
            "m",
            "a",
            "r",
            "André Sender",
            "andre@example.com",
            "owner@example.com",
            subject,
            body,
            body,
            1_700_000_000_000,
        )
    }

    #[test]
    fn plain_search_folds_latin_diacritics() {
        let mail = mail("Café opening", "naïve résumé");
        let search = compile_mail_search("cafe resume", &[], false);
        assert!(search.error().is_none());
        assert!(search.matches(&mail));
    }

    #[test]
    fn phrases_and_exclusions_work() {
        let mail = mail("Project Falcon", "the exact phrase is here");
        assert!(compile_mail_search("\"exact phrase\"", &[], false).matches(&mail));
        assert!(!compile_mail_search("project -falcon", &[], false).matches(&mail));
        assert!(compile_mail_search("project -eagle", &[], false).matches(&mail));
    }

    #[test]
    fn field_operators_work() {
        let mut mail = mail("Quarterly plan", "body only");
        mail.unread = true;
        mail.pinned = Some(true);
        assert!(
            compile_mail_search(
                "from:andre subject:quarterly body:only is:unread is:pinned",
                &[],
                false
            )
            .matches(&mail)
        );
        assert!(
            compile_mail_search("before:2100-01-01 after:2020-01-01", &[], false).matches(&mail)
        );
        assert!(
            compile_mail_search("account:owner@example.com", &[account()], false).matches(&mail)
        );
        assert!(
            compile_mail_search("account:jose owner", &[account()], false)
                .error()
                .is_none()
        );
    }

    #[test]
    fn invalid_queries_report_error() {
        for query in ["\"open", "is:maybe", "before:2024-02-30", "account:", "-"] {
            assert!(
                compile_mail_search(query, &[], false).error().is_some(),
                "{query}"
            );
            assert!(provider_search_plan(query).is_err(), "{query}");
        }
    }

    #[test]
    fn typo_fallback_matches_one_damerau_typo_only_for_plain_words() {
        let mail = mail("falcon", "falcon");
        assert!(!compile_mail_search("falcom", &[], false).matches(&mail));
        assert!(compile_mail_search("falcom", &[], true).matches(&mail));
        assert!(compile_mail_search("faclon", &[], true).matches(&mail));
        assert!(!compile_mail_search("subject:falcom", &[], true).matches(&mail));
        assert!(compile_mail_search("falcom", &[], true).typo_eligible());
    }

    #[test]
    fn summary_body_term_is_unknown_until_opened() {
        let mail = mail("hello", "secret body");
        let summary = crate::types::mail_summary(&mail, &[]);
        assert_eq!(
            compile_mail_search("body:secret", &[], false).matches_summary(&summary),
            None
        );
        assert_eq!(
            compile_mail_search("subject:hello", &[], false).matches_summary(&summary),
            Some(true)
        );
        assert_eq!(
            compile_mail_search("subject:missing", &[], false).matches_summary(&summary),
            Some(false)
        );
    }

    #[test]
    fn provider_plan_names_device_only_terms() {
        let plan = provider_search_plan(
            "report account:owner@example.com is:unread -is:read after:2024-01-01",
        )
        .unwrap();
        assert_eq!(plan.device_only, vec![DeviceOnlySearchTerm::Account]);
        assert!(plan.terms.iter().any(|term| matches!(term, ProviderSearchTerm::Text { field: ProviderTextField::Any, value, .. } if value == "report")));
        assert!(
            plan.terms
                .iter()
                .any(|term| matches!(term, ProviderSearchTerm::Read { read: false }))
        );
        assert!(provider_search_plan("account:owner@example.com").is_err());
    }

    #[test]
    fn provider_search_coverage_names_scope_imports_and_narrowing() {
        let mut result = ProviderSearchResult {
            account_id: "a".into(),
            source: ProviderSearchSource::Imap,
            limit: PROVIDER_SEARCH_LIMIT,
            examined: 2,
            imported: 1,
            complete: true,
            mailboxes: vec![ProviderSearchMailbox::Archive, ProviderSearchMailbox::Sent],
            narrowed: vec!["is:pinned"],
        };
        assert_eq!(
            provider_search_coverage(&result),
            "IMAP search of Archive and Sent: all 2 matches, 1 new. Applied after import: is:pinned."
        );
        result.examined = 0;
        result.imported = 0;
        result.narrowed.clear();
        assert_eq!(
            provider_search_coverage(&result),
            "IMAP search of Archive and Sent: no matches."
        );
        result.source = ProviderSearchSource::Gmail;
        result.mailboxes.clear();
        result.examined = 100;
        result.complete = false;
        assert_eq!(
            provider_search_coverage(&result),
            "Gmail search, first 100 matches, 0 new. More remain on the server."
        );
    }

    #[test]
    fn search_match_json_has_kind() {
        let value = serde_json::to_value(MailSearchMatch::Mail {
            id: "m".into(),
            account_id: "a".into(),
            content_version: "v".into(),
        })
        .unwrap();
        assert_eq!(value["kind"], "mail");
        let parsed: MailSearchMatch = serde_json::from_value(value).unwrap();
        assert!(matches!(parsed, MailSearchMatch::Mail { .. }));
    }
}
