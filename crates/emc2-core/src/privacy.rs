use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use crate::types::is_personal_mail_domain;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PrivacyWords {
    pub hidden: Vec<String>,
    pub visible: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivacyAccount<'a> {
    pub email: &'a str,
    pub name: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyRange {
    pub start: usize,
    pub end: usize,
    pub kind: PrivacyRangeKind,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrivacyRangeKind {
    Address,
    Name,
    Hidden,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacySegment {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub kind: PrivacySegmentKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrivacySegmentKind {
    Text,
    Address,
    Name,
    Hidden,
}

pub const PRIVACY_MASK: &str = "••••••••";
pub const PRIVACY_WORDS_HIDDEN_MAX: usize = 12;
pub const PRIVACY_WORDS_VISIBLE_MAX: usize = 64;
pub const PRIVACY_WORD_LENGTH_MAX: usize = 100;
pub const PRIVACY_WORD_WORDS_MAX: usize = 6;
pub const LEARNED_OWNER_NAMES_MAX: usize = 4;
pub const LEARNED_NAMES_BUDGET: usize = 24;
pub const WORK_OWNER_NAMES_MAX: usize = 6;
const PRIVATE_NAMES_MAX: usize = 100;
const PRIVATE_NAME_LENGTH_MAX: usize = 160;
const PRIVATE_NAME_WORDS_MAX: usize = 16;

fn clean_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecipientEntry {
    name: String,
    email: String,
}

fn unescape_quoted(value: &str) -> String {
    let mut output = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(escaped) = chars.next() {
                output.push(escaped);
            } else {
                output.push('\\');
            }
        } else {
            output.push(ch);
        }
    }
    output
}

fn recipient_entries(header: &str) -> Vec<RecipientEntry> {
    let mut names = Vec::new();
    let mut start = 0usize;
    let mut angle: Option<usize> = None;
    let mut quoted = false;
    let mut escaped = false;
    for (index, character) in header.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if quoted && character == '\\' {
            escaped = true;
            continue;
        }
        if character == '"' && angle.is_none() {
            quoted = !quoted;
            continue;
        }
        if quoted {
            continue;
        }
        if character == '<' {
            angle = Some(index);
        } else if character == '>' {
            if let Some(open) = angle.take() {
                let mut name = header[start..open].trim().to_string();
                if name.starts_with('"') && name.ends_with('"') && name.len() >= 2 {
                    name = unescape_quoted(&name[1..name.len() - 1]);
                }
                if !name.is_empty() {
                    names.push(RecipientEntry {
                        name,
                        email: header[open + 1..index].trim().to_lowercase(),
                    });
                }
                start = index + 1;
            }
        } else if angle.is_none() && (character == ':' || character == ';') {
            start = index + 1;
        } else if angle.is_none() && character == ',' {
            let preceding = header[start..index].trim();
            if preceding.is_empty() || preceding.contains('@') {
                start = index + 1;
            }
        }
    }
    names
}

fn recipient_names(header: &str, emails: Option<&HashSet<String>>) -> Vec<String> {
    recipient_entries(header)
        .into_iter()
        .filter(|entry| emails.is_none_or(|emails| emails.contains(&entry.email)))
        .map(|entry| entry.name)
        .collect()
}

fn has_letter(value: &str) -> bool {
    value.chars().any(char::is_alphabetic)
}

fn private_names(candidates: &[String]) -> Vec<String> {
    let mut names: HashMap<String, String> = HashMap::new();
    for candidate in candidates {
        let name = clean_name(candidate);
        if !name.is_empty() && has_letter(&name) {
            names.insert(name.to_lowercase(), name);
        }
    }
    static PART: OnceLock<Regex> = OnceLock::new();
    let part_re = PART.get_or_init(|| Regex::new(r"^\p{L}[\p{L}\p{M}’'-]*$").unwrap());
    for name in names.values().cloned().collect::<Vec<_>>() {
        for part in name.split(|ch: char| ch.is_whitespace() || ch == ',') {
            if part_re.is_match(part)
                && !matches!(
                    part.to_lowercase().as_str(),
                    "mr" | "mrs" | "ms" | "mx" | "dr"
                )
            {
                names
                    .entry(part.to_lowercase())
                    .or_insert_with(|| part.to_string());
            }
        }
    }
    names.into_values().collect()
}

/// Use one message's headers, not a mailbox-wide alias dictionary.
pub fn collect_private_names(
    accounts: &[PrivacyAccount<'_>],
    to: Option<&str>,
    cc: Option<&str>,
) -> Vec<String> {
    let emails: HashSet<String> = accounts
        .iter()
        .map(|account| account.email.trim().to_lowercase())
        .collect();
    let mut candidates: Vec<String> = accounts
        .iter()
        .map(|account| account.name.unwrap_or("").to_string())
        .collect();
    candidates.extend(recipient_names(to.unwrap_or(""), Some(&emails)));
    candidates.extend(recipient_names(cc.unwrap_or(""), Some(&emails)));
    private_names(&candidates)
}

/// Use the permitted accounts and every message in the output being redacted.
/// Unlike [`collect_private_names`], correspondent display names are collected
/// without filtering recipient headers down to owner addresses.
pub fn collect_mail_private_names(
    accounts: &[PrivacyAccount<'_>],
    mails: &[MailPrivacyInput],
) -> Vec<String> {
    let mut candidates: Vec<String> = accounts
        .iter()
        .map(|account| account.name.unwrap_or("").to_string())
        .collect();
    for mail in mails {
        let sender = mail.sender.as_str();
        if !sender.is_empty() && sender != "Unknown sender" {
            if sender.contains('<') {
                candidates.extend(recipient_names(sender, None));
            } else if !sender.contains('@') {
                candidates.push(unquoted_sender(sender));
            }
        }
        candidates.extend(recipient_names(&mail.to, None));
        candidates.extend(recipient_names(&mail.cc, None));
        candidates.extend(recipient_names(&mail.reply_to, None));
    }
    private_names(&candidates)
}

fn unquoted_sender(sender: &str) -> String {
    if sender.starts_with('"') && sender.ends_with('"') && sender.len() >= 2 {
        unescape_quoted(&sender[1..sender.len() - 1])
    } else {
        sender.to_string()
    }
}

fn role_mailbox() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(?:no-?reply|do-?not-?reply|donotreply|info|support|news|newsletters?|notifications?|notify|alerts?|updates?|marketing|billing|accounts?|customer-?service|mailer|orders?|receipts?|security|digest)(?:\+[^@]*|[-_.]?\d+)?$").unwrap())
}

fn role_name_word(word: &str) -> bool {
    matches!(
        word,
        "the"
            | "of"
            | "and"
            | "by"
            | "team"
            | "inc"
            | "llc"
            | "ltd"
            | "corp"
            | "company"
            | "group"
            | "hq"
            | "official"
            | "news"
            | "newsletter"
            | "newsletters"
            | "mail"
            | "bank"
            | "support"
            | "info"
            | "update"
            | "updates"
            | "billing"
            | "alert"
            | "alerts"
            | "notification"
            | "notifications"
            | "order"
            | "orders"
            | "receipt"
            | "receipts"
            | "security"
            | "service"
            | "customer"
            | "care"
            | "account"
            | "accounts"
            | "marketing"
            | "digest"
    )
}

fn organization_suffix(value: &str) -> bool {
    matches!(
        value,
        "inc"
            | "llc"
            | "ltd"
            | "corp"
            | "company"
            | "group"
            | "hq"
            | "official"
            | "news"
            | "mail"
            | "bank"
            | "support"
            | "info"
            | "update"
            | "updates"
    )
}

/// Decide whether a display name is the organization behind a non-personal domain.
pub fn business_sender(name: &str, email: &str) -> bool {
    let Some(at) = email.rfind('@') else {
        return false;
    };
    if at == 0 {
        return false;
    }
    let local = email[..at].trim().to_lowercase();
    let domain = email[at + 1..].trim().to_lowercase();
    if domain.is_empty() || is_personal_mail_domain(&domain) {
        return false;
    }
    let labels: Vec<String> = domain
        .split('.')
        .take(domain.split('.').count().saturating_sub(1))
        .map(|label| {
            label
                .chars()
                .filter(|ch| ch.is_ascii_alphanumeric())
                .collect()
        })
        .collect();
    static TOKEN_SPLIT: OnceLock<Regex> = OnceLock::new();
    let split = TOKEN_SPLIT.get_or_init(|| Regex::new(r"[^\p{L}\p{N}]+").unwrap());
    let tokens: Vec<String> = split
        .split(&name.to_lowercase())
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    if role_mailbox().is_match(&local) {
        let brand = if labels.len() > 1
            && matches!(
                labels.last().map(String::as_str),
                Some("co" | "com" | "org" | "net" | "ac" | "gov" | "edu" | "ne" | "or")
            ) {
            labels.get(labels.len() - 2).cloned().unwrap_or_default()
        } else {
            labels.last().cloned().unwrap_or_default()
        };
        let compact_domain: String = domain
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect();
        let whole = tokens.join("");
        let rest = tokens
            .iter()
            .filter(|word| !role_name_word(word))
            .cloned()
            .collect::<Vec<_>>()
            .join("");
        if whole.len() >= 3 && (whole == compact_domain || whole == brand) {
            return true;
        }
        return rest.is_empty() || (rest.len() >= 3 && (rest == compact_domain || rest == brand));
    }
    if tokens
        .iter()
        .any(|word| word.len() >= 3 && local.contains(word) && !labels.contains(word))
    {
        return false;
    }
    let compact_name = tokens.join("");
    if compact_name.len() < 3 {
        return false;
    }
    if compact_name
        == domain
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect::<String>()
    {
        return true;
    }
    labels.iter().any(|label| {
        label == &compact_name
            || (label.len() >= 3
                && compact_name.starts_with(label)
                && organization_suffix(&compact_name[label.len()..]))
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MailPrivacyInput {
    pub sender: String,
    pub address: String,
    pub to: String,
    pub cc: String,
    pub reply_to: String,
    pub direction: Option<crate::types::MailDirection>,
}

fn owner_sender(mail: &MailPrivacyInput, emails: &HashSet<String>) -> String {
    if mail.sender.is_empty()
        || mail.sender == "Unknown sender"
        || !emails.contains(&mail.address.trim().to_lowercase())
    {
        return String::new();
    }
    if mail.sender.contains('<') {
        recipient_names(&mail.sender, None)
            .first()
            .cloned()
            .unwrap_or_default()
    } else if mail.sender.contains('@') {
        String::new()
    } else {
        unquoted_sender(&mail.sender)
    }
}

fn common_word(word: &str) -> bool {
    matches!(
        word,
        "the"
            | "and"
            | "of"
            | "to"
            | "a"
            | "an"
            | "in"
            | "on"
            | "at"
            | "by"
            | "for"
            | "from"
            | "with"
            | "or"
            | "my"
            | "your"
            | "our"
            | "dear"
            | "customer"
            | "member"
            | "user"
            | "subscriber"
            | "valued"
            | "team"
    )
}

/// Learn owner display names from repeated recipient names and provider-filed Sent mail.
pub fn learned_owner_names(
    accounts: &[PrivacyAccount<'_>],
    mails: &[MailPrivacyInput],
    limit: usize,
    minimum_messages: usize,
) -> Vec<String> {
    let emails: HashSet<String> = accounts
        .iter()
        .map(|account| account.email.trim().to_lowercase())
        .collect();
    #[derive(Clone)]
    struct Entry {
        name: String,
        count: usize,
        sent: bool,
    }
    let mut counts: HashMap<String, Entry> = HashMap::new();
    fn add(
        counts: &mut HashMap<String, Entry>,
        candidate: &str,
        sent: bool,
        seen: &mut HashSet<String>,
    ) {
        let name = clean_name(candidate);
        if name.is_empty() || name.contains('@') || !has_letter(&name) {
            return;
        }
        let words = name
            .split(|ch: char| ch.is_whitespace() || ch == '+')
            .filter(|part| !part.is_empty())
            .count();
        if (sent && (name.len() > 100 || words > 8)) || (!sent && (name.len() > 60 || words > 4)) {
            return;
        }
        if !sent
            && name
                .split(|ch: char| ch.is_whitespace() || ch == ',')
                .filter(|part| !part.is_empty())
                .all(|part| common_word(&part.to_lowercase()))
        {
            return;
        }
        let key = name.to_lowercase();
        if !seen.insert(key.clone()) {
            return;
        }
        counts
            .entry(key)
            .and_modify(|entry| {
                entry.count += 1;
                entry.sent |= sent
            })
            .or_insert(Entry {
                name,
                count: 1,
                sent,
            });
    }
    for mail in mails {
        let mut seen = HashSet::new();
        for name in recipient_names(&mail.to, Some(&emails)) {
            add(&mut counts, &name, false, &mut seen)
        }
        for name in recipient_names(&mail.cc, Some(&emails)) {
            add(&mut counts, &name, false, &mut seen)
        }
        if mail.direction == Some(crate::types::MailDirection::Sent) {
            let owner = owner_sender(mail, &emails);
            if !owner.is_empty() {
                add(&mut counts, &owner, true, &mut HashSet::new())
            }
        }
    }
    let mut ranked: Vec<Entry> = counts
        .into_values()
        .filter(|entry| entry.sent || entry.count >= minimum_messages)
        .collect();
    ranked.sort_by(|left, right| {
        right
            .sent
            .cmp(&left.sent)
            .then_with(|| right.count.cmp(&left.count))
    });
    let mut top: Vec<Entry> = Vec::new();
    for entry in ranked {
        if top.len() >= limit {
            break;
        }
        let mut trial: Vec<String> = top.iter().map(|item| item.name.clone()).collect();
        trial.push(entry.name.clone());
        if private_names(&trial).len() > LEARNED_NAMES_BUDGET {
            continue;
        }
        top.push(entry);
    }
    let sent_parts: HashSet<String> = private_names(
        &top.iter()
            .filter(|entry| entry.sent)
            .map(|entry| entry.name.clone())
            .collect::<Vec<_>>(),
    )
    .into_iter()
    .map(|name| name.to_lowercase())
    .collect();
    private_names(&top.into_iter().map(|entry| entry.name).collect::<Vec<_>>())
        .into_iter()
        .filter(|name| {
            !(name.len() == 1
                && name
                    .chars()
                    .next()
                    .is_some_and(|ch| ch.is_ascii_alphabetic()))
                && (sent_parts.contains(&name.to_lowercase()) || !common_word(&name.to_lowercase()))
        })
        .collect()
}

pub fn work_owner_names(
    accounts: &[PrivacyAccount<'_>],
    mails: &[MailPrivacyInput],
) -> Vec<String> {
    learned_owner_names(accounts, mails, WORK_OWNER_NAMES_MAX, 1)
}

/// Return the previous list when it holds the same names in order, otherwise
/// the next list. This mirrors TypeScript's identity-preserving helper at the
/// value level.
pub fn same_names(previous: &[String], next: &[String]) -> Vec<String> {
    if previous == next {
        previous.to_vec()
    } else {
        next.to_vec()
    }
}

/// Owner-chosen hidden names join; visible names leave, without exposing words
/// still contained in another hidden full name.
pub fn apply_privacy_words(names: &[String], words: Option<&PrivacyWords>) -> Vec<String> {
    let mut result: HashMap<String, String> = HashMap::new();
    let hidden_words = words.map(|words| words.hidden.as_slice()).unwrap_or(&[]);
    for name in names.iter().chain(hidden_words.iter()) {
        let clean = clean_name(name);
        if !clean.is_empty() {
            result.insert(clean.to_lowercase(), clean);
        }
    }
    let hidden: HashSet<String> = hidden_words
        .iter()
        .map(|name| clean_name(name).to_lowercase())
        .collect();
    let mut parts = Vec::new();
    for name in words.map(|words| words.visible.as_slice()).unwrap_or(&[]) {
        let clean = clean_name(name).to_lowercase();
        if result.remove(&clean).is_some() {
            parts.extend(
                clean
                    .split(|ch: char| ch.is_whitespace() || ch == ',')
                    .filter(|part| !part.is_empty())
                    .map(str::to_string),
            );
        }
    }
    let still_named: HashSet<String> = result
        .keys()
        .filter(|name| name.contains(|ch: char| ch.is_whitespace() || ch == ','))
        .flat_map(|name| {
            name.split(|ch: char| ch.is_whitespace() || ch == ',')
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect();
    for part in parts {
        if !hidden.contains(&part) && !still_named.contains(&part) {
            result.remove(&part);
        }
    }
    result.into_values().collect()
}

fn message_owner_names(accounts: &[PrivacyAccount<'_>], mail: &MailPrivacyInput) -> Vec<String> {
    let emails: HashSet<String> = accounts
        .iter()
        .map(|account| account.email.trim().to_lowercase())
        .collect();
    let owner = owner_sender(mail, &emails);
    let mut names = collect_private_names(accounts, Some(mail.to.as_str()), Some(mail.cc.as_str()));
    if !owner.is_empty() {
        names.extend(private_names(&[owner]));
    }
    names
}

/// Per-message surfaces need every correspondent name, not only the owner's.
/// Sender and recipient display names join as whole phrases unless they are
/// recognizable business senders; owner-sent names are split into name parts.
pub fn message_private_names(
    accounts: &[PrivacyAccount<'_>],
    mail: &MailPrivacyInput,
) -> Vec<String> {
    let mut names: HashMap<String, String> = HashMap::new();
    for name in collect_private_names(accounts, Some(mail.to.as_str()), Some(mail.cc.as_str())) {
        names.insert(name.to_lowercase(), name);
    }
    fn add(names: &mut HashMap<String, String>, candidate: &str) {
        let name = clean_name(candidate);
        if !name.is_empty() && !name.contains('@') && has_letter(&name) {
            names.insert(name.to_lowercase(), name);
        }
    }
    let emails: HashSet<String> = accounts
        .iter()
        .map(|account| account.email.trim().to_lowercase())
        .collect();
    let owner = owner_sender(mail, &emails);
    if !owner.is_empty() {
        for name in private_names(std::slice::from_ref(&owner)) {
            names.insert(name.to_lowercase(), name);
        }
    }
    let sender = mail.sender.as_str();
    if owner.is_empty() && !sender.is_empty() && sender != "Unknown sender" {
        if sender.contains('<') {
            for entry in recipient_entries(sender) {
                if !business_sender(&entry.name, &entry.email) {
                    add(&mut names, &entry.name);
                }
            }
        } else if !sender.contains('@') {
            let sender = unquoted_sender(sender);
            if !business_sender(&sender, &mail.address) {
                add(&mut names, &sender);
            }
        }
    }
    for entry in recipient_entries(&mail.to)
        .into_iter()
        .chain(recipient_entries(&mail.cc))
        .chain(recipient_entries(&mail.reply_to))
    {
        if emails.contains(&entry.email) || !business_sender(&entry.name, &entry.email) {
            add(&mut names, &entry.name);
        }
    }
    names.into_values().collect()
}

/// Names for one surface. The inherited list (already carrying Always hide)
/// stays whole, while Keep visible applies separately to owner names and the
/// other names added by this message, as in `shared/privacy.ts`.
pub fn scoped_message_names(
    inherited: &[String],
    accounts: &[PrivacyAccount<'_>],
    mails: &[MailPrivacyInput],
    visible: &[String],
) -> Vec<String> {
    let mut added = Vec::new();
    let mut owner = Vec::new();
    for mail in mails {
        added.extend(message_private_names(accounts, mail));
        owner.extend(message_owner_names(accounts, mail));
    }
    let words = PrivacyWords {
        hidden: Vec::new(),
        visible: visible.to_vec(),
    };
    let mut result: HashMap<String, String> = HashMap::new();
    for name in inherited
        .iter()
        .cloned()
        .chain(apply_privacy_words(&owner, Some(&words)))
        .chain(apply_privacy_words(&added, Some(&words)))
    {
        let clean = clean_name(&name);
        if !clean.is_empty() {
            result.insert(clean.to_lowercase(), clean);
        }
    }
    result.into_values().collect()
}

fn folded(text: &str) -> String {
    text.to_lowercase().replace('ς', "σ")
}

fn word_character(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn char_before(text: &str, byte: usize) -> Option<char> {
    text.get(..byte)?.chars().next_back()
}

fn char_after(text: &str, byte: usize) -> Option<char> {
    text.get(byte..)?.chars().next()
}

fn within_bounds(text: &str, start: usize, end: usize) -> bool {
    !char_before(text, start).is_some_and(word_character)
        && !char_after(text, end).is_some_and(word_character)
}

fn matchable_names(names: &[String]) -> Option<Vec<String>> {
    let mut unique: HashMap<String, String> = HashMap::new();
    for raw in names {
        let name = clean_name(raw);
        let words: Vec<_> = name
            .split(|ch: char| ch.is_whitespace() || ch == '+')
            .filter(|part| !part.is_empty())
            .collect();
        if words.is_empty() {
            continue;
        }
        if name.len() > PRIVATE_NAME_LENGTH_MAX || words.len() > PRIVATE_NAME_WORDS_MAX {
            return None;
        }
        unique.insert(folded(&name), name);
    }
    if unique.len() > PRIVATE_NAMES_MAX {
        None
    } else {
        Some(unique.into_values().collect())
    }
}

fn percent_byte(input: &[u8], at: usize) -> Option<u8> {
    if input.get(at) != Some(&b'%') {
        return None;
    }
    let high = (*input.get(at + 1)? as char).to_digit(16)?;
    let low = (*input.get(at + 2)? as char).to_digit(16)?;
    Some((high * 16 + low) as u8)
}

/// Decode percent triplets and map every decoded byte back to the source byte
/// range. Malformed UTF-8 becomes U+FFFD one triplet at a time, matching the
/// TypeScript privacy matcher while retaining valid Rust string data.
fn decoded_text(text: &str) -> (String, Vec<(usize, usize)>) {
    let input = text.as_bytes();
    let mut decoded = Vec::with_capacity(input.len());
    let mut offsets = Vec::with_capacity(input.len());
    let append =
        |start: usize, end: usize, decoded: &mut Vec<u8>, offsets: &mut Vec<(usize, usize)>| {
            for (index, byte) in input.iter().enumerate().take(end).skip(start) {
                decoded.push(*byte);
                offsets.push((index, index + 1));
            }
        };
    let mut last = 0usize;
    let mut at = 0usize;
    while at < input.len() {
        if percent_byte(input, at).is_none() {
            at += 1;
            continue;
        }
        let run_start = at;
        let mut run_end = at;
        while run_end + 2 < input.len() && percent_byte(input, run_end).is_some() {
            run_end += 3;
        }
        append(last, run_start, &mut decoded, &mut offsets);
        let mut position = run_start;
        while position < run_end {
            let byte = percent_byte(input, position).unwrap_or(0);
            let width = if (0xc2..=0xdf).contains(&byte) {
                2
            } else if (0xe0..=0xef).contains(&byte) {
                3
            } else if (0xf0..=0xf4).contains(&byte) {
                4
            } else {
                1
            };
            let encoded_width = width * 3;
            let mut value: Option<Vec<u8>> = None;
            if position + encoded_width <= run_end {
                let mut bytes = Vec::with_capacity(width);
                for step in 0..width {
                    if let Some(part) = percent_byte(input, position + step * 3) {
                        bytes.push(part);
                    }
                }
                if bytes.len() == width && std::str::from_utf8(&bytes).is_ok() {
                    value = Some(bytes);
                }
            }
            let (bytes, source_width) = if let Some(bytes) = value {
                (bytes, encoded_width)
            } else {
                ("\u{fffd}".as_bytes().to_vec(), 3)
            };
            let end = position + source_width;
            for byte in bytes {
                decoded.push(byte);
                offsets.push((position, end));
            }
            position += source_width;
        }
        last = run_end;
        at = run_end;
    }
    append(last, input.len(), &mut decoded, &mut offsets);
    (
        String::from_utf8(decoded)
            .unwrap_or_else(|value| String::from_utf8_lossy(value.as_bytes()).into_owned()),
        offsets,
    )
}

fn street_ranges(text: &str) -> Vec<(usize, usize)> {
    static STREET_WORD: OnceLock<Regex> = OnceLock::new();
    let line = STREET_WORD.get_or_init(|| {
        Regex::new(r"\d{1,6}[A-Za-z]?(?:[ \t]+[\p{Lu}\p{N}][\p{L}\p{N}'.-]{0,40}){2,5}").unwrap()
    });
    let suffixes: HashSet<&str> = ("street st avenue ave road rd boulevard blvd drive dr lane ln way place pl court ct terrace ter circle cir parkway pkwy highway hwy trail trl square sq loop plaza plz crescent").split(' ').collect();
    let mut ranges = Vec::new();
    for found in line.find_iter(text) {
        if char_before(text, found.start()).is_some_and(|ch| {
            ch.is_alphanumeric() || matches!(ch, '_' | '.' | '/' | '#' | '$' | '-')
        }) {
            continue;
        }
        let tokens: Vec<_> = found.as_str().split_whitespace().collect();
        let mut offset = found.start();
        let mut token_ranges = Vec::new();
        for token in &tokens {
            if let Some(pos) = text[offset..found.end()].find(token) {
                let start = offset + pos;
                token_ranges.push((start, start + token.len(), *token));
                offset = start + token.len();
            }
        }
        for index in (2..token_ranges.len()).rev() {
            let (_, end, token) = token_ranges[index];
            if suffixes.contains(token.trim_end_matches('.').to_lowercase().as_str()) {
                ranges.push((found.start(), end));
                break;
            }
        }
    }
    static CITY: OnceLock<Regex> = OnceLock::new();
    let city = CITY.get_or_init(|| Regex::new(r"(?:\p{Lu}[\p{L}'.-]{0,30}[ \t]+){0,2}\p{Lu}[\p{L}'.-]{0,30},[ \t]*\p{Lu}{2}[ \t]+\d{5}(?:-\d{4})?").unwrap());
    for found in city.find_iter(text) {
        if char_before(text, found.start())
            .is_some_and(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '\'' | '.' | '-'))
        {
            continue;
        }
        if char_after(text, found.end()).is_some_and(|ch| ch.is_ascii_digit()) {
            continue;
        }
        ranges.push((found.start(), found.end()));
    }
    ranges
}

/// Find private address and name ranges. Offsets are UTF-8 byte offsets in Rust.
pub fn private_ranges(text: &str, names: &[String]) -> Vec<PrivacyRange> {
    let Some(candidates) = matchable_names(names) else {
        return if text.is_empty() {
            Vec::new()
        } else {
            vec![PrivacyRange {
                start: 0,
                end: text.len(),
                kind: PrivacyRangeKind::Hidden,
                value: String::new(),
            }]
        };
    };
    let decoded_data = text.contains('%').then(|| decoded_text(text));
    let decoded = decoded_data
        .as_ref()
        .map(|(decoded, _)| decoded.as_str())
        .unwrap_or(text);
    let offsets = decoded_data.as_ref().map(|(_, offsets)| offsets.as_slice());
    let mut ranges = Vec::new();
    let mut add = |start: usize, end: usize, kind: PrivacyRangeKind, value: String| {
        if start >= end {
            return;
        }
        let (mapped_start, mapped_end) = if let Some(offsets) = offsets {
            let Some((mapped_start, _)) = offsets.get(start).copied() else {
                return;
            };
            let Some((_, mapped_end)) = offsets.get(end - 1).copied() else {
                return;
            };
            (mapped_start, mapped_end)
        } else {
            (start, end)
        };
        ranges.push(PrivacyRange {
            start: mapped_start,
            end: mapped_end,
            kind,
            value,
        });
    };

    static TOKEN: OnceLock<Regex> = OnceLock::new();
    let token_re = TOKEN.get_or_init(|| Regex::new(r#"[^\s<>()"',;:]+"#).unwrap());
    static SUFFIX: OnceLock<Regex> = OnceLock::new();
    let suffix_re = SUFFIX.get_or_init(|| Regex::new(r"(?i)\.[a-z]{2,}").unwrap());
    for found in token_re.find_iter(decoded) {
        let token = found.as_str();
        let Some(at) = token.rfind('@') else { continue };
        if at == 0 {
            continue;
        }
        let suffixes: Vec<_> = suffix_re.find_iter(&token[at + 1..]).collect();
        let Some(suffix) = suffixes.last() else {
            continue;
        };
        let length = at + 1 + suffix.start() + suffix.as_str().len();
        add(
            found.start(),
            found.start() + length,
            PrivacyRangeKind::Address,
            token[..length].to_string(),
        );
    }
    for (start, end) in street_ranges(decoded) {
        add(
            start,
            end,
            PrivacyRangeKind::Address,
            decoded[start..end].to_string(),
        );
    }

    for name in candidates {
        let words: Vec<String> = name
            .split(|ch: char| ch.is_whitespace() || ch == '+')
            .filter(|part| !part.is_empty())
            .map(regex::escape)
            .collect();
        if words.is_empty() {
            continue;
        }
        let pattern = format!(r"(?i){}", words.join(r"[\s+]+"));
        let Ok(expression) = Regex::new(&pattern) else {
            continue;
        };
        for found in expression.find_iter(decoded) {
            if within_bounds(decoded, found.start(), found.end()) {
                add(
                    found.start(),
                    found.end(),
                    PrivacyRangeKind::Name,
                    name.clone(),
                );
            }
        }
    }
    ranges.sort_by(|left, right| {
        left.start
            .cmp(&right.start)
            .then_with(|| right.end.cmp(&left.end))
    });
    let mut merged: Vec<PrivacyRange> = Vec::new();
    for range in ranges {
        if let Some(previous) = merged.last_mut()
            && range.start < previous.end
        {
            previous.end = previous.end.max(range.end);
            if range.kind == PrivacyRangeKind::Name {
                previous.kind = PrivacyRangeKind::Name;
                previous.value = range.value;
            }
            continue;
        }
        merged.push(range);
    }
    merged
}

pub fn segment_private_text(text: &str, names: &[String]) -> Vec<PrivacySegment> {
    let mut segments = Vec::new();
    let mut last = 0usize;
    for range in private_ranges(text, names) {
        if range.start > last {
            segments.push(PrivacySegment {
                start: last,
                end: range.start,
                text: text[last..range.start].to_string(),
                kind: PrivacySegmentKind::Text,
                value: None,
            });
        }
        let kind = match range.kind {
            PrivacyRangeKind::Address => PrivacySegmentKind::Address,
            PrivacyRangeKind::Name => PrivacySegmentKind::Name,
            PrivacyRangeKind::Hidden => PrivacySegmentKind::Hidden,
        };
        segments.push(PrivacySegment {
            start: range.start,
            end: range.end,
            text: text[range.start..range.end].to_string(),
            kind,
            value: Some(range.value),
        });
        last = range.end;
    }
    if last < text.len() {
        segments.push(PrivacySegment {
            start: last,
            end: text.len(),
            text: text[last..].to_string(),
            kind: PrivacySegmentKind::Text,
            value: None,
        });
    }
    segments
}

pub fn redact_private_text(text: &str, names: &[String]) -> String {
    segment_private_text(text, names)
        .into_iter()
        .map(|segment| {
            if segment.kind == PrivacySegmentKind::Text {
                segment.text
            } else {
                PRIVACY_MASK.to_string()
            }
        })
        .collect()
}

/// Redact text using the bounded privacy matcher. This is the Rust snake_case
/// spelling of TypeScript `redactPrivateText`.
pub fn redact_text(text: &str, names: &[String]) -> String {
    redact_private_text(text, names)
}

/// Pass decoded visible text leaves in order, with no inserted separators.
/// Returned offsets are local to each leaf; reveal keys keep the source token.
pub fn segment_private_parts(parts: &[&str], names: &[String]) -> Vec<Vec<PrivacySegment>> {
    let joined = parts.concat();
    let segments: Vec<PrivacySegment> = segment_private_text(&joined, names)
        .into_iter()
        .map(|mut segment| {
            if matches!(
                segment.kind,
                PrivacySegmentKind::Address | PrivacySegmentKind::Name
            ) {
                segment.value = Some(segment.text.clone());
            }
            segment
        })
        .collect();
    let mut output = Vec::with_capacity(parts.len());
    let mut offset = 0usize;
    let mut cursor = 0usize;
    for part in parts {
        let end = offset + part.len();
        let mut result = Vec::new();
        while cursor < segments.len() && segments[cursor].end <= offset {
            cursor += 1;
        }
        for segment in segments.iter().skip(cursor) {
            if segment.start >= end {
                break;
            }
            let start = segment.start.max(offset) - offset;
            let stop = segment.end.min(end) - offset;
            if start < stop {
                result.push(PrivacySegment {
                    start,
                    end: stop,
                    text: part[start..stop].to_string(),
                    kind: segment.kind,
                    value: segment.value.clone(),
                });
            }
        }
        output.push(result);
        offset = end;
    }
    output
}

fn percent_decode_component_or_byte_fallback(value: &str) -> String {
    let input = value.as_bytes();
    let mut decoded = Vec::with_capacity(input.len());
    let mut percent_bytes = Vec::new();
    let mut well_formed = true;
    let mut at = 0usize;
    let hex = |byte: u8| (byte as char).to_digit(16).map(|digit| digit as u8);
    while at < input.len() {
        if input[at] == b'%' {
            let valid = at + 2 < input.len()
                && hex(input[at + 1]).is_some()
                && hex(input[at + 2]).is_some();
            if !valid {
                well_formed = false;
            } else {
                let byte = hex(input[at + 1]).unwrap_or(0) * 16 + hex(input[at + 2]).unwrap_or(0);
                decoded.push(byte);
                percent_bytes.push((at, byte));
                at += 3;
                continue;
            }
        }
        decoded.push(input[at]);
        at += 1;
    }
    if well_formed && let Ok(decoded) = String::from_utf8(decoded) {
        return decoded;
    }

    // JavaScript falls back to String.fromCharCode(byte) for every percent
    // triplet when decodeURIComponent rejects malformed UTF-8.
    let positions: HashSet<usize> = percent_bytes
        .iter()
        .map(|(position, _)| *position)
        .collect();
    let byte_at: HashMap<usize, u8> = percent_bytes.iter().copied().collect();
    let mut output = String::new();
    let mut at = 0usize;
    while at < input.len() {
        if positions.contains(&at) {
            output.push(char::from(byte_at[&at]));
            at += 3;
        } else {
            let ch = value[at..]
                .chars()
                .next()
                .expect("byte index is a boundary");
            output.push(ch);
            at += ch.len_utf8();
        }
    }
    output
}

/// Check literal and repeatedly decoded URL text for private names or addresses.
/// This is the exact TypeScript `privateMailLink` loop shape.
pub fn private_mail_link(value: &str, redact: impl Fn(&str) -> String) -> bool {
    let mut value = value.to_string();
    for _ in 0..5 {
        let plus = value.replace('+', " ");
        if redact(&value) != value || redact(&plus) != plus {
            return true;
        }
        let decoded = percent_decode_component_or_byte_fallback(&value);
        if decoded == value {
            return false;
        }
        value = decoded;
    }
    true
}

/// Check literal and repeatedly decoded URL text for private names or addresses.
pub fn is_private_image_url(value: &str, names: &[String]) -> bool {
    private_mail_link(value, |text| redact_text(text, names))
}

pub fn redact_sender_name(sender: &str, names: &[String]) -> String {
    if sender.is_empty() || sender == "Unknown sender" {
        return sender.to_string();
    }
    let masked = redact_text(sender, names);
    if masked == sender {
        PRIVACY_MASK.into()
    } else {
        masked
    }
}

pub fn redact_address(value: &str, names: &[String]) -> String {
    if value.trim().is_empty() {
        return value.to_string();
    }
    let masked = redact_text(value, names);
    if masked == value {
        PRIVACY_MASK.into()
    } else {
        masked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accounts() -> Vec<PrivacyAccount<'static>> {
        vec![PrivacyAccount {
            email: "owner@example.com",
            name: Some("Ada Example"),
        }]
    }

    #[test]
    fn collect_private_names_includes_account_and_recipient_parts() {
        let names = collect_private_names(
            &accounts(),
            Some(r#""Doe\, Jane" <owner@example.com>"#),
            None,
        );
        assert!(names.iter().any(|name| name == "Ada Example"));
        assert!(names.iter().any(|name| name == "Ada"));
        assert!(!names.iter().any(|name| name == "Other"));
    }

    #[test]
    fn quoted_recipient_names_unescape_any_escaped_character() {
        let names = collect_private_names(
            &accounts(),
            Some(r#""Doe\, Jane" <owner@example.com>"#),
            None,
        );
        assert!(names.iter().any(|name| name == "Doe, Jane"));
    }

    #[test]
    fn business_sender_recognizes_brands_not_people() {
        assert!(business_sender("Kickstarter", "no-reply@kickstarter.com"));
        assert!(business_sender("Acme Inc", "hello@acme.com"));
        assert!(!business_sender("Jane Smith", "notifications@github.com"));
        assert!(!business_sender("Sean Ford", "sean.ford@ford.com"));
        assert!(!business_sender("Gmail", "no-reply@gmail.com"));
    }

    #[test]
    fn privacy_words_hide_and_selectively_reveal() {
        let names = vec!["Morgan Lee".to_string()];
        let words = PrivacyWords {
            hidden: vec!["Morgan Stanley".into()],
            visible: vec!["Morgan Lee".into()],
        };
        let applied = apply_privacy_words(&names, Some(&words));
        assert!(applied.iter().any(|name| name == "Morgan Stanley"));
        assert!(!applied.iter().any(|name| name == "Morgan Lee"));
    }

    #[test]
    fn redaction_masks_emails_names_and_postal_lines() {
        let names = vec!["Ada Example".to_string()];
        let text =
            "Ada Example <ada@example.com> lives at 422 Southeast 17th Place, Ocala, FL 32712.";
        let redacted = redact_text(text, &names);
        assert!(redacted.contains(PRIVACY_MASK));
        assert!(!redacted.contains("ada@example.com"));
        assert!(!redacted.contains("Ada Example"));
        assert!(!redacted.contains("422 Southeast 17th Place"));
    }

    #[test]
    fn encoded_private_image_urls_are_private() {
        let names = vec!["Ada Example".to_string()];
        assert!(is_private_image_url(
            "https://images.example.com/?to=ada%40example.com",
            &[]
        ));
        assert!(is_private_image_url(
            "https://images.example.com/?name=Ada%20Example",
            &names
        ));
        assert!(!is_private_image_url(
            "https://images.example.com/public.png",
            &names
        ));
    }

    #[test]
    fn learned_owner_names_requires_repetition_unless_sent() {
        let accounts = accounts();
        let mut mail = MailPrivacyInput {
            direction: Some(crate::types::MailDirection::Sent),
            sender: "Ada Example".into(),
            address: "owner@example.com".into(),
            ..Default::default()
        };
        mail.to = "Friend <friend@example.com>".into();
        let names = learned_owner_names(&accounts, &[mail], LEARNED_OWNER_NAMES_MAX, 2);
        assert!(names.iter().any(|name| name == "Ada Example"));
    }

    #[test]
    fn mail_and_message_private_names_cover_correspondents_and_businesses() {
        let mail = MailPrivacyInput {
            sender: "Jane Smith <jane@example.org>".into(),
            address: "jane@example.org".into(),
            to: "Ada Example <owner@example.com>".into(),
            cc: "Acme Inc <hello@acme.com>".into(),
            ..Default::default()
        };
        let all = collect_mail_private_names(&accounts(), std::slice::from_ref(&mail));
        assert!(all.iter().any(|name| name == "Jane Smith"));
        assert!(all.iter().any(|name| name == "Acme Inc"));

        let message = message_private_names(&accounts(), &mail);
        assert!(message.iter().any(|name| name == "Jane Smith"));
        assert!(!message.iter().any(|name| name == "Jane"));
        assert!(!message.iter().any(|name| name == "Acme Inc"));
    }

    #[test]
    fn scoped_names_keep_inherited_while_visible_applies_to_message_names() {
        let mail = MailPrivacyInput {
            sender: "Visible Person <visible@example.org>".into(),
            address: "visible@example.org".into(),
            to: "owner@example.com".into(),
            ..Default::default()
        };
        let names = scoped_message_names(
            &["Hidden Name".to_string()],
            &accounts(),
            &[mail],
            &["Visible Person".to_string()],
        );
        assert!(names.iter().any(|name| name == "Hidden Name"));
        assert!(!names.iter().any(|name| name == "Visible Person"));
    }

    #[test]
    fn private_parts_split_ranges_without_losing_reveal_value() {
        let names = vec!["Ada Example".to_string()];
        let parts = segment_private_parts(&["Ada", " Example"], &names);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0][0].kind, PrivacySegmentKind::Name);
        assert_eq!(parts[0][0].text, "Ada");
        assert_eq!(parts[0][0].value.as_deref(), Some("Ada Example"));
        assert_eq!(parts[1][0].text, " Example");
        assert_eq!(parts[1][0].value.as_deref(), Some("Ada Example"));
    }

    #[test]
    fn private_ranges_map_percent_decoded_addresses_to_encoded_source() {
        let text = "write ada%40example.com today";
        let redacted = redact_text(text, &[]);
        assert!(!redacted.contains("ada%40example.com"));
        assert!(redacted.contains(PRIVACY_MASK));
        let ranges = private_ranges(text, &[]);
        assert!(
            ranges
                .iter()
                .any(|range| range.kind == PrivacyRangeKind::Address
                    && range.start == 6
                    && range.end == 23)
        );
    }

    #[test]
    fn private_mail_link_repeatedly_decodes_and_treats_plus_as_space() {
        let names = vec!["Ada Example".to_string()];
        assert!(private_mail_link(
            "https://images.example.com/?name=Ada+Example",
            |text| redact_text(text, &names),
        ));
        assert!(private_mail_link(
            "https://images.example.com/?name=Ada%2520Example",
            |text| redact_text(text, &names),
        ));
        assert!(!private_mail_link(
            "https://images.example.com/public.png",
            |text| { redact_text(text, &names) }
        ));
    }
}
