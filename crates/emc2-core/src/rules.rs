use serde::{Deserialize, Serialize};

use crate::inbox_tabs::InboxTab;
use crate::types::{
    Category, Mail, MailSummary, RuleCondition, RuleConditionFlagField, RuleConditionTextField,
    sha256_hex,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_mail_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<RuleCondition>,
    pub id: String,
    pub sender: String,
    pub instruction: String,
    pub category: Category,
    pub relevance: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<InboxTab>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
}

impl Rule {
    pub fn user(
        id: impl Into<String>,
        sender: impl Into<String>,
        instruction: impl Into<String>,
        category: Category,
        relevance: u8,
    ) -> Self {
        Self {
            created_at: None,
            excluded_mail_ids: None,
            account_id: None,
            condition: None,
            id: id.into(),
            sender: sender.into(),
            instruction: instruction.into(),
            category,
            relevance,
            tab: None,
            agent_id: None,
        }
    }
}

/// The subset of message data rule evaluation may inspect.
pub trait RuleMail {
    fn address(&self) -> &str;
    fn subject(&self) -> &str;
    fn preview(&self) -> &str;
    fn id(&self) -> Option<&str> {
        None
    }
    fn account_id(&self) -> Option<&str> {
        None
    }
    fn body(&self) -> Option<&str> {
        None
    }
    fn to(&self) -> Option<&str> {
        None
    }
    fn cc(&self) -> Option<&str> {
        None
    }
    fn has_attachments(&self) -> bool {
        false
    }

    fn body_or_preview(&self) -> &str {
        self.body()
            .filter(|body| !body.is_empty())
            .unwrap_or_else(|| self.preview())
    }
}

impl RuleMail for Mail {
    fn address(&self) -> &str {
        &self.address
    }
    fn subject(&self) -> &str {
        &self.subject
    }
    fn preview(&self) -> &str {
        &self.preview
    }
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }
    fn account_id(&self) -> Option<&str> {
        Some(&self.account_id)
    }
    fn body(&self) -> Option<&str> {
        Some(&self.body)
    }
    fn to(&self) -> Option<&str> {
        Some(&self.to)
    }
    fn cc(&self) -> Option<&str> {
        self.cc.as_deref()
    }
    fn has_attachments(&self) -> bool {
        self.attachments
            .as_ref()
            .is_some_and(|items| !items.is_empty())
    }
}

impl RuleMail for MailSummary {
    fn address(&self) -> &str {
        &self.address
    }
    fn subject(&self) -> &str {
        &self.subject
    }
    fn preview(&self) -> &str {
        &self.preview
    }
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }
    fn account_id(&self) -> Option<&str> {
        Some(&self.account_id)
    }
    fn to(&self) -> Option<&str> {
        Some(&self.to)
    }
    fn cc(&self) -> Option<&str> {
        self.cc.as_deref()
    }
    fn has_attachments(&self) -> bool {
        self.attachments
            .as_ref()
            .is_some_and(|items| !items.is_empty())
    }
}

pub fn matches_rule<M: RuleMail + ?Sized>(mail: &M, rule: &Rule) -> bool {
    if let Some(excluded) = &rule.excluded_mail_ids {
        let Some(id) = mail.id() else { return false };
        if excluded.iter().any(|excluded| excluded == id) {
            return false;
        }
    }
    if let Some(account_id) = &rule.account_id
        && mail.account_id() != Some(account_id.as_str())
    {
        return false;
    }
    if rule.sender.to_lowercase() != mail.address().to_lowercase() {
        return false;
    }
    let Some(condition) = &rule.condition else {
        return true;
    };
    match condition {
        RuleCondition::Flag {
            field: RuleConditionFlagField::HasAttachment,
        } => mail.has_attachments(),
        RuleCondition::Flag {
            field: RuleConditionFlagField::DirectQuestion,
        } => format!("{} {}", mail.subject(), mail.body_or_preview()).contains('?'),
        RuleCondition::Contains { field, contains } => {
            let value = match field {
                RuleConditionTextField::Subject => mail.subject().to_string(),
                RuleConditionTextField::Body => mail.body_or_preview().to_string(),
                RuleConditionTextField::Recipient => {
                    format!("{}, {}", mail.to().unwrap_or(""), mail.cc().unwrap_or(""))
                }
            };
            value.to_lowercase().contains(&contains.to_lowercase())
        }
    }
}

fn priority(rule: &Rule) -> u8 {
    u8::from(rule.agent_id.is_none()) * 4
        + u8::from(rule.account_id.is_some()) * 2
        + u8::from(rule.condition.is_some())
}

/// Return the highest-trust matching rule. A user's Teach rule always outranks
/// an assistant's rule; ties use newest creation and then lexical id, exactly
/// like the TypeScript implementation.
pub fn matching_rule<'a, M: RuleMail + ?Sized>(mail: &M, rules: &'a [Rule]) -> Option<&'a Rule> {
    let mut matches: Vec<&Rule> = rules
        .iter()
        .filter(|rule| matches_rule(mail, rule))
        .collect();
    matches.sort_by(|a, b| {
        priority(b)
            .cmp(&priority(a))
            .then_with(|| b.created_at.unwrap_or(0).cmp(&a.created_at.unwrap_or(0)))
            .then_with(|| a.id.cmp(&b.id))
    });
    matches.first().copied()
}

pub fn digest_json<T: Serialize + ?Sized>(value: &T) -> String {
    sha256_hex(serde_json::to_string(value).unwrap_or_default().as_bytes())
}

pub fn rules_digest(rules: &[Rule]) -> String {
    let mut sorted: Vec<&Rule> = rules.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    digest_json(&sorted)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulePreviewExample {
    pub id: String,
    pub subject: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulePreview {
    pub rule: serde_json::Value,
    pub digest: String,
    pub count: usize,
    pub examples: Vec<RulePreviewExample>,
}

/// Digest the exact preview inputs the server uses to reject stale confirmations.
pub fn rule_preview_digest<R: Serialize + ?Sized>(
    rule: &R,
    existing: &[Rule],
    examples: &[Mail],
) -> String {
    let digest_examples: Vec<serde_json::Value> = examples
        .iter()
        .map(|mail| {
            serde_json::json!([mail.id, mail.subject, mail.body, mail.to, mail.attachments])
        })
        .collect();
    digest_json(&serde_json::json!({
        "rule": rule,
        "existing": existing,
        "examples": digest_examples,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Mail, RuleConditionTextField};

    fn mail() -> Mail {
        Mail::new(
            "m1",
            "a",
            "r",
            "Boss",
            "boss@example.com",
            "me@example.com",
            "Weekly report?",
            "",
            "Can you review?",
            10,
        )
    }

    #[test]
    fn conditions_match_subject_body_recipient_question_and_attachment() {
        let mail = mail();
        let base = Rule::user("r", "boss@example.com", "x", Category::Important, 3);
        assert!(matches_rule(&mail, &base));
        assert!(matches_rule(
            &mail,
            &Rule {
                condition: Some(RuleCondition::Contains {
                    field: RuleConditionTextField::Subject,
                    contains: "weekly".into()
                }),
                ..base.clone()
            }
        ));
        assert!(matches_rule(
            &mail,
            &Rule {
                condition: Some(RuleCondition::Contains {
                    field: RuleConditionTextField::Body,
                    contains: "review".into()
                }),
                ..base.clone()
            }
        ));
        assert!(matches_rule(
            &mail,
            &Rule {
                condition: Some(RuleCondition::Contains {
                    field: RuleConditionTextField::Recipient,
                    contains: "me@example.com".into()
                }),
                ..base.clone()
            }
        ));
        assert!(matches_rule(
            &mail,
            &Rule {
                condition: Some(RuleCondition::Flag {
                    field: RuleConditionFlagField::DirectQuestion
                }),
                ..base.clone()
            }
        ));
        assert!(!matches_rule(
            &mail,
            &Rule {
                condition: Some(RuleCondition::Flag {
                    field: RuleConditionFlagField::HasAttachment
                }),
                ..base
            }
        ));
    }

    #[test]
    fn account_and_exclusions_are_honored() {
        let mail = mail();
        let base = Rule::user("r", "boss@example.com", "x", Category::Important, 3);
        assert!(!matches_rule(
            &mail,
            &Rule {
                account_id: Some("other".into()),
                ..base.clone()
            }
        ));
        assert!(matches_rule(
            &mail,
            &Rule {
                account_id: Some("a".into()),
                ..base.clone()
            }
        ));
        assert!(!matches_rule(
            &mail,
            &Rule {
                excluded_mail_ids: Some(vec!["m1".into()]),
                ..base
            }
        ));
    }

    #[test]
    fn priority_prefers_user_scope_condition_then_new_then_id() {
        let mail = mail();
        let assistant_new = Rule {
            created_at: Some(100),
            account_id: Some("a".into()),
            agent_id: Some("agent".into()),
            condition: Some(RuleCondition::Flag {
                field: RuleConditionFlagField::DirectQuestion,
            }),
            ..Rule::user("z", "boss@example.com", "agent", Category::Other, 1)
        };
        let user_old = Rule {
            created_at: Some(1),
            ..Rule::user("a", "boss@example.com", "user", Category::Important, 3)
        };
        assert_eq!(
            matching_rule(&mail, &[assistant_new.clone(), user_old.clone()])
                .unwrap()
                .id,
            "a"
        );
        let scoped = Rule {
            account_id: Some("a".into()),
            created_at: Some(2),
            ..user_old.clone()
        };
        assert_eq!(
            matching_rule(&mail, &[user_old, scoped])
                .unwrap()
                .account_id
                .as_deref(),
            Some("a")
        );
    }

    #[test]
    fn digest_is_sha256_hex() {
        let rule = Rule::user("r", "boss@example.com", "x", Category::Important, 3);
        assert_eq!(rules_digest(std::slice::from_ref(&rule)).len(), 64);
        let preview = rule_preview_digest(&rule, std::slice::from_ref(&rule), &[mail()]);
        assert_eq!(preview.len(), 64);
        let input = serde_json::json!({
            "rule": rule,
            "existing": [rule],
            "examples": [[mail().id, mail().subject, mail().body, mail().to, null]]
        });
        assert_eq!(preview, digest_json(&input));
    }
}
