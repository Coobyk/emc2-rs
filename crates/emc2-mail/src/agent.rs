use std::collections::{HashMap, HashSet};

use emc2_core::{
    AgentAction, AgentGrant, AgentPayload, AgentProposal, AgentProposalPayload,
    AgentProposalReceipt, AgentProposalStatus, AgentTool, Category, Conversation, DraftAttachment,
    DraftContent, InboxTab, LOCAL_EVIDENCE_CAVEAT, Mail, MailAttachment, MailDirection, Rule,
    RuleCondition, apply_sort_decision, correspondents, is_correspondent, matches_rule,
    matching_rule, sha256_hex, sort_mail_local,
};
use emc2_store::MailStore;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::MailService;
use crate::error::{MailError, MailResult};

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

const ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
const ATTACHMENT_COUNT: usize = 20;
const INLINE_ATTACHMENT_BYTES: u64 = 1024 * 1024;
const INLINE_ATTACHMENT_CONTENT_CHARS: usize = 699_052;
const PLAIN_SEND_SERIALIZED_BYTES: usize = 1_900_000;

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

// zod 4.7 string min/max/length checks count Unicode code points. Keep UTF-16
// accounting only for repository refinements that explicitly use JavaScript
// string `.length`, such as the joined draft-recipient bound.
fn codepoint_len(value: &str) -> usize {
    value.chars().count()
}

fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            ch if ch <= '\u{1f}' => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

fn push_key(out: &mut String, first: &mut bool, key: &str) {
    if !*first {
        out.push(',');
    }
    *first = false;
    push_json_string(out, key);
    out.push(':');
}

fn push_string_field(out: &mut String, first: &mut bool, key: &str, value: &str) {
    push_key(out, first, key);
    push_json_string(out, value);
}

fn push_u64_field(out: &mut String, first: &mut bool, key: &str, value: u64) {
    push_key(out, first, key);
    out.push_str(&value.to_string());
}

fn push_bool_field(out: &mut String, first: &mut bool, key: &str, value: bool) {
    push_key(out, first, key);
    out.push_str(if value { "true" } else { "false" });
}

fn push_string_array(out: &mut String, values: &[String]) {
    out.push('[');
    for (index, value) in values.iter().enumerate() {
        if index != 0 {
            out.push(',');
        }
        push_json_string(out, value);
    }
    out.push(']');
}

fn push_string_array_field(out: &mut String, first: &mut bool, key: &str, values: &[String]) {
    push_key(out, first, key);
    push_string_array(out, values);
}

fn imap_remote_part_shape(value: &str) -> bool {
    !value.is_empty()
        && value
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

// TypeScript fingerprints retain object insertion order. IMAP metadata creates
// sizeIsEstimate before remotePart, and the download update appends uploadId.
// Typed fields cannot distinguish that history from a producer that first
// introduced sizeIsEstimate during the same update, so only numeric MIME part
// syntax uses the IMAP ordering here; other shapes keep their existing order.
// A non-IMAP opaque remotePart consisting only of that syntax remains
// indistinguishable without persisting producer key-order metadata.
fn mail_attachment_json(file: &MailAttachment) -> String {
    let mut out = String::from("{");
    let mut first = true;
    let parsed_import_shape = file.source_index.is_some() || file.content_id.is_some();
    let size_estimate_before_remote = !parsed_import_shape
        && file.size_is_estimate.is_some()
        && (file.upload_id.is_none()
            || file
                .remote_part
                .as_deref()
                .is_some_and(imap_remote_part_shape));
    if parsed_import_shape {
        push_string_field(&mut out, &mut first, "id", &file.id);
        if let Some(source_index) = file.source_index {
            push_u64_field(&mut out, &mut first, "sourceIndex", u64::from(source_index));
        }
        if let Some(content_id) = &file.content_id {
            push_key(&mut out, &mut first, "contentId");
            match content_id {
                Some(content_id) => push_json_string(&mut out, content_id),
                None => out.push_str("null"),
            }
        }
        push_string_field(&mut out, &mut first, "filename", &file.filename);
        push_string_field(&mut out, &mut first, "contentType", &file.content_type);
        push_u64_field(&mut out, &mut first, "size", file.size);
    } else {
        push_string_field(&mut out, &mut first, "id", &file.id);
        push_string_field(&mut out, &mut first, "filename", &file.filename);
        push_string_field(&mut out, &mut first, "contentType", &file.content_type);
        push_u64_field(&mut out, &mut first, "size", file.size);
        if size_estimate_before_remote && let Some(size_is_estimate) = file.size_is_estimate {
            push_bool_field(&mut out, &mut first, "sizeIsEstimate", size_is_estimate);
        }
    }
    if size_estimate_before_remote {
        if let Some(remote_part) = &file.remote_part {
            push_string_field(&mut out, &mut first, "remotePart", remote_part);
        }
    } else if let Some(remote_part) = &file.remote_part {
        if parsed_import_shape {
            if let Some(unavailable) = file.unavailable {
                push_bool_field(&mut out, &mut first, "unavailable", unavailable);
            }
            if let Some(upload_id) = &file.upload_id {
                push_string_field(&mut out, &mut first, "uploadId", upload_id);
            }
            push_string_field(&mut out, &mut first, "remotePart", remote_part);
            if let Some(size_is_estimate) = file.size_is_estimate {
                push_bool_field(&mut out, &mut first, "sizeIsEstimate", size_is_estimate);
            }
            out.push('}');
            return out;
        }
        push_string_field(&mut out, &mut first, "remotePart", remote_part);
    }
    if let Some(unavailable) = file.unavailable {
        push_bool_field(&mut out, &mut first, "unavailable", unavailable);
    }
    if let Some(upload_id) = &file.upload_id {
        push_string_field(&mut out, &mut first, "uploadId", upload_id);
    }
    if (parsed_import_shape || file.upload_id.is_some())
        && !size_estimate_before_remote
        && let Some(size_is_estimate) = file.size_is_estimate
    {
        push_bool_field(&mut out, &mut first, "sizeIsEstimate", size_is_estimate);
    }
    out.push('}');
    out
}

fn fingerprint_message_json(mail: &Mail) -> String {
    let mut out = String::from("{");
    let mut first = true;
    push_string_field(&mut out, &mut first, "id", &mail.id);
    push_string_field(&mut out, &mut first, "accountId", &mail.account_id);
    push_string_field(&mut out, &mut first, "remoteId", &mail.remote_id);
    if let Some(message_id) = &mail.message_id {
        push_string_field(&mut out, &mut first, "messageId", message_id);
    }
    if let Some(in_reply_to) = &mail.in_reply_to {
        push_string_field(&mut out, &mut first, "inReplyTo", in_reply_to);
    }
    if let Some(references) = &mail.references {
        push_string_array_field(&mut out, &mut first, "references", references);
    }
    if let Some(thread_id) = &mail.thread_id {
        push_string_field(&mut out, &mut first, "threadId", thread_id);
    }
    push_string_field(&mut out, &mut first, "to", &mail.to);
    if let Some(cc) = &mail.cc {
        push_string_field(&mut out, &mut first, "cc", cc);
    }
    if let Some(reply_to) = &mail.reply_to {
        push_string_field(&mut out, &mut first, "replyTo", reply_to);
    }
    push_string_field(&mut out, &mut first, "address", &mail.address);
    push_string_field(&mut out, &mut first, "subject", &mail.subject);
    push_string_field(&mut out, &mut first, "body", &mail.body);
    if let Some(attachments) = &mail.attachments {
        push_key(&mut out, &mut first, "attachments");
        out.push('[');
        for (index, attachment) in attachments.iter().enumerate() {
            if index != 0 {
                out.push(',');
            }
            out.push_str(&mail_attachment_json(attachment));
        }
        out.push(']');
    }
    if let Some(direction) = mail.direction {
        push_string_field(
            &mut out,
            &mut first,
            "direction",
            match direction {
                MailDirection::Received => "received",
                MailDirection::Sent => "sent",
            },
        );
    }
    out.push('}');
    out
}

fn draft_attachment_json(file: &DraftAttachment) -> String {
    let mut out = String::from("{");
    let mut first = true;
    match file {
        DraftAttachment::Inline {
            filename,
            content_type,
            content,
        } => {
            push_string_field(&mut out, &mut first, "filename", filename);
            push_string_field(&mut out, &mut first, "contentType", content_type);
            push_string_field(&mut out, &mut first, "content", content);
        }
        DraftAttachment::Stored {
            filename,
            content_type,
            id,
            size,
        } => {
            push_string_field(&mut out, &mut first, "filename", filename);
            push_string_field(&mut out, &mut first, "contentType", content_type);
            push_string_field(&mut out, &mut first, "id", id);
            push_u64_field(&mut out, &mut first, "size", *size);
        }
    }
    out.push('}');
    out
}

fn plain_send_payload_json(payload: &AgentPayload) -> String {
    let mut out = String::from("{");
    let mut first = true;
    push_string_field(&mut out, &mut first, "accountId", &payload.account_id);
    push_key(&mut out, &mut first, "to");
    push_string_array(&mut out, &payload.to);
    if let Some(bcc) = &payload.bcc {
        push_string_array_field(&mut out, &mut first, "bcc", bcc);
    }
    if let Some(cc) = &payload.cc {
        push_string_array_field(&mut out, &mut first, "cc", cc);
    }
    if let Some(attachments) = &payload.attachments {
        push_key(&mut out, &mut first, "attachments");
        out.push('[');
        for (index, attachment) in attachments.iter().enumerate() {
            if index != 0 {
                out.push(',');
            }
            out.push_str(&draft_attachment_json(attachment));
        }
        out.push(']');
    }
    if let Some(references) = &payload.references {
        push_string_array_field(&mut out, &mut first, "references", references);
    }
    push_string_field(&mut out, &mut first, "subject", &payload.subject);
    push_string_field(&mut out, &mut first, "body", &payload.body);
    if let Some(in_reply_to) = &payload.in_reply_to {
        push_string_field(&mut out, &mut first, "inReplyTo", in_reply_to);
    }
    if let Some(thread_id) = &payload.thread_id {
        push_string_field(&mut out, &mut first, "threadId", thread_id);
    }
    out.push('}');
    out
}

fn base64_alphabet_value(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn canonical_base64_size(value: &str) -> Option<u64> {
    let bytes = value.as_bytes();
    if !bytes.len().is_multiple_of(4)
        || !bytes
            .iter()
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
    let end = bytes.len().saturating_sub(padding);
    if bytes[..end].contains(&b'=') || (padding != 0 && end < 2) {
        return None;
    }
    if padding != 0 {
        let bits = base64_alphabet_value(bytes[end - 1])?;
        if bits & if padding == 2 { 15 } else { 3 } != 0 {
            return None;
        }
    }
    Some((bytes.len() / 4 * 3 - padding) as u64)
}

fn valid_attachment_filename(value: &str) -> bool {
    !value.is_empty()
        && codepoint_len(value) <= 255
        && value != "."
        && value != ".."
        && !value
            .chars()
            .any(|ch| ch <= '\u{1f}' || ch == '\u{7f}' || matches!(ch, '/' | '\\' | ':'))
}

fn valid_attachment_type_part(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'_' | b'!' | b'#' | b'$' | b'&' | b'^' | b'.' | b'+' | b'-'
                )
        })
}

fn valid_attachment_content_type(value: &str) -> bool {
    codepoint_len(value) <= 127
        && value.split_once('/').is_some_and(|(kind, subtype)| {
            valid_attachment_type_part(kind) && valid_attachment_type_part(subtype)
        })
}

fn valid_zod_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36
        || ![8, 13, 18, 23].iter().all(|index| bytes[*index] == b'-')
        || !bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| matches!(index, 8 | 13 | 18 | 23) || byte.is_ascii_hexdigit())
    {
        return false;
    }
    if value == "00000000-0000-0000-0000-000000000000"
        || value == "ffffffff-ffff-ffff-ffff-ffffffffffff"
    {
        return true;
    }
    matches!(bytes[14], b'1'..=b'8')
        && matches!(bytes[19].to_ascii_lowercase(), b'8' | b'9' | b'a' | b'b')
}

fn validate_attachment_schema(file: &DraftAttachment) -> MailResult<u64> {
    let invalid = || invalid_input("Draft content is invalid.");
    match file {
        DraftAttachment::Inline {
            filename,
            content_type,
            content,
        } => {
            if !valid_attachment_filename(filename)
                || !valid_attachment_content_type(content_type)
                || codepoint_len(content) > INLINE_ATTACHMENT_CONTENT_CHARS
            {
                return Err(invalid());
            }
            let size = canonical_base64_size(content).ok_or_else(invalid)?;
            if size > 524_288 {
                return Err(invalid());
            }
            Ok(size)
        }
        DraftAttachment::Stored {
            filename,
            content_type,
            id,
            size,
        } => {
            if !valid_attachment_filename(filename)
                || !valid_attachment_content_type(content_type)
                || !valid_zod_uuid(id)
                || *size > ATTACHMENT_BYTES
            {
                return Err(invalid());
            }
            Ok(*size)
        }
    }
}

fn validate_attachment_bounds(files: &[DraftAttachment]) -> MailResult<()> {
    if files.len() > ATTACHMENT_COUNT {
        return Err(invalid_input("Draft content is invalid."));
    }
    let mut total = 0_u64;
    let mut inline_total = 0_u64;
    for file in files {
        let size = validate_attachment_schema(file)?;
        total = total
            .checked_add(size)
            .ok_or_else(|| invalid_input("Draft content is invalid."))?;
        if matches!(file, DraftAttachment::Inline { .. }) {
            inline_total = inline_total
                .checked_add(size)
                .ok_or_else(|| invalid_input("Draft content is invalid."))?;
        }
    }
    if total > ATTACHMENT_BYTES || inline_total > INLINE_ATTACHMENT_BYTES {
        return Err(invalid_input("Draft content is invalid."));
    }
    Ok(())
}

pub(crate) fn parse_draft_attachments_input(value: &Value) -> MailResult<Vec<DraftAttachment>> {
    let invalid = || invalid_input("Draft content is invalid.");
    let Some(items) = value.as_array() else {
        return Err(invalid());
    };
    let mut files = Vec::with_capacity(items.len());
    for item in items {
        let Some(object) = item.as_object() else {
            return Err(invalid());
        };
        let string_field = |key: &str| object.get(key).and_then(Value::as_str);
        let file = if object.len() == 3
            && object.contains_key("filename")
            && object.contains_key("contentType")
            && object.contains_key("content")
        {
            DraftAttachment::Inline {
                filename: string_field("filename").ok_or_else(invalid)?.into(),
                content_type: string_field("contentType").ok_or_else(invalid)?.into(),
                content: string_field("content").ok_or_else(invalid)?.into(),
            }
        } else if object.len() == 4
            && object.contains_key("filename")
            && object.contains_key("contentType")
            && object.contains_key("id")
            && object.contains_key("size")
        {
            DraftAttachment::Stored {
                filename: string_field("filename").ok_or_else(invalid)?.into(),
                content_type: string_field("contentType").ok_or_else(invalid)?.into(),
                id: string_field("id").ok_or_else(invalid)?.into(),
                size: object
                    .get("size")
                    .and_then(Value::as_u64)
                    .ok_or_else(invalid)?,
            }
        } else {
            return Err(invalid());
        };
        files.push(file);
    }
    validate_attachment_bounds(&files)?;
    Ok(files)
}

fn validate_attachment_content(attachments: Option<&[DraftAttachment]>) -> MailResult<()> {
    if let Some(attachments) = attachments {
        validate_attachment_bounds(attachments)?;
    }
    Ok(())
}

fn validate_attachment_references(
    store: &MailStore,
    account_id: &str,
    attachments: Option<&[DraftAttachment]>,
) -> MailResult<()> {
    if let Some(attachments) = attachments {
        store.validate_attachment_refs(account_id, attachments)?;
    }
    Ok(())
}

pub(crate) fn joined_utf16_len(values: &[String]) -> usize {
    if values.is_empty() {
        0
    } else {
        values.iter().map(|value| utf16_len(value)).sum::<usize>() + values.len() - 1
    }
}

fn validate_draft_payload_content(payload: &AgentPayload) -> MailResult<()> {
    let invalid = || invalid_input("Draft content is invalid.");
    if payload.html.is_some() || payload.invitation.is_some() {
        return Err(invalid_input("MCP drafts are plain text only."));
    }
    if payload.to.len() > 100
        || payload.to.iter().any(|value| codepoint_len(value) > 10_000)
        || joined_utf16_len(&payload.to) > 10_000
        || payload.cc.as_ref().is_some_and(|values| {
            values.len() > 100 || values.iter().any(|value| codepoint_len(value) > 320)
        })
        || payload.bcc.as_ref().is_some_and(|values| {
            values.len() > 100 || values.iter().any(|value| codepoint_len(value) > 320)
        })
        || codepoint_len(&payload.subject) > 998
        || codepoint_len(&payload.body) > 1_000_000
        || payload
            .in_reply_to
            .as_deref()
            .is_some_and(|value| codepoint_len(value) > 998)
        || payload
            .thread_id
            .as_deref()
            .is_some_and(|value| codepoint_len(value) > 100)
        || payload.references.as_ref().is_some_and(|values| {
            values.len() > 100 || values.iter().any(|value| codepoint_len(value) > 998)
        })
    {
        return Err(invalid());
    }
    validate_attachment_content(payload.attachments.as_deref())
}

fn validate_draft_payload(store: &MailStore, payload: &AgentPayload) -> MailResult<()> {
    validate_draft_payload_content(payload)?;
    validate_attachment_references(store, &payload.account_id, payload.attachments.as_deref())
}

fn zod_email_local(local: &str) -> bool {
    if local.is_empty() || local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return false;
    }
    let mut chars = local.chars();
    let Some(last) = chars.next_back() else {
        return false;
    };
    chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '\'' | '+' | '-' | '.'))
        && (last.is_ascii_alphanumeric() || matches!(last, '_' | '+' | '-'))
}

pub(crate) fn valid_zod_email(value: &str) -> bool {
    if codepoint_len(value) > 320 {
        return false;
    }
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    if domain.contains('@') || !zod_email_local(local) {
        return false;
    }
    let labels = domain.split('.').collect::<Vec<_>>();
    if labels.len() < 2 {
        return false;
    }
    let (final_label, preceding) = labels.split_last().unwrap();
    if final_label.len() < 2 || !final_label.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return false;
    }
    preceding.iter().all(|label| {
        let mut bytes = label.bytes();
        bytes
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn has_header_control(value: &str) -> bool {
    value.chars().any(|ch| ch <= '\u{1f}' || ch == '\u{7f}')
}

fn validate_email_list(values: &[String], max: usize) -> bool {
    values.len() <= max && values.iter().all(|value| valid_zod_email(value))
}

fn validate_send_payload_content(payload: &AgentPayload) -> MailResult<()> {
    let invalid = || invalid_input("Plain send input is invalid.");
    if payload.html.is_some() || payload.invitation.is_some() || payload.send_unknown.is_some() {
        return Err(invalid());
    }
    if payload.to.is_empty()
        || !validate_email_list(&payload.to, 100)
        || payload
            .cc
            .as_deref()
            .is_some_and(|values| !validate_email_list(values, 100))
        || payload
            .bcc
            .as_deref()
            .is_some_and(|values| !validate_email_list(values, 100))
        || codepoint_len(&payload.subject) > 998
        || has_header_control(&payload.subject)
        || codepoint_len(&payload.body) == 0
        || codepoint_len(&payload.body) > 1_000_000
        || payload
            .in_reply_to
            .as_deref()
            .is_some_and(|value| codepoint_len(value) > 998 || has_header_control(value))
        || payload
            .thread_id
            .as_deref()
            .is_some_and(|value| codepoint_len(value) > 100)
        || payload.references.as_ref().is_some_and(|values| {
            values.len() > 100
                || values
                    .iter()
                    .any(|value| codepoint_len(value) > 998 || has_header_control(value))
        })
    {
        return Err(invalid());
    }
    validate_attachment_content(payload.attachments.as_deref())?;
    if plain_send_payload_json(payload).len() > PLAIN_SEND_SERIALIZED_BYTES {
        return Err(invalid());
    }
    Ok(())
}

fn validate_send_payload(store: &MailStore, payload: &AgentPayload) -> MailResult<()> {
    validate_send_payload_content(payload)?;
    validate_attachment_references(store, &payload.account_id, payload.attachments.as_deref())
}

fn reference_keys(mail: &Mail) -> HashSet<String> {
    [mail.message_id.clone(), mail.in_reply_to.clone()]
        .into_iter()
        .flatten()
        .chain(mail.references.clone().unwrap_or_default())
        .collect()
}

/// Exact same-account conversation closure through provider thread IDs and
/// RFC message references. Thread IDs and Message-IDs never join accounts.
pub fn conversation_members(sources: &[Mail], candidates: &[Mail]) -> Vec<Mail> {
    let mut selected: HashMap<String, Mail> = sources
        .iter()
        .map(|mail| (mail.id.clone(), mail.clone()))
        .collect();
    loop {
        let mut added = false;
        for candidate in candidates {
            if selected.contains_key(&candidate.id) {
                continue;
            }
            let joins = selected.values().any(|mail| {
                mail.account_id == candidate.account_id
                    && ((mail.thread_id.is_some() && mail.thread_id == candidate.thread_id)
                        || !reference_keys(mail).is_disjoint(&reference_keys(candidate)))
            });
            if joins {
                selected.insert(candidate.id.clone(), candidate.clone());
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    let mut messages: Vec<_> = selected.into_values().collect();
    messages.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.id.cmp(&b.id)));
    messages
}

pub fn conversation(store: &MailStore, id: &str) -> MailResult<Conversation> {
    let source = store
        .get_mail(id)?
        .ok_or_else(|| MailError::NotFound("Message not found.".into()))?;
    let all = store.list_mails()?;
    let messages = conversation_members(std::slice::from_ref(&source), &all);
    let observed: HashSet<_> = messages
        .iter()
        .filter_map(|mail| mail.message_id.clone())
        .collect();
    let mut missing = Vec::new();
    for mail in &messages {
        for reference in mail
            .in_reply_to
            .iter()
            .chain(mail.references.iter().flatten())
        {
            if !observed.contains(reference) && !missing.contains(reference) {
                missing.push(reference.clone());
            }
        }
    }
    let coverage = store
        .list_coverage()?
        .into_iter()
        .find(|coverage| coverage.account_id == source.account_id);
    let mut gaps = vec![LOCAL_EVIDENCE_CAVEAT.to_string()];
    gaps.extend(
        missing
            .into_iter()
            .map(|value| format!("Referenced message unavailable: {value}")),
    );
    if coverage.is_none() {
        gaps.push("Sent evidence has not been imported.".into());
    }
    if let Some(coverage) = &coverage {
        if let Some(error) = &coverage.error {
            gaps.push(error.clone());
        }
        if coverage.truncated {
            gaps.push(format!(
                "Sent evidence is limited to {} messages.",
                coverage.bound
            ));
        }
    }
    Ok(Conversation {
        account_id: source.account_id,
        messages,
        gaps,
        coverage,
    })
}

pub fn conversation_fingerprint(store: &MailStore, id: &str) -> MailResult<String> {
    let result = conversation(store, id)?;
    let mut serialized = String::from("[");
    for (index, mail) in result.messages.iter().enumerate() {
        if index != 0 {
            serialized.push(',');
        }
        serialized.push_str(&fingerprint_message_json(mail));
    }
    serialized.push(']');
    Ok(sha256_hex(serialized.as_bytes()))
}

pub fn tool_for_action(action: AgentAction) -> AgentTool {
    match action {
        AgentAction::Send => AgentTool::ReplyToEmail,
        AgentAction::Draft => AgentTool::ProposeDraft,
        AgentAction::Archive => AgentTool::ArchiveEmail,
        AgentAction::Read => AgentTool::MarkRead,
    }
}

pub fn assert_agent(
    store: &MailStore,
    agent_id: &str,
    tool: AgentTool,
    account_id: Option<&str>,
) -> MailResult<AgentGrant> {
    let grant = store
        .list_agent_grants()?
        .into_iter()
        .find(|grant| grant.id == agent_id)
        .ok_or(MailError::Permission)?;
    if !grant.tools.contains(&tool)
        || account_id.is_some_and(|account| !grant.account_ids.iter().any(|id| id == account))
        || account_id.is_some_and(|account| store.get_account(account).ok().flatten().is_none())
    {
        return Err(MailError::Permission);
    }
    Ok(grant)
}

/// Create an immutable digest-bound agent proposal. No provider mutation,
/// sending or draft creation happens here.
pub fn propose_agent_action(
    store: &MailStore,
    agent_id: &str,
    action: AgentAction,
    payload: AgentProposalPayload,
    source_mail_id: Option<String>,
    origin: Option<String>,
) -> MailResult<AgentProposal> {
    let (account_id, source_mail_id) = match &payload {
        AgentProposalPayload::Draft(content) => (content.account_id.clone(), source_mail_id),
        AgentProposalPayload::Mail { mail_id } => {
            let mail = store
                .get_mail(mail_id)?
                .ok_or_else(|| MailError::NotFound("Message not found.".into()))?;
            (mail.account_id.clone(), Some(mail.id.clone()))
        }
    };
    if let AgentProposalPayload::Draft(content) = &payload {
        match action {
            AgentAction::Draft => validate_draft_payload(store, content)?,
            AgentAction::Send => validate_send_payload(store, content)?,
            _ => {
                return Err(MailError::InvalidInput(
                    "Proposal payload does not match its action.".into(),
                ));
            }
        }
    } else if matches!(action, AgentAction::Draft | AgentAction::Send) {
        return Err(MailError::InvalidInput(
            "Proposal payload does not match its action.".into(),
        ));
    }
    assert_agent(store, agent_id, tool_for_action(action), Some(&account_id))?;
    let source_fingerprint = if let Some(source) = &source_mail_id {
        let mail = store.get_mail(source)?.ok_or_else(|| {
            MailError::InvalidInput(
                "Choose available source messages from the permitted account.".into(),
            )
        })?;
        if mail.account_id != account_id {
            return Err(MailError::InvalidInput(
                "Choose available source messages from the permitted account.".into(),
            ));
        }
        Some(conversation_fingerprint(store, source)?)
    } else {
        None
    };
    let id = uuid::Uuid::new_v4().to_string();
    let created_at = now_ms();
    let mut proposal = AgentProposal {
        id,
        agent_id: agent_id.into(),
        account_id,
        action,
        payload,
        source_mail_id,
        source_fingerprint,
        source_changed: None,
        origin,
        digest: String::new(),
        created_at,
        status: AgentProposalStatus::Pending,
        receipt: None,
    };
    proposal.digest = emc2_store::proposal_content_digest(&proposal);
    store.save_agent_proposal(&proposal)?;
    Ok(proposal)
}

fn payload_content(payload: &AgentPayload) -> DraftContent {
    DraftContent {
        html: payload.html.clone(),
        invitation: payload.invitation.clone(),
        cc: payload.cc.clone(),
        bcc: payload.bcc.clone(),
        attachments: payload.attachments.clone(),
        to: payload.to.clone(),
        subject: payload.subject.clone(),
        body: payload.body.clone(),
        in_reply_to: payload.in_reply_to.clone(),
        thread_id: payload.thread_id.clone(),
        references: payload.references.clone(),
        send_unknown: payload.send_unknown,
    }
}

fn approval_revoked(store: &MailStore, proposal: &AgentProposal) -> MailResult<()> {
    assert_agent(
        store,
        &proposal.agent_id,
        tool_for_action(proposal.action),
        Some(&proposal.account_id),
    )?;
    if proposal.origin.as_deref() != Some("app") && !store.get_mcp_settings()?.enabled {
        return Err(MailError::Permission);
    }
    if let Some(source) = &proposal.source_mail_id
        && (store.get_mail(source)?.is_none()
            || conversation_fingerprint(store, source)?
                != proposal.source_fingerprint.as_deref().unwrap_or(""))
    {
        return Err(MailError::Conflict(
            "Conversation evidence changed. Request a fresh proposal.".into(),
        ));
    }
    Ok(())
}

/// Consume and execute one exact pending approval. Send-shaped proposals only
/// create editable drafts; this function never submits provider mail.
pub async fn approve_agent_proposal(
    store: &MailStore,
    service: &MailService,
    proposal_id: &str,
    expected_digest: &str,
) -> MailResult<AgentProposal> {
    let proposal = store
        .list_agent_proposals()?
        .into_iter()
        .find(|proposal| proposal.id == proposal_id)
        .ok_or_else(|| MailError::NotFound("Proposal not found.".into()))?;
    if proposal.status != AgentProposalStatus::Pending || proposal.digest != expected_digest {
        return Err(MailError::Conflict(
            "Proposal changed or has already been consumed.".into(),
        ));
    }
    let authorized = assert_agent(
        store,
        &proposal.agent_id,
        tool_for_action(proposal.action),
        Some(&proposal.account_id),
    )
    .is_ok();
    let current_fingerprint = if let Some(source) = &proposal.source_mail_id {
        if store.get_mail(source)?.is_none() {
            return Err(MailError::Conflict(
                "Conversation evidence changed. Request a fresh proposal.".into(),
            ));
        }
        Some(conversation_fingerprint(store, source)?)
    } else {
        None
    };
    if proposal.source_mail_id.is_some()
        && current_fingerprint.as_deref() != proposal.source_fingerprint.as_deref()
    {
        return Err(MailError::Conflict(
            "Conversation evidence changed. Request a fresh proposal.".into(),
        ));
    }
    let executing = store.consume_agent_proposal_approval(
        &proposal.id,
        expected_digest,
        current_fingerprint.as_deref(),
        authorized,
        store.get_mcp_settings()?.enabled,
    )?;

    let execute = async {
        approval_revoked(store, &executing)?;
        let mut message = "Action completed.".to_string();
        let mut draft_id = None;
        match (&executing.action, &executing.payload) {
            (AgentAction::Draft | AgentAction::Send, AgentProposalPayload::Draft(payload)) => {
                if executing.action == AgentAction::Draft {
                    validate_draft_payload_content(payload)?;
                } else {
                    validate_send_payload_content(payload)?;
                }
                let draft = store.create_draft(&payload.account_id, payload_content(payload))?;
                draft_id = Some(draft.id);
                if executing.action == AgentAction::Send {
                    message =
                        "Saved to Drafts. Not sent. Edit and send it from the composer.".into();
                }
            }
            (AgentAction::Archive, AgentProposalPayload::Mail { mail_id }) => {
                service.archive_mail(mail_id).await?;
            }
            (AgentAction::Read, AgentProposalPayload::Mail { mail_id }) => {
                service.set_unread(mail_id, false).await?;
            }
            _ => {
                return Err(MailError::InvalidInput(
                    "Proposal payload does not match its action.".into(),
                ));
            }
        }
        Ok::<_, MailError>((message, draft_id))
    };

    let (status, message, draft_id) = match execute.await {
        Ok((message, draft_id)) => (AgentProposalStatus::Succeeded, message, draft_id),
        Err(error) => (
            if matches!(error, MailError::Transport(_)) {
                AgentProposalStatus::Unknown
            } else {
                AgentProposalStatus::Failed
            },
            if matches!(error, MailError::Transport(_)) {
                "Execution outcome is uncertain. Check the source and account before proposing again.".to_string()
            } else {
                "Execution failed. Check the source and account before proposing again.".to_string()
            },
            None,
        ),
    };
    let mut completed = executing;
    completed.status = status;
    completed.receipt = Some(AgentProposalReceipt {
        at: now_ms(),
        message,
        draft_id,
    });
    store.save_agent_proposal(&completed)?;
    Ok(completed)
}

fn invalid_input(message: &str) -> MailError {
    MailError::InvalidInput(message.into())
}

fn bounded_text(value: &str, max_chars: usize) -> MailResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > max_chars {
        return Err(invalid_input("Invalid bounded text input."));
    }
    Ok(trimmed.to_string())
}

fn valid_email(value: &str) -> bool {
    if value.is_empty()
        || value.chars().count() > 320
        || value.chars().any(char::is_whitespace)
        || value.chars().any(char::is_control)
    {
        return false;
    }
    let mut parts = value.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty() && !domain.is_empty() && domain.contains('.')
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentRuleInput {
    pub account_id: String,
    pub sender: String,
    pub tab: InboxTab,
    pub reason: String,
    pub condition: Option<RuleCondition>,
}

impl AgentRuleInput {
    fn normalized(mut self) -> MailResult<Self> {
        self.account_id = bounded_text(&self.account_id, 2000)?;
        self.reason = bounded_text(&self.reason, 500)?;
        if !valid_email(&self.sender) {
            return Err(invalid_input("Choose a valid sender address."));
        }
        if let Some(RuleCondition::Contains { contains, .. }) = &mut self.condition {
            let trimmed = contains.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 300 {
                return Err(invalid_input("Choose a valid rule condition."));
            }
            *contains = trimmed.to_string();
        }
        Ok(self)
    }
}

fn rule_refused(message: &str) -> MailError {
    MailError::InvalidInput(message.into())
}

fn valid_condition_shape(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let Some(field) = object.get("field").and_then(Value::as_str) else {
        return false;
    };
    if matches!(field, "subject" | "body" | "recipient") {
        object.len() == 2
            && object
                .get("contains")
                .is_some_and(|value| value.is_string())
    } else if matches!(field, "hasAttachment" | "directQuestion") {
        object.len() == 1
    } else {
        false
    }
}

fn same_rule(left: &Rule, right: &AgentRuleInput) -> bool {
    left.account_id.as_deref() == Some(right.account_id.as_str())
        && left.sender.eq_ignore_ascii_case(&right.sender)
        && left.condition == right.condition
}

pub fn agent_rule_view(rule: &Rule) -> Value {
    let tab = rule.tab.or(match rule.category {
        Category::Important => Some(InboxTab::Primary),
        Category::Other => None,
    });
    let mut value = json!({
        "id": rule.id,
        "accountId": rule.account_id,
        "sender": rule.sender,
        "reason": rule.instruction,
        "createdBy": if rule.agent_id.is_some() { "assistant" } else { "you" },
        "createdAt": rule.created_at,
    });
    if let Some(tab) = tab {
        value["tab"] = json!(tab);
    }
    if let Some(condition) = &rule.condition {
        value["condition"] = json!(condition);
    }
    value
}

pub fn list_agent_rules(
    store: &MailStore,
    agent_id: &str,
    account_id: &str,
) -> MailResult<Vec<Value>> {
    assert_agent(
        store,
        agent_id,
        AgentTool::ManageInboxRules,
        Some(account_id),
    )?;
    let mut rules = store
        .list_rules()?
        .into_iter()
        .filter(|rule| rule.account_id.as_deref() == Some(account_id))
        .collect::<Vec<_>>();
    rules.sort_by_key(|rule| std::cmp::Reverse(rule.created_at.unwrap_or(0)));
    Ok(rules.iter().map(agent_rule_view).collect())
}

pub fn set_agent_rule(store: &MailStore, agent_id: &str, value: &Value) -> MailResult<Value> {
    if value
        .get("condition")
        .is_some_and(|condition| !valid_condition_shape(condition))
    {
        return Err(invalid_input("Invalid inbox rule input."));
    }
    let input: AgentRuleInput = serde_json::from_value(value.clone())
        .map_err(|_| invalid_input("Invalid inbox rule input."))?;
    let input = input.normalized()?;
    assert_agent(
        store,
        agent_id,
        AgentTool::ManageInboxRules,
        Some(&input.account_id),
    )?;
    let existing_rules = store.list_rules()?;
    let old = existing_rules.iter().find(|rule| same_rule(rule, &input));
    if let Some(old) = old {
        if old.agent_id.is_none() {
            return Err(rule_refused(
                "You set this rule in Teach. Assistants cannot change your rules.",
            ));
        }
        if old.agent_id.as_deref() != Some(agent_id) {
            return Err(rule_refused(
                "Another assistant set this rule. Assistants can change only their own rules.",
            ));
        }
    }
    if input.tab != InboxTab::Primary {
        let mails = store.list_mails()?;
        let known = correspondents(mails.iter());
        if is_correspondent(&known, &input.account_id, &input.sender) {
            return Err(rule_refused(
                "This sender is someone the user has written to. Their mail stays in Primary; only the user can move it.",
            ));
        }
    }
    let category = if input.tab == InboxTab::Primary {
        Category::Important
    } else {
        Category::Other
    };
    let relevance = if input.tab == InboxTab::Primary { 2 } else { 1 };
    let created_at = existing_rules
        .iter()
        .map(|rule| rule.created_at.unwrap_or(0) + 1)
        .max()
        .unwrap_or(0)
        .max(now_ms());
    let rule = Rule {
        created_at: Some(created_at),
        excluded_mail_ids: None,
        account_id: Some(input.account_id.clone()),
        condition: input.condition.clone(),
        id: old
            .map(|rule| rule.id.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        sender: input.sender.clone(),
        instruction: input.reason.clone(),
        category,
        relevance,
        tab: Some(input.tab),
        agent_id: Some(agent_id.to_string()),
    };
    store.save_rule(&rule)?;
    let rules = store.list_rules()?;
    for mail in store.list_mails()? {
        if matching_rule(&mail, &rules).is_some_and(|matched| matched.id == rule.id) {
            let mut next = mail;
            next.category = rule.category;
            next.relevance = rule.relevance;
            next.reason = rule.instruction.clone();
            store.save_mail(&next)?;
        }
    }
    Ok(agent_rule_view(&rule))
}

pub fn remove_agent_rule(store: &MailStore, agent_id: &str, id: &str) -> MailResult<Rule> {
    let rule = store
        .list_rules()?
        .into_iter()
        .find(|rule| rule.id == id)
        .filter(|rule| rule.account_id.is_some())
        .ok_or_else(|| rule_refused("Rule not found."))?;
    let account_id = rule.account_id.clone().unwrap_or_default();
    assert_agent(
        store,
        agent_id,
        AgentTool::ManageInboxRules,
        Some(&account_id),
    )?;
    if rule.agent_id.is_none() {
        return Err(rule_refused(
            "You set this rule in Teach. Assistants cannot remove your rules.",
        ));
    }
    if rule.agent_id.as_deref() != Some(agent_id) {
        return Err(rule_refused(
            "Another assistant set this rule. Assistants can remove only their own rules.",
        ));
    }
    store.delete_rule(id)?;
    let rules = store.list_rules()?;
    for mail in store.list_mails()? {
        if matches_rule(&mail, &rule) {
            let mut next = mail.clone();
            let decision = sort_mail_local(&mail, &rules);
            apply_sort_decision(&mut next, &decision);
            store.save_mail(&next)?;
        }
    }
    Ok(rule)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_closure_does_not_cross_accounts() {
        let mut a = Mail::new(
            "a:1",
            "a",
            "1",
            "S",
            "s@example.com",
            "me@example.com",
            "s",
            "p",
            "b",
            2,
        );
        a.message_id = Some("same-token".into());
        let mut b = Mail::new(
            "b:1",
            "b",
            "1",
            "S",
            "s@example.com",
            "me@example.com",
            "s",
            "p",
            "b",
            1,
        );
        b.message_id = Some("same-token".into());
        let members = conversation_members(std::slice::from_ref(&a), &[a.clone(), b]);
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].account_id, "a");
    }

    #[test]
    fn zod_string_bounds_use_codepoints_while_joined_recipients_use_utf16() {
        let astral_200 = "😀".repeat(200);
        assert_eq!(codepoint_len(&astral_200), 200);
        assert_eq!(utf16_len(&astral_200), 400);
        assert!(codepoint_len(&astral_200) <= 320);

        let joined = vec!["é".repeat(5000), "é".repeat(4999)];
        assert_eq!(joined_utf16_len(&joined), 10_000);
    }

    #[test]
    fn zod_uuid_matches_sentinel_and_uppercase_contract() {
        assert!(valid_zod_uuid("123e4567-e89b-42d3-a456-426614174000"));
        assert!(valid_zod_uuid("123E4567-E89B-42D3-A456-426614174000"));
        assert!(valid_zod_uuid("00000000-0000-0000-0000-000000000000"));
        assert!(valid_zod_uuid("ffffffff-ffff-ffff-ffff-ffffffffffff"));
        assert!(!valid_zod_uuid("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF"));
        assert!(!valid_zod_uuid("Ffffffff-ffff-ffff-ffff-ffffffffffff"));
        assert!(!valid_zod_uuid("00000000-0000-0000-0000-00000000000g"));
    }
}
