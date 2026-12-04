use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::inbox_tabs::{INBOX_TABS, InboxTab, inbox_tab, protect_correspondent};
use crate::rules::Rule;
use crate::types::{Category, Mail, MailDirection};

/// Primary is never automated: uncertain or personal mail belongs there.
pub const INBOX_AUTOPILOT_TABS: [InboxTab; 5] = [
    InboxTab::Social,
    InboxTab::Promotions,
    InboxTab::Newsletters,
    InboxTab::Transactions,
    InboxTab::Updates,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxAutopilotSettings {
    pub enabled: bool,
    pub tabs: Vec<InboxTab>,
}

impl Default for InboxAutopilotSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            tabs: vec![InboxTab::Newsletters, InboxTab::Promotions],
        }
    }
}

impl InboxAutopilotSettings {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.tabs.len() > INBOX_AUTOPILOT_TABS.len() {
            return Err("Choose each low-value Inbox category once.");
        }
        let mut seen = HashSet::new();
        for tab in &self.tabs {
            if !INBOX_AUTOPILOT_TABS.contains(tab) {
                return Err("Primary mail cannot be handled by Inbox autopilot.");
            }
            if !seen.insert(*tab) {
                return Err("Choose each Inbox category once.");
            }
        }
        if self.enabled && self.tabs.is_empty() {
            return Err("Choose at least one low-value Inbox category.");
        }
        Ok(())
    }
}

fn primary_reason(reason: &str) -> bool {
    matches!(
        reason,
        "Security alert" | "Needs a reply" | "Action needed" | "Scheduling"
    )
}

fn tab_label(tab: InboxTab) -> &'static str {
    INBOX_TABS
        .iter()
        .find(|metadata| metadata.id == tab)
        .map(|metadata| metadata.label)
        .unwrap_or("Primary")
}

/// Decide whether one newly arrived inbox message may leave the inbox locally.
/// The result is deliberately conservative: only low-relevance automated mail
/// in an explicitly enabled tab qualifies. Explicit Teach/assistant rules are a
/// sorting preference, not permission to hide that sender forever, so they opt
/// the sender out until the user handles or unhandles individual mail.
pub fn inbox_autopilot_action(
    mail: &Mail,
    rules: &[Rule],
    known: &HashMap<String, HashSet<String>>,
    settings: &InboxAutopilotSettings,
) -> Option<(InboxTab, String)> {
    if settings.validate().is_err()
        || !settings.enabled
        || mail.direction == Some(MailDirection::Sent)
        || mail.archived
        || !mail.unread
        || mail.pinned.unwrap_or(false)
        || mail.handled.is_some()
    {
        return None;
    }
    if mail.category != Category::Other || mail.relevance != 1 || primary_reason(&mail.reason) {
        return None;
    }
    if rules.iter().any(|rule| {
        rule.sender.eq_ignore_ascii_case(&mail.address)
            && (rule.account_id.is_none() || rule.account_id.as_deref() == Some(&mail.account_id))
    }) {
        return None;
    }
    let tab = protect_correspondent(inbox_tab(mail, rules), mail, known, rules);
    if !settings.tabs.contains(&tab) {
        return None;
    }
    Some((tab, format!("Inbox autopilot: {} mail", tab_label(tab))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(subject: &str, address: &str) -> Mail {
        let mut mail = Mail::new(
            "m",
            "a",
            "r",
            "Sender",
            address,
            "me@example.com",
            subject,
            "weekly digest unsubscribe",
            "weekly digest unsubscribe",
            1,
        );
        mail.category = Category::Other;
        mail.relevance = 1;
        mail.reason = "Newsletter or promotion".into();
        mail.unread = true;
        mail
    }

    #[test]
    fn autopilot_handles_only_enabled_low_value_categories() {
        let settings = InboxAutopilotSettings {
            enabled: true,
            tabs: vec![InboxTab::Newsletters],
        };
        let action = inbox_autopilot_action(
            &mail("Weekly digest", "news@substack.com"),
            &[],
            &HashMap::new(),
            &settings,
        );
        assert_eq!(action.map(|(tab, _)| tab), Some(InboxTab::Newsletters));

        let disabled = InboxAutopilotSettings {
            enabled: true,
            tabs: vec![InboxTab::Promotions],
        };
        assert_eq!(
            inbox_autopilot_action(
                &mail("Weekly digest", "news@substack.com"),
                &[],
                &HashMap::new(),
                &disabled,
            ),
            None
        );
    }

    #[test]
    fn autopilot_never_hides_important_active_rule_or_correspondent_mail() {
        let settings = InboxAutopilotSettings {
            enabled: true,
            tabs: INBOX_AUTOPILOT_TABS.to_vec(),
        };
        let mut important = mail("Weekly digest", "news@substack.com");
        important.category = Category::Important;
        assert_eq!(
            inbox_autopilot_action(&important, &[], &HashMap::new(), &settings),
            None
        );

        let mut read = mail("Weekly digest", "news@substack.com");
        read.unread = false;
        assert_eq!(
            inbox_autopilot_action(&read, &[], &HashMap::new(), &settings),
            None
        );

        let rules = vec![Rule::user(
            "rule",
            "news@substack.com",
            "Keep newsletters visible",
            Category::Other,
            1,
        )];
        assert_eq!(
            inbox_autopilot_action(
                &mail("Weekly digest", "news@substack.com"),
                &rules,
                &HashMap::new(),
                &settings,
            ),
            None
        );

        let known = HashMap::from([(
            "a".to_string(),
            HashSet::from(["news@substack.com".to_string()]),
        )]);
        assert_eq!(
            inbox_autopilot_action(
                &mail("Weekly digest", "news@substack.com"),
                &[],
                &known,
                &settings,
            ),
            None
        );
    }

    #[test]
    fn validation_rejects_duplicates_primary_and_empty_enabled_tabs() {
        for settings in [
            InboxAutopilotSettings {
                enabled: true,
                tabs: vec![InboxTab::Newsletters, InboxTab::Newsletters],
            },
            InboxAutopilotSettings {
                enabled: true,
                tabs: vec![InboxTab::Primary],
            },
            InboxAutopilotSettings {
                enabled: true,
                tabs: vec![],
            },
        ] {
            assert!(settings.validate().is_err());
        }
        assert!(InboxAutopilotSettings::default().validate().is_ok());
    }
}
