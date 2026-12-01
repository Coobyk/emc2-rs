use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use crate::rules::{Rule, RuleMail, matching_rule};
use crate::types::{Mail, MailDirection, MailSummary};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InboxTab {
    Primary,
    Social,
    Promotions,
    Newsletters,
    Transactions,
    Updates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InboxTabMetadata {
    pub id: InboxTab,
    pub label: &'static str,
}

pub const INBOX_TABS: [InboxTabMetadata; 6] = [
    InboxTabMetadata {
        id: InboxTab::Primary,
        label: "Primary",
    },
    InboxTabMetadata {
        id: InboxTab::Social,
        label: "Social",
    },
    InboxTabMetadata {
        id: InboxTab::Promotions,
        label: "Promotions",
    },
    InboxTabMetadata {
        id: InboxTab::Newsletters,
        label: "Newsletters",
    },
    InboxTabMetadata {
        id: InboxTab::Transactions,
        label: "Transactions",
    },
    InboxTabMetadata {
        id: InboxTab::Updates,
        label: "Updates",
    },
];

const CLASSIFY_TEXT_LIMIT: usize = 4096;

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

fn personal_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)verification|verify|one[- ]time|\botp\b|passcode|security (alert|code|notice)|new sign[- ]?in|(sign[- ]?in|log[- ]?in) (attempt|alert|code|link|request)|two[- ]factor|\b2fa\b|support (ticket|request|case)|\bticket\s*#|\bcase\s*#|^(re|fwd?):"))
}

/// Detect password notices by inspecting a bounded window around each occurrence.
pub fn password_notice(value: &str) -> bool {
    let text = value.to_lowercase();
    static BEFORE: OnceLock<Regex> = OnceLock::new();
    let before = BEFORE.get_or_init(|| regex(r"\b(?:reset|change|forgot)\w{0,24}\s+(?:your\s+)?$"));
    static AFTER: OnceLock<Regex> = OnceLock::new();
    let after = AFTER.get_or_init(|| regex(r"^\s+(?:reset|change)"));
    let mut at = 0usize;
    while let Some(found) = text
        .get(at..)
        .and_then(|tail| tail.find("password"))
        .map(|pos| at + pos)
    {
        let start = found.saturating_sub(48);
        if before.is_match(&text[start..found]) {
            return true;
        }
        let end = found + 8;
        if after.is_match(&text[end..text.len().min(end + 16)]) {
            return true;
        }
        at = end;
    }
    false
}

fn ascii_digit(bytes: &[u8], at: usize) -> bool {
    bytes.get(at).is_some_and(u8::is_ascii_digit)
}

/// A "code" word within 20 non-period characters of a 4+ digit run, in either direction.
pub fn code_near_digits(value: &str) -> bool {
    static CODE: OnceLock<Regex> = OnceLock::new();
    let code = CODE.get_or_init(|| regex(r"(?i)\bcode\b"));
    let bytes = value.as_bytes();
    for found in code.find_iter(value) {
        let start = found.start();
        let end = found.end();
        let mut i = start as isize - 1;
        while i >= 0 && i >= start as isize - 20 {
            let index = i as usize;
            if bytes[index] == b'.' {
                break;
            }
            if ascii_digit(bytes, index) {
                let mut run = 1usize;
                while index >= run && ascii_digit(bytes, index - run) {
                    run += 1
                }
                if run >= 4 {
                    return true;
                }
                i -= run as isize - 1;
            }
            i -= 1;
        }
        let mut i = end;
        while i < bytes.len() && i <= end + 20 {
            if bytes[i] == b'.' {
                break;
            }
            if ascii_digit(bytes, i) {
                let mut run = 1usize;
                while i + run < bytes.len() && ascii_digit(bytes, i + run) {
                    run += 1
                }
                if run >= 4 {
                    return true;
                }
                i += run - 1;
            }
            i += 1;
        }
    }
    false
}

fn gmail_category(id: &str) -> Option<InboxTab> {
    match id {
        "CATEGORY_PERSONAL" => Some(InboxTab::Primary),
        "CATEGORY_SOCIAL" => Some(InboxTab::Social),
        "CATEGORY_PROMOTIONS" => Some(InboxTab::Promotions),
        "CATEGORY_FORUMS" => Some(InboxTab::Newsletters),
        "CATEGORY_UPDATES" => Some(InboxTab::Updates),
        _ => None,
    }
}

fn reason_tab(reason: &str) -> Option<InboxTab> {
    match reason {
        "Receipt" => Some(InboxTab::Transactions),
        "Promotion" => Some(InboxTab::Promotions),
        "Newsletter" => Some(InboxTab::Newsletters),
        "Notification" => Some(InboxTab::Updates),
        "Security alert" | "Needs a reply" | "Action needed" | "Scheduling" => {
            Some(InboxTab::Primary)
        }
        _ => None,
    }
}

fn transactions_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)receipt|invoice|your order|order (#|no\.|number|confirm|shipped|delivered)|shipp(ed|ing) (confirm|update)|payment|\bpaid\b|refund|billing|subscription|your plan|charged|transaction|statement is ready"))
}
fn social_senders_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)@([a-z0-9-]+\.)*(linkedin\.com|facebookmail\.com|facebook\.com|instagram\.com|x\.com|twitter\.com|reddit(mail)?\.com|discord\.com|skool\.com|tiktok\.com|pinterest\.com|quora\.com|threads\.net|bsky\.app)$"))
}
fn social_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)commented on|mentioned you|new follower|followed you|connection request|reacted to|liked your|replied to your (post|comment)|invited you to (join|connect)"))
}
fn newsletter_senders_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)@([a-z0-9-]+\.)*(substack\.com|beehiiv\.com|mailchimp(app)?\.com|convertkit\.com|ghost\.io|buttondown\.email|mail\.beehiiv\.com)$"))
}
fn newsletters_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)newsletter|digest|weekly|roundup|this week in|issue #?\d+|edition|peek at the week"))
}
fn promotions_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)\bsale\b|% off|discount|\bdeals?\b|\boffer\b|coupon|promo|limited time|free trial|save \$?\d|black friday|cyber monday|shop now|exclusive"))
}
fn automated_senders_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)^(no-?reply|do-?not-?reply|notifications?|alerts?|updates?|mailer|info|news)@|@(notifications?|alerts?|mail|email|e)\."))
}
fn updates_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)notification|alert|reminder|update|status|activity|job alert|new jobs|has (moved|changed)"))
}

pub trait SentMail {
    fn sent_account_id(&self) -> &str;
    fn sent_to(&self) -> &str;
    fn sent_cc(&self) -> Option<&str>;
    fn sent_direction(&self) -> Option<MailDirection>;
}

impl SentMail for Mail {
    fn sent_account_id(&self) -> &str {
        &self.account_id
    }
    fn sent_to(&self) -> &str {
        &self.to
    }
    fn sent_cc(&self) -> Option<&str> {
        self.cc.as_deref()
    }
    fn sent_direction(&self) -> Option<MailDirection> {
        self.direction
    }
}

impl SentMail for MailSummary {
    fn sent_account_id(&self) -> &str {
        &self.account_id
    }
    fn sent_to(&self) -> &str {
        &self.to
    }
    fn sent_cc(&self) -> Option<&str> {
        self.cc.as_deref()
    }
    fn sent_direction(&self) -> Option<MailDirection> {
        self.direction
    }
}

fn address_list(input: &str) -> Vec<String> {
    static ADDRESS: OnceLock<Regex> = OnceLock::new();
    let address = ADDRESS.get_or_init(|| regex(r#"[^\s<>,;"'()]+@[^\s<>,;"'()]+\.[^\s<>,;"'()]+"#));
    // The take below bounds by characters; the TypeScript slice bounds UTF-16
    // code units. Mail addresses are ASCII in practice, but regex over the
    // bounded string keeps pathological headers linear either way.
    let bounded: String = input.chars().take(20_000).collect();
    address
        .find_iter(&bounded)
        .map(|found| found.as_str().to_lowercase())
        .collect()
}

/// Addresses each account has written to, from cached Sent mail.
pub fn correspondents<'a, M, I>(messages: I) -> HashMap<String, HashSet<String>>
where
    M: SentMail + 'a,
    I: IntoIterator<Item = &'a M>,
{
    let mut known: HashMap<String, HashSet<String>> = HashMap::new();
    for mail in messages {
        if mail.sent_direction() != Some(MailDirection::Sent) {
            continue;
        }
        let input = format!("{}, {}", mail.sent_to(), mail.sent_cc().unwrap_or(""));
        for address in address_list(&input) {
            known
                .entry(mail.sent_account_id().to_string())
                .or_default()
                .insert(address);
        }
    }
    known
}

pub fn is_correspondent(
    known: &HashMap<String, HashSet<String>>,
    account_id: &str,
    address: &str,
) -> bool {
    known
        .get(account_id)
        .is_some_and(|addresses| addresses.contains(&address.to_lowercase()))
}

pub trait InboxClassified: RuleMail + SentMail {
    fn inbox_reason(&self) -> &str;
    fn inbox_label_ids(&self) -> Option<&[String]>;
}

impl InboxClassified for Mail {
    fn inbox_reason(&self) -> &str {
        &self.reason
    }
    fn inbox_label_ids(&self) -> Option<&[String]> {
        self.label_ids.as_deref()
    }
}

impl InboxClassified for MailSummary {
    fn inbox_reason(&self) -> &str {
        &self.reason
    }
    fn inbox_label_ids(&self) -> Option<&[String]> {
        self.label_ids.as_deref()
    }
}

/// People you have written to stay in Primary whatever their category looks
/// like. Only your own Teach rule can move them; assistant rules cannot.
pub fn protect_correspondent<M: InboxClassified + ?Sized>(
    tab: InboxTab,
    mail: &M,
    known: &HashMap<String, HashSet<String>>,
    rules: &[Rule],
) -> InboxTab {
    if tab == InboxTab::Primary
        || mail.sent_direction() == Some(MailDirection::Sent)
        || !is_correspondent(known, mail.sent_account_id(), mail.address())
    {
        return tab;
    }
    let rule = matching_rule(mail, rules);
    if rule.is_some_and(|rule| rule.agent_id.is_none()) {
        tab
    } else {
        InboxTab::Primary
    }
}

fn first_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

/// The inbox tab for a message. Order of trust: a Teach rule that marks the
/// sender important, personal mail, Gmail's own category, the AI sorter's
/// reason, then sender and subject patterns.
pub fn inbox_tab<M: InboxClassified + ?Sized>(mail: &M, rules: &[Rule]) -> InboxTab {
    let address = mail.address().to_lowercase();
    let rule = matching_rule(mail, rules);
    if let Some(tab) = rule.and_then(|rule| rule.tab) {
        return tab;
    }
    if rule.is_some_and(|rule| rule.category == crate::types::Category::Important) {
        return InboxTab::Primary;
    }
    let subject = first_chars(mail.subject(), CLASSIFY_TEXT_LIMIT);
    let text = first_chars(
        &format!("{} {}", subject, mail.preview()),
        CLASSIFY_TEXT_LIMIT,
    );
    if personal_pattern().is_match(&subject)
        || personal_pattern().is_match(&text)
        || password_notice(&subject)
        || password_notice(&text)
        || code_near_digits(&subject)
        || code_near_digits(&text)
    {
        return InboxTab::Primary;
    }
    if let Some(ids) = mail.inbox_label_ids() {
        for id in ids {
            if let Some(tab) = gmail_category(id) {
                return tab;
            }
        }
    }
    if let Some(tab) = reason_tab(mail.inbox_reason()) {
        return tab;
    }
    if transactions_re().is_match(&text) {
        return InboxTab::Transactions;
    }
    if social_senders_re().is_match(&address) || social_re().is_match(&text) {
        return InboxTab::Social;
    }
    if newsletter_senders_re().is_match(&address) || newsletters_re().is_match(&subject) {
        return InboxTab::Newsletters;
    }
    if promotions_re().is_match(&text) {
        return InboxTab::Promotions;
    }
    if automated_senders_re().is_match(&address) || updates_re().is_match(&subject) {
        return InboxTab::Updates;
    }
    if mail
        .inbox_reason()
        .eq_ignore_ascii_case("newsletter or promotion")
    {
        return InboxTab::Newsletters;
    }
    InboxTab::Primary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Category, Mail};

    fn mail(subject: &str, preview: &str, address: &str) -> Mail {
        Mail::new(
            "m",
            "a",
            "r",
            "Sender",
            address,
            "me@example.com",
            subject,
            preview,
            preview,
            1,
        )
    }

    #[test]
    fn security_codes_passwords_and_replies_are_primary() {
        assert_eq!(
            inbox_tab(&mail("Your verification code", "", "x@example.com"), &[]),
            InboxTab::Primary
        );
        assert_eq!(
            inbox_tab(&mail("Reset your password", "", "x@example.com"), &[]),
            InboxTab::Primary
        );
        assert_eq!(
            inbox_tab(&mail("code 482913", "", "x@example.com"), &[]),
            InboxTab::Primary
        );
        assert_eq!(
            inbox_tab(&mail("Re: lunch", "", "x@example.com"), &[]),
            InboxTab::Primary
        );
        assert!(password_notice("forgot your password"));
        assert!(code_near_digits("your code is 1234"));
    }

    #[test]
    fn gmail_categories_win_before_heuristics() {
        let mut mail = mail("Weekly sale", "discount", "x@example.com");
        mail.label_ids = Some(vec!["CATEGORY_SOCIAL".into()]);
        assert_eq!(inbox_tab(&mail, &[]), InboxTab::Social);
    }

    #[test]
    fn heuristic_tabs_match_ts_order() {
        assert_eq!(
            inbox_tab(&mail("Receipt", "payment receipt", "x@example.com"), &[]),
            InboxTab::Transactions
        );
        assert_eq!(
            inbox_tab(&mail("Hello", "mentioned you", "x@example.com"), &[]),
            InboxTab::Social
        );
        assert_eq!(
            inbox_tab(&mail("This week in Rust", "", "x@example.com"), &[]),
            InboxTab::Newsletters
        );
        assert_eq!(
            inbox_tab(&mail("Sale", "50% off today", "x@example.com"), &[]),
            InboxTab::Promotions
        );
        assert_eq!(
            inbox_tab(&mail("Build update", "", "notifications@example.com"), &[]),
            InboxTab::Updates
        );
        assert_eq!(
            inbox_tab(&mail("Hello", "ordinary note", "x@example.com"), &[]),
            InboxTab::Primary
        );
    }

    #[test]
    fn teach_rule_is_highest_trust() {
        let mail = mail("Sale", "50% off", "shop@example.com");
        let rule = Rule {
            tab: Some(InboxTab::Transactions),
            ..Rule::user("r", "shop@example.com", "x", Category::Other, 1)
        };
        assert_eq!(
            inbox_tab(&mail, std::slice::from_ref(&rule)),
            InboxTab::Transactions
        );
        let important = Rule {
            tab: None,
            category: Category::Important,
            relevance: 3,
            ..rule
        };
        assert_eq!(inbox_tab(&mail, &[important]), InboxTab::Primary);
    }

    #[test]
    fn correspondents_protect_primary_unless_user_rule_moves() {
        let mut sent = mail("hello", "", "me@example.com");
        sent.direction = Some(MailDirection::Sent);
        sent.to = "person@example.com".into();
        let known = correspondents([sent].iter());
        let mut received = mail("Sale", "50% off", "person@example.com");
        received.direction = Some(MailDirection::Received);
        assert_eq!(
            protect_correspondent(InboxTab::Promotions, &received, &known, &[]),
            InboxTab::Primary
        );
        let agent_rule = Rule {
            agent_id: Some("agent".into()),
            ..Rule::user("r", "person@example.com", "x", Category::Other, 1)
        };
        assert_eq!(
            protect_correspondent(InboxTab::Promotions, &received, &known, &[agent_rule]),
            InboxTab::Primary
        );
        let user_rule = Rule::user("r", "person@example.com", "x", Category::Other, 1);
        assert_eq!(
            protect_correspondent(InboxTab::Promotions, &received, &known, &[user_rule]),
            InboxTab::Promotions
        );
    }
}
