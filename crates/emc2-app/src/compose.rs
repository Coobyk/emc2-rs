use std::cell::RefCell;
use std::collections::BTreeSet;

use chrono::{Datelike, Local, NaiveDateTime, TimeZone, Utc};
use emc2_core::{
    Draft, DraftAttachment, OutboxState, compose_link, missed_schedule, valid_compose_markup,
};
use rune::{
    Align, Color, Current, Cursor, El, FileDialogOptions, Phase, Shadow, Side, col, el, row, text,
};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, SegmentedControl,
    TextArea, TextInput,
};

use crate::icons;
use crate::state::{
    AppState, AppToast, BackendCommand, ComposeMode, ComposeState, ComposerBox, RecipientField,
    ToastKind,
};
use crate::theme::{Emc2Theme, RADIUS_CONTROL, RADIUS_PANE, RADIUS_PRIMARY};

fn title_for(mode: ComposeMode) -> &'static str {
    match mode {
        ComposeMode::New => "New message",
        ComposeMode::Reply | ComposeMode::ReplyAll => "Reply",
    }
}

fn composer_frozen(s: &AppState) -> bool {
    s.compose
        .as_ref()
        .is_some_and(|compose| compose.send_frozen())
}

fn mark_unsaved(s: &mut AppState) {
    if composer_frozen(s) {
        return;
    }
    if let Some(compose) = &mut s.compose {
        compose.save_status = "Unsaved changes".into();
    }
}

fn close_composer(s: &mut AppState) {
    if composer_frozen(s) {
        set_compose_status(
            s,
            "Send is being queued; the composer closes after the outbox confirms it.",
        );
        return;
    }
    s.save_current_draft();
    s.compose = None;
    compose_interaction_update(|interaction| interaction.draft_delete = None);
}

fn discard_composer(s: &mut AppState) {
    if composer_frozen(s) {
        set_compose_status(
            s,
            "Wait for the send queue result before discarding this draft.",
        );
        return;
    }
    if let Some(compose) = s.compose.clone()
        && let Some(draft_id) = compose.draft_id
    {
        if outbox_entry_blocks_draft(s, &draft_id) {
            set_compose_status(s, "Review this draft in the Outbox before deleting it.");
            return;
        }
        let command = delete_draft_backend_command(s, &draft_id);
        s.drafts.retain(|draft| draft.id != draft_id);
        s.pending_commands.push(command);
    }
    s.compose = None;
}

#[derive(Clone, Debug, PartialEq)]
enum PendingDraftDelete {
    Composer {
        draft_id: Option<String>,
        to: String,
        subject: String,
    },
    Draft(String),
}

#[derive(Clone, Debug, PartialEq)]
struct PendingOutboxDiscard {
    outbox_id: String,
    state: OutboxState,
}

#[derive(Clone)]
struct PendingReschedule {
    outbox_id: String,
}

#[derive(Default)]
struct ComposeInteraction {
    draft_delete: Option<PendingDraftDelete>,
    outbox_discard: Option<PendingOutboxDiscard>,
    reschedule_open: Option<PendingReschedule>,
}

thread_local! {
    static COMPOSE_INTERACTION: RefCell<ComposeInteraction> =
        RefCell::new(ComposeInteraction::default());
}

fn compose_interaction<T>(f: impl FnOnce(&ComposeInteraction) -> T) -> T {
    COMPOSE_INTERACTION.with(|state| f(&state.borrow()))
}

pub(crate) fn clear_composer_draft_delete_interaction() {
    compose_interaction_update(|interaction| interaction.draft_delete = None);
}

fn compose_interaction_update(f: impl FnOnce(&mut ComposeInteraction)) {
    COMPOSE_INTERACTION.with(|state| f(&mut state.borrow_mut()));
}

fn composer_has_content(s: &AppState) -> bool {
    s.compose.as_ref().is_some_and(|compose| {
        compose.draft_id.is_some()
            || !compose.to.text.trim().is_empty()
            || !compose.cc.text.trim().is_empty()
            || !compose.bcc.text.trim().is_empty()
            || !compose.subject.text.trim().is_empty()
            || !compose.body.text.trim().is_empty()
    })
}

fn request_composer_draft_delete(s: &mut AppState) {
    if composer_frozen(s) {
        set_compose_status(
            s,
            "Wait for the send queue result before deleting this draft.",
        );
        return;
    }
    if !composer_has_content(s) {
        discard_composer(s);
        return;
    }
    if let Some(compose) = s.compose.as_ref()
        && let Some(draft_id) = &compose.draft_id
        && outbox_entry_blocks_draft(s, draft_id)
    {
        set_compose_status(s, "Review this draft in the Outbox before deleting it.");
        return;
    }
    let pending = s
        .compose
        .as_ref()
        .map(|compose| PendingDraftDelete::Composer {
            draft_id: compose.draft_id.clone(),
            to: compose.to.text.clone(),
            subject: compose.subject.text.clone(),
        });
    if let Some(pending) = pending {
        compose_interaction_update(|interaction| interaction.draft_delete = Some(pending));
    }
}

fn request_draft_delete(s: &mut AppState, draft_id: String) {
    if outbox_entry_blocks_draft(s, &draft_id) {
        compose_toast(
            s,
            "Draft is in the outbox. Review the existing send attempt before deleting it.",
            ToastKind::Warning,
        );
        return;
    }
    compose_interaction_update(|interaction| {
        interaction.draft_delete = Some(PendingDraftDelete::Draft(draft_id))
    });
}

fn pending_delete_still_valid(state: &AppState, pending: &PendingDraftDelete) -> bool {
    match pending {
        PendingDraftDelete::Composer {
            draft_id,
            to,
            subject,
        } => state.compose.as_ref().is_some_and(|compose| {
            &compose.draft_id == draft_id
                && &compose.to.text == to
                && &compose.subject.text == subject
        }),
        PendingDraftDelete::Draft(draft_id) => {
            state.drafts.iter().any(|draft| &draft.id == draft_id)
        }
    }
}

fn confirm_draft_delete(s: &mut AppState) {
    let pending = compose_interaction(|interaction| interaction.draft_delete.clone());
    match pending {
        Some(pending) if pending_delete_still_valid(s, &pending) => match pending {
            PendingDraftDelete::Composer { .. } => discard_composer(s),
            PendingDraftDelete::Draft(draft_id) => delete_draft_guarded(s, draft_id),
        },
        _ => {}
    }
    compose_interaction_update(|interaction| interaction.draft_delete = None);
}

fn cancel_draft_delete(_: &mut AppState) {
    compose_interaction_update(|interaction| interaction.draft_delete = None);
}

fn text_button(
    label: impl Into<String>,
    key: impl Into<String>,
    kit: &Kit,
    variant: ButtonVariant,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    text_button_disabled(label, key, kit, variant, false, action)
}

fn text_button_disabled(
    label: impl Into<String>,
    key: impl Into<String>,
    kit: &Kit,
    variant: ButtonVariant,
    disabled: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    Button::new(label)
        .variant(variant)
        .control_size(ControlSize::Regular)
        .disabled(disabled)
        .on_press(action)
        .build(kit)
        .key(key)
}

#[derive(Clone, Copy)]
enum BodyFormat {
    Bold,
    Italic,
    Underline,
    BulletList,
    NumberedList,
    Quote,
}

fn edit_compose_body(s: &mut AppState, edit: impl FnOnce(&mut rune::TextEdit)) {
    if composer_frozen(s) {
        return;
    }
    if let Some(compose) = &mut s.compose {
        compose.rich_body = true;
        edit(&mut compose.body);
    }
    mark_unsaved(s);
}

fn toggle_body_format(s: &mut AppState, format: BodyFormat) {
    edit_compose_body(s, |body| match format {
        BodyFormat::Bold => body.toggle_mark(rune::edit::Mark::Bold),
        BodyFormat::Italic => body.toggle_mark(rune::edit::Mark::Italic),
        BodyFormat::Underline => body.toggle_mark(rune::edit::Mark::Underline),
        BodyFormat::BulletList => body.toggle_block(rune::edit::Block::Bullet(0)),
        BodyFormat::NumberedList => body.toggle_block(rune::edit::Block::Numbered(0)),
        BodyFormat::Quote => body.toggle_block(rune::edit::Block::Quote),
    });
}

fn apply_body_link(s: &mut AppState) {
    if s.compose.as_ref().is_some_and(|compose| {
        s.privacy_mode && !compose.body.text.is_empty() && !compose.body_revealed
    }) {
        return;
    }
    let value = s
        .compose
        .as_ref()
        .map(|compose| compose.link_edit.text.trim().to_string())
        .unwrap_or_default();
    let Some(url) = compose_link(&value) else {
        set_compose_status(s, "Enter a valid web or email link without credentials.");
        return;
    };
    edit_compose_body(s, |body| body.set_mark(rune::edit::Mark::Link(url)));
    if let Some(compose) = &mut s.compose {
        compose.link_open = false;
        compose.link_edit.replace_text("");
    }
}

fn cancel_body_link(s: &mut AppState) {
    if let Some(compose) = &mut s.compose {
        compose.link_open = false;
        compose.link_edit.replace_text("");
    }
}

fn replace_body_preserving_format(edit: &mut rune::TextEdit, replacement: &str) {
    let old = edit.text.clone();
    if old == replacement {
        return;
    }
    let mut prefix = 0;
    for ((_, a), (_, b)) in old.char_indices().zip(replacement.char_indices()) {
        if a != b {
            break;
        }
        prefix += a.len_utf8();
    }
    let mut suffix = 0;
    let mut old_chars = old[prefix..].chars().rev().peekable();
    let mut new_chars = replacement[prefix..].chars().rev().peekable();
    while let (Some(&a), Some(&b)) = (old_chars.peek(), new_chars.peek()) {
        if a != b {
            break;
        }
        suffix += a.len_utf8();
        old_chars.next();
        new_chars.next();
    }
    let old_end = old.len().saturating_sub(suffix).max(prefix);
    let new_end = replacement.len().saturating_sub(suffix).max(prefix);
    edit.set_selection(prefix, old_end);
    edit.insert(&replacement[prefix..new_end]);
}

fn composer_icon_button(
    icon: &'static rune::Icon,
    label: &'static str,
    key: &'static str,
    kit: &Kit,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    composer_icon_button_disabled(icon, label, key, kit, false, action)
}

fn composer_icon_button_disabled(
    icon: &'static rune::Icon,
    label: &'static str,
    key: &'static str,
    kit: &Kit,
    disabled: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    IconButton::new(icon)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Regular)
        .label(label)
        .help(label)
        .disabled(disabled)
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
    read_only: bool,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    TextInput::new(edit)
        .width(None)
        .label(label)
        .placeholder(placeholder)
        .read_only(read_only)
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

fn compose_account_identity(state: &AppState, account_id: &str) -> (String, String, String) {
    state
        .accounts
        .iter()
        .find(|account| account.id == account_id)
        .map(|account| {
            let name = account
                .name
                .as_deref()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(account.email.as_str())
                .to_string();
            (
                name,
                emc2_core::provider_name(account.provider).to_string(),
                account.email.clone(),
            )
        })
        .unwrap_or_else(|| ("No account".into(), "No provider".into(), String::new()))
}

const MAX_SUBJECT_CHARS: usize = 998;
const MAX_BODY_CHARS: usize = 1_000_000;
const MAX_RECIPIENTS_PER_FIELD: usize = 100;
const MAX_ADDRESS_CHARS: usize = 320;
const ATTACHMENT_COUNT_LIMIT: usize = 20;
const ATTACHMENT_TOTAL_LIMIT: u64 = 25 * 1024 * 1024;
const INLINE_ATTACHMENT_LIMIT: u64 = 512 * 1024;
const INLINE_ATTACHMENT_TOTAL_LIMIT: u64 = 1024 * 1024;
const SCHEDULE_HORIZON_MS: i64 = 366 * 24 * 60 * 60 * 1000;
const MIN_SCHEDULE_AHEAD_MS: i64 = 60 * 1000;
const MAX_SUGGESTIONS: usize = 8;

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
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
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

// Recipient completion uses the raw segment after the last comma as the query
// and excludes addresses already listed in the field. Ranking prefers the
// sending account, then saved contacts, then prefix matches. Semicolons,
// quotes and angle brackets are ordinary characters in these field helpers.

fn active_recipient_range(value: &str) -> (usize, usize) {
    let start = value.rfind(',').map(|index| index + 1).unwrap_or(0);
    (start, value.len())
}

fn active_recipient_query(value: &str) -> &str {
    let (start, _) = active_recipient_range(value);
    value[start..].trim()
}

fn replace_active_recipient(value: &str, address: &str) -> String {
    let (start, _) = active_recipient_range(value);
    let head = value[..start].trim_end();
    if head.is_empty() {
        address.to_string()
    } else {
        format!("{head} {address}")
    }
}

fn listed_recipient_addresses(value: &str) -> BTreeSet<String> {
    let mut items: Vec<&str> = value.split(',').collect();
    items.pop();
    items
        .into_iter()
        .map(|item| item.trim().to_lowercase())
        .filter(|item| !item.is_empty())
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
struct RecipientSuggestion {
    id: String,
    account_id: String,
    email: String,
    name: Option<String>,
    saved: bool,
}

fn contact_sort_name(contact: &emc2_core::SavedContact) -> &str {
    if contact.name.is_empty() {
        &contact.email
    } else {
        &contact.name
    }
}

fn recipient_suggestions(
    state: &AppState,
    compose: &ComposeState,
    field: RecipientField,
) -> Vec<RecipientSuggestion> {
    let edit = recipient_edit(compose, field);
    let needle = active_recipient_query(&edit.text).to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut saved: Vec<&emc2_core::SavedContact> = state.contacts.iter().collect();
    saved.sort_by(|left, right| {
        contact_sort_name(left)
            .to_lowercase()
            .cmp(&contact_sort_name(right).to_lowercase())
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut recent: Vec<&emc2_core::RecentRecipient> = state.recent_recipients.iter().collect();
    recent.sort_by(|left, right| {
        right
            .last_sent_at
            .cmp(&left.last_sent_at)
            .then_with(|| left.id.cmp(&right.id))
    });

    let mut ranked: Vec<(RecipientSuggestion, (u8, u8, u8))> = Vec::new();
    let push = |id: &str,
                account_id: &str,
                email: &str,
                name: Option<&str>,
                saved_kind: bool,
                ranked: &mut Vec<(RecipientSuggestion, (u8, u8, u8))>| {
        let email_lower = email.to_lowercase();
        let name_lower = name.map(str::to_lowercase);
        let matched = email_lower.contains(&needle)
            || name_lower
                .as_deref()
                .is_some_and(|name| name.contains(&needle));
        if !matched {
            return;
        }
        let starts_with = email_lower.starts_with(&needle)
            || name_lower.as_deref().is_some_and(|name| {
                name.split_whitespace()
                    .any(|word| word.starts_with(&needle))
            });
        let rank = (
            u8::from(account_id != compose.account_id),
            u8::from(!saved_kind),
            u8::from(!starts_with),
        );
        ranked.push((
            RecipientSuggestion {
                id: id.to_string(),
                account_id: account_id.to_string(),
                email: email.to_string(),
                name: name.map(str::to_string),
                saved: saved_kind,
            },
            rank,
        ));
    };
    for contact in saved {
        push(
            &contact.id,
            &contact.account_id,
            &contact.email,
            Some(contact.name.as_str()).filter(|name| !name.is_empty()),
            true,
            &mut ranked,
        );
    }
    for recipient in recent {
        push(
            &recipient.id,
            &recipient.account_id,
            &recipient.email,
            None,
            false,
            &mut ranked,
        );
    }
    ranked.sort_by_key(|entry| entry.1);
    let listed = listed_recipient_addresses(&edit.text);
    let mut seen = BTreeSet::new();
    ranked
        .into_iter()
        .filter_map(|(suggestion, _)| {
            let key = suggestion.email.to_lowercase();
            if seen.contains(&key) {
                return None;
            }
            seen.insert(key);
            Some(suggestion)
        })
        .take(MAX_SUGGESTIONS)
        .filter(|suggestion| !listed.contains(&suggestion.email.to_lowercase()))
        .collect()
}

fn recipient_edit(compose: &ComposeState, field: RecipientField) -> &rune::TextEdit {
    match field {
        RecipientField::To => &compose.to,
        RecipientField::Cc => &compose.cc,
        RecipientField::Bcc => &compose.bcc,
    }
}

fn recipient_edit_mut(compose: &mut ComposeState, field: RecipientField) -> &mut rune::TextEdit {
    match field {
        RecipientField::To => &mut compose.to,
        RecipientField::Cc => &mut compose.cc,
        RecipientField::Bcc => &mut compose.bcc,
    }
}

fn completing_recipient_field(compose: &ComposeState) -> Option<RecipientField> {
    let completion = &compose.recipient_completion;
    if completion.dismissed {
        return None;
    }
    let field = completion.field?;
    let focused = match field {
        RecipientField::To => compose.to.focused,
        RecipientField::Cc => compose.cc.focused,
        RecipientField::Bcc => compose.bcc.focused,
    };
    focused.then_some(field)
}

fn recipient_field_changed(s: &mut AppState, field: RecipientField) {
    mark_unsaved(s);
    if let Some(compose) = &mut s.compose {
        compose.recipient_completion.field = Some(field);
        compose.recipient_completion.active = None;
        compose.recipient_completion.dismissed = false;
    }
}

fn recipient_field_key(s: &mut AppState, field: RecipientField, ev: &rune::KeyEvent) -> bool {
    if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || ev.mods.logo || composer_frozen(s) {
        return false;
    }
    let belongs = s
        .compose
        .as_ref()
        .is_some_and(|compose| compose.recipient_completion.field == Some(field));
    if !belongs {
        return false;
    }
    let suggestions = s
        .compose
        .as_ref()
        .map(|compose| recipient_suggestions(s, compose, field))
        .unwrap_or_default();
    if suggestions.is_empty() {
        return false;
    }
    match &ev.key {
        rune::Key::Down | rune::Key::Up => {
            let down = ev.key == rune::Key::Down;
            if let Some(compose) = &mut s.compose {
                let completion = &mut compose.recipient_completion;
                completion.dismissed = false;
                let last = suggestions.len() - 1;
                completion.active = Some(match completion.active {
                    None => {
                        if down {
                            0
                        } else {
                            last
                        }
                    }
                    Some(index) => {
                        if down {
                            (index + 1).min(last)
                        } else {
                            index.saturating_sub(1)
                        }
                    }
                });
            }
            true
        }
        rune::Key::Enter => {
            let open = s
                .compose
                .as_ref()
                .is_some_and(|compose| !compose.recipient_completion.dismissed);
            let index = s
                .compose
                .as_ref()
                .and_then(|compose| compose.recipient_completion.active);
            let Some(index) = index.filter(|_| open) else {
                return false;
            };
            let Some(email) = suggestions.get(index).map(|item| item.email.clone()) else {
                return false;
            };
            pick_recipient_email(s, field, &email);
            true
        }
        rune::Key::Escape => {
            let dismissed = s
                .compose
                .as_ref()
                .is_some_and(|compose| compose.recipient_completion.dismissed);
            if dismissed {
                return false;
            }
            if let Some(compose) = &mut s.compose {
                compose.recipient_completion.dismissed = true;
                compose.recipient_completion.active = None;
            }
            true
        }
        _ => false,
    }
}

fn pick_recipient_email(s: &mut AppState, field: RecipientField, email: &str) {
    if composer_frozen(s) {
        return;
    }
    if let Some(compose) = &mut s.compose {
        let edit = recipient_edit_mut(compose, field);
        edit.replace_text(replace_active_recipient(&edit.text, email));
    }
    if let Some(compose) = &mut s.compose {
        compose.recipient_completion.dismissed = true;
        compose.recipient_completion.active = None;
    }
    mark_unsaved(s);
}

fn recipient_option_key(index: usize) -> String {
    format!("compose-recipient-option-{index}")
}

fn active_option_key(
    state: &AppState,
    compose: &ComposeState,
    field: RecipientField,
) -> Option<String> {
    if completing_recipient_field(compose) != Some(field) {
        return None;
    }
    let active = compose.recipient_completion.active?;
    let suggestions = recipient_suggestions(state, compose, field);
    (active < suggestions.len()).then(|| recipient_option_key(active))
}

fn recipient_text_input_for(
    edit: &rune::TextEdit,
    field: RecipientField,
    active_descendant: Option<String>,
    kit: &Kit,
    read_only: bool,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    let (label, placeholder, key) = match field {
        RecipientField::To => ("To", "Recipients", "compose-to"),
        RecipientField::Cc => ("Cc", "Cc recipients", "compose-cc"),
        RecipientField::Bcc => ("Bcc", "Bcc recipients", "compose-bcc"),
    };
    TextInput::new(edit)
        .width(None)
        .label(label)
        .placeholder(placeholder)
        .read_only(read_only)
        .auto_complete(rune::AutoComplete::List)
        .active_descendant(active_descendant)
        .on_edit(select)
        .on_change(move |s: &mut AppState, _| recipient_field_changed(s, field))
        .on_key(move |s: &mut AppState, ev: &rune::KeyEvent, _| recipient_field_key(s, field, ev))
        .build(kit)
        .key(key)
}

fn recipient_text_input(
    edit: &rune::TextEdit,
    field: RecipientField,
    active_descendant: Option<String>,
    kit: &Kit,
    read_only: bool,
) -> El {
    match field {
        RecipientField::To => recipient_text_input_for(
            edit,
            field,
            active_descendant,
            kit,
            read_only,
            |s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").to,
        ),
        RecipientField::Cc => recipient_text_input_for(
            edit,
            field,
            active_descendant,
            kit,
            read_only,
            |s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").cc,
        ),
        RecipientField::Bcc => recipient_text_input_for(
            edit,
            field,
            active_descendant,
            kit,
            read_only,
            |s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").bcc,
        ),
    }
}

fn recipient_suggestion_panel(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Option<El> {
    let compose = state.compose.as_ref()?;
    if compose.minimized {
        return None;
    }
    let field = completing_recipient_field(compose)?;
    let suggestions = recipient_suggestions(state, compose, field);
    if suggestions.is_empty() {
        return None;
    }
    let anchor = match field {
        RecipientField::To => "compose-to",
        RecipientField::Cc => "compose-cc",
        RecipientField::Bcc => "compose-bcc",
    };
    let active = compose.recipient_completion.active;
    let mut list = col()
        .key("compose-recipient-suggestions")
        .role("listbox")
        .label(format!(
            "{} {} suggestions",
            suggestions.len(),
            if suggestions.len() == 1 {
                "recipient"
            } else {
                "recipients"
            }
        ))
        .w(300.0)
        .max_h(360.0)
        .padding(4.0)
        .gap(2.0)
        .fill(theme.raised)
        .border(1.0, theme.line)
        .radius(RADIUS_CONTROL)
        .shadow(
            10.0,
            28.0,
            Color::BLACK.alpha(if theme.is_dark { 0.4 } else { 0.18 }),
        )
        .preserve_focus_on_press(true)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        });
    for (index, suggestion) in suggestions.iter().enumerate() {
        let highlighted = active == Some(index);
        let email = suggestion.email.clone();
        let name = suggestion.name.clone();
        let account = account_label(state, &suggestion.account_id);
        let primary = name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| suggestion.email.clone());
        let secondary = if name.is_some() && primary != suggestion.email {
            format!("{} · {}", suggestion.email, account)
        } else {
            account
        };
        let mut option = el()
            .key(recipient_option_key(index))
            .role("option")
            .w_full()
            .px(8.0)
            .py(5.0)
            .radius(4.0)
            .on_press_tx(move |s: &mut AppState, _| pick_recipient_email(s, field, &email))
            .child(
                col()
                    .w_full()
                    .gap(1.0)
                    .child(
                        text(state.display_text(&primary, None))
                            .key("suggestion-name")
                            .font(kit.ty.ui)
                            .color(theme.text)
                            .truncate()
                            .w_full(),
                    )
                    .child(
                        text(state.display_text(&secondary, None))
                            .key("suggestion-detail")
                            .font(kit.ty.text_xsmall)
                            .color(theme.text_faint)
                            .truncate()
                            .w_full(),
                    ),
            );
        option = if highlighted {
            option.fill(theme.hover).current(Current::True)
        } else {
            option.hover(theme.hover)
        };
        list = list.child(option);
    }
    Some(list.anchored_fit(anchor, Side::Bottom, Align::Start, 4.0))
}

fn account_menu_panel(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Option<El> {
    let compose = state.compose.as_ref()?;
    if compose.minimized || !compose.account_menu_open || state.accounts.len() < 2 {
        return None;
    }
    let mut list = col()
        .key("compose-account-menu")
        .role("listbox")
        .label("From account")
        .w(280.0)
        .max_h(300.0)
        .padding(4.0)
        .gap(2.0)
        .fill(theme.raised)
        .border(1.0, theme.line)
        .radius(RADIUS_CONTROL)
        .shadow(
            10.0,
            28.0,
            Color::BLACK.alpha(if theme.is_dark { 0.4 } else { 0.18 }),
        )
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        });
    for account in state.accounts.clone() {
        let selected = account.id == compose.account_id;
        let (name, provider, email) = compose_account_identity(state, &account.id);
        let detail = if email.is_empty() || email == name {
            provider
        } else {
            format!("{provider} · {email}")
        };
        let account_id = account.id.clone();
        let mut option = el()
            .key(format!("compose-account-option-{}", account.id))
            .role("option")
            .label(format!("From {name}, {detail}"))
            .w_full()
            .px(8.0)
            .py(5.0)
            .radius(4.0)
            .on_press(move |s: &mut AppState| set_compose_account(s, account_id.clone()))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(6.0)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(state.display_text(&name, None))
                                    .font(kit.ty.ui)
                                    .color(theme.text)
                                    .truncate()
                                    .w_full(),
                            )
                            .child(
                                text(state.display_text(&detail, None))
                                    .font(kit.ty.text_xsmall)
                                    .color(theme.text_faint)
                                    .truncate()
                                    .w_full(),
                            ),
                    )
                    .child(if selected {
                        rune::icon(&icons::CHECK, 13.0)
                            .color(theme.accent)
                            .a11y_hidden()
                    } else {
                        el().size(13.0, 13.0)
                    }),
            );
        option = if selected {
            option.fill(theme.accent_soft).current(Current::True)
        } else {
            option.hover(theme.hover)
        };
        list = list.child(option);
    }
    Some(list.anchored_fit("compose-account-picker", Side::Bottom, Align::Start, 4.0))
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

fn validate_send_content(compose: &ComposeState) -> Result<(), String> {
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
    Ok(())
}

fn validate_send_payload(state: &AppState, compose: &ComposeState) -> Result<(), String> {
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
        && !valid_compose_markup(Some(html), &draft.body)
    {
        return Err("Formatted content is invalid. Edit the body before sending.".into());
    }
    Ok(())
}

fn validate_send_envelope(
    state: &AppState,
    compose: &ComposeState,
    schedule_at: Option<i64>,
) -> Result<(), String> {
    validate_send_content(compose)?;
    if let Some(at) = schedule_at {
        let now = state.now_ms();
        if at <= now {
            return Err("Choose a future time for scheduled sending.".into());
        }
        if at > now + SCHEDULE_HORIZON_MS {
            return Err("Choose a time within one year.".into());
        }
    }
    validate_send_payload(state, compose)
}

fn set_compose_status(s: &mut AppState, value: impl Into<String>) {
    if let Some(compose) = &mut s.compose {
        compose.save_status = value.into();
    }
}

fn block_uncertain_compose_send(s: &mut AppState, compose: &ComposeState) -> bool {
    if !compose_send_unknown(s, compose) {
        return false;
    }
    set_compose_status(
        s,
        "Send status is uncertain. Confirmation UI is unavailable here, so this draft was not duplicated.",
    );
    true
}

fn send_current_compose_validated(s: &mut AppState, schedule_at: Option<i64>) {
    let Some(compose) = s.compose.clone() else {
        return;
    };
    if compose.send_frozen() {
        return;
    }
    if block_uncertain_compose_send(s, &compose) {
        return;
    }
    if let Err(error) = validate_send_envelope(s, &compose, schedule_at) {
        set_compose_status(s, format!("Not sent: {error}"));
        return;
    }
    s.send_current_compose(schedule_at);
}

fn schedule_datetime_key(
    target: crate::state::DateTimePickerTarget,
) -> impl Fn(&mut AppState, &rune::KeyEvent, &mut rune::Tx) -> bool + 'static {
    move |s: &mut AppState, event, _| {
        if event.mods.shift
            || event.mods.cmd
            || event.mods.alt
            || event.mods.ctrl
            || event.mods.logo
        {
            return false;
        }
        match event.key {
            rune::Key::Up => s.step_datetime_target(target, 1),
            rune::Key::Down => s.step_datetime_target(target, -1),
            rune::Key::Left => s.move_datetime_target_segment(target, -1),
            rune::Key::Right => s.move_datetime_target_segment(target, 1),
            _ => false,
        }
    }
}

fn parse_schedule_edit_ms(text: &str) -> Option<i64> {
    let naive = NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M").ok()?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|time| time.timestamp_millis())
}

fn toggle_schedule_open(s: &mut AppState) {
    if composer_frozen(s) {
        return;
    }
    let opening = s
        .compose
        .as_ref()
        .is_some_and(|compose| !compose.schedule_open);
    if let Some(compose) = &mut s.compose {
        compose.schedule_open = !compose.schedule_open;
    }
    if !opening {
        return;
    }
    let default = Local
        .timestamp_millis_opt(s.now_ms() + 60 * 60 * 1_000)
        .single()
        .map(|time| time.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default();
    if let Some(compose) = &mut s.compose {
        compose.schedule_edit.replace_text(default);
    }
}

fn schedule_send_now(s: &mut AppState) {
    let Some(compose) = s.compose.clone() else {
        return;
    };
    if block_uncertain_compose_send(s, &compose) {
        return;
    }
    if let Err(error) = validate_send_content(&compose) {
        set_compose_status(s, format!("Not sent: {error}"));
        return;
    }
    let Some(at) = parse_schedule_edit_ms(&compose.schedule_edit.text) else {
        set_compose_status(s, "Enter the send time as YYYY-MM-DD HH:MM (local time).");
        return;
    };
    let now = s.now_ms();
    if at < now + MIN_SCHEDULE_AHEAD_MS {
        set_compose_status(
            s,
            "Scheduled send must be at least one minute in the future.",
        );
        return;
    }
    if at > now + SCHEDULE_HORIZON_MS {
        set_compose_status(s, "Scheduled send must be within 366 days.");
        return;
    }
    if let Err(error) = validate_send_payload(s, &compose) {
        set_compose_status(s, format!("Not sent: {error}"));
        return;
    }
    s.send_current_compose(Some(at));
}

fn undo_delay_index(state: &AppState) -> usize {
    match state
        .compose_prefs
        .undo_send_seconds
        .unwrap_or(state.undo_send_delay_secs as u8)
    {
        0 => 0,
        5 => 1,
        10 => 2,
        _ => 3,
    }
}

fn set_compose_undo_delay(s: &mut AppState, index: usize) {
    if composer_frozen(s) {
        return;
    }
    let seconds = [0_u8, 5, 10, 30][index.min(3)];
    s.undo_send_delay_secs = u64::from(seconds);
    s.compose_prefs.undo_send_seconds = Some(seconds);
    s.perform_scoped(
        crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Compose),
        BackendCommand::SaveComposePreferences(s.compose_prefs.clone()),
    );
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

fn toggle_account_menu(s: &mut AppState) {
    if composer_frozen(s) || s.accounts.len() < 2 {
        return;
    }
    if let Some(compose) = &mut s.compose {
        compose.account_menu_open = !compose.account_menu_open;
    }
}

fn set_compose_account(s: &mut AppState, next_account: String) {
    if composer_frozen(s) {
        return;
    }
    let Some(compose) = s.compose.clone() else {
        return;
    };
    if let Some(compose) = &mut s.compose {
        compose.account_menu_open = false;
    }
    if compose.account_id == next_account {
        return;
    }
    if !s.accounts.iter().any(|account| account.id == next_account) {
        return;
    }
    let previous_signature = signature_text(s, &compose.account_id);
    let next_signature = signature_text(s, &next_account);
    if let Some(compose) = &mut s.compose {
        compose.account_id = next_account;
        compose.thread_id = None;
        let replacement = replace_signature(
            &compose.body.text,
            previous_signature.as_deref(),
            next_signature.as_deref(),
        );
        replace_body_preserving_format(&mut compose.body, &replacement);
    }
    mark_unsaved(s);
}

fn insert_template_exact(s: &mut AppState, template_id: String) {
    if composer_frozen(s) {
        return;
    }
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
        let replacement = match suffix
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
        replace_body_preserving_format(&mut compose.body, &replacement);
    }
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
    if composer_frozen(s) {
        return;
    }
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
    if composer_frozen(s) {
        return;
    }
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
        mail_id: None,
        created_ms: s.now_ms(),
        duration_ms: s.notifications.duration_ms,
    });
}

fn outbox_entry_blocks_draft(state: &AppState, draft_id: &str) -> bool {
    state
        .outbox
        .iter()
        .any(|entry| entry.source_draft_id == draft_id)
        || state.pending_sends.iter().any(|pending| {
            pending.source_draft_id == draft_id
                || pending.client_draft_id == draft_id
                || pending.draft.id == draft_id
        })
}

fn delete_draft_backend_command(state: &AppState, draft_id: &str) -> BackendCommand {
    state
        .drafts
        .iter()
        .find(|draft| draft.id == draft_id)
        .map(|draft| BackendCommand::DeleteDraftChecked {
            account_id: draft.account_id.clone(),
            draft_id: draft.id.clone(),
            expected_revision: draft.revision,
            confirm_unknown: draft.send_unknown,
        })
        .unwrap_or_else(|| BackendCommand::DeleteDraft(draft_id.to_string()))
}

fn resume_draft_guarded(s: &mut AppState, draft_id: String) {
    if composer_frozen(s) {
        return;
    }
    if outbox_entry_blocks_draft(s, &draft_id) {
        compose_toast(
            s,
            "Draft is in the outbox. Review the existing send attempt before editing it.",
            ToastKind::Warning,
        );
        return;
    }
    if let Some(draft) = s.drafts.iter().find(|draft| draft.id == draft_id).cloned() {
        s.open_composer(ComposeState::from_draft(&draft));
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
    let command = delete_draft_backend_command(s, &draft_id);
    s.drafts.retain(|draft| draft.id != draft_id);
    s.pending_commands.push(command);
}

fn request_outbox_restore(s: &mut AppState, outbox_id: String, open_composer: bool) {
    let Some(entry) = s.outbox.iter().find(|entry| entry.id == outbox_id).cloned() else {
        return;
    };
    if matches!(entry.state, OutboxState::Submitting | OutboxState::Sent) {
        compose_toast(
            s,
            "This send can no longer be cancelled.",
            ToastKind::Warning,
        );
        return;
    }
    if !s.record_outbox_cancel_intent(outbox_id.clone(), open_composer) {
        compose_toast(
            s,
            "Cancellation is already pending for this outbox entry.",
            ToastKind::Info,
        );
        return;
    }
    s.pending_commands
        .push(BackendCommand::CancelOutbox(outbox_id));
    compose_toast(
        s,
        "Cancellation requested. The outbox entry stays visible until the backend confirms it.",
        ToastKind::Info,
    );
}

fn send_outbox_now_from_ui(s: &mut AppState, outbox_id: String) {
    let Some(entry) = s.outbox.iter().find(|entry| entry.id == outbox_id).cloned() else {
        return;
    };
    if entry.state == OutboxState::Unknown {
        compose_toast(
            s,
            "Send outcome is unknown. Check the provider before creating another send.",
            ToastKind::Warning,
        );
        return;
    }
    if entry.state != OutboxState::Pending {
        compose_toast(
            s,
            "Only pending mail can be sent from the outbox.",
            ToastKind::Warning,
        );
        return;
    }
    if !entry.review {
        compose_toast(
            s,
            "This message is already armed for its existing send time.",
            ToastKind::Info,
        );
        return;
    }
    s.pending_commands
        .push(BackendCommand::SendOutboxNow(outbox_id));
    compose_toast(
        s,
        "Send requested. The outbox entry stays visible until the backend confirms submission.",
        ToastKind::Info,
    );
}

fn reschedule_outbox_eligible(entry: &emc2_core::OutboxStatus) -> bool {
    entry.state == OutboxState::Pending && entry.scheduled_for.is_some()
}

fn close_reschedule_outbox(s: &mut AppState) {
    if compose_interaction(|interaction| interaction.reschedule_open.is_some()) {
        s.outbox_reschedule_edit.replace_text("");
        compose_interaction_update(|interaction| interaction.reschedule_open = None);
    }
}

fn toggle_reschedule_outbox(s: &mut AppState, outbox_id: String) {
    if compose_interaction(|interaction| {
        interaction
            .reschedule_open
            .as_ref()
            .is_some_and(|pending| pending.outbox_id == outbox_id)
    }) {
        close_reschedule_outbox(s);
        return;
    }
    let Some(entry) = s.outbox.iter().find(|entry| entry.id == outbox_id).cloned() else {
        return;
    };
    if !reschedule_outbox_eligible(&entry) {
        compose_toast(
            s,
            "Only pending scheduled mail can be rescheduled.",
            ToastKind::Warning,
        );
        return;
    }
    close_reschedule_outbox(s);
    let initial = entry.due_at.max(s.now_ms() + MIN_SCHEDULE_AHEAD_MS);
    s.outbox_reschedule_edit
        .replace_text(format_local_timestamp(initial));
    compose_interaction_update(|interaction| {
        interaction.reschedule_open = Some(PendingReschedule { outbox_id });
    });
}

fn request_reschedule_outbox(s: &mut AppState, outbox_id: String, schedule_at: Option<i64>) {
    let Some(entry) = s.outbox.iter().find(|entry| entry.id == outbox_id).cloned() else {
        return;
    };
    if !reschedule_outbox_eligible(&entry) {
        compose_toast(
            s,
            "Only pending scheduled mail can be rescheduled. Check uncertain outcomes with your provider.",
            ToastKind::Warning,
        );
        close_reschedule_outbox(s);
        return;
    }
    let schedule_at =
        match schedule_at.or_else(|| parse_schedule_edit_ms(&s.outbox_reschedule_edit.text)) {
            Some(at) => at,
            None => {
                compose_toast(
                    s,
                    "Enter the new send time as YYYY-MM-DD HH:MM (local time).",
                    ToastKind::Warning,
                );
                return;
            }
        };
    let now = s.now_ms();
    if schedule_at < now + MIN_SCHEDULE_AHEAD_MS || schedule_at > now + SCHEDULE_HORIZON_MS {
        compose_toast(
            s,
            "Choose a reschedule time at least one minute ahead and within one year.",
            ToastKind::Warning,
        );
        return;
    }
    s.pending_commands.push(BackendCommand::RescheduleOutbox {
        id: outbox_id,
        schedule_at,
    });
    close_reschedule_outbox(s);
    compose_toast(
        s,
        "Reschedule requested. The outbox entry keeps its current time until the backend confirms it.",
        ToastKind::Info,
    );
}

fn reschedule_stale_watcher(state: &AppState) -> Option<El> {
    let pending = compose_interaction(|interaction| interaction.reschedule_open.clone())?;
    let still_open = state
        .outbox
        .iter()
        .any(|entry| entry.id == pending.outbox_id && reschedule_outbox_eligible(entry));
    if still_open {
        return None;
    }
    Some(
        el().key(format!("outbox-reschedule-stale-{}", pending.outbox_id))
            .w(0.0)
            .h(0.0)
            .a11y_hidden()
            .on_mount(move |s: &mut AppState, _| close_reschedule_outbox(s)),
    )
}

fn request_outbox_discard(s: &mut AppState, outbox_id: String) {
    let Some(entry) = s.outbox.iter().find(|entry| entry.id == outbox_id).cloned() else {
        return;
    };
    match entry.state {
        OutboxState::Submitting => compose_toast(
            s,
            "Wait for the current send to finish before discarding this entry.",
            ToastKind::Warning,
        ),
        OutboxState::Sent => {
            s.pending_commands.push(BackendCommand::DiscardOutbox {
                id: outbox_id,
                confirm_unknown: false,
            });
            compose_toast(
                s,
                "Dismissal requested. The sent receipt stays visible until the backend confirms it.",
                ToastKind::Info,
            );
        }
        state => compose_interaction_update(|interaction| {
            interaction.outbox_discard = Some(PendingOutboxDiscard { outbox_id, state });
        }),
    }
}

fn pending_outbox_discard_valid(state: &AppState, pending: &PendingOutboxDiscard) -> bool {
    state
        .outbox
        .iter()
        .any(|entry| entry.id == pending.outbox_id && entry.state == pending.state)
}

fn pending_outbox_discard_message(pending: &PendingOutboxDiscard) -> &'static str {
    if pending.state == OutboxState::Unknown {
        "Discard this local copy? It may already have been sent. Check your provider before discarding it."
    } else {
        "Discard this unsent message from this device?"
    }
}

fn confirm_outbox_discard(s: &mut AppState) {
    let pending = compose_interaction(|interaction| interaction.outbox_discard.clone());
    if let Some(pending) = pending {
        if pending_outbox_discard_valid(s, &pending) {
            s.pending_commands.push(BackendCommand::DiscardOutbox {
                id: pending.outbox_id,
                confirm_unknown: pending.state == OutboxState::Unknown,
            });
            compose_toast(
                s,
                "Discard requested. The outbox entry stays visible until the backend confirms it.",
                ToastKind::Info,
            );
        } else {
            compose_toast(
                s,
                "This outbox entry changed. Refresh its status before discarding it.",
                ToastKind::Warning,
            );
        }
    }
    compose_interaction_update(|interaction| interaction.outbox_discard = None);
}

fn cancel_outbox_discard(_: &mut AppState) {
    compose_interaction_update(|interaction| interaction.outbox_discard = None);
}

fn outbox_discard_panel(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Option<El> {
    let pending = compose_interaction(|interaction| interaction.outbox_discard.clone())?;
    if !pending_outbox_discard_valid(state, &pending) {
        return None;
    }
    Some(
        col()
            .key("outbox-discard-confirmation")
            .role("alertdialog")
            .label("Discard outbox entry")
            .w(300.0)
            .padding(10.0)
            .gap(8.0)
            .fill(theme.raised)
            .border(1.0, theme.line)
            .radius(RADIUS_CONTROL)
            .shadow(
                10.0,
                28.0,
                Color::BLACK.alpha(if theme.is_dark { 0.4 } else { 0.18 }),
            )
            .anchored_fit(
                format!("scheduled-discard-{}", pending.outbox_id),
                Side::Top,
                Align::End,
                6.0,
            )
            .child(
                text(pending_outbox_discard_message(&pending))
                    .key("outbox-discard-confirmation-copy")
                    .font(kit.ty.small_medium)
                    .color(theme.text)
                    .wrap()
                    .w_full(),
            )
            .child(
                row()
                    .key("outbox-discard-confirmation-actions")
                    .w_full()
                    .justify_end()
                    .gap(6.0)
                    .center_y()
                    .child(
                        Button::new("Cancel")
                            .variant(ButtonVariant::GhostMuted)
                            .control_size(ControlSize::Small)
                            .on_press(cancel_outbox_discard)
                            .build(kit)
                            .key("outbox-discard-cancel"),
                    )
                    .child(
                        Button::new("Discard")
                            .variant(ButtonVariant::Danger)
                            .control_size(ControlSize::Small)
                            .on_press(confirm_outbox_discard)
                            .build(kit)
                            .key("outbox-discard-confirm"),
                    ),
            ),
    )
}

fn pending_delete_message(state: &AppState, pending: &PendingDraftDelete) -> &'static str {
    let send_unknown = match pending {
        PendingDraftDelete::Composer { draft_id, .. } => draft_id
            .as_ref()
            .and_then(|id| state.drafts.iter().find(|draft| &draft.id == id))
            .is_some_and(|draft| draft.send_unknown),
        PendingDraftDelete::Draft(draft_id) => state
            .drafts
            .iter()
            .find(|draft| &draft.id == draft_id)
            .is_some_and(|draft| draft.send_unknown),
    };
    if send_unknown {
        "Discard this saved draft? This message may already have been sent."
    } else {
        "Discard this draft from this device?"
    }
}

fn draft_delete_actions(kit: &Kit) -> El {
    row()
        .key("compose-delete-confirmation-actions")
        .gap(6.0)
        .center_y()
        .shrink()
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .on_press(cancel_draft_delete)
                .build(kit)
                .key("compose-delete-cancel"),
        )
        .child(
            Button::new("Discard draft")
                .variant(ButtonVariant::Danger)
                .control_size(ControlSize::Small)
                .on_press(confirm_draft_delete)
                .build(kit)
                .key("compose-delete-confirm"),
        )
}

fn draft_delete_panel(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    pending: &PendingDraftDelete,
    anchor_key: &str,
) -> El {
    col()
        .key("compose-delete-confirmation")
        .role("alertdialog")
        .label("Discard draft")
        .w(300.0)
        .padding(10.0)
        .gap(8.0)
        .fill(theme.raised)
        .border(1.0, theme.line)
        .radius(RADIUS_CONTROL)
        .shadow(
            10.0,
            28.0,
            Color::BLACK.alpha(if theme.is_dark { 0.4 } else { 0.18 }),
        )
        .anchored_fit(anchor_key, Side::Top, Align::End, 6.0)
        .child(
            text(pending_delete_message(state, pending))
                .key("compose-delete-confirmation-copy")
                .font(kit.ty.small_medium)
                .color(theme.text)
                .wrap()
                .w_full(),
        )
        .child(
            row()
                .key("compose-delete-confirmation-actions-row")
                .w_full()
                .justify_end()
                .child(draft_delete_actions(kit)),
        )
}

fn composer_pending_visible(state: &AppState, pending: &PendingDraftDelete) -> bool {
    matches!(pending, PendingDraftDelete::Composer { .. })
        && pending_delete_still_valid(state, pending)
        && !state
            .compose
            .as_ref()
            .is_some_and(|compose| compose.minimized)
}

fn draft_delete_banner(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Option<El> {
    let pending = compose_interaction(|interaction| interaction.draft_delete.clone())?;
    if !composer_pending_visible(state, &pending) {
        return None;
    }
    Some(
        row()
            .key("inline-delete-confirmation")
            .role("alertdialog")
            .label("Discard draft")
            .w_full()
            .px(10.0)
            .py(8.0)
            .center_y()
            .gap(8.0)
            .fill(theme.raised)
            .border(1.0, theme.line)
            .radius(RADIUS_CONTROL)
            .child(
                text(pending_delete_message(state, &pending))
                    .key("inline-delete-confirmation-copy")
                    .font(kit.ty.small_medium)
                    .color(theme.text)
                    .wrap()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
            .child(draft_delete_actions(kit)),
    )
}

fn composer_delete_confirmation(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    anchor_key: &'static str,
) -> Option<El> {
    let pending = compose_interaction(|interaction| interaction.draft_delete.clone())?;
    if !composer_pending_visible(state, &pending) {
        return None;
    }
    Some(draft_delete_panel(state, theme, kit, &pending, anchor_key))
}

fn drafts_delete_confirmation(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Option<El> {
    let pending = compose_interaction(|interaction| interaction.draft_delete.clone())?;
    let PendingDraftDelete::Draft(draft_id) = &pending else {
        return None;
    };
    if !pending_delete_still_valid(state, &pending) {
        return None;
    }
    Some(draft_delete_panel(
        state,
        theme,
        kit,
        &pending,
        &format!("draft-delete-{draft_id}"),
    ))
}

fn composer_title_bar(compose: &ComposeState, theme: &Emc2Theme, kit: &Kit) -> El {
    row()
        .key("composer-title-bar")
        .w_full()
        .h(40.0)
        .pl(16.0)
        .pr(8.0)
        .center_y()
        .gap(2.0)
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
        .child(composer_icon_button(
            &icons::MINUS,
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
                    if compose.expanded {
                        compose.window_box = None;
                        compose.resize_start_box = None;
                    }
                }
            },
        ))
        .child(composer_icon_button_disabled(
            &icons::CLOSE,
            "Close composer",
            "composer-close",
            kit,
            compose.send_frozen(),
            close_composer,
        ))
}

fn schedule_row(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    key_prefix: &'static str,
) -> Option<El> {
    let compose = state.compose.as_ref()?;
    if !compose.schedule_open {
        return None;
    }
    let frozen = compose.send_frozen();
    let now = state.now_ms();
    let tomorrow_at = tomorrow_morning(now);
    let monday_at = next_monday_morning(now);
    Some(
        col()
            .key(format!("{key_prefix}-schedule-row"))
            .role("group")
            .label("Send later")
            .w_full()
            .px(10.0)
            .py(8.0)
            .gap(8.0)
            .fill(theme.raised)
            .border_sides([1.0, 0.0, 0.0, 0.0], theme.line_subtle)
            .child(
                row()
                    .key(format!("{key_prefix}-schedule-presets-row"))
                    .w_full()
                    .center_y()
                    .gap(6.0)
                    .flex_wrap()
                    .child(
                        text("Send later")
                            .key(format!("{key_prefix}-schedule-presets-label"))
                            .font(kit.ty.small)
                            .color(theme.text_muted),
                    )
                    .child(text_button_disabled(
                        "Tomorrow morning",
                        format!("{key_prefix}-send-tomorrow"),
                        kit,
                        ButtonVariant::Outline,
                        frozen,
                        move |s: &mut AppState| {
                            send_current_compose_validated(s, Some(tomorrow_at))
                        },
                    ))
                    .child(text_button_disabled(
                        "Monday morning",
                        format!("{key_prefix}-send-monday"),
                        kit,
                        ButtonVariant::Outline,
                        frozen,
                        move |s: &mut AppState| send_current_compose_validated(s, Some(monday_at)),
                    )),
            )
            .child(
                row()
                    .key(format!("{key_prefix}-schedule-custom-row"))
                    .w_full()
                    .center_y()
                    .gap(6.0)
                    .flex_wrap()
                    .child(
                        text("Custom time")
                            .key(format!("{key_prefix}-schedule-label"))
                            .font(kit.ty.small)
                            .color(theme.text_muted),
                    )
                    .child(
                        TextInput::new(&compose.schedule_edit)
                            .width(Some(150.0))
                            .label("Scheduled send time (local time)")
                            .placeholder("YYYY-MM-DD HH:MM")
                            .read_only(frozen)
                            .on_edit(|s: &mut AppState| {
                                &mut s.compose.as_mut().expect("composer is open").schedule_edit
                            })
                            .on_key(schedule_datetime_key(
                                crate::state::DateTimePickerTarget::ComposeSchedule,
                            ))
                            .trailing(crate::datetime_picker::button_enabled(
                                crate::state::DateTimePickerTarget::ComposeSchedule,
                                format!("{key_prefix}-schedule-edit"),
                                kit,
                                !frozen,
                            ))
                            .build(kit)
                            .key(format!("{key_prefix}-schedule-edit")),
                    )
                    .child(text_button_disabled(
                        "Schedule send",
                        format!("{key_prefix}-schedule-send"),
                        kit,
                        ButtonVariant::Submit,
                        frozen,
                        schedule_send_now,
                    ))
                    .child(text_button_disabled(
                        "Cancel",
                        format!("{key_prefix}-schedule-cancel"),
                        kit,
                        ButtonVariant::GhostMuted,
                        frozen,
                        |s: &mut AppState| {
                            if let Some(compose) = &mut s.compose {
                                compose.schedule_open = false;
                            }
                        },
                    )),
            )
            .child(
                text(
                    "Local time, at least 1 minute ahead and within 366 days. Scheduled mail requires the app to be running and online.",
                )
                .key(format!("{key_prefix}-schedule-hint"))
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint)
                .wrap()
                .w_full(),
            ),
    )
}

fn composer_footer(state: &AppState, theme: &Emc2Theme, kit: &Kit, desktop: bool) -> El {
    let frozen = state
        .compose
        .as_ref()
        .is_some_and(|compose| compose.send_frozen());
    let schedule_open = state
        .compose
        .as_ref()
        .is_some_and(|compose| compose.schedule_open);
    let save_status = state
        .compose
        .as_ref()
        .map(|compose| compose.save_status.clone())
        .filter(|status| !status.trim().is_empty())
        .unwrap_or_else(|| "Not saved".into());

    col().key("composer-footer-column").w_full().child(
        row()
            .key("composer-footer")
            .w_full()
            .min_h(50.0)
            .pl(16.0)
            .pr(12.0)
            .py(8.0)
            .center_y()
            .gap(6.0)
            .child(
                Button::new("Send")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Regular)
                    .icon(&icons::SEND)
                    .disabled(frozen)
                    .on_press(|s: &mut AppState| send_current_compose_validated(s, None))
                    .build(kit)
                    .key("compose-send")
                    .h(34.0)
                    .corners([3.0, 10.0, 10.0, 3.0])
                    .fill(theme.primary_fill),
            )
            .child(text_button_disabled(
                "Send later",
                "compose-send-later",
                kit,
                if schedule_open {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::Outline
                },
                frozen,
                toggle_schedule_open,
            ))
            .child(
                text(save_status)
                    .key("compose-footer-save-status")
                    .font(kit.ty.text_xsmall)
                    .color(theme.text_muted)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(if desktop {
                el().key("compose-keep-draft-hidden").size(0.0, 0.0)
            } else {
                text_button_disabled(
                    "Keep draft",
                    "compose-keep-draft",
                    kit,
                    ButtonVariant::Outline,
                    frozen,
                    close_composer,
                )
            })
            .child(
                composer_icon_button_disabled(
                    &icons::TRASH,
                    "Delete draft",
                    "composer-delete-draft",
                    kit,
                    frozen,
                    request_composer_draft_delete,
                )
                .radius(16.0),
            ),
    )
}

fn schedule_popover(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Option<El> {
    let compose = state.compose.as_ref()?;
    if compose.minimized {
        return None;
    }
    let content = schedule_row(state, theme, kit, "compose")?;
    Some(
        content
            .w(340.0)
            .radius(RADIUS_CONTROL)
            .border(1.0, theme.line)
            .shadow(
                10.0,
                28.0,
                Color::BLACK.alpha(if theme.is_dark { 0.4 } else { 0.18 }),
            )
            .anchored_fit("compose-send-later", Side::Top, Align::Start, 6.0),
    )
}

fn default_composer_box(viewport_size: (f32, f32)) -> ComposerBox {
    let width = (viewport_size.0 - 40.0).clamp(320.0, 720.0);
    let height = (viewport_size.1 - 96.0).clamp(320.0, 700.0);
    ComposerBox {
        x: viewport_size.0 - width - 20.0,
        y: viewport_size.1 - height - 20.0,
        width,
        height,
    }
}

fn resize_composer_box(
    start: ComposerBox,
    direction: &'static str,
    dx: f32,
    dy: f32,
    viewport_size: (f32, f32),
) -> ComposerBox {
    let margin = 12.0;
    let minimum_width: f32 = 380.0;
    let minimum_height: f32 = 300.0;
    let right = start.x + start.width;
    let bottom = start.y + start.height;
    let west = direction.contains('w');
    let east = direction.contains('e');
    let north = direction.contains('n');
    let south = direction.contains('s');
    let maximum_width = minimum_width.max((viewport_size.0 - margin * 2.0).min(if west {
        right - margin
    } else {
        viewport_size.0 - start.x - margin
    }));
    let maximum_height = minimum_height.max((viewport_size.1 - margin * 2.0).min(if north {
        bottom - margin
    } else {
        viewport_size.1 - start.y - margin
    }));
    let width = (start.width + if east { dx } else { 0.0 } - if west { dx } else { 0.0 })
        .clamp(minimum_width, maximum_width);
    let height = (start.height + if south { dy } else { 0.0 } - if north { dy } else { 0.0 })
        .clamp(minimum_height, maximum_height);
    let x = if west { right - width } else { start.x }
        .clamp(margin, (viewport_size.0 - width - margin).max(margin));
    let y = if north { bottom - height } else { start.y }
        .clamp(margin, (viewport_size.1 - height - margin).max(margin));
    ComposerBox {
        x: x.round(),
        y: y.round(),
        width: width.round(),
        height: height.round(),
    }
}

fn composer_resize_handle(
    key: &'static str,
    direction: &'static str,
    geometry: (f32, f32, f32, f32),
    cursor: Cursor,
    viewport_size: (f32, f32),
) -> El {
    el().key(key)
        .absolute(geometry.0, geometry.1)
        .size(geometry.2, geometry.3)
        .hit()
        .cursor(cursor)
        .drag_threshold(0.0)
        .on_drag(move |s: &mut AppState, drag, _| {
            let Some(compose) = &mut s.compose else {
                return;
            };
            match drag.phase {
                Phase::Down => {
                    let start = compose
                        .window_box
                        .map(|value| resize_composer_box(value, "se", 0.0, 0.0, viewport_size))
                        .unwrap_or_else(|| default_composer_box(viewport_size));
                    compose.resize_start_box = Some(start);
                    compose.window_box = Some(start);
                }
                Phase::Move => {
                    if let Some(start) = compose.resize_start_box {
                        compose.window_box = Some(resize_composer_box(
                            start,
                            direction,
                            drag.dx,
                            drag.dy,
                            viewport_size,
                        ));
                    }
                }
                Phase::Up => compose.resize_start_box = None,
            }
        })
}

fn composer_panel(
    state: &AppState,
    compose: &ComposeState,
    theme: &Emc2Theme,
    kit: &Kit,
    viewport_size: (f32, f32),
) -> El {
    let frozen = compose.send_frozen();
    if compose.minimized {
        return row()
            .key("composer-panel")
            .w(320.0)
            .h(40.0)
            .pl(16.0)
            .pr(8.0)
            .center_y()
            .gap(2.0)
            .radius(14.0)
            .fill(theme.raised)
            .border(1.0, theme.line_2)
            .shadow(6.0, 14.0, Color::BLACK.alpha(0.18))
            .child(
                text(title_for(compose.mode))
                    .key("composer-minimized-title")
                    .font(kit.ty.ui_medium)
                    .color(theme.text)
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .child(composer_icon_button(
                &icons::MINUS,
                "Restore message window",
                "composer-restore",
                kit,
                |s: &mut AppState| {
                    if let Some(compose) = &mut s.compose {
                        compose.minimized = false;
                    }
                },
            ))
            .child(composer_icon_button(
                &icons::EXTERNAL_LINK,
                "Full screen composer",
                "composer-expand",
                kit,
                |s: &mut AppState| {
                    if let Some(compose) = &mut s.compose {
                        compose.expanded = true;
                        compose.minimized = false;
                    }
                },
            ))
            .child(composer_icon_button(
                &icons::CLOSE,
                "Close composer",
                "composer-close",
                kit,
                close_composer,
            ));
    }

    let (account_name, account_provider, account_email) =
        compose_account_identity(state, &compose.account_id);
    let multiple_accounts = state.accounts.len() > 1;
    let account_detail = if account_email.is_empty() || account_email == account_name {
        account_provider.clone()
    } else {
        account_email.clone()
    };
    let detail_font = kit.ty.text_xsmall;
    let detail_color = theme.text_faint;
    let account_button = Button::new(format!(
        "From {account_name}, {account_provider}, {account_email}"
    ))
    .variant(if multiple_accounts {
        ButtonVariant::Outline
    } else {
        ButtonVariant::GhostMuted
    })
    .control_size(ControlSize::Regular)
    .disabled(frozen)
    .label_with(move |font, ink| {
        let mut content = row()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .center_y()
            .gap(6.0)
            .child(
                text(account_name)
                    .font(font)
                    .color(ink)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(
                text(account_detail)
                    .font(detail_font)
                    .color(detail_color)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            );
        if multiple_accounts {
            content = content.child(
                rune::icon(&icons::CHEVRON_DOWN, 13.0)
                    .color(detail_color)
                    .a11y_hidden(),
            );
        }
        content
    })
    .on_press(toggle_account_menu)
    .build(kit)
    .key("compose-account-picker");

    let mut fields = col()
        .key("composer-fields")
        .w_full()
        .child(labeled_row("From", account_button, theme, kit))
        .child(labeled_row(
            "To",
            recipient_text_input(
                &compose.to,
                RecipientField::To,
                active_option_key(state, compose, RecipientField::To),
                kit,
                frozen,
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
                    ButtonVariant::Outline,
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
                recipient_text_input(
                    &compose.cc,
                    RecipientField::Cc,
                    active_option_key(state, compose, RecipientField::Cc),
                    kit,
                    frozen,
                ),
                theme,
                kit,
            ))
            .child(labeled_row(
                "Bcc",
                recipient_text_input(
                    &compose.bcc,
                    RecipientField::Bcc,
                    active_option_key(state, compose, RecipientField::Bcc),
                    kit,
                    frozen,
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
            frozen,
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
                    text_button_disabled(
                        template.name.clone(),
                        format!("compose-template-{}", template.id),
                        kit,
                        ButtonVariant::GhostMuted,
                        frozen,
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
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Regular)
                    .icon(&icons::ATTACH)
                    .disabled(frozen)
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
                .child(text_button_disabled(
                    "Remove",
                    format!("compose-attachment-remove-{index}"),
                    kit,
                    ButtonVariant::GhostMuted,
                    frozen,
                    move |s: &mut AppState| remove_attachment(s, index),
                )),
        );
    }
    body_column = body_column.child(attachment_list);

    let body_hidden = state.privacy_mode && !compose.body.text.is_empty() && !compose.body_revealed;
    let format_disabled = frozen || body_hidden;
    let mut format_bar = row().key("compose-format-bar").center_y().gap(4.0);
    for (label, key, format) in [
        ("B", "compose-format-bold", BodyFormat::Bold),
        ("I", "compose-format-italic", BodyFormat::Italic),
        ("U", "compose-format-underline", BodyFormat::Underline),
    ] {
        format_bar = format_bar.child(text_button_disabled(
            label,
            key,
            kit,
            ButtonVariant::GhostMuted,
            format_disabled,
            move |s: &mut AppState| toggle_body_format(s, format),
        ));
    }
    format_bar = format_bar.child(
        el().key("compose-format-divider-link")
            .w(1.0)
            .h(18.0)
            .fill(theme.line_subtle),
    );
    format_bar = format_bar.child(text_button_disabled(
        "Link",
        "compose-format-link",
        kit,
        ButtonVariant::GhostMuted,
        format_disabled,
        |s: &mut AppState| {
            if let Some(compose) = &mut s.compose {
                compose.link_open = !compose.link_open;
                if compose.link_open {
                    compose.link_edit.replace_text("");
                }
            }
        },
    ));
    format_bar = format_bar.child(
        el().key("compose-format-divider-list")
            .w(1.0)
            .h(18.0)
            .fill(theme.line_subtle),
    );
    for (label, key, format) in [
        (
            "• List",
            "compose-format-bullet-list",
            BodyFormat::BulletList,
        ),
        (
            "1. List",
            "compose-format-numbered-list",
            BodyFormat::NumberedList,
        ),
        ("Quote", "compose-format-quote", BodyFormat::Quote),
    ] {
        format_bar = format_bar.child(text_button_disabled(
            label,
            key,
            kit,
            ButtonVariant::GhostMuted,
            format_disabled,
            move |s: &mut AppState| toggle_body_format(s, format),
        ));
    }
    let mut editor_scope = col()
        .key("compose-body-scope")
        .w_full()
        .gap(6.0)
        .on_focus_within_change(|s: &mut AppState, within, _| {
            if let Some(compose) = &mut s.compose {
                compose.body_revealed = within;
                if within {
                    compose.link_veiled = false;
                }
            }
        })
        .child(format_bar);
    if compose.link_open {
        let link_hidden = state.privacy_mode
            && !compose.link_edit.text.is_empty()
            && (!compose.body_revealed || compose.link_veiled);
        let link_input = if link_hidden {
            TextInput::new(&compose.link_hidden_edit)
                .label("Link address")
                .placeholder("Hidden. Focus to edit.")
                .width(Some(240.0))
                .on_edit(|s: &mut AppState| {
                    &mut s
                        .compose
                        .as_mut()
                        .expect("composer is open")
                        .link_hidden_edit
                })
        } else {
            TextInput::new(&compose.link_edit)
                .label("Link address")
                .placeholder("https://example.com")
                .width(Some(240.0))
                .on_edit(|s: &mut AppState| {
                    &mut s.compose.as_mut().expect("composer is open").link_edit
                })
        }
        .on_key(|s: &mut AppState, event, _| {
            if event.key == rune::Key::Escape {
                cancel_body_link(s);
                true
            } else {
                false
            }
        })
        .on_submit(|s: &mut AppState, _| apply_body_link(s));
        editor_scope = editor_scope.child(
            row()
                .key("compose-link-controls")
                .center_y()
                .gap(6.0)
                .child(
                    link_input
                        .build(kit)
                        .key("compose-link-input")
                        .on_focus_change(|s: &mut AppState, focused, _| {
                            if focused && let Some(compose) = &mut s.compose {
                                compose.link_veiled = false;
                                compose.link_hidden_edit.replace_text("");
                            }
                        }),
                )
                .child(text_button_disabled(
                    "Add link",
                    "compose-add-link",
                    kit,
                    ButtonVariant::Outline,
                    frozen,
                    apply_body_link,
                ))
                .child(text_button_disabled(
                    "Cancel link",
                    "compose-cancel-link",
                    kit,
                    ButtonVariant::GhostMuted,
                    frozen,
                    cancel_body_link,
                )),
        );
    }

    if body_hidden {
        editor_scope = editor_scope.child(
            row()
                .key("compose-body-veil")
                .role("textbox")
                .label("Message body")
                .focusable(!frozen)
                .w_full()
                .min_h(160.0)
                .px(10.0)
                .center_y()
                .radius(8.0)
                .fill(theme.veil)
                .on_press_tx(|s: &mut AppState, tx: &mut rune::Tx| {
                    if let Some(compose) = &mut s.compose {
                        compose.body_revealed = true;
                    }
                    tx.focus_when_shown("compose-body", false);
                })
                .on_key(|s: &mut AppState, event, tx: &mut rune::Tx| {
                    let activate =
                        event.key == rune::Key::Enter || event.key == rune::Key::Text(" ".into());
                    if activate {
                        if let Some(compose) = &mut s.compose {
                            compose.body_revealed = true;
                        }
                        tx.focus_when_shown("compose-body", false);
                    }
                    activate
                })
                .child(
                    text("Hidden. Focus to edit.")
                        .font(kit.ty.body)
                        .color(theme.text_muted),
                ),
        );
    } else {
        editor_scope = editor_scope.child(
            TextArea::new(&compose.body)
                .width(None)
                .rows(8)
                .label("Message body")
                .placeholder("Write your message")
                .read_only(frozen)
                .on_edit(|s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").body)
                .on_change(|s: &mut AppState, _| mark_unsaved(s))
                .on_input_paste(|s: &mut AppState, content, _| {
                    if let Some(compose) = &mut s.compose {
                        compose.body.paste(content.text());
                    }
                    true
                })
                .build(kit)
                .key("compose-body")
                .grow(1.0)
                .shrink()
                .min_h(160.0),
        );
    }
    body_column = body_column.child(editor_scope);

    body_column = body_column.child(
        row()
            .key("compose-undo-delay-row")
            .w_full()
            .min_h(30.0)
            .center_y()
            .gap(8.0)
            .child(
                text("Undo send delay")
                    .key("compose-undo-delay-label")
                    .font(kit.ty.small)
                    .color(theme.text_muted),
            )
            .child(
                SegmentedControl::new(&["Off", "5s", "10s", "30s"], Some(undo_delay_index(state)))
                    .label("Undo send delay")
                    .fit()
                    .on_pick(|s: &mut AppState, index, _| set_compose_undo_delay(s, index))
                    .build(kit)
                    .key("compose-undo-delay"),
            ),
    );

    let desktop = viewport_size.0 >= 761.0;
    let radius = if !desktop {
        0.0
    } else if compose.expanded {
        8.0
    } else {
        14.0
    };
    let panel = col()
        .key("composer-panel")
        .radius(radius)
        .fill(theme.surface)
        .border(if desktop { 1.0 } else { 0.0 }, theme.line_2)
        .box_shadow(Shadow {
            y: 8.0,
            blur: 10.0,
            spread: 1.0,
            color: Color::BLACK.alpha(0.14),
            ..Shadow::default()
        })
        .box_shadow(Shadow {
            y: 3.0,
            blur: 14.0,
            spread: 2.0,
            color: Color::BLACK.alpha(0.12),
            ..Shadow::default()
        })
        .box_shadow(Shadow {
            y: 5.0,
            blur: 5.0,
            spread: -3.0,
            color: Color::BLACK.alpha(0.2),
            ..Shadow::default()
        })
        .clip_rounded(radius);
    let default_box = default_composer_box(viewport_size);
    let docked_box = compose
        .window_box
        .map(|value| resize_composer_box(value, "se", 0.0, 0.0, viewport_size));
    let (panel_width, panel_height) = if !desktop {
        (viewport_size.0, viewport_size.1)
    } else if compose.expanded {
        (
            (viewport_size.0 - 96.0).clamp(320.0, 1000.0),
            (viewport_size.1 - 96.0).max(320.0),
        )
    } else {
        let value = docked_box.unwrap_or(default_box);
        (value.width, value.height)
    };
    let panel = if !desktop {
        panel.w_full().h_full()
    } else {
        panel.w(panel_width).h(panel_height)
    };
    let mut panel = panel
        .accepts_drag(|s: &AppState, paths| {
            s.compose
                .as_ref()
                .is_some_and(|compose| !compose.send_frozen())
                && !paths.is_empty()
        })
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
        .child(composer_footer(state, theme, kit, desktop));
    if desktop && !compose.expanded {
        let horizontal_width = (panel_width - 28.0).max(0.0);
        let vertical_height = (panel_height - 28.0).max(0.0);
        for handle in [
            composer_resize_handle(
                "compose-resize-n",
                "n",
                (14.0, 0.0, horizontal_width, 12.0),
                Cursor::ResizeNs,
                viewport_size,
            ),
            composer_resize_handle(
                "compose-resize-s",
                "s",
                (14.0, panel_height - 12.0, horizontal_width, 12.0),
                Cursor::ResizeNs,
                viewport_size,
            ),
            composer_resize_handle(
                "compose-resize-e",
                "e",
                (panel_width - 12.0, 14.0, 12.0, vertical_height),
                Cursor::ResizeEw,
                viewport_size,
            ),
            composer_resize_handle(
                "compose-resize-w",
                "w",
                (0.0, 14.0, 12.0, vertical_height),
                Cursor::ResizeEw,
                viewport_size,
            ),
            composer_resize_handle(
                "compose-resize-ne",
                "ne",
                (panel_width - 18.0, 0.0, 18.0, 18.0),
                Cursor::ResizeNesw,
                viewport_size,
            ),
            composer_resize_handle(
                "compose-resize-nw",
                "nw",
                (0.0, 0.0, 18.0, 18.0),
                Cursor::ResizeNwse,
                viewport_size,
            ),
            composer_resize_handle(
                "compose-resize-se",
                "se",
                (panel_width - 18.0, panel_height - 18.0, 18.0, 18.0),
                Cursor::ResizeNwse,
                viewport_size,
            ),
            composer_resize_handle(
                "compose-resize-sw",
                "sw",
                (0.0, panel_height - 18.0, 18.0, 18.0),
                Cursor::ResizeNesw,
                viewport_size,
            ),
        ] {
            panel = panel.child(handle);
        }
    }
    panel
}

pub fn view_composer_overlay(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    viewport_size: (f32, f32),
) -> Option<El> {
    let compose = state.compose.as_ref()?;
    if compose.inline_under_mail_id.is_some() {
        return None;
    }
    let panel = composer_panel(state, compose, theme, kit, viewport_size);
    let desktop = viewport_size.0 >= 761.0;
    let layout = col()
        .w_full()
        .h_full()
        .padding(if desktop { 20.0 } else { 0.0 });
    let layout = if compose.expanded || !desktop {
        layout.center()
    } else {
        layout.items_end().justify_end()
    };
    let custom_box = if desktop && !compose.expanded && !compose.minimized {
        compose
            .window_box
            .map(|value| resize_composer_box(value, "se", 0.0, 0.0, viewport_size))
    } else {
        None
    };
    let mut root = el_overlay_root("composer-overlay", compose.expanded, theme);
    if let Some(value) = custom_box {
        root = root.child(panel.absolute(value.x, value.y));
    } else {
        root = root.child(layout.child(panel));
    }
    if let Some(suggestions) = recipient_suggestion_panel(state, theme, kit) {
        root = root.child(suggestions);
    }
    if let Some(menu) = account_menu_panel(state, theme, kit) {
        root = root.child(menu);
    }
    if let Some(schedule) = schedule_popover(state, theme, kit) {
        root = root.child(schedule);
    }
    if let Some(confirmation) =
        composer_delete_confirmation(state, theme, kit, "composer-delete-draft")
    {
        root = root.child(confirmation);
    }
    Some(root.modal(false, close_composer))
}

fn el_overlay_root(key: &'static str, dimmed: bool, _theme: &Emc2Theme) -> El {
    let root = rune::el().key(key).absolute(0.0, 0.0).w_full().h_full();
    if dimmed {
        root.fill(Color::BLACK.alpha(0.4))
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
    let schedule_open = compose.schedule_open;
    let frozen = compose.send_frozen();
    let mut reply = col()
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
            frozen,
            |s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").subject,
        ))
        .child(
            TextArea::new(&compose.body)
                .width(None)
                .rows(5)
                .label("Reply body")
                .placeholder("Write your reply")
                .read_only(frozen)
                .on_edit(|s: &mut AppState| &mut s.compose.as_mut().expect("composer is open").body)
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
                        .disabled(frozen)
                        .on_press(|s: &mut AppState| send_current_compose_validated(s, None))
                        .build(kit)
                        .key("inline-reply-send")
                        .radius(RADIUS_PRIMARY)
                        .fill(theme.primary_fill),
                )
                .child(text_button_disabled(
                    "Send later",
                    "inline-send-later",
                    kit,
                    if schedule_open {
                        ButtonVariant::Contrast
                    } else {
                        ButtonVariant::Outline
                    },
                    frozen,
                    toggle_schedule_open,
                ))
                .child(text_button_disabled(
                    "Keep draft",
                    "inline-keep-draft",
                    kit,
                    ButtonVariant::Outline,
                    frozen,
                    close_composer,
                ))
                .child(row().grow(1.0).min_w(8.0))
                .child(text_button_disabled(
                    "Discard",
                    "inline-reply-discard",
                    kit,
                    ButtonVariant::GhostMuted,
                    frozen,
                    request_composer_draft_delete,
                )),
        );
    if let Some(row) = schedule_row(state, theme, kit, "inline") {
        reply = reply.child(row);
    }
    if let Some(confirmation) = draft_delete_banner(state, theme, kit) {
        reply = reply.child(confirmation);
    }
    Some(reply)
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

    let mut page = page.child(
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
    );
    if let Some(confirmation) = drafts_delete_confirmation(state, theme, kit) {
        page = page.child(confirmation);
    }
    page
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
            move |s: &mut AppState| request_draft_delete(s, delete_id.clone()),
        ))
        .on_press(move |s: &mut AppState| resume_draft_guarded(s, resume_id.clone()))
}

fn outbox_entry_visible_in_recovery(entry: &emc2_core::OutboxStatus) -> bool {
    entry.scheduled_for.is_some() || entry.state != OutboxState::Pending || entry.review
}

fn attach_scheduled_overlays(mut page: El, state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    if let Some(watcher) = reschedule_stale_watcher(state) {
        page = page.child(watcher);
    }
    if let Some(confirmation) = outbox_discard_panel(state, theme, kit) {
        page = page.child(confirmation);
    }
    page
}

pub fn view_scheduled_page(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut entries: Vec<&emc2_core::OutboxStatus> = state
        .outbox
        .iter()
        .filter(|entry| {
            outbox_entry_visible_in_recovery(entry)
                && state
                    .account_filter
                    .as_ref()
                    .is_none_or(|account| *account == entry.account_id)
        })
        .collect();
    entries.sort_by(|left, right| {
        left.due_at
            .cmp(&right.due_at)
            .then_with(|| left.created_at.cmp(&right.created_at))
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut page = col()
        .key("scheduled-page")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(10.0)
        .child(
            text("Scheduled and outbox")
                .key("scheduled-title")
                .font(kit.ty.body_medium)
                .color(theme.text),
        );

    let needs_review = entries.iter().any(|entry| {
        entry.state == OutboxState::Failed
            || entry.state == OutboxState::Unknown
            || (entry.state == OutboxState::Pending && entry.review)
            || (entry.state == OutboxState::Sent && entry.warning.is_some())
    });
    if needs_review {
        page = page.child(
            row()
                .key("scheduled-review-banner")
                .w_full()
                .padding(10.0)
                .radius(RADIUS_CONTROL)
                .fill(theme.warning_soft)
                .border(1.0, theme.warning)
                .child(
                    text("Held and uncertain sends are never retried automatically. Review each outcome before acting.")
                        .key("scheduled-review-copy")
                        .font(kit.ty.small_medium)
                        .color(theme.warning)
                        .wrap()
                        .w_full(),
                ),
        );
    }

    if entries.is_empty() {
        let page = page.child(empty_state(
            "No scheduled or recovered mail",
            "Scheduled sends, held outcomes and terminal receipts will appear here without message content.",
            "scheduled-empty",
            theme,
            kit,
        ));
        return attach_scheduled_overlays(page, state, theme, kit);
    }

    let page = page.child(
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
    );
    attach_scheduled_overlays(page, state, theme, kit)
}

fn outbox_entry_title(entry: &emc2_core::OutboxStatus, now: i64) -> &'static str {
    if missed_schedule(entry, now) {
        "Missed scheduled message"
    } else if entry.scheduled_for.is_some() {
        "Scheduled message"
    } else {
        "Outbox message"
    }
}

fn outbox_status_copy(entry: &emc2_core::OutboxStatus, now: i64) -> String {
    match entry.state {
        OutboxState::Pending if entry.review && missed_schedule(entry, now) => {
            "Missed its scheduled time and was not sent. Review this saved message.".into()
        }
        OutboxState::Pending if entry.review => {
            "Not sent. Review this saved message; it will not send automatically.".into()
        }
        OutboxState::Pending if entry.scheduled_for.is_some() => {
            "Waiting for the scheduled time. Emc² must be running and online.".into()
        }
        OutboxState::Pending => format!(
            "Sending in {} seconds.",
            ((entry.due_at - now).max(0) + 999) / 1_000
        ),
        OutboxState::Submitting => "Submitting. Undo is no longer available.".into(),
        OutboxState::Sent => "Provider accepted this message. There is no recall.".into(),
        OutboxState::Failed => {
            "Provider rejected this message before acceptance. Edit before trying again.".into()
        }
        OutboxState::Unknown => {
            "Send status unknown. Check your provider. Resending may send a duplicate.".into()
        }
    }
}

fn scheduled_row(
    entry: &emc2_core::OutboxStatus,
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    let now = state.now_ms();
    let (badge, badge_fill, badge_ink) = match entry.state {
        OutboxState::Pending => ("Pending", theme.accent_soft, theme.accent_ink),
        OutboxState::Submitting => ("Submitting", theme.accent_soft, theme.accent_ink),
        OutboxState::Sent => ("Sent", theme.success_soft, theme.success),
        OutboxState::Failed => ("Failed", theme.danger_soft, theme.danger),
        OutboxState::Unknown => ("Unknown", theme.warning_soft, theme.warning),
    };
    let badge = if missed_schedule(entry, now) {
        "Missed"
    } else if entry.review && entry.state == OutboxState::Pending {
        "Review needed"
    } else {
        badge
    };
    let account = account_label(state, &entry.account_id);
    let timing = entry.scheduled_for.map_or_else(
        || format!("Due at {}", format_local_timestamp(entry.due_at)),
        |scheduled| format!("Scheduled for {}", format_local_timestamp(scheduled)),
    );

    let mut actions = row()
        .key("scheduled-actions")
        .w_full()
        .justify_end()
        .center_y()
        .gap(6.0)
        .flex_wrap();

    if entry.state == OutboxState::Pending && entry.review {
        let send_id = entry.id.clone();
        actions = actions.child(text_button(
            "Send now",
            format!("scheduled-send-now-{}", entry.id),
            kit,
            ButtonVariant::Submit,
            move |s: &mut AppState| send_outbox_now_from_ui(s, send_id.clone()),
        ));
    }
    if !matches!(entry.state, OutboxState::Submitting | OutboxState::Sent) {
        let edit_id = entry.id.clone();
        actions = actions.child(text_button(
            "Edit back to draft",
            format!("scheduled-edit-{}", entry.id),
            kit,
            ButtonVariant::Outline,
            move |s: &mut AppState| request_outbox_restore(s, edit_id.clone(), true),
        ));
    }
    if entry.state == OutboxState::Pending && entry.scheduled_for.is_some() {
        let reschedule_id = entry.id.clone();
        let cancel_id = entry.id.clone();
        actions = actions
            .child(text_button(
                "Reschedule",
                format!("scheduled-reschedule-{}", entry.id),
                kit,
                ButtonVariant::Outline,
                move |s: &mut AppState| toggle_reschedule_outbox(s, reschedule_id.clone()),
            ))
            .child(text_button(
                "Cancel schedule",
                format!("scheduled-cancel-{}", entry.id),
                kit,
                ButtonVariant::GhostMuted,
                move |s: &mut AppState| request_outbox_restore(s, cancel_id.clone(), false),
            ));
    }
    if entry.state != OutboxState::Submitting {
        let discard_id = entry.id.clone();
        actions = actions.child(text_button(
            if entry.state == OutboxState::Sent {
                "Dismiss"
            } else {
                "Discard"
            },
            format!("scheduled-discard-{}", entry.id),
            kit,
            ButtonVariant::GhostMuted,
            move |s: &mut AppState| request_outbox_discard(s, discard_id.clone()),
        ));
    }

    let mut row_content = col()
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
                    text(outbox_entry_title(entry, now))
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
                "{account} · {timing} local time · Created {}",
                format_local_timestamp(entry.created_at)
            ))
            .key("scheduled-meta")
            .font(kit.ty.text_xsmall)
            .color(theme.text_secondary)
            .wrap()
            .w_full(),
        )
        .child(
            text(outbox_status_copy(entry, now))
                .key("scheduled-status-copy")
                .font(kit.ty.text_xsmall)
                .color(if entry.state == OutboxState::Unknown {
                    theme.warning
                } else {
                    theme.text_secondary
                })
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
        .child(actions);

    if compose_interaction(|interaction| {
        interaction
            .reschedule_open
            .as_ref()
            .is_some_and(|pending| pending.outbox_id == entry.id)
    }) {
        let one_hour_id = entry.id.clone();
        let tomorrow_id = entry.id.clone();
        let monday_id = entry.id.clone();
        let custom_submit_id = entry.id.clone();
        let custom_button_id = entry.id.clone();
        let one_hour_at = now + 60 * 60 * 1_000;
        let tomorrow_at = tomorrow_morning(now);
        let monday_at = next_monday_morning(now);
        row_content = row_content.child(
            row()
                .key(format!("scheduled-reschedule-panel-{}", entry.id))
                .w_full()
                .gap(6.0)
                .center_y()
                .flex_wrap()
                .child(
                    text("Choose a new local send time. Explicit rescheduling re-arms a held entry; nothing re-arms it automatically.")
                        .key("scheduled-reschedule-copy")
                        .font(kit.ty.text_xsmall)
                        .color(theme.text_secondary)
                        .wrap()
                        .grow(1.0)
                        .shrink()
                        .min_w(180.0),
                )
                .child(
                    TextInput::new(&state.outbox_reschedule_edit)
                        .width(Some(150.0))
                        .label("New send time (local time)")
                        .placeholder("YYYY-MM-DD HH:MM")
                        .on_edit(|s: &mut AppState| &mut s.outbox_reschedule_edit)
                        .on_key(schedule_datetime_key(
                            crate::state::DateTimePickerTarget::OutboxSchedule,
                        ))
                        .trailing(crate::datetime_picker::button(
                            crate::state::DateTimePickerTarget::OutboxSchedule,
                            format!("scheduled-reschedule-time-{}", entry.id),
                            kit,
                        ))
                        .on_submit(move |s: &mut AppState, _| {
                            request_reschedule_outbox(s, custom_submit_id.clone(), None)
                        })
                        .build(kit)
                        .key(format!("scheduled-reschedule-time-{}", entry.id)),
                )
                .child(text_button(
                    "Save custom time",
                    format!("scheduled-reschedule-save-{}", entry.id),
                    kit,
                    ButtonVariant::Submit,
                    move |s: &mut AppState| {
                        request_reschedule_outbox(s, custom_button_id.clone(), None)
                    },
                ))
                .child(text_button(
                    "In 1 hour",
                    format!("scheduled-reschedule-one-hour-{}", entry.id),
                    kit,
                    ButtonVariant::Outline,
                    move |s: &mut AppState| {
                        request_reschedule_outbox(s, one_hour_id.clone(), Some(one_hour_at))
                    },
                ))
                .child(text_button(
                    "Tomorrow morning",
                    format!("scheduled-reschedule-tomorrow-{}", entry.id),
                    kit,
                    ButtonVariant::Outline,
                    move |s: &mut AppState| {
                        request_reschedule_outbox(s, tomorrow_id.clone(), Some(tomorrow_at))
                    },
                ))
                .child(text_button(
                    "Monday morning",
                    format!("scheduled-reschedule-monday-{}", entry.id),
                    kit,
                    ButtonVariant::Outline,
                    move |s: &mut AppState| {
                        request_reschedule_outbox(s, monday_id.clone(), Some(monday_at))
                    },
                ))
                .child(text_button(
                    "Cancel reschedule",
                    format!("scheduled-reschedule-cancel-{}", entry.id),
                    kit,
                    ButtonVariant::GhostMuted,
                    close_reschedule_outbox,
                )),
        );
    }

    row_content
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

fn format_local_timestamp(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|time| time.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "Unknown time".into())
}

fn next_monday_morning(now_ms: i64) -> i64 {
    let now = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Local::now);
    let weekday = now.weekday().num_days_from_sunday() as i64;
    let mut days = (8 - weekday) % 7;
    if days == 0 {
        days = 7;
    }
    (now.date_naive() + chrono::Duration::days(days))
        .and_hms_opt(9, 0, 0)
        .and_then(|time| Local.from_local_datetime(&time).earliest())
        .map(|time| time.timestamp_millis())
        .unwrap_or(now_ms + 7 * 24 * 60 * 60 * 1_000)
}

fn tomorrow_morning(now_ms: i64) -> i64 {
    let now = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Local::now);
    let tomorrow = now.date_naive() + chrono::Duration::days(1);
    tomorrow
        .and_hms_opt(9, 0, 0)
        .and_then(|time| Local.from_local_datetime(&time).earliest())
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
        rune_kit::root(
            el().key("base"),
            view_composer_overlay(s, &theme, &kit, (1100.0, 800.0)),
        )
    }

    fn composer_mobile_view(s: &AppState, _: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&s.theme, false);
        let kit = theme.to_kit();
        rune_kit::root(
            el().key("base"),
            view_composer_overlay(s, &theme, &kit, (700.0, 800.0)),
        )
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

    fn visible_text(runtime: &Runtime<AppState>) -> String {
        runtime
            .elements()
            .iter()
            .filter_map(|element| element.text.as_deref().or(element.label.as_deref()))
            .collect::<Vec<_>>()
            .join(
                "
",
            )
    }

    fn click<S: 'static>(rt: &mut Runtime<S>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn resize_composer_box_matches_electron_directional_math() {
        let start = ComposerBox {
            x: 100.0,
            y: 100.0,
            width: 500.0,
            height: 400.0,
        };
        let viewport = (1000.0, 800.0);
        let east = resize_composer_box(start, "se", 50.0, -20.0, viewport);
        assert_eq!(east.width, 550.0);
        assert_eq!(east.height, 380.0);
        assert_eq!((east.x, east.y), (100.0, 100.0));

        let west = resize_composer_box(start, "w", 50.0, 0.0, viewport);
        assert_eq!(west.width, 450.0);
        assert_eq!(west.x, 150.0);

        let minimum = resize_composer_box(start, "se", -500.0, -500.0, viewport);
        assert_eq!((minimum.width, minimum.height), (380.0, 300.0));
    }

    #[test]
    fn composer_resize_handles_update_the_docked_window_box() {
        let mut state = AppState::demo();
        state.open_new_compose();
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .any(|element| { element.key.as_deref() == Some("compose-resize-se") })
        );

        let (x, y) = rt.find("compose-resize-se").expect("resize handle");
        rt.pointer_down(x, y);
        rt.frame(0.0);
        rt.pointer_move(x + 28.0, y + 28.0);
        rt.frame(1.0 / 60.0);
        rt.pointer_up(x + 28.0, y + 28.0);
        rt.frame(2.0 / 60.0);

        let value = rt
            .state
            .compose
            .as_ref()
            .and_then(|compose| compose.window_box);
        assert!(value.is_some());
        let value = value.unwrap();
        assert_eq!((value.width, value.height), (728.0, 708.0));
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
                .any(|element| element.key.as_deref() == Some("compose-send-later"))
        );
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-footer-save-status"))
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("composer-save-status"))
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-send-tomorrow"))
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-keep-draft"))
        );
        click(&mut rt, "compose-send-later");
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-send-tomorrow"))
        );
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-send-monday"))
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-send-plus-two"))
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
            assert!(
                state
                    .compose
                    .as_ref()
                    .is_some_and(|compose| compose.send_frozen())
            );
            assert_eq!(state.outbox.len(), outbox_count);
            assert!(state.finish_demo_pending_sends());
            assert!(state.compose.is_none());
            assert_eq!(state.outbox.len(), outbox_count + 1);
            assert!(state.toasts.iter().any(|toast| toast.undo_action.is_some()));
        });
    }

    #[test]
    fn mobile_composer_shows_keep_draft_and_closes_it() {
        let mut state = AppState::demo();
        state.open_new_compose();
        let mut rt = Runtime::new(
            state,
            composer_mobile_view,
            (700.0, 800.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-keep-draft"))
        );
        click(&mut rt, "compose-keep-draft");
        assert!(rt.state.compose.is_none());
    }

    #[test]
    fn inline_reply_keep_draft_closes_after_saving() {
        let mut state = AppState::demo();
        state.open_new_compose();
        if let Some(compose) = &mut state.compose {
            compose.inline_under_mail_id = Some("mail-inline".into());
        }
        fn inline_view(s: &AppState, _: &mut Cx<AppState>) -> El {
            let theme = Emc2Theme::resolve(&s.theme, false);
            let kit = theme.to_kit();
            rune_kit::root(
                view_inline_reply(s, &theme, &kit, "mail-inline")
                    .unwrap_or_else(|| el().key("inline-reply-closed")),
                std::iter::empty(),
            )
        }
        let mut rt = Runtime::new(state, inline_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(visible_text(&rt).contains("Keep draft"));
        assert!(!visible_text(&rt).contains("Save draft"));
        click(&mut rt, "inline-keep-draft");
        assert!(rt.state.compose.is_none());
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

        assert!(view_composer_overlay(&state, &theme, &kit, (1100.0, 800.0)).is_none());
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
            assert!(
                state
                    .pending_outbox_cancels
                    .get(&outbox_id)
                    .is_some_and(|intent| intent.open_composer)
            );
        });
    }

    #[test]
    fn recipient_and_envelope_validation_are_strict_before_send() {
        assert!(valid_email("maya.chen+dev@example.org"));
        assert!(!valid_email("maya@.test"));
        assert!(!valid_email("Maya <maya@example.org>"));
        assert!(!valid_email("maya@example.org, other@example.org"));
        assert!(parse_recipients("maya@example.org, other@example.org", "To").is_ok());
        assert!(parse_recipients("maya@example.org; other@example.org", "To").is_err());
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
    fn envelope_validation_checks_content_before_schedule() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer opens");
            compose.to.replace_text("maya@example.org");
            compose.subject.replace_text("Hello");
            compose.body.replace_text("Body");
        }
        let compose = state.compose.clone().expect("composer opens");
        let past_schedule = Some(state.now_ms() - 1);

        let mut bad = compose.clone();
        bad.to.replace_text("not-an-address");
        let error = validate_send_envelope(&state, &bad, past_schedule).unwrap_err();
        assert!(error.contains("invalid email address"));

        let mut bad = compose.clone();
        bad.subject.replace_text(
            "bad
subject",
        );
        let error = validate_send_envelope(&state, &bad, past_schedule).unwrap_err();
        assert!(error.contains("Subject must be one line"));

        let mut bad = compose.clone();
        bad.body.replace_text("");
        let error = validate_send_envelope(&state, &bad, past_schedule).unwrap_err();
        assert!(error.contains("Write a message"));

        state
            .compose
            .as_mut()
            .expect("composer")
            .to
            .replace_text("not-an-address");
        state
            .compose
            .as_mut()
            .expect("composer")
            .schedule_edit
            .replace_text("not a date");
        schedule_send_now(&mut state);
        let status = &state.compose.as_ref().expect("composer").save_status;
        assert!(status.contains("invalid email address"));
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
    fn plain_drafts_have_no_html_and_mismatched_html_blocks_send() {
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
        let draft = state
            .drafts
            .iter()
            .find(|draft| draft.id == draft_id)
            .expect("draft");
        assert_eq!(draft.body, "Body");
        assert!(draft.html.is_none());
        state
            .drafts
            .iter_mut()
            .find(|draft| draft.id == draft_id)
            .expect("draft")
            .html = Some("<p>Different</p>".into());
        let compose = state.compose.clone().expect("composer");
        assert!(validate_send_envelope(&state, &compose, None).is_err());
    }

    #[test]
    fn rich_formatting_saves_canonical_html_and_derived_plain_text() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer opens");
            compose.to.replace_text("maya@example.org");
            compose.subject.replace_text("Hello");
            compose.body.replace_text("Hello world");
            compose.body.set_selection(6, 11);
            compose.body.toggle_mark(rune::edit::Mark::Bold);
            compose.rich_body = true;
        }
        state.save_current_draft();
        let draft = state
            .drafts
            .iter()
            .find(|draft| {
                Some(&draft.id)
                    == state
                        .compose
                        .as_ref()
                        .and_then(|compose| compose.draft_id.as_ref())
            })
            .expect("draft");
        assert_eq!(
            draft.html.as_deref(),
            Some("<p>Hello <strong>world</strong></p>")
        );
        assert_eq!(draft.body, "Hello world");
    }

    #[test]
    fn link_controls_add_and_cancel_like_electron() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer opens");
            compose.body.replace_text("Hello world");
            compose.body.set_selection(6, 11);
        }
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        click(&mut rt, "compose-format-link");
        assert!(rt.find("compose-link-input").is_some());
        rt.update(|state, _| {
            state
                .compose
                .as_mut()
                .expect("composer")
                .link_edit
                .replace_text("https://example.com");
        });
        assert!(rt.find("compose-add-link").is_some());
        rt.update(|state, _| {
            apply_body_link(state);
            let compose = state.compose.as_ref().expect("composer");
            assert!(!compose.link_open);
            assert!(compose.link_edit.text.is_empty());
            state.save_current_draft();
        });
        rt.update(|state, _| {
            let draft = state
                .drafts
                .iter()
                .find(|draft| {
                    Some(&draft.id)
                        == state
                            .compose
                            .as_ref()
                            .and_then(|compose| compose.draft_id.as_ref())
                })
                .expect("draft");
            assert_eq!(
                draft.html.as_deref(),
                Some(r#"<p>Hello <a href="https://example.com/">world</a></p>"#)
            );
        });

        click(&mut rt, "compose-format-link");
        rt.update(|state, _| {
            state
                .compose
                .as_mut()
                .expect("composer")
                .link_edit
                .replace_text("https://cancelled.example");
        });
        assert!(rt.find("compose-cancel-link").is_some());
        rt.update(|state, _| {
            cancel_body_link(state);
            let compose = state.compose.as_ref().expect("composer");
            assert!(!compose.link_open);
            assert!(compose.link_edit.text.is_empty());
            let draft = state
                .drafts
                .iter()
                .find(|draft| {
                    Some(&draft.id)
                        == state
                            .compose
                            .as_ref()
                            .and_then(|compose| compose.draft_id.as_ref())
                })
                .expect("draft");
            assert_eq!(
                draft.html.as_deref(),
                Some(r#"<p>Hello <a href="https://example.com/">world</a></p>"#)
            );
        });
    }

    #[test]
    fn privacy_veil_hides_nonempty_body_and_reveal_restores_editor() {
        let mut state = AppState::demo();
        state.open_new_compose();
        state
            .compose
            .as_mut()
            .expect("composer")
            .body
            .replace_text("Private draft body");
        state.privacy_mode = true;
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("compose-body-veil").is_some());
        assert!(rt.find("compose-body").is_none());
        click(&mut rt, "compose-body-veil");
        assert!(rt.find("compose-body").is_some());
        assert!(rt.find("compose-body-veil").is_none());
        assert!(rt.state.compose.as_ref().expect("composer").body_revealed);
    }

    #[test]
    fn empty_private_body_stays_editable_until_focus_leaves() {
        let mut state = AppState::demo();
        state.open_new_compose();
        state.compose.as_mut().expect("composer").body_revealed = true;
        state.toggle_privacy_mode();
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("compose-body").is_some());
        assert!(rt.find("compose-body-veil").is_none());
        rt.update(|state, _| {
            state
                .compose
                .as_mut()
                .expect("composer")
                .body
                .replace_text("Q");
        });
        rt.frame(0.0);
        assert!(rt.find("compose-body").is_some());
        rt.update(|state, _| {
            state.compose.as_mut().expect("composer").body_revealed = false;
        });
        rt.frame(0.0);
        assert!(rt.find("compose-body-veil").is_some());
    }

    #[test]
    fn private_link_address_is_masked_and_revealed_on_focus() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer");
            compose.body.replace_text("Draft body");
            compose.link_open = true;
            compose
                .link_edit
                .replace_text("https://private-host.example.test/x");
        }
        state.toggle_privacy_mode();
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let hidden_text = visible_text(&rt);
        assert!(
            hidden_text.contains("Hidden. Focus to edit."),
            "{hidden_text}"
        );
        assert!(!hidden_text.contains("private-host"), "{hidden_text}");
        let (x, y) = rt.find("compose-link-input").expect("link input");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let compose = rt.state.compose.as_ref().expect("composer");
        assert!(!compose.link_veiled);
        assert!(compose.link_hidden_edit.text.is_empty());
        assert_eq!(
            compose.link_edit.text,
            "https://private-host.example.test/x"
        );
    }

    #[test]
    fn private_editor_reveal_preserves_caret_and_selection() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer");
            compose.body.replace_text("Draft body for selection");
            compose.body.set_selection(6, 11);
        }
        state.toggle_privacy_mode();
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("compose-body-veil").is_some());
        let (x, y) = rt.find("compose-body-veil").expect("veil");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let body = &rt.state.compose.as_ref().expect("composer").body;
        assert_eq!((body.anchor, body.focus), (6, 11));
    }

    #[test]
    fn compose_body_paste_drops_source_formatting() {
        let mut state = AppState::demo();
        state.open_new_compose();
        state
            .compose
            .as_mut()
            .expect("composer")
            .body
            .replace_text("xx");
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let (x, y) = rt.find("compose-body").expect("body");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        rt.paste_content(
            rune::clipboard::ClipboardContent::new("plain paste").with_html("<b>plain paste</b>"),
        );
        rt.frame(0.0);
        let body = &rt.state.compose.as_ref().expect("composer").body;
        assert!(body.text.contains("plain paste"));
        assert!(
            body.marks()
                .iter()
                .all(|mark| !matches!(mark.mark, rune::Mark::Bold))
        );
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
        set_compose_account(&mut state, second.clone());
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
    fn account_menu_lists_accounts_and_selects_directly() {
        let mut state = AppState::demo();
        state.open_new_compose();
        let initial = state.compose.as_ref().expect("composer").account_id.clone();
        let other = state
            .accounts
            .iter()
            .find(|account| account.id != initial)
            .expect("demo has multiple accounts")
            .id
            .clone();
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("compose-account-menu").is_none());

        click(&mut rt, "compose-account-picker");
        assert!(rt.find("compose-account-menu").is_some());
        for account_key in [
            "compose-account-option-acct-work",
            "compose-account-option-acct-personal",
            "compose-account-option-acct-studio",
        ] {
            assert!(rt.find(account_key).is_some(), "missing {account_key}");
        }

        click(&mut rt, &format!("compose-account-option-{other}"));
        assert_eq!(
            rt.state.compose.as_ref().expect("composer").account_id,
            other
        );
        assert!(rt.find("compose-account-menu").is_none());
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

    #[test]
    fn recipient_segment_helpers_match_electron_semantics() {
        assert_eq!(active_recipient_query("maya"), "maya");
        assert_eq!(active_recipient_query("a@b.c, pri"), "pri");
        assert_eq!(active_recipient_query("a@b.c;"), "a@b.c;");
        assert_eq!(
            active_recipient_query("\"Doe, Jane\" <jane@x.y>"),
            "Jane\" <jane@x.y>"
        );
        assert_eq!(active_recipient_query("\"Doe, Jane\" <jane@x.y>, bo"), "bo");
        assert_eq!(
            split_recipient_input("a@b.c; d@e.f"),
            vec!["a@b.c; d@e.f".to_string()]
        );
        assert_eq!(
            replace_active_recipient("a@b.c, pri", "priya@x.y"),
            "a@b.c, priya@x.y"
        );
        assert_eq!(
            replace_active_recipient("a@b.c; pri", "priya@x.y"),
            "priya@x.y"
        );
        assert_eq!(replace_active_recipient("  ", "a@b.c"), "a@b.c");
        let listed = listed_recipient_addresses("a@b.c, d@e.f, g@");
        assert!(listed.contains("a@b.c"));
        assert!(listed.contains("d@e.f"));
        assert!(!listed.contains("g@"));
        let listed = listed_recipient_addresses("a@b.c; d@e.f, g@");
        assert!(listed.contains("a@b.c; d@e.f"));
        assert!(!listed.contains("a@b.c"));
        assert!(!listed.contains("d@e.f"));
        assert!(listed_recipient_addresses("a@b.c,").contains("a@b.c"));
    }

    #[test]
    fn recipient_suggestions_rank_dedupe_and_exclude_listed() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer");
            compose.to.replace_text("maya");
        }
        let compose = state.compose.as_ref().expect("composer");
        let suggestions = recipient_suggestions(&state, compose, RecipientField::To);
        // maya.chen exists as both a saved contact and a recent recipient: deduped to one,
        // and the saved entry wins the rank.
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].email, "maya.chen@example.org");
        assert!(suggestions[0].saved);

        state
            .compose
            .as_mut()
            .expect("composer")
            .to
            .replace_text("maya.chen@example.org, r");
        let compose = state.compose.as_ref().expect("composer");
        let suggestions = recipient_suggestions(&state, compose, RecipientField::To);
        assert!(
            suggestions
                .iter()
                .all(|item| item.email != "maya.chen@example.org")
        );
        assert!(
            suggestions
                .iter()
                .any(|item| item.email == "riley@example.com")
        );
    }

    #[test]
    fn recipient_completion_keys_cycle_pick_and_dismiss() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer");
            compose.to.replace_text("maya");
            compose.recipient_completion.field = Some(RecipientField::To);
        }
        let down = rune::KeyEvent::from(rune::Key::Down);
        let up = rune::KeyEvent::from(rune::Key::Up);
        let enter = rune::KeyEvent::from(rune::Key::Enter);
        let escape = rune::KeyEvent::from(rune::Key::Escape);

        assert!(recipient_field_key(&mut state, RecipientField::To, &down));
        assert_eq!(
            state
                .compose
                .as_ref()
                .expect("composer")
                .recipient_completion
                .active,
            Some(0)
        );
        assert!(recipient_field_key(&mut state, RecipientField::To, &up));
        assert_eq!(
            state
                .compose
                .as_ref()
                .expect("composer")
                .recipient_completion
                .active,
            Some(0)
        );
        assert!(recipient_field_key(&mut state, RecipientField::To, &enter));
        assert_eq!(
            state.compose.as_ref().expect("composer").to.text,
            "maya.chen@example.org"
        );

        // A dismissed list stays closed for Enter until the text changes again.
        state
            .compose
            .as_mut()
            .expect("composer")
            .to
            .replace_text("riley");
        recipient_field_changed(&mut state, RecipientField::To);
        assert!(recipient_field_key(&mut state, RecipientField::To, &escape));
        assert!(
            state
                .compose
                .as_ref()
                .expect("composer")
                .recipient_completion
                .dismissed
        );
        assert!(!recipient_field_key(&mut state, RecipientField::To, &enter));
    }

    #[test]
    fn suggestion_panel_renders_only_for_focused_completing_field() {
        let mut state = AppState::demo();
        state.open_new_compose();
        let theme = Emc2Theme::resolve(&state.theme, false);
        let kit = theme.to_kit();
        assert!(recipient_suggestion_panel(&state, &theme, &kit).is_none());

        {
            let compose = state.compose.as_mut().expect("composer");
            compose.to.replace_text("maya");
            compose.to.focused = true;
            compose.recipient_completion.field = Some(RecipientField::To);
        }
        assert!(recipient_suggestion_panel(&state, &theme, &kit).is_some());

        {
            let compose = state.compose.as_mut().expect("composer");
            compose.recipient_completion.dismissed = true;
        }
        assert!(recipient_suggestion_panel(&state, &theme, &kit).is_none());
    }

    #[test]
    fn schedule_edit_parses_local_time_and_validates_window() {
        assert_eq!(parse_schedule_edit_ms("not a date"), None);
        let input = "2030-01-02 03:04";
        let at = parse_schedule_edit_ms(input).expect("valid local time");
        assert_eq!(
            Local
                .timestamp_millis_opt(at)
                .single()
                .map(|time| time.format("%Y-%m-%d %H:%M").to_string()),
            Some(input.to_string())
        );

        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer");
            compose.to.replace_text("maya@example.org");
            compose.subject.replace_text("Scheduled");
            compose.body.replace_text("Body");
            compose.schedule_edit.replace_text("2000-01-01 00:00");
        }
        let outbox_count = state.outbox.len();
        schedule_send_now(&mut state);
        assert_eq!(state.outbox.len(), outbox_count);
        assert!(
            state
                .compose
                .as_ref()
                .expect("composer")
                .save_status
                .contains("at least one minute")
        );

        let future = Local
            .timestamp_millis_opt(state.now_ms() + 2 * 60 * 60 * 1_000)
            .single()
            .expect("time")
            .format("%Y-%m-%d %H:%M")
            .to_string();
        let expected_at = parse_schedule_edit_ms(&future).expect("future local time");
        state
            .compose
            .as_mut()
            .expect("composer")
            .schedule_edit
            .replace_text(future);
        schedule_send_now(&mut state);
        let compose = state.compose.as_ref().expect("frozen composer");
        assert!(compose.send_frozen());
        let pending = state.pending_sends.last().expect("pending send");
        assert_eq!(pending.scheduled_for, Some(expected_at));
        assert!(state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SendMail { schedule_at, .. } if *schedule_at == Some(expected_at)
        )));
    }

    #[test]
    fn schedule_presets_use_local_nine_am_wall_clock() {
        let now_ms = emc2_core::DEMO_NOW;
        let now = Local
            .timestamp_millis_opt(now_ms)
            .single()
            .expect("local now");

        let tomorrow = Local
            .timestamp_millis_opt(tomorrow_morning(now_ms))
            .single()
            .expect("tomorrow preset");
        assert_eq!(
            tomorrow.date_naive(),
            now.date_naive() + chrono::Duration::days(1)
        );
        assert_eq!(tomorrow.format("%H:%M").to_string(), "09:00");

        let monday = Local
            .timestamp_millis_opt(next_monday_morning(now_ms))
            .single()
            .expect("monday preset");
        assert_eq!(monday.weekday(), chrono::Weekday::Mon);
        assert_eq!(monday.format("%H:%M").to_string(), "09:00");
        let weekday = now.weekday().num_days_from_sunday() as i64;
        let mut days = (8 - weekday) % 7;
        if days == 0 {
            days = 7;
        }
        assert_eq!(
            monday.date_naive(),
            now.date_naive() + chrono::Duration::days(days)
        );
        assert!(monday.timestamp_millis() > now_ms);
    }

    #[test]
    fn composer_delete_asks_confirmation_then_discards() {
        let mut state = AppState::demo();
        state.open_new_compose();
        state
            .compose
            .as_mut()
            .expect("composer")
            .to
            .replace_text("maya@example.org");
        let mut rt = Runtime::new(state, composer_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click(&mut rt, "composer-delete-draft");
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-delete-confirmation"))
        );

        click(&mut rt, "compose-delete-cancel");
        rt.frame(0.0);
        rt.update(|state, _| assert!(state.compose.is_some()));

        click(&mut rt, "composer-delete-draft");
        rt.frame(0.0);
        click(&mut rt, "compose-delete-confirm");
        rt.frame(0.0);
        rt.update(|state, _| assert!(state.compose.is_none()));
    }

    #[test]
    fn drafts_page_delete_confirms_and_send_unknown_changes_copy() {
        let mut state = AppState::demo();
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
        state
            .drafts
            .iter_mut()
            .find(|draft| draft.id == draft_id)
            .expect("draft")
            .send_unknown = true;
        let (account_id, revision) = state
            .drafts
            .iter()
            .find(|draft| draft.id == draft_id)
            .map(|draft| (draft.account_id.clone(), draft.revision))
            .expect("draft");
        let pending = PendingDraftDelete::Draft(draft_id.clone());
        assert!(pending_delete_message(&state, &pending).contains("may already have been sent"));

        let mut rt = Runtime::new(state, drafts_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);
        click(&mut rt, &format!("draft-delete-{draft_id}"));
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("compose-delete-confirmation"))
        );
        click(&mut rt, "compose-delete-confirm");
        rt.frame(0.0);
        rt.update(|state, _| {
            assert!(!state.drafts.iter().any(|draft| draft.id == draft_id));
            assert!(state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::DeleteDraftChecked {
                    account_id: command_account,
                    draft_id: command_draft,
                    expected_revision,
                    confirm_unknown: true,
                } if command_draft == &draft_id && command_account == &account_id && *expected_revision == revision
            )));
        });
    }

    fn outbox_test_entry(
        template: &emc2_core::OutboxStatus,
        id: &str,
        state: OutboxState,
        scheduled_for: Option<i64>,
        review: bool,
    ) -> emc2_core::OutboxStatus {
        let mut entry = template.clone();
        entry.id = id.into();
        entry.state = state;
        entry.scheduled_for = scheduled_for;
        entry.review = review;
        entry.due_at = scheduled_for.unwrap_or(entry.due_at);
        entry.warning = None;
        entry
    }

    fn runtime_has_key<S: 'static>(rt: &Runtime<S>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|element| element.key.as_deref() == Some(key))
    }

    fn restored_draft_for(state: &AppState, entry: &emc2_core::OutboxStatus) -> Draft {
        let mut draft = state
            .drafts
            .iter()
            .find(|draft| draft.id == entry.source_draft_id)
            .cloned()
            .expect("source draft");
        draft.revision = entry.source_revision.saturating_add(1);
        draft
    }

    #[test]
    fn scheduled_page_exposes_recovered_and_terminal_entries_without_message_content() {
        let mut state = AppState::demo();
        let template = state.outbox[0].clone();
        let ordinary = outbox_test_entry(
            &template,
            "ordinary-undo",
            OutboxState::Pending,
            None,
            false,
        );
        let recovered = outbox_test_entry(
            &template,
            "recovered-pending",
            OutboxState::Pending,
            None,
            true,
        );
        let submitting = outbox_test_entry(
            &template,
            "submitting",
            OutboxState::Submitting,
            None,
            false,
        );
        let failed = outbox_test_entry(&template, "failed", OutboxState::Failed, None, true);
        let unknown = outbox_test_entry(&template, "unknown", OutboxState::Unknown, None, true);
        let sent = outbox_test_entry(&template, "sent", OutboxState::Sent, None, false);
        state.outbox = vec![ordinary, recovered, submitting, failed, unknown, sent];

        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        assert!(!runtime_has_key(&rt, "scheduled-row-ordinary-undo"));
        for id in [
            "recovered-pending",
            "submitting",
            "failed",
            "unknown",
            "sent",
        ] {
            assert!(
                runtime_has_key(&rt, &format!("scheduled-row-{id}")),
                "missing row for {id}"
            );
        }
        assert!(runtime_has_key(&rt, "scheduled-review-banner"));
        assert!(runtime_has_key(&rt, "scheduled-discard-sent"));
    }

    #[test]
    fn send_now_is_wired_only_for_held_pending_entries() {
        let mut state = AppState::demo();
        let template = state.outbox[0].clone();
        state.outbox = vec![
            outbox_test_entry(&template, "held", OutboxState::Pending, None, true),
            outbox_test_entry(&template, "unknown", OutboxState::Unknown, None, true),
        ];
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        assert!(runtime_has_key(&rt, "scheduled-send-now-held"));
        assert!(!runtime_has_key(&rt, "scheduled-send-now-unknown"));
        click(&mut rt, "scheduled-send-now-held");
        rt.update(|state, _| {
            assert!(state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::SendOutboxNow(id) if id == "held"
            )));
            assert!(state.outbox.iter().any(|entry| entry.id == "held"));
        });
    }

    #[test]
    fn reschedule_panel_sends_explicit_backend_command_without_rearming_local_copy() {
        let state = AppState::demo();
        let entry = state
            .outbox
            .iter()
            .find(|entry| entry.review)
            .expect("review fixture")
            .clone();
        let outbox_id = entry.id.clone();
        let expected_at = state.now_ms() + 60 * 60 * 1_000;
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click(&mut rt, &format!("scheduled-reschedule-{outbox_id}"));
        rt.frame(0.0);
        assert!(runtime_has_key(
            &rt,
            &format!("scheduled-reschedule-panel-{outbox_id}")
        ));
        click(
            &mut rt,
            &format!("scheduled-reschedule-one-hour-{outbox_id}"),
        );
        rt.update(|state, _| {
            assert!(state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::RescheduleOutbox { id, schedule_at }
                    if id == &outbox_id && *schedule_at == expected_at
            )));
            let current = state
                .outbox
                .iter()
                .find(|entry| entry.id == outbox_id)
                .expect("entry remains authoritative");
            assert_eq!(current.scheduled_for, entry.scheduled_for);
            assert!(current.review);
        });
    }

    #[test]
    fn custom_reschedule_time_is_parsed_as_local_time() {
        let state = AppState::demo();
        let entry = state
            .outbox
            .iter()
            .find(|entry| entry.review)
            .expect("review fixture")
            .clone();
        let outbox_id = entry.id.clone();
        let expected_at = state.now_ms() + 2 * 60 * 60 * 1_000;
        let input = Local
            .timestamp_millis_opt(expected_at)
            .single()
            .expect("local time")
            .format("%Y-%m-%d %H:%M")
            .to_string();
        let expected_at = parse_schedule_edit_ms(&input).expect("minute precision");
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click(&mut rt, &format!("scheduled-reschedule-{outbox_id}"));
        rt.frame(0.0);
        rt.update(|state, _| state.outbox_reschedule_edit.replace_text(input));
        rt.frame(0.0);
        click(&mut rt, &format!("scheduled-reschedule-save-{outbox_id}"));
        rt.update(|state, _| {
            assert!(state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::RescheduleOutbox { id, schedule_at }
                    if id == &outbox_id && *schedule_at == expected_at
            )));
        });
    }

    #[test]
    fn reschedule_editor_is_isolated_from_quick_track() {
        let mut state = AppState::demo();
        let entry = state
            .outbox
            .iter()
            .find(|entry| entry.review)
            .expect("review fixture")
            .clone();
        let outbox_id = entry.id.clone();
        state
            .quick_track_edit
            .replace_text("Workspace quick track contents");
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click(&mut rt, &format!("scheduled-reschedule-{outbox_id}"));
        rt.update(|state, _| {
            assert_eq!(
                state.quick_track_edit.text,
                "Workspace quick track contents"
            );
            assert_ne!(
                state.outbox_reschedule_edit.text,
                "Workspace quick track contents"
            );
            state
                .outbox_reschedule_edit
                .replace_text("2030-01-02 03:04");
        });
        rt.frame(0.0);
        click(&mut rt, &format!("scheduled-reschedule-cancel-{outbox_id}"));
        rt.update(|state, _| {
            assert_eq!(
                state.quick_track_edit.text,
                "Workspace quick track contents"
            );
            assert!(state.outbox_reschedule_edit.text.is_empty());
        });
    }

    #[test]
    fn unknown_discard_requires_duplicate_risk_confirmation_payload() {
        let mut state = AppState::demo();
        let template = state.outbox[0].clone();
        state.outbox = vec![outbox_test_entry(
            &template,
            "unknown",
            OutboxState::Unknown,
            None,
            true,
        )];
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        assert!(!runtime_has_key(&rt, "scheduled-send-now-unknown"));
        assert!(!runtime_has_key(&rt, "scheduled-reschedule-unknown"));
        click(&mut rt, "scheduled-discard-unknown");
        rt.frame(0.0);
        assert!(runtime_has_key(&rt, "outbox-discard-confirmation"));
        rt.update(|state, _| {
            assert!(!state.pending_commands.iter().any(|command| {
                matches!(command, BackendCommand::DiscardOutbox { id, .. } if id == "unknown")
            }));
        });

        click(&mut rt, "outbox-discard-confirm");
        rt.frame(0.0);
        rt.update(|state, _| {
            assert!(state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::DiscardOutbox {
                    id,
                    confirm_unknown: true,
                } if id == "unknown"
            )));
            assert!(state.outbox.iter().any(|entry| entry.id == "unknown"));
        });
    }

    #[test]
    fn sent_receipt_dismissal_is_immediate_but_not_optimistic() {
        let mut state = AppState::demo();
        let template = state.outbox[0].clone();
        state.outbox = vec![outbox_test_entry(
            &template,
            "sent",
            OutboxState::Sent,
            Some(emc2_core::DEMO_NOW - 60_000),
            false,
        )];
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click(&mut rt, "scheduled-discard-sent");
        rt.frame(0.0);
        assert!(!runtime_has_key(&rt, "outbox-discard-confirmation"));
        rt.update(|state, _| {
            assert!(state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::DiscardOutbox {
                    id,
                    confirm_unknown: false,
                } if id == "sent"
            )));
            assert!(state.outbox.iter().any(|entry| entry.id == "sent"));
        });
    }

    #[test]
    fn confirmed_edit_restores_draft_in_composer_without_page_watcher() {
        let state = AppState::demo();
        let entry = state.outbox[0].clone();
        let outbox_id = entry.id.clone();
        let draft_id = entry.source_draft_id.clone();
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click(&mut rt, &format!("scheduled-edit-{outbox_id}"));
        rt.update(|state, _| {
            assert!(state.compose.is_none());
            assert!(state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::CancelOutbox(id) if id == &outbox_id
            )));
            state.navigate_to(crate::state::NavRoute::Mail(crate::state::MailView::Inbox));
            let restored = restored_draft_for(state, &entry);
            let completion = state.apply_outbox_cancel_result(&outbox_id, &outbox_id, Ok(restored));
            assert!(completion.is_ok());
        });
        rt.update(|state, _| {
            assert!(
                state
                    .compose
                    .as_ref()
                    .is_some_and(|compose| compose.draft_id.as_deref() == Some(draft_id.as_str()))
            );
            assert!(state.pending_outbox_cancels.is_empty());
            assert!(state.drafts.iter().any(|draft| draft.id == draft_id));
        });
    }

    #[test]
    fn confirmed_edit_preserves_composer_opened_before_completion() {
        let state = AppState::demo();
        let entry = state.outbox[0].clone();
        let outbox_id = entry.id.clone();
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click(&mut rt, &format!("scheduled-edit-{outbox_id}"));
        rt.update(|state, _| {
            state.open_new_compose();
            let restored = restored_draft_for(state, &entry);
            let completion = state.apply_outbox_cancel_result(&outbox_id, &outbox_id, Ok(restored));
            assert!(completion.is_ok_and(|completion| completion.composer_preserved));
        });
        rt.update(|state, _| {
            assert!(
                state
                    .compose
                    .as_ref()
                    .is_some_and(|compose| compose.draft_id.is_none())
            );
        });
    }

    #[test]
    fn confirmed_edit_opens_when_request_time_composer_closes_before_completion() {
        let mut state = AppState::demo();
        let entry = state.outbox[0].clone();
        let outbox_id = entry.id.clone();
        let draft_id = entry.source_draft_id.clone();
        state.open_new_compose();
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click(&mut rt, &format!("scheduled-edit-{outbox_id}"));
        rt.update(|state, _| {
            state.compose = None;
            let restored = restored_draft_for(state, &entry);
            let completion = state.apply_outbox_cancel_result(&outbox_id, &outbox_id, Ok(restored));
            assert!(completion.is_ok());
        });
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
    fn cancel_schedule_restores_draft_without_opening_composer() {
        let state = AppState::demo();
        let entry = state.outbox[0].clone();
        let outbox_id = entry.id.clone();
        let draft_id = entry.source_draft_id.clone();
        let mut rt = Runtime::new(state, scheduled_view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click(&mut rt, &format!("scheduled-cancel-{outbox_id}"));
        rt.update(|state, _| {
            assert!(
                state
                    .pending_outbox_cancels
                    .get(&outbox_id)
                    .is_some_and(|intent| !intent.open_composer)
            );
            let restored = restored_draft_for(state, &entry);
            let completion = state.apply_outbox_cancel_result(&outbox_id, &outbox_id, Ok(restored));
            assert!(completion.is_ok_and(|completion| completion.schedule_only));
        });
        rt.update(|state, _| {
            assert!(state.compose.is_none());
            assert!(state.drafts.iter().any(|draft| draft.id == draft_id));
            assert!(state.pending_outbox_cancels.is_empty());
        });
    }

    #[test]
    fn failed_cancellation_consumes_intent_and_allows_later_restore_request() {
        let mut state = AppState::demo();
        let entry = state.outbox[0].clone();
        let outbox_id = entry.id.clone();

        request_outbox_restore(&mut state, outbox_id.clone(), true);
        assert_eq!(state.pending_outbox_cancels.len(), 1);
        let completion = state.apply_outbox_cancel_result(
            &outbox_id,
            &outbox_id,
            Err("This send is already being submitted.".into()),
        );

        assert!(completion.is_err());
        assert!(state.pending_outbox_cancels.is_empty());
        assert!(state.outbox.iter().any(|entry| entry.id == outbox_id));

        request_outbox_restore(&mut state, outbox_id.clone(), false);
        assert!(
            state
                .pending_outbox_cancels
                .get(&outbox_id)
                .is_some_and(|intent| !intent.open_composer)
        );
        assert_eq!(
            state
                .pending_commands
                .iter()
                .filter(|command| matches!(
                    command,
                    BackendCommand::CancelOutbox(id) if id == &outbox_id
                ))
                .count(),
            2
        );
    }

    #[test]
    fn multiple_outbox_cancellation_requests_can_be_pending() {
        let mut state = AppState::demo();
        let first = state.outbox[0].id.clone();
        let second = state.outbox[1].id.clone();

        request_outbox_restore(&mut state, first.clone(), true);
        request_outbox_restore(&mut state, second.clone(), false);

        assert_eq!(state.pending_outbox_cancels.len(), 2);
        assert!(
            state
                .pending_outbox_cancels
                .get(&first)
                .is_some_and(|intent| intent.open_composer)
        );
        assert!(
            state
                .pending_outbox_cancels
                .get(&second)
                .is_some_and(|intent| !intent.open_composer)
        );
        assert!(
            state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::CancelOutbox(id) if id == &first))
        );
        assert!(
            state.pending_commands.iter().any(
                |command| matches!(command, BackendCommand::CancelOutbox(id) if id == &second)
            )
        );
    }

    #[test]
    fn cancellation_completion_uses_restored_draft_unknown_flag() {
        let mut state = AppState::demo();
        let entry = state.outbox[0].clone();
        let outbox_id = entry.id.clone();
        assert_eq!(entry.state, OutboxState::Pending);

        request_outbox_restore(&mut state, outbox_id.clone(), true);
        let mut restored = restored_draft_for(&state, &entry);
        restored.send_unknown = true;
        let completion = state.apply_outbox_cancel_result(&outbox_id, &outbox_id, Ok(restored));

        assert!(completion.is_ok_and(|completion| completion.send_unknown));
    }

    #[test]
    fn undo_delay_choice_updates_state_and_persists_preferences() {
        let mut state = AppState::demo();
        assert_eq!(undo_delay_index(&state), 2);
        set_compose_undo_delay(&mut state, 0);
        assert_eq!(state.undo_send_delay_secs, 0);
        assert_eq!(state.compose_prefs.undo_send_seconds, Some(0));
        assert_eq!(undo_delay_index(&state), 0);
        set_compose_undo_delay(&mut state, 3);
        assert_eq!(state.undo_send_delay_secs, 30);
        assert_eq!(state.compose_prefs.undo_send_seconds, Some(30));
        assert_eq!(undo_delay_index(&state), 3);
        assert!(
            state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::SaveComposePreferences(_)))
        );
    }
}
