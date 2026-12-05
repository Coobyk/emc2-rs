use base64::Engine;
use emc2_core::{
    HeaderLine, Mail, MailAttachment, MailDirection, MailImage, MailInvitation, bounded_mail_html,
    image_source, parse_icalendar, parse_unsubscribe, preview_text,
};
use mail_parser::{Address, HeaderValue, MessageParser, MimeHeaders};
use sha2::{Digest, Sha256};

use crate::error::{MailError, MailResult};

/// RFC 5322 source admitted from IMAP or decoded from Gmail. The encoded Gmail
/// transport response may be larger (12 MiB) because base64 inflates the same
/// 8 MiB decoded source.
pub const RAW_MAIL_LIMIT: usize = 8 * 1024 * 1024;
pub const GMAIL_RESPONSE_LIMIT: usize = 12 * 1024 * 1024;
pub const DECODED_MAIL_LIMIT: usize = 16 * 1024 * 1024;
pub const ATTACHMENT_COUNT_LIMIT: usize = 128;
pub const HEADER_COUNT_LIMIT: usize = 512;

/// Decoded byte length of canonical padded base64, or None for non-canonical
/// input. Unused low bits in the final quantum must be zero.
pub fn canonical_base64_size(value: &str) -> Option<usize> {
    if !value.len().is_multiple_of(4)
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
    {
        return None;
    }
    let padding = if value.ends_with("==") {
        2
    } else if value.ends_with('=') {
        1
    } else {
        0
    };
    let end = value.len().checked_sub(padding)?;
    if value[..end].contains('=') || (padding != 0 && end < 2) {
        return None;
    }
    if padding != 0 {
        let bytes = value.as_bytes();
        let final_byte = bytes[end - 1];
        let alphabet_index = |byte: u8| -> Option<u8> {
            match byte {
                b'A'..=b'Z' => Some(byte - b'A'),
                b'a'..=b'z' => Some(byte - b'a' + 26),
                b'0'..=b'9' => Some(byte - b'0' + 52),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        };
        let index = alphabet_index(final_byte)?;
        if (index & if padding == 2 { 15 } else { 3 }) != 0 {
            return None;
        }
    }
    Some(value.len() / 4 * 3 - padding)
}

/// Strictly decode Gmail's base64url raw message field. Gmail responses are
/// capped before decoding so a hostile or malformed response cannot expand
/// past the parser's 8 MiB source bound.
pub fn decode_gmail_source(raw: &str) -> MailResult<Vec<u8>> {
    if raw.is_empty() {
        return Err(MailError::Parse);
    }
    if raw.len() > RAW_MAIL_LIMIT.div_ceil(3) * 4 || raw.len() > GMAIL_RESPONSE_LIMIT {
        return Err(MailError::ParseLimit);
    }
    if !raw
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'='))
        || raw.len() % 4 == 1
    {
        return Err(MailError::Parse);
    }
    let normalized: String = raw
        .chars()
        .map(|ch| match ch {
            '-' => '+',
            '_' => '/',
            _ => ch,
        })
        .collect();
    let padding = (4 - normalized.len() % 4) % 4;
    let padded = format!("{normalized}{}", "=".repeat(padding));
    if canonical_base64_size(&padded).is_none_or(|size| size > RAW_MAIL_LIMIT) {
        return Err(MailError::ParseLimit);
    }
    base64::engine::general_purpose::STANDARD
        .decode(padded)
        .map_err(|_| MailError::Parse)
}

fn first_addr(address: Option<&Address<'_>>) -> Option<(String, Option<String>)> {
    let first = address?.first()?;
    Some((
        first.address.as_deref()?.to_string(),
        first.name.as_deref().map(str::to_string),
    ))
}

fn address_text(address: Option<&Address<'_>>) -> Option<String> {
    let address = address?;
    let mut parts = Vec::new();
    for addr in address.iter() {
        let value = match (addr.name.as_deref(), addr.address.as_deref()) {
            (Some(name), Some(email)) if !name.trim().is_empty() => format!("{name} <{email}>"),
            (_, Some(email)) => email.to_string(),
            _ => continue,
        };
        parts.push(value);
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn text_values(value: &HeaderValue<'_>) -> Vec<String> {
    value
        .as_text_list()
        .map(|items| items.iter().map(|item| item.to_string()).collect())
        .unwrap_or_default()
}

fn message_date(value: Option<&mail_parser::DateTime>) -> Option<i64> {
    let value = value?;
    if !value.is_valid() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(&value.to_rfc3339())
        .ok()
        .map(|date| date.timestamp_millis())
}

fn sanitize_filename(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|ch| {
            if ch.is_control() || ch == '\u{7f}' || matches!(ch, '/' | '\\') {
                '_'
            } else {
                ch
            }
        })
        .take(255)
        .collect();
    if cleaned.is_empty() {
        "attachment".into()
    } else {
        cleaned
    }
}

fn content_type(part: &mail_parser::MessagePart<'_>) -> String {
    let Some(content_type) = part.content_type() else {
        return "application/octet-stream".into();
    };
    let subtype = content_type.subtype().unwrap_or("octet-stream");
    let value = format!("{}/{}", content_type.ctype(), subtype);
    if value.len() <= 127
        && value.split_once('/').is_some_and(|(kind, sub)| {
            !kind.is_empty()
                && !sub.is_empty()
                && kind
                    .chars()
                    .chain(sub.chars())
                    .all(|ch| ch.is_ascii_alphanumeric() || "!#$&^.+-_".contains(ch))
        })
    {
        value.to_ascii_lowercase()
    } else {
        "application/octet-stream".into()
    }
}

fn extract_images(html: &str) -> Vec<MailImage> {
    let mut images = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let lower = html.to_ascii_lowercase();
    let mut offset = 0usize;
    while images.len() < 50 {
        let Some(img_at) = lower[offset..].find("<img").map(|at| at + offset) else {
            break;
        };
        let Some(end) = lower[img_at..].find('>').map(|at| at + img_at) else {
            break;
        };
        let tag = &html[img_at..=end];
        let attr = |name: &str| -> Option<String> {
            let tag_lower = tag.to_ascii_lowercase();
            let at = tag_lower.find(name)?;
            let mut rest = &tag[at + name.len()..];
            rest = rest.trim_start();
            rest = rest.strip_prefix('=')?.trim_start();
            let quote = rest.chars().next()?;
            if quote != '"' && quote != '\'' {
                return None;
            }
            let close = rest[1..].find(quote)?;
            Some(rest[1..1 + close].to_string())
        };
        if let Some(src) = attr("src").and_then(|src| image_source(&src))
            && seen.insert(src.clone())
        {
            images.push(MailImage {
                src,
                alt: attr("alt").unwrap_or_default().chars().take(500).collect(),
            });
        }
        offset = end + 1;
    }
    images
}

/// Parse one bounded RFC 5322/MIME message into Emc²'s wire-compatible Mail shape.
pub fn parse_raw_message(
    raw: &[u8],
    account_id: &str,
    remote_id: &str,
    direction: Option<&str>,
) -> MailResult<Mail> {
    if raw.is_empty() || raw.len() > RAW_MAIL_LIMIT {
        return Err(MailError::ParseLimit);
    }
    let message = MessageParser::default()
        .parse(raw)
        .ok_or(MailError::Parse)?;
    if message.headers().len() > HEADER_COUNT_LIMIT {
        return Err(MailError::ParseLimit);
    }

    let body = message
        .body_text(0)
        .map(|body| body.into_owned())
        .unwrap_or_default();
    let html = message
        .body_html(0)
        .and_then(|html| bounded_mail_html(Some(html.as_ref())).map(str::to_string));
    let mut decoded_bytes = body.len() + html.as_deref().unwrap_or("").len();
    if message.attachment_count() > ATTACHMENT_COUNT_LIMIT {
        return Err(MailError::ParseLimit);
    }

    let mut attachments = Vec::new();
    let mut imported_attachments = 0usize;
    let mut imported_attachment_bytes = 0usize;
    for (index, part) in message.attachments().enumerate() {
        decoded_bytes += part.len();
        if decoded_bytes > DECODED_MAIL_LIMIT {
            return Err(MailError::ParseLimit);
        }
        let filename = sanitize_filename(part.attachment_name().unwrap_or("attachment"));
        let kind = content_type(part);
        let content_id = part
            .content_id()
            .map(|value| value.trim_matches(['<', '>']).trim().to_string())
            .filter(|value| !value.is_empty() && value.len() <= 500);
        let mut digest = Sha256::new();
        digest.update(format!("{account_id}:{remote_id}:{index}:").as_bytes());
        digest.update(part.contents());
        let eligible = imported_attachments < 10
            && part.len() <= 524_288
            && imported_attachment_bytes + part.len() <= 1_048_576;
        let content = eligible.then(|| part.contents().to_vec());
        if content.is_some() {
            imported_attachments += 1;
            imported_attachment_bytes += part.len();
        }
        attachments.push(MailAttachment {
            id: format!("{:x}", digest.finalize()),
            filename,
            content_type: kind,
            size: part.len() as u64,
            unavailable: (!eligible).then_some(true),
            content_id: Some(content_id),
            upload_id: None,
            source_index: Some(index as u32),
            remote_part: None,
            size_is_estimate: None,
            content,
        });
    }
    if decoded_bytes > DECODED_MAIL_LIMIT {
        return Err(MailError::ParseLimit);
    }

    let calendars: Vec<&mail_parser::MessagePart<'_>> = message
        .parts
        .iter()
        .filter(|part| content_type(part) == "text/calendar")
        .collect();
    let invitation = if calendars.len() > 1 {
        Some(MailInvitation::Unsupported {
            reason: "multiple-calendars".into(),
        })
    } else if let Some(part) = calendars.first() {
        if part.contents().len() > 128 * 1024 {
            Some(MailInvitation::Invalid {
                reason: "limit".into(),
            })
        } else {
            match std::str::from_utf8(part.contents()) {
                Ok(calendar) => Some(parse_icalendar(calendar)),
                Err(_) => Some(MailInvitation::Invalid {
                    reason: "syntax".into(),
                }),
            }
        }
    } else {
        None
    };

    let from = first_addr(message.from());
    let headers: Vec<HeaderLine> = message
        .headers_raw()
        .map(|(key, value)| HeaderLine {
            key: key.to_string(),
            line: format!("{key}: {value}"),
        })
        .collect();
    let direction = match direction {
        Some("sent") => Some(MailDirection::Sent),
        Some("received") => Some(MailDirection::Received),
        _ => None,
    };
    let date =
        message_date(message.date()).unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    let (from_address, from_name) = from.unwrap_or_else(|| (String::new(), None));
    let sender = from_name.unwrap_or_else(|| {
        if from_address.is_empty() {
            "Unknown sender".into()
        } else {
            from_address.clone()
        }
    });
    let mut mail = Mail::new(
        format!("{account_id}:{remote_id}"),
        account_id,
        remote_id,
        sender,
        from_address,
        address_text(message.to()).unwrap_or_default(),
        message.subject().unwrap_or("(No subject)"),
        preview_text(&body).chars().take(220).collect::<String>(),
        body,
        date,
    );
    mail.direction = direction.or(Some(MailDirection::Received));
    mail.unread = false;
    mail.html = Some(html);
    mail.images = Some(extract_images(
        mail.html
            .as_ref()
            .and_then(|html| html.as_deref())
            .unwrap_or(""),
    ));
    mail.message_id = message.message_id().map(str::to_string);
    mail.in_reply_to = text_values(message.in_reply_to()).first().cloned();
    mail.references = {
        let values = text_values(message.references());
        (!values.is_empty()).then_some(values)
    };
    mail.cc = address_text(message.cc());
    mail.reply_to = first_addr(message.reply_to()).map(|(address, _)| address.to_string());
    mail.attachments = (!attachments.is_empty()).then_some(attachments);
    mail.invitation = invitation;
    mail.unsubscribe = parse_unsubscribe(&headers);
    Ok(mail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use emc2_core::Unsubscribe;

    #[test]
    fn parses_plain_threading_and_unsubscribe() {
        let raw = b"From: Sender <sender@example.com>\r\nTo: Me <me@example.com>\r\nCc: Other <other@example.com>\r\nReply-To: replies@example.com\r\nSubject: Hello\r\nDate: Mon, 01 Jan 2024 10:00:00 +0000\r\nMessage-ID: <m1@example.com>\r\nIn-Reply-To: <m0@example.com>\r\nReferences: <m0@example.com> <root@example.com>\r\nList-Unsubscribe: <https://example.com/unsub>, <mailto:unsub@example.com?subject=Unsubscribe>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello there.\n";
        let mail = parse_raw_message(raw, "acct", "1:2", Some("received")).unwrap();
        assert_eq!(mail.sender, "Sender");
        assert_eq!(mail.address, "sender@example.com");
        assert_eq!(mail.body.trim_end(), "Hello there.");
        assert_eq!(mail.preview, "Hello there.");
        assert_eq!(mail.message_id.as_deref(), Some("m1@example.com"));
        assert_eq!(mail.in_reply_to.as_deref(), Some("m0@example.com"));
        assert_eq!(mail.references.as_ref().unwrap().len(), 2);
        assert_eq!(mail.reply_to.as_deref(), Some("replies@example.com"));
        assert!(matches!(mail.unsubscribe, Some(Unsubscribe::Post { .. })));
    }

    #[test]
    fn parses_attachments_and_cid_images() {
        let raw = b"From: S <s@example.com>\r\nTo: me@example.com\r\nSubject: Files\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Hi <img src=\"cid:pix\" alt=\"pixel\"></p>\r\n--x\r\nContent-Type: image/png\r\nContent-Disposition: inline; filename=pix.png\r\nContent-ID: <pix>\r\nContent-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--x\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=doc.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--x--\r\n";
        let mail = parse_raw_message(raw, "acct", "r", None).unwrap();
        let attachments = mail.attachments.as_ref().unwrap();
        assert_eq!(attachments.len(), 2);
        assert_eq!(attachments[0].unavailable, None);
        assert_eq!(attachments[0].content.as_deref(), Some(b"hello".as_slice()));
        assert_eq!(attachments[1].unavailable, None);
        assert!(
            mail.html
                .as_ref()
                .unwrap()
                .as_deref()
                .unwrap()
                .contains("<img")
        );
        assert!(mail.images.as_ref().unwrap().is_empty());
    }

    #[test]
    fn mailto_unsubscribe_is_preserved() {
        let raw = b"From: S <s@example.com>\r\nTo: me@example.com\r\nList-Unsubscribe: <mailto:leave@example.com?subject=Goodbye&body=Please%20remove%20me>\r\n\r\nbody";
        let mail = parse_raw_message(raw, "a", "r", None).unwrap();
        assert!(matches!(mail.unsubscribe, Some(Unsubscribe::Mailto { .. })));
    }
}

#[cfg(test)]
mod strict_transport_tests {
    use super::*;

    #[test]
    fn gmail_raw_requires_strict_bounded_base64url() {
        assert!(decode_gmail_source("aGVsbG8").is_ok());
        assert!(decode_gmail_source("aGVsbG8!").is_err());
        assert!(decode_gmail_source("").is_err());
        assert!(decode_gmail_source("A").is_err());
    }

    #[test]
    fn canonical_base64_rejects_nonzero_padding_bits() {
        assert_eq!(canonical_base64_size("QQ=="), Some(1));
        assert_eq!(canonical_base64_size("QR=="), None);
        assert_eq!(canonical_base64_size("QWE="), Some(2));
        assert_eq!(canonical_base64_size("QWF="), None);
    }
    #[test]
    fn parses_text_calendar_invitations_without_requiring_attachment_disposition() {
        let invitation = emc2_core::Invitation {
            uid: "incoming-1".into(),
            sequence: 0,
            method: emc2_core::InvitationMethod::Request,
            organizer: "organizer@example.com".into(),
            attendees: vec![emc2_core::InvitationAttendee {
                email: "me@example.com".into(),
                response: emc2_core::InvitationResponse::NeedsAction,
            }],
            title: "Inbound planning".into(),
            start: "2026-12-10T10:00:00.000Z".into(),
            end: "2026-12-10T11:00:00.000Z".into(),
            all_day: false,
            location: None,
            notes: None,
            meet_link: None,
        };
        let calendar = emc2_core::generate_icalendar(&invitation, "2026-12-01T12:00:00.000Z", None)
            .expect("generate invitation");
        let raw = format!(
            "From: Organizer <organizer@example.com>\r\nTo: me@example.com\r\nSubject: Invitation\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nInvitation body\r\n--x\r\nContent-Type: text/calendar; charset=utf-8; method=REQUEST\r\n\r\n{calendar}--x--\r\n"
        );
        let mail = parse_raw_message(raw.as_bytes(), "acct", "invite", Some("received"))
            .expect("parse calendar mail");
        let Some(MailInvitation::Ok { invitation: value }) = mail.invitation else {
            panic!("calendar invitation parsed");
        };
        let parsed: emc2_core::Invitation =
            serde_json::from_value(value).expect("typed invitation");
        assert_eq!(parsed.uid, "incoming-1");
        assert_eq!(parsed.title, "Inbound planning");
    }
}
