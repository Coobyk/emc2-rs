use chrono::{DateTime, Utc};

use crate::{DraftAttachment, DraftContent, Mail, MailAttachment};

pub const FORWARD_ATTACHMENT_COUNT: usize = 20;
pub const FORWARD_ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
pub const FORWARD_BODY_BYTES: usize = 1_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForwardAttachmentSource {
    Stored {
        id: String,
        filename: String,
        content_type: String,
        size: u64,
    },
    Inline {
        filename: String,
        content_type: String,
        content_base64: String,
        size: u64,
    },
}

impl ForwardAttachmentSource {
    fn size(&self) -> u64 {
        match self {
            Self::Stored { size, .. } | Self::Inline { size, .. } => *size,
        }
    }

    fn draft_attachment(self) -> DraftAttachment {
        match self {
            Self::Stored {
                id,
                filename,
                content_type,
                size,
            } => DraftAttachment::Stored {
                filename,
                content_type,
                id,
                size,
            },
            Self::Inline {
                filename,
                content_type,
                content_base64,
                ..
            } => DraftAttachment::Inline {
                filename,
                content_type,
                content: content_base64,
            },
        }
    }
}

fn forward_subject(subject: &str) -> String {
    let prefixed = if subject
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("fwd:"))
    {
        subject.to_string()
    } else {
        format!("Fwd: {subject}")
    };
    prefixed
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(998)
        .collect()
}

fn forward_date(date: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(date)
        .map(|date| date.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_else(|| "Unknown".into())
}

/// Build the plain-text forward content contract. The resolver supplies only
/// attachment bytes/references whose cached identity and account have already
/// been validated; count and byte limits are applied here in source order.
pub fn forward_content_with(
    mail: &Mail,
    mut resolve: impl FnMut(&MailAttachment) -> Option<ForwardAttachmentSource>,
) -> Result<DraftContent, String> {
    let mut attachments = Vec::new();
    let mut omitted = Vec::new();
    let mut total = 0_u64;
    for file in mail.attachments.as_deref().unwrap_or(&[]) {
        let Some(source) = resolve(file) else {
            omitted.push(file.filename.clone());
            continue;
        };
        let size = source.size();
        if attachments.len() < FORWARD_ATTACHMENT_COUNT
            && total.saturating_add(size) <= FORWARD_ATTACHMENT_BYTES
        {
            total = total.saturating_add(size);
            attachments.push(source.draft_attachment());
        } else {
            omitted.push(file.filename.clone());
        }
    }
    let mut header = format!(
        "---------- Forwarded message ----------\nFrom: {} <{}>\nDate: {}\nSubject: {}\nTo: {}\n",
        mail.sender,
        mail.address,
        forward_date(mail.date),
        mail.subject,
        mail.to
    );
    if let Some(cc) = &mail.cc {
        header.push_str(&format!("Cc: {cc}\n"));
    }
    let missing = if omitted.is_empty() {
        String::new()
    } else {
        format!(
            "\n\nAttachments not included:\n{}",
            omitted
                .iter()
                .map(|name| format!("- {name}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    };
    let cached_text = if mail.body.is_empty() {
        &mail.preview
    } else {
        &mail.body
    };
    let body = format!("\n\n{header}\n{cached_text}{missing}");
    if body.len() > FORWARD_BODY_BYTES {
        return Err("Forward exceeds the compose text limit.".into());
    }
    Ok(DraftContent {
        html: None,
        invitation: None,
        cc: None,
        bcc: None,
        attachments: (!attachments.is_empty()).then_some(attachments),
        to: Vec::new(),
        subject: forward_subject(&mail.subject),
        body,
        in_reply_to: None,
        thread_id: None,
        references: None,
        send_unknown: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_content_matches_the_plain_text_contract() {
        let mut mail = Mail::new(
            "source",
            "account",
            "remote",
            "Sender",
            "sender@example.test",
            "reader@example.test",
            "Synthetic",
            "Preview",
            "Cached text",
            0,
        );
        mail.cc = Some("copy@example.test".into());
        mail.attachments = Some(vec![MailAttachment {
            id: "local".into(),
            filename: "local.txt".into(),
            content_type: "text/plain".into(),
            size: 5,
            unavailable: None,
            content_id: None,
            upload_id: None,
            source_index: None,
            remote_part: None,
            size_is_estimate: None,
            content: None,
        }]);
        let content = forward_content_with(&mail, |_| {
            Some(ForwardAttachmentSource::Inline {
                filename: "local.txt".into(),
                content_type: "text/plain".into(),
                content_base64: "aGVsbG8=".into(),
                size: 5,
            })
        })
        .expect("forward content");
        assert_eq!(content.subject, "Fwd: Synthetic");
        assert!(content.body.contains("Date: 1970-01-01T00:00:00.000Z"));
        assert!(
            content
                .body
                .contains("Cc: copy@example.test\n\nCached text")
        );
        assert_eq!(content.to, Vec::<String>::new());
        assert_eq!(content.in_reply_to, None);
        assert_eq!(content.thread_id, None);
        assert_eq!(content.references, None);
        assert!(matches!(
            content.attachments.as_deref(),
            Some([DraftAttachment::Inline { filename, .. }]) if filename == "local.txt"
        ));
    }
}
