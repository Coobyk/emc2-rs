use chrono::{Datelike, TimeZone, Timelike, Utc};
use emc2_core::{Draft, DraftAttachment, OutboxState};
use rune::{Color, El, FileDialogOptions, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, State, TextArea,
    TextInput,
};

use crate::icons;
use crate::state::{AppState, AppToast, BackendCommand, ComposeMode, ComposeState, ToastKind};
use crate::theme::{Emc2Theme, FOOTER_HEIGHT, RADIUS_CONTROL, RADIUS_PANE, RADIUS_PRIMARY};

fn title_for(mode: ComposeMode) -> &'static str {
    match mode {
        ComposeMode::New => "New message",
        ComposeMode::Reply | ComposeMode::ReplyAll => "Reply",
        ComposeMode::Forward => "Forward",
    }
}

fn mark_unsaved(s: &mut AppState) {
    clear_stale_html(s);
    if let Some(compose) = &mut s.compose {
        compose.save_status = "Unsaved changes".into();
    }
}

fn close_composer(s: &mut AppState) {
    s.save_current_draft();
    s.compose = None;
}

fn discard_composer(s: &mut AppState) {
    if let Some(compose) = s.compose.clone()
        && let Some(draft_id) = compose.draft_id
    {
        if outbox_entry_blocks_draft(s, &draft_id) {
            set_compose_status(s, "Review this draft in the Outbox before deleting it.");
            return;
        }
        s.drafts.retain(|draft| draft.id != draft_id);
        s.pending_commands
            .push(BackendCommand::DeleteDraft(draft_id));
    }
    s.compose = None;
}

fn text_button(
    label: impl Into<String>,
    key: impl Into<String>,
    kit: &Kit,
    variant: ButtonVariant,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    Button::new(label)
        .variant(variant)
        .control_size(ControlSize::Regular)
        .on_press(action)
        .build(kit)
        .key(key)
}

fn composer_icon_button(
    icon: &'static rune::Icon,
    label: &'static str,
    key: &'static str,
    kit: &Kit,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    IconButton::new(icon)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Regular)
        .label(label)
        .help(label)
        .on_press(action)
        .build(kit)
        .key(key)
}

fn compose_text_input(
    edit: &rune::TextEdit,
    label: &'static str,
    placeholder: &'static str,
    key: &'static str,
    kit: &Kit,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    TextInput::new(edit)
        .width(None)
        .label(label)
        .placeholder(placeholder)
        .on_edit(select)
        .on_change(|s: &mut AppState, _| mark_unsaved(s))
        .build(kit)
        .key(key)
}

fn labeled_row(label: &'static str, child: El, theme: &Emc2Theme, kit: &Kit) -> El {
    row()
        .key(format!("compose-{label}-row"))
        .w_full()
        .min_h(36.0)
        .center_y()
        .gap(8.0)
        .child(
            text(label)
                .key("label")
                .w(62.0)
                .pl(12.0)
                .font(kit.ty.small)
                .color(theme.text_muted),
        )
        .child(child.grow(1.0).shrink().min_w(0.0).pr(8.0))
}

fn account_label(state: &AppState, account_id: &str) -> String {
    state
        .accounts
        .iter()
        .find(|account| account.id == account_id)
        .map(|account| {
            account
                .name
                .as_deref()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(account.email.as_str())
                .to_string()
        })
        .unwrap_or_else(|| "No account".into())
}

const MAX_SUBJECT_CHARS: usize = 998;
const MAX_BODY_CHARS: usize = 1_000_000;
const MAX_COMPOSE_HTML_CHARS: usize = 256_000;
const MAX_RECIPIENTS_PER_FIELD: usize = 100;
const MAX_ADDRESS_CHARS: usize = 320;
const ATTACHMENT_COUNT_LIMIT: usize = 20;
const ATTACHMENT_TOTAL_LIMIT: u64 = 25 * 1024 * 1024;
const INLINE_ATTACHMENT_LIMIT: u64 = 512 * 1024;
const INLINE_ATTACHMENT_TOTAL_LIMIT: u64 = 1024 * 1024;
const SCHEDULE_HORIZON_MS: i64 = 366 * 24 * 60 * 60 * 1000;

fn has_controls(value: &str, multiline: bool) -> bool {
    value.chars().any(|ch| {
        (ch.is_control() && (!multiline || !matches!(ch, '\n' | '\r' | '\t'))) || ch == '\u{7f}'
    })
}

fn valid_email(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty()
        || value.chars().count() > MAX_ADDRESS_CHARS
        || has_controls(value, false)
        || value.chars().any(char::is_whitespace)
        || value.matches('@').count() != 1
    {
        return false;
    }
    let mut parts = value.split('@');
    let local = parts.next().unwrap_or_default();
    let domain = parts.next().unwrap_or_default();
    !local.is_empty()
        && !domain.is_empty()
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
        && domain.split('.').all(|part| !part.is_empty())
        && local
            .chars()
            .chain(domain.chars())
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '.' | '_' | '%' | '+' | '-' | '\''))
}

fn split_recipient_input(value: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut angle_depth = 0usize;
    for ch in value.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                current.push(ch);
            }
            '<' if !quoted => {
                angle_depth += 1;
                current.push(ch);
            }
            '>' if !quoted => {
                angle_depth = angle_depth.saturating_sub(1);
                current.push(ch);
            }
            ',' | ';' if !quoted && angle_depth == 0 => {
                if !current.trim().is_empty() {
                    result.push(current.trim().to_string());
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        result.push(current.trim().to_string());
    }
    result
}

fn parse_recipients(value: &str, label: &str) -> Result<Vec<String>, String> {
    let items = split_recipient_input(value);
    if items.len() > MAX_RECIPIENTS_PER_FIELD {
        return Err(format!(
            "{label} has more than {MAX_RECIPIENTS_PER_FIELD} recipients."
        ));
    }
    let mut parsed = Vec::new();
    for item in items {
        if has_controls(&item, false) {
            return Err(format!("{label} contains control characters."));
        }
        let address = item.clone();
        if !valid_email(&address) {
            return Err(format!("{label} contains an invalid email address: {item}"));
        }
        parsed.push(address);
    }
    Ok(parsed)
}

fn attachment_size(attachment: &DraftAttachment) -> u64 {
    match attachment {
        DraftAttachment::Inline { content, .. } => {
            let len = content.len() as u64;
            let padding = u64::from(content.ends_with("=="))
                + u64::from(content.ends_with('=') && !content.ends_with("=="));
            (len / 4).saturating_mul(3).saturating_sub(padding)
        }
        DraftAttachment::Stored { size, .. } => *size,
    }
}

fn valid_attachment_name(filename: &str) -> bool {
    !filename.is_empty()
        && filename.len() <= 255
        && filename != "."
        && filename != ".."
        && !filename
            .chars()
            .any(|ch| ch.is_control() || ch == '\u{7f}' || matches!(ch, '/' | '\u{5c}' | ':'))
}

fn valid_content_type(value: &str) -> bool {
    fn token(value: &str) -> bool {
        !value.is_empty()
            && value.chars().all(|ch| {
                ch.is_ascii_alphanumeric()
                    || matches!(ch, '_' | '!' | '#' | '$' | '&' | '^' | '.' | '+' | '-')
            })
    }
    value.len() <= 127
        && value
            .split_once('/')
            .is_some_and(|(kind, subtype)| token(kind) && token(subtype))
}

fn validate_attachments(attachments: &[DraftAttachment]) -> Result<(), String> {
    if attachments.len() > ATTACHMENT_COUNT_LIMIT {
        return Err(format!("Attach at most {ATTACHMENT_COUNT_LIMIT} files."));
    }
    let mut total = 0u64;
    let mut inline_total = 0u64;
    for attachment in attachments {
        let (filename, content_type) = match attachment {
            DraftAttachment::Inline {
                filename,
                content_type,
                ..
            }
            | DraftAttachment::Stored {
                filename,
                content_type,
                ..
            } => (filename, content_type),
        };
        if !valid_attachment_name(filename) {
            return Err(format!("Attachment filename is unsafe: {filename}"));
        }
        if !valid_content_type(content_type) {
            return Err(format!(
                "Attachment content type is invalid for {filename}."
            ));
        }
        let size = attachment_size(attachment);
        total = total.saturating_add(size);
        if matches!(attachment, DraftAttachment::Inline { .. }) {
            if size > INLINE_ATTACHMENT_LIMIT {
                return Err(format!(
                    "{filename} is too large for the current inline transport."
                ));
            }
            inline_total = inline_total.saturating_add(size);
        }
    }
    if total > ATTACHMENT_TOTAL_LIMIT {
        return Err("Attachments exceed 25 MiB total.".into());
    }
    if inline_total > INLINE_ATTACHMENT_TOTAL_LIMIT {
        return Err("Inline attachments exceed 1 MiB total.".into());
    }
    Ok(())
}

fn compose_attachments(state: &AppState, compose: &ComposeState) -> Vec<DraftAttachment> {
    compose
        .draft_id
        .as_ref()
        .and_then(|id| state.drafts.iter().find(|draft| &draft.id == id))
        .and_then(|draft| draft.attachments.clone())
        .unwrap_or_default()
}

fn compose_send_unknown(state: &AppState, compose: &ComposeState) -> bool {
    compose
        .draft_id
        .as_ref()
        .and_then(|id| state.drafts.iter().find(|draft| &draft.id == id))
        .is_some_and(|draft| draft.send_unknown)
}

fn validate_send_envelope(
    state: &AppState,
    compose: &ComposeState,
    schedule_at: Option<i64>,
) -> Result<(), String> {
    if let Some(at) = schedule_at {
        let now = state.now_ms();
        if at <= now {
            return Err("Choose a future time for scheduled sending.".into());
        }
        if at > now + SCHEDULE_HORIZON_MS {
            return Err("Choose a time within one year.".into());
        }
    }
    let to = parse_recipients(&compose.to.text, "To")?;
    parse_recipients(&compose.cc.text, "Cc")?;
    parse_recipients(&compose.bcc.text, "Bcc")?;
    if to.is_empty() {
        return Err("Add at least one To recipient before sending.".into());
    }
    let subject = compose.subject.text.trim_end_matches(['\r', '\n']);
    if subject.chars().count() > MAX_SUBJECT_CHARS || has_controls(subject, false) {
        return Err("Subject must be one line of at most 998 characters.".into());
    }
    let body = compose.body.text.as_str();
    if body.trim().is_empty() {
        return Err("Write a message before sending.".into());
    }
    if body.chars().count() > MAX_BODY_CHARS || has_controls(body, true) {
        return Err("Message body is too large or contains control characters.".into());
    }
    if compose
        .in_reply_to
        .as_deref()
        .is_some_and(|value| value.chars().count() > 998 || has_controls(value, false))
        || compose
            .thread_id
            .as_deref()
            .is_some_and(|value| value.chars().count() > 100 || has_controls(value, false))
    {
        return Err("Threading metadata is invalid.".into());
    }
    validate_attachments(&compose_attachments(state, compose))?;
    if let Some(draft) = compose
        .draft_id
        .as_ref()
        .and_then(|id| state.drafts.iter().find(|draft| &draft.id == id))
        && let Some(html) = &draft.html
    {
        if html.chars().count() > MAX_COMPOSE_HTML_CHARS {
            return Err("Formatted content is too large.".into());
        }
        return Err(
            "Formatted content has not been revalidated in the plain-text composer. Edit the body to convert it to plain text before sending."
                .into(),
        );
    }
    Ok(())
}

fn set_compose_status(s: &mut AppState, value: impl Into<String>) {
    if let Some(compose) = &mut s.compose {
        compose.save_status = value.into();
    }
}

fn clear_stale_html(s: &mut AppState) {
    let Some(draft_id) = s
        .compose
        .as_ref()
        .and_then(|compose| compose.draft_id.clone())
    else {
        return;
    };
    if let Some(draft) = s.drafts.iter_mut().find(|draft| draft.id == draft_id) {
        draft.html = None;
    }
}

fn send_current_compose_validated(s: &mut AppState, schedule_at: Option<i64>) {
    let Some(compose) = s.compose.clone() else {
        return;
    };
    if compose_send_unknown(s, &compose) {
        set_compose_status(
            s,
            "Send status is uncertain. Confirmation UI is unavailable here, so this draft was not duplicated.",
        );
        return;
    }
    if let Err(error) = validate_send_envelope(s, &compose, schedule_at) {
        set_compose_status(s, format!("Not sent: {error}"));
        return;
    }
    s.send_current_compose(schedule_at);
}

fn signature_text(state: &AppState, account_id: &str) -> Option<String> {
    state
        .compose_prefs
        .signatures
        .get(account_id)
        .map(|signature| signature.trim_end_matches(['\r', '\n']).to_string())
        .filter(|signature| !signature.trim().is_empty())
}

fn signature_suffix(signature: &str) -> String {
    format!("\n\n-- \n{}", signature.trim_end_matches(['\r', '\n']))
}

fn replace_signature(body: &str, previous: Option<&str>, next: Option<&str>) -> String {
    if let Some(previous) = previous {
        let suffix = signature_suffix(previous);
        if let Some(prefix) = body.strip_suffix(&suffix) {
            return match next {
                Some(next) => format!("{prefix}{}", signature_suffix(next)),
                None => prefix.to_string(),
            };
        }
    }
    match next {
        Some(next) if !body.contains(&signature_suffix(next)) => {
            format!(
                "{}{}",
                body.trim_end_matches(['\r', '\n']),
                signature_suffix(next)
            )
        }
        _ => body.to_string(),
    }
}

fn change_compose_account_exact(s: &mut AppState) {
    let Some(compose) = s.compose.clone() else {
        return;
    };
    let Some(index) = s
        .accounts
        .iter()
        .position(|account| account.id == compose.account_id)
    else {
        return;
    };
    if s.accounts.len() < 2 {
        return;
    }
    let previous_signature = signature_text(s, &compose.account_id);
    let next_account = s.accounts[(index + 1) % s.accounts.len()].id.clone();
    let next_signature = signature_text(s, &next_account);
    if let Some(compose) = &mut s.compose {
        compose.account_id = next_account;
        compose.thread_id = None;
        compose.body.text = replace_signature(
            &compose.body.text,
            previous_signature.as_deref(),
            next_signature.as_deref(),
        );
    }
    clear_stale_html(s);
    mark_unsaved(s);
}

fn insert_template_exact(s: &mut AppState, template_id: String) {
    let Some(template) = s
        .compose_prefs
        .templates
        .iter()
        .find(|template| template.id == template_id)
        .cloned()
    else {
        return;
    };
    let account_id = s.compose.as_ref().map(|compose| compose.account_id.clone());
    let signature = account_id.as_deref().and_then(|id| signature_text(s, id));
    if let Some(compose) = &mut s.compose {
        if compose.subject.text.trim().is_empty() && !template.subject.trim().is_empty() {
            compose.subject.text = template.subject.clone();
        }
        let suffix = signature.as_deref().map(signature_suffix);
        let body = compose.body.text.clone();
        compose.body.text = match suffix
            .as_deref()
            .and_then(|suffix| body.strip_suffix(suffix).map(|prefix| (prefix, suffix)))
        {
            Some((prefix, suffix)) => format!(
                "{prefix}{}\n\n{suffix}",
                template.body.trim_end_matches(['\r', '\n'])
            ),
            None if body.trim().is_empty() => template.body.clone(),
            None => format!(
                "{}\n\n{}",
                body.trim_end_matches(['\r', '\n']),
                template.body
            ),
        };
    }
    clear_stale_html(s);
    mark_unsaved(s);
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        output.push(ALPHABET[(b0 >> 2) as usize] as char);
        output.push(ALPHABET[(((b0 & 3) << 4) | (b1 >> 4)) as usize] as char);
        output.push(if chunk.len() > 1 {
            ALPHABET[(((b1 & 15) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            ALPHABET[(b2 & 63) as usize] as char
        } else {
            '='
        });
    }
    output
}

fn content_type_for_path(path: &std::path::Path) -> String {
    match path
        .extension()
        .and_then(|item| item.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "txt" | "text" | "log" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "zip" => "application/zip",
        "json" => "application/json",
        "ics" => "text/calendar",
        _ => "application/octet-stream",
    }
    .to_string()
}

fn add_attachment_paths(s: &mut AppState, paths: &[std::path::PathBuf]) {
    if paths.is_empty() || s.compose.is_none() {
        return;
    }
    s.save_current_draft();
    let Some(draft_id) = s
        .compose
        .as_ref()
        .and_then(|compose| compose.draft_id.clone())
    else {
        set_compose_status(
            s,
            "Attachments could not be added because the draft has no id.",
        );
        return;
    };
    if s.outbox
        .iter()
        .any(|entry| entry.source_draft_id == draft_id)
    {
        set_compose_status(
            s,
            "Review this draft in the Outbox before editing attachments.",
        );
        return;
    }
    let mut attachments = s
        .drafts
        .iter()
        .find(|draft| draft.id == draft_id)
        .and_then(|draft| draft.attachments.clone())
        .unwrap_or_default();
    if attachments.len() + paths.len() > ATTACHMENT_COUNT_LIMIT {
        set_compose_status(s, format!("Attach at most {ATTACHMENT_COUNT_LIMIT} files."));
        return;
    }
    let mut added = Vec::new();
    for path in paths {
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("attachment")
            .to_string();
        if !valid_attachment_name(&filename) {
            set_compose_status(s, format!("Attachment filename is unsafe: {filename}"));
            return;
        }
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                set_compose_status(s, format!("Could not read {filename}: {error}"));
                return;
            }
        };
        if bytes.len() as u64 > INLINE_ATTACHMENT_LIMIT {
            set_compose_status(
                s,
                format!("{filename} exceeds the 512 KiB inline attachment limit."),
            );
            return;
        }
        added.push(DraftAttachment::Inline {
            filename,
            content_type: content_type_for_path(path),
            content: base64_encode(&bytes),
        });
    }
    attachments.extend(added);
    if let Err(error) = validate_attachments(&attachments) {
        set_compose_status(s, error);
        return;
    }
    let now = s.now_ms();
    if let Some(draft) = s.drafts.iter_mut().find(|draft| draft.id == draft_id) {
        draft.attachments = Some(attachments);
        draft.revision = draft.revision.saturating_add(1);
        draft.updated_at = now;
        s.pending_commands
            .push(BackendCommand::SaveDraft(draft.clone()));
    }
    set_compose_status(
        s,
        "Attachments saved locally; durable acknowledgement is unavailable.",
    );
}

fn remove_attachment(s: &mut AppState, attachment_index: usize) {
    let Some(draft_id) = s
        .compose
        .as_ref()
        .and_then(|compose| compose.draft_id.clone())
    else {
        return;
    };
    if s.outbox
        .iter()
        .any(|entry| entry.source_draft_id == draft_id)
    {
        set_compose_status(
            s,
            "Review this draft in the Outbox before editing attachments.",
        );
        return;
    }
    let now = s.now_ms();
    let mut next = None;
    if let Some(draft) = s.drafts.iter_mut().find(|draft| draft.id == draft_id)
        && let Some(attachments) = &mut draft.attachments
        && attachment_index < attachments.len()
    {
        attachments.remove(attachment_index);
        if attachments.is_empty() {
            draft.attachments = None;
        }
        draft.revision = draft.revision.saturating_add(1);
        draft.updated_at = now;
        next = Some(draft.clone());
    }
    if let Some(draft) = next {
        s.pending_commands.push(BackendCommand::SaveDraft(draft));
        set_compose_status(
            s,
            "Attachment removed locally; durable acknowledgement is unavailable.",
        );
    }
}

fn compose_toast(s: &mut AppState, message: impl Into<String>, kind: ToastKind) {
    let id = s
        .toasts
        .iter()
        .map(|toast| toast.id)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    s.toasts.push(AppToast {
        id,
        message: message.into(),
        kind,
        undo_action: None,
    });
}

fn outbox_entry_blocks_draft(state: &AppState, draft_id: &str) -> bool {
    state
        .outbox
        .iter()
        .any(|entry| entry.source_draft_id == draft_id)
}

fn resume_draft_guarded(s: &mut AppState, draft_id: String) {
    if outbox_entry_blocks_draft(s, &draft_id) {
        compose_toast(
            s,
            "Draft is in the outbox. Review the existing send attempt before editing it.",
            ToastKind::Warning,
        );
        return;
    }
    if let Some(draft) = s.drafts.iter().find(|draft| draft.id == draft_id).cloned() {
        s.compose = Some(ComposeState::from_draft(&draft));
    }
}

fn delete_draft_guarded(s: &mut AppState, draft_id: String) {
    if outbox_entry_blocks_draft(s, &draft_id) {
        compose_toast(
            s,
            "Draft is in the outbox. Review the existing send attempt before deleting it.",
            ToastKind::Warning,
        );
        return;
    }
    s.drafts.retain(|draft| draft.id != draft_id);
    s.pending_commands
        .push(BackendCommand::DeleteDraft(draft_id));
}

fn cancel_outbox_from_ui(s: &mut AppState, outbox_id: String) {
    let Some(entry) = s.outbox.iter().find(|entry| entry.id == outbox_id).cloned() else {
        return;
    };
    match entry.state {
        OutboxState::Pending | OutboxState::Failed => {
            s.pending_commands
                .push(BackendCommand::CancelOutbox(outbox_id));
            compose_toast(
                s,
                "Cancellation requested. The outbox entry stays visible until the backend confirms it.",
                ToastKind::Info,
            );
        }
        OutboxState::Unknown => compose_toast(
            s,
            "Send outcome is unknown. Check the provider before cancelling or retrying this message.",
            ToastKind::Warning,
        ),
        OutboxState::Submitting | OutboxState::Sent => compose_toast(
            s,
            "This send can no longer be cancelled.",
            ToastKind::Warning,
        ),
    }
}

fn composer_title_bar(compose: &ComposeState, theme: &Emc2Theme, kit: &Kit) -> El {
    let save_status = if compose.save_status.trim().is_empty() {
        "Not saved"
    } else {
        compose.save_status.as_str()
    };
    row()
        .key("composer-title-bar")
        .w_full()
        .h(38.0)
        .pl(14.0)
        .pr(8.0)
        .center_y()
        .gap(8.0)
        .fill(theme.raised)
        .child(
            text(title_for(compose.mode))
                .key("composer-title")
                .font(kit.ty.ui_medium)
                .color(theme.text)
                .grow(1.0)
                .shrink()
                .truncate(),
        )
        .child(
            text(save_status.to_string())
                .key("composer-save-status")
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint)
                .truncate(),
        )
        .child(composer_icon_button(
            &icons::CHEVRON_DOWN,
            "Minimize composer",
            "composer-minimize",
            kit,
            |s: &mut AppState| {
                if let Some(compose) = &mut s.compose {
                    compose.minimized = true;
                    compose.expanded = false;
                }
            },
        ))
        .child(composer_icon_button(
            &icons::EXTERNAL_LINK,
            "Expand composer",
            "composer-expand",
            kit,
            |s: &mut AppState| {
                if let Some(compose) = &mut s.compose {
                    compose.expanded = !compose.expanded;
                    compose.minimized = false;
                }
            },
        ))
        .child(composer_icon_button(
            &icons::TRASH,
            "Delete draft",
            "composer-delete-draft",
            kit,
            discard_composer,
        ))
        .child(composer_icon_button(
            &icons::CLOSE,
            "Close composer",
            "composer-close",
            kit,
            close_composer,
        ))
}

fn composer_footer(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let now = state.now_ms();
    let tomorrow_8 = tomorrow_morning(now);
    let monday_8 = next_monday_morning(now);
    let plus_two_hours = now + 2 * 60 * 60 * 1_000;
    let undo_hint = if state.undo_send_delay_secs > 0 {
        format!("Undo window: {}s", state.undo_send_delay_secs)
    } else {
        "Undo send off".to_string()
    };
    let save_status = state
        .compose
        .as_ref()
        .map(|compose| compose.save_status.clone())
        .filter(|status| !status.trim().is_empty())
        .unwrap_or_else(|| "Not saved".into());

    row()
        .key("composer-footer")
        .w_full()
        .min_h(FOOTER_HEIGHT)
        .px(10.0)
        .py(6.0)
        .center_y()
        .gap(6.0)
        .flex_wrap()
        .border_sides([1.0, 0.0, 0.0, 0.0], theme.line_subtle)
        .child(
            Button::new("Send")
                .variant(ButtonVariant::Submit)
                .control_size(ControlSize::Regular)
                .icon(&icons::SEND)
                .on_press(|s: &mut AppState| send_current_compose_validated(s, None))
                .build(kit)
                .key("compose-send")
                .radius(RADIUS_PRIMARY)
                .fill(theme.accent),
        )
        .child(text_button(
            "Tomorrow 8am",
            "compose-send-tomorrow",
            kit,
            ButtonVariant::Outline,
            move |s: &mut AppState| send_current_compose_validated(s, Some(tomorrow_8)),
        ))
        .child(text_button(
            "+2 hours",
            "compose-send-plus-two",
            kit,
            ButtonVariant::Outline,
            move |s: &mut AppState| send_current_compose_validated(s, Some(plus_two_hours)),
        ))
        .child(text_button(
            "Monday 8am",
            "compose-send-monday",
            kit,
            ButtonVariant::Outline,
            move |s: &mut AppState| send_current_compose_validated(s, Some(monday_8)),
        ))
        .child(text_button(
            "Save draft",
            "compose-save-draft",
            kit,
            ButtonVariant::GhostMuted,
            |s: &mut AppState| s.save_current_draft(),
        ))
        .child(row().grow(1.0).min_w(8.0))
        .child(
            text("Scheduled mail requires the app to be running and online.")
                .key("compose-schedule-warning")
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint)
                .truncate(),
        )
        .child(
            text(undo_hint)
                .key("compose-undo-hint")
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint)
                .truncate(),
        )
        .child(
            text(save_status)
                .key("compose-footer-save-status")
                .font(kit.ty.text_xsmall)
                .color(theme.text_muted)
                .truncate(),
        )
}

fn composer_panel(state: &AppState, compose: &ComposeState, theme: &Emc2Theme, kit: &Kit) -> El {
    if compose.minimized {
        return row()
            .key("composer-panel")
            .w(320.0)
            .h(42.0)
            .pl(14.0)
            .pr(8.0)
            .center_y()
            .gap(8.0)
            .radius(RADIUS_PANE)
            .fill(theme.raised)
            .border(1.0, theme.control_border)
            .shadow(
                8.0,
                24.0,
                Color::BLACK.alpha(if theme.is_dark { 0.35 } else { 0.16 }),
            )
            .child(
                text(title_for(compose.mode))
                    .key("composer-minimized-title")
                    .font(kit.ty.ui_medium)
                    .color(theme.text)
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .child(
                Button::new("Restore")
                    .variant(ButtonVariant::GhostMuted)
                    .control_size(ControlSize::Regular)
                    .on_press(|s: &mut AppState| {
                        if let Some(compose) = &mut s.compose {
                            compose.minimized = false;
                        }
                    })
                    .build(kit)
                    .key("composer-restore"),
            )
            .child(composer_icon_button(
                &icons::CLOSE,
                "Close composer",
                "composer-close",
                kit,
                close_composer,
            ));
    }

    let account = account_label(state, &compose.account_id);
    let account_button = Button::new(format!("From: {account}"))
        .variant(if state.accounts.len() > 1 {
            ButtonVariant::Outline
        } else {
            ButtonVariant::GhostMuted
        })
        .control_size(ControlSize::Regular)
        .on_press(change_compose_account_exact)
        .build(kit)
        .key("compose-account-picker");

    let mut fields = col()
        .key("composer-fields")
        .w_full()
        .child(labeled_row("From", account_button, theme, kit))
        .child(labeled_row(
            "To",
            compose_text_input(
                &compose.to,
                "To",
                "Recipients",
                "compose-to",
                kit,
                |s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").to,
            ),
            theme,
            kit,
        ))
        .child(
            row()
                .key("compose-cc-toggle-row")
                .w_full()
                .min_h(28.0)
                .pl(70.0)
                .center_y()
                .child(text_button(
                    if compose.show_cc_bcc {
                        "Hide Cc/Bcc"
                    } else {
                        "Cc/Bcc"
                    },
                    "compose-cc-toggle",
                    kit,
                    ButtonVariant::GhostMuted,
                    |s: &mut AppState| {
                        if let Some(compose) = &mut s.compose {
                            compose.show_cc_bcc = !compose.show_cc_bcc;
                        }
                    },
                )),
        );

    if compose.show_cc_bcc {
        fields = fields
            .child(labeled_row(
                "Cc",
                compose_text_input(
                    &compose.cc,
                    "Cc",
                    "Cc recipients",
                    "compose-cc",
                    kit,
                    |s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").cc,
                ),
                theme,
                kit,
            ))
            .child(labeled_row(
                "Bcc",
                compose_text_input(
                    &compose.bcc,
                    "Bcc",
                    "Bcc recipients",
                    "compose-bcc",
                    kit,
                    |s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").bcc,
                ),
                theme,
                kit,
            ));
    }

    fields = fields.child(labeled_row(
        "Subject",
        compose_text_input(
            &compose.subject,
            "Subject",
            "Subject",
            "compose-subject",
            kit,
            |s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").subject,
        ),
        theme,
        kit,
    ));

    let mut body_column = col()
        .key("composer-body-column")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .gap(6.0);
    if !state.compose_prefs.templates.is_empty() {
        body_column = body_column.child(
            row()
                .key("compose-templates")
                .w_full()
                .gap(6.0)
                .flex_wrap()
                .center_y()
                .child(
                    text("Templates")
                        .key("compose-templates-label")
                        .font(kit.ty.text_xsmall)
                        .color(theme.text_faint),
                )
                .children(state.compose_prefs.templates.iter().map(|template| {
                    let id = template.id.clone();
                    text_button(
                        template.name.clone(),
                        format!("compose-template-{}", template.id),
                        kit,
                        ButtonVariant::GhostMuted,
                        move |s: &mut AppState| insert_template_exact(s, id.clone()),
                    )
                })),
        );
    }

    let attachments = compose_attachments(state, compose);
    let mut attachment_list = col().key("compose-attachments").w_full().gap(4.0).child(
        row()
            .key("compose-attachment-head")
            .w_full()
            .center_y()
            .gap(6.0)
            .child(
                Button::new("Attach files")
                    .variant(ButtonVariant::GhostMuted)
                    .control_size(ControlSize::Regular)
                    .icon(&icons::ATTACH)
                    .on_press_tx(|_s: &mut AppState, tx: &mut rune::Tx| {
                        let options = FileDialogOptions {
                            title: "Attach files".into(),
                            ..Default::default()
                        };
                        tx.open_files(options, |s: &mut AppState, result, _| {
                            if let Ok(Some(paths)) = result {
                                add_attachment_paths(s, &paths);
                            }
                        });
                    })
                    .build(kit)
                    .key("compose-attach-files"),
            )
            .child(
                text(if attachments.is_empty() {
                    "No attachments".to_string()
                } else {
                    format!(
                        "{} attachment{}",
                        attachments.len(),
                        if attachments.len() == 1 { "" } else { "s" }
                    )
                })
                .key("compose-attachment-count")
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint),
            ),
    );
    for (index, attachment) in attachments.iter().enumerate() {
        let (filename, size) = match attachment {
            DraftAttachment::Inline { filename, .. } | DraftAttachment::Stored { filename, .. } => {
                (filename.clone(), attachment_size(attachment))
            }
        };
        attachment_list = attachment_list.child(
            row()
                .key(format!("compose-attachment-{index}"))
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    text(format!("{filename} · {} KiB", size.div_ceil(1024)))
                        .key("compose-attachment-name")
                        .font(kit.ty.text_xsmall)
                        .color(theme.text_secondary)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(text_button(
                    "Remove",
                    format!("compose-attachment-remove-{index}"),
                    kit,
                    ButtonVariant::GhostMuted,
                    move |s: &mut AppState| remove_attachment(s, index),
                )),
        );
    }
    body_column = body_column.child(attachment_list);

    body_column = body_column.child(
        TextArea::new(&compose.body)
            .width(None)
            .rows(8)
            .label("Message body")
            .placeholder("Write your message")
            .on_edit(|s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").body)
            .on_change(|s: &mut AppState, _| mark_unsaved(s))
            .build(kit)
            .key("compose-body")
            .grow(1.0)
            .shrink()
            .min_h(160.0),
    );

    let panel = col()
        .key("composer-panel")
        .radius(RADIUS_PANE)
        .fill(theme.surface)
        .border(1.0, theme.control_border)
        .shadow(
            12.0,
            32.0,
            Color::BLACK.alpha(if theme.is_dark { 0.42 } else { 0.18 }),
        )
        .clip_rounded(RADIUS_PANE);
    let panel = if compose.expanded {
        panel.w_frac(0.78).max_w(720.0).h_frac(0.86).max_h(700.0)
    } else {
        panel
            .w_frac(0.52)
            .min_w(360.0)
            .max_w(520.0)
            .h_frac(0.72)
            .min_h(420.0)
            .max_h(560.0)
    };
    panel
        .accepts_drag(|s: &AppState, paths| s.compose.is_some() && !paths.is_empty())
        .on_drop_files(|s: &mut AppState, paths, _| add_attachment_paths(s, paths))
        .child(composer_title_bar(compose, theme, kit))
        .child(
            col()
                .key("composer-content")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .padding(8.0)
                .gap(6.0)
                .child(fields)
                .child(body_column),
        )
        .child(composer_footer(state, theme, kit))
}

pub fn view_composer_overlay(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Option<El> {
    let compose = state.compose.as_ref()?;
    if compose.inline_under_mail_id.is_some() {
        return None;
    }
    let panel = composer_panel(state, compose, theme, kit);
    let layout = col().w_full().h_full().padding(16.0);
    let layout = if compose.expanded {
        layout.center()
    } else {
        layout.items_end().justify_end()
    };
    Some(el_overlay_root("composer-overlay", compose.expanded, theme).child(layout.child(panel)))
}

fn el_overlay_root(key: &'static str, dimmed: bool, theme: &Emc2Theme) -> El {
    let root = rune::el().key(key).absolute(0.0, 0.0).w_full().h_full();
    if dimmed {
        root.fill(theme.bg.alpha(0.36))
    } else {
        root
    }
}

pub fn view_inline_reply(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    under_mail_id: &str,
) -> Option<El> {
    let compose = state.compose.as_ref()?;
    if compose.inline_under_mail_id.as_deref() != Some(under_mail_id) {
        return None;
    }
    let now = state.now_ms();
    let tomorrow_8 = tomorrow_morning(now);
    let plus_two_hours = now + 2 * 60 * 60 * 1_000;
    Some(
        col()
            .key(format!("inline-reply-{under_mail_id}"))
            .w_full()
            .padding(10.0)
            .gap(8.0)
            .radius(RADIUS_CONTROL)
            .fill(theme.raised)
            .border(1.0, theme.control_border)
            .child(
                row()
                    .key("inline-reply-head")
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .child(
                        text(format!("To {}", compose.to.text))
                            .key("inline-reply-to")
                            .font(kit.ty.small_medium)
                            .color(theme.text_secondary)
                            .grow(1.0)
                            .shrink()
                            .truncate(),
                    )
                    .child(text_button(
                        "Pop out",
                        "inline-reply-pop-out",
                        kit,
                        ButtonVariant::Outline,
                        |s: &mut AppState| {
                            if let Some(compose) = &mut s.compose {
                                compose.inline_under_mail_id = None;
                            }
                        },
                    )),
            )
            .child(compose_text_input(
                &compose.subject,
                "Subject",
                "Subject",
                "inline-reply-subject",
                kit,
                |s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").subject,
            ))
            .child(
                TextArea::new(&compose.body)
                    .width(None)
                    .rows(5)
                    .label("Reply body")
                    .placeholder("Write your reply")
                    .on_edit(|s: &mut AppState| {
                        &mut s.compose.as_mut().expect("composer is open").body
                    })
                    .on_change(|s: &mut AppState, _| mark_unsaved(s))
                    .build(kit)
                    .key("inline-reply-body"),
            )
            .child(
                row()
                    .key("inline-reply-actions")
                    .w_full()
                    .center_y()
                    .gap(6.0)
                    .flex_wrap()
                    .child(
                        Button::new("Send")
                            .variant(ButtonVariant::Submit)
                            .control_size(ControlSize::Regular)
                            .icon(&icons::SEND)
                            .on_press(|s: &mut AppState| send_current_compose_validated(s, None))
                            .build(kit)
                            .key("inline-reply-send")
                            .radius(RADIUS_PRIMARY)
                            .fill(theme.accent),
                    )
                    .child(text_button(
                        "Tomorrow 8am",
                        "inline-send-tomorrow",
                        kit,
                        ButtonVariant::Outline,
                        move |s: &mut AppState| send_current_compose_validated(s, Some(tomorrow_8)),
                    ))
                    .child(text_button(
                        "+2 hours",
                        "inline-send-plus-two",
                        kit,
                        ButtonVariant::Outline,
                        move |s: &mut AppState| {
                            send_current_compose_validated(s, Some(plus_two_hours))
                        },
                    ))
                    .child(text_button(
                        "Save draft",
                        "inline-save-draft",
                        kit,
                        ButtonVariant::GhostMuted,
                        |s: &mut AppState| s.save_current_draft(),
                    ))
                    .child(row().grow(1.0).min_w(8.0))
                    .child(text_button(
                        "Discard",
                        "inline-reply-discard",
                        kit,
                        ButtonVariant::GhostMuted,
                        discard_composer,
                    )),
            ),
    )
}

pub fn view_drafts_page(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut page = col()
        .key("drafts-page")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(10.0)
        .child(
            text("Drafts")
                .key("drafts-title")
                .font(kit.ty.body_medium)
                .color(theme.text),
        );

    if state.accounts.len() > 1 {
        page = page.child(
            row()
                .key("draft-account-tabs")
                .w_full()
                .gap(6.0)
                .flex_wrap()
                .child(text_button(
                    "All accounts",
                    "drafts-account-all",
                    kit,
                    if state.account_filter.is_none() {
                        ButtonVariant::Contrast
                    } else {
                        ButtonVariant::GhostMuted
                    },
                    |s: &mut AppState| s.account_filter = None,
                ))
                .children(state.accounts.iter().map(|account| {
                    let id = account.id.clone();
                    let selected = state.account_filter.as_deref() == Some(account.id.as_str());
                    text_button(
                        account
                            .name
                            .as_deref()
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or(account.email.as_str()),
                        format!("drafts-account-{}", account.id),
                        kit,
                        if selected {
                            ButtonVariant::Contrast
                        } else {
                            ButtonVariant::GhostMuted
                        },
                        move |s: &mut AppState| s.account_filter = Some(id.clone()),
                    )
                })),
        );
    }

    let mut drafts: Vec<&Draft> = state
        .drafts
        .iter()
        .filter(|draft| {
            state
                .account_filter
                .as_ref()
                .is_none_or(|account| *account == draft.account_id)
        })
        .collect();
    drafts.sort_by(|left, right| {
        right
            .updated_at
            .cmp(&left.updated_at)
            .then_with(|| left.id.cmp(&right.id))
    });

    if drafts.is_empty() {
        return page.child(empty_state(
            "No drafts",
            "Saved drafts will appear here, ready to resume.",
            "drafts-empty",
            theme,
            kit,
        ));
    }

    page.child(
        col()
            .key("draft-list")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .children(
                drafts
                    .into_iter()
                    .map(|draft| draft_row(draft, state, theme, kit)),
            ),
    )
}

fn draft_row(draft: &Draft, state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let draft_id = draft.id.clone();
    let resume_id = draft.id.clone();
    let delete_id = draft.id.clone();
    let recipient = if draft.to.is_empty() {
        "No recipient".to_string()
    } else {
        state.display_text(&draft.to.join(", "), None)
    };
    let subject = if draft.subject.trim().is_empty() {
        "No subject".to_string()
    } else {
        state.display_text(&draft.subject, None)
    };
    let preview = preview_text(&draft.body, 140);
    let mut metadata = vec![
        account_label(state, &draft.account_id),
        format!("revision {}", draft.revision),
    ];
    if let Some(cc) = draft.cc.as_ref().filter(|cc| !cc.is_empty()) {
        metadata.push(format!("Cc {}", cc.len()));
    }
    let attachment_count = draft.attachments.as_ref().map_or(0, Vec::len);
    if attachment_count > 0 {
        metadata.push(format!(
            "{attachment_count} attachment{}",
            if attachment_count == 1 { "" } else { "s" }
        ));
    }
    if draft.send_unknown {
        metadata.push("send outcome unknown — do not duplicate".into());
    }
    let metadata = metadata.join(" · ");

    row()
        .key(format!("draft-row-{}", draft.id))
        .w_full()
        .min_h(58.0)
        .px(12.0)
        .py(8.0)
        .center_y()
        .gap(10.0)
        .fill(theme.surface)
        .hover(theme.hover)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.line_subtle)
        .child(
            col()
                .key("draft-summary")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .key("draft-recipient-line")
                        .w_full()
                        .center_y()
                        .gap(8.0)
                        .child(
                            text(recipient)
                                .key("draft-recipient")
                                .font(kit.ty.ui_medium)
                                .color(theme.text)
                                .grow(1.0)
                                .shrink()
                                .truncate(),
                        )
                        .child(
                            text(format_timestamp(draft.updated_at))
                                .key("draft-updated")
                                .font(kit.ty.text_xsmall)
                                .color(theme.text_faint),
                        ),
                )
                .child(
                    text(subject)
                        .key("draft-subject")
                        .font(kit.ty.ui)
                        .color(theme.text_secondary)
                        .truncate(),
                )
                .child(
                    text(preview)
                        .key("draft-preview")
                        .font(kit.ty.text_xsmall)
                        .color(theme.text_faint)
                        .truncate(),
                )
                .child(
                    text(metadata)
                        .key("draft-metadata")
                        .font(kit.ty.text_xsmall)
                        .color(if draft.send_unknown {
                            theme.warning
                        } else {
                            theme.text_faint
                        })
                        .truncate(),
                ),
        )
        .child(text_button(
            "Resume",
            format!("draft-resume-{resume_id}"),
            kit,
            ButtonVariant::Outline,
            move |s: &mut AppState| resume_draft_guarded(s, draft_id.clone()),
        ))
        .child(text_button(
            "Delete",
            format!("draft-delete-{delete_id}"),
            kit,
            ButtonVariant::GhostMuted,
            move |s: &mut AppState| delete_draft_guarded(s, delete_id.clone()),
        ))
        .on_press(move |s: &mut AppState| resume_draft_guarded(s, resume_id.clone()))
}

pub fn view_scheduled_page(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let entries: Vec<&emc2_core::OutboxStatus> = state
        .outbox
        .iter()
        .filter(|entry| {
            entry.scheduled_for.is_some()
                && (entry.state != OutboxState::Sent || entry.warning.is_some())
                && state
                    .account_filter
                    .as_ref()
                    .is_none_or(|account| *account == entry.account_id)
        })
        .collect();
    let mut page = col()
        .key("scheduled-page")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(10.0)
        .child(
            text("Scheduled")
                .key("scheduled-title")
                .font(kit.ty.body_medium)
                .color(theme.text),
        );

    if entries.iter().any(|entry| entry.review) {
        page = page.child(
            row()
                .key("scheduled-review-banner")
                .w_full()
                .padding(10.0)
                .radius(RADIUS_CONTROL)
                .fill(theme.warning_soft)
                .border(1.0, theme.warning)
                .child(
                    text("Restarted or missed schedule — review before sending")
                        .key("scheduled-review-copy")
                        .font(kit.ty.small_medium)
                        .color(theme.warning)
                        .wrap()
                        .w_full(),
                ),
        );
    }

    if entries.is_empty() {
        return page.child(empty_state(
            "Nothing scheduled",
            "Messages you send later will appear here with their delivery state.",
            "scheduled-empty",
            theme,
            kit,
        ));
    }

    page.child(
        col()
            .key("scheduled-list")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .children(
                entries
                    .into_iter()
                    .map(|entry| scheduled_row(entry, state, theme, kit)),
            ),
    )
}

fn scheduled_row(
    entry: &emc2_core::OutboxStatus,
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    let cancel_id = entry.id.clone();
    let edit_id = entry.id.clone();
    let source_draft = state
        .drafts
        .iter()
        .find(|draft| draft.id == entry.source_draft_id)
        .cloned();
    let (badge, badge_fill, badge_ink) = match entry.state {
        OutboxState::Pending => ("Pending", theme.accent_soft, theme.accent_ink),
        OutboxState::Submitting => ("Submitting", theme.accent_soft, theme.accent_ink),
        OutboxState::Sent => ("Sent", theme.success_soft, theme.success),
        OutboxState::Failed => ("Failed", theme.danger_soft, theme.danger),
        OutboxState::Unknown => ("Unknown", theme.warning_soft, theme.warning),
    };
    let badge = if entry.review && entry.state != OutboxState::Sent {
        "Review needed"
    } else {
        badge
    };
    let account = account_label(state, &entry.account_id);
    let when = entry.scheduled_for.unwrap_or(entry.due_at);
    let subject = source_draft
        .as_ref()
        .map(|draft| {
            if draft.subject.trim().is_empty() {
                "No subject".to_string()
            } else {
                state.display_text(&draft.subject, None)
            }
        })
        .unwrap_or_else(|| format!("Draft {}", entry.source_draft_id));
    let recipients = source_draft
        .as_ref()
        .map(|draft| state.display_text(&draft.to.join(", "), None))
        .filter(|to| !to.trim().is_empty())
        .unwrap_or_else(|| "Recipients unavailable locally".to_string());

    let edit_state = if source_draft.is_some() {
        State::Rest
    } else {
        State::Disabled
    };
    let edit_button = {
        let mut button = Button::new("Edit back to draft")
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Regular);
        if source_draft.is_none() {
            button = button.state(edit_state);
        }
        button
            .on_press(move |s: &mut AppState| cancel_outbox_from_ui(s, edit_id.clone()))
            .build(kit)
            .key(format!("scheduled-edit-{}", entry.id))
    };

    col()
        .key(format!("scheduled-row-{}", entry.id))
        .w_full()
        .padding(12.0)
        .gap(7.0)
        .fill(theme.surface)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.line_subtle)
        .child(
            row()
                .key("scheduled-heading")
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(subject)
                        .key("scheduled-subject")
                        .font(kit.ty.ui_medium)
                        .color(theme.text)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(
                    text(badge)
                        .key("scheduled-state-badge")
                        .font(kit.ty.text_xsmall_medium)
                        .color(badge_ink)
                        .py(2.0)
                        .px(6.0)
                        .radius(4.0)
                        .fill(badge_fill),
                ),
        )
        .child(
            text(format!(
                "{recipients} · {account} · {}",
                format_timestamp(when)
            ))
            .key("scheduled-meta")
            .font(kit.ty.text_xsmall)
            .color(theme.text_secondary)
            .wrap()
            .w_full(),
        )
        .children(entry.warning.as_deref().map(|warning| {
            text(format!("Warning: {warning}"))
                .key("scheduled-warning")
                .font(kit.ty.text_xsmall)
                .color(theme.warning)
                .wrap()
                .w_full()
        }))
        .child(
            row()
                .key("scheduled-actions")
                .w_full()
                .justify_end()
                .center_y()
                .gap(6.0)
                .child(edit_button)
                .child(text_button(
                    "Cancel",
                    format!("scheduled-cancel-{}", entry.id),
                    kit,
                    ButtonVariant::GhostMuted,
                    move |s: &mut AppState| cancel_outbox_from_ui(s, cancel_id.clone()),
                )),
        )
}

fn empty_state(
    title: &'static str,
    message: &'static str,
    key: &'static str,
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .center()
        .padding(24.0)
        .gap(8.0)
        .child(
            rune::icon(&icons::DRAFTS, 28.0)
                .key("empty-icon")
                .color(theme.text_faint)
                .padding(10.0)
                .radius(RADIUS_PANE)
                .fill(theme.raised),
        )
        .child(
            text(title)
                .key("empty-title")
                .font(kit.ty.body_medium)
                .color(theme.text),
        )
        .child(
            text(message)
                .key("empty-message")
                .font(kit.ty.ui)
                .color(theme.text_muted)
                .align(rune::Align::Center)
                .wrap()
                .max_w(360.0),
        )
}

fn preview_text(body: &str, limit: usize) -> String {
    let compact = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() <= limit {
        compact
    } else {
        let mut value: String = compact.chars().take(limit.saturating_sub(1)).collect();
        value.push('…');
        value
    }
}

fn format_timestamp(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms)
        .single()
        .map(|time| time.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_else(|| "Unknown time".into())
}

fn next_monday_morning(now_ms: i64) -> i64 {
    let now = Utc
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Utc::now);
    let weekday = now.weekday().num_days_from_monday() as i64;
    let mut days = (7 - weekday) % 7;
    if days == 0 && now.hour() >= 8 {
        days = 7;
    }
    (now.date_naive() + chrono::Duration::days(days))
        .and_hms_opt(8, 0, 0)
        .and_then(|time| Utc.from_local_datetime(&time).single())
        .map(|time| time.timestamp_millis())
        .unwrap_or(now_ms + 7 * 24 * 60 * 60 * 1_000)
}

fn tomorrow_morning(now_ms: i64) -> i64 {
    let now = Utc
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Utc::now);
    let tomorrow = now.date_naive() + chrono::Duration::days(1);
    tomorrow
        .and_hms_opt(8, 0, 0)
        .and_then(|time| Utc.from_local_datetime(&time).single())
        .map(|time| time.timestamp_millis())
        .unwrap_or(now_ms + 24 * 60 * 60 * 1_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime, el};

    fn composer_view(s: &AppState, _: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&s.theme, false);
        let kit = theme.to_kit();
        rune_kit::root(el().key("base"), view_composer_overlay(s, &theme, &kit))
    }

    fn drafts_view(s: &AppState, _: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&s.theme, false);
        let kit = theme.to_kit();
        rune_kit::root(view_drafts_page(s, &theme, &kit), std::iter::empty())
    }

    fn scheduled_view(s: &AppState, _: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&s.theme, false);
        let kit = theme.to_kit();
        rune_kit::root(view_scheduled_page(s, &theme, &kit), std::iter::empty())
    }

    fn click<S: 'static>(rt: &mut Runtime<S>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn floating_composer_renders_panel_and_send() {
        let mut state = AppState::demo();
        state.open_new_compose();
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);

        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("composer-panel"))
        );
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-send"))
        );
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-to"))
        );
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-subject"))
        );
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-body"))
        );
    }

    #[test]
    fn send_button_queues_message_and_undo_toast() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer opens");
            compose.to.replace_text("maya.chen@example.org");
            compose.subject.replace_text("Composer render test");
            compose.body.replace_text("Composer body");
        }
        let outbox_count = state.outbox.len();
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click(&mut rt, "compose-send");
        rt.update(|state, _| {
            assert!(state.compose.is_none());
            assert_eq!(state.outbox.len(), outbox_count + 1);
            assert!(state.toasts.iter().any(|toast| toast.undo_action.is_some()));
        });
    }

    #[test]
    fn inline_reply_is_returned_only_below_matching_mail() {
        let mut state = AppState::demo();
        state.open_new_compose();
        if let Some(compose) = &mut state.compose {
            compose.inline_under_mail_id = Some("mail-inline".into());
        }
        let theme = Emc2Theme::resolve(&state.theme, false);
        let kit = theme.to_kit();

        assert!(view_composer_overlay(&state, &theme, &kit).is_none());
        assert!(view_inline_reply(&state, &theme, &kit, "other-mail").is_none());
        assert!(view_inline_reply(&state, &theme, &kit, "mail-inline").is_some());
    }

    #[test]
    fn drafts_page_renders_rows_and_resume_reopens_draft() {
        let state = AppState::demo();
        let draft_id = state
            .drafts
            .iter()
            .find(|draft| {
                !state
                    .outbox
                    .iter()
                    .any(|entry| entry.source_draft_id == draft.id)
            })
            .expect("fixture has an editable draft")
            .id
            .clone();
        let mut rt = Runtime::new(state, drafts_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("drafts-page"))
        );
        assert!(rt.elements().iter().any(
            |element| element.key.as_deref() == Some(format!("draft-row-{draft_id}").as_str())
        ));

        click(&mut rt, &format!("draft-resume-{draft_id}"));
        rt.update(|state, _| {
            assert!(
                state
                    .compose
                    .as_ref()
                    .is_some_and(|compose| compose.draft_id.as_deref() == Some(draft_id.as_str()))
            );
        });
    }

    #[test]
    fn scheduled_page_renders_review_banner_rows_and_edit_action() {
        let state = AppState::demo();
        let outbox_id = state.outbox[0].id.clone();
        let source_draft_id = state.outbox[0].source_draft_id.clone();
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("scheduled-page"))
        );
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("scheduled-review-banner"))
        );
        assert!(
            rt.elements().iter().any(|element| element.key.as_deref()
                == Some(format!("scheduled-row-{outbox_id}").as_str()))
        );

        click(&mut rt, &format!("scheduled-edit-{outbox_id}"));
        rt.update(|state, _| {
            assert!(state.outbox.iter().any(|entry| entry.id == outbox_id));
            assert!(state.compose.is_none());
            assert!(state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::CancelOutbox(id) if id == &outbox_id
            )));
            assert!(
                state
                    .toasts
                    .iter()
                    .any(|toast| toast.message.contains("Cancellation requested"))
            );
            let _ = source_draft_id;
        });
    }

    #[test]
    fn recipient_and_envelope_validation_are_strict_before_send() {
        assert!(valid_email("maya.chen+dev@example.org"));
        assert!(!valid_email("maya@.test"));
        assert!(!valid_email("Maya <maya@example.org>"));
        assert!(!valid_email("maya@example.org, other@example.org"));
        assert!(parse_recipients("maya@example.org, other@example.org", "To").is_ok());
        assert!(parse_recipients("Maya <maya@example.org>", "To").is_err());

        let mut state = AppState::demo();
        state.open_new_compose();
        let compose = state.compose.as_mut().expect("composer opens");
        compose.to.replace_text("maya@example.org");
        compose.subject.replace_text("Hello");
        compose.body.replace_text("Body");
        let compose = state.compose.clone().expect("composer opens");
        assert!(validate_send_envelope(&state, &compose, None).is_ok());
        assert!(validate_send_envelope(&state, &compose, Some(state.now_ms() - 1)).is_err());
        assert!(
            validate_send_envelope(
                &state,
                &compose,
                Some(state.now_ms() + SCHEDULE_HORIZON_MS + 1)
            )
            .is_err()
        );

        let mut bad = compose.clone();
        bad.subject.replace_text(
            "bad
subject",
        );
        assert!(validate_send_envelope(&state, &bad, None).is_err());
        let mut bad = compose.clone();
        bad.body.replace_text("");
        assert!(validate_send_envelope(&state, &bad, None).is_err());
    }

    #[test]
    fn invalid_send_click_keeps_composer_open_and_enqueues_nothing() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer opens");
            compose.to.replace_text("not-an-address");
            compose.subject.replace_text("Composer render test");
            compose.body.replace_text("Composer body");
        }
        let outbox_count = state.outbox.len();
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        click(&mut rt, "compose-send");
        rt.update(|state, _| {
            assert!(state.compose.is_some());
            assert_eq!(state.outbox.len(), outbox_count);
            assert!(
                state
                    .compose
                    .as_ref()
                    .is_some_and(|compose| compose.save_status.starts_with("Not sent:"))
            );
        });
    }

    #[test]
    fn stale_html_blocks_send_until_plain_text_edit_clears_it() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer opens");
            compose.to.replace_text("maya@example.org");
            compose.subject.replace_text("Hello");
            compose.body.replace_text("Body");
        }
        state.save_current_draft();
        let draft_id = state
            .compose
            .as_ref()
            .and_then(|compose| compose.draft_id.clone())
            .expect("draft id");
        state
            .drafts
            .iter_mut()
            .find(|draft| draft.id == draft_id)
            .expect("draft")
            .html = Some("<p>Body</p>".into());
        let compose = state.compose.clone().expect("composer");
        assert!(validate_send_envelope(&state, &compose, None).is_err());
        mark_unsaved(&mut state);
        assert!(
            state
                .drafts
                .iter()
                .find(|draft| draft.id == draft_id)
                .expect("draft")
                .html
                .is_none()
        );
        assert!(validate_send_envelope(&state, &compose, None).is_ok());
    }

    #[test]
    fn signature_and_template_use_original_suffix_semantics() {
        let mut state = AppState::demo();
        let first = state.accounts[0].id.clone();
        let second = state.accounts[1].id.clone();
        state
            .compose_prefs
            .signatures
            .insert(first.clone(), "First signature".into());
        state
            .compose_prefs
            .signatures
            .insert(second.clone(), "Second signature".into());
        state
            .compose_prefs
            .templates
            .push(emc2_core::ComposeTemplate {
                id: "template-1".into(),
                name: "Template".into(),
                subject: "Template subject".into(),
                body: "Template body".into(),
            });
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer");
            compose.thread_id = Some("thread".into());
            compose
                .body
                .replace_text(format!("Hello{}", signature_suffix("First signature")));
        }
        change_compose_account_exact(&mut state);
        let compose = state.compose.as_ref().expect("composer");
        assert_eq!(compose.account_id, second);
        assert_eq!(compose.thread_id, None);
        assert_eq!(
            compose.body.text,
            format!("Hello{}", signature_suffix("Second signature"))
        );

        insert_template_exact(&mut state, "template-1".into());
        let compose = state.compose.as_ref().expect("composer");
        assert_eq!(compose.subject.text, "Template subject");
        assert!(
            compose
                .body
                .text
                .contains("Template body\n\n\n\n-- \nSecond signature")
        );
    }

    #[test]
    fn attachment_validation_enforces_names_and_inline_limits() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        let valid = DraftAttachment::Inline {
            filename: "note.txt".into(),
            content_type: "text/plain".into(),
            content: base64_encode(b"hello"),
        };
        assert!(validate_attachments(&[valid]).is_ok());
        let unsafe_name = DraftAttachment::Inline {
            filename: "../note.txt".into(),
            content_type: "text/plain".into(),
            content: base64_encode(b"hello"),
        };
        assert!(validate_attachments(&[unsafe_name]).is_err());
    }
}
