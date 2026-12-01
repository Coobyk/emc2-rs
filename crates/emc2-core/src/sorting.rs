use regex::Regex;
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fmt::{Display, Formatter};
use std::sync::OnceLock;

use crate::rules::{Rule, RuleMail, matching_rule};
use crate::types::{Category, Mail};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JevSortDecision {
    pub category: Category,
    pub relevance: u8,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortingUnavailable(pub String);

impl Display for SortingUnavailable {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for SortingUnavailable {}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

/// Local deterministic heuristic sorter. Teach rules always win.
pub fn sort_mail_local<M: RuleMail + ?Sized>(mail: &M, rules: &[Rule]) -> JevSortDecision {
    if let Some(rule) = matching_rule(mail, rules) {
        return JevSortDecision {
            category: rule.category,
            relevance: rule.relevance,
            reason: rule.instruction.clone(),
        };
    }
    let text = format!("{} {}", mail.subject(), mail.preview())
        .chars()
        .take(4096)
        .collect::<String>();
    static SECURITY: OnceLock<Regex> = OnceLock::new();
    let security = SECURITY
        .get_or_init(|| regex(r"(?i)verification|security|declined|failed|password|sign.in"));
    let lower = text.to_lowercase();
    let confirm = lower.find("confirm");
    if security.is_match(&text) || confirm.is_some_and(|at| lower[at + 7..].contains("code")) {
        return JevSortDecision {
            category: Category::Important,
            relevance: 3,
            reason: "Account or security alert".into(),
        };
    }
    static ATTENTION: OnceLock<Regex> = OnceLock::new();
    let attention = ATTENTION.get_or_init(|| regex(r"(?i)action required|please (review|reply|confirm)|meeting|invitation|itinerary|flight|deadline|invoice|receipt"));
    if attention.is_match(&text) {
        return JevSortDecision {
            category: Category::Important,
            relevance: 3,
            reason: "May need your attention".into(),
        };
    }
    static BULK: OnceLock<Regex> = OnceLock::new();
    let bulk =
        BULK.get_or_init(|| regex(r"(?i)unsubscribe|newsletter|sale|discount|promotion|% off"));
    if bulk.is_match(&text) {
        return JevSortDecision {
            category: Category::Other,
            relevance: 1,
            reason: "Newsletter or promotion".into(),
        };
    }
    JevSortDecision {
        category: Category::Important,
        relevance: 2,
        reason: "Potential personal correspondence".into(),
    }
}

pub const REASON_CRITERIA: [&str; 8] = [
    "Needs a reply",
    "Action needed",
    "Security alert",
    "Receipt",
    "Scheduling",
    "Newsletter",
    "Notification",
    "Promotion",
];

#[derive(Debug, Deserialize)]
struct SystemOneResponse {
    #[serde(rename = "model")]
    _model: String,
    answers: std::collections::HashMap<String, SystemOneAnswer>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum SystemOneAnswer {
    Choice { choice: String },
    Score { score: f64 },
}

/// Parse a System One/Jev typed answer without trusting generated prose.
pub fn parse_jev_decision(json: &str) -> Result<JevSortDecision, SortingUnavailable> {
    let failure = || {
        SortingUnavailable(
            "Jev returned an answer this app could not read. Mail was synced using local sorting."
                .into(),
        )
    };
    let response: SystemOneResponse = serde_json::from_str(json).map_err(|_| failure())?;
    let category = response.answers.get("category").ok_or_else(failure)?;
    let relevance = response.answers.get("relevance").ok_or_else(failure)?;
    let reason = response.answers.get("reason").ok_or_else(failure)?;
    let SystemOneAnswer::Choice { choice: category } = category else {
        return Err(failure());
    };
    let SystemOneAnswer::Score { score } = relevance else {
        return Err(failure());
    };
    let SystemOneAnswer::Choice { choice: reason } = reason else {
        return Err(failure());
    };
    let category = match category.as_str() {
        "important" => Category::Important,
        "other" => Category::Other,
        _ => return Err(failure()),
    };
    if !score.is_finite() {
        return Err(failure());
    }
    let relevance = ((score.round() as i64) + 1).clamp(1, 3) as u8;
    let reason = if REASON_CRITERIA.contains(&reason.as_str()) {
        reason.clone()
    } else {
        "Potential correspondence".into()
    };
    if reason.len() > 200 {
        return Err(failure());
    }
    Ok(JevSortDecision {
        category,
        relevance,
        reason,
    })
}

pub fn apply_sort_decision(mail: &mut Mail, decision: &JevSortDecision) {
    mail.category = decision.category;
    mail.relevance = decision.relevance;
    mail.reason = decision.reason.clone();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_sorter_prioritizes_rules() {
        let mail = Mail::new(
            "m",
            "a",
            "r",
            "Boss",
            "boss@example.com",
            "me@example.com",
            "sale",
            "sale",
            "sale",
            1,
        );
        let rule = Rule::user("r", "boss@example.com", "Boss mail", Category::Important, 3);
        let decision = sort_mail_local(&mail, &[rule]);
        assert_eq!(decision.reason, "Boss mail");
        assert_eq!(decision.relevance, 3);
    }

    #[test]
    fn local_sorter_matches_security_attention_bulk_and_default() {
        let mail = |subject: &str| {
            Mail::new(
                "m",
                "a",
                "r",
                "S",
                "s@example.com",
                "me@example.com",
                subject,
                subject,
                subject,
                1,
            )
        };
        assert_eq!(
            sort_mail_local(&mail("password reset"), &[]).reason,
            "Account or security alert"
        );
        assert_eq!(
            sort_mail_local(&mail("please confirm your code"), &[]).reason,
            "Account or security alert"
        );
        assert_eq!(
            sort_mail_local(&mail("meeting invitation"), &[]).reason,
            "May need your attention"
        );
        let bulk = sort_mail_local(&mail("newsletter sale"), &[]);
        assert_eq!(bulk.category, Category::Other);
        assert_eq!(bulk.relevance, 1);
        let personal = sort_mail_local(&mail("lunch tomorrow"), &[]);
        assert_eq!(personal.reason, "Potential personal correspondence");
        assert_eq!(personal.relevance, 2);
    }

    #[test]
    fn jev_parser_reads_typed_system_one_answer() {
        let parsed = parse_jev_decision(r#"{"model":"jev","answers":{"category":{"type":"choice","choice":"important"},"relevance":{"type":"score","score":1.6},"reason":{"type":"choice","choice":"Action needed"}}}"#).unwrap();
        assert_eq!(parsed.category, Category::Important);
        assert_eq!(parsed.relevance, 3);
        assert_eq!(parsed.reason, "Action needed");
    }

    #[test]
    fn jev_parser_rejects_wrong_types_and_falls_back_unknown_reason() {
        assert!(parse_jev_decision(r#"{"model":"jev","answers":{"category":{"type":"score","score":1},"relevance":{"type":"score","score":1},"reason":{"type":"choice","choice":"x"}}}"#).is_err());
        assert!(parse_jev_decision(r#"{"answers":{"category":{"type":"choice","choice":"important"},"relevance":{"type":"score","score":1},"reason":{"type":"choice","choice":"Receipt"}}}"#).is_err());
        let parsed = parse_jev_decision(r#"{"model":"jev","answers":{"category":{"type":"choice","choice":"other"},"relevance":{"type":"score","score":0},"reason":{"type":"choice","choice":" invented "}}}"#).unwrap();
        assert_eq!(parsed.reason, "Potential correspondence");
    }

    #[test]
    fn apply_decision_mutates_mail_classification() {
        let mut mail = Mail::new(
            "m",
            "a",
            "r",
            "S",
            "s@example.com",
            "me@example.com",
            "x",
            "x",
            "x",
            1,
        );
        apply_sort_decision(
            &mut mail,
            &JevSortDecision {
                category: Category::Other,
                relevance: 1,
                reason: "Promotion".into(),
            },
        );
        assert_eq!(mail.category, Category::Other);
        assert_eq!(mail.reason, "Promotion");
    }
}
