use chrono::{Duration, Local, TimeZone};
use emc2_core::{
    Category, Commitment, CommitmentChange, CommitmentStatus, Mail, Provider, Rule, RuleCondition,
    RuleConditionFlagField, RuleConditionTextField, Unsubscribe, UnsubscribeBlockedReason,
    app_password_help, matching_rule, provider_name, rule_preview_digest, unsubscribe_url,
};
use rune::{
    Align, Anim, Beat, Color, Curve, Easing, El, Key, Link, ScrollSpec, Sequence, Shadow, Side,
    Span, TextStyle, Transition, Tx, col, el, rich, row, spacer, text,
};
use rune_kit::{
    Button, ButtonVariant, Checkbox, ControlSize, IconButton, IconButtonVariant, Kit, Select,
    SelectAppearance, State, TextArea, TextInput,
};
use serde::Serialize;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use crate::compose;
use crate::icons;
use crate::state::{
    AppState, BackendCommand, CalendarEventStepTarget, ComposeMode, ComposeState, DialogKind,
    MailView, MenuAnchor, NavRoute, SavedViewEditKind, SettingsSection, ToastKind, WorkView,
};
use crate::theme::{AppearanceMode, Emc2Theme, FOOTER_HEIGHT, RADIUS_CONTROL};

thread_local! {
    static DIALOG_VIEWPORT: Cell<(f32, f32)> = const { Cell::new((1100.0, 800.0)) };
    static DIALOG_CONTENT_HEIGHTS: RefCell<HashMap<&'static str, f32>> = RefCell::new(HashMap::new());
}

const DIALOG_SPRING_BEATS: &[Beat] = &[
    Beat::new(0.0)
        .opacity(0.0)
        .scale(0.98)
        .translate(0.0, 8.0)
        .easing(Easing::LINEAR),
    Beat::new(0.01008)
        .opacity(0.06)
        .scale(0.9812)
        .translate(0.0, 7.52)
        .easing(Easing::LINEAR),
    Beat::new(0.02226)
        .opacity(0.23)
        .scale(0.9846)
        .translate(0.0, 6.16)
        .easing(Easing::LINEAR),
    Beat::new(0.03906)
        .opacity(0.48)
        .scale(0.9896)
        .translate(0.0, 4.16)
        .easing(Easing::LINEAR),
    Beat::new(0.05796)
        .opacity(0.71)
        .scale(0.9942)
        .translate(0.0, 2.32)
        .easing(Easing::LINEAR),
    Beat::new(0.07812)
        .opacity(0.87)
        .scale(0.9974)
        .translate(0.0, 1.04)
        .easing(Easing::LINEAR),
    Beat::new(0.09996)
        .opacity(0.96)
        .scale(0.9992)
        .translate(0.0, 0.32)
        .easing(Easing::LINEAR),
    Beat::new(0.12474)
        .opacity(1.0)
        .scale(1.0001)
        .translate(0.0, -0.04)
        .easing(Easing::LINEAR),
    Beat::new(0.1512)
        .opacity(1.0)
        .scale(1.0004)
        .translate(0.0, -0.16)
        .easing(Easing::LINEAR),
    Beat::new(0.189)
        .opacity(1.0)
        .scale(1.00024)
        .translate(0.0, -0.096)
        .easing(Easing::LINEAR),
    Beat::new(0.252)
        .opacity(1.0)
        .scale(1.00004)
        .translate(0.0, -0.016)
        .easing(Easing::LINEAR),
    Beat::new(0.42)
        .opacity(1.0)
        .scale(1.0)
        .translate(0.0, 0.0)
        .easing(Easing::LINEAR),
];

const COMMAND_INSTANT_BEATS: &[Beat] = &[
    Beat::new(0.0)
        .opacity(1.0)
        .scale(1.0)
        .translate(0.0, 0.0)
        .easing(Easing::LINEAR),
    Beat::new(0.000001)
        .opacity(1.0)
        .scale(1.0)
        .translate(0.0, 0.0)
        .easing(Easing::LINEAR),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TeachConditionChoice {
    #[default]
    Sender,
    Subject,
    Body,
    Recipient,
    HasAttachment,
    DirectQuestion,
}

#[derive(Clone, Debug, Default)]
struct TeachUiState {
    condition: TeachConditionChoice,
    send_select_open: bool,
    relevance_select_open: bool,
    condition_select_open: bool,
    preview_digest: Option<String>,
    error: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct SnoozeUiState {
    custom_open: bool,
    initialized_for: Option<String>,
    error: Option<String>,
}

thread_local! {
    static PALETTE_ACTIVE: RefCell<Option<String>> = const { RefCell::new(None) };
    static SNOOZE_UI: RefCell<SnoozeUiState> = RefCell::new(SnoozeUiState::default());
    static TEACH_UI: RefCell<TeachUiState> = RefCell::new(TeachUiState::default());
    static UNSUBSCRIBE_REVEALED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static UNSUBSCRIBE_PRIVACY_WAS_ON: RefCell<bool> = const { RefCell::new(false) };
    static GMAIL_LABEL_SELECTIONS: RefCell<HashMap<String, Vec<String>>> = RefCell::new(HashMap::new());
}

pub(crate) fn close_dialog(s: &mut AppState) {
    if matches!(s.dialog, Some(DialogKind::SavedViewEditor)) {
        s.saved_view_edit = None;
        s.saved_view_name_edit.replace_text("");
    }
    if matches!(s.dialog, Some(DialogKind::CalendarEventEditor)) {
        s.calendar_event_form = None;
    }
    if matches!(s.dialog, Some(DialogKind::ConnectAccount)) {
        s.connect_form.form_visible = false;
    }
    if matches!(s.dialog, Some(DialogKind::CommandPalette)) {
        PALETTE_ACTIVE.with(|active| *active.borrow_mut() = None);
    }
    if matches!(s.dialog, Some(DialogKind::Snooze(_))) {
        SNOOZE_UI.with(|ui| *ui.borrow_mut() = SnoozeUiState::default());
        s.command_palette_edit.replace_text("");
        s.command_palette_edit.focused = false;
    }
    if matches!(s.dialog, Some(DialogKind::BulkSnooze(_))) {
        s.bulk_snooze_edit.replace_text("");
        s.bulk_snooze_edit.focused = false;
        s.bulk_snooze_error = None;
    }
    if matches!(s.dialog, Some(DialogKind::Teach)) {
        TEACH_UI.with(|ui| *ui.borrow_mut() = TeachUiState::default());
        s.command_palette_edit.replace_text("");
        s.command_palette_edit.focused = false;
    }
    if let Some(DialogKind::GmailLabels(mail_id)) = &s.dialog {
        let mail_id = mail_id.clone();
        GMAIL_LABEL_SELECTIONS.with(|selections| selections.borrow_mut().remove(&mail_id));
    }
    s.dialog = None;
    s.clear_menu_state();
    s.command_palette_edit.focused = false;
}

fn text_button(
    label: impl Into<String>,
    key: impl Into<String>,
    kit: &Kit,
    variant: ButtonVariant,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    text_button_maybe_disabled(label, key, kit, variant, false, action)
}

fn text_button_maybe_disabled(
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

fn browser_form_button_metrics(button: El) -> El {
    button.h(38.0).px(14.0).radius(RADIUS_CONTROL)
}

fn form_text_button(
    label: impl Into<String>,
    key: impl Into<String>,
    kit: &Kit,
    variant: ButtonVariant,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    browser_form_button_metrics(text_button(label, key, kit, variant, action))
}

fn form_icon_button_maybe_disabled(
    label: &'static str,
    key: impl Into<String>,
    glyph: &'static rune::Icon,
    kit: &Kit,
    variant: ButtonVariant,
    disabled: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    let mut button = Button::new(label)
        .variant(variant)
        .label_with(move |font, ink| {
            row()
                .center_y()
                .gap(6.0)
                .child(text(label).font(font).color(ink))
                .child(rune::icon(glyph, 12.0).color(ink).a11y_hidden())
        });
    if disabled {
        button = button.state(State::Disabled);
    }
    browser_form_button_metrics(button.on_press(action).build(kit).key(key))
}

fn form_text_button_maybe_disabled(
    label: impl Into<String>,
    key: impl Into<String>,
    kit: &Kit,
    variant: ButtonVariant,
    disabled: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    browser_form_button_metrics(text_button_maybe_disabled(
        label, key, kit, variant, disabled, action,
    ))
}

fn form_actions_row(key: &'static str, theme: &Emc2Theme) -> El {
    row()
        .key(key)
        .w_full()
        .justify_between()
        .center_y()
        .gap(16.0)
        .mt(6.0)
        .pt(16.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], theme.line)
}

fn close_button_with_close(key: &'static str, kit: &Kit, close: fn(&mut AppState)) -> El {
    IconButton::new(&icons::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Regular)
        .label("Close")
        .help("Close")
        .on_press(close)
        .build(kit)
        .key(key)
}

pub(crate) fn dialog_frame_with_close(
    key: &'static str,
    title: &'static str,
    width: f32,
    theme: &Emc2Theme,
    kit: &Kit,
    close: fn(&mut AppState),
    body: El,
) -> El {
    let viewport = DIALOG_VIEWPORT.with(Cell::get);
    let width = width.min((viewport.0 - 48.0).max(0.0));
    let max_height = (viewport.1 * 0.9).max(0.0);
    let measured_height = DIALOG_CONTENT_HEIGHTS.with(|heights| heights.borrow().get(key).copied());
    let mut panel = col()
        .key(key)
        .role("dialog")
        .label(title)
        .w(width)
        .max_w(width)
        .radius(14.0)
        .fill(theme.surface.alpha(0.82))
        .border(1.0, theme.line_2)
        .shadow(
            24.0,
            64.0,
            Color::BLACK.alpha(if theme.is_dark { 0.55 } else { 0.18 }),
        )
        .backdrop_blur(16.0)
        .padding(24.0)
        .transition(Transition::none())
        .sequence(Sequence::new(if key == "command-palette" {
            COMMAND_INSTANT_BEATS
        } else {
            DIALOG_SPRING_BEATS
        }))
        .clip_rounded(14.0)
        .scroll(ScrollSpec::default());
    if let Some(content_height) = measured_height {
        panel = panel.h((content_height + 48.0).min(max_height));
    }
    let content = col()
        .key("dialog-content")
        .w_full()
        .child(
            row()
                .key("dialog-header")
                .w_full()
                .center_y()
                .pb(14.0)
                .child(
                    text(title)
                        .key("dialog-title")
                        .font(TextStyle {
                            size: theme.scaled(17.0),
                            weight: 500.0,
                            tracking: theme.scaled(-0.425),
                            ..kit.ty.ui_medium
                        })
                        .color(theme.text)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(close_button_with_close("dialog-close", kit, close)),
        )
        .child(body)
        .on_layout_any(move |rect, tx| {
            let height = rect[3];
            let changed = DIALOG_CONTENT_HEIGHTS.with(|heights| {
                let mut heights = heights.borrow_mut();
                let old = heights.get(key).copied();
                if old.is_none_or(|old| (old - height).abs() > 0.5) {
                    heights.insert(key, height);
                    true
                } else {
                    false
                }
            });
            if !changed {
                tx.live_only();
            }
        });
    let panel = panel.child(content).modal(true, close);

    el().key(format!("{key}-overlay"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .transition(Transition::none())
        .child(
            el().key(format!("{key}-scrim"))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(theme.bg.alpha(0.48))
                .transition(Transition::opacity())
                .transition_motion(
                    Curve::tween(0.2, Easing::cubic(0.22, 1.0, 0.36, 1.0)),
                    Anim::INSTANT,
                ),
        )
        .child(
            col()
                .key(format!("{key}-center"))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .padding(24.0)
                .center()
                .transition(Transition::none())
                .child(panel),
        )
}

fn dialog_frame(
    key: &'static str,
    title: &'static str,
    width: f32,
    theme: &Emc2Theme,
    kit: &Kit,
    body: El,
) -> El {
    dialog_frame_with_close(key, title, width, theme, kit, close_dialog, body)
}

fn input_field(
    edit: &rune::TextEdit,
    label: &'static str,
    placeholder: &'static str,
    key: &'static str,
    kit: &Kit,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    TextInput::new(edit)
        .height(40.0)
        .width(None)
        .label(label)
        .placeholder(placeholder)
        .on_edit(select)
        .build(kit)
        .key(key)
}

fn secure_input_field(
    edit: &rune::TextEdit,
    label: &'static str,
    placeholder: &'static str,
    key: &'static str,
    kit: &Kit,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    TextInput::new(edit)
        .secure()
        .height(40.0)
        .width(None)
        .label(label)
        .placeholder(placeholder)
        .on_edit(select)
        .build(kit)
        .key(key)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MailActionKind {
    Open,
    Read,
    Unread,
    Inbox,
    Pin,
    Reply,
    ReplyAll,
    Forward,
    Archive,
    Handle,
    Unhandle,
    Snooze,
    Unsnooze,
    Trash,
    Track,
    Meeting,
    Teach,
}

impl MailActionKind {
    fn id(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Read => "read",
            Self::Unread => "unread",
            Self::Inbox => "inbox",
            Self::Pin => "pin",
            Self::Reply => "reply",
            Self::ReplyAll => "reply-all",
            Self::Forward => "forward-mail",
            Self::Archive => "archive",
            Self::Handle => "handle",
            Self::Unhandle => "unhandle",
            Self::Snooze => "snooze",
            Self::Unsnooze => "unsnooze",
            Self::Trash => "trash",
            Self::Track => "track",
            Self::Meeting => "meeting",
            Self::Teach => "teach",
        }
    }
    fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::Archive => &["done"],
            Self::Snooze | Self::Unsnooze => &["later"],
            Self::Trash => &["delete"],
            Self::Reply => &["answer"],
            Self::Teach => &["learn"],
            _ => &[],
        }
    }
}

#[derive(Clone)]
enum PaletteAction {
    NewMessage,
    Route(NavRoute),
    TogglePrivacy,
    ToggleImages,
    ToggleTheme,
    SyncAll,
    ConnectAccount,
    Shortcuts,
    SaveView,
    SavedView(String),
    RenameSavedView(String),
    DeleteSavedView(String),
    Mail(MailActionKind, String),
}

#[derive(Clone)]
struct PaletteCommand {
    id: String,
    title: String,
    section: &'static str,
    aliases: Vec<&'static str>,
    shortcut: Option<&'static str>,
    disabled_reason: Option<String>,
    action: PaletteAction,
}

impl PaletteCommand {
    fn new(id: &str, title: &str, section: &'static str, action: PaletteAction) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            section,
            aliases: Vec::new(),
            shortcut: None,
            disabled_reason: None,
            action,
        }
    }
}

fn palette_rank(command: &PaletteCommand, query: &str) -> Option<u8> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let title = command.title.to_lowercase();
    if title == query {
        Some(0)
    } else if command
        .aliases
        .iter()
        .any(|alias| alias.to_lowercase().contains(&query))
    {
        Some(1)
    } else if title.contains(&query) {
        Some(2)
    } else {
        None
    }
}

fn selected_action_mail(state: &AppState) -> Option<Mail> {
    let id = state
        .open_mail_id
        .as_ref()
        .or(state.cursor_mail_id.as_ref())?;
    state.messages.iter().find(|mail| mail.id == *id).cloned()
}

fn trash_unavailable_reason(state: &AppState, mail: &Mail) -> Option<String> {
    let provider = state
        .accounts
        .iter()
        .find(|account| account.id == mail.account_id)
        .map(|account| account.provider);
    (mail.archived && provider != Some(Provider::Gmail) && mail.message_id.is_none()).then(|| {
        "Move to Trash is unavailable for this archived email because its Message-ID is missing. Move it in your provider.".into()
    })
}

fn action_disabled(state: &AppState, mail: Option<&Mail>, kind: MailActionKind) -> Option<String> {
    let Some(mail) = mail else {
        return Some("Select an email first".into());
    };
    let sent = mail.direction == Some(emc2_core::MailDirection::Sent);
    let pending = state.mail_mutation_busy(&mail.id);
    let read_pending = state
        .pending_reads
        .contains(&(mail.id.clone(), mail.account_id.clone()));
    let pending_reason = || pending.then(|| "An action is pending for this email".into());
    let reading_reason = || read_pending.then(|| "Update in progress".into());
    let syncing_reason = || state.syncing.then(|| "Mail is syncing".into());
    let compose_reason =
        || (!state.pending_sends.is_empty()).then(|| "Another action is in progress".into());
    let mailbox_reason = || {
        if mail.archived {
            Some("Already archived".into())
        } else if sent {
            Some("Not available for sent mail".into())
        } else {
            pending_reason().or_else(syncing_reason)
        }
    };
    match kind {
        MailActionKind::Open => None,
        MailActionKind::Read => {
            if sent {
                Some("Sent mail is already read".into())
            } else if !mail.unread {
                Some("Already read".into())
            } else {
                reading_reason().or_else(pending_reason)
            }
        }
        MailActionKind::Unread => {
            if sent {
                Some("Not available for sent mail".into())
            } else if mail.unread {
                Some("Already unread".into())
            } else {
                reading_reason()
                    .or_else(pending_reason)
                    .or_else(syncing_reason)
            }
        }
        MailActionKind::Inbox => {
            if sent {
                Some("Not available for sent mail".into())
            } else if !mail.archived {
                Some("Already in Inbox".into())
            } else {
                pending_reason().or_else(syncing_reason)
            }
        }
        MailActionKind::Pin | MailActionKind::Unhandle => pending_reason(),
        MailActionKind::Reply | MailActionKind::ReplyAll => compose_reason(),
        MailActionKind::Forward => pending_reason(),
        MailActionKind::Archive | MailActionKind::Snooze => mailbox_reason(),
        MailActionKind::Handle => {
            if mail.archived {
                Some("Already archived".into())
            } else if sent {
                Some("Not available for sent mail".into())
            } else {
                pending_reason()
            }
        }
        MailActionKind::Unsnooze => pending_reason().or_else(syncing_reason),
        MailActionKind::Trash => trash_unavailable_reason(state, mail)
            .or_else(pending_reason)
            .or_else(syncing_reason),
        MailActionKind::Track | MailActionKind::Meeting => compose_reason(),
        MailActionKind::Teach => compose_reason().or_else(syncing_reason),
    }
}

fn execute_mail_action(s: &mut AppState, kind: MailActionKind, mail_id: &str) {
    match kind {
        MailActionKind::Open => s.open_mail(mail_id),
        MailActionKind::Read => s.set_mail_unread(mail_id, false),
        MailActionKind::Unread => s.toggle_unread(mail_id),
        MailActionKind::Inbox => s.restore_mail_to_inbox(mail_id),
        MailActionKind::Unsnooze => s.unsnooze_mail(mail_id),
        MailActionKind::Pin => s.toggle_pin(mail_id),
        MailActionKind::Reply => s.open_reply(mail_id, false, false),
        MailActionKind::ReplyAll => s.open_reply(mail_id, true, false),
        MailActionKind::Forward => s.open_forward(mail_id),
        MailActionKind::Archive => s.archive_mail(mail_id),
        MailActionKind::Handle => s.mark_handled(mail_id),
        MailActionKind::Unhandle => s.unhandle_mail(mail_id),
        MailActionKind::Snooze => {
            s.open_snooze_dialog(mail_id);
        }
        MailActionKind::Trash => {
            s.dialog = Some(DialogKind::ReaderMoreMenu(format!(
                "{mail_id}\u{1f}trash-confirm"
            )));
        }
        MailActionKind::Track => track_as_commitment(s, mail_id),
        MailActionKind::Meeting => s.open_meeting_dialog(mail_id),
        MailActionKind::Teach => {
            if let Some(mail) = s.messages.iter().find(|mail| mail.id == mail_id).cloned() {
                s.open_teach_dialog(&mail.id);
            }
        }
    }
}

fn mail_palette_entries(
    state: &AppState,
) -> Vec<(MailActionKind, String, Option<&'static str>, String)> {
    let selected = selected_action_mail(state);
    let snoozed = selected
        .as_ref()
        .is_some_and(|mail| mail.snoozed_until.is_some());
    let handled = selected.as_ref().is_some_and(|mail| mail.handled.is_some());
    let items: [(MailActionKind, &str, Option<&'static str>); 16] = [
        (MailActionKind::Open, "Open", Some("Enter")),
        (MailActionKind::Read, "Mark as read", Some("r")),
        (MailActionKind::Unread, "Mark as unread", Some("u")),
        (MailActionKind::Inbox, "Move to Inbox", Some("i")),
        (MailActionKind::Pin, "Pin email", Some("p")),
        (MailActionKind::Reply, "Reply", Some("r")),
        (MailActionKind::ReplyAll, "Reply all", Some("a")),
        (MailActionKind::Forward, "Forward message", Some("f")),
        (MailActionKind::Archive, "Archive", Some("e")),
        (MailActionKind::Handle, "Mark handled", None),
        (MailActionKind::Snooze, "Snooze", Some("s")),
        (MailActionKind::Unsnooze, "Return to inbox", None),
        (MailActionKind::Trash, "Move to Trash", None),
        (MailActionKind::Track, "Track work", None),
        (MailActionKind::Meeting, "Schedule meeting", None),
        (MailActionKind::Teach, "Teach sorting", Some("t")),
    ];
    items
        .into_iter()
        .filter_map(|(kind, label, shortcut)| {
            let (kind, label) = if kind == MailActionKind::Handle && handled {
                (MailActionKind::Unhandle, "Return to inbox (undo Handled)")
            } else {
                (kind, label)
            };
            if kind == MailActionKind::Snooze && snoozed {
                return None;
            }
            if kind == MailActionKind::Unsnooze && !snoozed {
                return None;
            }
            let mail_id = selected
                .as_ref()
                .map(|mail| mail.id.clone())
                .unwrap_or_default();
            let reason = action_disabled(state, selected.as_ref(), kind).unwrap_or_default();
            Some((
                kind,
                label.to_string(),
                shortcut,
                mail_id + "\u{1f}" + &reason,
            ))
        })
        .collect()
}

fn palette_commands(state: &AppState) -> Vec<PaletteCommand> {
    let mut commands = Vec::new();
    for (id, title, route) in [
        ("inbox", "Open Inbox", NavRoute::Mail(MailView::Inbox)),
        ("actions", "Open Today", NavRoute::Work(WorkView::Today)),
        (
            "calendar",
            "Open Calendar",
            NavRoute::Work(WorkView::Calendar),
        ),
        (
            "projects",
            "Open Projects",
            NavRoute::Work(WorkView::Projects),
        ),
        (
            "agents",
            "Open Agent review",
            NavRoute::Work(WorkView::AgentReview),
        ),
        (
            "contacts",
            "Open Contacts",
            NavRoute::Work(WorkView::Contacts),
        ),
        ("sent", "Open Sent", NavRoute::Mail(MailView::Sent)),
        (
            "all",
            "Open All cached",
            NavRoute::Mail(MailView::AllCached),
        ),
        ("drafts", "Open Drafts", NavRoute::Mail(MailView::Drafts)),
        (
            "scheduled",
            "Open Scheduled",
            NavRoute::Mail(MailView::Scheduled),
        ),
        ("archive", "Show Archive", NavRoute::Mail(MailView::Archive)),
        ("handled", "Show Handled", NavRoute::Mail(MailView::Handled)),
        ("snoozed", "Show Snoozed", NavRoute::Mail(MailView::Snoozed)),
    ] {
        let mut command = PaletteCommand::new(id, title, "Navigation", PaletteAction::Route(route));
        if id == "drafts" && state.accounts.is_empty() {
            command.disabled_reason = Some("Add an account first".into());
        }
        commands.push(command);
    }
    for (id, title, action, aliases) in [
        (
            "compose",
            "New message",
            PaletteAction::NewMessage,
            vec!["new", "write"],
        ),
        (
            "search",
            "Search mail",
            PaletteAction::Route(NavRoute::Mail(MailView::Inbox)),
            vec!["find"],
        ),
        (
            "settings",
            "Settings",
            PaletteAction::Route(NavRoute::Settings(SettingsSection::Appearance)),
            vec!["preferences"],
        ),
        (
            "privacy",
            "Toggle Privacy mode",
            PaletteAction::TogglePrivacy,
            vec!["redact", "hide"],
        ),
        (
            "images",
            "Toggle Remote images",
            PaletteAction::ToggleImages,
            vec![],
        ),
        (
            "theme",
            "Toggle Dark/Light theme",
            PaletteAction::ToggleTheme,
            vec![],
        ),
        ("sync", "Sync mail", PaletteAction::SyncAll, vec!["refresh"]),
        (
            "connect-account",
            "Connect account",
            PaletteAction::ConnectAccount,
            vec!["add account"],
        ),
        (
            "help",
            "Keyboard shortcuts",
            PaletteAction::Shortcuts,
            vec!["keys"],
        ),
    ] {
        let mut command = PaletteCommand::new(id, title, "Navigation", action);
        command.aliases = aliases;
        if id == "compose" && state.accounts.is_empty() {
            command.disabled_reason = Some("Add an account first".into());
        }
        if id == "sync" {
            command.disabled_reason = if state.accounts.is_empty() {
                Some("Add an account first".into())
            } else if state.syncing {
                Some("Already syncing".into())
            } else {
                None
            };
        }
        commands.push(command);
    }
    let mut save_command = PaletteCommand::new(
        "save-view",
        "Save current view",
        "Navigation",
        PaletteAction::SaveView,
    );
    if !state.can_save_current_view() {
        save_command.disabled_reason = Some("Search or apply a mail filter first".into());
    }
    commands.push(save_command);
    for (index, view) in state.saved_views.iter().enumerate() {
        let label = if state.privacy_mode {
            format!("Saved view {}", index + 1)
        } else {
            view.name.clone()
        };
        let account_filter = view.definition.account_filter.trim();
        let any_account = account_filter.is_empty() || account_filter == "all";
        let account_available = any_account
            || state
                .accounts
                .iter()
                .any(|account| account.id == account_filter || account.email == account_filter);
        let label_filter = view.definition.label_filter.trim();
        let any_label = label_filter.is_empty() || label_filter == "all";
        let label_available = any_label
            || state.labels.iter().any(|label| {
                format!("{}:{}", label.account_id, label.id) == label_filter
                    && (any_account || account_filter == label.account_id)
            });
        let available = account_available && label_available;
        let mut open = PaletteCommand::new(
            &format!("saved-open-{}", view.id),
            &format!("Open {label}"),
            "Navigation",
            PaletteAction::SavedView(view.id.clone()),
        );
        if !available {
            open.disabled_reason = Some("The saved account or label is no longer available".into());
        }
        commands.push(open);
        commands.push(PaletteCommand::new(
            &format!("saved-rename-{}", view.id),
            &format!("Rename {label}"),
            "Navigation",
            PaletteAction::RenameSavedView(view.id.clone()),
        ));
        commands.push(PaletteCommand::new(
            &format!("saved-delete-{}", view.id),
            &format!("Delete {label}"),
            "Navigation",
            PaletteAction::DeleteSavedView(view.id.clone()),
        ));
    }
    commands.extend(mail_palette_entries(state).into_iter().map(
        |(kind, title, shortcut, packed)| {
            let mut parts = packed.split('\u{1f}');
            let mail_id = parts.next().unwrap_or_default().to_string();
            let reason = parts.next().unwrap_or_default();
            let mut command = PaletteCommand::new(
                &format!("mail-{}", kind.id()),
                &title,
                "Selected email",
                PaletteAction::Mail(kind, mail_id),
            );
            command.aliases = kind.aliases().to_vec();
            command.shortcut = shortcut;
            if !reason.is_empty() {
                command.disabled_reason = Some(reason.into());
            }
            command
        },
    ));
    commands
}

fn execute_palette_action(s: &mut AppState, action: PaletteAction) {
    let mut next_dialog = None;
    match action {
        PaletteAction::NewMessage => s.open_new_compose(),
        PaletteAction::Route(route) => {
            s.route = route;
            s.close_reader();
        }
        PaletteAction::TogglePrivacy => s.toggle_privacy_mode(),
        PaletteAction::ToggleImages => s.toggle_remote_images(),
        PaletteAction::ToggleTheme => {
            s.theme.appearance = if s.theme.appearance == AppearanceMode::Dark {
                AppearanceMode::Light
            } else {
                AppearanceMode::Dark
            };
        }
        PaletteAction::SyncAll => {
            if !s.accounts.is_empty() && !s.syncing {
                s.pending_commands.push(BackendCommand::SyncAll);
                s.syncing = true;
            }
        }
        PaletteAction::ConnectAccount => next_dialog = Some(DialogKind::ConnectAccount),
        PaletteAction::Shortcuts => next_dialog = Some(DialogKind::Shortcuts),
        PaletteAction::SaveView => {
            s.open_saved_view_create();
            next_dialog = s.dialog.clone();
        }
        PaletteAction::SavedView(id) => s.apply_saved_view(&id),
        PaletteAction::RenameSavedView(id) => {
            s.open_saved_view_rename(&id);
            next_dialog = s.dialog.clone();
        }
        PaletteAction::DeleteSavedView(id) => {
            s.open_saved_view_delete(&id);
            next_dialog = s.dialog.clone();
        }
        PaletteAction::Mail(kind, mail_id) => execute_mail_action(s, kind, &mail_id),
    }
    if s.compose.is_some() {
        s.save_current_draft();
    }
    PALETTE_ACTIVE.with(|active| *active.borrow_mut() = None);
    s.command_palette_edit.focused = false;
    s.dialog = next_dialog;
}

fn command_row(command: PaletteCommand, active: bool, theme: &Emc2Theme, kit: &Kit) -> El {
    let action = command.action.clone();
    let row_id = command.id.clone();
    let disabled = command.disabled_reason.is_some();
    let mut item = row()
        .key(format!("command-{}", command.id))
        .role("option")
        .label(command.title.clone())
        .focus_selected(active)
        .disabled(disabled)
        .focusable(!disabled)
        .hit()
        .w_full()
        .px(10.0)
        .py(9.0)
        .center_y()
        .gap(16.0)
        .radius(RADIUS_CONTROL)
        .child(
            text(command.title)
                .key("command-title")
                .font(kit.ty.ui)
                .color(if disabled {
                    theme.text_faint
                } else {
                    theme.text
                })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    let mut side = row().key("command-side").center_y().gap(10.0);
    if let Some(reason) = command.disabled_reason {
        item = item.description(reason.clone());
        side = side.child(
            text(reason)
                .key("command-reason")
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint)
                .shrink()
                .truncate(),
        );
    }
    if let Some(shortcut) = command.shortcut {
        side = side.child(
            text(shortcut)
                .key("command-shortcut")
                .font(kit.ty.mono)
                .color(theme.text_faint),
        );
    }
    item = item.child(side);
    if active {
        item = item.fill(theme.selected);
    }
    if !disabled {
        item = item.on_hover(move |_s: &mut AppState| {
            PALETTE_ACTIVE.with(|active| *active.borrow_mut() = Some(row_id.clone()));
        });
    }
    item.on_press(move |s: &mut AppState| {
        if !disabled {
            execute_palette_action(s, action.clone())
        }
    })
}

fn filtered_palette_commands(state: &AppState) -> Vec<PaletteCommand> {
    let query = state.command_palette_edit.text.trim().to_lowercase();
    let mut ranked = palette_commands(state)
        .into_iter()
        .filter_map(|command| palette_rank(&command, &query).map(|rank| (rank, command)))
        .collect::<Vec<_>>();
    ranked.sort_by_key(|(rank, command)| {
        (
            *rank,
            if command.section == "Selected email" {
                0
            } else {
                1
            },
        )
    });
    ranked.into_iter().map(|(_, command)| command).collect()
}

fn active_palette_command(state: &AppState) -> Option<PaletteCommand> {
    let commands = filtered_palette_commands(state);
    let active = PALETTE_ACTIVE.with(|value| value.borrow().clone());
    commands
        .iter()
        .find(|command| Some(command.id.clone()) == active && command.disabled_reason.is_none())
        .or_else(|| {
            commands
                .iter()
                .find(|command| command.disabled_reason.is_none())
        })
        .cloned()
}

fn move_palette_active(s: &mut AppState, delta: isize) {
    let enabled = filtered_palette_commands(s)
        .into_iter()
        .filter(|command| command.disabled_reason.is_none())
        .collect::<Vec<_>>();
    if enabled.is_empty() {
        return;
    }
    let current = PALETTE_ACTIVE.with(|value| value.borrow().clone());
    let index = enabled
        .iter()
        .position(|command| Some(command.id.clone()) == current)
        .unwrap_or(0);
    let next = (index as isize + delta).rem_euclid(enabled.len() as isize) as usize;
    let id = enabled[next].id.clone();
    PALETTE_ACTIVE.with(|value| *value.borrow_mut() = Some(id));
}

fn execute_active_palette_command(s: &mut AppState) {
    if let Some(command) = active_palette_command(s) {
        execute_palette_action(s, command.action);
    }
}

fn command_palette(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    viewport_size: (f32, f32),
) -> El {
    let commands = filtered_palette_commands(state);
    let active = active_palette_command(state).map(|command| command.id);
    let list = if commands.is_empty() {
        col()
            .key("command-results")
            .w_full()
            .px(10.0)
            .py(12.0)
            .child(
                text("No matching commands")
                    .key("command-empty")
                    .font(kit.ty.text_xsmall)
                    .color(theme.text_faint),
            )
    } else {
        let mut results = col()
            .key("command-results")
            .role("listbox")
            .label("Commands")
            .w_full()
            .max_h((viewport_size.1 * 0.5).min(360.0))
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            });
        let mut first_group = true;
        for section in ["Selected email", "Navigation"] {
            let section_commands = commands
                .iter()
                .filter(|command| command.section == section)
                .collect::<Vec<_>>();
            if section_commands.is_empty() {
                continue;
            }
            let mut group = col()
                .key(format!("command-group-{}", section.replace(' ', "-")))
                .role("group")
                .label(section)
                .w_full();
            if first_group {
                first_group = false;
            } else {
                group = group.mt(6.0).border_sides([1.0, 0.0, 0.0, 0.0], theme.line);
            }
            group = group.child(
                text(section)
                    .key("command-group-label")
                    .font(kit.ty.small)
                    .color(theme.text_faint)
                    .px(10.0)
                    .pt(8.0)
                    .pb(2.0),
            );
            let active = active.clone();
            for command in section_commands {
                let is_active = active.as_deref() == Some(command.id.as_str());
                group = group.child(command_row(command.clone(), is_active, theme, kit));
            }
            results = results.child(group);
        }
        results
    };
    let body = col()
        .key("command-palette-body")
        .w_full()
        .gap(10.0)
        .child(
            TextInput::new(&state.command_palette_edit)
                .width(None)
                .label("Search commands")
                .placeholder("Search commands…")
                .on_edit(|s: &mut AppState| &mut s.command_palette_edit)
                .on_change(|_s: &mut AppState, _| {
                    PALETTE_ACTIVE.with(|active| *active.borrow_mut() = None)
                })
                .on_key(|s: &mut AppState, event, _| match event.key {
                    Key::Down => {
                        move_palette_active(s, 1);
                        true
                    }
                    Key::Up => {
                        move_palette_active(s, -1);
                        true
                    }
                    _ => false,
                })
                .on_submit(|s: &mut AppState, _| execute_active_palette_command(s))
                .build(kit)
                .key("command-palette-search")
                .autofocus(),
        )
        .child(list);
    dialog_frame("command-palette", "Commands", 540.0, theme, kit, body)
}
fn snooze_presets(now_ms: i64) -> [(&'static str, i64); 3] {
    [
        ("In one hour", now_ms + 60 * 60 * 1_000),
        ("Tomorrow morning", next_day_at(now_ms, 1, 9)),
        ("In one week", now_ms + 7 * 24 * 60 * 60 * 1_000),
    ]
}

fn next_day_at(now_ms: i64, days: i64, hour: u32) -> i64 {
    let now = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Local::now);
    let date = now.date_naive() + Duration::days(days);
    date.and_hms_opt(hour, 0, 0)
        .and_then(|time| Local.from_local_datetime(&time).single())
        .map(|time| time.timestamp_millis())
        .unwrap_or(now_ms + days * 24 * 60 * 60 * 1_000)
}

fn parse_local_datetime_input(value: &str) -> Option<i64> {
    let naive = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M").ok()?;
    Local
        .from_local_datetime(&naive)
        .single()
        .map(|time| time.timestamp_millis())
}

fn format_local_datetime_input(timestamp_ms: i64) -> String {
    Local
        .timestamp_millis_opt(timestamp_ms)
        .single()
        .map(|time| time.format("%Y-%m-%dT%H:%M").to_string())
        .unwrap_or_default()
}

fn apply_snooze_time(s: &mut AppState, mail_id: &str, until_ms: i64) {
    s.snooze_mail(mail_id, until_ms);
    close_dialog(s);
}

fn step_datetime_edit(edit: &mut rune::TextEdit, now_ms: i64, delta: i32) -> bool {
    let caret = edit.focus;
    let min = format_local_datetime_input(now_ms);
    let Some(next) = emc2_core::step_datetime_input_value(&edit.text, caret, delta, &min) else {
        return false;
    };
    edit.replace_text(next);
    edit.set_caret(caret.min(edit.text.len()));
    true
}

fn step_snooze_datetime(s: &mut AppState, delta: i32) -> bool {
    let now = s.now_ms();
    step_datetime_edit(&mut s.command_palette_edit, now, delta)
}

fn step_bulk_snooze_datetime(s: &mut AppState, delta: i32) -> bool {
    let now = s.now_ms();
    step_datetime_edit(&mut s.bulk_snooze_edit, now, delta)
}

fn move_datetime_segment(edit: &mut rune::TextEdit, direction: i32) -> bool {
    let caret = edit.focus;
    let starts = [0usize, 5, 8, 11, 14];
    let current = starts
        .iter()
        .rposition(|start| *start <= caret)
        .unwrap_or(0);
    let next = if direction > 0 {
        starts.get(current + 1).copied().unwrap_or(edit.text.len())
    } else {
        starts[current.saturating_sub(1)]
    };
    edit.set_caret(next);
    true
}

fn move_snooze_datetime_segment(s: &mut AppState, direction: i32) -> bool {
    move_datetime_segment(&mut s.command_palette_edit, direction)
}

fn move_bulk_snooze_datetime_segment(s: &mut AppState, direction: i32) -> bool {
    move_datetime_segment(&mut s.bulk_snooze_edit, direction)
}

fn snooze_datetime_key(s: &mut AppState, event: &rune::KeyEvent) -> bool {
    if event.mods.shift || event.mods.cmd || event.mods.alt || event.mods.ctrl || event.mods.logo {
        return false;
    }
    match event.key {
        Key::Up => step_snooze_datetime(s, 1),
        Key::Down => step_snooze_datetime(s, -1),
        Key::Left => move_snooze_datetime_segment(s, -1),
        Key::Right => move_snooze_datetime_segment(s, 1),
        _ => false,
    }
}

fn bulk_snooze_datetime_key(s: &mut AppState, event: &rune::KeyEvent) -> bool {
    if event.mods.shift || event.mods.cmd || event.mods.alt || event.mods.ctrl || event.mods.logo {
        return false;
    }
    match event.key {
        Key::Up => step_bulk_snooze_datetime(s, 1),
        Key::Down => step_bulk_snooze_datetime(s, -1),
        Key::Left => move_bulk_snooze_datetime_segment(s, -1),
        Key::Right => move_bulk_snooze_datetime_segment(s, 1),
        _ => false,
    }
}

fn save_custom_snooze(s: &mut AppState, mail_id: &str) {
    let value = s.command_palette_edit.text.trim().to_string();
    let now = s.now_ms();
    match parse_local_datetime_input(&value) {
        Some(timestamp) if timestamp > now => apply_snooze_time(s, mail_id, timestamp),
        Some(_) => {
            SNOOZE_UI.with(|ui| ui.borrow_mut().error = Some("Choose a time in the future.".into()))
        }
        None => {
            SNOOZE_UI.with(|ui| ui.borrow_mut().error = Some("Choose a time in the future.".into()))
        }
    }
}

fn snooze_time_hint(timestamp_ms: i64) -> String {
    Local
        .timestamp_millis_opt(timestamp_ms)
        .single()
        .map(|time| time.format("%b %-d, %Y, %-I:%M %p").to_string())
        .unwrap_or_default()
}

fn snooze_dialog(
    mail_id: &str,
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    viewport_size: (f32, f32),
) -> El {
    let now = state.now_ms();
    let mail = state.messages.iter().find(|mail| mail.id == mail_id);
    let busy = mail.is_some_and(|mail| state.mail_mutation_busy(&mail.id));
    let has_snooze = mail.is_some_and(|mail| mail.snoozed_until.is_some());
    let is_snoozed = mail.is_some_and(|mail| mail.snoozed_until.is_some_and(|until| until > now));
    if is_snoozed {
        SNOOZE_UI.with(|ui| {
            let mut ui = ui.borrow_mut();
            if ui.initialized_for.as_deref() != Some(mail_id) {
                ui.custom_open = true;
                ui.initialized_for = Some(mail_id.to_string());
                ui.error = None;
            }
        });
    }
    let (custom_open, error) = SNOOZE_UI.with(|ui| {
        let ui = ui.borrow();
        (ui.custom_open, ui.error.clone())
    });
    let disabled_reason = busy.then(|| "An action is pending for this email".to_string());
    let mut item_keys = Vec::new();
    let mut body = col().key("snooze-body").w_full();
    for (label, timestamp) in snooze_presets(now) {
        let id = mail_id.to_string();
        let key = format!("snooze-preset-{}", label.replace(' ', "-"));
        if !busy {
            item_keys.push(key.clone());
        }
        body = body.child(menu_action(
            label.into(),
            key,
            Some(snooze_time_hint(timestamp)),
            disabled_reason.clone(),
            state,
            (theme, kit),
            move |s: &mut AppState| {
                if !busy {
                    apply_snooze_time(s, &id, timestamp);
                }
            },
        ));
    }
    if has_snooze {
        let id = mail_id.to_string();
        let key = "snooze-return-inbox".to_string();
        if !busy {
            item_keys.push(key.clone());
        }
        body = body.child(menu_action(
            "Return to inbox now".into(),
            key,
            None,
            disabled_reason.clone(),
            state,
            (theme, kit),
            move |s: &mut AppState| {
                if !busy {
                    s.unsnooze_mail(&id);
                    close_dialog(s);
                }
            },
        ));
    }
    let custom_key = "snooze-custom-toggle".to_string();
    if !busy {
        item_keys.push(custom_key.clone());
    }
    let custom_id = mail_id.to_string();
    body = body.child(menu_action(
        "Pick date and time…".into(),
        custom_key,
        None,
        disabled_reason,
        state,
        (theme, kit),
        move |s: &mut AppState| {
            let now = s.now_ms();
            let initial = s
                .messages
                .iter()
                .find(|mail| mail.id == custom_id)
                .and_then(|mail| mail.snoozed_until)
                .filter(|until| *until > now)
                .unwrap_or_else(|| next_day_at(now, 1, 9));
            s.command_palette_edit
                .replace_text(format_local_datetime_input(initial));
            s.command_palette_edit.focused = true;
            SNOOZE_UI.with(|ui| {
                let mut ui = ui.borrow_mut();
                ui.custom_open = true;
                ui.initialized_for = Some(custom_id.clone());
                ui.error = None;
            });
        },
    ));
    if custom_open {
        let mut form = col()
            .key("snooze-custom-form")
            .w_full()
            .mt(5.0)
            .gap(8.0)
            .padding(10.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], theme.line)
            .child(
                row()
                    .key("snooze-custom-input-row")
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        TextInput::new(&state.command_palette_edit)
                            .width(None)
                            .height(32.0)
                            .label("Snooze until")
                            .placeholder("2026-10-26T08:00")
                            .on_edit(|s: &mut AppState| &mut s.command_palette_edit)
                            .on_key(|s: &mut AppState, event, _| snooze_datetime_key(s, event))
                            .trailing(crate::datetime_picker::button(
                                crate::state::DateTimePickerTarget::SnoozeUntil,
                                "snooze-custom-input",
                                kit,
                            ))
                            .on_submit({
                                let id = mail_id.to_string();
                                move |s: &mut AppState, _| save_custom_snooze(s, &id)
                            })
                            .build(kit)
                            .key("snooze-custom-input")
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(text_button(
                        "Snooze",
                        "snooze-custom-save",
                        kit,
                        ButtonVariant::Submit,
                        {
                            let id = mail_id.to_string();
                            move |s: &mut AppState| save_custom_snooze(s, &id)
                        },
                    )),
            );
        if let Some(error) = error {
            form = form.child(
                text(error)
                    .key("snooze-custom-error")
                    .font(kit.ty.text_xsmall)
                    .color(theme.danger),
            );
        }
        body = body.child(form);
    }
    let estimated_height =
        ((item_keys.len() as f32 * 36.0) + 10.0 + if custom_open { 100.0 } else { 0.0 })
            .min(viewport_size.1 - 16.0)
            .max(46.0);
    context_menu_frame(
        "snooze-dialog",
        "Snooze email",
        theme,
        state,
        body,
        item_keys,
        (
            (
                (viewport_size.0 - 16.0).clamp(200.0, 280.0),
                estimated_height,
            ),
            viewport_size,
        ),
    )
}
fn submit_bulk_snooze(state: &mut AppState, keys: &[String]) {
    let now = state.now_ms();
    let until = parse_local_datetime_input(state.bulk_snooze_edit.text.trim());
    if let Some(until) = until
        && until > now
        && until <= now + 366 * 86_400_000
    {
        state.bulk_snooze_keys(keys, until);
        close_dialog(state);
    } else {
        state.bulk_snooze_error = Some("Choose a future time within the next year.".into());
    }
}

fn bulk_snooze_dialog(keys: &[String], state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let count = keys.len();
    let submit_keys = keys.to_vec();
    let mut body = col()
        .key("bulk-snooze-body")
        .w_full()
        .gap(12.0)
        .child(
            TextInput::new(&state.bulk_snooze_edit)
                .height(40.0)
                .width(None)
                .label("Snooze until")
                .placeholder("2026-10-26T08:00")
                .on_edit(|state: &mut AppState| &mut state.bulk_snooze_edit)
                .on_key(|state: &mut AppState, event, _| bulk_snooze_datetime_key(state, event))
                .trailing(crate::datetime_picker::button(
                    crate::state::DateTimePickerTarget::BulkSnoozeUntil,
                    "bulk-snooze-until",
                    kit,
                ))
                .on_submit(move |state: &mut AppState, _| submit_bulk_snooze(state, &submit_keys))
                .build(kit)
                .key("bulk-snooze-until")
                .w_full(),
        )
        .child(
            text("Choose a future time within the next year.")
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.text_muted),
        );
    if let Some(error) = &state.bulk_snooze_error {
        body = body.child(
            text(error.clone())
                .key("bulk-snooze-error")
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.danger),
        );
    }
    let submit_keys = keys.to_vec();
    body = body.child(
        row().w_full().justify_end().child(
            Button::new(format!("Snooze {count} messages"))
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Regular)
                .disabled(state.syncing)
                .on_press(move |state: &mut AppState| submit_bulk_snooze(state, &submit_keys))
                .build(kit)
                .key("bulk-snooze-submit"),
        ),
    );
    if state.syncing {
        body = body.child(
            text("Waiting for sync…")
                .role("status")
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.text_muted),
        );
    }
    dialog_frame(
        "bulk-snooze-dialog",
        "Snooze selected messages",
        420.0,
        theme,
        kit,
        body,
    )
}

fn bulk_trash_dialog(keys: &[String], state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let count = keys.len();
    let confirm_keys = keys.to_vec();
    let mut body = col()
        .key("bulk-trash-body")
        .w_full()
        .gap(16.0)
        .child(
            text(format!(
                "Move exactly {count} messages to Trash? Recovery depends on your provider."
            ))
            .font(TextStyle::new(13.0, 400.0).lh(19.0))
            .color(theme.text_body)
            .wrap(),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .center_y()
                .gap(10.0)
                .child(
                    Button::new("Cancel")
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Regular)
                        .on_press(close_dialog)
                        .build(kit)
                        .key("bulk-trash-cancel"),
                )
                .child(
                    Button::new(format!("Move {count} messages to Trash"))
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Regular)
                        .disabled(state.syncing)
                        .on_press(move |state: &mut AppState| {
                            state.bulk_trash_keys(&confirm_keys);
                            close_dialog(state);
                        })
                        .build(kit)
                        .key("bulk-trash-confirm"),
                ),
        );
    if state.syncing {
        body = body.child(
            text("Waiting for sync…")
                .role("status")
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.text_muted),
        );
    }
    dialog_frame(
        "bulk-trash-dialog",
        "Move messages to Trash",
        460.0,
        theme,
        kit,
        body,
    )
}

fn teach_condition(
    choice: TeachConditionChoice,
    literal: &str,
) -> Result<Option<RuleCondition>, String> {
    let contains = literal.trim().to_string();
    match choice {
        TeachConditionChoice::Sender => Ok(None),
        TeachConditionChoice::HasAttachment => Ok(Some(RuleCondition::Flag {
            field: RuleConditionFlagField::HasAttachment,
        })),
        TeachConditionChoice::DirectQuestion => Ok(Some(RuleCondition::Flag {
            field: RuleConditionFlagField::DirectQuestion,
        })),
        TeachConditionChoice::Subject
        | TeachConditionChoice::Body
        | TeachConditionChoice::Recipient
            if contains.is_empty() =>
        {
            Err("Enter literal text for this condition.".into())
        }
        TeachConditionChoice::Subject => Ok(Some(RuleCondition::Contains {
            field: RuleConditionTextField::Subject,
            contains,
        })),
        TeachConditionChoice::Body => Ok(Some(RuleCondition::Contains {
            field: RuleConditionTextField::Body,
            contains,
        })),
        TeachConditionChoice::Recipient => Ok(Some(RuleCondition::Contains {
            field: RuleConditionTextField::Recipient,
            contains,
        })),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TeachRuleInput {
    account_id: String,
    sender: String,
    instruction: String,
    category: Category,
    relevance: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    condition: Option<RuleCondition>,
}

fn teach_rule_input(state: &AppState) -> Result<TeachRuleInput, String> {
    let Some(form) = state.teach_form.as_ref() else {
        return Err("Teach is not open.".into());
    };
    let choice = TEACH_UI.with(|ui| ui.borrow().condition);
    let condition = teach_condition(choice, &state.command_palette_edit.text)?;
    let source = state
        .messages
        .iter()
        .find(|mail| mail.id == form.mail_id)
        .ok_or_else(|| "The source message is no longer cached.".to_string())?;
    Ok(TeachRuleInput {
        account_id: source.account_id.clone(),
        sender: form.sender.clone(),
        instruction: if form.instruction.text.trim().is_empty() {
            "Manually confirmed sender rule.".to_string()
        } else {
            form.instruction.text.trim().to_string()
        },
        category: form.category,
        relevance: form.relevance,
        condition,
    })
}

fn teach_candidate_rule(state: &AppState) -> Result<Rule, String> {
    let input = teach_rule_input(state)?;
    let mut rule = Rule::user(
        "preview-rule",
        input.sender,
        input.instruction,
        input.category,
        input.relevance,
    );
    rule.condition = input.condition;
    rule.account_id = Some(input.account_id);
    Ok(rule)
}

type TeachPreviewData = (String, usize, Vec<(String, String)>);

fn teach_preview_data(state: &AppState) -> Result<TeachPreviewData, String> {
    let mut candidate = teach_candidate_rule(state)?;
    candidate.id = "preview".into();
    candidate.created_at = Some(
        state
            .rules
            .iter()
            .map(|rule| rule.created_at.unwrap_or(0) + 1)
            .max()
            .unwrap_or_else(|| state.now_ms())
            .max(state.now_ms()),
    );
    let mut competing = state
        .rules
        .iter()
        .filter(|rule| {
            !(rule.account_id == candidate.account_id
                && rule.sender.eq_ignore_ascii_case(&candidate.sender)
                && rule.condition == candidate.condition)
        })
        .cloned()
        .collect::<Vec<_>>();
    competing.push(candidate.clone());
    let matches = state
        .messages
        .iter()
        .filter(|mail| matching_rule(*mail, &competing).is_some_and(|rule| rule.id == candidate.id))
        .cloned()
        .collect::<Vec<_>>();
    let input = teach_rule_input(state)?;
    let digest = rule_preview_digest(&input, &state.rules, &matches);
    let condition_reason = match candidate.condition.as_ref() {
        Some(RuleCondition::Flag {
            field: RuleConditionFlagField::DirectQuestion,
        }) => "Contains a question mark (deterministic heuristic).".to_string(),
        Some(RuleCondition::Flag { .. }) => "Matches sender and hasAttachment.".to_string(),
        Some(RuleCondition::Contains { field, .. }) => format!(
            "Matches sender and {}.",
            match field {
                RuleConditionTextField::Subject => "subject",
                RuleConditionTextField::Body => "body",
                RuleConditionTextField::Recipient => "recipient",
            }
        ),
        None => "Matches sender.".to_string(),
    };
    let examples = matches
        .iter()
        .take(10)
        .map(|mail| {
            (
                state.display_text(&mail.subject, Some(mail)),
                condition_reason.clone(),
            )
        })
        .collect();
    Ok((digest, matches.len(), examples))
}

fn generate_teach_preview(s: &mut AppState) {
    match teach_preview_data(s) {
        Ok((digest, _, _)) => TEACH_UI.with(|ui| {
            let mut ui = ui.borrow_mut();
            ui.preview_digest = Some(digest);
            ui.error = None;
        }),
        Err(error) => TEACH_UI.with(|ui| {
            let mut ui = ui.borrow_mut();
            ui.preview_digest = None;
            ui.error = Some(error);
        }),
    }
}

fn commit_reviewed_teach_rule(s: &mut AppState) {
    match teach_preview_data(s) {
        Ok((digest, _, _)) => {
            let reviewed = TEACH_UI.with(|ui| ui.borrow().preview_digest.clone());
            if reviewed.as_deref() == Some(digest.as_str()) {
                let condition = teach_candidate_rule(s).ok().and_then(|rule| rule.condition);
                s.commit_teach_rule_with_condition(condition);
                TEACH_UI.with(|ui| *ui.borrow_mut() = TeachUiState::default());
            } else {
                TEACH_UI.with(|ui| {
                    ui.borrow_mut().error = Some(
                        "Generate a fresh preview after the last edit before applying this rule."
                            .into(),
                    )
                });
            }
        }
        Err(error) => TEACH_UI.with(|ui| ui.borrow_mut().error = Some(error)),
    }
}

#[derive(Clone, Copy)]
enum TeachSelectControl {
    Send,
    Relevance,
    Condition,
}

fn invalidate_teach_preview() {
    TEACH_UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        ui.preview_digest = None;
        ui.error = None;
    });
}

fn teach_close_selects() {
    TEACH_UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        ui.send_select_open = false;
        ui.relevance_select_open = false;
        ui.condition_select_open = false;
    });
}

fn teach_toggle_select(control: TeachSelectControl) {
    TEACH_UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        let send = ui.send_select_open;
        let relevance = ui.relevance_select_open;
        let condition = ui.condition_select_open;
        ui.send_select_open = false;
        ui.relevance_select_open = false;
        ui.condition_select_open = false;
        match control {
            TeachSelectControl::Send => ui.send_select_open = !send,
            TeachSelectControl::Relevance => ui.relevance_select_open = !relevance,
            TeachSelectControl::Condition => ui.condition_select_open = !condition,
        }
    });
}

fn teach_select_open(ui: &TeachUiState, control: TeachSelectControl) -> bool {
    match control {
        TeachSelectControl::Send => ui.send_select_open,
        TeachSelectControl::Relevance => ui.relevance_select_open,
        TeachSelectControl::Condition => ui.condition_select_open,
    }
}

struct TeachSelectSpec<'a> {
    key: &'static str,
    label: &'static str,
    options: &'a [String],
    current: &'a str,
    open: bool,
    control: TeachSelectControl,
}

fn teach_select_field(
    spec: TeachSelectSpec<'_>,
    theme: &Emc2Theme,
    kit: &Kit,
    layer: &mut Vec<El>,
    on_choose: impl Fn(&mut AppState, &str) + Clone + 'static,
) -> El {
    let control = spec.control;
    let select = Select::new(spec.key, spec.options)
        .appearance(SelectAppearance::Field)
        .fill()
        .label(spec.label)
        .current(Some(spec.current))
        .open(spec.open)
        .step_closed(true)
        .on_toggle(move |_s: &mut AppState| teach_toggle_select(control))
        .on_close(|_s: &mut AppState| teach_close_selects())
        .on_choose(move |s: &mut AppState, value: &str, _| on_choose(s, value))
        .build(kit, layer)
        .h(40.0);
    col()
        .key(format!("{}-field", spec.key))
        .w_full()
        .gap(6.0)
        .child(
            text(spec.label)
                .font(TextStyle::new(theme.scaled(12.0), 400.0))
                .color(theme.text_muted),
        )
        .child(select)
}

struct TeachTextSpec<'a> {
    edit: &'a rune::TextEdit,
    label: &'static str,
    placeholder: &'static str,
    key: &'static str,
    privacy_mode: bool,
    max_chars: usize,
}

fn truncate_edit_chars(edit: &mut rune::TextEdit, max_chars: usize) {
    if edit.text.chars().count() <= max_chars {
        return;
    }
    let cut = edit
        .text
        .char_indices()
        .nth(max_chars)
        .map(|(index, _)| index)
        .unwrap_or(edit.text.len());
    edit.text.truncate(cut);
    edit.anchor = edit.anchor.min(cut);
    edit.focus = edit.focus.min(cut);
}

fn teach_text_field(
    spec: TeachTextSpec<'_>,
    theme: &Emc2Theme,
    kit: &Kit,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    debug_assert!(spec.edit.text.chars().count() <= spec.max_chars);
    let mut input = TextInput::new(spec.edit)
        .height(40.0)
        .width(None)
        .label(spec.label)
        .placeholder(spec.placeholder)
        .on_edit(select);
    if spec.privacy_mode {
        input = input.secure().revealed(false);
    }
    col()
        .key(format!("{}-field", spec.key))
        .w_full()
        .gap(6.0)
        .child(
            text(spec.label)
                .font(TextStyle::new(theme.scaled(12.0), 400.0))
                .color(theme.text_muted),
        )
        .child(input.build(kit).key(spec.key))
}

fn teach_review_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let teach_busy = state
        .teach_form
        .as_ref()
        .is_some_and(|form| state.mail_mutation_busy(&form.mail_id));
    let ui_state = TEACH_UI.with(|ui| ui.borrow().clone());
    let needs_literal = matches!(
        ui_state.condition,
        TeachConditionChoice::Subject
            | TeachConditionChoice::Body
            | TeachConditionChoice::Recipient
    );
    let literal_missing = needs_literal && state.command_palette_edit.text.trim().is_empty();
    let fresh = teach_preview_data(state)
        .ok()
        .is_some_and(|(digest, _, _)| ui_state.preview_digest.as_deref() == Some(digest.as_str()));
    let mut section =
        col()
            .key("teach-review")
            .w_full()
            .gap(16.0)
            .child(form_text_button_maybe_disabled(
                "Preview compiled rule",
                "teach-generate-preview",
                kit,
                ButtonVariant::Neutral,
                literal_missing || teach_busy,
                generate_teach_preview,
            ));
    if let Some(error) = ui_state.error {
        section = section.child(
            text(error)
                .key("teach-error")
                .font(TextStyle::new(theme.scaled(12.0), 500.0))
                .color(theme.danger)
                .wrap()
                .w_full(),
        );
    }
    if fresh
        && let Ok((digest, count, examples)) = teach_preview_data(state)
        && let Some(form) = state.teach_form.as_ref()
    {
        let condition_copy = match ui_state.condition {
            TeachConditionChoice::Sender => "no extra condition".to_string(),
            TeachConditionChoice::HasAttachment => "attachment metadata exists".to_string(),
            TeachConditionChoice::DirectQuestion => {
                "question mark in subject or cached body".to_string()
            }
            TeachConditionChoice::Subject => format!(
                "subject contains {}",
                state.display_text(state.command_palette_edit.text.trim(), None)
            ),
            TeachConditionChoice::Body => format!(
                "body contains {}",
                state.display_text(state.command_palette_edit.text.trim(), None)
            ),
            TeachConditionChoice::Recipient => format!(
                "recipient contains {}",
                state.display_text(state.command_palette_edit.text.trim(), None)
            ),
        };
        let category = match form.category {
            Category::Important => "important",
            Category::Other => "other",
        };
        let mut preview = col()
            .key("teach-preview-result")
            .w_full()
            .gap(8.0)
            .child(
                text("Compiled rule")
                    .font(TextStyle::new(theme.scaled(13.0), 600.0))
                    .color(theme.text),
            )
            .child(
                text(format!(
                    "Exact sender in this account; {condition_copy}. Category: {category}; relevance: {}.",
                    form.relevance
                ))
                .font(TextStyle::new(theme.scaled(12.0), 400.0).lh(theme.scaled(20.0)))
                .color(theme.text_secondary)
                .wrap()
                .w_full(),
            )
            .child(
                text(format!(
                    "{count} cached match(es). {}",
                    if form.apply_existing {
                        "These existing matches will be updated."
                    } else {
                        "Existing matches are excluded; future messages only."
                    }
                ))
                .key("teach-preview-count")
                .font(TextStyle::new(theme.scaled(12.0), 400.0))
                .color(theme.text_secondary)
                .wrap()
                .w_full(),
            );
        for (index, (subject, reason)) in examples.into_iter().enumerate() {
            let subject = if state.privacy_mode {
                format!("Example {}", index + 1)
            } else {
                subject
            };
            preview = preview.child(
                text(format!("{subject} · {reason}"))
                    .key(format!("teach-preview-example-{index}"))
                    .font(TextStyle::new(theme.scaled(12.0), 400.0))
                    .color(theme.text_muted)
                    .truncate(),
            );
        }
        preview = preview.child(
            text(format!("Preview digest: {digest}"))
                .key("teach-preview-digest")
                .font(kit.ty.mono)
                .color(theme.text_faint)
                .truncate(),
        );
        section = section.child(preview);
    }
    section
}

fn teach_dialog(state: &AppState, theme: &Emc2Theme, kit: &Kit, layer: &mut Vec<El>) -> El {
    let Some(form) = state.teach_form.as_ref() else {
        return el().key("teach-dialog-empty");
    };
    let ui_state = TEACH_UI.with(|ui| ui.borrow().clone());
    let sender = state.display_text(&form.sender, None);
    let send_options = vec!["Primary".to_string(), "Sort by type".to_string()];
    let send_current = match form.category {
        Category::Important => "Primary",
        Category::Other => "Sort by type",
    };
    let relevance_options = vec![
        "High · two-line row".to_string(),
        "Medium · standard row".to_string(),
        "Low · compact row".to_string(),
    ];
    let relevance_current = match form.relevance {
        3 => "High · two-line row",
        1 => "Low · compact row",
        _ => "Medium · standard row",
    };
    let condition_options = vec![
        "Every message from this sender".to_string(),
        "Subject contains literal text".to_string(),
        "Body contains literal text".to_string(),
        "Recipient contains literal text".to_string(),
        "Has attachment metadata".to_string(),
        "Contains a question mark".to_string(),
    ];
    let condition_current = match ui_state.condition {
        TeachConditionChoice::Sender => "Every message from this sender",
        TeachConditionChoice::Subject => "Subject contains literal text",
        TeachConditionChoice::Body => "Body contains literal text",
        TeachConditionChoice::Recipient => "Recipient contains literal text",
        TeachConditionChoice::HasAttachment => "Has attachment metadata",
        TeachConditionChoice::DirectQuestion => "Contains a question mark",
    };
    let send_select = teach_select_field(
        TeachSelectSpec {
            key: "teach-send-select",
            label: "Send to",
            options: &send_options,
            current: send_current,
            open: teach_select_open(&ui_state, TeachSelectControl::Send),
            control: TeachSelectControl::Send,
        },
        theme,
        kit,
        layer,
        |s: &mut AppState, value: &str| {
            if let Some(form) = s.teach_form.as_mut() {
                form.category = if value == "Primary" {
                    Category::Important
                } else {
                    Category::Other
                };
            }
            invalidate_teach_preview();
            teach_close_selects();
        },
    );
    let relevance_select = teach_select_field(
        TeachSelectSpec {
            key: "teach-relevance-select",
            label: "Relevance",
            options: &relevance_options,
            current: relevance_current,
            open: teach_select_open(&ui_state, TeachSelectControl::Relevance),
            control: TeachSelectControl::Relevance,
        },
        theme,
        kit,
        layer,
        |s: &mut AppState, value: &str| {
            if let Some(form) = s.teach_form.as_mut() {
                form.relevance = if value.starts_with("High") {
                    3
                } else if value.starts_with("Low") {
                    1
                } else {
                    2
                };
            }
            invalidate_teach_preview();
            teach_close_selects();
        },
    );
    let condition_select = teach_select_field(
        TeachSelectSpec {
            key: "teach-condition-select",
            label: "Condition",
            options: &condition_options,
            current: condition_current,
            open: teach_select_open(&ui_state, TeachSelectControl::Condition),
            control: TeachSelectControl::Condition,
        },
        theme,
        kit,
        layer,
        |s: &mut AppState, value: &str| {
            let choice = match value {
                "Subject contains literal text" => TeachConditionChoice::Subject,
                "Body contains literal text" => TeachConditionChoice::Body,
                "Recipient contains literal text" => TeachConditionChoice::Recipient,
                "Has attachment metadata" => TeachConditionChoice::HasAttachment,
                "Contains a question mark" => TeachConditionChoice::DirectQuestion,
                _ => TeachConditionChoice::Sender,
            };
            let _ = s;
            TEACH_UI.with(|ui| ui.borrow_mut().condition = choice);
            invalidate_teach_preview();
            teach_close_selects();
        },
    );
    let preview_ready = teach_preview_data(state)
        .ok()
        .is_some_and(|(digest, _, _)| ui_state.preview_digest.as_deref() == Some(digest.as_str()));
    let teach_busy = state.mail_mutation_busy(&form.mail_id);
    let mut body = col()
        .key("teach-body")
        .w_full()
        .gap(16.0)
        .child(
            text(format!(
                "Applies only to this account and sender {sender}. Conditions use literal matching. Direct question means a question-mark heuristic; it does not infer intent."
            ))
            .key("teach-copy")
            .font(TextStyle::new(theme.scaled(12.0), 400.0).lh(theme.scaled(20.4)))
            .color(theme.text_secondary)
            .wrap()
            .w_full(),
        )
        .child(send_select)
        .child(relevance_select)
        .child(condition_select);
    if matches!(
        ui_state.condition,
        TeachConditionChoice::Subject
            | TeachConditionChoice::Body
            | TeachConditionChoice::Recipient
    ) {
        body = body.child(teach_text_field(
            TeachTextSpec {
                edit: &state.command_palette_edit,
                label: "Literal text",
                placeholder: "Literal text",
                key: "teach-condition-text",
                privacy_mode: state.privacy_mode,
                max_chars: 300,
            },
            theme,
            kit,
            |s: &mut AppState| {
                truncate_edit_chars(&mut s.command_palette_edit, 300);
                &mut s.command_palette_edit
            },
        ));
    }
    body = body
        .child(teach_text_field(
            TeachTextSpec {
                edit: &form.instruction,
                label: "Reason",
                placeholder: "Manually confirmed sender rule.",
                key: "teach-instruction",
                privacy_mode: state.privacy_mode,
                max_chars: 500,
            },
            theme,
            kit,
            |s: &mut AppState| {
                let edit = &mut s
                    .teach_form
                    .as_mut()
                    .expect("teach form is open")
                    .instruction;
                truncate_edit_chars(edit, 500);
                edit
            },
        ))
        .child(
            row()
                .key("teach-apply-existing-row")
                .center_y()
                .gap(8.0)
                .child(
                    Checkbox::new(form.apply_existing)
                        .label("Apply to matching existing cached messages too")
                        .on_toggle(|s: &mut AppState| {
                            if let Some(form) = s.teach_form.as_mut() {
                                form.apply_existing = !form.apply_existing;
                            }
                            invalidate_teach_preview();
                        })
                        .build(kit)
                        .key("teach-apply-existing"),
                ),
        )
        .child(
            text("Unchecked means future messages only. Existing mail stays excluded from this rule.")
                .key("teach-apply-existing-note")
                .font(TextStyle::new(theme.scaled(12.0), 400.0))
                .color(theme.text_muted)
                .wrap()
                .w_full(),
        )
        .child(teach_review_section(state, theme, kit))
        .child(
            form_actions_row("teach-actions", theme)
                .child(
                    text("Rules take priority over AI. Review the compiled preview before applying.")
                        .font(TextStyle::new(theme.scaled(12.0), 400.0))
                        .color(theme.text_muted)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(form_icon_button_maybe_disabled(
                    "Apply reviewed rule",
                    "teach-save-rule",
                    &icons::CHECK,
                    kit,
                    ButtonVariant::Neutral,
                    !preview_ready || teach_busy,
                    |s: &mut AppState| commit_reviewed_teach_rule(s),
                )),
        );
    dialog_frame("teach-dialog", "Teach", 540.0, theme, kit, body)
}

fn connect_provider_label(provider: Provider) -> &'static str {
    match provider {
        Provider::Gmail => "Gmail (OAuth)",
        Provider::GmailImap => "Gmail (app password)",
        Provider::Imap => "Custom IMAP",
        _ => provider_name(provider),
    }
}

fn event_input_field(
    edit: &rune::TextEdit,
    label: &'static str,
    placeholder: &'static str,
    key: &'static str,
    kit: &Kit,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    input_field(edit, label, placeholder, key, kit, select)
}

fn event_picker_target(target: CalendarEventStepTarget) -> crate::state::DateTimePickerTarget {
    match target {
        CalendarEventStepTarget::StartDate => crate::state::DateTimePickerTarget::EventStartDate,
        CalendarEventStepTarget::EndDate => crate::state::DateTimePickerTarget::EventEndDate,
        CalendarEventStepTarget::StartTime => crate::state::DateTimePickerTarget::EventStartTime,
        CalendarEventStepTarget::EndTime => crate::state::DateTimePickerTarget::EventEndTime,
    }
}

fn event_step_key(
    target: CalendarEventStepTarget,
) -> impl Fn(&mut AppState, &rune::KeyEvent, &mut rune::Tx) -> bool + 'static {
    move |s: &mut AppState, ev: &rune::KeyEvent, _| {
        if ev.mods.shift || ev.mods.cmd || ev.mods.alt || ev.mods.ctrl || ev.mods.logo {
            return false;
        }
        match ev.key {
            Key::Up => s.step_calendar_event_field(target, 1),
            Key::Down => s.step_calendar_event_field(target, -1),
            Key::Left => s.move_calendar_event_field_segment(target, -1),
            Key::Right => s.move_calendar_event_field_segment(target, 1),
            _ => false,
        }
    }
}

fn event_start_input_field(
    edit: &rune::TextEdit,
    label: &'static str,
    placeholder: &'static str,
    key: &'static str,
    kit: &Kit,
    target: CalendarEventStepTarget,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    TextInput::new(edit)
        .width(None)
        .label(label)
        .placeholder(placeholder)
        .on_edit(select)
        .on_change(|s: &mut AppState, _| s.move_calendar_event_start())
        .on_key(event_step_key(target))
        .trailing(crate::datetime_picker::button(
            event_picker_target(target),
            key,
            kit,
        ))
        .build(kit)
        .key(key)
}

fn event_end_input_field(
    edit: &rune::TextEdit,
    label: &'static str,
    placeholder: &'static str,
    key: &'static str,
    kit: &Kit,
    target: CalendarEventStepTarget,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    TextInput::new(edit)
        .width(None)
        .label(label)
        .placeholder(placeholder)
        .on_edit(select)
        .on_key(event_step_key(target))
        .trailing(crate::datetime_picker::button(
            event_picker_target(target),
            key,
            kit,
        ))
        .build(kit)
        .key(key)
}

fn calendar_event_dialog(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    layer: &mut Vec<El>,
) -> El {
    let Some(form) = &state.calendar_event_form else {
        return el().key("event-editor-missing").h(0.0).a11y_hidden();
    };
    let editing = form.event_id.is_some();
    let title = if editing { "Edit event" } else { "New event" };
    let mut start_row = row()
        .key("event-start-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(event_start_input_field(
            &form.start_date,
            if form.all_day {
                "First day"
            } else {
                "Start date"
            },
            "YYYY-MM-DD",
            "event-start-date",
            kit,
            CalendarEventStepTarget::StartDate,
            |s: &mut AppState| {
                &mut s
                    .calendar_event_form
                    .as_mut()
                    .expect("event editor open")
                    .start_date
            },
        ));
    if !form.all_day {
        start_row = start_row.child(event_start_input_field(
            &form.start_time,
            "Start time",
            "HH:MM",
            "event-start-time",
            kit,
            CalendarEventStepTarget::StartTime,
            |s: &mut AppState| {
                &mut s
                    .calendar_event_form
                    .as_mut()
                    .expect("event editor open")
                    .start_time
            },
        ));
    }
    let mut end_row = row()
        .key("event-end-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(event_end_input_field(
            &form.end_date,
            if form.all_day { "Last day" } else { "End date" },
            "YYYY-MM-DD",
            "event-end-date",
            kit,
            CalendarEventStepTarget::EndDate,
            |s: &mut AppState| {
                &mut s
                    .calendar_event_form
                    .as_mut()
                    .expect("event editor open")
                    .end_date
            },
        ));
    if !form.all_day {
        end_row = end_row.child(event_end_input_field(
            &form.end_time,
            "End time",
            "HH:MM",
            "event-end-time",
            kit,
            CalendarEventStepTarget::EndTime,
            |s: &mut AppState| {
                &mut s
                    .calendar_event_form
                    .as_mut()
                    .expect("event editor open")
                    .end_time
            },
        ));
    }
    let mut body = col()
        .key("event-editor-body")
        .w_full()
        .gap(16.0)
        .child(event_input_field(
            &form.title,
            "Title",
            "Event title",
            "event-title-input",
            kit,
            |s: &mut AppState| {
                &mut s.calendar_event_form.as_mut().expect("event editor open").title
            },
        ))
        .child(
            row().key("event-all-day-row").center_y().gap(8.0).child(
                Checkbox::new(form.all_day)
                    .label("All day")
                    .on_toggle(|s: &mut AppState| {
                        if let Some(form) = s.calendar_event_form.as_mut() {
                            form.all_day = !form.all_day;
                        }
                    })
                    .build(kit)
                    .key("event-all-day"),
            ),
        )
        .child(start_row)
        .child(end_row)
        .child(
            text("Times use this device's time zone.")
                .key("event-timezone-note")
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint),
        )
        .child(event_input_field(
            &form.attendees,
            "Attendees",
            "one@example.com, two@example.com",
            "event-attendees-input",
            kit,
            |s: &mut AppState| {
                &mut s.calendar_event_form.as_mut().expect("event editor open").attendees
            },
        ))
        .child(
            text("Separate email addresses with commas. Saving records attendees in Emc² only; no invitation is sent.")
                .key("event-attendees-note")
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint)
                .wrap()
                .w_full(),
        )
        .child(event_input_field(
            &form.location,
            "Location",
            "Location",
            "event-location-input",
            kit,
            |s: &mut AppState| {
                &mut s.calendar_event_form.as_mut().expect("event editor open").location
            },
        ))
        .child(event_input_field(
            &form.meet_link,
            "Meet link",
            "https://…",
            "event-meet-link-input",
            kit,
            |s: &mut AppState| {
                &mut s.calendar_event_form.as_mut().expect("event editor open").meet_link
            },
        ))
        .child(
            TextArea::new(&form.notes)
                .width(None)
                .rows(4)
                .label("Notes")
                .placeholder("Notes")
                .on_edit(|s: &mut AppState| {
                    &mut s.calendar_event_form.as_mut().expect("event editor open").notes
                })
                .build(kit)
                .key("event-notes-input"),
        );

    if form.source_mail_id.is_some() {
        body = body.child(
            row()
                .key("event-source-row")
                .center_y()
                .gap(8.0)
                .child(
                    text("Linked to source email.")
                        .font(kit.ty.text_xsmall)
                        .color(theme.text_faint),
                )
                .child(text_button(
                    "Unlink source email",
                    "event-unlink-source",
                    kit,
                    ButtonVariant::GhostMuted,
                    |s: &mut AppState| {
                        if let Some(form) = s.calendar_event_form.as_mut() {
                            form.source_mail_id = None;
                        }
                    },
                )),
        );
    }

    let mut account_entries = vec![("No account".to_string(), None)];
    for (index, account) in state.accounts.iter().enumerate() {
        account_entries.push((
            crate::shell::account_label(state, index, account),
            Some(account.id.clone()),
        ));
    }
    let account_options = account_entries
        .iter()
        .map(|(label, _)| label.clone())
        .collect::<Vec<_>>();
    let current_account = form
        .account_id
        .as_deref()
        .and_then(|id| {
            account_entries
                .iter()
                .find(|(_, account_id)| account_id.as_deref() == Some(id))
        })
        .map(|(label, _)| label.clone())
        .unwrap_or_else(|| "No account".into());
    let account_select = Select::new("event-account-select", &account_options)
        .appearance(SelectAppearance::Field)
        .fill()
        .label("Account")
        .current(Some(&current_account))
        .open(form.account_select_open)
        .step_closed(true)
        .on_toggle(|s: &mut AppState| {
            if let Some(form) = s.calendar_event_form.as_mut() {
                form.account_select_open = !form.account_select_open;
            }
        })
        .on_close(|s: &mut AppState| {
            if let Some(form) = s.calendar_event_form.as_mut() {
                form.account_select_open = false;
            }
        })
        .on_choose(move |s: &mut AppState, value: &str, _| {
            if let Some(form) = s.calendar_event_form.as_mut() {
                form.account_id = account_entries
                    .iter()
                    .find(|(label, _)| label == value)
                    .and_then(|(_, account_id)| account_id.clone());
                form.account_select_open = false;
            }
        })
        .build(kit, layer);
    body = body.child(
        col()
            .key("event-account-field")
            .w_full()
            .gap(5.0)
            .child(
                text("Account")
                    .key("event-account-label")
                    .font(kit.ty.text_xsmall)
                    .color(theme.text_faint),
            )
            .child(account_select),
    );
    if form.lost_account {
        let copy = if form.source_mail_id.is_some() {
            "The original account is no longer connected. Unlink the source email, then choose another account or keep No account."
        } else {
            "The original account is no longer connected. Choose another account or keep No account."
        };
        body = body.child(
            text(copy)
                .key("event-lost-account-note")
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint)
                .wrap()
                .w_full(),
        );
    }

    if let Some(error) = &form.error {
        body = body.child(
            text(error.clone())
                .key("event-editor-error")
                .font(kit.ty.ui)
                .color(theme.danger)
                .wrap()
                .w_full(),
        );
    }
    let mut footer = col()
        .key("event-editor-footer")
        .w_full()
        .gap(8.0)
        .px(14.0)
        .pb(14.0);
    if editing {
        if form.confirm_delete {
            footer = footer
                .child(
                    text("Delete this event from your Emc² calendar? This cannot be undone. No cancellation is sent to attendees.")
                        .key("event-delete-copy")
                        .font(kit.ty.ui)
                        .color(theme.danger)
                        .wrap()
                        .w_full(),
                )
                .child(
                    row()
                        .key("event-delete-confirm")
                        .gap(8.0)
                        .center_y()
                        .child(text_button(
                            "Delete event",
                            "confirm-delete-event",
                            kit,
                            ButtonVariant::Danger,
                            |s: &mut AppState| s.delete_calendar_event_from_form(),
                        ))
                        .child(text_button(
                            "Keep event",
                            "cancel-delete-event",
                            kit,
                            ButtonVariant::Outline,
                            |s: &mut AppState| {
                                if let Some(form) = s.calendar_event_form.as_mut() {
                                    form.confirm_delete = false;
                                }
                            },
                        )),
                );
        } else {
            footer = footer.child(text_button(
                "Delete event",
                "delete-event",
                kit,
                ButtonVariant::Danger,
                |s: &mut AppState| {
                    if let Some(form) = s.calendar_event_form.as_mut() {
                        form.confirm_delete = true;
                    }
                },
            ));
        }
    }
    footer = footer.child(
        form_actions_row("event-editor-actions", theme)
            .child(form_text_button(
                "Cancel",
                "cancel-event-editor",
                kit,
                ButtonVariant::Neutral,
                close_dialog,
            ))
            .child(form_text_button(
                if editing {
                    "Save changes"
                } else {
                    "Save event"
                },
                "save-event-editor",
                kit,
                ButtonVariant::Neutral,
                |s: &mut AppState| s.save_calendar_event_form(),
            )),
    );
    let body = col()
        .key("event-editor-shell")
        .w_full()
        .child(body.max_h(400.0).scroll(ScrollSpec {
            stick_bottom: false,
        }))
        .child(footer);
    dialog_frame("event-dialog", title, 540.0, theme, kit, body)
}

fn connect_dialog(state: &AppState, theme: &Emc2Theme, kit: &Kit, layer: &mut Vec<El>) -> El {
    let form = &state.connect_form;
    let providers = [
        Provider::Gmail,
        Provider::GmailImap,
        Provider::Icloud,
        Provider::Fastmail,
        Provider::Yahoo,
        Provider::Imap,
    ];
    let form_visible = form.form_visible;
    if !form_visible {
        let mut chooser = col()
            .key("connect-provider-chooser")
            .w_full()
            .gap(9.0)
            .child(
                text("Choose the kind of account to connect.")
                    .key("connect-chooser-copy")
                    .font(kit.ty.ui)
                    .color(theme.text_secondary)
                    .wrap()
                    .w_full(),
            );
        for provider in providers {
            chooser = chooser.child(text_button(
                connect_provider_label(provider),
                format!(
                    "connect-choice-{}",
                    connect_provider_label(provider)
                        .replace(' ', "-")
                        .replace(['(', ')'], "")
                        .to_lowercase()
                ),
                kit,
                ButtonVariant::Outline,
                move |s: &mut AppState| {
                    s.connect_form.provider = provider;
                    s.connect_form.error = None;
                    if provider == Provider::Imap {
                        if s.connect_form.imap_port.text.trim().is_empty() {
                            s.connect_form.imap_port.replace_text("993");
                        }
                        if s.connect_form.smtp_port.text.trim().is_empty() {
                            s.connect_form.smtp_port.replace_text("465");
                        }
                    }
                    s.connect_form.form_visible = true;
                },
            ));
        }
        chooser = chooser.child(
            row()
                .key("connect-chooser-actions")
                .w_full()
                .justify_end()
                .child(text_button(
                    "Cancel",
                    "connect-chooser-cancel",
                    kit,
                    ButtonVariant::GhostMuted,
                    close_dialog,
                )),
        );
        return dialog_frame(
            "connect-dialog",
            "Connect account",
            540.0,
            theme,
            kit,
            chooser,
        );
    }
    let note = if form.provider == Provider::Gmail {
        "Google sign-in opens in the system browser and returns only to a loopback listener on this computer. Enter a Desktop app OAuth client ID and secret, or leave them blank to use values already saved in encrypted connection settings. These are Google Cloud app credentials, not your Gmail password.".to_string()
    } else if form.provider == Provider::Imap {
        "Connect using TLS IMAP and SMTP. Server settings come from your email provider."
            .to_string()
    } else if form.provider == Provider::GmailImap {
        "For Gmail and Google Workspace, use a 16-letter Google app password, not your regular password. App passwords require 2-Step Verification and depend on account and admin policy. If unavailable, use configured Google sign-in or contact your administrator.".to_string()
    } else {
        "Generate an app password in your provider account settings. Do not use your regular password.".to_string()
    };
    let mut body = col()
        .key("connect-body")
        .w_full()
        .gap(16.0)
        .child(input_field(
            &form.email,
            if form.provider == Provider::Gmail {
                "Email hint (optional)"
            } else {
                "Email"
            },
            "name@example.com",
            "connect-email",
            kit,
            |s: &mut AppState| &mut s.connect_form.email,
        ))
        .child(input_field(
            &form.name,
            "Display name",
            "Display name (optional)",
            "connect-name",
            kit,
            |s: &mut AppState| &mut s.connect_form.name,
        ));

    if form.provider == Provider::Gmail {
        body = body
            .child(input_field(
                &form.oauth_client_id,
                "Google OAuth client ID",
                "Client ID, or blank for saved",
                "connect-oauth-client-id",
                kit,
                |s: &mut AppState| &mut s.connect_form.oauth_client_id,
            ))
            .child(secure_input_field(
                &form.oauth_client_secret,
                "Google OAuth client secret",
                "Client secret, or blank for saved",
                "connect-oauth-client-secret",
                kit,
                |s: &mut AppState| &mut s.connect_form.oauth_client_secret,
            ));
    } else {
        body = body.child(secure_input_field(
            &form.password,
            if form.provider == Provider::Imap {
                "Password"
            } else {
                "App password"
            },
            "Provider app password",
            "connect-password",
            kit,
            |s: &mut AppState| &mut s.connect_form.password,
        ));
        if form.provider == Provider::Imap {
            body = body.child(input_field(
                &form.username,
                "IMAP username (if different)",
                "Username",
                "connect-username",
                kit,
                |s: &mut AppState| &mut s.connect_form.username,
            ));
        }
    }
    body = body.child(
        text(note)
            .key("connect-auth-note")
            .font(kit.ty.text_xsmall)
            .color(theme.text_muted)
            .wrap()
            .w_full(),
    );
    if let Some(help) = app_password_help(form.provider) {
        let label = "How to create an app password";
        let end = label.len();
        body = body.child(
            rich(
                label,
                vec![Span::new(0, end).color(theme.link).underline(theme.link)],
            )
            .key("connect-app-password-help")
            .font(kit.ty.text_xsmall)
            .link(Link::new(0..end, help).href(help))
            .on_link(|_: &mut AppState, url: &str, tx: &mut rune::Tx| {
                let _ = tx.open_url(url);
            })
            .w_full(),
        );
    }

    if form.provider == Provider::Imap {
        body = body
            .child(
                row()
                    .key("connect-imap-row")
                    .w_full()
                    .gap(8.0)
                    .child(
                        input_field(
                            &form.imap_host,
                            "IMAP host",
                            "imap.example.com",
                            "connect-imap-host",
                            kit,
                            |s: &mut AppState| &mut s.connect_form.imap_host,
                        )
                        .grow(1.0),
                    )
                    .child(
                        input_field(
                            &form.imap_port,
                            "IMAP port",
                            "993",
                            "connect-imap-port",
                            kit,
                            |s: &mut AppState| &mut s.connect_form.imap_port,
                        )
                        .w(92.0),
                    ),
            )
            .child(
                row()
                    .key("connect-smtp-row")
                    .w_full()
                    .gap(8.0)
                    .child(
                        input_field(
                            &form.smtp_host,
                            "SMTP host",
                            "smtp.example.com",
                            "connect-smtp-host",
                            kit,
                            |s: &mut AppState| &mut s.connect_form.smtp_host,
                        )
                        .grow(1.0),
                    )
                    .child(
                        col()
                            .key("connect-smtp-port-field")
                            .w(150.0)
                            .gap(5.0)
                            .child(
                                text("Port")
                                    .key("connect-smtp-port-label")
                                    .font(kit.ty.text_xsmall_medium)
                                    .color(theme.text_secondary),
                            )
                            .child(
                                Select::new(
                                    "connect-smtp-port",
                                    &["465 · TLS".to_string(), "587 · STARTTLS".to_string()],
                                )
                                .appearance(SelectAppearance::Field)
                                .fill()
                                .current(Some(match form.smtp_port.text.trim() {
                                    "587" => "587 · STARTTLS",
                                    _ => "465 · TLS",
                                }))
                                .open(form.smtp_port_select_open)
                                .step_closed(true)
                                .on_toggle(|s: &mut AppState| {
                                    s.connect_form.smtp_port_select_open =
                                        !s.connect_form.smtp_port_select_open;
                                })
                                .on_close(|s: &mut AppState| {
                                    s.connect_form.smtp_port_select_open = false;
                                })
                                .on_choose(|s: &mut AppState, value: &str, _| {
                                    s.connect_form.smtp_port.replace_text(
                                        if value.starts_with("587") {
                                            "587"
                                        } else {
                                            "465"
                                        },
                                    );
                                    s.connect_form.smtp_port_select_open = false;
                                })
                                .build(kit, layer),
                            ),
                    ),
            );
    }

    if form.pending {
        body = body.child(
            text(if form.provider == Provider::Gmail {
                "Finish Google sign-in in the browser. Close this dialog to let it continue, or stop the sign-in."
            } else {
                "Checking the account. You can close this dialog while the check continues."
            })
                .key("connect-pending-note")
                .font(kit.ty.text_xsmall)
                .color(theme.text_muted)
                .wrap()
                .w_full(),
        );
    }

    if let Some(error) = &form.error {
        body = body.child(
            text(error.clone())
                .key("connect-error")
                .font(kit.ty.text_xsmall_medium)
                .color(theme.danger)
                .wrap()
                .w_full(),
        );
    }

    let cancel_button = if form.pending && form.provider == Provider::Gmail {
        form_text_button(
            "Stop sign-in",
            "connect-cancel",
            kit,
            ButtonVariant::Neutral,
            |s: &mut AppState| {
                s.pending_commands.push(BackendCommand::CancelGmailOAuth);
                s.connect_form.error = None;
                s.status_note = Some("Cancelling Google sign-in…".into());
            },
        )
    } else {
        form_text_button(
            "Cancel",
            "connect-cancel",
            kit,
            ButtonVariant::Neutral,
            close_dialog,
        )
    };
    let actions = form_actions_row("connect-actions", theme)
        .child(
            text(if state.linux_local_key_fallback {
                "Stored on this computer with a local key (file permissions only, weaker than system encryption)."
            } else {
                "Encrypted on this computer."
            })
            .key("connect-credential-storage")
            .font(kit.ty.text_xsmall)
            .color(theme.text_muted)
            .wrap()
            .grow(1.0),
        )
        .child(spacer())
        .child(form_text_button_maybe_disabled(
            "Back",
            "connect-back",
            kit,
            ButtonVariant::Neutral,
            form.pending,
            |s: &mut AppState| {
                s.connect_form.error = None;
                s.connect_form.form_visible = false;
            },
        ))
        .child(cancel_button)
        .child(text_button_maybe_disabled(
            if form.pending {
                if form.provider == Provider::Gmail {
                    "Connecting…"
                } else {
                    "Checking connection"
                }
            } else if form.provider == Provider::Gmail {
                "Continue with Google"
            } else {
                "Connect"
            },
            "connect-submit",
            kit,
            ButtonVariant::Neutral,
            form.pending,
            connect_account,
        ));
    let body = col()
        .key("connect-dialog-content")
        .w_full()
        .child(body.max_h(548.0).scroll(rune::ScrollSpec {
            stick_bottom: false,
        }))
        .child(actions);
    dialog_frame(
        "connect-dialog",
        provider_name(form.provider),
        540.0,
        theme,
        kit,
        body,
    )
}

fn parse_port(value: &str) -> Result<Option<u16>, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    trimmed
        .parse::<u16>()
        .map(Some)
        .map_err(|_| format!("Invalid port: {trimmed}"))
}

pub(crate) fn connect_account(s: &mut AppState) {
    if s.connect_form.pending {
        return;
    }
    let form = s.connect_form.clone();
    let email = form.email.text.trim().to_string();
    if form.provider != Provider::Gmail && (email.is_empty() || !email.contains('@')) {
        s.connect_form.error = Some("Enter a valid email address.".into());
        return;
    }
    if form.provider == Provider::Gmail && !email.is_empty() && !email.contains('@') {
        s.connect_form.error = Some("Enter a valid email hint, or leave it blank.".into());
        return;
    }
    if form.provider == Provider::GmailImap {
        let compact = form
            .password
            .text
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect::<String>();
        if compact.len() != 16 || !compact.chars().all(|ch| ch.is_ascii_lowercase()) {
            s.connect_form.error = Some(
                "Google app passwords have exactly 16 lowercase letters. Generate one in your Google Account security settings.".into(),
            );
            return;
        }
    }
    let imap_port = match parse_port(&form.imap_port.text) {
        Ok(port) => port,
        Err(error) => {
            s.connect_form.error = Some(error);
            return;
        }
    };
    let smtp_port = match parse_port(&form.smtp_port.text) {
        Ok(port) => port,
        Err(error) => {
            s.connect_form.error = Some(error);
            return;
        }
    };
    if form.provider == Provider::Imap {
        if imap_port.is_some_and(|port| port == 0) || smtp_port.is_some_and(|port| port == 0) {
            s.connect_form.error = Some("Ports must be between 1 and 65535.".into());
            return;
        }
        if let Some(port) = smtp_port
            && ![465, 587].contains(&port)
        {
            s.connect_form.error =
                Some("SMTP port must be 465 for TLS or 587 for STARTTLS.".into());
            return;
        }
    }
    if form.provider == Provider::Imap
        && (form.imap_host.text.trim().is_empty() || form.smtp_host.text.trim().is_empty())
    {
        s.connect_form.error = Some("Custom IMAP needs both IMAP and SMTP hosts.".into());
        return;
    }
    if form.provider != Provider::Gmail && form.password.text.trim().is_empty() {
        s.connect_form.error = Some("Enter the provider app password.".into());
        return;
    }

    let name = nonempty(form.name.text.trim());
    let password = if form.provider == Provider::GmailImap {
        nonempty(
            &form
                .password
                .text
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .collect::<String>(),
        )
    } else {
        nonempty(form.password.text.trim())
    };
    let username = nonempty(form.username.text.trim());
    let imap_host = nonempty(form.imap_host.text.trim());
    let smtp_host = nonempty(form.smtp_host.text.trim());
    let oauth = (form.provider == Provider::Gmail).then(|| crate::state::OAuthClientInput {
        client_id: nonempty(form.oauth_client_id.text.trim()),
        client_secret: nonempty(form.oauth_client_secret.text.trim()),
    });
    if !s.perform_scoped(
        crate::state::ActionScope::Connect,
        BackendCommand::ConnectAccount {
            provider: form.provider,
            email: email.clone(),
            name: name.clone(),
            password,
            username,
            imap_host,
            imap_port,
            smtp_host,
            smtp_port,
            oauth,
        },
    ) {
        return;
    }
    s.connect_form.pending = true;
    s.connect_form.error = None;
    s.status_note = Some(if form.provider == Provider::Gmail {
        "Starting Google sign-in…".into()
    } else {
        "Checking account credentials…".into()
    });
}

fn nonempty(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_string())
}

fn shortcut_section(
    title: &'static str,
    entries: &[(&'static str, &'static str)],
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    col()
        .key(format!("shortcuts-{}", title.to_lowercase()))
        .w_full()
        .gap(6.0)
        .child(
            text(title)
                .key("shortcut-section-title")
                .font(kit.ty.text_xsmall_medium)
                .color(theme.text_muted),
        )
        .children(entries.iter().map(|(keys, action)| {
            row()
                .key(format!(
                    "shortcut-{}",
                    action.replace(' ', "-").to_lowercase()
                ))
                .w_full()
                .min_h(28.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(*keys)
                        .key("shortcut-keys")
                        .font(kit.ty.mono)
                        .color(theme.text)
                        .w(92.0)
                        .px(5.0)
                        .py(2.0)
                        .radius(4.0)
                        .fill(theme.raised),
                )
                .child(
                    text(*action)
                        .key("shortcut-action")
                        .font(kit.ty.ui)
                        .color(theme.text_secondary)
                        .grow(1.0)
                        .shrink(),
                )
        }))
}

fn shortcuts_dialog(theme: &Emc2Theme, kit: &Kit) -> El {
    let navigation = shortcut_section(
        "Navigation",
        &[
            ("j / Down", "Next message"),
            ("k / Up", "Previous message"),
            ("Enter", "Open message"),
            ("Escape", "Close or go back"),
        ],
        theme,
        kit,
    );
    let actions = shortcut_section(
        "Actions",
        &[
            ("e", "Archive"),
            ("c", "Compose"),
            ("r", "Reply"),
            ("s", "Snooze"),
        ],
        theme,
        kit,
    );
    let global = shortcut_section(
        "Global",
        &[
            ("/", "Search"),
            ("Ctrl+K / Cmd+K", "Commands"),
            ("Ctrl+Z / Cmd+Z", "Undo send"),
            ("?", "Shortcuts"),
        ],
        theme,
        kit,
    );
    let body = col().key("shortcuts-body").w_full().child(
        row()
            .key("shortcuts-columns")
            .w_full()
            .items_start()
            .gap(18.0)
            .child(col().w_full().gap(16.0).child(navigation).child(actions))
            .child(col().w_full().gap(16.0).child(global)),
    );
    dialog_frame(
        "shortcuts-dialog",
        "Keyboard shortcuts",
        540.0,
        theme,
        kit,
        body,
    )
}

fn unsubscribe_destination(action: &Unsubscribe) -> String {
    match action {
        Unsubscribe::Post { url } | Unsubscribe::Link { url } => url.clone(),
        Unsubscribe::Mailto {
            address, subject, ..
        } => {
            if subject.is_empty() {
                format!("mailto:{address}")
            } else {
                format!("mailto:{address}?subject={subject}")
            }
        }
        Unsubscribe::Blocked { reason } => match reason {
            UnsubscribeBlockedReason::Headers => {
                "Blocked: unsafe or inconsistent unsubscribe headers".into()
            }
            UnsubscribeBlockedReason::Destination => {
                "Blocked: unsafe unsubscribe destination".into()
            }
        },
    }
}

fn unsubscribe_dialog(mail_id: &str, state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mail = state
        .messages
        .iter()
        .find(|mail| mail.id == mail_id)
        .cloned();
    let action = mail.as_ref().and_then(|mail| mail.unsubscribe.clone());
    if state.privacy_mode != UNSUBSCRIBE_PRIVACY_WAS_ON.with(|value| *value.borrow()) {
        UNSUBSCRIBE_REVEALED.with(|revealed| revealed.borrow_mut().clear());
        UNSUBSCRIBE_PRIVACY_WAS_ON.with(|value| *value.borrow_mut() = state.privacy_mode);
    }
    let revealed = UNSUBSCRIBE_REVEALED.with(|items| items.borrow().contains(mail_id));
    let raw_destination = action
        .as_ref()
        .map(unsubscribe_destination)
        .unwrap_or_else(|| "No unsubscribe destination is available".into());
    let destination = if state.privacy_mode
        && !revealed
        && !matches!(action, Some(Unsubscribe::Blocked { .. }))
    {
        "Hidden in privacy mode. Choose Reveal destination to inspect it here.".into()
    } else {
        raw_destination
    };
    let valid_destination = match &action {
        Some(Unsubscribe::Post { url }) | Some(Unsubscribe::Link { url }) => {
            unsubscribe_url(url).is_some()
        }
        Some(Unsubscribe::Mailto { address, .. }) => {
            !address.trim().is_empty() && address.contains('@')
        }
        _ => false,
    };
    let can_confirm = valid_destination
        && matches!(
            action,
            Some(Unsubscribe::Post { .. })
                | Some(Unsubscribe::Link { .. })
                | Some(Unsubscribe::Mailto { .. })
        )
        && (!state.privacy_mode || revealed);
    let mail_id_owned = mail_id.to_string();
    let mut confirm = Button::new(match &action {
        Some(Unsubscribe::Mailto { .. }) => "Create draft",
        Some(Unsubscribe::Post { .. }) => "Confirm destination",
        Some(Unsubscribe::Link { .. }) => "Confirm destination",
        _ => "Confirm",
    })
    .variant(ButtonVariant::Neutral)
    .control_size(ControlSize::Regular);
    if !can_confirm {
        confirm = confirm.state(State::Disabled);
    }
    let confirm = confirm
        .on_press(move |s: &mut AppState| confirm_unsubscribe(s, &mail_id_owned))
        .build(kit)
        .key("unsubscribe-confirm")
        .h(38.0)
        .px(14.0)
        .radius(RADIUS_CONTROL);
    let reveal_control = if state.privacy_mode
        && !revealed
        && valid_destination
        && !matches!(action, Some(Unsubscribe::Blocked { .. }))
    {
        let reveal_id = mail_id.to_string();
        text_button(
            "Reveal destination",
            "unsubscribe-reveal-destination",
            kit,
            ButtonVariant::Outline,
            move |s: &mut AppState| {
                let _ = s;
                UNSUBSCRIBE_REVEALED.with(|items| {
                    items.borrow_mut().insert(reveal_id.clone());
                });
            },
        )
    } else {
        el().key("unsubscribe-reveal-hidden").w(0.0).h(0.0)
    };

    let body = col()
        .key("unsubscribe-body")
        .w_full()
        .gap(12.0)
        .child(
            col()
                .key("unsubscribe-destination-box")
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .radius(RADIUS_CONTROL)
                .fill(theme.raised)
                .child(
                    text("Destination")
                        .key("unsubscribe-destination-label")
                        .font(kit.ty.text_xsmall_medium)
                        .color(theme.text_muted),
                )
                .child(
                    text(destination)
                        .key("unsubscribe-destination")
                        .font(kit.ty.mono)
                        .color(theme.text)
                        .wrap()
                        .w_full(),
                ),
        )
        .child(reveal_control)
        .child(
            text("Sender-supplied destination is not authenticated. Review it exactly before continuing; uncertain outcomes are never retried automatically.")
                .key("unsubscribe-security-note")
                .font(kit.ty.ui)
                .color(theme.warning)
                .wrap()
                .w_full(),
        )
        .child(
            form_actions_row("unsubscribe-actions", theme)
                .child(form_text_button("Cancel", "unsubscribe-cancel", kit, ButtonVariant::Neutral, close_dialog))
                .child(confirm),
        );
    dialog_frame(
        "unsubscribe-dialog",
        "Review unsubscribe",
        540.0,
        theme,
        kit,
        body,
    )
}

fn confirm_unsubscribe(s: &mut AppState, mail_id: &str) {
    let Some(mail) = s.messages.iter().find(|mail| mail.id == mail_id).cloned() else {
        close_dialog(s);
        return;
    };
    match mail.unsubscribe.clone() {
        Some(Unsubscribe::Mailto {
            address,
            subject,
            body,
        }) => {
            if s.compose_send_frozen() {
                s.status_note = Some(
                    "The current send is being queued; unsubscribe composer was not opened.".into(),
                );
                close_dialog(s);
                return;
            }
            if s.compose.is_some() {
                s.save_current_draft();
            }
            let mut compose = ComposeState::new(mail.account_id.clone(), ComposeMode::New);
            compose.to.replace_text(address);
            compose.subject.replace_text(subject);
            compose.body.replace_text(body);
            compose.save_status = "Unsaved unsubscribe draft".into();
            s.open_composer(compose);
        }
        Some(Unsubscribe::Post { .. }) | Some(Unsubscribe::Link { .. }) => {
            s.status_note = Some(
                "Unsubscribe destination confirmed; no automatic request or retry was started"
                    .into(),
            );
        }
        _ => {}
    }
    close_dialog(s);
}

fn menu_action(
    label: String,
    key: impl Into<String>,
    shortcut: Option<String>,
    disabled_reason: Option<String>,
    state: &AppState,
    style: (&Emc2Theme, &Kit),
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    let (theme, kit) = style;
    let disabled = disabled_reason.is_some();
    let key = key.into();
    let label_key = format!("{key}-label");
    let detail_key = format!("{key}-detail");
    let focus_key = key.clone();
    let hover_key = key.clone();
    let hovered = !disabled && state.menu_hover_key.as_deref() == Some(key.as_str());
    let label_color = if disabled {
        theme.text_faint
    } else {
        theme.text
    };
    let label_element = text(label.clone());
    let mut item = row()
        .key(key)
        .role("menuitem")
        .label(label.clone())
        .focusable(!disabled)
        .disabled(disabled)
        .hit()
        .w_full()
        .min_h(36.0)
        .px(12.0)
        .py(6.0)
        .center_y()
        .gap(16.0)
        .radius(RADIUS_CONTROL)
        .fill(if hovered {
            theme.selected
        } else {
            Color::TRANSPARENT
        })
        .child(
            label_element
                .key(label_key)
                .font(kit.ty.ui)
                .color(label_color)
                .grow(1.0)
                .shrink(),
        );
    if let Some(reason) = disabled_reason {
        item = item.description(reason.clone()).child(
            text(reason)
                .key(detail_key)
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint)
                .truncate(),
        );
    } else if let Some(shortcut) = shortcut {
        item = item.child(
            text(shortcut)
                .key(detail_key)
                .font(kit.ty.mono)
                .color(theme.text_faint),
        );
    }
    item.on_hover_change(move |s: &mut AppState, inside, _| {
        if inside {
            s.menu_hover_key = Some(hover_key.clone());
        } else if s.menu_hover_key.as_deref() == Some(hover_key.as_str()) {
            s.menu_hover_key = None;
        }
    })
    .on_focus_change(move |s: &mut AppState, focused, _| {
        if focused {
            s.menu_focus_key = Some(focus_key.clone());
        }
    })
    .on_press_tx(move |s: &mut AppState, tx: &mut Tx| {
        if disabled {
            return;
        }
        let return_key = match &s.menu_anchor {
            Some(MenuAnchor::Trigger(key)) => Some(key.clone()),
            Some(MenuAnchor::Pointer { return_key, .. }) => Some(return_key.clone()),
            None => None,
        };
        action(s);
        if s.dialog.is_none()
            && let Some(key) = return_key
        {
            tx.return_focus(key, false);
        }
    })
}

fn menu_key_handler(
    keys: Vec<String>,
) -> impl Fn(&mut AppState, &rune::KeyEvent, &mut Tx) -> bool + 'static {
    move |s: &mut AppState, event: &rune::KeyEvent, tx: &mut Tx| {
        if keys.is_empty() {
            return false;
        }
        if matches!(event.key, Key::Escape | Key::Tab) {
            let return_key = match &s.menu_anchor {
                Some(MenuAnchor::Trigger(key)) => Some(key.clone()),
                Some(MenuAnchor::Pointer { return_key, .. }) => Some(return_key.clone()),
                None => None,
            };
            close_dialog(s);
            if let Some(key) = return_key {
                tx.return_focus(key, false);
            }
            return true;
        }
        if event.mods.shift
            || event.mods.cmd
            || event.mods.alt
            || event.mods.ctrl
            || event.mods.logo
        {
            return false;
        }
        let current = s
            .menu_focus_key
            .as_ref()
            .and_then(|key| keys.iter().position(|candidate| candidate == key))
            .unwrap_or(0);
        let next = match event.key {
            Key::Down => (current + 1) % keys.len(),
            Key::Up => (current + keys.len() - 1) % keys.len(),
            Key::Home => 0,
            Key::End => keys.len() - 1,
            _ => return false,
        };
        tx.focus(keys[next].clone(), true);
        true
    }
}

fn menu_overlay_layout(s: &mut AppState, rect: [f32; 4]) {
    let size = (rect[2], rect[3]);
    if let Some(previous) = s.menu_viewport_size {
        if previous != size {
            close_dialog(s);
        }
    } else {
        s.menu_viewport_size = Some(size);
    }
}

fn menu_panel_layout(s: &mut AppState, rect: [f32; 4]) {
    // Browser menu clamping uses integer offsetWidth/offsetHeight once after mounting.
    if s.menu_panel_size.is_none() {
        s.menu_panel_size = Some((rect[2].round(), rect[3].round()));
    }
}

fn menu_trigger_point_layout(s: &mut AppState, rect: [f32; 4]) {
    if s.menu_anchor_point.is_none() {
        s.menu_anchor_point = Some((rect[0], rect[1]));
    }
}

fn browser_clamped_menu_point(
    x: f32,
    y: f32,
    size: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    (
        x.min(viewport.0 - size.0 - 8.0).max(8.0),
        y.min(viewport.1 - size.1 - 8.0).max(8.0),
    )
}

fn context_menu_frame(
    key: &'static str,
    title: &'static str,
    theme: &Emc2Theme,
    state: &AppState,
    body: El,
    item_keys: Vec<String>,
    sizes: ((f32, f32), (f32, f32)),
) -> El {
    let (estimated_size, viewport_size) = sizes;
    let point_key = format!("{key}-pointer");
    let clamped_point = |x: f32, y: f32| {
        let size = state.menu_panel_size.unwrap_or(estimated_size);
        let (clamped_x, clamped_y) = browser_clamped_menu_point(x, y, size, viewport_size);
        el().key(point_key.clone())
            .absolute(clamped_x, clamped_y)
            .size(0.0, 0.0)
            .transition(Transition::none())
            .a11y_hidden()
    };
    let mut trigger_probe = None;
    let (position_key, return_key, point) = match &state.menu_anchor {
        Some(MenuAnchor::Trigger(anchor)) => {
            trigger_probe = Some(
                el().key(format!("{key}-trigger-probe"))
                    .size(0.0, 0.0)
                    .transition(Transition::none())
                    .a11y_hidden()
                    .anchored(anchor.clone(), Side::Bottom, Align::Start, 0.0)
                    .on_layout(menu_trigger_point_layout),
            );
            if let Some((x, y)) = state.menu_anchor_point {
                (point_key.clone(), anchor.clone(), Some(clamped_point(x, y)))
            } else {
                (anchor.clone(), anchor.clone(), None)
            }
        }
        Some(MenuAnchor::Pointer { x, y, return_key }) => (
            point_key.clone(),
            return_key.clone(),
            Some(clamped_point(*x, *y)),
        ),
        None => (String::new(), String::new(), None),
    };
    let return_key_for_close = return_key.clone();
    let mut panel = col()
        .key(key)
        .role("menu")
        .label(title)
        .min_w(200.0)
        .min_h(0.0)
        .shrink()
        .radius(12.0)
        .fill(theme.raised.alpha(0.78))
        .border(1.0, theme.line)
        .shadow(
            12.0,
            32.0,
            Color::BLACK.alpha(if theme.is_dark { 0.5 } else { 0.12 }),
        )
        .transition(Transition::offset(0.0, -3.0).combined(Transition::opacity()))
        .transition_motion(
            Curve::tween(0.18, Easing::cubic(0.22, 1.0, 0.36, 1.0)),
            Anim::INSTANT,
        )
        .backdrop_blur(12.0)
        .on_layout(menu_panel_layout)
        .clip_rounded(12.0)
        .scroll(ScrollSpec::default())
        .padding(5.0)
        .on_key(menu_key_handler(item_keys))
        .modal_tx(true, move |s: &mut AppState, tx: &mut Tx| {
            close_dialog(s);
            if !return_key_for_close.is_empty() {
                tx.return_focus(return_key_for_close.clone(), false);
            }
        })
        .modal_wheel_outside(true)
        .modal_secondary_repost(true)
        .child(body);
    if !position_key.is_empty() {
        panel = panel
            .anchored_fit(position_key, Side::Bottom, Align::Start, 0.0)
            .anchored_round();
        let mut overlay = el()
            .key(format!("{key}-overlay"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .transition(Transition::none())
            .on_layout(menu_overlay_layout);
        if let Some(probe) = trigger_probe {
            overlay = overlay.child(probe);
        }
        if let Some(point) = point {
            overlay = overlay.child(point);
        }
        overlay.child(panel)
    } else {
        el().key(format!("{key}-overlay"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .transition(Transition::none())
            .on_layout(menu_overlay_layout)
            .child(
                col()
                    .key(format!("{key}-center"))
                    .w_full()
                    .h_full()
                    .center()
                    .transition(Transition::none())
                    .child(panel),
            )
    }
}

fn trash_confirmation_dialog(mail_id: &str, state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mail = state.messages.iter().find(|mail| mail.id == mail_id);
    let busy = mail.is_some_and(|mail| state.mail_mutation_busy(&mail.id));
    let unavailable = mail.and_then(|mail| trash_unavailable_reason(state, mail));
    let reason = unavailable.or_else(|| {
        if busy {
            Some("An action is pending for this email".into())
        } else {
            None
        }
    });
    let confirm_label = if busy {
        "Moving to Trash…"
    } else {
        "Move to Trash"
    };
    let mut confirm = Button::new(confirm_label)
        .variant(ButtonVariant::Danger)
        .control_size(ControlSize::Regular);
    if reason.is_some() || state.syncing {
        confirm = confirm.state(State::Disabled);
    }
    let id = mail_id.to_string();
    let confirm = confirm
        .on_press(move |s: &mut AppState| {
            s.move_to_trash(&id);
            close_dialog(s);
        })
        .build(kit)
        .key("trash-confirm")
        .h(38.0)
        .px(14.0)
        .radius(RADIUS_CONTROL);
    let mut body = col()
        .key("trash-confirmation-body")
        .w_full()
        .gap(12.0)
        .child(
            text("Move this email to your provider’s Trash? It will be removed from this inbox. This does not permanently delete it.")
                .key("trash-confirmation-copy")
                .font(TextStyle {
                    size: theme.scaled(12.0),
                    line_height: theme.scaled(20.4),
                    ..kit.ty.text_xsmall
                })
                .color(theme.text_secondary)
                .wrap()
                .w_full(),
        );
    if let Some(reason) = reason {
        body = body.child(
            text(reason)
                .key("trash-disabled-reason")
                .font(kit.ty.ui)
                .color(theme.warning)
                .wrap()
                .w_full(),
        );
    }
    body = body.child(
        form_actions_row("trash-actions", theme)
            .child(form_text_button_maybe_disabled(
                "Cancel",
                "trash-cancel",
                kit,
                ButtonVariant::Neutral,
                busy,
                close_dialog,
            ))
            .child(confirm),
    );
    dialog_frame(
        "trash-confirmation-dialog",
        "Move to Trash",
        540.0,
        theme,
        kit,
        body,
    )
}

fn finish_context_menu_action(s: &mut AppState, mail_id: &str) {
    let same_menu = matches!(
        &s.dialog,
        Some(DialogKind::ReaderMoreMenu(current))
            if current == mail_id
                || current.strip_suffix("\u{1f}overflow") == Some(mail_id)
    );
    if same_menu {
        close_dialog(s);
    } else if !matches!(s.dialog, Some(DialogKind::Snooze(_))) {
        s.clear_menu_state();
    }
}

fn canonical_menu_rows(
    mail_id: &str,
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
) -> (Vec<El>, Vec<String>) {
    let mail = state
        .messages
        .iter()
        .find(|mail| mail.id == mail_id)
        .cloned();
    let pinned = mail.as_ref().and_then(|mail| mail.pinned).unwrap_or(false);
    let handled = mail.as_ref().is_some_and(|mail| mail.handled.is_some());
    let snoozed = mail.as_ref().is_some_and(|mail| {
        mail.snoozed_until
            .is_some_and(|until| until > state.now_ms())
    });
    let mut entries: Vec<(MailActionKind, String, Option<&'static str>, bool)> = vec![
        (MailActionKind::Open, "Open".into(), Some("Enter"), false),
        (
            MailActionKind::Read,
            if mail.as_ref().is_some_and(|mail| {
                state
                    .pending_reads
                    .contains(&(mail.id.clone(), mail.account_id.clone()))
            }) {
                "Marking as read…".into()
            } else {
                "Mark as read".into()
            },
            Some("r"),
            false,
        ),
        (
            MailActionKind::Unread,
            "Mark as unread".into(),
            Some("u"),
            false,
        ),
        (
            MailActionKind::Inbox,
            "Move to Inbox".into(),
            Some("i"),
            false,
        ),
        (
            MailActionKind::Pin,
            if pinned {
                "Unpin email".into()
            } else {
                "Pin email".into()
            },
            Some("p"),
            false,
        ),
        (MailActionKind::Reply, "Reply".into(), Some("r"), true),
        (
            MailActionKind::ReplyAll,
            "Reply all".into(),
            Some("a"),
            false,
        ),
        (
            MailActionKind::Forward,
            "Forward message".into(),
            Some("f"),
            false,
        ),
        (MailActionKind::Archive, "Archive".into(), Some("e"), true),
    ];
    entries.push((
        if handled {
            MailActionKind::Unhandle
        } else {
            MailActionKind::Handle
        },
        if handled {
            "Return to inbox (undo Handled)".into()
        } else {
            "Mark handled".into()
        },
        None,
        false,
    ));
    entries.push((MailActionKind::Snooze, "Snooze".into(), Some("s"), false));
    if snoozed {
        entries.push((
            MailActionKind::Unsnooze,
            "Return to inbox".into(),
            None,
            false,
        ));
    }
    entries.extend([
        (MailActionKind::Trash, "Move to Trash".into(), None, false),
        (MailActionKind::Track, "Track work".into(), None, false),
        (
            MailActionKind::Meeting,
            "Schedule meeting".into(),
            None,
            false,
        ),
        (
            MailActionKind::Teach,
            "Teach sorting".into(),
            Some("t"),
            true,
        ),
    ]);
    let mut rows = Vec::new();
    let mut item_keys = Vec::new();
    for (kind, label, shortcut, _separator) in entries.into_iter() {
        let actual_kind = kind;
        let reason = action_disabled(state, mail.as_ref(), actual_kind);
        let id = mail_id.to_string();
        let item_key = format!("menu-{}", actual_kind.id());
        let enabled = reason.is_none();
        rows.push(menu_action(
            label.clone(),
            item_key.clone(),
            shortcut.map(str::to_string),
            reason,
            state,
            (theme, kit),
            move |s: &mut AppState| {
                if label == "Snooze" {
                    if let Some(anchor) = s.menu_trigger_anchor() {
                        s.open_snooze_menu(&id, anchor);
                    } else {
                        s.open_snooze_dialog(&id);
                    }
                } else if label == "Return to inbox (undo Handled)" {
                    s.unhandle_mail(&id);
                    close_dialog(s);
                } else {
                    execute_mail_action(s, actual_kind, &id);
                    finish_context_menu_action(s, &id);
                }
            },
        ));
        if enabled {
            item_keys.push(item_key);
        }
    }
    (rows, item_keys)
}

fn reader_overflow_action(
    label: String,
    glyph: &'static rune::Icon,
    key: String,
    disabled_reason: Option<String>,
    state: &AppState,
    style: (&Emc2Theme, &Kit),
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    let (theme, kit) = style;
    let disabled = disabled_reason.is_some();
    let focus_key = key.clone();
    let hover_key = key.clone();
    let hovered = !disabled && state.menu_hover_key.as_deref() == Some(key.as_str());
    let label_color = if disabled {
        theme.text_faint
    } else {
        theme.text
    };
    let mut item = row()
        .key(key)
        .role("menuitem")
        .label(label.clone())
        .focusable(!disabled)
        .disabled(disabled)
        .hit()
        .w_full()
        .h(32.0)
        .px(8.0)
        .center_y()
        .gap(10.0)
        .radius(RADIUS_CONTROL)
        .fill(if hovered {
            theme.selected
        } else {
            Color::TRANSPARENT
        })
        .child(rune::icon(glyph, 20.0).color(label_color).a11y_hidden())
        .child(
            text(label)
                .font(TextStyle::new(theme.scaled(13.0), kit.ty.ui.weight))
                .color(label_color)
                .grow(1.0)
                .shrink(),
        );
    if let Some(reason) = disabled_reason {
        item = item.description(reason);
    }
    item.on_hover_change(move |s: &mut AppState, inside, _| {
        if inside {
            s.menu_hover_key = Some(hover_key.clone());
        } else if s.menu_hover_key.as_deref() == Some(hover_key.as_str()) {
            s.menu_hover_key = None;
        }
    })
    .on_focus_change(move |s: &mut AppState, focused, _| {
        if focused {
            s.menu_focus_key = Some(focus_key.clone());
        }
    })
    .on_press_tx(move |s: &mut AppState, tx: &mut Tx| {
        if disabled {
            return;
        }
        let return_key = match &s.menu_anchor {
            Some(MenuAnchor::Trigger(key)) => Some(key.clone()),
            Some(MenuAnchor::Pointer { return_key, .. }) => Some(return_key.clone()),
            None => None,
        };
        action(s);
        if s.dialog.is_none()
            && let Some(key) = return_key
        {
            tx.return_focus(key, false);
        }
    })
}

#[derive(Clone, Copy)]
enum ReaderOverflowAction {
    Mail(MailActionKind),
    Paper,
}

fn reader_overflow_rows(
    mail_id: &str,
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
) -> (Vec<El>, Vec<String>) {
    let mail = state
        .messages
        .iter()
        .find(|mail| mail.id == mail_id)
        .cloned();
    let pinned = mail.as_ref().and_then(|mail| mail.pinned).unwrap_or(false);
    let mut entries: Vec<(ReaderOverflowAction, String)> = vec![
        (
            ReaderOverflowAction::Mail(MailActionKind::Read),
            if mail.as_ref().is_some_and(|mail| {
                state
                    .pending_reads
                    .contains(&(mail.id.clone(), mail.account_id.clone()))
            }) {
                "Marking as read…".into()
            } else {
                "Mark as read".into()
            },
        ),
        (
            ReaderOverflowAction::Mail(MailActionKind::Unread),
            "Mark as unread".into(),
        ),
        (
            ReaderOverflowAction::Mail(MailActionKind::Pin),
            if pinned { "Unpin email" } else { "Pin email" }.into(),
        ),
        (
            ReaderOverflowAction::Mail(MailActionKind::Track),
            "Track work".into(),
        ),
        (
            ReaderOverflowAction::Mail(MailActionKind::Meeting),
            "Schedule meeting".into(),
        ),
    ];
    if theme.is_dark {
        entries.push((ReaderOverflowAction::Paper, "Light background".into()));
    }

    let mut rows = Vec::new();
    let mut item_keys = Vec::new();
    let mut previous_group = 0usize;
    for (overflow_action, label) in entries {
        let group = match overflow_action {
            ReaderOverflowAction::Mail(MailActionKind::Read)
            | ReaderOverflowAction::Mail(MailActionKind::Unread)
            | ReaderOverflowAction::Mail(MailActionKind::Pin) => 0,
            ReaderOverflowAction::Mail(MailActionKind::Track)
            | ReaderOverflowAction::Mail(MailActionKind::Meeting) => 1,
            ReaderOverflowAction::Paper => 2,
            ReaderOverflowAction::Mail(_) => 1,
        };
        if !rows.is_empty() && group != previous_group {
            rows.push(
                col()
                    .key(format!("reader-overflow-separator-{group}"))
                    .w_full()
                    .h(5.0)
                    .pt(4.0)
                    .child(el().w_full().h(1.0).fill(theme.line)),
            );
        }
        previous_group = group;
        let (kind, item_key) = match overflow_action {
            ReaderOverflowAction::Mail(kind) => (Some(kind), format!("menu-{}", kind.id())),
            ReaderOverflowAction::Paper => (None, "menu-paper".to_string()),
        };
        let reason = kind.and_then(|kind| action_disabled(state, mail.as_ref(), kind));
        let enabled = reason.is_none();
        let id = mail_id.to_string();
        let glyph = match overflow_action {
            ReaderOverflowAction::Mail(MailActionKind::Read) => &icons::CHECK,
            ReaderOverflowAction::Mail(MailActionKind::Unread) => &icons::MAIL,
            ReaderOverflowAction::Mail(MailActionKind::Pin) => &icons::PIN,
            ReaderOverflowAction::Mail(MailActionKind::Track) => &icons::TASK_SQUARE,
            ReaderOverflowAction::Mail(MailActionKind::Meeting) => &icons::CALENDAR,
            ReaderOverflowAction::Paper => &icons::SUN,
            ReaderOverflowAction::Mail(_) => &icons::MORE,
        };
        rows.push(reader_overflow_action(
            label,
            glyph,
            item_key.clone(),
            reason,
            state,
            (theme, kit),
            move |s: &mut AppState| match overflow_action {
                ReaderOverflowAction::Mail(kind) => {
                    execute_mail_action(s, kind, &id);
                    finish_context_menu_action(s, &id);
                }
                ReaderOverflowAction::Paper => {
                    s.toggle_reader_paper(&id);
                    close_dialog(s);
                }
            },
        ));
        if enabled {
            item_keys.push(item_key);
        }
    }
    (rows, item_keys)
}

fn reader_more_menu(
    raw_target: &str,
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    viewport_size: (f32, f32),
) -> El {
    if let Some(mail_id) = raw_target.strip_suffix("\u{1f}trash-confirm") {
        return trash_confirmation_dialog(mail_id, state, theme, kit);
    }
    let overflow_target = raw_target.strip_suffix("\u{1f}overflow");
    let mail_id = overflow_target.unwrap_or(raw_target);
    let overflow = overflow_target.is_some();
    let (rows, item_keys) = if overflow {
        reader_overflow_rows(mail_id, state, theme, kit)
    } else {
        canonical_menu_rows(mail_id, state, theme, kit)
    };
    let row_count = rows.len();
    let body = col().key("reader-more-menu-body").w_full().children(rows);
    let row_height = if overflow { 32.0 } else { 36.0 };
    let estimated_height = ((row_count as f32 * row_height) + 10.0)
        .min(viewport_size.1 - 16.0)
        .max(46.0);
    let width = if overflow {
        208.0
    } else {
        (viewport_size.0 - 16.0).clamp(200.0, 300.0)
    };
    context_menu_frame(
        "reader-more-menu",
        "Email actions",
        theme,
        state,
        body,
        item_keys,
        ((width, estimated_height), viewport_size),
    )
}
pub(crate) fn track_as_commitment(s: &mut AppState, mail_id: &str) {
    let Some(mail) = s.messages.iter().find(|mail| mail.id == mail_id).cloned() else {
        return;
    };
    let now = s.now_ms();
    let id = format!("local-commitment-{now}-{}", s.commitments.len() + 1);
    let text_value = if mail.subject.trim().is_empty() {
        format!("Follow up with {}", mail.sender)
    } else {
        mail.subject.clone()
    };
    let commitment = Commitment {
        id,
        account_id: mail.account_id.clone(),
        source_mail_id: mail.id.clone(),
        text: text_value.clone(),
        reason: "Tracked from email".into(),
        status: CommitmentStatus::NeedsWork,
        due_at: None,
        due_date: None,
        follow_up_at: None,
        evidence_mail_ids: vec![mail.id.clone()],
        project_id: s.selected_project_id.clone(),
        revision: 1,
        updated_at: now,
        history: vec![CommitmentChange {
            at: now,
            status: CommitmentStatus::NeedsWork,
            due_at: None,
            due_date: None,
            follow_up_at: None,
            reason: "Tracked from email".into(),
            text: text_value,
            evidence_mail_ids: vec![mail.id],
        }],
        source_unavailable: None,
    };
    s.commitments.push(commitment.clone());
    s.pending_commands
        .push(BackendCommand::SaveCommitment(commitment));
    s.status_note = Some("Email tracked as a commitment".into());
}

fn toast_stack(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let bottom_clearance = if state.compose.is_some() {
        FOOTER_HEIGHT + 20.0
    } else {
        20.0
    };
    el().key("toast-stack-overlay")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child({
            let mut stack = col()
                .key("toast-stack")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .gap(8.0);
            stack = match state.notifications.position {
                emc2_core::NotificationPosition::BottomRight => stack
                    .pr(20.0)
                    .pb(bottom_clearance)
                    .items_end()
                    .justify_end(),
                emc2_core::NotificationPosition::BottomCenter => {
                    stack.pb(bottom_clearance).items_center().justify_end()
                }
                emc2_core::NotificationPosition::TopRight => {
                    stack.pr(20.0).pt(44.0).items_end().justify_start()
                }
            };
            let recent = state
                .toasts
                .iter()
                .rev()
                .take(3)
                .map(|toast| toast.id)
                .collect::<std::collections::BTreeSet<_>>();
            let visible = state
                .toasts
                .iter()
                .filter(|toast| {
                    state.toast_overflow_expanded
                        || recent.contains(&toast.id)
                        || toast.kind == ToastKind::Error
                })
                .collect::<Vec<_>>();
            let hidden = state.toasts.len().saturating_sub(visible.len());
            let overflow = if state.toast_overflow_expanded {
                state.toasts.len() > 3
            } else {
                hidden > 0
            };
            let mut children = visible
                .into_iter()
                .map(|toast| {
                    toast_view(
                        toast,
                        state,
                        theme,
                        kit,
                        state.notifications.open_mail,
                        state.notifications.position,
                        state.privacy_mode,
                    )
                })
                .collect::<Vec<_>>();
            if overflow {
                children.push(toast_overflow_bar(
                    state.toasts.len(),
                    hidden,
                    state.toast_overflow_expanded,
                    theme,
                    kit,
                ));
            }
            if state.notifications.position == emc2_core::NotificationPosition::TopRight {
                children.reverse();
            }
            stack.children(children)
        })
}

fn toast_link_button(
    label: &'static str,
    key: impl Into<String>,
    chevron: bool,
    disabled: bool,
    theme: &Emc2Theme,
    kit: &Kit,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    let mut content = row().center_y().gap(2.0).child(
        text(label)
            .font(TextStyle {
                size: theme.scaled(11.0),
                weight: 650.0,
                line_height: theme.scaled(14.85),
                ..kit.ty.text_xsmall
            })
            .color(if disabled {
                theme.text_faint
            } else {
                theme.accent
            }),
    );
    if chevron {
        content = content.child(rune::icon(&icons::CHEVRON_RIGHT, 13.0).color(if disabled {
            theme.text_faint
        } else {
            theme.accent
        }));
    }
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(!disabled)
        .disabled(disabled)
        .hit()
        .min_h(28.0)
        .px(4.0)
        .py(3.0)
        .center_y()
        .child(content)
        .on_press(move |s: &mut AppState| {
            if !disabled {
                action(s);
            }
        })
}

fn toast_dismiss_button(
    key: impl Into<String>,
    theme: &Emc2Theme,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label("Dismiss notification")
        .focusable(true)
        .hit()
        .size(25.0, 25.0)
        .radius(6.0)
        .center()
        .hover(theme.selected)
        .child(rune::icon(&icons::CLOSE, 14.0).color(theme.text_faint))
        .on_press(action)
}

fn toast_overflow_bar(
    total: usize,
    hidden: usize,
    expanded: bool,
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    let viewport = DIALOG_VIEWPORT.with(Cell::get);
    let width = (viewport.0 - 40.0).clamp(0.0, 390.0);
    let status = if expanded {
        format!("Showing all {total} individual notifications")
    } else {
        format!(
            "{hidden} more individual {}",
            if hidden == 1 {
                "notification"
            } else {
                "notifications"
            }
        )
    };
    let toggle_label = if expanded { "Collapse" } else { "Expand" };
    let mut bar = row()
        .key("toast-overflow-bar")
        .w(width)
        .max_w(width)
        .h(32.0)
        .px(10.0)
        .center_y()
        .gap(10.0)
        .radius(9.0)
        .fill(theme.surface)
        .border(1.0, theme.line_2)
        .box_shadow(Shadow {
            y: 12.0,
            blur: 32.0,
            color: Color::BLACK.alpha(if theme.is_dark { 0.5 } else { 0.12 }),
            ..Shadow::default()
        })
        .child(
            text(status)
                .key("toast-overflow-status")
                .role("status")
                .font(TextStyle {
                    size: theme.scaled(10.5),
                    ..kit.ty.text_xsmall
                })
                .color(theme.text_faint)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(text_button(
            toggle_label,
            "toast-overflow-expand",
            kit,
            ButtonVariant::Ghost,
            |s: &mut AppState| {
                s.toast_overflow_expanded = !s.toast_overflow_expanded;
            },
        ))
        .child(text_button(
            "Dismiss all",
            "toast-overflow-dismiss-all",
            kit,
            ButtonVariant::GhostMuted,
            |s: &mut AppState| {
                s.toasts.clear();
                s.toast_overflow_expanded = false;
            },
        ));
    if !theme.is_dark {
        bar = bar.box_shadow(Shadow {
            spread: 0.5,
            color: Color::BLACK.alpha(0.04),
            ..Shadow::default()
        });
    }
    bar
}

fn toast_view(
    toast: &crate::state::AppToast,
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    open_mail_enabled: bool,
    position: emc2_core::NotificationPosition,
    privacy_mode: bool,
) -> El {
    let id = toast.id;
    let mut actions = row().key("toast-actions").center_y();
    if let Some(undo_action) = &toast.undo_action {
        let disabled = state.undo_action_blocked(undo_action);
        actions = actions.child(toast_link_button(
            "Undo",
            format!("toast-undo-{id}"),
            false,
            disabled,
            theme,
            kit,
            move |s: &mut AppState| s.undo_toast(id),
        ));
    }
    if open_mail_enabled && let Some(mail_id) = toast.mail_id.clone() {
        actions = actions.child(toast_link_button(
            "Open",
            format!("toast-open-{id}"),
            true,
            false,
            theme,
            kit,
            move |s: &mut AppState| {
                s.open_mail(&mail_id);
                s.toasts.retain(|toast| toast.id != id);
            },
        ));
    }
    let dismiss = toast_dismiss_button(
        format!("toast-dismiss-{id}"),
        theme,
        move |s: &mut AppState| {
            s.toasts.retain(|toast| toast.id != id);
        },
    );

    let viewport = DIALOG_VIEWPORT.with(Cell::get);
    let width = (viewport.0 - 40.0).clamp(0.0, 390.0);
    let is_mail = toast.mail_id.is_some();
    let icon = match toast.kind {
        ToastKind::Error => &icons::INFO,
        ToastKind::Success => &icons::CHECK,
        ToastKind::Info if is_mail => &icons::MAIL,
        ToastKind::Info => &icons::BELL,
        ToastKind::Warning => &icons::INFO,
    };
    let icon_ink = if toast.kind == ToastKind::Error {
        theme.danger
    } else {
        theme.accent
    };
    let icon_fill = if toast.kind == ToastKind::Error {
        theme.danger.alpha(0.12)
    } else {
        theme.accent.alpha(0.10)
    };
    let lines = toast
        .message
        .split('\n')
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    let count_only = is_mail && {
        let mut parts = toast.message.trim_end_matches('.').split_whitespace();
        matches!(
            (
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next()
            ),
            (Some(number), Some("new"), Some("unread"), Some("email" | "emails"), None)
                if number.chars().all(|ch| ch.is_ascii_digit()) && !number.is_empty()
        )
    };
    let title = if is_mail {
        if count_only {
            toast.message.trim_end_matches('.').to_string()
        } else if privacy_mode || lines.is_empty() {
            "1 new unread email".to_string()
        } else if lines.len() == 1 {
            lines[0].to_string()
        } else {
            lines[..2].join(" · ")
        }
    } else {
        match toast.kind {
            ToastKind::Error => "Needs attention".to_string(),
            ToastKind::Success => "Done".to_string(),
            ToastKind::Info | ToastKind::Warning => "Update".to_string(),
        }
    };
    let detail = if is_mail {
        if !count_only && lines.len() > 2 {
            lines[2..].join(" ")
        } else {
            String::new()
        }
    } else {
        toast.message.clone()
    };
    let show_title = !(toast.kind == ToastKind::Success && !is_mail);
    let enter_y = if position == emc2_core::NotificationPosition::TopRight {
        -8.0
    } else {
        8.0
    };
    let mut panel = row()
        .key(format!("toast-{id}"))
        .w(width)
        .max_w(width)
        .min_h(52.0)
        .pl(9.0)
        .pr(7.0)
        .py(6.0)
        .center_y()
        .gap(8.0)
        .radius(10.0)
        .fill(theme.surface)
        .border(1.0, theme.line_2)
        .box_shadow(Shadow {
            y: 12.0,
            blur: 32.0,
            color: Color::BLACK.alpha(if theme.is_dark { 0.5 } else { 0.12 }),
            ..Shadow::default()
        })
        .transition(Transition::asymmetric(
            Transition::offset(0.0, enter_y).combined(Transition::scale(0.98)),
            Transition::scale(0.96),
        ))
        .transition_motion(
            Curve::tween(0.2, Easing::cubic(0.22, 1.0, 0.36, 1.0)),
            Curve::tween(0.16, Easing::cubic(0.22, 1.0, 0.36, 1.0)),
        )
        .child(
            el().key("toast-icon")
                .size(27.0, 27.0)
                .radius(7.0)
                .fill(icon_fill)
                .center()
                .child(rune::icon(icon, 17.0).color(icon_ink).a11y_hidden()),
        )
        .child({
            let mut body = col()
                .key("toast-body")
                .role(if toast.kind == ToastKind::Error {
                    "alert"
                } else {
                    "status"
                })
                .grow(1.0)
                .shrink()
                .min_w(0.0);
            if show_title {
                body = body.child(
                    text(title)
                        .key("toast-title")
                        .font(TextStyle {
                            size: theme.scaled(11.5),
                            weight: 650.0,
                            line_height: theme.scaled(15.525),
                            ..kit.ty.small_medium
                        })
                        .color(theme.text)
                        .truncate(),
                );
            }
            if !detail.is_empty() {
                body = body.child(
                    text(detail)
                        .key("toast-message")
                        .font(TextStyle {
                            size: theme.scaled(11.0),
                            line_height: theme.scaled(14.85),
                            ..kit.ty.small
                        })
                        .color(theme.text_secondary)
                        .wrap(),
                );
            }
            body
        })
        .child(actions)
        .child(dismiss);
    if !theme.is_dark {
        panel = panel.box_shadow(Shadow {
            spread: 0.5,
            color: Color::BLACK.alpha(0.04),
            ..Shadow::default()
        });
    }
    panel
        .on_hover_change(move |s: &mut AppState, hovered, _tx| {
            s.set_toast_hover_pause(id, hovered);
        })
        .on_focus_within_change(move |s: &mut AppState, focused, _tx| {
            s.set_toast_focus_pause(id, focused);
        })
}

fn disconnect_dialog(account_id: &str, state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let Some(account) = state
        .accounts
        .iter()
        .find(|account| account.id == account_id)
    else {
        return col().key("disconnect-account-missing");
    };
    let email = state.display_text(&account.email, None);
    let message = format!(
        "Disconnect {email}? This permanently deletes its local drafts, including messages that may already have been sent, and removes its local mail cache. Your provider mailbox stays intact."
    );
    let remove_id = account_id.to_string();
    let body = col()
        .key("disconnect-dialog-content")
        .w_full()
        .gap(16.0)
        .child(
            text(message)
                .key("disconnect-dialog-message")
                .font(kit.ty.ui)
                .color(theme.text)
                .wrap(),
        )
        .child(
            form_actions_row("disconnect-dialog-actions", theme)
                .child(form_text_button(
                    "Cancel",
                    "cancel-disconnect-account",
                    kit,
                    ButtonVariant::Neutral,
                    close_dialog,
                ))
                .child(form_text_button(
                    "OK",
                    "confirm-disconnect-account",
                    kit,
                    ButtonVariant::Neutral,
                    move |s: &mut AppState| {
                        s.perform_scoped_with_copy(
                            crate::state::ActionScope::Account(remove_id.clone()),
                            BackendCommand::RemoveAccount(remove_id.clone()),
                            "Account disconnected.",
                        );
                        close_dialog(s);
                    },
                )),
        );
    dialog_frame(
        "disconnect-dialog",
        "Disconnect account",
        460.0,
        theme,
        kit,
        body,
    )
}

fn gmail_labels_dialog(mail_id: &str, state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let Some(mail) = state.messages.iter().find(|mail| mail.id == mail_id) else {
        return dialog_frame(
            "gmail-labels-dialog",
            "Gmail labels",
            540.0,
            theme,
            kit,
            col().child(
                text("This email is no longer cached.")
                    .font(kit.ty.text_small)
                    .color(theme.text_secondary),
            ),
        );
    };
    let custom: Vec<_> = state
        .labels
        .iter()
        .filter(|label| {
            label.account_id == mail.account_id
                && label.label_type == emc2_core::GmailLabelType::User
        })
        .collect();
    GMAIL_LABEL_SELECTIONS.with(|selections| {
        selections
            .borrow_mut()
            .entry(mail_id.to_string())
            .or_insert_with(|| {
                mail.label_ids
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .filter(|id| custom.iter().any(|label| label.id == **id))
                    .cloned()
                    .collect()
            });
    });
    let mut list = col().key("gmail-labels-list").w_full().gap(4.0);
    if custom.is_empty() {
        list = list.child(
            text("No custom labels are cached for this Gmail account. Sync the account first.")
                .font(kit.ty.text_small)
                .color(theme.text_secondary),
        );
    } else {
        for label in custom {
            let label_id = label.id.clone();
            let mail_key = mail_id.to_string();
            let checked = GMAIL_LABEL_SELECTIONS.with(|selections| {
                selections
                    .borrow()
                    .get(&mail_key)
                    .is_some_and(|ids| ids.contains(&label_id))
            });
            let toggle_id = label.id.clone();
            let toggle_mail = mail_id.to_string();
            list = list.child(
                row()
                    .key(format!("gmail-label-row-{}", label.id))
                    .w_full()
                    .child(
                        Checkbox::new(checked)
                            .label(state.display_text(&label.name, Some(mail)))
                            .on_toggle(move |_s: &mut AppState| {
                                GMAIL_LABEL_SELECTIONS.with(|selections| {
                                    let mut selections = selections.borrow_mut();
                                    let ids = selections.entry(toggle_mail.clone()).or_default();
                                    if ids.contains(&toggle_id) {
                                        ids.retain(|id| id != &toggle_id);
                                    } else {
                                        ids.push(toggle_id.clone());
                                        ids.sort();
                                    }
                                });
                            })
                            .build(kit)
                            .key(format!("gmail-label-{}", label_id)),
                    ),
            );
        }
    }
    let save_mail_id = mail_id.to_string();
    let body = col().w_full().gap(14.0).child(list).child(
        row()
            .w_full()
            .center_y()
            .child(rune::spacer())
            .child(form_text_button(
                "Save labels",
                "save-gmail-labels",
                kit,
                ButtonVariant::Neutral,
                move |s: &mut AppState| {
                    let selected = GMAIL_LABEL_SELECTIONS
                        .with(|selections| selections.borrow().get(&save_mail_id).cloned())
                        .unwrap_or_default();
                    if let Some(index) = s.messages.iter().position(|mail| mail.id == save_mail_id)
                    {
                        let mut saved = s.messages[index].clone();
                        saved.label_ids = Some(selected);
                        s.mail_mutations
                            .insert((saved.id.clone(), saved.account_id.clone()));
                        s.pending_commands.push(BackendCommand::SaveMail(saved));
                    }
                    close_dialog(s);
                },
            )),
    );
    dialog_frame(
        "gmail-labels-dialog",
        "Gmail labels",
        540.0,
        theme,
        kit,
        body,
    )
}

fn submit_saved_view_edit(s: &mut AppState) {
    let Some(edit) = s.saved_view_edit.clone() else {
        return;
    };
    match edit.kind {
        SavedViewEditKind::Create => {
            let name = s.saved_view_name_edit.text.trim().to_string();
            if !emc2_core::valid_saved_view_name(&name) {
                return;
            }
            if let Some(definition) = edit.definition {
                s.pending_commands
                    .push(BackendCommand::CreateSavedView { name, definition });
                close_dialog(s);
            }
        }
        SavedViewEditKind::Rename => {
            let name = s.saved_view_name_edit.text.trim().to_string();
            if !emc2_core::valid_saved_view_name(&name) {
                return;
            }
            if let Some(id) = edit.view_id {
                s.pending_commands.push(BackendCommand::RenameSavedView {
                    id,
                    name,
                    revision: edit.revision,
                });
                close_dialog(s);
            }
        }
        SavedViewEditKind::Delete => {
            if let Some(id) = edit.view_id {
                s.pending_commands.push(BackendCommand::DeleteSavedView {
                    id,
                    revision: edit.revision,
                });
                close_dialog(s);
            }
        }
    }
}

fn saved_view_dialog(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let Some(edit) = &state.saved_view_edit else {
        return el().key("saved-view-editor-missing").h(0.0).a11y_hidden();
    };
    let (title, submit_label) = match edit.kind {
        SavedViewEditKind::Create => ("Save view", "Save"),
        SavedViewEditKind::Rename => ("Rename saved view", "Save"),
        SavedViewEditKind::Delete => ("Delete saved view", "Delete view"),
    };
    let deleting = edit.kind == SavedViewEditKind::Delete;
    let valid = deleting || emc2_core::valid_saved_view_name(&state.saved_view_name_edit.text);
    let mut input = TextInput::new(&state.saved_view_name_edit)
        .width(None)
        .label("View name")
        .placeholder("View name")
        .on_edit(|s: &mut AppState| &mut s.saved_view_name_edit)
        .on_submit(|s: &mut AppState, _| submit_saved_view_edit(s));
    if state.privacy_mode {
        input = input.secure().revealed(false);
    }
    let mut body = col().key("saved-view-editor-body").w_full().gap(16.0);
    if deleting {
        body = body.child(
            text("Delete this saved view? Cached mail and drafts stay on this device.")
                .font(TextStyle {
                    size: theme.scaled(12.0),
                    line_height: theme.scaled(20.4),
                    ..kit.ty.text_xsmall
                })
                .color(theme.text_secondary)
                .wrap(),
        );
    } else {
        body = body.child(input.build(kit).key("saved-view-name-input"));
    }
    body = body.child(
        form_actions_row("saved-view-actions", theme)
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::Neutral)
                    .control_size(ControlSize::Regular)
                    .on_press(close_dialog)
                    .build(kit)
                    .key("saved-view-cancel")
                    .h(38.0)
                    .px(14.0)
                    .radius(RADIUS_CONTROL),
            )
            .child(
                Button::new(submit_label)
                    .variant(if deleting {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Neutral
                    })
                    .control_size(ControlSize::Regular)
                    .disabled(!valid)
                    .on_press(submit_saved_view_edit)
                    .build(kit)
                    .key("saved-view-submit")
                    .h(38.0)
                    .px(14.0)
                    .radius(RADIUS_CONTROL),
            ),
    );
    dialog_frame("saved-view-dialog", title, 540.0, theme, kit, body)
}

fn delete_contact_dialog(contact_id: &str, theme: &Emc2Theme, kit: &Kit) -> El {
    let id = contact_id.to_string();
    dialog_frame(
        "delete-contact-dialog",
        "Delete contact",
        400.0,
        theme,
        kit,
        col()
            .key("delete-contact-body")
            .w_full()
            .gap(12.0)
            .child(
                text("Delete this contact from this device?")
                    .font(kit.ty.ui)
                    .color(theme.text_secondary)
                    .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .justify_end()
                    .gap(8.0)
                    .child(
                        Button::new("Cancel")
                            .variant(ButtonVariant::Outline)
                            .control_size(ControlSize::Regular)
                            .on_press(close_dialog)
                            .build(kit)
                            .key("cancel-delete-contact"),
                    )
                    .child(
                        Button::new("Delete")
                            .variant(ButtonVariant::Danger)
                            .control_size(ControlSize::Regular)
                            .on_press(move |s: &mut AppState| {
                                s.pending_commands
                                    .push(BackendCommand::DeleteContact(id.clone()));
                                close_dialog(s);
                            })
                            .build(kit)
                            .key("confirm-delete-contact"),
                    ),
            ),
    )
}

fn close_close_confirmation(s: &mut AppState) {
    s.close_confirmation_open = false;
}

fn close_confirmation_dialog(theme: &Emc2Theme, kit: &Kit) -> El {
    let body = col()
        .key("close-confirmation-body")
        .w_full()
        .gap(12.0)
        .child(
            text("Unsaved draft or event changes are still being preserved. Closing now can lose work that has not finished saving.")
                .font(kit.ty.ui_medium)
                .color(theme.text_secondary)
                .wrap(),
        )
        .child(
            row()
                .key("close-confirmation-actions")
                .w_full()
                .justify_end()
                .gap(8.0)
                .child(
                    Button::new("Keep editing")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(close_close_confirmation)
                        .build(kit)
                        .key("close-confirmation-stay"),
                )
                .child(
                    Button::new("Close anyway")
                        .variant(ButtonVariant::Danger)
                        .control_size(ControlSize::Regular)
                        .on_press_tx(|s: &mut AppState, tx: &mut rune::Tx| {
                            s.close_confirmation_open = false;
                            tx.close_window();
                        })
                        .build(kit)
                        .key("close-confirmation-close"),
                ),
        );
    dialog_frame_with_close(
        "close-confirmation-dialog",
        "Close Emc²?",
        430.0,
        theme,
        kit,
        close_close_confirmation,
        body,
    )
}

pub fn view_overlays(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    viewport_size: (f32, f32),
) -> Vec<El> {
    DIALOG_VIEWPORT.with(|viewport| viewport.set(viewport_size));
    let mut overlays = Vec::new();
    if let Some(composer) = compose::view_composer_overlay(state, theme, kit, viewport_size) {
        overlays.push(composer);
    }
    if let Some(dialog) = &state.dialog {
        let mut dialog_layer = Vec::new();
        let element = match dialog {
            DialogKind::CommandPalette => command_palette(state, theme, kit, viewport_size),
            DialogKind::Snooze(mail_id) => snooze_dialog(mail_id, state, theme, kit, viewport_size),
            DialogKind::BulkSnooze(keys) => bulk_snooze_dialog(keys, state, theme, kit),
            DialogKind::BulkTrash(keys) => bulk_trash_dialog(keys, state, theme, kit),
            DialogKind::Teach => teach_dialog(state, theme, kit, &mut dialog_layer),
            DialogKind::ConnectAccount => connect_dialog(state, theme, kit, &mut dialog_layer),
            DialogKind::CalendarEventEditor => {
                calendar_event_dialog(state, theme, kit, &mut dialog_layer)
            }
            DialogKind::DisconnectAccount(account_id) => {
                disconnect_dialog(account_id, state, theme, kit)
            }
            DialogKind::Shortcuts => shortcuts_dialog(theme, kit),
            DialogKind::UnsubscribeReview(mail_id) => {
                unsubscribe_dialog(mail_id, state, theme, kit)
            }
            DialogKind::ReaderMoreMenu(mail_id) => {
                reader_more_menu(mail_id, state, theme, kit, viewport_size)
            }
            DialogKind::GmailLabels(mail_id) => gmail_labels_dialog(mail_id, state, theme, kit),
            DialogKind::SavedViewEditor => saved_view_dialog(state, theme, kit),
            DialogKind::DeleteContact(contact_id) => delete_contact_dialog(contact_id, theme, kit),
        };
        overlays.push(element);
        overlays.extend(dialog_layer);
    }
    if let Some(picker) = crate::datetime_picker::view(state, theme, kit) {
        overlays.push(picker);
    }
    if state.close_confirmation_open {
        overlays.push(close_confirmation_dialog(theme, kit));
    }
    if !state.toasts.is_empty() {
        overlays.push(toast_stack(state, theme, kit));
    }
    overlays
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::BulkMailAction;
    use rune::{Cx, Env, Key, KeyEvent, Mods, Runtime, el};

    fn overlays_view(s: &AppState, _: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&s.theme, false);
        let kit = theme.to_kit();
        rune_kit::root(
            el().key("base"),
            view_overlays(s, &theme, &kit, (1100.0, 800.0)),
        )
    }

    fn runtime_unsettled(state: AppState) -> Runtime<AppState> {
        let mut rt = Runtime::new(state, overlays_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    fn runtime(state: AppState) -> Runtime<AppState> {
        let mut rt = runtime_unsettled(state);
        rt.settle_all();
        rt.frame(0.0);
        rt
    }

    fn click<S: 'static>(rt: &mut Runtime<S>, key: &str) {
        rt.settle_all();
        rt.frame(0.0);
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    fn has_key(rt: &Runtime<AppState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|element| element.key.as_deref() == Some(key) && !element.exiting)
    }

    #[test]
    fn teach_fields_enforce_the_original_character_limits() {
        let mut edit = rune::TextEdit::new("x".repeat(305));
        edit.anchor = edit.text.len();
        edit.focus = edit.text.len();
        truncate_edit_chars(&mut edit, 300);
        assert_eq!(edit.text.chars().count(), 300);
        assert_eq!(edit.focus, edit.text.len());
        let mut edit = rune::TextEdit::new("x".repeat(505));
        truncate_edit_chars(&mut edit, 500);
        assert_eq!(edit.text.chars().count(), 500);
    }

    #[test]
    fn teach_action_can_open_while_the_message_is_mutating() {
        let mut state = AppState::demo();
        let mail = state.messages[0].clone();
        state
            .mail_mutations
            .insert((mail.id.clone(), mail.account_id.clone()));
        assert_eq!(
            action_disabled(&state, Some(&mail), MailActionKind::Teach),
            None
        );
    }

    #[test]
    fn bulk_trash_dialog_confirms_exact_batch_action() {
        let mut state = AppState::demo();
        let id = state.messages[0].id.clone();
        state.open_bulk_trash_dialog(vec![id]);
        let mut rt = runtime(state);
        assert!(has_key(&rt, "bulk-trash-dialog"));
        assert!(has_key(&rt, "bulk-trash-cancel"));
        assert!(has_key(&rt, "bulk-trash-confirm"));
        click(&mut rt, "bulk-trash-confirm");
        assert_eq!(rt.state.dialog, None);
        assert!(rt.state.bulk_mail_batch_pending());
        assert_eq!(
            rt.state
                .pending_commands
                .iter()
                .filter(|command| {
                    matches!(
                        command,
                        BackendCommand::SaveMailBulkAction {
                            action: BulkMailAction::Trash,
                            ..
                        }
                    )
                })
                .count(),
            1
        );
    }

    #[test]
    fn bulk_snooze_dialog_validates_then_submits_one_datetime() {
        let mut state = AppState::demo();
        let id = state.messages[0].id.clone();
        state.open_bulk_snooze_dialog(vec![id]);
        let mut rt = runtime(state);
        assert!(has_key(&rt, "bulk-snooze-dialog"));
        assert!(rt.state.bulk_snooze_edit.focused);
        click(&mut rt, "bulk-snooze-submit");
        assert!(matches!(rt.state.dialog, Some(DialogKind::BulkSnooze(_))));
        assert_eq!(
            rt.state.bulk_snooze_error.as_deref(),
            Some("Choose a future time within the next year.")
        );
        assert!(rt.state.bulk_mail_batch.is_none());

        let until = rt.state.now_ms() + 2 * 60 * 60 * 1000;
        rt.state
            .bulk_snooze_edit
            .replace_text(format_local_datetime_input(until));
        click(&mut rt, "bulk-snooze-submit");
        assert_eq!(rt.state.dialog, None);
        assert!(rt.state.bulk_mail_batch_pending());
        assert_eq!(
            rt.state.messages[0].snoozed_until, None,
            "bulk snooze is not optimistic"
        );
        rt.state.finish_demo_mail_mutations();
        assert_eq!(rt.state.messages[0].snoozed_until, Some(until));
    }

    #[test]
    fn dialog_entrance_uses_the_original_multistop_spring_keyframes() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::Shortcuts);
        let mut rt = runtime_unsettled(state);
        fn panel(rt: &Runtime<AppState>) -> Option<(f32, f32, f32)> {
            rt.elements()
                .iter()
                .find(|element| element.key.as_deref() == Some("shortcuts-dialog"))
                .map(|element| (element.opacity, element.scale, element.rect[1]))
        }
        let (initial_opacity, initial_scale, initial_y) = panel(&rt).expect("dialog panel");
        assert!(initial_opacity < 0.01);
        assert!((initial_scale - 0.98).abs() < 0.001);

        rt.frame(0.01008);
        let (opacity, scale, _) = panel(&rt).expect("dialog panel");
        assert!((opacity - 0.06).abs() < 0.015);
        assert!((scale - 0.9812).abs() < 0.002);

        rt.frame(0.11466);
        let (opacity, scale, overshoot_y) = panel(&rt).expect("dialog panel");
        assert!((opacity - 1.0).abs() < 0.001);
        assert!(scale > 1.0);
        assert!(overshoot_y < initial_y - 8.0 + 0.2);

        rt.frame(0.3);
        let (_, settled_scale, _) = panel(&rt).expect("dialog panel");
        assert!((settled_scale - 1.0).abs() < 0.001);
    }

    #[test]
    fn gmail_labels_dialog_toggles_and_saves_custom_labels() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::GmailLabels("work-002".into()));
        let mut rt = runtime(state);
        assert!(has_key(&rt, "gmail-labels-dialog"));
        assert!(has_key(&rt, "gmail-label-label-clients"));
        click(&mut rt, "gmail-label-label-clients");
        click(&mut rt, "save-gmail-labels");
        assert!(rt.state.dialog.is_none());
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SaveMail(mail)
                if mail.id == "work-002"
                    && mail.label_ids.as_deref() == Some(&["label-clients".to_string()])
        )));
        assert!(rt.state.mail_mutation_busy("work-002"));
    }

    #[test]
    fn saved_view_create_dialog_queues_exact_definition() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.search_applied = "is:unread".into();
        state.search_edit.replace_text("is:unread");
        state.account_filter = Some("acct-work".into());
        state.read_filter = emc2_core::ReadFilter::Unread;
        state.relevance_filter = crate::state::RelevanceFilter::High;
        state.mail_sort = crate::state::MailSort::Oldest;
        state.open_saved_view_create();
        let mut rt = runtime(state);
        assert!(has_key(&rt, "saved-view-dialog"));
        assert!(has_key(&rt, "saved-view-name-input"));

        rt.update(|state, _| {
            state.saved_view_name_edit.replace_text("Client unread");
        });
        rt.frame(0.0);
        click(&mut rt, "saved-view-submit");
        assert!(rt.state.dialog.is_none());
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::CreateSavedView { name, definition }
                if name == "Client unread"
                    && definition.query == "is:unread"
                    && definition.account_filter == "acct-work"
                    && definition.label_filter == "all"
                    && definition.read_filter == emc2_core::ReadFilter::Unread
                    && definition.relevance_filter == emc2_core::RelevanceFilter::Three
                    && definition.sort == emc2_core::SavedViewSort::Oldest
        )));
    }

    #[test]
    fn saved_view_rename_and_delete_queue_revisioned_commands() {
        let mut state = AppState::demo();
        let view_id = state.saved_views[0].id.clone();
        let revision = state.saved_views[0].revision;
        state.open_saved_view_rename(&view_id);
        let mut rt = runtime(state);
        rt.update(|state, _| {
            state.saved_view_name_edit.replace_text("Renamed view");
        });
        rt.frame(0.0);
        click(&mut rt, "saved-view-submit");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::RenameSavedView { id, name, revision: expected }
                if id == &view_id && name == "Renamed view" && *expected == revision
        )));

        rt.update(|state, _| {
            state.pending_commands.clear();
            state.open_saved_view_delete(&view_id);
        });
        rt.frame(0.0);
        assert!(has_key(&rt, "saved-view-dialog"));
        click(&mut rt, "saved-view-submit");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::DeleteSavedView { id, revision: expected }
                if id == &view_id && *expected == revision
        )));
    }

    #[test]
    fn command_palette_offers_saved_view_crud_without_private_names() {
        let mut state = AppState::demo();
        state.privacy_mode = true;
        state.dialog = Some(DialogKind::CommandPalette);
        let rt = runtime(state);
        assert!(has_key(&rt, "command-save-view"));
        for view in &rt.state.saved_views {
            assert!(has_key(&rt, &format!("command-saved-open-{}", view.id)));
            assert!(has_key(&rt, &format!("command-saved-rename-{}", view.id)));
            assert!(has_key(&rt, &format!("command-saved-delete-{}", view.id)));
        }
    }

    #[test]
    fn delete_contact_dialog_confirms_with_revisionless_delete_command() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::DeleteContact("ct-1".into()));
        let mut rt = runtime(state);
        assert!(has_key(&rt, "delete-contact-dialog"));
        click(&mut rt, "confirm-delete-contact");
        assert!(rt.state.dialog.is_none());
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::DeleteContact(id) if id == "ct-1"
        )));
    }

    #[test]
    fn disconnect_dialog_confirms_without_optimistic_removal() {
        let mut state = AppState::demo();
        let id = state.accounts[0].id.clone();
        state.dialog = Some(DialogKind::DisconnectAccount(id.clone()));
        let mut rt = runtime(state);
        assert!(has_key(&rt, "disconnect-dialog"));
        assert!(has_key(&rt, "disconnect-dialog-message"));
        click(&mut rt, "confirm-disconnect-account");
        assert!(rt.state.accounts.iter().any(|account| account.id == id));
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::RemoveAccount(command_id) if command_id == &id
        )));
        assert!(rt.state.dialog.is_none());
    }

    fn overflow_test_toast(id: u64) -> crate::state::AppToast {
        crate::state::AppToast {
            id,
            message: format!("Toast {id}"),
            kind: ToastKind::Info,
            undo_action: None,
            mail_id: None,
            created_ms: 0,
            duration_ms: 0,
        }
    }

    #[test]
    fn toast_overflow_hides_older_notices_and_expands_or_dismisses_all() {
        let mut state = AppState::demo();
        state.toasts = (1..=5).map(overflow_test_toast).collect();
        let mut rt = runtime(state);
        assert!(!has_key(&rt, "toast-1"));
        assert!(!has_key(&rt, "toast-2"));
        assert!(has_key(&rt, "toast-3"));
        assert!(has_key(&rt, "toast-4"));
        assert!(has_key(&rt, "toast-5"));
        assert!(has_key(&rt, "toast-overflow-bar"));

        click(&mut rt, "toast-overflow-expand");
        assert!(rt.state.toast_overflow_expanded);
        assert!(has_key(&rt, "toast-1"));
        assert!(has_key(&rt, "toast-2"));
        click(&mut rt, "toast-overflow-dismiss-all");
        assert!(rt.state.toasts.is_empty());
        assert!(!rt.state.toast_overflow_expanded);
    }

    #[test]
    fn error_toasts_stay_visible_when_overflow_is_collapsed() {
        let mut state = AppState::demo();
        state.toasts = (1..=5).map(overflow_test_toast).collect();
        state.toasts[0].kind = ToastKind::Error;
        let rt = runtime(state);
        assert!(has_key(&rt, "toast-1"));
        assert!(!has_key(&rt, "toast-2"));
        assert!(has_key(&rt, "toast-overflow-bar"));
    }

    #[test]
    fn command_palette_opens_without_dialog_entrance_animation() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::CommandPalette);
        let rt = runtime_unsettled(state);
        let (scale, rect, target) = rt
            .elements()
            .iter()
            .find(|element| element.key.as_deref() == Some("command-palette"))
            .map(|element| (element.scale, element.rect, element.target))
            .expect("command palette panel");
        assert_eq!(scale, 1.0);
        assert!((rect[0] - target[0]).abs() < 0.001);
        assert!((rect[1] - target[1]).abs() < 0.001);
        assert!((target[2] - 540.0).abs() < 0.001);
    }

    #[test]
    fn command_palette_renders_filters_and_executes_commands() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::CommandPalette);
        let mut rt = runtime(state);
        assert!(has_key(&rt, "command-palette"));
        assert!(has_key(&rt, "command-inbox"));

        rt.update(|state, _| state.command_palette_edit.replace_text("today"));
        rt.frame(0.0);
        assert!(has_key(&rt, "command-actions"));
        assert!(!has_key(&rt, "command-inbox"));

        click(&mut rt, "command-actions");
        rt.update(|state, _| {
            assert_eq!(state.route, NavRoute::Work(WorkView::Today));
            assert!(state.dialog.is_none());
        });
    }

    #[test]
    fn snooze_dialog_renders_cleanly() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.dialog = Some(DialogKind::Snooze(mail_id));
        let rt = runtime(state);
        assert!(has_key(&rt, "snooze-dialog"));
        assert!(has_key(&rt, "snooze-preset-In-one-hour"));
        assert!(has_key(&rt, "snooze-preset-Tomorrow-morning"));
        assert!(has_key(&rt, "snooze-preset-In-one-week"));
        assert!(has_key(&rt, "snooze-custom-toggle"));
    }

    #[test]
    fn active_snooze_menu_keeps_presets_return_action_and_open_custom_form() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        let until = state.now_ms() + 3_600_000;
        state.messages[0].snoozed_until = Some(until);
        state.dialog = Some(DialogKind::Snooze(mail_id));
        let rt = runtime(state);
        for key in [
            "snooze-preset-In-one-hour",
            "snooze-preset-Tomorrow-morning",
            "snooze-preset-In-one-week",
            "snooze-return-inbox",
            "snooze-custom-toggle",
            "snooze-custom-form",
            "snooze-custom-input",
        ] {
            assert!(has_key(&rt, key), "missing {key}");
        }
    }

    #[test]
    fn teach_dialog_renders_cleanly() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.open_teach_dialog(&mail_id);
        let rt = runtime(state);
        assert!(has_key(&rt, "teach-dialog"));
        assert!(has_key(&rt, "teach-save-rule"));
    }

    #[test]
    fn connect_dialog_renders_cleanly() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::ConnectAccount);
        let rt = runtime(state);
        assert!(has_key(&rt, "connect-dialog"));
        assert!(has_key(&rt, "connect-choice-gmail-oauth"));
    }

    #[test]
    fn shortcuts_dialog_renders_cleanly() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::Shortcuts);
        let rt = runtime(state);
        assert!(has_key(&rt, "shortcuts-dialog"));
    }

    #[test]
    fn toast_undo_button_defers_restore_until_cancel_confirmation() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer opens");
            compose.to.replace_text("maya.chen@example.org");
            compose.subject.replace_text("Toast undo subject");
            compose.body.replace_text("Toast undo body");
        }
        state.send_current_compose(None);
        assert!(state.finish_demo_pending_sends());
        let toast = state
            .toasts
            .last()
            .expect("send creates undo toast")
            .clone();
        let undo_key = format!("toast-undo-{}", toast.id);

        let mut rt = runtime(state);
        assert!(has_key(&rt, &undo_key));
        click(&mut rt, &undo_key);

        rt.update(|state, _| {
            assert!(
                state.compose.is_none(),
                "undo waits for OutboxCancelFinished before restoring a composer"
            );
            let outbox_id = state.outbox.last().expect("outbox entry").id.clone();
            let saved_draft = state
                .pending_commands
                .iter()
                .find_map(|command| match command {
                    BackendCommand::SaveDraft(draft) if draft.subject == "Toast undo subject" => {
                        Some(draft.clone())
                    }
                    _ => None,
                })
                .expect("send saved the exact draft first");
            assert!(
                state
                    .apply_outbox_cancel_result(&outbox_id, &outbox_id, Ok(saved_draft))
                    .is_ok()
            );
            let compose = state
                .compose
                .as_ref()
                .expect("confirmed cancellation restores composer draft");
            assert_eq!(compose.subject.text, "Toast undo subject");
            assert_eq!(compose.body.text, "Toast undo body");
            assert_eq!(compose.to.text, "maya.chen@example.org");
            assert!(
                state
                    .drafts
                    .iter()
                    .any(|draft| draft.subject == "Toast undo subject")
            );
        });
    }

    #[test]
    fn connect_button_queues_backend_command_and_waits_for_validation() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::ConnectAccount);
        state.connect_form.provider = Provider::Gmail;
        state
            .connect_form
            .email
            .replace_text("new.person@example.org");
        state.connect_form.name.replace_text("New Person");
        let account_count = state.accounts.len();
        let mut rt = runtime(state);

        click(&mut rt, "connect-choice-gmail-oauth");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        rt.update(|state, _| {
            state
                .connect_form
                .email
                .replace_text("new.person@example.org");
            state.connect_form.name.replace_text("New Person");
        });
        rt.frame(0.0);
        click(&mut rt, "connect-submit");
        click(&mut rt, "connect-submit");
        rt.update(|state, _| {
            assert_eq!(state.accounts.len(), account_count);
            assert!(state.connect_form.pending);
            assert_eq!(state.dialog, Some(DialogKind::ConnectAccount));
            let connect_commands = state
                .pending_commands
                .iter()
                .filter(|command| {
                    matches!(
                        command,
                        BackendCommand::ConnectAccount { provider: Provider::Gmail, email, .. }
                            if email == "new.person@example.org"
                    )
                })
                .count();
            assert_eq!(connect_commands, 1);
        });
    }

    #[test]
    fn pending_gmail_connect_cancel_queues_oauth_cancellation() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::ConnectAccount);
        let mut rt = runtime(state);
        click(&mut rt, "connect-choice-gmail-oauth");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        rt.update(|state, _| {
            state.connect_form.pending = true;
        });
        rt.frame(0.0);

        click(&mut rt, "connect-cancel");

        rt.update(|state, _| {
            assert!(
                state
                    .pending_commands
                    .iter()
                    .any(|command| matches!(command, BackendCommand::CancelGmailOAuth))
            );
            assert_eq!(
                state.status_note.as_deref(),
                Some("Cancelling Google sign-in…")
            );
            assert_eq!(state.dialog, Some(DialogKind::ConnectAccount));
        });
    }

    #[test]
    fn unsubscribe_mailto_confirmation_prepares_unsent_draft() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.messages[0].unsubscribe = Some(Unsubscribe::Mailto {
            address: "unsubscribe@example.org".into(),
            subject: "Unsubscribe".into(),
            body: "Please unsubscribe me".into(),
        });
        state.dialog = Some(DialogKind::UnsubscribeReview(mail_id));
        let outbox_count = state.outbox.len();
        let mut rt = runtime(state);
        assert!(has_key(&rt, "unsubscribe-dialog"));

        click(&mut rt, "unsubscribe-confirm");
        rt.update(|state, _| {
            let compose = state.compose.as_ref().expect("mailto creates a draft");
            assert_eq!(compose.to.text, "unsubscribe@example.org");
            assert_eq!(compose.subject.text, "Unsubscribe");
            assert_eq!(compose.body.text, "Please unsubscribe me");
            assert_eq!(state.outbox.len(), outbox_count);
            assert!(
                !state
                    .pending_commands
                    .iter()
                    .any(|command| matches!(command, BackendCommand::SendMail { .. }))
            );
        });
    }

    #[test]
    fn command_palette_enter_executes_first_filtered_command() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::CommandPalette);
        state.command_palette_edit.replace_text("today");
        let mut rt = runtime(state);
        click(&mut rt, "command-palette-search");

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(0.0);

        rt.update(|state, _| {
            assert_eq!(state.route, NavRoute::Work(WorkView::Today));
            assert!(state.dialog.is_none());
        });
    }
    #[test]
    fn busy_trash_confirmation_uses_progress_label_and_disables_cancel() {
        let mut state = AppState::demo();
        let mail = state.messages[0].clone();
        state
            .mail_mutations
            .insert((mail.id.clone(), mail.account_id.clone()));
        state.dialog = Some(DialogKind::ReaderMoreMenu(format!(
            "{}\u{1f}trash-confirm",
            mail.id
        )));
        let rt = runtime(state);
        let elements = rt.elements();
        let confirm = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("trash-confirm"))
            .expect("trash confirm");
        assert_eq!(confirm.label.as_deref(), Some("Moving to Trash…"));
        assert!(!confirm.focusable);
        let cancel = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("trash-cancel"))
            .expect("trash cancel");
        assert!(!cancel.focusable);
    }

    #[test]
    fn trash_confirmation_requires_confirm_and_cancel_preserves_mail() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.dialog = Some(DialogKind::ReaderMoreMenu(format!(
            "{mail_id}\u{1f}trash-confirm"
        )));
        let mut rt = runtime(state);
        assert!(has_key(&rt, "trash-confirmation-dialog"));
        click(&mut rt, "trash-cancel");
        rt.update(|state, _| {
            assert!(state.dialog.is_none());
            assert!(state.messages.iter().any(|mail| mail.id == mail_id));
        });
        rt.update(|state, _| {
            state.dialog = Some(DialogKind::ReaderMoreMenu(format!(
                "{mail_id}\u{1f}trash-confirm"
            )));
        });
        rt.frame(0.0);
        click(&mut rt, "trash-confirm");
        rt.update(|state, _| {
            let mail = state
                .messages
                .iter()
                .find(|mail| mail.id == mail_id)
                .expect("mail remains visible locally");
            assert!(!mail.archived, "trash is not optimistic");
            assert!(state.mail_mutations.iter().any(|(id, _)| id == &mail_id));
            state.finish_demo_mail_mutations();
            assert!(
                !state.messages.iter().any(|mail| mail.id == mail_id),
                "a confirmed trash removes the cached row"
            );
            assert!(
                state
                    .toasts
                    .iter()
                    .any(|toast| toast.message == "Email moved to Trash.")
            );
        });
    }

    #[test]
    fn reader_more_menu_contains_canonical_inventory_and_reasons() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.dialog = Some(DialogKind::ReaderMoreMenu(mail_id));
        let rt = runtime(state);
        for key in [
            "menu-open",
            "menu-read",
            "menu-unread",
            "menu-inbox",
            "menu-pin",
            "menu-reply",
            "menu-reply-all",
            "menu-forward-mail",
            "menu-archive",
            "menu-handle",
            "menu-snooze",
            "menu-trash",
            "menu-track",
            "menu-meeting",
            "menu-teach",
        ] {
            assert!(has_key(&rt, key), "missing {key}");
        }
    }

    #[test]
    fn reader_overflow_contains_only_secondary_actions_and_dark_paper_toggle() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.dialog = Some(DialogKind::ReaderMoreMenu(format!(
            "{mail_id}\u{1f}overflow"
        )));
        let rt = runtime(state);
        for key in [
            "menu-read",
            "menu-unread",
            "menu-pin",
            "menu-track",
            "menu-meeting",
            "menu-paper",
        ] {
            assert!(has_key(&rt, key), "missing {key}");
        }
        for key in ["menu-open", "menu-reply", "menu-archive", "menu-teach"] {
            assert!(!has_key(&rt, key), "unexpected {key}");
        }
    }

    #[test]
    fn reader_overflow_action_closes_after_applying_pin() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.dialog = Some(DialogKind::ReaderMoreMenu(format!(
            "{mail_id}\u{1f}overflow"
        )));
        let mut rt = runtime(state);
        click(&mut rt, "menu-pin");
        assert!(rt.state.dialog.is_none());
        rt.state.finish_demo_mail_mutations();
        assert_eq!(
            rt.state
                .messages
                .iter()
                .find(|mail| mail.id == mail_id)
                .and_then(|mail| mail.pinned),
            Some(true)
        );
    }

    #[test]
    fn reader_overflow_paper_toggle_closes_and_is_dark_scheme_only() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.dialog = Some(DialogKind::ReaderMoreMenu(format!(
            "{mail_id}\u{1f}overflow"
        )));
        let mut rt = runtime(state);
        click(&mut rt, "menu-paper");
        assert!(rt.state.dialog.is_none());
        assert_eq!(rt.state.reader_paper_for.as_deref(), Some(mail_id.as_str()));

        let mut state = AppState::demo();
        state.theme.appearance = AppearanceMode::Light;
        state.dialog = Some(DialogKind::ReaderMoreMenu(format!(
            "{mail_id}\u{1f}overflow"
        )));
        let rt = runtime(state);
        assert!(!has_key(&rt, "menu-paper"));
    }

    #[test]
    fn context_menu_meeting_action_replaces_menu_without_closing_event_editor() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.open_reader_menu(
            &mail_id,
            MenuAnchor::Pointer {
                x: 120.0,
                y: 120.0,
                return_key: "mail-row-test".into(),
            },
        );
        let mut rt = runtime(state);
        click(&mut rt, "menu-meeting");
        assert!(matches!(
            rt.state.dialog,
            Some(DialogKind::CalendarEventEditor)
        ));
        assert!(rt.state.menu_anchor.is_none());
        assert!(rt.state.menu_focus_key.is_none());
    }

    #[test]
    fn palette_rank_prefers_exact_then_alias_then_substring() {
        let mut command = PaletteCommand::new(
            "archive",
            "Archive",
            "Selected email",
            PaletteAction::SyncAll,
        );
        command.aliases = vec!["done"];
        assert_eq!(palette_rank(&command, "archive"), Some(0));
        assert_eq!(palette_rank(&command, "done"), Some(1));
        assert_eq!(palette_rank(&command, "chiv"), Some(2));
        assert_eq!(palette_rank(&command, "missing"), None);
    }

    #[test]
    fn connect_gmail_oauth_command_carries_client_input_not_password() {
        let mut state = AppState::demo();
        state.connect_form.provider = Provider::Gmail;
        state
            .connect_form
            .oauth_client_id
            .replace_text("client.apps.googleusercontent.com");
        state
            .connect_form
            .oauth_client_secret
            .replace_text("client-secret");

        connect_account(&mut state);

        assert!(state.connect_form.error.is_none());
        let command = state
            .pending_commands
            .iter()
            .find(|command| {
                matches!(
                    command,
                    BackendCommand::ConnectAccount {
                        provider: Provider::Gmail,
                        ..
                    }
                )
            })
            .expect("Gmail connect command queued");
        let BackendCommand::ConnectAccount {
            password, oauth, ..
        } = command
        else {
            unreachable!("filtered to a connect command")
        };
        assert!(password.is_none());
        let oauth = oauth.as_ref().expect("OAuth client input present");
        assert_eq!(
            oauth.client_id.as_deref(),
            Some("client.apps.googleusercontent.com")
        );
        assert_eq!(oauth.client_secret.as_deref(), Some("client-secret"));
    }

    #[test]
    fn connect_form_exposes_exact_help_and_storage_copy() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::ConnectAccount);
        let mut rt = runtime(state);
        rt.update(|state, _| {
            state.connect_form.provider = Provider::GmailImap;
            state.connect_form.form_visible = true;
        });
        rt.frame(0.0);
        assert!(has_key(&rt, "connect-app-password-help"));
        assert!(has_key(&rt, "connect-credential-storage"));
        assert!(has_key(&rt, "connect-password"));
    }

    #[test]
    fn connect_custom_imap_smtp_port_uses_fixed_transport_choices() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::ConnectAccount);
        state.connect_form.provider = Provider::Imap;
        state.connect_form.form_visible = true;
        state.connect_form.smtp_port.replace_text("465");
        let mut rt = runtime(state);
        assert!(has_key(&rt, "connect-smtp-port-trigger"));
        click(&mut rt, "connect-smtp-port-trigger");
        rt.settle_all();
        assert!(rt.state.connect_form.smtp_port_select_open);
        click(&mut rt, "option1");
        rt.settle_all();
        assert_eq!(rt.state.connect_form.smtp_port.text, "587");
        assert!(!rt.state.connect_form.smtp_port_select_open);
    }

    #[test]
    fn connect_custom_imap_command_carries_optional_username() {
        let mut state = AppState::demo();
        state.connect_form.provider = Provider::Imap;
        state.connect_form.email.replace_text("person@example.com");
        state.connect_form.password.replace_text("app-password");
        state.connect_form.username.replace_text("mail-user");
        state
            .connect_form
            .imap_host
            .replace_text("imap.example.com");
        state.connect_form.imap_port.replace_text("993");
        state
            .connect_form
            .smtp_host
            .replace_text("smtp.example.com");
        state.connect_form.smtp_port.replace_text("465");

        connect_account(&mut state);

        assert!(state.connect_form.error.is_none());
        assert!(state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::ConnectAccount {
                provider: Provider::Imap,
                username: Some(username),
                ..
            } if username == "mail-user"
        )));
    }

    #[test]
    fn connect_google_app_password_validation_is_exact_and_normalizes_spaces() {
        let mut state = AppState::demo();
        state.connect_form.provider = Provider::GmailImap;
        state.connect_form.email.replace_text("person@gmail.com");
        state.connect_form.password.replace_text("abcd efgh");
        connect_account(&mut state);
        assert!(
            state
                .connect_form
                .error
                .as_deref()
                .is_some_and(|error| error.contains("16 lowercase letters"))
        );
        assert!(
            !state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::ConnectAccount { .. }))
        );

        state
            .connect_form
            .password
            .replace_text("abcd efgh ijkl mnop");
        connect_account(&mut state);
        assert!(state.connect_form.error.is_none());
        assert!(state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::ConnectAccount { provider: Provider::GmailImap, password: Some(password), .. } if password == "abcdefghijklmnop"
        )));
    }

    #[test]
    fn unsubscribe_privacy_requires_reveal_before_mailto_draft() {
        let mut state = AppState::demo();
        state.privacy_mode = true;
        let mail_id = state.messages[0].id.clone();
        state.messages[0].unsubscribe = Some(Unsubscribe::Mailto {
            address: "unsubscribe@example.org".into(),
            subject: "Unsubscribe".into(),
            body: "Please unsubscribe me".into(),
        });
        state.dialog = Some(DialogKind::UnsubscribeReview(mail_id));
        let mut rt = runtime(state);
        assert!(has_key(&rt, "unsubscribe-reveal-destination"));
        click(&mut rt, "unsubscribe-confirm");
        rt.update(|state, _| assert!(state.compose.is_none()));
        click(&mut rt, "unsubscribe-reveal-destination");
        rt.frame(0.0);
        click(&mut rt, "unsubscribe-confirm");
        rt.update(|state, _| assert!(state.compose.is_some()));
    }

    #[test]
    fn teach_requires_fresh_preview_before_saving_rule() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.open_teach_dialog(&mail_id);
        let rule_count = state.rules.len();
        let mut rt = runtime(state);
        click(&mut rt, "teach-save-rule");
        rt.update(|state, _| assert_eq!(state.rules.len(), rule_count));
        click(&mut rt, "teach-generate-preview");
        rt.frame(0.0);
        assert!(has_key(&rt, "teach-preview-result"));
        rt.update(|state, _| commit_reviewed_teach_rule(state));
        rt.update(|state, _| {
            assert!(state.teach_form.is_none());
            assert_eq!(state.rules.len(), rule_count);
            assert!(state.rules.iter().any(|rule| {
                rule.sender == state.messages[0].address && rule.account_id.is_some()
            }));
        });
    }

    #[test]
    fn custom_snooze_rejects_past_local_time_and_accepts_future_time() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.command_palette_edit.replace_text("2000-01-01T08:00");
        save_custom_snooze(&mut state, &mail_id);
        assert!(state.messages[0].snoozed_until.is_none());
        let future = format_local_datetime_input(state.now_ms() + 2 * 60 * 60 * 1000);
        state.command_palette_edit.replace_text(future);
        save_custom_snooze(&mut state, &mail_id);
        assert!(
            state.messages[0].snoozed_until.is_none(),
            "snooze is not optimistic"
        );
        state.finish_demo_mail_mutations();
        assert!(state.messages[0].snoozed_until.is_some());
    }

    #[test]
    fn custom_snooze_datetime_uses_browser_style_segment_keys() {
        let mut state = AppState::demo();
        let initial = format_local_datetime_input(state.now_ms() + 26 * 60 * 60 * 1000);
        state.command_palette_edit.replace_text(initial.clone());
        state.command_palette_edit.set_caret(9);
        assert!(step_snooze_datetime(&mut state, 1));
        assert_ne!(state.command_palette_edit.text, initial);
        assert_eq!(state.command_palette_edit.focus, 9);
        state.command_palette_edit.set_caret(1);
        assert!(move_snooze_datetime_segment(&mut state, 1));
        assert_eq!(state.command_palette_edit.focus, 5);
        assert!(move_snooze_datetime_segment(&mut state, 1));
        assert_eq!(state.command_palette_edit.focus, 8);
        assert!(move_snooze_datetime_segment(&mut state, 1));
        assert_eq!(state.command_palette_edit.focus, 11);
        assert!(move_snooze_datetime_segment(&mut state, 1));
        assert_eq!(state.command_palette_edit.focus, 14);
        assert!(move_snooze_datetime_segment(&mut state, -1));
        assert_eq!(state.command_palette_edit.focus, 11);
    }

    #[test]
    fn command_palette_arrow_selects_enabled_command_and_disabled_enter_is_noop() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::CommandPalette);
        let original_route = state.route;
        let mut rt = runtime(state);
        click(&mut rt, "command-palette-search");
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::default(),
        });
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        rt.update(|state, _| {
            assert_eq!(state.route, NavRoute::Work(WorkView::Today));
        });

        rt.update(|state, _| {
            state.dialog = Some(DialogKind::CommandPalette);
            state.route = original_route;
            state.command_palette_edit.replace_text("Schedule meeting");
        });
        rt.frame(0.0);
        click(&mut rt, "command-palette-search");
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        rt.update(|state, _| {
            assert_eq!(state.route, original_route);
            assert_eq!(state.dialog, Some(DialogKind::CommandPalette));
        });
    }

    #[test]
    fn event_editor_saves_and_deletes_local_events() {
        let mut state = AppState::demo();
        state.open_new_calendar_event();
        let mut rt = runtime(state);
        assert!(has_key(&rt, "event-dialog"));
        rt.update(|state, _| {
            state
                .calendar_event_form
                .as_mut()
                .expect("form")
                .title
                .replace_text("Synthetic review");
        });
        rt.frame(0.0);
        click(&mut rt, "save-event-editor");
        rt.update(|state, _| {
            assert!(state.dialog.is_none());
            assert!(state.calendar_events.iter().any(|event| {
                event.title == "Synthetic review" && event.work_session.is_none()
            }));
            assert!(state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::SaveCalendarEvent(event) if event.title == "Synthetic review"
            )));
        });
    }

    #[test]
    fn event_editor_account_select_matches_browser_choice_semantics() {
        let mut state = AppState::demo();
        state.open_new_calendar_event();
        let account_id = state.accounts[0].id.clone();
        let mut rt = runtime(state);
        assert!(has_key(&rt, "event-account-select-trigger"));
        rt.wheel(550.0, 400.0, -300.0);
        rt.frame(1.0 / 60.0);
        let (x, y) = rt
            .find("event-account-select-trigger")
            .expect("account select");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(has_key(&rt, "event-account-select-content"));
        let (x, y) = rt.find("option1").expect("first account option");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        rt.update(|state, _| {
            let form = state.calendar_event_form.as_ref().expect("form");
            assert_eq!(form.account_id.as_deref(), Some(account_id.as_str()));
            assert!(!form.account_select_open);
        });
    }

    #[test]
    fn event_editor_normalizes_and_warns_about_lost_accounts() {
        let mut state = AppState::demo();
        state.calendar_events.push(emc2_core::CalendarEvent {
            id: "event-lost-account".into(),
            source: emc2_core::CalendarEventSource::Local,
            title: "Lost account".into(),
            start: "2026-12-10T10:00:00.000Z".into(),
            end: "2026-12-10T11:00:00.000Z".into(),
            all_day: false,
            account_id: Some("missing-account".into()),
            location: None,
            description: None,
            meet_link: None,
            attendees: Vec::new(),
            source_mail_id: None,
            remote_id: None,
            calendar_id: None,
            calendar_name: None,
            color: None,
            html_link: None,
            my_response: None,
            uid: None,
            sequence: None,
            organizer: None,
            cancelled: None,
            revision: 1,
            updated_at: 0,
            work_session: None,
        });
        state.open_calendar_event_editor("event-lost-account");
        let rt = runtime(state);
        let form = rt.state.calendar_event_form.as_ref().expect("form");
        assert!(form.lost_account);
        assert_eq!(form.account_id, None);
        assert!(has_key(&rt, "event-lost-account-note"));
    }

    #[test]
    fn event_editor_requires_confirmation_before_delete() {
        let mut state = AppState::demo();
        state.calendar_events.push(emc2_core::CalendarEvent {
            id: "event-delete-test".into(),
            source: emc2_core::CalendarEventSource::Local,
            title: "Delete me".into(),
            start: "2026-12-10T10:00:00.000Z".into(),
            end: "2026-12-10T11:00:00.000Z".into(),
            all_day: false,
            account_id: None,
            location: None,
            description: None,
            meet_link: None,
            attendees: Vec::new(),
            source_mail_id: None,
            remote_id: None,
            calendar_id: None,
            calendar_name: None,
            color: None,
            html_link: None,
            my_response: None,
            uid: None,
            sequence: None,
            organizer: None,
            cancelled: None,
            revision: 1,
            updated_at: 0,
            work_session: None,
        });
        state.open_calendar_event_editor("event-delete-test");
        let mut rt = runtime(state);
        click(&mut rt, "delete-event");
        assert!(has_key(&rt, "event-delete-confirm"));
        println!(
            "confirm pos {:?} shell {:?} footer/cancel/save/confirm {:?} {:?} {:?} {:?}",
            rt.find("confirm-delete-event"),
            rt.find("event-editor-shell"),
            rt.find("event-editor-footer"),
            rt.find("cancel-event-editor"),
            rt.find("save-event-editor"),
            rt.find("event-delete-confirm")
        );
        click(&mut rt, "confirm-delete-event");
        println!(
            "after click dialog {:?} form {:?} events {:?} commands {}",
            rt.state.dialog,
            rt.state.calendar_event_form.is_some(),
            rt.state
                .calendar_events
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            rt.state.pending_commands.len()
        );
        rt.update(|state, _| {
            assert!(!state.calendar_events.iter().any(|event| event.id == "event-delete-test"));
            assert!(state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::DeleteCalendarEvent { event_id, revision: 1 } if event_id == "event-delete-test"
            )));
        });
    }

    #[test]
    fn move_calendar_event_start_preserves_duration() {
        let mut state = AppState::demo();
        state.open_new_calendar_event();
        if let Some(form) = state.calendar_event_form.as_mut() {
            form.start_date.replace_text("2026-03-10");
            form.start_time.replace_text("09:00");
            form.end_date.replace_text("2026-03-10");
            form.end_time.replace_text("10:30");
            form.start_anchor_date = "2026-03-10".into();
            form.start_anchor_time = "09:00".into();
            form.start_date.replace_text("2026-03-11");
        }
        state.move_calendar_event_start();
        let form = state.calendar_event_form.expect("form");
        assert_eq!(form.end_date.text, "2026-03-11");
        assert_eq!(form.end_time.text, "10:30");
    }

    #[test]
    fn event_date_time_stepping_uses_focused_segments_and_preserves_duration() {
        let mut state = AppState::demo();
        state.open_new_calendar_event();
        if let Some(form) = state.calendar_event_form.as_mut() {
            form.start_date.replace_text("2026-03-10");
            form.start_time.replace_text("09:00");
            form.end_date.replace_text("2026-03-10");
            form.end_time.replace_text("10:30");
            form.start_anchor_date = "2026-03-10".into();
            form.start_anchor_time = "09:00".into();
            form.start_date.set_caret(9);
        }
        assert!(
            state.step_calendar_event_field(crate::state::CalendarEventStepTarget::StartDate, 1)
        );
        let form = state.calendar_event_form.as_ref().expect("form");
        assert_eq!(form.start_date.text, "2026-03-11");
        assert_eq!(form.start_date.focus, 9);
        assert_eq!(form.end_date.text, "2026-03-11");
        assert_eq!(form.end_time.text, "10:30");
        if let Some(form) = state.calendar_event_form.as_mut() {
            form.end_time.set_caret(4);
        }
        assert!(state.step_calendar_event_field(crate::state::CalendarEventStepTarget::EndTime, 1));
        if let Some(form) = state.calendar_event_form.as_mut() {
            form.end_date.replace_text("2026-03-25");
            form.end_date.set_caret(9);
        }
        assert!(state.step_calendar_event_field(crate::state::CalendarEventStepTarget::EndDate, 1));
        assert_eq!(
            state
                .calendar_event_form
                .as_ref()
                .expect("form")
                .end_date
                .text,
            "2026-03-25"
        );
        assert!(
            state.step_calendar_event_field(crate::state::CalendarEventStepTarget::EndDate, -1)
        );
        assert_eq!(
            state
                .calendar_event_form
                .as_ref()
                .expect("form")
                .end_date
                .text,
            "2026-03-24"
        );
        let form = state.calendar_event_form.expect("form");
        assert_eq!(form.end_time.text, "10:31");
        assert_eq!(form.end_time.focus, 4);
        let mut state = AppState::demo();
        state.open_new_calendar_event();
        if let Some(form) = state.calendar_event_form.as_mut() {
            form.start_date.replace_text("2026-03-10");
            form.start_date.set_caret(1);
        }
        assert!(state.move_calendar_event_field_segment(
            crate::state::CalendarEventStepTarget::StartDate,
            1
        ));
        assert_eq!(
            state
                .calendar_event_form
                .as_ref()
                .expect("form")
                .start_date
                .focus,
            5
        );
        assert!(state.move_calendar_event_field_segment(
            crate::state::CalendarEventStepTarget::StartDate,
            1
        ));
        assert_eq!(
            state
                .calendar_event_form
                .as_ref()
                .expect("form")
                .start_date
                .focus,
            8
        );
        assert!(state.move_calendar_event_field_segment(
            crate::state::CalendarEventStepTarget::StartDate,
            -1
        ));
        assert_eq!(state.calendar_event_form.expect("form").start_date.focus, 5);
    }
}
