use emc2_core::{
    HeaderLine, Mail, MailAttachment, MailDirection, MailImage, bounded_mail_html,
    embedded_image_type, image_source, parse_unsubscribe, preview_text,
};
use mail_parser::{Address, HeaderValue, MessageParser, MimeHeaders};
use sha2::{Digest, Sha256};

use crate::error::{MailError, MailResult};

pub const RAW_MAIL_LIMIT: usize = 32 * 1024 * 1024;
pub const DECODED_MAIL_LIMIT: usize = 16 * 1024 * 1024;
pub const ATTACHMENT_COUNT_LIMIT: usize = 128;
pub const HEADER_COUNT_LIMIT: usize = 512;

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

fn extract_images(html: &str, inline_cids: &[(String, String)]) -> Vec<MailImage> {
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
    for (cid, filename) in inline_cids {
        if images.len() >= 50 {
            break;
        }
        let src = format!("cid:{cid}");
        if html.contains(&src) && seen.insert(src.clone()) {
            images.push(MailImage {
                src,
                alt: filename.chars().take(500).collect(),
            });
        }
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
    let mut inline_cids = Vec::new();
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
        if let Some(cid) = &content_id
            && embedded_image_type(&kind)
        {
            inline_cids.push((cid.clone(), filename.clone()));
        }
        let mut digest = Sha256::new();
        digest.update(format!("{account_id}:{remote_id}:{index}:").as_bytes());
        digest.update(part.contents());
        attachments.push(MailAttachment {
            id: format!("{:x}", digest.finalize()),
            filename,
            content_type: kind,
            size: part.len() as u64,
            unavailable: Some(true),
            content_id: Some(content_id),
            upload_id: None,
            source_index: Some(index as u32),
            remote_part: None,
            size_is_estimate: None,
        });
    }
    if decoded_bytes > DECODED_MAIL_LIMIT {
        return Err(MailError::ParseLimit);
    }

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
        &inline_cids,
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
        assert_eq!(mail.attachments.as_ref().unwrap().len(), 2);
        assert!(
            mail.html
                .as_ref()
                .unwrap()
                .as_deref()
                .unwrap()
                .contains("<img")
        );
        assert!(
            mail.images
                .as_ref()
                .unwrap()
                .iter()
                .any(|image| image.src == "cid:pix")
        );
    }

    #[test]
    fn mailto_unsubscribe_is_preserved() {
        let raw = b"From: S <s@example.com>\r\nTo: me@example.com\r\nList-Unsubscribe: <mailto:leave@example.com?subject=Goodbye&body=Please%20remove%20me>\r\n\r\nbody";
        let mail = parse_raw_message(raw, "a", "r", None).unwrap();
        assert!(matches!(mail.unsubscribe, Some(Unsubscribe::Mailto { .. })));
    }
}
