use serde::{Deserialize, Serialize};

use crate::Mail;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotificationPosition {
    #[default]
    BottomRight,
    BottomCenter,
    TopRight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationSound {
    #[default]
    System,
    Off,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPreferences {
    pub new_mail: bool,
    pub confirmations: bool,
    pub position: NotificationPosition,
    pub duration_ms: u32,
    pub desktop: bool,
    pub sender: bool,
    pub subject: bool,
    pub preview: bool,
    pub open_mail: bool,
    pub sound: NotificationSound,
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            new_mail: true,
            confirmations: true,
            position: NotificationPosition::BottomRight,
            duration_ms: 6000,
            desktop: true,
            sender: false,
            subject: false,
            preview: false,
            open_mail: true,
            sound: NotificationSound::System,
        }
    }
}

impl NotificationPreferences {
    pub fn validated(mut self) -> Self {
        if !matches!(self.duration_ms, 0 | 3000 | 6000 | 10000) {
            self.duration_ms = 6000;
        }
        self
    }
}

fn strip_tags(value: &str) -> String {
    let mut result = String::new();
    let mut rest = value;
    while let Some(open) = rest.find('<') {
        result.push_str(&rest[..open]);
        result.push(' ');
        let after_open = &rest[open..];
        let Some(close) = after_open.find('>') else {
            result.push_str(after_open);
            return result;
        };
        rest = &after_open[close + 1..];
    }
    result.push_str(rest);
    result
}

fn utf16_prefix(value: &str, limit: usize) -> String {
    let mut result = String::new();
    let mut units = 0;
    for ch in value.chars() {
        let width = ch.len_utf16();
        if units + width > limit {
            if width == 2 && units + 1 == limit {
                result.push('\u{fffd}');
            }
            break;
        }
        result.push(ch);
        units += width;
        if units == limit {
            break;
        }
    }
    result
}

pub fn notification_text(value: &str, limit: usize) -> String {
    let truncated = utf16_prefix(value, 8192);
    let collapsed = strip_tags(&truncated)
        .chars()
        .map(|ch| {
            if ch.is_control()
                || ('\u{202a}'..='\u{202e}').contains(&ch)
                || ('\u{2066}'..='\u{2069}').contains(&ch)
            {
                ' '
            } else {
                ch
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    utf16_prefix(&collapsed, limit)
}

#[derive(Clone, Copy)]
pub struct NotificationMail<'a> {
    pub id: &'a str,
    pub sender: &'a str,
    pub subject: &'a str,
    pub preview: &'a str,
}

impl<'a> From<&'a Mail> for NotificationMail<'a> {
    fn from(mail: &'a Mail) -> Self {
        Self {
            id: &mail.id,
            sender: &mail.sender,
            subject: &mail.subject,
            preview: &mail.preview,
        }
    }
}

pub fn sanitized_notification_mail<'a>(mail: NotificationMail<'a>) -> (String, String, String) {
    (
        notification_text(mail.sender, 120),
        notification_text(mail.subject, 160),
        notification_text(mail.preview, 200),
    )
}

pub fn mail_notice(
    mail: NotificationMail<'_>,
    preferences: &NotificationPreferences,
    privacy: bool,
) -> String {
    if privacy {
        return "1 new unread email.".into();
    }
    let (sender, subject, preview) = sanitized_notification_mail(mail);
    let lines = [
        preferences.sender.then_some(sender),
        preferences.subject.then_some(subject),
        preferences.preview.then_some(preview),
    ]
    .into_iter()
    .flatten()
    .filter(|line| !line.is_empty())
    .collect::<Vec<_>>();
    if lines.is_empty() {
        "1 new unread email.".into()
    } else {
        lines.join("\n")
    }
}

pub fn missed_schedule_notice(count: usize) -> String {
    if count == 1 {
        "1 scheduled message was missed and not sent.".into()
    } else {
        format!("{count} scheduled messages were missed and not sent.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_privacy_safe_and_validation_repairs_duration() {
        let prefs = NotificationPreferences::default();
        assert!(prefs.new_mail);
        assert!(prefs.confirmations);
        assert!(prefs.desktop);
        assert!(prefs.open_mail);
        assert!(!prefs.sender);
        assert!(!prefs.subject);
        assert!(!prefs.preview);
        assert_eq!(prefs.duration_ms, 6000);
        assert_eq!(
            NotificationPreferences {
                duration_ms: 42,
                ..prefs
            }
            .validated()
            .duration_ms,
            6000
        );
    }

    #[test]
    fn notice_sanitizes_markup_controls_and_hides_details_by_default() {
        let mut prefs = NotificationPreferences {
            sender: true,
            subject: true,
            preview: true,
            ..Default::default()
        };
        let mail = NotificationMail {
            id: "m1",
            sender: "Ada <b>Example</b>\u{202e}",
            subject: "Hello\nthere",
            preview: "<script>x</script>Preview text",
        };
        assert_eq!(mail_notice(mail, &prefs, true), "1 new unread email.");
        assert_eq!(
            mail_notice(mail, &prefs, false),
            "Ada Example\nHello there\nx Preview text"
        );
        prefs.sender = false;
        prefs.subject = false;
        prefs.preview = false;
        assert_eq!(mail_notice(mail, &prefs, false), "1 new unread email.");
    }

    #[test]
    fn notification_text_uses_utf16_unit_limits_for_astral_characters() {
        assert_eq!(notification_text("😀", 1), "\u{fffd}");
        assert_eq!(notification_text("😀", 2), "😀");
        assert_eq!(notification_text("a😀b", 2), "a\u{fffd}");
        assert_eq!(notification_text("a😀b", 3), "a😀");
    }

    #[test]
    fn missed_schedule_notice_is_content_free() {
        assert_eq!(
            missed_schedule_notice(1),
            "1 scheduled message was missed and not sent."
        );
        assert_eq!(
            missed_schedule_notice(3),
            "3 scheduled messages were missed and not sent."
        );
    }
}
