use chrono::{Local, TimeZone, Utc};
use emc2_core::{
    CASCADE_ATTRIBUTE, Commitment, CommitmentChange, CommitmentStatus, INBOX_TABS, InboxTab,
    Invitation, InvitationMethod, InvitationResponse, Mail, MailContentNode, MailDirection,
    MailHandledBy, MailInvitation, PlainTextBlock, Provider, Unsubscribe, conversation_gaps,
    conversation_members, embedded_attachment, image_source, inbox_tab, is_formatted_content,
    mail_link, mail_style, parse_plain_text_quotes, parse_styled_mail_content, private_mail_link,
    renders_formatted,
};
use rune::{
    Align, Color, El, Key, Link, ScrollSpec, Span, SurfaceFit, TextStyle, Tx, col, el, hairline,
    icon, rich, row, text,
};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, Kit, TextInput};

use crate::compose;
use crate::dialogs::track_as_commitment;
use crate::icons;
use crate::state::{
    AppState, BackendCommand, DialogKind, MailView, NavRoute, ReaderToolbarMode, embedded_image_key,
};
use crate::theme::{Emc2Theme, RADIUS_CONTROL, READER_MEASURE, hex, mix_srgb};

const THREAD_CHEVRON_WIDTH: f32 = 24.0;
const THREAD_AVATAR_WIDTH: f32 = 36.0;
const THREAD_COLUMN_GAP: f32 = 12.0;
const THREAD_CONTENT_INDENT: f32 = THREAD_AVATAR_WIDTH + THREAD_COLUMN_GAP;
const THREAD_INDENT_MIN_WIDTH: f32 = 720.0;

pub fn view_reader(state: &AppState, theme: &Emc2Theme, kit: &Kit, full_width: bool) -> El {
    let Some(open_id) = state.open_mail_id.as_deref() else {
        return col().key("reader-empty");
    };
    let Some(source) = state.messages.iter().find(|mail| mail.id == open_id) else {
        return col().key("reader-empty");
    };
    let conversation = conversation_members(source, &state.messages);
    let Some(open_mail) = conversation
        .iter()
        .copied()
        .find(|mail| mail.id == open_id)
        .or_else(|| conversation.last().copied())
    else {
        return col().key("reader-empty");
    };

    col()
        .key("reader")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(theme.surface)
        .child(reader_toolbar(state, theme, open_mail, full_width))
        .child(reader_scroll(
            state,
            theme,
            kit,
            open_mail,
            conversation,
            full_width,
        ))
}

fn reader_toolbar(state: &AppState, theme: &Emc2Theme, mail: &Mail, full_width: bool) -> El {
    let mode = if full_width {
        state.reader_toolbar_mode
    } else {
        ReaderToolbarMode::CompactOneRow
    };
    let labelled = full_width && mode != ReaderToolbarMode::CompactOneRow;
    let show_tabs =
        full_width && mode != ReaderToolbarMode::ActionsOnly && reader_shows_inbox_tabs(state);
    let (left, right) = reader_action_groups(state, theme, mail, labelled);

    if full_width && mode == ReaderToolbarMode::CompactOneRow && show_tabs {
        return row()
            .key("reader-toolbar")
            .w_full()
            .min_h(44.0)
            .px(12.0)
            .py(4.0)
            .center_y()
            .flex_wrap()
            .gap(4.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], theme.line)
            .border_layout()
            .child(reader_category_tabs(state, theme))
            .child(
                row()
                    .key("reader-actions")
                    .grow(1.0)
                    .min_w(0.0)
                    .h(36.0)
                    .center_y()
                    .pl(8.0)
                    .child(left)
                    .child(rune::spacer())
                    .child(right),
            );
    }

    if full_width && mode == ReaderToolbarMode::TwoRows {
        let mut bar = col().key("reader-toolbar").w_full();
        if show_tabs {
            bar = bar.child(
                reader_category_tabs(state, theme)
                    .h(44.0)
                    .border_sides([0.0, 0.0, 1.0, 0.0], theme.line)
                    .border_layout(),
            );
        }
        return bar.child(
            row()
                .key("reader-actions")
                .w_full()
                .h(44.0)
                .px(12.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], theme.line)
                .border_layout()
                .child(left)
                .child(rune::spacer())
                .child(right),
        );
    }

    row()
        .key("reader-toolbar")
        .w_full()
        .h(44.0)
        .px(12.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.line)
        .border_layout()
        .child(left)
        .child(rune::spacer())
        .child(right)
}

fn reader_shows_inbox_tabs(state: &AppState) -> bool {
    matches!(state.route, NavRoute::Mail(MailView::Inbox)) && state.search_applied.trim().is_empty()
}

fn reader_category_tabs(state: &AppState, theme: &Emc2Theme) -> El {
    let mut tabs = row().key("reader-categories").center_y().gap(2.0);
    for (index, meta) in INBOX_TABS.iter().enumerate() {
        tabs = tabs.child(reader_tab_button(state, theme, meta.id, index));
    }
    tabs
}

fn reader_tab_button(state: &AppState, theme: &Emc2Theme, tab: InboxTab, index: usize) -> El {
    let active = state.inbox_tab == tab;
    let unread_count = state.inbox_tab_unread_count(tab);
    let meta = INBOX_TABS
        .iter()
        .find(|meta| meta.id == tab)
        .expect("inbox tab metadata");
    let hue = theme.tab_colors[index % theme.tab_colors.len()];
    let glyph = match tab {
        InboxTab::Primary => &icons::TAB_PRIMARY,
        InboxTab::Social => &icons::TAB_SOCIAL,
        InboxTab::Promotions => &icons::TAB_PROMOTIONS,
        InboxTab::Newsletters => &icons::TAB_NEWSLETTERS,
        InboxTab::Transactions => &icons::TAB_TRANSACTIONS,
        InboxTab::Updates => &icons::TAB_UPDATES,
    };
    let mut button = row()
        .key(format!("reader-tab-{}", reader_tab_slug(tab)))
        .role("tab")
        .label(meta.label)
        .focusable(true)
        .h(30.0)
        .px(7.0)
        .gap(0.0)
        .center_y()
        .radius(RADIUS_CONTROL)
        .fill(if active {
            theme.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(theme.hover)
        .on_press(move |s: &mut AppState| {
            s.close_reader();
            s.cursor_mail_id = None;
            s.set_inbox_tab_nav(tab);
        })
        .child(icon(glyph, 15.0).color(hue).a11y_hidden());
    button = button.child(
        text(meta.label)
            .font(TextStyle::new(12.5, if active { 600.0 } else { 400.0 }))
            .color(if active {
                theme.text
            } else {
                theme.text_secondary
            })
            .truncate()
            .a11y_hidden(),
    );
    if unread_count > 0 {
        button = button.child(
            el().h(18.0)
                .px(5.0)
                .center()
                .radius(9.0)
                .fill(if active {
                    theme.accent_soft
                } else {
                    theme.hover
                })
                .child(
                    text(unread_count.to_string())
                        .font(TextStyle::new(11.0, 500.0))
                        .color(if active {
                            theme.accent_ink
                        } else {
                            theme.text_muted
                        })
                        .a11y_hidden(),
                )
                .a11y_hidden(),
        );
    }
    button
}

fn reader_tab_slug(tab: InboxTab) -> &'static str {
    match tab {
        InboxTab::Primary => "primary",
        InboxTab::Social => "social",
        InboxTab::Promotions => "promotions",
        InboxTab::Newsletters => "newsletters",
        InboxTab::Transactions => "transactions",
        InboxTab::Updates => "updates",
    }
}

fn reader_action_groups(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    labelled: bool,
) -> (El, El) {
    let id = mail.id.clone();
    let sent = mail.direction == Some(MailDirection::Sent);
    let mutation_busy = state.mail_mutation_busy(&mail.id);
    let read_pending = state
        .pending_reads
        .contains(&(mail.id.clone(), mail.account_id.clone()));
    let syncing = state.syncing;
    let compose_busy = !state.pending_sends.is_empty();
    let snoozed = mail
        .snoozed_until
        .is_some_and(|until| until > state.now_ms());

    let mut leading = Vec::new();
    leading.push(
        toolbar_button_control(
            theme,
            &icons::ARROW_LEFT,
            "reader-back",
            "Back",
            ToolbarButtonStyle {
                labelled,
                disabled: false,
                pressed: false,
            },
            |s: &mut AppState| s.close_reader(),
        )
        // Electron labels the control "Back to mail list" while the visible
        // text stays "Back".
        .label("Back to mail list")
        .mr(6.0),
    );

    let mut triage = Vec::new();
    if mail.archived {
        let action_id = id.clone();
        triage.push(toolbar_button_control(
            theme,
            &icons::INBOX,
            "reader-inbox",
            "Move to Inbox",
            ToolbarButtonStyle {
                labelled,
                disabled: mutation_busy || syncing || sent,
                pressed: false,
            },
            move |s: &mut AppState| s.restore_mail_to_inbox(&action_id),
        ));
    } else {
        let action_id = id.clone();
        triage.push(toolbar_button_control(
            theme,
            &icons::ARCHIVE,
            "reader-archive",
            "Archive",
            ToolbarButtonStyle {
                labelled,
                disabled: mutation_busy || syncing || sent,
                pressed: false,
            },
            move |s: &mut AppState| s.archive_mail(&action_id),
        ));
    }
    if mail.handled.is_some() {
        let action_id = id.clone();
        triage.push(toolbar_button_control(
            theme,
            &icons::INBOX,
            "reader-handled",
            "Return to inbox",
            ToolbarButtonStyle {
                labelled,
                disabled: mutation_busy,
                pressed: false,
            },
            move |s: &mut AppState| unhandle_mail(s, &action_id),
        ));
    } else {
        let action_id = id.clone();
        triage.push(toolbar_button_control(
            theme,
            &icons::HANDLED,
            "reader-handled",
            "Mark handled",
            ToolbarButtonStyle {
                labelled,
                disabled: mutation_busy || mail.archived || sent,
                pressed: false,
            },
            move |s: &mut AppState| s.mark_handled(&action_id),
        ));
    }
    let trash_id = id.clone();
    triage.push(toolbar_button_control(
        theme,
        &icons::TRASH,
        "reader-trash",
        "Move to Trash",
        ToolbarButtonStyle {
            labelled,
            disabled: mutation_busy || syncing,
            pressed: false,
        },
        move |s: &mut AppState| s.move_to_trash(&trash_id),
    ));
    if snoozed {
        let action_id = id.clone();
        triage.push(toolbar_button_control(
            theme,
            &icons::INBOX,
            "reader-snooze",
            "Return to inbox",
            ToolbarButtonStyle {
                labelled,
                disabled: mutation_busy || syncing,
                pressed: false,
            },
            move |s: &mut AppState| unsnooze_mail(s, &action_id),
        ));
    } else {
        let action_id = id.clone();
        triage.push(toolbar_button_control(
            theme,
            &icons::SNOOZED,
            "reader-snooze",
            "Snooze",
            ToolbarButtonStyle {
                labelled,
                disabled: mutation_busy || syncing || mail.archived || sent,
                pressed: false,
            },
            move |s: &mut AppState| {
                s.open_snooze_menu(
                    &action_id,
                    crate::state::MenuAnchor::Trigger("reader-snooze".into()),
                )
            },
        ));
    }
    leading.push(reader_tool_group(
        theme,
        "reader-triage-group",
        triage,
        false,
    ));

    let reply_id = id.clone();
    leading.push(reader_tool_group(
        theme,
        "reader-reply-group",
        vec![toolbar_button_control(
            theme,
            &icons::REPLY,
            "reader-reply",
            "Reply",
            ToolbarButtonStyle {
                labelled,
                disabled: compose_busy,
                pressed: false,
            },
            move |s: &mut AppState| s.open_reply(&reply_id, false, true),
        )],
        true,
    ));

    if labelled {
        let read_id = id.clone();
        let unread_id = id.clone();
        let pin_id = id.clone();
        leading.push(reader_tool_group(
            theme,
            "reader-read-group",
            vec![
                toolbar_button_control(
                    theme,
                    &icons::CHECK,
                    "reader-read",
                    if read_pending {
                        "Marking as read…"
                    } else {
                        "Mark as read"
                    },
                    ToolbarButtonStyle {
                        labelled,
                        disabled: mutation_busy || sent || !mail.unread || read_pending,
                        pressed: false,
                    },
                    move |s: &mut AppState| s.set_mail_unread(&read_id, false),
                ),
                toolbar_button_control(
                    theme,
                    &icons::MAIL,
                    "reader-unread",
                    "Mark as unread",
                    ToolbarButtonStyle {
                        labelled,
                        disabled: mutation_busy || syncing || sent || mail.unread || read_pending,
                        pressed: false,
                    },
                    move |s: &mut AppState| s.set_mail_unread(&unread_id, true),
                ),
                toolbar_button_control(
                    theme,
                    &icons::PIN,
                    "reader-pin",
                    if mail.pinned.unwrap_or(false) {
                        "Unpin email"
                    } else {
                        "Pin email"
                    },
                    ToolbarButtonStyle {
                        labelled,
                        disabled: mutation_busy,
                        pressed: false,
                    },
                    move |s: &mut AppState| s.toggle_pin(&pin_id),
                ),
            ],
            true,
        ));
        let track_id = id.clone();
        let meeting_id = id.clone();
        leading.push(reader_tool_group(
            theme,
            "reader-work-group",
            vec![
                toolbar_button_control(
                    theme,
                    &icons::TASK_SQUARE,
                    "reader-track",
                    "Track work",
                    ToolbarButtonStyle {
                        labelled,
                        disabled: compose_busy,
                        pressed: false,
                    },
                    move |s: &mut AppState| track_as_commitment(s, &track_id),
                ),
                toolbar_button_control(
                    theme,
                    &icons::CALENDAR,
                    "reader-meeting",
                    "Schedule meeting",
                    ToolbarButtonStyle {
                        labelled,
                        disabled: compose_busy,
                        pressed: false,
                    },
                    move |s: &mut AppState| s.open_meeting_dialog(&meeting_id),
                ),
            ],
            true,
        ));
        if theme.is_dark {
            let paper_id = id.clone();
            let paper = state.reader_paper_for.as_deref() == Some(id.as_str());
            leading.push(reader_tool_group(
                theme,
                "reader-paper-group",
                vec![toolbar_button_control(
                    theme,
                    &icons::SUN,
                    "reader-paper",
                    "Light background",
                    ToolbarButtonStyle {
                        labelled,
                        disabled: false,
                        pressed: paper,
                    },
                    move |s: &mut AppState| s.toggle_reader_paper(&paper_id),
                )],
                true,
            ));
        }
    } else {
        let more_id = id.clone();
        let more_open = matches!(
            &state.dialog,
            Some(DialogKind::ReaderMoreMenu(current))
                if current == &id || current == &format!("{id}\u{1f}overflow")
        );
        leading.push(toolbar_button_control(
            theme,
            &icons::MORE,
            "reader-more",
            "More email actions",
            ToolbarButtonStyle {
                labelled,
                disabled: false,
                pressed: more_open,
            },
            move |s: &mut AppState| {
                s.dialog = Some(DialogKind::ReaderMoreMenu(format!(
                    "{more_id}\u{1f}overflow"
                )));
                s.menu_anchor = Some(crate::state::MenuAnchor::Trigger("reader-more".into()));
                s.menu_focus_key = None;
                s.menu_hover_key = None;
                s.menu_viewport_size = None;
                s.menu_panel_size = None;
                s.menu_anchor_point = None;
            },
        ));
    }

    let mut left = row()
        .key("reader-action-groups")
        .center_y()
        .gap(2.0)
        .children(leading);
    let status_text = if read_pending {
        Some("Read update pending.")
    } else if mutation_busy {
        Some("Updating email…")
    } else {
        None
    };
    if let Some(status_text) = status_text {
        left = left.child(
            text(status_text)
                .key("reader-action-status")
                .role("status")
                .ml(6.0)
                .font(TextStyle::new(theme.scaled(12.5), 400.0))
                .color(theme.text_secondary),
        );
    }

    let mut right = row().center_y().gap(3.0);
    right = right.child(reader_tool_group(
        theme,
        "reader-navigation",
        vec![
            toolbar_button_control(
                theme,
                &icons::CHEVRON_UP,
                "reader-previous",
                "Previous email",
                ToolbarButtonStyle {
                    labelled: false,
                    disabled: false,
                    pressed: false,
                },
                {
                    let id = id.clone();
                    move |s: &mut AppState| open_adjacent(s, &id, false)
                },
            ),
            toolbar_button_control(
                theme,
                &icons::CHEVRON_DOWN,
                "reader-next",
                "Next email",
                ToolbarButtonStyle {
                    labelled: false,
                    disabled: false,
                    pressed: false,
                },
                {
                    let id = id.clone();
                    move |s: &mut AppState| open_adjacent(s, &id, true)
                },
            ),
        ],
        false,
    ));
    right = right.child(reader_close_hint(theme));
    (left, right)
}

fn reader_tool_group(
    theme: &Emc2Theme,
    key: &'static str,
    children: Vec<El>,
    separated: bool,
) -> El {
    let group = row().key(key).center_y().gap(2.0).children(children);
    if separated {
        group
            .ml(8.0)
            .pl(8.0)
            .border_sides([0.0, 0.0, 0.0, 1.0], theme.line)
            .border_layout()
    } else {
        group
    }
}

#[derive(Clone, Copy, Default)]
struct ToolbarButtonStyle {
    labelled: bool,
    disabled: bool,
    pressed: bool,
}

fn toolbar_button_control(
    theme: &Emc2Theme,
    glyph: &'static rune::Icon,
    key: &'static str,
    label: &'static str,
    style: ToolbarButtonStyle,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    let labelled = style.labelled;
    let disabled = style.disabled;
    let pressed = style.pressed;
    let ink = if disabled {
        theme.disabled_ink
    } else if pressed {
        theme.text
    } else {
        theme.text_secondary
    };
    let mut button = row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(!disabled)
        .disabled(disabled)
        .center_y()
        .radius(RADIUS_CONTROL);
    button = if labelled {
        button.h(32.0).px(7.0).gap(0.0)
    } else {
        button.size(32.0, 32.0).center()
    };
    if pressed {
        button = button.fill(theme.selected);
    }
    if !disabled {
        button = button.hover(theme.hover).on_press(action);
    }
    button = button.child(icon(glyph, 20.0).color(ink).a11y_hidden());
    if labelled {
        button = button.child(
            text(label)
                .font(TextStyle::new(theme.scaled(11.0), 400.0))
                .color(ink)
                .a11y_hidden(),
        );
    }
    button
}

fn reader_close_hint(theme: &Emc2Theme) -> El {
    row()
        .key("reader-close")
        .role("button")
        .label("Close email")
        .focusable(true)
        .h(32.0)
        .px(6.0)
        .gap(6.0)
        .center_y()
        .radius(RADIUS_CONTROL)
        .hover(theme.hover)
        .on_press(|s: &mut AppState| s.close_reader())
        .child(
            text("Esc")
                .font(TextStyle::new(theme.scaled(12.0), 400.0))
                .color(theme.text_muted),
        )
        .child(
            icon(&icons::CLOSE, 16.0)
                .color(theme.text_muted)
                .a11y_hidden(),
        )
}

fn unhandle_mail(state: &mut AppState, id: &str) {
    state.unhandle_mail(id);
}

fn unsnooze_mail(state: &mut AppState, id: &str) {
    state.unsnooze_mail(id);
}

fn open_adjacent(state: &mut AppState, id: &str, forward: bool) {
    let ids: Vec<String> = state
        .visible_messages()
        .0
        .into_iter()
        .map(|mail| mail.id.clone())
        .collect();
    let Some(index) = ids.iter().position(|candidate| candidate == id) else {
        return;
    };
    let next = if forward {
        (index + 1).min(ids.len().saturating_sub(1))
    } else {
        index.saturating_sub(1)
    };
    if let Some(target) = ids.get(next).cloned() {
        state.open_mail(&target);
    }
}

fn reader_scroll(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    open_mail: &Mail,
    conversation: Vec<&Mail>,
    full_width: bool,
) -> El {
    let reader_width = rune::memo::layout_size("reader-scroll")
        .map(|size| size[0])
        .unwrap_or(if full_width { 900.0 } else { 640.0 });
    let indent_content = reader_width >= THREAD_INDENT_MIN_WIDTH;
    let collapsible = conversation.len() > 1;
    let conversation_ids: Vec<String> = conversation.iter().map(|mail| mail.id.clone()).collect();
    let mut measure = col()
        .key("reader-measure")
        .w_full()
        .max_w(READER_MEASURE)
        .px(28.0)
        .py(22.0)
        .gap(16.0);
    measure = measure.child(subject_block(state, theme, open_mail));
    if let Some(banner) = unsubscribe_banner(state, theme, open_mail) {
        measure = measure.child(banner);
    }
    if let Some(summary) = conversation_summary(state, theme, open_mail, &conversation) {
        measure = measure.child(summary);
    }
    for (conversation_index, mail) in conversation.iter().enumerate() {
        let selected = mail.id == open_mail.id;
        let expanded = conversation.len() == 1
            || state.expanded_thread_ids.contains(&mail.id)
            || (selected && !state.collapsed_thread_ids.contains(&mail.id));
        measure = measure.child(if expanded {
            expanded_message(
                state,
                theme,
                kit,
                mail,
                selected,
                collapsible,
                indent_content,
                conversation_ids.clone(),
                conversation_index,
            )
        } else {
            collapsed_message(
                state,
                theme,
                mail,
                selected,
                conversation_ids.clone(),
                conversation_index,
            )
        });
    }

    col()
        .key("reader-scroll")
        .scroll(ScrollSpec::default())
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .child(col().w_full().items_center().child(measure))
}

fn subject_block(state: &AppState, theme: &Emc2Theme, mail: &Mail) -> El {
    let subject = state.display_text(&mail.subject, Some(mail));
    let mut block = col().w_full().gap(8.0).child(
        row().w_full().gap(8.0).center_y().child(
            text(subject)
                .font(TextStyle::new(theme.scaled(20.0), 600.0).lh(theme.scaled(26.0)))
                .color(theme.text)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        ),
    );
    if mail.pinned.unwrap_or(false) {
        block = block.child(icon(&icons::PIN, 15.0).color(theme.accent).label("Pinned"));
    }
    let tab = inbox_tab(mail, &state.rules);
    let tab_name = format!("{:?}", tab);
    let mut chips =
        row()
            .gap(6.0)
            .center_y()
            .child(chip(theme, &tab_name, theme.hover, theme.text_secondary));
    if mail.relevance >= 3 && !mail.reason.trim().is_empty() {
        let reason = state.display_text(&mail.reason, Some(mail));
        let attention = reason.starts_with("May need");
        chips = chips.child(chip(
            theme,
            &reason,
            if attention {
                theme.reason_bg
            } else {
                theme.hover
            },
            if attention {
                theme.reason_ink
            } else {
                theme.text_secondary
            },
        ));
    }
    block.child(chips)
}

fn chip(theme: &Emc2Theme, label: &str, fill: Color, ink: Color) -> El {
    el().h(22.0)
        .px(7.0)
        .center()
        .radius(6.0)
        .fill(fill)
        .border(1.0, theme.line_subtle)
        .child(
            text(label.to_string())
                .font(TextStyle::new(12.0, 500.0))
                .color(ink),
        )
}

fn unsubscribe_banner(state: &AppState, theme: &Emc2Theme, mail: &Mail) -> Option<El> {
    let unsubscribe = mail.unsubscribe.as_ref()?;
    if matches!(unsubscribe, Unsubscribe::Blocked { .. }) {
        return None;
    }
    let id = mail.id.clone();
    Some(
        row()
            .key(format!("unsubscribe-banner-{id}"))
            .w_full()
            .min_h(38.0)
            .px(10.0)
            .gap(8.0)
            .center_y()
            .radius(RADIUS_CONTROL)
            .fill(theme.raised)
            .border(1.0, theme.line_subtle)
            .child(
                icon(&icons::UNREAD, 15.0)
                    .color(theme.text_muted)
                    .a11y_hidden(),
            )
            .child(
                text(format!(
                    "{} offers an unsubscribe option.",
                    state.display_text(&mail.sender, Some(mail))
                ))
                .font(TextStyle::new(12.5, 400.0))
                .color(theme.text_secondary)
                .truncate()
                .shrink(),
            )
            .child(rune::spacer())
            .child(
                text("Review unsubscribe…")
                    .key(format!("review-unsubscribe-{id}"))
                    .role("button")
                    .label("Review unsubscribe")
                    .focusable(true)
                    .font(TextStyle::new(12.5, 600.0))
                    .color(theme.link)
                    .on_press(move |s: &mut AppState| {
                        s.dialog = Some(DialogKind::UnsubscribeReview(id.clone()))
                    }),
            ),
    )
}

fn conversation_item_expanded(state: &AppState, id: &str) -> bool {
    state.expanded_thread_ids.contains(id)
        || (state.open_mail_id.as_deref() == Some(id) && !state.collapsed_thread_ids.contains(id))
}

fn conversation_item_key(state: &AppState, id: &str) -> String {
    if conversation_item_expanded(state, id) {
        format!("thread-collapse-{id}")
    } else {
        format!("thread-collapsed-{id}")
    }
}

fn set_conversation_item_expanded(state: &mut AppState, id: &str, expanded: bool) {
    if expanded {
        state.collapsed_thread_ids.remove(id);
        state.expanded_thread_ids.insert(id.to_string());
    } else {
        state.expanded_thread_ids.remove(id);
        state.expanded_quote_ids.remove(id);
        if state.open_mail_id.as_deref() == Some(id) {
            state.collapsed_thread_ids.insert(id.to_string());
        }
    }
}

fn conversation_item_key_handler(
    state: &mut AppState,
    event: &rune::KeyEvent,
    tx: &mut Tx,
    ids: &[String],
    index: usize,
) -> bool {
    if event.mods.ctrl || event.mods.cmd || event.mods.alt || event.mods.shift || event.mods.logo {
        return false;
    }
    let Some(id) = ids.get(index).cloned() else {
        return false;
    };
    match event.key {
        Key::Enter => {
            let expanded = conversation_item_expanded(state, &id);
            set_conversation_item_expanded(state, &id, !expanded);
        }
        Key::Right => set_conversation_item_expanded(state, &id, true),
        Key::Left => set_conversation_item_expanded(state, &id, false),
        Key::Up | Key::Down | Key::Home | Key::End => {
            let target = match event.key {
                Key::Up => index.saturating_sub(1),
                Key::Down => (index + 1).min(ids.len().saturating_sub(1)),
                Key::Home => 0,
                Key::End => ids.len().saturating_sub(1),
                _ => index,
            };
            if let Some(target_id) = ids.get(target) {
                let key = conversation_item_key(state, target_id);
                tx.focus(key.clone(), true);
                tx.scroll_into_view_in("reader-scroll", key);
            }
            return true;
        }
        _ => return false,
    }
    let key = conversation_item_key(state, &id);
    tx.focus(key.clone(), true);
    tx.scroll_into_view_in("reader-scroll", key);
    true
}

fn reader_compose_busy(state: &AppState) -> bool {
    state.syncing || state.compose.is_some() || !state.pending_sends.is_empty()
}

fn select_for_actions(state: &AppState, theme: &Emc2Theme, mail: &Mail) -> El {
    let busy = reader_compose_busy(state);
    let id = mail.id.clone();
    text("Select for actions")
        .key(format!("conversation-select-{id}"))
        // Electron reserves the link footprint with asymmetric padding (20px
        // fade inset left, 6px right) so the collapsed time never collides.
        .pl(20.0)
        .pr(6.0)
        .role("button")
        .label(format!(
            "Select message from {} for actions",
            state.display_text(&mail.sender, Some(mail))
        ))
        .focusable(!busy)
        .font(TextStyle::new(12.0, 500.0))
        .color(if busy { theme.text_muted } else { theme.link })
        .on_press(move |s: &mut AppState| {
            if !busy {
                s.select_conversation_mail(&id);
            }
        })
}

fn collapsed_message(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    selected: bool,
    conversation_ids: Vec<String>,
    conversation_index: usize,
) -> El {
    let id = mail.id.clone();
    let unread_marker = if mail.unread {
        el().size(8.0, 8.0)
            .radius(4.0)
            .fill(theme.accent)
            .label("Unread")
    } else {
        el().size(8.0, 8.0)
    };
    let mut timestamp = row().gap(6.0).center_y();
    if selected {
        timestamp = timestamp.child(selected_for_actions(theme));
    }
    timestamp = timestamp.child(
        text(short_date(mail.date, state.now_ms()))
            .font(TextStyle::new(12.0, 400.0))
            .color(theme.text_faint),
    );

    let expand_id = id.clone();
    let key_ids = conversation_ids.clone();
    let menu_id = id.clone();
    let menu_return = format!("thread-collapsed-{id}");
    let toggle = row()
        .key(format!("thread-collapsed-{id}"))
        .role("button")
        .label(format!(
            "Show message from {}",
            state.display_text(&mail.sender, Some(mail))
        ))
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .gap(THREAD_COLUMN_GAP)
        .center_y()
        .focusable(true)
        .hover(theme.hover)
        .on_press(move |s: &mut AppState| {
            s.collapsed_thread_ids.remove(&expand_id);
            s.expanded_thread_ids.insert(expand_id.clone());
        })
        .on_key(move |s: &mut AppState, event, tx| {
            conversation_item_key_handler(s, event, tx, &key_ids, conversation_index)
        })
        .child(
            el().size(THREAD_CHEVRON_WIDTH, 24.0).center().child(
                icon(&icons::CHEVRON_RIGHT, 14.0)
                    .color(theme.text_muted)
                    .a11y_hidden(),
            ),
        )
        .child(
            el().size(THREAD_AVATAR_WIDTH, THREAD_AVATAR_WIDTH)
                .center()
                .child(unread_marker),
        )
        .child(
            text(state.display_text(&mail.sender, Some(mail)))
                .font(TextStyle::new(
                    13.0,
                    if mail.unread { 600.0 } else { 500.0 },
                ))
                .color(theme.text)
                .truncate(),
        )
        .child(
            text(state.display_text(&mail.preview, Some(mail)))
                .font(TextStyle::new(12.5, 400.0))
                .color(theme.text_muted)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(timestamp);

    let row_shell = row()
        .key(format!("thread-row-{id}"))
        .w_full()
        .h(38.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], theme.line_subtle)
        .border_layout()
        .on_secondary_press(move |s: &mut AppState, point, _tx| {
            s.open_reader_menu(
                &menu_id,
                crate::state::MenuAnchor::Pointer {
                    x: point.x,
                    y: point.y,
                    return_key: menu_return.clone(),
                },
            );
        })
        .child(toggle);
    if selected {
        row_shell
    } else {
        row_shell.child(select_for_actions(state, theme, mail))
    }
}

fn conversation_gap_notes(
    state: &AppState,
    open_mail: &Mail,
    conversation: &[&Mail],
) -> Vec<String> {
    let mut gaps = conversation_gaps(conversation);
    let coverage = state
        .sent_coverage
        .iter()
        .find(|coverage| coverage.account_id == open_mail.account_id);
    if coverage.is_none() {
        gaps.push("Sent evidence has not been imported.".into());
    }
    if let Some(coverage) = coverage {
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
    gaps
}

fn conversation_summary(
    state: &AppState,
    theme: &Emc2Theme,
    open_mail: &Mail,
    conversation: &[&Mail],
) -> Option<El> {
    let ids: Vec<String> = conversation.iter().map(|mail| mail.id.clone()).collect();
    let multiple = conversation.len() > 1;
    let all_expanded = conversation.iter().all(|mail| {
        state.expanded_thread_ids.contains(&mail.id)
            || (mail.id == open_mail.id && !state.collapsed_thread_ids.contains(&mail.id))
    });
    let action_label = if all_expanded {
        "Collapse other messages"
    } else {
        "Expand all messages"
    };
    let summary = format!("{} messages in this conversation", conversation.len());
    let toggle_ids = ids.clone();
    let open_id = open_mail.id.clone();
    let can_expand = open_mail
        .thread_id
        .as_deref()
        .is_some_and(|thread| !thread.is_empty())
        && state
            .accounts
            .iter()
            .find(|account| account.id == open_mail.account_id)
            .is_some_and(|account| account.provider == Provider::Gmail);
    let error = state.conversation_expansion_errors.get(&open_mail.id);
    let gaps = conversation_gap_notes(state, open_mail, conversation);
    let coverage_notes = !gaps.is_empty() || !can_expand;
    if !multiple && !can_expand && error.is_none() && !coverage_notes {
        return None;
    }

    let mut block = col().key("conversation-notes").w_full().gap(3.0);
    if multiple || can_expand || error.is_some() {
        let mut bar = row().key("conversation-bar").h(28.0).gap(6.0).center_y();
        if multiple {
            bar = bar
                .child(
                    icon(
                        if all_expanded {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        13.0,
                    )
                    .color(theme.text_muted)
                    .a11y_hidden(),
                )
                .child(
                    text(summary.clone())
                        .font(TextStyle::new(12.0, 500.0))
                        .color(theme.text_secondary),
                )
                .child(
                    text(action_label)
                        .key("conversation-expand-toggle")
                        .role("button")
                        .label(format!("{summary}. {action_label}"))
                        .focusable(true)
                        .font(TextStyle::new(12.0, 500.0))
                        .color(theme.link)
                        .on_press(move |s: &mut AppState| {
                            if all_expanded {
                                for id in &toggle_ids {
                                    if id != &open_id {
                                        s.expanded_thread_ids.remove(id);
                                    }
                                }
                            } else {
                                s.expanded_thread_ids.extend(toggle_ids.iter().cloned());
                                for id in &toggle_ids {
                                    s.collapsed_thread_ids.remove(id);
                                }
                            }
                        }),
                );
        }
        if can_expand {
            let pending = state.conversation_expansions.contains(&open_mail.id);
            let busy = state.syncing || state.compose.is_some() || !state.pending_sends.is_empty();
            let disabled = pending || busy;
            let expand_id = open_mail.id.clone();
            bar = bar.child(
                text(if pending {
                    "Loading conversation…"
                } else {
                    "Load full conversation"
                })
                .key(format!("load-full-conversation-{expand_id}"))
                .role("button")
                .label(if pending {
                    "Loading conversation"
                } else {
                    "Load full conversation"
                })
                .focusable(!disabled)
                .font(TextStyle::new(12.0, 500.0))
                .color(if disabled {
                    theme.text_muted
                } else {
                    theme.link
                })
                .on_press(move |s: &mut AppState| {
                    if !disabled {
                        s.start_conversation_expansion(&expand_id);
                    }
                }),
            );
        }
        block = block.child(bar);
    }
    if let Some(error) = error {
        block = block.child(
            text(error.clone())
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.danger)
                .wrap(),
        );
    }
    if coverage_notes {
        let notes_key = open_mail.id.clone();
        let notes_open = state.conversation_notes_open.contains(&open_mail.id);
        let mut disclosure = col().key("conversation-coverage").w_full().gap(3.0).child(
            row()
                .key("conversation-coverage-toggle")
                .role("button")
                .label("Why some messages may be missing")
                .focusable(true)
                .center_y()
                .gap(4.0)
                .on_press(move |s: &mut AppState| {
                    if !s.conversation_notes_open.remove(&notes_key) {
                        s.conversation_notes_open.insert(notes_key.clone());
                    }
                })
                .child(
                    icon(
                        if notes_open {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        11.0,
                    )
                    .color(theme.text_muted)
                    .a11y_hidden(),
                )
                .child(
                    text("Why some messages may be missing")
                        .font(TextStyle::new(11.5, 500.0))
                        .color(theme.text_muted),
                ),
        );
        if notes_open {
            for line in [
                "Older or Sent messages may be missing. Local Inbox and bounded Sent history do not prove completeness.",
                "IMAP history uses cached Message-ID references only. Remote thread expansion is unavailable.",
            ]
            .into_iter()
            .enumerate()
            .filter_map(|(index, line)| (index == 0 || !can_expand).then_some(line))
            {
                disclosure = disclosure.child(
                    text(format!("• {line}"))
                        .font(TextStyle::new(11.5, 400.0))
                        .color(theme.text_muted)
                        .wrap()
                        .pl(THREAD_CHEVRON_WIDTH),
                );
            }
            for gap in &gaps {
                disclosure = disclosure.child(
                    text(format!("• {}", state.display_text(gap, Some(open_mail))))
                        .font(TextStyle::new(11.5, 400.0))
                        .color(theme.text_muted)
                        .wrap()
                        .pl(THREAD_CHEVRON_WIDTH),
                );
            }
        }
        block = block.child(disclosure);
    }
    Some(block)
}

fn reader_paper_theme(theme: &Emc2Theme) -> Emc2Theme {
    let mut paper = *theme;
    paper.surface = hex("#f4f4f5");
    paper.raised = hex("#ffffff");
    paper.text = hex("#111113");
    paper.text_body = hex("#26262b");
    paper.text_secondary = hex("#4a4a52");
    paper.text_muted = hex("#5c5c64");
    paper.text_faint = hex("#696972");
    paper.hover = Color::BLACK.alpha(0.04);
    paper.selected = Color::BLACK.alpha(0.06);
    paper.line = Color::BLACK.alpha(0.08);
    paper.line_2 = Color::BLACK.alpha(0.13);
    paper.line_3 = Color::BLACK.alpha(0.22);
    paper.veil = hex("#e8e8eb");
    paper.veil_hover = hex("#dedee2");
    paper.accent = theme.accent_light;
    paper.link = mix_srgb(paper.accent, Color::BLACK, 0.88);
    paper.code_ink = mix_srgb(paper.accent, paper.text, 0.70);
    paper.accent_soft = mix_srgb(paper.accent, paper.surface, 0.16);
    paper.accent_ink = mix_srgb(paper.accent, paper.text, 0.70);
    paper.control_edge = mix_srgb(paper.text_faint, paper.surface, 0.80);
    paper
}

#[allow(clippy::too_many_arguments)]
fn expanded_message(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    mail: &Mail,
    selected: bool,
    collapsible: bool,
    indent_content: bool,
    conversation_ids: Vec<String>,
    conversation_index: usize,
) -> El {
    let mut article = col()
        .key(format!("thread-message-{}", mail.id))
        .w_full()
        .gap(12.0)
        .py(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], theme.line)
        .border_layout();
    article = article.child(message_header(
        state,
        theme,
        mail,
        selected,
        collapsible,
        conversation_ids,
        conversation_index,
    ));

    let mut details = col().w_full().gap(12.0);
    if let Some(notices) = mail_notices(state, theme, mail, selected) {
        details = details.child(notices);
    }
    if mail.body_unavailable == Some(true) {
        details = details.child(
            row()
                .key(format!("body-unavailable-{}", mail.id))
                .w_full()
                .child(
                    text(state.display_text(
                        "Message body could not be parsed within the import limit. Downloadable attachment metadata is shown separately.",
                        Some(mail),
                    ))
                    .font(TextStyle::new(12.5, 400.0))
                    .color(theme.text_secondary)
                    .wrap(),
                ),
        );
    }
    let paper = theme.is_dark && state.reader_paper_for.as_deref() == state.open_mail_id.as_deref();
    let body_theme = if paper {
        reader_paper_theme(theme)
    } else {
        *theme
    };
    let body = mail_body(state, &body_theme, mail);
    details = details.child(if paper {
        col()
            .key(format!("paper-body-{}", mail.id))
            .w_full()
            .px(20.0)
            .py(16.0)
            .radius(RADIUS_CONTROL)
            .fill(body_theme.surface)
            .child(body)
    } else {
        body
    });
    if let Some(invitation) = invitation_panel(state, theme, mail) {
        details = details.child(invitation);
    }
    details = details.child(offer_times_panel(state, theme, kit, mail));
    if let Some(attachments) = mail.attachments.as_ref().filter(|items| !items.is_empty()) {
        details = details.child(attachment_list(state, theme, mail, attachments));
    }
    if selected && let Some(labels) = provider_label_chips(state, theme, kit, mail) {
        details = details.child(labels);
    }
    if let Some(inline) = compose::view_inline_reply(state, theme, kit, &mail.id) {
        details = details.child(inline);
    } else {
        details = details.child(reply_strip(state, theme, kit, mail));
    }
    let menu_id = mail.id.clone();
    let menu_return = format!("thread-collapse-{}", mail.id);
    article
        .on_secondary_press(move |s: &mut AppState, point, _tx| {
            s.open_reader_menu(
                &menu_id,
                crate::state::MenuAnchor::Pointer {
                    x: point.x,
                    y: point.y,
                    return_key: menu_return.clone(),
                },
            );
        })
        .child(indented_message_content(details, indent_content))
}

fn offer_coverage_lines(
    state: &AppState,
    mail: &Mail,
    selections: &[emc2_core::BusySelection],
) -> Vec<String> {
    let mut lines = Vec::new();
    for selection in selections {
        let account = state
            .accounts
            .iter()
            .find(|account| account.id == selection.account_id)
            .map(|account| state.display_text(&account.email, Some(mail)))
            .unwrap_or_else(|| "Unavailable account".into());
        let connection = state
            .google_calendars
            .iter()
            .find(|connection| connection.account_id == selection.account_id);
        for calendar_id in &selection.calendar_ids {
            let calendar = connection
                .and_then(|connection| {
                    connection
                        .calendars
                        .iter()
                        .find(|calendar| &calendar.id == calendar_id)
                })
                .map(|calendar| state.display_text(&calendar.name, Some(mail)))
                .unwrap_or_else(|| "Unavailable calendar".into());
            lines.push(format!("{account} · {calendar}"));
        }
    }
    lines
}

fn offer_coverage_list(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    selections: &[emc2_core::BusySelection],
    key: String,
) -> El {
    let mut list = col().key(key).w_full().gap(2.0);
    for line in offer_coverage_lines(state, mail, selections) {
        list = list.child(
            text(format!("• {line}"))
                .font(TextStyle::new(11.5, 400.0))
                .color(theme.text_secondary)
                .wrap(),
        );
    }
    list
}

fn offer_snapshot_line(offer: &emc2_core::CalendarOffer) -> String {
    let zone = offer
        .settings
        .time_zone
        .parse::<chrono_tz::Tz>()
        .unwrap_or(chrono_tz::UTC);
    let created = chrono::DateTime::from_timestamp_millis(offer.created_at)
        .map(|value| {
            value
                .with_timezone(&zone)
                .format("%a, %b %-d, %Y, %I:%M %p")
                .to_string()
        })
        .unwrap_or_else(|| "unknown time".into());
    let end = chrono::DateTime::parse_from_rfc3339(&offer.to)
        .ok()
        .and_then(|value| chrono::DateTime::from_timestamp_millis(value.timestamp_millis() - 1))
        .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| offer.to.clone());
    let range = emc2_core::offered_time(
        &emc2_core::BusyPeriod {
            start: offer.from.clone(),
            end,
        },
        &offer.settings.time_zone,
    );
    format!(
        "Checked snapshot · {created} · {range}. {} Times are not reserved.",
        if offer.google.is_empty() {
            "Local-only; every Google calendar excluded."
        } else {
            "Selected Google calendars and all Emc² events across accounts."
        }
    )
}

#[allow(clippy::too_many_arguments)]
fn offer_input(
    edit: &rune::TextEdit,
    label: &'static str,
    placeholder: &'static str,
    key: &'static str,
    kit: &Kit,
    locked: bool,
    picker: Option<crate::state::DateTimePickerTarget>,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    let mut input = TextInput::new(edit)
        .width(None)
        .disabled(locked)
        .label(label)
        .placeholder(placeholder)
        .on_edit(select);
    if let Some(target) = picker {
        input = input
            .on_key(move |s: &mut AppState, event, _| {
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
            })
            .trailing(crate::datetime_picker::button_enabled(
                target, key, kit, !locked,
            ));
    }
    input.build(kit).key(key)
}

fn offer_action(
    theme: &Emc2Theme,
    kit: &Kit,
    key: String,
    label: impl Into<String>,
    primary: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    offer_action_disabled(theme, kit, key, label, primary, false, action)
}

fn offer_action_disabled(
    theme: &Emc2Theme,
    kit: &Kit,
    key: String,
    label: impl Into<String>,
    primary: bool,
    disabled: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    let _ = theme;
    Button::new(label.into())
        .variant(if primary {
            ButtonVariant::Submit
        } else {
            ButtonVariant::Outline
        })
        .control_size(ControlSize::Small)
        .disabled(disabled)
        .on_press(action)
        .build(kit)
        .key(key)
}

fn offer_times_panel(state: &AppState, theme: &Emc2Theme, kit: &Kit, mail: &Mail) -> El {
    let mail_id = mail.id.clone();
    let open =
        state.offer_times.open && state.offer_times.mail_id.as_deref() == Some(mail.id.as_str());
    let mut section = col()
        .key(format!("offer-times-{}", mail.id))
        .w_full()
        .gap(8.0)
        .child(
            text("Offer times")
                .key(format!("offer-times-toggle-{}", mail.id))
                .role("button")
                .label("Offer times")
                .focusable(true)
                .font(TextStyle::new(12.5, 600.0))
                .color(theme.link)
                .on_press(move |s: &mut AppState| {
                    if s.offer_times.open
                        && s.offer_times.mail_id.as_deref() == Some(mail_id.as_str())
                    {
                        s.offer_times.open = false;
                        s.offer_times.mail_id = None;
                    } else {
                        s.offer_times.open = true;
                        s.offer_times.mail_id = Some(mail_id.clone());
                        s.offer_times.error = None;
                        s.apply_offer_settings_to_form();
                    }
                }),
        );

    let Some((fingerprint, recipient)) = state.offer_source_info_command(&mail.id) else {
        if open {
            section = section.child(
                text("Availability context unavailable. Reopen this email to refresh.")
                    .key("offer-context-unavailable")
                    .font(TextStyle::new(12.0, 400.0))
                    .color(theme.text_secondary),
            );
        }
        return section;
    };

    let recipient_zone = state.offer_times.recipient_zone.text.trim();
    let display_zone = recipient_zone
        .parse::<chrono_tz::Tz>()
        .ok()
        .map(|zone| zone.name().to_string());
    let conversation_ids = conversation_members(mail, &state.messages)
        .into_iter()
        .map(|item| item.id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let offers = state
        .calendar_offers
        .iter()
        .filter(|offer| {
            conversation_ids.contains(offer.source_mail_id.as_str())
                && offer.account_id == mail.account_id
                && offer.recipient.eq_ignore_ascii_case(&recipient)
        })
        .collect::<Vec<_>>();

    for offer in offers.iter().filter(|offer| offer.draft_id.is_none()) {
        let offer_id = offer.id.clone();
        let fp = fingerprint.clone();
        let source_id = mail.id.clone();
        section = section.child(
            col()
                .key(format!("offer-saved-unchecked-{}", offer.id))
                .w_full()
                .gap(4.0)
                .padding(8.0)
                .radius(6.0)
                .fill(theme.raised)
                .child(
                    text(format!(
                        "Checked times · {} · {}",
                        offer.settings.time_zone,
                        if offer.google.is_empty() {
                            "Local-only; Google excluded"
                        } else {
                            "Selected Google calendars and all Emc² events"
                        }
                    ))
                    .font(TextStyle::new(12.0, 400.0))
                    .color(theme.text_secondary),
                )
                .children((!offer.google.is_empty()).then(|| {
                    offer_coverage_list(
                        state,
                        theme,
                        mail,
                        &offer.google,
                        format!("offer-saved-coverage-{}", offer.id),
                    )
                }))
                .child(offer_action(
                    theme,
                    kit,
                    format!("resume-offer-{}", offer.id),
                    "Resume checked offer",
                    false,
                    move |s: &mut AppState| {
                        if let Some(offer) = s
                            .calendar_offers
                            .iter()
                            .find(|offer| offer.id == offer_id)
                            .cloned()
                        {
                            s.offer_times.open = true;
                            s.offer_times.mail_id = Some(source_id.clone());
                            s.offer_times.preview_offer_id = Some(offer.id.clone());
                            s.offer_times.selected = offer.selected.clone().unwrap_or_default();
                            s.offer_times.error = None;
                            s.offer_times.days = [false; 7];
                            for day in &offer.settings.days {
                                if let Some(enabled) = s.offer_times.days.get_mut(*day as usize) {
                                    *enabled = true;
                                }
                            }
                            s.offer_times
                                .start
                                .replace_text(offer.settings.start.clone());
                            s.offer_times.end.replace_text(offer.settings.end.clone());
                            s.offer_times
                                .duration_minutes
                                .replace_text(offer.settings.duration_minutes.to_string());
                            s.offer_times
                                .buffer_minutes
                                .replace_text(offer.settings.buffer_minutes.to_string());
                            s.offer_times
                                .time_zone
                                .replace_text(offer.settings.time_zone.clone());
                            s.offer_times.local_only = offer.google.is_empty();
                            s.offer_times.included = offer.google.clone();
                            let _ = fp;
                        }
                    },
                )),
        );
    }

    for offer in offers.iter().filter(|offer| offer.draft_id.is_some()) {
        let mut saved = col()
            .key(format!("offer-saved-prepared-{}", offer.id))
            .w_full()
            .gap(5.0)
            .padding(8.0)
            .radius(6.0)
            .fill(theme.raised)
            .child(
                text(format!(
                    "Saved offered times · {} · {}",
                    offer.settings.time_zone,
                    if offer.google.is_empty() {
                        "Local-only; Google excluded"
                    } else {
                        "Selected Google calendars and all Emc² events"
                    }
                ))
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.text_secondary),
            )
            .child(
                text("Reply draft prepared. Review and send in the composer. Delivery is not confirmed here; a missing draft may have been sent or removed.")
                    .font(TextStyle::new(12.0, 400.0))
                    .color(theme.text_secondary)
                    .wrap(),
            )
            .child(
                text("Only book the time you have agreed. A reply never books automatically.")
                    .font(TextStyle::new(12.0, 500.0))
                    .color(theme.text)
                    .wrap(),
            )
            .children((!offer.google.is_empty()).then(|| {
                offer_coverage_list(
                    state,
                    theme,
                    mail,
                    &offer.google,
                    format!("offer-prepared-coverage-{}", offer.id),
                )
            }));
        if let Some(selected) = &offer.selected {
            for slot_index in selected {
                if let Some(slot) = offer.slots.get(*slot_index) {
                    let mut slot_row = row()
                        .key(format!("saved-offer-slot-{}-{slot_index}", offer.id))
                        .w_full()
                        .center_y()
                        .gap(8.0)
                        .child(
                            text(emc2_core::offered_time(slot, &offer.settings.time_zone))
                                .font(TextStyle::new(12.0, 400.0))
                                .color(theme.text)
                                .wrap()
                                .grow(1.0)
                                .min_w(0.0),
                        );
                    if let Some(zone) = &display_zone {
                        slot_row = slot_row.child(
                            text(format!(
                                "Recipient display: {}",
                                emc2_core::offered_time(slot, zone)
                            ))
                            .font(TextStyle::new(11.0, 400.0))
                            .color(theme.text_faint),
                        );
                    }
                    if offer.booking.is_none() {
                        let offer_id = offer.id.clone();
                        let source_id = mail.id.clone();
                        let fp = fingerprint.clone();
                        let index = *slot_index;
                        slot_row = slot_row.child(offer_action(
                            theme,
                            kit,
                            format!("book-offer-{}-{slot_index}", offer.id),
                            "Book agreed time",
                            false,
                            move |s: &mut AppState| {
                                if s.offer_times.pending.is_some() {
                                    return;
                                }
                                s.offer_times.pending = Some("book");
                                s.offer_times.error = None;
                                s.pending_commands.push(BackendCommand::BookOffer {
                                    offer_id: offer_id.clone(),
                                    source_mail_id: source_id.clone(),
                                    fingerprint: fp.clone(),
                                    slot: index,
                                });
                            },
                        ));
                    }
                    saved = saved.child(slot_row);
                }
            }
        }
        if let Some(booking) = &offer.booking {
            let event_id = booking.get("eventId").and_then(serde_json::Value::as_str);
            let booked = event_id.and_then(|id| {
                state
                    .calendar_events
                    .iter()
                    .find(|event| event.id == id)
                    .map(|event| event.title.clone())
            });
            saved = saved.child(
                text(booked.map_or_else(
                    || "The booked event was removed. No replacement will be created.".to_string(),
                    |title| format!("Booked event: {}", state.display_text(&title, Some(mail))),
                ))
                .font(TextStyle::new(12.0, 500.0))
                .color(theme.text_secondary),
            );
        } else {
            saved = saved.child(
                text("Booking rechecks busy data and saves one local event. Prepare an invitation or explicitly create on Google from its details to notify people.")
                    .font(TextStyle::new(11.5, 400.0))
                    .color(theme.text_faint)
                    .wrap(),
            );
        }
        section = section.child(saved);
    }

    if !open {
        return section;
    }

    let locked = state.offer_times.pending.is_some();
    let mut form = col()
        .key("offer-times-form")
        .w_full()
        .gap(9.0)
        .padding(10.0)
        .radius(8.0)
        .fill(theme.raised)
        .border(1.0, theme.line_subtle)
        .child(
            text("Choose times for a reviewed reply. Nothing is reserved or sent. All Emc² events are checked, across accounts.")
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.text_secondary)
                .wrap(),
        );
    let day_names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    if let Some(settings) = &state.availability_settings {
        form = form.child(
            text(format!(
                "{} minutes · {} · {} to {} · {} minute buffer · {}",
                settings.duration_minutes,
                settings
                    .days
                    .iter()
                    .map(|day| day_names[*day as usize])
                    .collect::<Vec<_>>()
                    .join(", "),
                settings.start,
                settings.end,
                settings.buffer_minutes,
                settings.time_zone
            ))
            .key("offer-preferences-summary")
            .font(TextStyle::new(12.0, 500.0))
            .color(theme.text)
            .wrap(),
        );
    } else {
        form = form.child(
            text("Save availability on this device before checking.")
                .key("offer-preferences-summary")
                .font(TextStyle::new(12.0, 500.0))
                .color(theme.text_secondary),
        );
    }
    let preferences_open = state.offer_times.preferences_open;
    form = form.child(
        text(if preferences_open {
            "Hide preferences"
        } else {
            "Edit preferences"
        })
        .key("offer-preferences-toggle")
        .role("button")
        .label(if preferences_open {
            "Hide preferences"
        } else {
            "Edit preferences"
        })
        .focusable(true)
        .font(TextStyle::new(12.0, 600.0))
        .color(theme.link)
        .on_press(|s: &mut AppState| {
            s.offer_times.preferences_open = !s.offer_times.preferences_open;
        }),
    );
    if preferences_open {
        let mut weekdays = row().key("offer-weekdays").gap(8.0).flex_wrap();
        for (day, name) in day_names.iter().enumerate() {
            weekdays = weekdays.child(
                Checkbox::new(state.offer_times.days[day])
                    .disabled(locked)
                    .label(*name)
                    .on_toggle(move |s: &mut AppState| {
                        if let Some(enabled) = s.offer_times.days.get_mut(day) {
                            *enabled = !*enabled;
                        }
                    })
                    .build(kit)
                    .key(format!("offer-weekday-{day}")),
            );
        }
        form = form
            .child(
                text("Availability on this device")
                    .font(TextStyle::new(12.5, 600.0))
                    .color(theme.text),
            )
            .child(weekdays)
            .child(
                row()
                    .key("offer-working-times")
                    .w_full()
                    .gap(8.0)
                    .flex_wrap()
                    .child(el().w(150.0).child(offer_input(
                        &state.offer_times.start,
                        "Working start",
                        "09:00",
                        "offer-start",
                        kit,
                        locked,
                        Some(crate::state::DateTimePickerTarget::OfferWorkingStart),
                        |s| &mut s.offer_times.start,
                    )))
                    .child(el().w(150.0).child(offer_input(
                        &state.offer_times.end,
                        "Working end",
                        "17:00",
                        "offer-end",
                        kit,
                        locked,
                        Some(crate::state::DateTimePickerTarget::OfferWorkingEnd),
                        |s| &mut s.offer_times.end,
                    )))
                    .child(el().w(150.0).child(offer_input(
                        &state.offer_times.duration_minutes,
                        "Meeting minutes",
                        "30",
                        "offer-duration",
                        kit,
                        locked,
                        None,
                        |s| &mut s.offer_times.duration_minutes,
                    )))
                    .child(el().w(150.0).child(offer_input(
                        &state.offer_times.buffer_minutes,
                        "Buffer minutes",
                        "0",
                        "offer-buffer",
                        kit,
                        locked,
                        None,
                        |s| &mut s.offer_times.buffer_minutes,
                    ))),
            )
            .child(offer_input(
                &state.offer_times.time_zone,
                "IANA time zone",
                "Europe/London",
                "offer-timezone",
                kit,
                locked,
                None,
                |s| &mut s.offer_times.time_zone,
            ))
            .child(offer_action(
                theme,
                kit,
                "save-availability".into(),
                "Save availability",
                false,
                |s: &mut AppState| match s.availability_from_offer_form() {
                    Ok(settings) => {
                        s.offer_times.pending = Some("settings");
                        s.offer_times.error = None;
                        s.pending_commands
                            .push(BackendCommand::SaveAvailabilitySettings(settings));
                    }
                    Err(error) => s.offer_times.error = Some(error),
                },
            ));
    }

    form = form
        .child(text("Dates and included calendars").font(TextStyle::new(12.5, 600.0)).color(theme.text))
        .child(
            row().key("offer-dates").w_full().gap(8.0).flex_wrap()
                .child(el().w(180.0).child(offer_input(&state.offer_times.first_day, "First offered day", "YYYY-MM-DD", "offer-first-day", kit,
                        locked,
                        Some(crate::state::DateTimePickerTarget::OfferFirstDay),
                        |s| &mut s.offer_times.first_day)))
                .child(el().w(180.0).child(offer_input(&state.offer_times.last_day, "Last offered day", "YYYY-MM-DD", "offer-last-day", kit,
                        locked,
                        Some(crate::state::DateTimePickerTarget::OfferLastDay),
                        |s| &mut s.offer_times.last_day))),
        )
        .child(
            text("Up to 31 local dates, 200 results. Select Google calendars explicitly. Every included read must succeed.")
                .font(TextStyle::new(11.5, 400.0))
                .color(theme.text_faint)
                .wrap(),
        )
        .child(
            Checkbox::new(state.offer_times.local_only)
                .disabled(locked)
                .label("Local-only mode: Google calendars are not checked")
                .on_toggle(|s: &mut AppState| {
                    s.offer_times.local_only = !s.offer_times.local_only;
                    if s.offer_times.local_only {
                        s.offer_times.included.clear();
                    }
                    s.offer_times.preview_offer_id = None;
                    s.offer_times.selected.clear();
                })
                .build(kit)
                .key("offer-local-only"),
        )
        .child(
            text(if state.offer_times.local_only {
                "Local-only: availability excludes every Google calendar."
            } else if state.offer_times.included.is_empty() {
                "No Google calendars selected. All Emc² events across accounts are still checked."
            } else {
                "Selected Google calendars and all Emc² events across accounts are checked."
            })
            .key("offer-coverage-status")
            .font(TextStyle::new(11.5, 400.0))
            .color(theme.text_secondary)
            .wrap(),
        )
        .child({
            let mut catalogs = col().key("offer-google-catalogs").w_full().gap(6.0);
            for account in state.accounts.iter().filter(|account| account.provider == Provider::Gmail) {
                let connection = state
                    .google_calendars
                    .iter()
                    .find(|connection| connection.account_id == account.id);
                let mut account_block = col()
                    .key(format!("offer-google-account-{}", account.id))
                    .w_full()
                    .gap(3.0)
                    .child(text(state.display_text(&account.email, Some(mail))).font(TextStyle::new(12.0, 600.0)).color(theme.text));
                if !connection.is_some_and(|connection| connection.free_busy_access) {
                    account_block = account_block.child(text("Needs free/busy consent. Reconnect explicitly in Calendar.").font(TextStyle::new(11.5, 400.0)).color(theme.text_secondary));
                } else if connection.is_some_and(|connection| connection.calendars.is_empty()) {
                    account_block = account_block.child(text("No calendar catalog. Connect and Sync explicitly in Calendar first.").font(TextStyle::new(11.5, 400.0)).color(theme.text_secondary));
                } else if let Some(connection) = connection {
                    for calendar in &connection.calendars {
                        let account_id = account.id.clone();
                        let calendar_id = calendar.id.clone();
                        let checked = state.offer_times.included.iter().any(|item| {
                            item.account_id == account.id && item.calendar_ids.contains(&calendar.id)
                        });
                        account_block = account_block.child(
                            Checkbox::new(checked)
                                .disabled(locked)
                                .label(state.display_text(&calendar.name, Some(mail)))
                                .on_toggle(move |s: &mut AppState| {
                                    s.offer_times.local_only = false;
                                    s.offer_times.preview_offer_id = None;
                                    s.offer_times.selected.clear();
                                    let mut items = s.offer_times.included.clone();
                                    let mut ids = items.iter().find(|item| item.account_id == account_id).map(|item| item.calendar_ids.clone()).unwrap_or_default();
                                    if ids.contains(&calendar_id) {
                                        ids.retain(|id| id != &calendar_id);
                                    } else {
                                        ids.push(calendar_id.clone());
                                    }
                                    items.retain(|item| item.account_id != account_id);
                                    if !ids.is_empty() {
                                        items.push(emc2_core::BusySelection { account_id: account_id.clone(), calendar_ids: ids });
                                    }
                                    s.offer_times.included = items;
                                })
                                .build(kit)
                                .key(format!("offer-google-calendar-{}-{}", account.id, calendar.id)),
                        );
                    }
                }
                catalogs = catalogs.child(account_block);
            }
            catalogs
        });
    if !state.offer_times.included.is_empty() {
        form = form.child(offer_coverage_list(
            state,
            theme,
            mail,
            &state.offer_times.included,
            "offer-selected-coverage".into(),
        ));
    }
    form = form.child(offer_input(
        &state.offer_times.recipient_zone,
        "Recipient IANA time zone (display only, optional)",
        "Europe/London",
        "offer-recipient-zone",
        kit,
        locked,
        None,
        |s| &mut s.offer_times.recipient_zone,
    ));
    let recipient_zone = state.offer_times.recipient_zone.text.trim();
    if !recipient_zone.is_empty() && recipient_zone.parse::<chrono_tz::Tz>().is_err() {
        form = form.child(
            text("Enter a valid IANA time zone, such as Europe/London, or leave it empty.")
                .key("offer-recipient-zone-error")
                .font(TextStyle::new(11.5, 500.0))
                .color(theme.danger),
        );
    }

    let check_label = if state.offer_times.pending == Some("check") {
        "Checking…"
    } else {
        "Check free times"
    };
    let source_id = mail.id.clone();
    let fp = fingerprint.clone();
    let first_day =
        chrono::NaiveDate::parse_from_str(state.offer_times.first_day.text.trim(), "%Y-%m-%d");
    let last_day =
        chrono::NaiveDate::parse_from_str(state.offer_times.last_day.text.trim(), "%Y-%m-%d");
    let dates_ready = match (first_day, last_day) {
        (Ok(first), Ok(last)) => first <= last && (last - first).num_days() < 31,
        _ => false,
    };
    let recipient_zone = state.offer_times.recipient_zone.text.trim();
    let recipient_zone_ready =
        recipient_zone.is_empty() || recipient_zone.parse::<chrono_tz::Tz>().is_ok();
    let settings_ready = state
        .availability_settings
        .as_ref()
        .is_some_and(|saved| state.availability_from_offer_form().ok().as_ref() == Some(saved));
    let coverage_ready = state.offer_times.local_only || !state.offer_times.included.is_empty();
    let check_disabled = state.offer_times.pending.is_some()
        || !dates_ready
        || !recipient_zone_ready
        || !settings_ready
        || !coverage_ready;
    form = form.child(offer_action_disabled(
        theme,
        kit,
        "check-free-times".into(),
        check_label,
        true,
        check_disabled,
        move |s: &mut AppState| {
            if s.offer_times.pending.is_some() {
                return;
            }
            if !s.offer_times.local_only && s.offer_times.included.is_empty() {
                s.offer_times.error = Some(
                    "Choose local-only mode or select Google calendars before checking.".into(),
                );
                return;
            }
            let recipient_zone = s.offer_times.recipient_zone.text.trim();
            if !recipient_zone.is_empty() && recipient_zone.parse::<chrono_tz::Tz>().is_err() {
                return;
            }
            let ready = s
                .availability_settings
                .as_ref()
                .is_some_and(|saved| s.availability_from_offer_form().ok().as_ref() == Some(saved));
            if !ready {
                s.offer_times.error =
                    Some("Save unchanged availability settings before checking.".into());
                return;
            }
            s.offer_times.pending = Some("check");
            s.offer_times.error = None;
            s.pending_commands.push(BackendCommand::CheckOfferTimes(
                emc2_core::OfferCheckInput {
                    id: uuid::Uuid::new_v4().to_string(),
                    source_mail_id: source_id.clone(),
                    fingerprint: fp.clone(),
                    first_day: s.offer_times.first_day.text.trim().to_string(),
                    last_day: s.offer_times.last_day.text.trim().to_string(),
                    google: s.offer_times.included.clone(),
                },
            ));
        },
    ));

    if let Some(offer) = state
        .offer_times
        .preview_offer_id
        .as_ref()
        .and_then(|id| state.calendar_offers.iter().find(|offer| &offer.id == id))
    {
        let mut results = col()
            .key(format!("offer-results-{}", offer.id))
            .w_full()
            .gap(6.0)
            .child(
                text(offer_snapshot_line(offer))
                    .font(TextStyle::new(11.5, 400.0))
                    .color(theme.text_secondary)
                    .wrap(),
            )
            .children((!offer.google.is_empty()).then(|| {
                offer_coverage_list(
                    state,
                    theme,
                    mail,
                    &offer.google,
                    format!("offer-result-coverage-{}", offer.id),
                )
            }));
        if offer.slots.is_empty() {
            results = results.child(
                text("No free slots in this range.")
                    .font(TextStyle::new(12.0, 500.0))
                    .color(theme.text_secondary),
            );
        } else {
            results = results.child(
                text("Choose up to 10 offered times")
                    .font(TextStyle::new(12.5, 600.0))
                    .color(theme.text),
            );
            let zone = offer
                .settings
                .time_zone
                .parse::<chrono_tz::Tz>()
                .unwrap_or(chrono_tz::UTC);
            let mut grouped: std::collections::BTreeMap<
                String,
                Vec<(usize, &emc2_core::BusyPeriod)>,
            > = std::collections::BTreeMap::new();
            for (index, slot) in offer.slots.iter().enumerate() {
                let day = chrono::DateTime::parse_from_rfc3339(&slot.start)
                    .map(|value| {
                        value
                            .with_timezone(&zone)
                            .format("%A, %B %-d, %Y")
                            .to_string()
                    })
                    .unwrap_or_else(|_| "Offered times".into());
                grouped.entry(day).or_default().push((index, slot));
            }
            for (day, slots) in grouped {
                let mut day_block = col()
                    .key(format!("offer-day-{}", day.replace(' ', "-")))
                    .w_full()
                    .gap(4.0)
                    .child(
                        text(day)
                            .font(TextStyle::new(12.0, 600.0))
                            .color(theme.text_secondary),
                    );
                for (index, slot) in slots {
                    let selected = state.offer_times.selected.contains(&index);
                    day_block = day_block.child(
                        row()
                            .key(format!("offer-choice-{index}"))
                            .w_full()
                            .center_y()
                            .gap(8.0)
                            .child(
                                Checkbox::new(selected)
                                    .label(emc2_core::offered_time(slot, &offer.settings.time_zone))
                                    .on_toggle(move |s: &mut AppState| {
                                        if s.offer_times.selected.contains(&index) {
                                            s.offer_times.selected.retain(|value| *value != index);
                                        } else if s.offer_times.selected.len() < 10 {
                                            s.offer_times.selected.push(index);
                                            s.offer_times.selected.sort_unstable();
                                        }
                                    })
                                    .build(kit)
                                    .key(format!("offer-choice-check-{index}")),
                            )
                            .children(display_zone.iter().map(|zone| {
                                text(format!(
                                    "Recipient display: {}",
                                    emc2_core::offered_time(slot, zone)
                                ))
                                .font(TextStyle::new(11.0, 400.0))
                                .color(theme.text_faint)
                            })),
                    );
                }
                results = results.child(day_block);
            }
        }
        let offer_id = offer.id.clone();
        let source_id = mail.id.clone();
        let fp = fingerprint.clone();
        results = results.child(offer_action(
            theme,
            kit,
            "prepare-offer-draft".into(),
            "Prepare offered-times reply draft",
            true,
            move |s: &mut AppState| {
                if s.offer_times.pending.is_some() {
                    return;
                }
                let ready = s
                    .calendar_offers
                    .iter()
                    .find(|offer| offer.id == offer_id)
                    .is_some_and(|offer| offer.draft_id.is_none())
                    && !s.offer_times.selected.is_empty();
                if !ready {
                    s.offer_times.error = Some("Choose at least one offered time.".into());
                    return;
                }
                let selected = s.offer_times.selected.clone();
                s.offer_times.pending = Some("draft");
                s.offer_times.error = None;
                s.pending_commands.push(BackendCommand::PrepareOfferDraft {
                    offer_id: offer_id.clone(),
                    source_mail_id: source_id.clone(),
                    fingerprint: fp.clone(),
                    selected,
                });
            },
        ));
        form = form.child(results);
    }
    if let Some(error) = &state.offer_times.error {
        form = form.child(
            text(state.display_text(error, Some(mail)))
                .key("offer-times-error")
                .font(TextStyle::new(12.0, 500.0))
                .color(theme.danger)
                .wrap(),
        );
    }
    section.child(form)
}

fn indented_message_content(content: El, indent: bool) -> El {
    if !indent {
        return content;
    }
    row()
        .w_full()
        .child(el().w(THREAD_CONTENT_INDENT).shrink())
        .child(col().grow(1.0).min_w(0.0).child(content))
}

fn selected_for_actions(theme: &Emc2Theme) -> El {
    text("Selected for actions")
        .font(TextStyle::new(11.5, 600.0))
        .color(theme.accent)
}

fn invitation_action_button(
    theme: &Emc2Theme,
    key: String,
    label: &'static str,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(28.0)
        .px(10.0)
        .center()
        .radius(6.0)
        .fill(theme.surface)
        .border(1.0, theme.line)
        .hover(theme.hover)
        .on_press(action)
        .child(
            text(label)
                .font(TextStyle::new(12.0, 600.0))
                .color(theme.text),
        )
}

fn invitation_panel(state: &AppState, theme: &Emc2Theme, mail: &Mail) -> Option<El> {
    let invitation = mail.invitation.as_ref()?;
    let typed = match invitation {
        MailInvitation::Ok { invitation } => {
            serde_json::from_value::<Invitation>(invitation.clone()).ok()
        }
        _ => None,
    };
    let (heading, mut lines) = match invitation {
        MailInvitation::Ok { invitation } => {
            let get = |key: &str| {
                invitation
                    .get(key)
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
            };
            let mut lines = vec![
                format!(
                    "Organizer: {}",
                    state.display_text(get("organizer"), Some(mail))
                ),
                format!("{} – {}", get("start"), get("end")),
            ];
            if !get("location").is_empty() {
                lines.push(format!(
                    "Location: {}",
                    state.display_text(get("location"), Some(mail))
                ));
            }
            if let Some(invitation) = typed.as_ref()
                && !invitation.attendees.is_empty()
            {
                lines.push(format!(
                    "Attendees: {}",
                    invitation
                        .attendees
                        .iter()
                        .map(|person| person.email.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            if !get("notes").is_empty() {
                lines.push(state.display_text(get("notes"), Some(mail)));
            }
            let sender_domain = mail
                .address
                .rsplit('@')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let organizer_domain = get("organizer")
                .rsplit('@')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if !sender_domain.is_empty()
                && !organizer_domain.is_empty()
                && sender_domain != organizer_domain
            {
                lines
                    .push("Review carefully: the organizer domain differs from the sender.".into());
            }
            (
                format!(
                    "Calendar invitation: {}",
                    state.display_text(get("title"), Some(mail))
                ),
                lines,
            )
        }
        MailInvitation::Invalid { reason } => (
            "Calendar invitation could not be read".to_string(),
            vec![format!("Invalid invitation: {reason}")],
        ),
        MailInvitation::Unsupported { reason } => (
            "Calendar invitation is unsupported".to_string(),
            vec![reason.clone()],
        ),
    };
    let mut content = col().gap(3.0).child(
        text(heading)
            .font(TextStyle::new(13.0, 600.0))
            .color(theme.text),
    );
    for line in lines.drain(..) {
        content = content.child(
            text(line)
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.text_secondary)
                .wrap(),
        );
    }

    if let Some(invitation) = typed {
        let fingerprint = emc2_core::invitation_fingerprint(mail);
        let account = state
            .accounts
            .iter()
            .find(|account| account.id == mail.account_id);
        let matches = account
            .map(|account| {
                state
                    .calendar_events
                    .iter()
                    .filter(|event| {
                        event.work_session.is_none()
                            && event.source == emc2_core::CalendarEventSource::Local
                            && event.account_id.as_deref() == Some(account.id.as_str())
                            && event.uid.as_deref() == Some(invitation.uid.as_str())
                            && event.organizer.as_deref().is_some_and(|organizer| {
                                organizer.eq_ignore_ascii_case(&invitation.organizer)
                            })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let current = (matches.len() == 1).then_some(matches[0]);
        let token = emc2_core::invitation_review_token(&fingerprint, current);
        let eligible = account.is_some_and(|account| {
            let own = account.email.eq_ignore_ascii_case(&account.email)
                && invitation
                    .attendees
                    .iter()
                    .any(|person| person.email.eq_ignore_ascii_case(&account.email));
            if invitation.method == InvitationMethod::Reply {
                invitation.organizer.eq_ignore_ascii_case(&account.email)
                    && invitation.attendees.len() == 1
                    && invitation.attendees[0]
                        .email
                        .eq_ignore_ascii_case(&mail.address)
            } else {
                invitation.organizer.eq_ignore_ascii_case(&mail.address) && own
            }
        });
        let google_match = account
            .filter(|account| account.provider == Provider::Gmail)
            .filter(|account| {
                state
                    .google_calendars
                    .iter()
                    .any(|connection| connection.account_id == account.id && connection.access)
            })
            .and_then(|account| {
                let mut matches = std::collections::BTreeMap::new();
                for window in state
                    .google_calendar_windows
                    .iter()
                    .filter(|window| window.account_id == account.id && !window.stale)
                {
                    for event in &window.events {
                        if event.uid.as_deref() == Some(invitation.uid.as_str())
                            && event.organizer.as_deref().is_some_and(|organizer| {
                                organizer.eq_ignore_ascii_case(&invitation.organizer)
                            })
                            && event.sequence.unwrap_or(0) == invitation.sequence
                            && event.attendees.iter().any(|person| {
                                person.self_person == Some(true)
                                    && person.email.eq_ignore_ascii_case(&account.email)
                            })
                        {
                            matches.insert(event.id.clone(), event.clone());
                        }
                    }
                }
                (matches.len() == 1).then(|| matches.into_values().next().expect("one match"))
            });
        if matches.len() > 1 {
            content = content.child(
                text("More than one event matches this message. Review the calendar.")
                    .font(TextStyle::new(12.0, 500.0))
                    .color(theme.danger),
            );
        } else if !eligible {
            content = content.child(
                text("The invitation identity does not match this account and sender.")
                    .font(TextStyle::new(12.0, 500.0))
                    .color(theme.danger),
            );
        } else if mail.direction == Some(MailDirection::Sent) {
            content = content.child(
                text("Sent calendar messages cannot be applied here.")
                    .font(TextStyle::new(12.0, 500.0))
                    .color(theme.danger),
            );
        } else {
            let needs_review = current.is_some() || invitation.method != InvitationMethod::Request;
            let reviewed = state.invitation_reviewed.contains(&fingerprint);
            if needs_review {
                let toggle_key = fingerprint.clone();
                let checked = reviewed;
                content = content.child(
                    row()
                        .key(format!("invitation-review-{}", mail.id))
                        .role("button")
                        .label("I reviewed this event and the proposed changes from an unverified sender.")
                        .focusable(true)
                        .gap(7.0)
                        .center_y()
                        .min_h(28.0)
                        .on_press(move |state: &mut AppState| {
                            if checked {
                                state.invitation_reviewed.remove(&toggle_key);
                            } else {
                                state.invitation_reviewed.insert(toggle_key.clone());
                            }
                        })
                        .child(
                            el().size(14.0, 14.0)
                                .radius(3.0)
                                .fill(if reviewed { theme.accent } else { theme.surface })
                                .border(1.0, if reviewed { theme.accent } else { theme.line })
                                .center()
                                .child(if reviewed {
                                    text("✓")
                                        .font(TextStyle::new(10.0, 700.0))
                                        .color(theme.accent_ink)
                                        .a11y_hidden()
                                } else {
                                    text("")
                                }),
                        )
                        .child(
                            text("I reviewed this event and the proposed changes from an unverified sender.")
                                .font(TextStyle::new(12.0, 400.0))
                                .color(theme.text_secondary)
                                .wrap(),
                        ),
                );
            }
            if !needs_review || reviewed {
                let mut actions = row()
                    .key(format!("invitation-actions-{}", mail.id))
                    .gap(6.0);
                if invitation.method == InvitationMethod::Request {
                    for (response, label) in [
                        (
                            InvitationResponse::Accepted,
                            "Accept and prepare reply draft",
                        ),
                        (
                            InvitationResponse::Tentative,
                            "Maybe and prepare reply draft",
                        ),
                        (
                            InvitationResponse::Declined,
                            "Decline and prepare reply draft",
                        ),
                    ] {
                        let mail_id = mail.id.clone();
                        let fp = fingerprint.clone();
                        let review = needs_review.then(|| token.clone());
                        actions = actions.child(invitation_action_button(
                            theme,
                            format!("invitation-{label}-{}", mail.id),
                            label,
                            move |state: &mut AppState| {
                                state.pending_commands.push(
                                    BackendCommand::PrepareInvitationReply {
                                        mail_id: mail_id.clone(),
                                        fingerprint: fp.clone(),
                                        response,
                                        review_token: review.clone(),
                                    },
                                );
                            },
                        ));
                    }
                    if let Some(google_event) = google_match.clone() {
                        let operations: Vec<_> = state
                            .calendar_operations
                            .iter()
                            .filter(|operation| {
                                operation.kind == "google-rsvp"
                                    && operation.account_id
                                        == google_event.account_id.as_deref().unwrap_or_default()
                                    && operation.event_id == google_event.id
                            })
                            .collect();
                        let unknown = operations
                            .iter()
                            .find(|operation| operation.state == "unknown")
                            .copied();
                        if let Some(operation) = unknown {
                            let source_matches = operation.source_mail_id.as_deref()
                                == Some(mail.id.as_str())
                                && operation.source_fingerprint.as_deref()
                                    == Some(fingerprint.as_str());
                            let op_request = operation.request_id.clone().unwrap_or_default();
                            let op_response = operation.response;
                            let mail_id = mail.id.clone();
                            let fp = fingerprint.clone();
                            content = content
                                .child(
                                    text("A Google action has an unknown outcome. No automatic retry is allowed.")
                                        .font(TextStyle::new(12.0, 500.0))
                                        .color(theme.danger)
                                        .wrap(),
                                )
                                .child(
                                    invitation_action_button(
                                        theme,
                                        format!("google-rsvp-reconcile-{}", mail.id),
                                        "Check submitted Google action",
                                        move |state: &mut AppState| {
                                            let Some(response) = op_response.and_then(|response| match response {
                                                emc2_core::CalendarResponse::Accepted => Some(InvitationResponse::Accepted),
                                                emc2_core::CalendarResponse::Tentative => Some(InvitationResponse::Tentative),
                                                emc2_core::CalendarResponse::Declined => Some(InvitationResponse::Declined),
                                                emc2_core::CalendarResponse::NeedsAction => None,
                                            }) else {
                                                state.status_note = Some("Submitted Google action details are incomplete.".into());
                                                return;
                                            };
                                            state.pending_commands.push(BackendCommand::GoogleInvitationRsvp {
                                                mail_id: mail_id.clone(),
                                                fingerprint: fp.clone(),
                                                response,
                                                request_id: op_request.clone(),
                                                reconcile: true,
                                            });
                                        },
                                    )
                                    .disabled(!source_matches),
                                );
                        } else {
                            let mut google_actions = row()
                                .key(format!("google-invitation-actions-{}", mail.id))
                                .gap(6.0);
                            for (response, label) in [
                                (
                                    InvitationResponse::Accepted,
                                    "Accept on Google and notify organizer",
                                ),
                                (
                                    InvitationResponse::Tentative,
                                    "Maybe on Google and notify organizer",
                                ),
                                (
                                    InvitationResponse::Declined,
                                    "Decline on Google and notify organizer",
                                ),
                            ] {
                                let mail_id = mail.id.clone();
                                let fp = fingerprint.clone();
                                google_actions = google_actions.child(invitation_action_button(
                                    theme,
                                    format!("google-invitation-{label}-{}", mail.id),
                                    label,
                                    move |state: &mut AppState| {
                                        state.pending_commands.push(
                                            BackendCommand::GoogleInvitationRsvp {
                                                mail_id: mail_id.clone(),
                                                fingerprint: fp.clone(),
                                                response,
                                                request_id: uuid::Uuid::new_v4().to_string(),
                                                reconcile: false,
                                            },
                                        );
                                    },
                                ));
                            }
                            content = content.child(google_actions);
                        }
                    } else {
                        content = content.child(
                            text("No unique cached Google event matches. You can prepare a local response draft.")
                                .font(TextStyle::new(11.5, 400.0))
                                .color(theme.text_muted)
                                .wrap(),
                        );
                    }
                    content = content.child(actions).child(
                        text("Local response saves an Emc² event and opens a reply for review. Nothing is sent automatically.")
                            .font(TextStyle::new(11.5, 400.0))
                            .color(theme.text_muted)
                            .wrap(),
                    );
                } else {
                    let mail_id = mail.id.clone();
                    let fp = fingerprint.clone();
                    content = content.child(invitation_action_button(
                        theme,
                        format!("invitation-apply-{}", mail.id),
                        "Apply to calendar",
                        move |state: &mut AppState| {
                            state
                                .pending_commands
                                .push(BackendCommand::ApplyCalendarMessage {
                                    mail_id: mail_id.clone(),
                                    fingerprint: fp.clone(),
                                    review_token: Some(token.clone()),
                                });
                        },
                    ));
                }
            }
        }
    }
    Some(
        col()
            .key(format!("invitation-{}", mail.id))
            .w_full()
            .padding(10.0)
            .gap(6.0)
            .radius(RADIUS_CONTROL)
            .fill(theme.raised)
            .border(1.0, theme.line_subtle)
            .child(content),
    )
}

fn message_header(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    selected: bool,
    collapsible: bool,
    conversation_ids: Vec<String>,
    conversation_index: usize,
) -> El {
    let id = mail.id.clone();
    let sender = state.display_text(&mail.sender, Some(mail));
    let address = state.display_text(&mail.address, Some(mail));
    let to_line = format!("To {}", state.display_text(&mail.to, Some(mail)));
    let cc_line = mail
        .cc
        .as_deref()
        .filter(|cc| !cc.trim().is_empty())
        .map(|cc| format!("Cc {}", state.display_text(cc, Some(mail))));

    let chevron: El = if collapsible {
        let toggle_id = id.clone();
        let key_ids = conversation_ids.clone();
        row()
            .key(format!("thread-collapse-{id}"))
            .role("button")
            .label(format!(
                "Collapse message from {}",
                state.display_text(&mail.sender, Some(mail))
            ))
            .focusable(true)
            .size(THREAD_CHEVRON_WIDTH, 24.0)
            .center()
            .radius(6.0)
            .hover(theme.hover)
            .on_press(move |s: &mut AppState| {
                s.expanded_thread_ids.remove(&toggle_id);
                if selected {
                    s.collapsed_thread_ids.insert(toggle_id.clone());
                }
            })
            .on_key(move |s: &mut AppState, event, tx| {
                conversation_item_key_handler(s, event, tx, &key_ids, conversation_index)
            })
            .child(
                icon(&icons::CHEVRON_DOWN, 14.0)
                    .color(theme.text_muted)
                    .a11y_hidden(),
            )
    } else {
        el().size(THREAD_CHEVRON_WIDTH, 24.0).center().child(
            icon(&icons::CHEVRON_DOWN, 14.0)
                .color(if collapsible {
                    theme.text_faint
                } else {
                    Color::TRANSPARENT
                })
                .a11y_hidden(),
        )
    };

    let mut timestamp = row().gap(6.0).center_y();
    if selected {
        timestamp = timestamp.child(selected_for_actions(theme));
    } else {
        timestamp = timestamp.child(select_for_actions(state, theme, mail));
    }
    timestamp = timestamp.child(
        text(short_date(mail.date, state.now_ms()))
            .font(TextStyle::new(theme.scaled(12.0), 400.0))
            .color(theme.text_muted),
    );

    row()
        .key(format!("reader-header-{id}"))
        .w_full()
        .gap(THREAD_COLUMN_GAP)
        .center_y()
        .child(chevron)
        .child(reader_avatar(state, theme, mail))
        .child({
            let mut from_text = col()
                .grow(1.0)
                .min_w(0.0)
                .shrink()
                .gap(1.0)
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(
                            text(sender)
                                .font(TextStyle::new(theme.scaled(14.0), 600.0))
                                .color(theme.text)
                                .truncate()
                                .shrink(),
                        )
                        .child(
                            text(address)
                                .font(TextStyle::new(theme.scaled(12.0), 400.0))
                                .color(theme.text_muted)
                                .truncate()
                                .shrink(),
                        ),
                )
                .child(
                    text(to_line)
                        .font(TextStyle::new(theme.scaled(12.0), 400.0))
                        .color(theme.text_muted)
                        .truncate(),
                );
            if let Some(cc_line) = cc_line {
                from_text = from_text.child(
                    text(cc_line)
                        .font(TextStyle::new(theme.scaled(12.0), 400.0))
                        .color(theme.text_muted)
                        .truncate(),
                );
            }
            from_text
        })
        .child(
            col().items_end().gap(2.0).child(timestamp).child(
                row()
                    .gap(2.0)
                    .child(header_action(
                        theme,
                        if mail.pinned.unwrap_or(false) {
                            &icons::STAR_ACTIVE
                        } else {
                            &icons::STAR
                        },
                        format!("reader-pin-{id}"),
                        "Pin",
                        mail.pinned.unwrap_or(false),
                        {
                            let id = id.clone();
                            move |s: &mut AppState| s.toggle_pin(&id)
                        },
                    ))
                    .child(header_action(
                        theme,
                        &icons::REPLY,
                        format!("reader-message-reply-{id}"),
                        "Reply",
                        false,
                        {
                            let id = id.clone();
                            move |s: &mut AppState| s.open_reply(&id, false, true)
                        },
                    ))
                    .child(header_action(
                        theme,
                        &icons::MORE,
                        format!("reader-message-more-{id}"),
                        "More message actions",
                        false,
                        {
                            let id = id.clone();
                            let anchor = format!("reader-message-more-{id}");
                            move |s: &mut AppState| {
                                s.open_reader_menu(
                                    &id,
                                    crate::state::MenuAnchor::Trigger(anchor.clone()),
                                )
                            }
                        },
                    )),
            ),
        )
}

fn reader_avatar(state: &AppState, theme: &Emc2Theme, mail: &Mail) -> El {
    let (fill, ink) = theme.avatar_colors(&mail.address);
    let sender = state.display_text(&mail.sender, Some(mail));
    let initial = if state.privacy_mode {
        "·".to_string()
    } else {
        sender
            .chars()
            .find(|ch| ch.is_alphanumeric())
            .unwrap_or('•')
            .to_uppercase()
            .to_string()
    };
    let logo = (!state.privacy_mode)
        .then(|| emc2_mail::logo_domain_for_address(&mail.address))
        .flatten()
        .and_then(|domain| state.logo_image(&domain));
    let content = if let Some(logo) = logo {
        el().pixels_fit(logo.pixels(), SurfaceFit::Fit)
            .w_full()
            .h_full()
            .padding(3.0)
            .a11y_hidden()
    } else {
        text(initial)
            .font(TextStyle::new(theme.scaled(14.0), 500.0))
            .color(ink)
            .a11y_hidden()
    };
    let radius = theme.avatar_radius(36.0);
    el().size(36.0, 36.0)
        .corners([
            radius.top_left,
            radius.top_right,
            radius.bottom_right,
            radius.bottom_left,
        ])
        .fill(if logo.is_some() {
            Color::p3(0.93, 0.93, 0.93)
        } else {
            fill
        })
        .center()
        .label(format!("Avatar for {sender}"))
        .child(content)
}

fn header_action(
    theme: &Emc2Theme,
    glyph: &'static rune::Icon,
    key: String,
    label: &'static str,
    active: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .size(30.0, 30.0)
        .center()
        .radius(RADIUS_CONTROL)
        .hover(theme.hover)
        .on_press(action)
        .child(
            icon(glyph, 18.0)
                .color(if active {
                    theme.pin
                } else {
                    theme.text_secondary
                })
                .a11y_hidden(),
        )
}

fn mail_notices(state: &AppState, theme: &Emc2Theme, mail: &Mail, selected: bool) -> Option<El> {
    let mut notices = Vec::new();
    if let Some(handled) = handled_notice(state, theme, mail, selected) {
        notices.push(handled);
    }
    if let Some(snoozed) = snoozed_notice(state, theme, mail, selected) {
        notices.push(snoozed);
    }
    if notices.is_empty() {
        return None;
    }
    Some(
        col()
            .key(format!("message-notices-{}", mail.id))
            .w_full()
            .gap(6.0)
            .children(notices),
    )
}

fn handled_notice(state: &AppState, theme: &Emc2Theme, mail: &Mail, selected: bool) -> Option<El> {
    let handled = mail.handled.as_ref()?;
    let mut notice = String::from("Handled ");
    match handled.by {
        MailHandledBy::You => notice.push_str("by you "),
        MailHandledBy::Autopilot => notice.push_str("by Inbox autopilot "),
        MailHandledBy::Agent => {
            notice.push_str("by ");
            notice.push_str(handled.agent_name.as_deref().unwrap_or("an assistant"));
            notice.push(' ');
        }
    }
    notice.push_str(&notice_time(handled.at));
    if let Some(reason) = handled
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
    {
        notice.push_str(": ");
        notice.push_str(reason);
    }
    let shown = state.display_text(&notice, Some(mail));
    let mut line = notice_line(theme, &shown);
    if selected {
        let id = mail.id.clone();
        line = line.child(notice_link(
            theme,
            format!("handled-return-{id}"),
            "Return to inbox",
            move |s: &mut AppState| unhandle_mail(s, &id),
        ));
    }
    Some(line)
}

fn snoozed_notice(state: &AppState, theme: &Emc2Theme, mail: &Mail, selected: bool) -> Option<El> {
    let until = mail.snoozed_until.filter(|until| *until > state.now_ms())?;
    let shown = state.display_text(
        &format!("Returns to Inbox {} (local time)", notice_time(until)),
        Some(mail),
    );
    let mut line = notice_line(theme, &shown);
    if selected {
        let return_id = mail.id.clone();
        line = line.child(notice_link(
            theme,
            format!("snooze-return-{return_id}"),
            "Return to inbox",
            move |s: &mut AppState| unsnooze_mail(s, &return_id),
        ));
        let change_id = mail.id.clone();
        line = line.child(notice_link(
            theme,
            format!("snooze-change-{change_id}"),
            "Change time",
            move |s: &mut AppState| {
                let anchor = format!("snooze-change-{change_id}");
                s.open_snooze_menu(&change_id, crate::state::MenuAnchor::Trigger(anchor))
            },
        ));
    }
    Some(line)
}

fn notice_line(theme: &Emc2Theme, content: &str) -> El {
    row().w_full().gap(4.0).center_y().child(
        text(content.to_string())
            .font(TextStyle::new(12.5, 400.0))
            .color(theme.text_secondary)
            .wrap()
            .grow(1.0)
            .min_w(0.0),
    )
}

fn notice_link(
    theme: &Emc2Theme,
    key: String,
    label: &'static str,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    text(label)
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .font(TextStyle::new(12.5, 600.0))
        .color(theme.link)
        .on_press(action)
}

fn notice_time(timestamp_ms: i64) -> String {
    Local
        .timestamp_millis_opt(timestamp_ms)
        .single()
        .map(|time| time.format("%b %d, %Y %H:%M").to_string())
        .unwrap_or_default()
}

const GMAIL_SYSTEM_LABELS: &[&str] = &[
    "INBOX",
    "SENT",
    "DRAFT",
    "SPAM",
    "TRASH",
    "UNREAD",
    "STARRED",
    "IMPORTANT",
    "CHAT",
    "CATEGORY_PERSONAL",
    "CATEGORY_SOCIAL",
    "CATEGORY_PROMOTIONS",
    "CATEGORY_UPDATES",
    "CATEGORY_FORUMS",
    "YELLOW_STAR",
    "ORANGE_STAR",
    "RED_STAR",
    "PURPLE_STAR",
    "BLUE_STAR",
    "GREEN_STAR",
    "RED_CIRCLE",
    "ORANGE_CIRCLE",
    "YELLOW_CIRCLE",
    "GREEN_CIRCLE",
    "BLUE_CIRCLE",
    "PURPLE_CIRCLE",
];

fn natural_label_text(id: &str) -> String {
    id.split('-')
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn provider_label_chips(state: &AppState, theme: &Emc2Theme, kit: &Kit, mail: &Mail) -> Option<El> {
    let account = state
        .accounts
        .iter()
        .find(|account| account.id == mail.account_id)?;
    if account.provider != Provider::Gmail {
        return None;
    }
    let mut labels = Vec::new();
    for id in mail.label_ids.as_deref().unwrap_or(&[]) {
        let id = id.trim();
        if id.is_empty() || GMAIL_SYSTEM_LABELS.contains(&id) {
            continue;
        }
        let fallback = natural_label_text(id);
        let name = state
            .labels
            .iter()
            .find(|label| label.account_id == mail.account_id && label.id == id)
            .map(|label| label.name.as_str())
            .unwrap_or(fallback.as_str());
        let shown = state.display_text(name, Some(mail));
        if !labels.contains(&shown) {
            labels.push(shown);
        }
    }
    let mut chips = row()
        .key(format!("message-labels-{}", mail.id))
        .w_full()
        .gap(6.0)
        .center_y()
        .flex_wrap()
        .pt(4.0);
    if labels.is_empty() {
        chips = chips.child(
            text(state.display_text("No labels", Some(mail)))
                .font(TextStyle::new(12.5, 400.0))
                .color(theme.text_muted),
        );
    } else {
        for label in labels {
            chips = chips.child(chip(theme, &label, theme.hover, theme.text_secondary));
        }
    }
    let edit_id = mail.id.clone();
    chips = chips.child(
        Button::new("Edit labels")
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Small)
            .on_press(move |state: &mut AppState| {
                state.dialog = Some(DialogKind::GmailLabels(edit_id.clone()));
            })
            .build(kit)
            .key(format!("edit-labels-{}", mail.id)),
    );
    Some(chips)
}

fn attachment_list(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    attachments: &[emc2_core::MailAttachment],
) -> El {
    let mut list = col().key("reader-attachments").w_full().gap(4.0);
    for (index, attachment) in attachments.iter().enumerate() {
        let key = format!("attachment-download-{}", attachment.id);
        const DOWNLOAD_LIMIT: u64 = 25 * 1024 * 1024;
        let oversized =
            attachment.size > DOWNLOAD_LIMIT && attachment.size_is_estimate != Some(true);
        let download_key = format!("{}:{}", mail.id, attachment.id);
        let download_busy = state.attachment_downloads_busy.contains(&download_key);
        let display_filename = if attachment.filename.trim().is_empty() {
            format!("Attachment {}", index + 1)
        } else {
            attachment.filename.clone()
        };
        let size_text = format!(
            "({}{} KB)",
            if attachment.size_is_estimate == Some(true) {
                "~"
            } else {
                ""
            },
            attachment.size.div_ceil(1024)
        );
        let download: El = if download_busy {
            let mail_id = mail.id.clone();
            let attachment_id = attachment.id.clone();
            row()
                .gap(6.0)
                .center_y()
                .child(
                    text("Loading attachment…")
                        .font(TextStyle::new(11.5, 400.0))
                        .color(theme.text_muted),
                )
                .child(
                    row()
                        .key(format!("attachment-cancel-{}", attachment.id))
                        .role("button")
                        .label(format!("Cancel download {}", attachment.filename))
                        .focusable(true)
                        .h(26.0)
                        .px(8.0)
                        .center()
                        .radius(6.0)
                        .hover(theme.hover)
                        .on_press(move |state: &mut AppState| {
                            state
                                .attachment_downloads_busy
                                .remove(&format!("{mail_id}:{attachment_id}"));
                            state
                                .pending_commands
                                .push(BackendCommand::CancelAttachmentDownload {
                                    mail_id: mail_id.clone(),
                                    attachment_id: attachment_id.clone(),
                                });
                        })
                        .child(
                            text("Cancel download")
                                .font(TextStyle::new(12.0, 500.0))
                                .color(theme.link),
                        ),
                )
        } else if oversized {
            text("Over 25 MB download limit")
                .font(TextStyle::new(11.5, 400.0))
                .color(theme.text_muted)
        } else if attachment.unavailable == Some(true) {
            let mail_id = mail.id.clone();
            let attachment_id = attachment.id.clone();
            let filename = if attachment.filename.trim().is_empty() {
                format!("attachment-{}", index + 1)
            } else {
                attachment.filename.clone()
            };
            row()
                .key(key.clone())
                .role("button")
                .label(format!("Download {}", attachment.filename))
                .focusable(true)
                .h(26.0)
                .px(8.0)
                .center()
                .radius(6.0)
                .hover(theme.hover)
                .on_press(move |state: &mut AppState| {
                    let path = crate::downloads::browser_download_path(&filename);
                    state
                        .attachment_downloads_busy
                        .insert(format!("{mail_id}:{attachment_id}"));
                    state
                        .pending_commands
                        .push(BackendCommand::DownloadAttachment {
                            mail_id: mail_id.clone(),
                            attachment_id: attachment_id.clone(),
                            path,
                        });
                })
                .child(icon(&icons::DOWNLOAD, 13.0).color(theme.link).a11y_hidden())
                .child(
                    text("Download")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(theme.link),
                )
        } else if attachment.content.is_some() {
            let mail_id = mail.id.clone();
            let attachment_id = attachment.id.clone();
            let filename = if attachment.filename.trim().is_empty() {
                format!("attachment-{}", index + 1)
            } else {
                attachment.filename.clone()
            };
            row()
                .key(key)
                .role("button")
                .label(format!("Download {}", attachment.filename))
                .focusable(true)
                .h(26.0)
                .px(8.0)
                .center()
                .radius(6.0)
                .hover(theme.hover)
                .on_press(move |state: &mut AppState| {
                    state.pending_commands.push(BackendCommand::SaveAttachment {
                        mail_id: mail_id.clone(),
                        attachment_id: attachment_id.clone(),
                        path: crate::downloads::browser_download_path(&filename),
                    });
                })
                .child(icon(&icons::DOWNLOAD, 13.0).color(theme.link).a11y_hidden())
                .child(
                    text("Download")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(theme.link),
                )
        } else {
            let mail_id = mail.id.clone();
            let attachment_id = attachment.id.clone();
            let filename = if attachment.filename.trim().is_empty() {
                format!("attachment-{}", index + 1)
            } else {
                attachment.filename.clone()
            };
            row()
                .key(key)
                .role("button")
                .label(format!("Download {}", attachment.filename))
                .focusable(true)
                .h(26.0)
                .px(8.0)
                .center()
                .radius(6.0)
                .hover(theme.hover)
                .on_press(move |state: &mut AppState| {
                    state.pending_commands.push(BackendCommand::SaveAttachment {
                        mail_id: mail_id.clone(),
                        attachment_id: attachment_id.clone(),
                        path: crate::downloads::browser_download_path(&filename),
                    });
                })
                .child(icon(&icons::DOWNLOAD, 13.0).color(theme.link).a11y_hidden())
                .child(
                    text("Download")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(theme.link),
                )
        };
        let preview_key = format!("attachment-preview:{}:{}", mail.id, attachment.id);
        let image_type = matches!(
            attachment.content_type.to_ascii_lowercase().as_str(),
            "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp" | "image/avif"
        );
        let can_preview =
            image_type && attachment.size <= 524_288 && attachment.unavailable != Some(true);
        let preview_open = state.attachment_previews.contains(&preview_key);
        let preview_button: Option<El> = (can_preview && !download_busy).then(|| {
            let mail_id = mail.id.clone();
            let attachment_id = attachment.id.clone();
            let key = preview_key.clone();
            let label = if preview_open {
                "Hide preview"
            } else {
                "Preview"
            };
            row()
                .key(format!("attachment-preview-button-{}", attachment.id))
                .role("button")
                .label(format!("{} {}", label, attachment.filename))
                .focusable(true)
                .h(26.0)
                .px(8.0)
                .center()
                .radius(6.0)
                .hover(theme.hover)
                .on_press(move |state: &mut AppState| {
                    if state.attachment_previews.contains(&key) {
                        state.attachment_previews.remove(&key);
                        state.remote_images.remove(&key);
                    } else {
                        state.attachment_previews.insert(key.clone());
                        if !state.remote_images.contains_key(&key) {
                            state
                                .remote_images
                                .insert(key.clone(), crate::state::RemoteImageLoad::Loading);
                            state
                                .pending_commands
                                .push(BackendCommand::LoadAttachmentPreview {
                                    mail_id: mail_id.clone(),
                                    attachment_id: attachment_id.clone(),
                                    key: key.clone(),
                                });
                        }
                    }
                })
                .child(
                    text(label)
                        .font(TextStyle::new(12.0, 500.0))
                        .color(theme.link),
                )
        });
        let actions = row()
            .key(format!("attachment-actions-{}", attachment.id))
            .gap(4.0)
            .center_y()
            .children(preview_button.into_iter().chain([download]));

        list = list.child(
            row()
                .key(format!("attachment-{}", attachment.id))
                .w_full()
                .h(36.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(RADIUS_CONTROL)
                .fill(theme.raised)
                .child(
                    icon(&icons::ATTACH, 15.0)
                        .color(theme.text_muted)
                        .a11y_hidden(),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .shrink()
                        .child(
                            text(display_filename.clone())
                                .font(TextStyle::new(12.5, 500.0))
                                .color(theme.text)
                                .truncate(),
                        )
                        .child(
                            text(if attachment.unavailable == Some(true) {
                                format!(
                                    "{} · {}",
                                    size_text,
                                    if attachment.size > 524_288 {
                                        "Large attachment not downloaded yet"
                                    } else {
                                        "Attachment not downloaded within the import limits"
                                    }
                                )
                            } else {
                                size_text.clone()
                            })
                            .font(TextStyle::new(11.5, 400.0))
                            .color(theme.text_muted)
                            .truncate(),
                        ),
                )
                .child(actions),
        );
        if attachment.size_is_estimate != Some(true) && attachment.size > DOWNLOAD_LIMIT {
            list = list.child(
                text("Download limit: 25 MiB. Open this attachment in your provider.")
                    .key(format!("attachment-limit-{}", attachment.id))
                    .font(TextStyle::new(11.5, 400.0))
                    .color(theme.text_muted)
                    .px(8.0),
            );
        }
        if preview_open {
            let mut preview = col()
                .key(format!("attachment-preview-panel-{}", attachment.id))
                .w_full()
                .gap(4.0)
                .px(8.0)
                .pb(6.0);
            if state.privacy_mode {
                preview = preview.child(
                    text("Preview pixels may contain personal information.")
                        .font(TextStyle::new(11.5, 400.0))
                        .color(theme.text_muted),
                );
            }
            if let Some(image) = state.remote_image(&preview_key) {
                let height = image
                    .intrinsic_size()
                    .map(|[width, height]| {
                        if width > 0.0 {
                            (560.0 * height / width).clamp(24.0, 420.0)
                        } else {
                            180.0
                        }
                    })
                    .unwrap_or(180.0);
                preview = preview.child(
                    el().pixels_fit(image.pixels(), SurfaceFit::Fit)
                        .w_full()
                        .max_w(560.0)
                        .h(height)
                        .radius(RADIUS_CONTROL)
                        .fill(theme.raised),
                );
            } else {
                let message = if state.remote_image_failed(&preview_key) {
                    "Image preview is unavailable. Download the file to open it."
                } else {
                    "Loading attachment…"
                };
                preview = preview.child(
                    text(message)
                        .font(TextStyle::new(11.5, 400.0))
                        .color(theme.text_muted),
                );
            }
            list = list.child(preview);
        }
    }
    list
}

fn html_dimension(value: &str) -> Option<f32> {
    let value = value.trim();
    if let Ok(number) = value.parse::<f32>() {
        return (number > 0.0 && number <= 1200.0).then_some(number);
    }
    css_length(value).filter(|number| *number > 0.0 && *number <= 1200.0)
}

#[cfg(test)]
fn linkified_plain_text(value: &str, theme: &Emc2Theme) -> (String, Vec<Span>, Vec<Link>) {
    linkified_plain_text_privacy(value, theme, None, None)
}

fn linkified_plain_text_privacy(
    value: &str,
    theme: &Emc2Theme,
    state: Option<&AppState>,
    mail: Option<&Mail>,
) -> (String, Vec<Span>, Vec<Link>) {
    let mut content = String::new();
    let mut spans = Vec::new();
    let mut links = Vec::new();
    let mut last = 0usize;
    let mut scan = 0usize;

    while scan < value.len() {
        let rest = &value[scan..];
        let http = rest.find("http://");
        let https = rest.find("https://");
        let found = match (http, https) {
            (Some(a), Some(b)) => scan + a.min(b),
            (Some(a), None) => scan + a,
            (None, Some(b)) => scan + b,
            (None, None) => break,
        };
        if found > 0 {
            let previous = value[..found].chars().next_back().unwrap_or(' ');
            if previous.is_alphanumeric() || matches!(previous, '_' | ':' | '/') {
                scan = found + 4;
                continue;
            }
        }

        let mut end = value.len();
        for (index, ch) in value[found..].char_indices() {
            if ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'' | '“' | '”' | '‘' | '’')
            {
                end = found + index;
                break;
            }
        }
        let mut url_end = end;
        loop {
            let url = &value[found..url_end];
            if url.is_empty() {
                break;
            }
            let trailing = url
                .chars()
                .next_back()
                .is_some_and(|ch| matches!(ch, '.' | ',' | ';' | ':' | '!' | '?'));
            let parentheses = url.matches(')').count() as isize - url.matches('(').count() as isize;
            let brackets = url.matches(']').count() as isize - url.matches('[').count() as isize;
            let unbalanced_close =
                (url.ends_with(')') && parentheses > 0) || (url.ends_with(']') && brackets > 0);
            if !trailing && !unbalanced_close {
                break;
            }
            url_end -= url.chars().next_back().map(char::len_utf8).unwrap_or(0);
        }
        scan = end.max(found + 8);
        if url_end <= found + 8 {
            continue;
        }
        let url = &value[found..url_end];
        let Some(canonical) = mail_link(url) else {
            continue;
        };

        let before = &value[last..found];
        if let (Some(state), Some(mail)) = (state, mail) {
            content.push_str(&state.display_text(before, Some(mail)));
        } else {
            content.push_str(before);
        }
        let private = state
            .zip(mail)
            .is_some_and(|(state, mail)| state.privacy_mode && private_url(state, mail, url));
        let shown = if private {
            "Private link hidden"
        } else {
            canonical.as_str()
        };
        let start_offset = content.len();
        content.push_str(shown);
        let end_offset = content.len();
        if !private {
            spans.push(
                Span::new(start_offset, end_offset)
                    .color(theme.link)
                    .underline(theme.link),
            );
            links.push(Link::new(start_offset..end_offset, canonical.clone()).href(canonical));
        }
        last = url_end;
    }
    let tail = &value[last.min(value.len())..];
    if let (Some(state), Some(mail)) = (state, mail) {
        content.push_str(&state.display_text(tail, Some(mail)));
    } else {
        content.push_str(tail);
    }
    (content, spans, links)
}

fn short_date(date_ms: i64, now_ms: i64) -> String {
    let Some(date) = Utc.timestamp_millis_opt(date_ms).single() else {
        return String::new();
    };
    let day = 86_400_000_i64;
    if date_ms.div_euclid(day) == now_ms.div_euclid(day) {
        date.format("%H:%M").to_string()
    } else {
        date.format("%b %d, %Y").to_string()
    }
}

fn mail_body(state: &AppState, theme: &Emc2Theme, mail: &Mail) -> El {
    let attachments = mail.attachments.as_deref().unwrap_or(&[]);
    if let Some(Some(html)) = mail.html.as_ref()
        && renders_formatted(html, attachments)
        && let Some(styled) = parse_styled_mail_content(html, 560.0)
        && is_formatted_content(&styled.nodes, attachments)
    {
        let nodes = styled.nodes;
        let mut body = col()
            .key(format!("html-body-{}", mail.id))
            .w_full()
            .gap(10.0);
        if !styled.root_style.is_empty() {
            let mut root_attributes = std::collections::BTreeMap::new();
            root_attributes.insert(
                CASCADE_ATTRIBUTE.into(),
                styled
                    .root_style
                    .iter()
                    .map(|(name, value)| format!("{}:{value}", name))
                    .collect::<Vec<_>>()
                    .join(";"),
            );
            body = sender_block(body, &root_attributes, theme);
        }
        for node in &nodes {
            for element in render_html_node(state, theme, mail, node) {
                body = body.child(element);
            }
        }
        return body;
    }
    let mut body = plain_body(state, theme, mail);
    if mail.html.is_some()
        || mail
            .images
            .as_deref()
            .is_some_and(|images| !images.is_empty())
    {
        body = body.child(image_gallery(state, theme, mail));
    }
    body
}

#[derive(Clone, Copy, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    mono: bool,
    link: bool,
    weight: Option<f32>,
    size: Option<f32>,
    color: Option<Color>,
    background: Option<Color>,
    underline: bool,
}

fn sender_css_attributes(
    attributes: &std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    let mut declarations = Vec::new();
    if let Some(background) = attributes.get("bgcolor") {
        declarations.push(format!("background-color:{background}"));
    }
    if let Some(color) = attributes.get("color") {
        declarations.push(format!("color:{color}"));
    }
    for attribute in ["width", "height"] {
        if let Some(value) = attributes.get(attribute) {
            let value = if value.chars().all(|ch| ch.is_ascii_digit()) {
                format!("{value}px")
            } else {
                value.clone()
            };
            declarations.push(format!("{attribute}:{value}"));
        }
    }
    if let Some(align) = attributes.get("align")
        && matches!(align.as_str(), "left" | "center" | "right" | "justify")
    {
        declarations.push(format!("text-align:{align}"));
    }
    if let Some(cascade) = attributes.get(CASCADE_ATTRIBUTE) {
        declarations.push(cascade.clone());
    }
    if let Some(style) = attributes.get("style") {
        declarations.push(style.clone());
    }
    mail_style(&declarations.join(";"))
}

fn sender_inline_style(
    attributes: &std::collections::BTreeMap<String, String>,
    mut base: InlineStyle,
) -> InlineStyle {
    let style = sender_css_attributes(attributes);
    if style.is_empty() {
        return base;
    }
    if let Some(weight) = style.get("fontWeight") {
        base.weight = match weight.as_str() {
            "normal" => Some(400.0),
            "bold" => Some(700.0),
            value => value
                .parse::<f32>()
                .ok()
                .filter(|value| (100.0..=900.0).contains(value)),
        };
    }
    if matches!(
        style.get("fontStyle").map(String::as_str),
        Some("italic" | "oblique")
    ) {
        base.italic = true;
    }
    if let Some(size) = style.get("fontSize").and_then(|value| css_length(value)) {
        base.size = Some(size.clamp(9.0, 42.0));
    }
    if let Some(size) = attributes.get("size")
        && matches!(size.as_str(), "1" | "2" | "3" | "4" | "5" | "6" | "7")
    {
        base.size = Some(
            [10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 42.0][size.parse::<usize>().unwrap_or(3) - 1],
        );
    }
    if let Some(color) = style.get("color").and_then(|value| css_color(value)) {
        base.color = Some(color);
    }
    if let Some(background) = style
        .get("backgroundColor")
        .and_then(|value| css_color(value))
    {
        base.background = Some(background);
    }
    if matches!(
        style.get("textDecoration").map(String::as_str),
        Some("underline")
    ) {
        base.underline = true;
    }
    base
}

fn contrast_ratio(first: Color, second: Color) -> f32 {
    let bright = first.luminance().max(second.luminance());
    let dark = first.luminance().min(second.luminance());
    (bright + 0.05) / (dark + 0.05)
}

fn readable_sender_color(color: Color, background: Color, fallback: Color) -> Color {
    if contrast_ratio(color, background) >= 2.4 {
        color
    } else {
        fallback
    }
}

fn css_length(value: &str) -> Option<f32> {
    value.strip_suffix("px")?.parse::<f32>().ok()
}

fn css_color(value: &str) -> Option<Color> {
    let value = value.trim().to_ascii_lowercase();
    if value.starts_with('#') {
        return rune::color::hex(&value);
    }
    if let Some(inner) = value
        .strip_prefix("rgb(")
        .and_then(|inner| inner.strip_suffix(')'))
    {
        let parts: Vec<f32> = inner
            .split(',')
            .filter_map(|part| part.trim().parse::<f32>().ok())
            .collect();
        if parts.len() == 3 && parts.iter().all(|part| (0.0..=255.0).contains(part)) {
            return Some(Color {
                r: parts[0] / 255.0,
                g: parts[1] / 255.0,
                b: parts[2] / 255.0,
                a: 1.0,
            });
        }
    }
    match value.as_str() {
        "black" => Some(Color::BLACK),
        "white" => Some(Color::WHITE),
        "red" => rune::color::hex("#ff0000"),
        "green" => rune::color::hex("#008000"),
        "blue" => rune::color::hex("#0000ff"),
        "gray" | "grey" => rune::color::hex("#808080"),
        "silver" => rune::color::hex("#c0c0c0"),
        "orange" => rune::color::hex("#ffa500"),
        "purple" => rune::color::hex("#800080"),
        "yellow" => rune::color::hex("#ffff00"),
        _ => None,
    }
}

struct InlineOut {
    content: String,
    spans: Vec<Span>,
    links: Vec<Link>,
}

impl InlineOut {
    fn new() -> Self {
        Self {
            content: String::new(),
            spans: Vec::new(),
            links: Vec::new(),
        }
    }
}

fn render_html_node(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    node: &MailContentNode,
) -> Vec<El> {
    let MailContentNode::Element {
        tag,
        attributes,
        children,
    } = node
    else {
        let mut out = InlineOut::new();
        append_text(
            state,
            mail,
            &mut out,
            node_text(node),
            InlineStyle::default(),
            None,
            theme,
        );
        return vec![inline_paragraph(
            out,
            theme,
            TextStyle::new(15.0, 400.0).lh(24.0),
        )];
    };
    match tag.as_str() {
        "br" => vec![el().h(8.0)],
        "hr" => vec![hairline(theme.line_subtle).w_full()],
        "img" => vec![image_block(state, theme, mail, attributes)],
        "blockquote" => {
            let inner = render_html_children(state, theme, mail, children);
            vec![
                row().w_full().child(el().w(2.0).fill(theme.accent)).child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .pl(12.0)
                        .py(4.0)
                        .gap(8.0)
                        .children(inner),
                ),
            ]
        }
        "pre" => vec![pre_block(state, theme, mail, children)],
        "ul" | "ol" => vec![list_block(state, theme, mail, children, tag == "ol")],
        "table" => vec![table_block(state, theme, mail, attributes, children)],
        "thead" | "tbody" | "tfoot" | "tr" | "td" | "th" | "caption" | "colgroup" | "col" => {
            render_html_children(state, theme, mail, children)
        }
        _ => {
            if children.iter().any(contains_image) {
                return render_mixed_children(
                    state,
                    theme,
                    mail,
                    children,
                    InlineStyle::default(),
                    None,
                );
            }
            if children.iter().any(is_block_html_node) {
                let rendered = render_html_children(state, theme, mail, children);
                return vec![sender_block(
                    col().w_full().gap(8.0).children(rendered),
                    attributes,
                    theme,
                )];
            }
            let mut out = InlineOut::new();
            for child in children {
                append_inline(
                    state,
                    theme,
                    mail,
                    &mut out,
                    child,
                    InlineStyle::default(),
                    None,
                );
            }
            let size = match tag.as_str() {
                "h1" => 24.0,
                "h2" => 21.0,
                "h3" => 18.0,
                "h4" | "h5" | "h6" => 16.0,
                _ => 15.0,
            };
            let weight = if tag.starts_with('h') { 650.0 } else { 400.0 };
            if out.content.trim().is_empty() && out.links.is_empty() {
                Vec::new()
            } else {
                let mut font = TextStyle::new(size, weight).lh(size * 1.45);
                let style = Some(sender_css_attributes(attributes));
                if let Some(line_height) = style
                    .as_ref()
                    .and_then(|style| style.get("lineHeight"))
                    .and_then(|value| css_line_height(value, size))
                {
                    font = font.lh(line_height);
                }
                vec![sender_block(
                    inline_paragraph(out, theme, font),
                    attributes,
                    theme,
                )]
            }
        }
    }
}

fn is_block_html_node(node: &MailContentNode) -> bool {
    let MailContentNode::Element { tag, .. } = node else {
        return false;
    };
    matches!(
        tag.as_str(),
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "center"
            | "dd"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "figcaption"
            | "figure"
            | "footer"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "img"
            | "li"
            | "main"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "ul"
    )
}

fn render_html_children(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    children: &[MailContentNode],
) -> Vec<El> {
    let mut rendered = Vec::new();
    for child in children {
        rendered.extend(render_html_node(state, theme, mail, child));
    }
    if rendered.is_empty() {
        let mut out = InlineOut::new();
        for child in children {
            append_inline(
                state,
                theme,
                mail,
                &mut out,
                child,
                InlineStyle::default(),
                None,
            );
        }
        if !out.content.trim().is_empty() {
            rendered.push(inline_paragraph(
                out,
                theme,
                TextStyle::new(15.0, 400.0).lh(24.0),
            ));
        }
    }
    rendered
}

fn node_text(node: &MailContentNode) -> &str {
    match node {
        MailContentNode::Text(text) => text,
        MailContentNode::Element { .. } => "",
    }
}

fn contains_image(node: &MailContentNode) -> bool {
    match node {
        MailContentNode::Text(_) => false,
        MailContentNode::Element { tag, children, .. } => {
            tag == "img" || children.iter().any(contains_image)
        }
    }
}

fn inline_context(
    state: &AppState,
    mail: &Mail,
    tag: &str,
    attributes: &std::collections::BTreeMap<String, String>,
    mut style: InlineStyle,
    link_url: Option<String>,
) -> (InlineStyle, Option<String>) {
    style.bold |= matches!(
        tag,
        "strong" | "b" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
    );
    style.italic |= matches!(tag, "em" | "i");
    style.mono |= tag == "code";
    style = sender_inline_style(attributes, style);
    let mut next_link = link_url;
    if tag == "a"
        && let Some(raw_href) = attributes.get("href")
        && let Some(href) = mail_link(raw_href)
        && !private_url(state, mail, raw_href)
        && !private_url(state, mail, &href)
    {
        style.link = true;
        next_link = Some(href);
    }
    (style, next_link)
}

fn push_mixed_paragraph(rendered: &mut Vec<El>, out: &mut InlineOut, theme: &Emc2Theme) {
    if out.content.trim().is_empty() {
        *out = InlineOut::new();
        return;
    }
    let paragraph = std::mem::replace(out, InlineOut::new());
    rendered.push(inline_paragraph(
        paragraph,
        theme,
        TextStyle::new(15.0, 400.0).lh(24.0),
    ));
}

fn render_mixed_children(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    children: &[MailContentNode],
    style: InlineStyle,
    link_url: Option<String>,
) -> Vec<El> {
    let mut rendered = Vec::new();
    let mut out = InlineOut::new();
    for child in children {
        if !contains_image(child) {
            append_inline(state, theme, mail, &mut out, child, style, link_url.clone());
            continue;
        }

        push_mixed_paragraph(&mut rendered, &mut out, theme);
        let MailContentNode::Element {
            tag,
            attributes,
            children: nested,
        } = child
        else {
            continue;
        };
        if tag == "img" {
            rendered.push(image_block(state, theme, mail, attributes));
        } else {
            let (nested_style, nested_link) =
                inline_context(state, mail, tag, attributes, style, link_url.clone());
            rendered.extend(render_mixed_children(
                state,
                theme,
                mail,
                nested,
                nested_style,
                nested_link,
            ));
        }
    }
    push_mixed_paragraph(&mut rendered, &mut out, theme);
    rendered
}

fn append_inline(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    out: &mut InlineOut,
    node: &MailContentNode,
    style: InlineStyle,
    link_url: Option<String>,
) {
    match node {
        MailContentNode::Text(value) => {
            append_text(state, mail, out, value, style, link_url, theme)
        }
        MailContentNode::Element {
            tag,
            attributes,
            children,
        } => {
            if tag == "br" {
                out.content.push('\n');
                return;
            }
            if tag == "img" {
                let alt = state.display_text(
                    attributes.get("alt").map_or("image", String::as_str),
                    Some(mail),
                );
                append_text(
                    state,
                    mail,
                    out,
                    &format!(" [Image: {alt}] "),
                    style,
                    link_url,
                    theme,
                );
                return;
            }
            let (next, next_link) = inline_context(state, mail, tag, attributes, style, link_url);
            for child in children {
                append_inline(state, theme, mail, out, child, next, next_link.clone());
            }
        }
    }
}

fn append_text(
    state: &AppState,
    mail: &Mail,
    out: &mut InlineOut,
    value: &str,
    style: InlineStyle,
    link_url: Option<String>,
    theme: &Emc2Theme,
) {
    if value.is_empty() {
        return;
    }
    let redacted = state.display_text(value, Some(mail));
    let start = out.content.len();
    out.content.push_str(&redacted);
    let end = out.content.len();
    if start == end {
        return;
    }
    let mut span = Span::new(start, end);
    if style.bold {
        span = span.weight(650.0);
    }
    if let Some(weight) = style.weight {
        span = span.weight(weight);
    }
    if let Some(size) = style.size {
        span = span.size(size);
    }
    if let Some(color) = style.color {
        let background = style.background.unwrap_or(theme.surface);
        span = span.color(readable_sender_color(color, background, theme.text));
    }
    if let Some(background) = style.background {
        span = span.bg(background, 2.0);
    }
    if style.italic {
        span = span.italic();
    }
    if style.mono {
        span = span.mono().bg(theme.code_bg, 2.0);
    }
    if style.link {
        span = span.color(theme.link).underline(theme.link);
    } else if style.underline {
        span = span.underline(style.color.unwrap_or(theme.text));
    }
    if style.bold
        || style.italic
        || style.mono
        || style.link
        || style.weight.is_some()
        || style.size.is_some()
        || style.color.is_some()
        || style.background.is_some()
        || style.underline
    {
        out.spans.push(span);
    }
    if let Some(url) = link_url {
        out.links.push(Link::new(start..end, url.clone()).href(url));
    }
}

fn css_line_height(value: &str, font_size: f32) -> Option<f32> {
    if let Some(px) = css_length(value) {
        return Some(px.clamp(font_size, font_size * 2.2));
    }
    value
        .parse::<f32>()
        .ok()
        .filter(|factor| (1.0..=3.0).contains(factor))
        .map(|factor| font_size * factor)
}

fn css_box_lengths(value: Option<&String>) -> Option<[f32; 4]> {
    let parts: Vec<f32> = value?.split_whitespace().filter_map(css_length).collect();
    match parts.as_slice() {
        [one] => Some([*one, *one, *one, *one]),
        [vertical, horizontal] => Some([*vertical, *horizontal, *vertical, *horizontal]),
        [top, horizontal, bottom] => Some([*top, *horizontal, *bottom, *horizontal]),
        [top, right, bottom, left] => Some([*top, *right, *bottom, *left]),
        _ => None,
    }
}

fn sender_block(
    mut element: El,
    attributes: &std::collections::BTreeMap<String, String>,
    theme: &Emc2Theme,
) -> El {
    let style = sender_css_attributes(attributes);
    if style.is_empty() {
        return element;
    }
    if let Some(width) = style.get("maxWidth").and_then(|value| css_length(value)) {
        element = element.max_w(width.min(620.0));
    }
    if let Some(width) = style.get("width").and_then(|value| css_length(value)) {
        element = element.max_w(width.min(620.0));
    }
    let padding = css_box_lengths(style.get("padding"));
    if let Some([top, right, bottom, left]) = padding {
        element = element.pt(top).pr(right).pb(bottom).pl(left);
    }
    if let Some(background) = style
        .get("backgroundColor")
        .and_then(|value| css_color(value))
    {
        element = element.fill(background).radius(RADIUS_CONTROL);
        if padding.is_none() {
            element = element.padding(8.0);
        }
    }
    match style.get("textAlign").map(String::as_str) {
        Some("center") => element = element.align(Align::Center),
        Some("right") => element = element.align(Align::End),
        _ => {}
    }
    let _ = theme;
    element
}

fn table_block(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    attributes: &std::collections::BTreeMap<String, String>,
    children: &[MailContentNode],
) -> El {
    fn rows<'a>(node: &'a MailContentNode, out: &mut Vec<&'a [MailContentNode]>) {
        let MailContentNode::Element { tag, children, .. } = node else {
            return;
        };
        if tag == "tr" {
            out.push(children);
            return;
        }
        for child in children {
            rows(child, out);
        }
    }

    let mut table_rows = Vec::new();
    for child in children {
        rows(child, &mut table_rows);
    }
    if table_rows.is_empty() {
        return col()
            .w_full()
            .children(render_html_children(state, theme, mail, children));
    }

    let mut table = col().w_full().max_w(620.0).gap(0.0);
    for row_children in table_rows.into_iter().take(80) {
        let cells: Vec<&MailContentNode> = row_children
            .iter()
            .filter(|node| {
                matches!(
                    node,
                    MailContentNode::Element { tag, .. } if tag == "td" || tag == "th"
                )
            })
            .collect();
        if cells.is_empty() {
            continue;
        }
        let mut line = row()
            .w_full()
            .border_sides([0.0, 0.0, 1.0, 0.0], theme.line_subtle)
            .border_layout();
        for cell in cells.into_iter().take(12) {
            let MailContentNode::Element {
                attributes: cell_attributes,
                children: cell_children,
                ..
            } = cell
            else {
                continue;
            };
            let rendered = render_html_children(state, theme, mail, cell_children);
            line = line.child(sender_block(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .px(6.0)
                    .py(4.0)
                    .gap(4.0)
                    .children(rendered),
                cell_attributes,
                theme,
            ));
        }
        table = table.child(line);
    }
    sender_block(table, attributes, theme)
}

fn inline_paragraph(out: InlineOut, theme: &Emc2Theme, font: TextStyle) -> El {
    let mut element = rich(out.content, out.spans)
        .font(font)
        .color(theme.text)
        .wrap()
        .max_w(560.0);
    for link in out.links {
        element = element.link(link);
    }
    element.on_link(|_: &mut AppState, url: &str, tx: &mut rune::Tx| {
        let _ = tx.open_url(url);
    })
}

fn private_url(state: &AppState, mail: &Mail, url: &str) -> bool {
    private_mail_link(url, |text| {
        if state.privacy_mode {
            state.display_text(text, Some(mail))
        } else {
            text.to_string()
        }
    })
}

fn pre_block(state: &AppState, theme: &Emc2Theme, mail: &Mail, children: &[MailContentNode]) -> El {
    fn collect(node: &MailContentNode, out: &mut String) {
        match node {
            MailContentNode::Text(value) => out.push_str(value),
            MailContentNode::Element { children, .. } => {
                for child in children {
                    collect(child, out)
                }
            }
        }
    }
    let mut raw = String::new();
    for child in children {
        collect(child, &mut raw)
    }
    el().w_full()
        .padding(10.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.code_bg)
        .child(
            text(state.display_text(raw.trim_end(), Some(mail)))
                .font(TextStyle::new(12.5, 400.0).mono().lh(18.0))
                .color(theme.text)
                .wrap(),
        )
}

fn list_block(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    children: &[MailContentNode],
    ordered: bool,
) -> El {
    let mut list = col().w_full().pl(14.0).gap(4.0);
    let mut index = 1usize;
    for child in children {
        let MailContentNode::Element {
            tag,
            children: item_children,
            ..
        } = child
        else {
            continue;
        };
        if tag != "li" {
            continue;
        }
        let mut out = InlineOut::new();
        for item in item_children {
            append_inline(
                state,
                theme,
                mail,
                &mut out,
                item,
                InlineStyle::default(),
                None,
            );
        }
        let marker = if ordered {
            format!("{index}.")
        } else {
            "•".to_string()
        };
        index += 1;
        list = list.child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    text(marker)
                        .font(TextStyle::new(15.0, 500.0))
                        .color(theme.text_secondary),
                )
                .child(
                    inline_paragraph(out, theme, TextStyle::new(15.0, 400.0).lh(23.0))
                        .grow(1.0)
                        .min_w(0.0),
                ),
        );
    }
    list
}

fn image_gallery(state: &AppState, theme: &Emc2Theme, mail: &Mail) -> El {
    let mut gallery = col()
        .key(format!("image-gallery-{}", mail.id))
        .w_full()
        .gap(8.0);
    let mut retry_sources = Vec::new();
    for image in mail.images.as_deref().unwrap_or(&[]).iter().take(8) {
        let raw_src = image.src.trim();
        let Some(src) = image_source(raw_src) else {
            continue;
        };
        let private_src = private_url(state, mail, raw_src);
        let images_on = state.effective_show_images() && !private_src;
        let loaded = state.remote_image(&src);
        let failed = state.remote_image_failed(&src);
        if failed {
            retry_sources.push(src.clone());
        }
        let reason = if private_src {
            "Image unavailable while personal information is hidden."
        } else if !state.effective_show_images() {
            "Image hidden. Use the images toggle in the toolbar to load it."
        } else if failed {
            "Image could not be loaded."
        } else {
            "Loading image…"
        };
        let natural = loaded.and_then(|image| image.intrinsic_size());
        let width = natural
            .map(|[width, _]| width)
            .unwrap_or(420.0)
            .clamp(24.0, 560.0);
        let height = natural
            .and_then(|[natural_width, natural_height]| {
                (natural_width > 0.0).then(|| width * natural_height / natural_width)
            })
            .unwrap_or(220.0)
            .clamp(18.0, 420.0);
        let mut figure = col()
            .key(format!("gallery-image-{}-{}", mail.id, src))
            .w_full()
            .max_w(width)
            .gap(4.0);
        if images_on && let Some(loaded) = loaded {
            figure = figure.child(
                el().pixels_fit(loaded.pixels(), SurfaceFit::Fit)
                    .w_full()
                    .h(height)
                    .radius(RADIUS_CONTROL),
            );
        } else {
            figure = figure.child(
                el().w_full()
                    .h(height)
                    .radius(RADIUS_CONTROL)
                    .fill(theme.raised)
                    .border(1.0, theme.line_subtle)
                    .center()
                    .label(reason)
                    .child(
                        text(reason)
                            .font(TextStyle::new(12.0, 400.0))
                            .color(theme.text_muted)
                            .truncate(),
                    ),
            );
        }
        let alt = state.display_text(&image.alt, Some(mail));
        if !alt.trim().is_empty() {
            figure = figure.child(
                text(alt)
                    .font(TextStyle::new(11.5, 400.0))
                    .color(theme.text_muted)
                    .wrap(),
            );
        }
        gallery = gallery.child(figure);
    }
    if !retry_sources.is_empty() {
        gallery = gallery.child(
            text("Try images again")
                .key(format!("retry-gallery-{}", mail.id))
                .role("button")
                .label("Try images again")
                .focusable(true)
                .font(TextStyle::new(12.5, 500.0))
                .color(theme.link)
                .on_press(move |s: &mut AppState| {
                    for source in &retry_sources {
                        if s.remote_image_failed(source) {
                            s.remote_images.remove(source);
                        }
                    }
                    s.request_open_remote_images();
                }),
        );
    }
    gallery
}

fn image_block(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    attributes: &std::collections::BTreeMap<String, String>,
) -> El {
    let alt = attributes
        .get("alt")
        .cloned()
        .unwrap_or_else(|| "image".into());
    let alt = state.display_text(&alt, Some(mail));
    let raw_src = attributes.get("src").cloned().unwrap_or_default();
    let src = image_source(&raw_src);
    let embedded = embedded_attachment(&raw_src, mail.attachments.as_deref().unwrap_or(&[]));
    let source_key = embedded
        .map(|attachment| embedded_image_key(&attachment.id))
        .or_else(|| src.clone());
    let private_src = private_url(state, mail, &raw_src);
    let declared_width = attributes
        .get("width")
        .and_then(|value| html_dimension(value))
        .or_else(|| {
            attributes
                .get("style")
                .and_then(|raw| mail_style(raw).get("width").cloned())
                .and_then(|value| css_length(&value))
        });
    let declared_height = attributes
        .get("height")
        .and_then(|value| html_dimension(value))
        .or_else(|| {
            attributes
                .get("style")
                .and_then(|raw| mail_style(raw).get("height").cloned())
                .and_then(|value| css_length(&value))
        });
    let tiny = declared_width.is_some_and(|width| width <= 2.0)
        || declared_height.is_some_and(|height| height <= 2.0);
    let images_on = state.effective_show_images() && !private_src;
    if tiny && !images_on {
        return el().size(0.0, 0.0);
    }
    let image = source_key
        .as_deref()
        .and_then(|source| state.remote_image(source));
    let natural = image.and_then(|image| image.intrinsic_size());
    let width = declared_width
        .or_else(|| natural.map(|[width, _]| width))
        .unwrap_or(560.0)
        .clamp(if tiny { 1.0 } else { 24.0 }, 560.0);
    let height = declared_height
        .or_else(|| {
            natural.and_then(|[natural_width, natural_height]| {
                (natural_width > 0.0).then(|| width * natural_height / natural_width)
            })
        })
        .unwrap_or(if declared_width.is_some() {
            width * 0.56
        } else {
            180.0
        })
        .clamp(if tiny { 1.0 } else { 18.0 }, 420.0);

    let failed = source_key
        .as_deref()
        .is_some_and(|source| state.remote_image_failed(source));
    let loading = source_key
        .as_deref()
        .is_some_and(|source| state.remote_image_loading(source));
    let reason = if private_src {
        "Image unavailable while personal information is hidden."
    } else if !state.effective_show_images() {
        "Image hidden. Use the images toggle in the toolbar to load it."
    } else if source_key.is_none() {
        "Unsupported image."
    } else if failed {
        "Image could not be loaded."
    } else {
        "Loading image…"
    };

    let mut block = el()
        .w_full()
        .min_h(42.0)
        .max_w(width)
        .padding(if images_on && image.is_some() {
            0.0
        } else {
            10.0
        })
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .border(1.0, theme.line_subtle)
        .center_y();
    if images_on && let Some(image) = image {
        block = block.child(
            el().pixels_fit(image.pixels(), SurfaceFit::Fit)
                .w_full()
                .h(height)
                .radius(RADIUS_CONTROL),
        );
    } else {
        let detail = if (loading && !failed) || alt == "image" {
            reason.to_string()
        } else {
            format!("{reason} {alt}")
        };
        block = block.child(
            row()
                .gap(7.0)
                .center_y()
                .child(
                    icon(&icons::IMAGES_OFF, 15.0)
                        .color(theme.text_muted)
                        .a11y_hidden(),
                )
                .child(
                    text(detail)
                        .font(TextStyle::new(12.5, 400.0))
                        .color(theme.text_secondary)
                        .truncate(),
                ),
        );
    }
    block
}

fn plain_body(state: &AppState, theme: &Emc2Theme, mail: &Mail) -> El {
    let (blocks, history) = parse_plain_text_quotes(&mail.body);
    let mut body = col()
        .key(format!("plain-body-{}", mail.id))
        .w_full()
        .gap(8.0);
    for block in &blocks {
        body = body.child(plain_block(state, theme, mail, block));
    }
    if !history.is_empty() {
        let expanded = state.expanded_quote_ids.contains(&mail.id);
        let id = mail.id.clone();
        body = body.child(
            row()
                .key(format!("quote-toggle-{}", mail.id))
                .role("button")
                .label(if expanded {
                    "Hide quoted text"
                } else {
                    "Show quoted text"
                })
                .focusable(true)
                .h(28.0)
                .gap(6.0)
                .center_y()
                .hover(theme.hover)
                .on_press(move |s: &mut AppState| {
                    if s.expanded_quote_ids.contains(&id) {
                        s.expanded_quote_ids.remove(&id);
                    } else {
                        s.expanded_quote_ids.insert(id.clone());
                    }
                })
                .child(
                    icon(
                        if expanded {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        13.0,
                    )
                    .color(theme.text_muted)
                    .a11y_hidden(),
                )
                .child(
                    text(if expanded {
                        "Hide quoted text"
                    } else {
                        "Show quoted text"
                    })
                    .font(TextStyle::new(12.5, 500.0))
                    .color(theme.link),
                ),
        );
        if expanded {
            for block in &history {
                body = body.child(plain_block(state, theme, mail, block));
            }
        }
    }
    body
}

fn plain_block(state: &AppState, theme: &Emc2Theme, mail: &Mail, block: &PlainTextBlock) -> El {
    match block {
        PlainTextBlock::Text {
            text: value,
            attribution,
        } => {
            let (content, spans, links) =
                linkified_plain_text_privacy(value, theme, Some(state), Some(mail));
            let mut element = rich(content, spans)
                .font(
                    TextStyle::new(
                        15.0,
                        if attribution.unwrap_or(false) {
                            500.0
                        } else {
                            400.0
                        },
                    )
                    .lh(24.0),
                )
                .color(if attribution.unwrap_or(false) {
                    theme.text_secondary
                } else {
                    theme.text
                })
                .wrap()
                .max_w(560.0);
            for link in links {
                element = element.link(link);
            }
            element.on_link(|_: &mut AppState, url: &str, tx: &mut rune::Tx| {
                let _ = tx.open_url(url);
            })
        }
        PlainTextBlock::Quote { blocks } => {
            let mut inner = col().grow(1.0).min_w(0.0).pl(12.0).py(4.0).gap(6.0);
            for child in blocks {
                inner = inner.child(plain_block(state, theme, mail, child));
            }
            row()
                .w_full()
                .child(el().w(2.0).fill(theme.accent))
                .child(inner)
        }
    }
}

fn reply_strip(_state: &AppState, theme: &Emc2Theme, kit: &Kit, mail: &Mail) -> El {
    let _ = kit;
    let id = mail.id.clone();
    let recipients = format!("{};{}", mail.to, mail.cc.as_deref().unwrap_or(""));
    let has_reply_all = recipients
        .split([',', ';'])
        .filter(|part| !part.trim().is_empty())
        .count()
        > 1;
    let mut actions = row()
        .key(format!("reply-strip-{id}"))
        .w_full()
        .pt(12.0)
        .gap(8.0)
        .center_y()
        .child(reply_button(
            theme,
            &icons::REPLY,
            "Reply",
            format!("footer-reply-{id}"),
            {
                let id = id.clone();
                move |s: &mut AppState| s.open_reply(&id, false, true)
            },
        ));
    if has_reply_all {
        actions = actions.child(reply_button(
            theme,
            &icons::REPLY_ALL,
            "Reply all",
            format!("footer-reply-all-{id}"),
            {
                let id = id.clone();
                move |s: &mut AppState| s.open_reply(&id, true, true)
            },
        ));
    }
    actions = actions.child(reply_button(
        theme,
        &icons::FORWARD,
        "Forward",
        format!("footer-forward-{id}"),
        {
            let id = id.clone();
            move |s: &mut AppState| s.open_forward(&id)
        },
    ));
    actions
        .child(rune::spacer())
        .child(quiet_link(
            theme,
            "Teach sorting",
            format!("footer-teach-{id}"),
            {
                let id = id.clone();
                move |s: &mut AppState| s.open_teach_dialog(&id)
            },
        ))
        .child(quiet_link(
            theme,
            "Track as task",
            format!("footer-track-{id}"),
            {
                let mail = mail.clone();
                move |s: &mut AppState| track_as_task(s, &mail)
            },
        ))
}

fn reply_button(
    theme: &Emc2Theme,
    glyph: &'static rune::Icon,
    label: &'static str,
    key: String,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(32.0)
        .pl(10.0)
        .pr(12.0)
        .gap(8.0)
        .center_y()
        .radius(RADIUS_CONTROL)
        .border(1.0, theme.line_2)
        .hover(theme.hover)
        .on_press(action)
        .child(icon(glyph, 16.0).color(theme.text_secondary).a11y_hidden())
        .child(
            text(label)
                .font(TextStyle::new(theme.scaled(13.0), 500.0))
                .color(theme.text_secondary)
                .a11y_hidden(),
        )
}

fn quiet_link(
    theme: &Emc2Theme,
    label: &'static str,
    key: String,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    text(label)
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .font(TextStyle::new(12.0, 400.0))
        .color(theme.text_muted)
        .on_press(action)
}

fn track_as_task(state: &mut AppState, mail: &Mail) {
    if state
        .commitments
        .iter()
        .any(|item| item.source_mail_id == mail.id)
    {
        return;
    }
    let now = state.now_ms();
    let id = format!("commitment-{}", mail.id);
    let text = if mail.subject.trim().is_empty() {
        "Follow up on message".to_string()
    } else {
        mail.subject.clone()
    };
    let commitment = Commitment {
        id,
        account_id: mail.account_id.clone(),
        source_mail_id: mail.id.clone(),
        text: text.clone(),
        reason: "Tracked from reader".into(),
        status: CommitmentStatus::NeedsWork,
        due_at: None,
        due_date: None,
        follow_up_at: None,
        evidence_mail_ids: vec![mail.id.clone()],
        project_id: None,
        revision: 1,
        updated_at: now,
        history: vec![CommitmentChange {
            at: now,
            status: CommitmentStatus::NeedsWork,
            due_at: None,
            due_date: None,
            follow_up_at: None,
            reason: "Tracked from reader".into(),
            text,
            evidence_mail_ids: vec![mail.id.clone()],
        }],
        source_unavailable: None,
    };
    state.commitments.push(commitment.clone());
    state
        .pending_commands
        .push(BackendCommand::SaveCommitment(commitment));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    fn reader_view(state: &AppState, _: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&state.theme, true);
        let kit = theme.to_kit();
        view_reader(state, &theme, &kit, true)
    }

    fn visible_text(runtime: &Runtime<AppState>) -> String {
        runtime
            .elements()
            .iter()
            .filter_map(|element| element.text.as_deref().or(element.label.as_deref()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn runtime_with(id: &str) -> Runtime<AppState> {
        let mut state = AppState::demo();
        state.open_mail(id);
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime
    }

    #[test]
    fn toolbar_controls_render() {
        let runtime = runtime_with("work-001");
        for key in [
            "reader-archive",
            "reader-handled",
            "reader-trash",
            "reader-snooze",
            "reader-reply",
            "reader-close",
        ] {
            assert!(runtime.find(key).is_some(), "missing {key}");
        }
    }

    #[test]
    fn close_button_closes_reader() {
        let mut runtime = runtime_with("work-001");
        let (x, y) = runtime.find("reader-close").expect("close is mounted");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.open_mail_id.is_none());
    }

    #[test]
    fn sanitized_html_is_rendered_as_text_without_raw_markup() {
        let runtime = runtime_with("personal-005");
        let all_text = visible_text(&runtime);
        assert!(all_text.contains("Systems Weekly #42"));
        assert!(all_text.contains("while queue.full()"));
        assert!(!all_text.contains("<script"));
        assert!(!all_text.contains("<img"));
    }

    #[test]
    fn nested_remote_image_is_queued_and_never_becomes_literal_placeholder_text() {
        let mut state = AppState::demo();
        let url = "https://images.example.com/systems-weekly.png";
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "personal-005")
                .expect("fixture mail");
            mail.html = Some(Some(format!(
                r#"<div><p>Before <a href="https://example.com/story"><img src="{url}" width="320" height="160"></a> after</p></div>"#
            )));
        }
        state.open_mail("personal-005");
        assert!(state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::LoadRemoteImage { mail_id, src }
                if mail_id == "personal-005" && src == url
        )));

        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let all_text = visible_text(&runtime);
        assert!(!all_text.contains("[Image:"), "{all_text}");
        assert!(all_text.contains("Loading image…"), "{all_text}");
        assert!(all_text.contains("Before"));
        assert!(all_text.contains("after"));
    }

    #[test]
    fn embedded_cid_image_is_queued_and_never_becomes_literal_placeholder_text() {
        let mut state = AppState::demo();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "personal-005")
                .expect("fixture mail");
            mail.html = Some(Some(
                r#"<div><p>Before <img src="cid:logo" width="120" height="60"> after</p></div>"#
                    .to_string(),
            ));
            mail.attachments = Some(vec![emc2_core::MailAttachment {
                id: "embedded-1".into(),
                filename: "logo.png".into(),
                content_type: "image/png".into(),
                size: 4,
                unavailable: None,
                content_id: Some(Some("logo".into())),
                upload_id: None,
                source_index: Some(0),
                remote_part: None,
                size_is_estimate: None,
                content: None,
            }]);
        }
        state.open_mail("personal-005");
        assert!(state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::LoadEmbeddedImage { mail_id, attachment_id, key }
                if mail_id == "personal-005"
                    && attachment_id == "embedded-1"
                    && key == "embedded:embedded-1"
        )));

        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let all_text = visible_text(&runtime);
        assert!(!all_text.contains("[Image:"), "{all_text}");
        assert!(all_text.contains("Loading image…"), "{all_text}");
    }

    #[test]
    fn image_attachment_preview_button_loads_and_hides_preview() {
        let mut state = AppState::demo();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "personal-005")
                .expect("fixture mail");
            mail.attachments = Some(vec![emc2_core::MailAttachment {
                id: "preview-1".into(),
                filename: "photo.png".into(),
                content_type: "image/png".into(),
                size: 4,
                unavailable: None,
                content_id: None,
                upload_id: Some("upload-preview".into()),
                source_index: Some(0),
                remote_part: None,
                size_is_estimate: None,
                content: None,
            }]);
        }
        state.open_mail("personal-005");
        state.pending_commands.clear();
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime
            .find("attachment-preview-button-preview-1")
            .expect("preview button");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find("attachment-preview-panel-preview-1").is_some());
        assert!(
            runtime
                .state
                .pending_commands
                .iter()
                .any(|command| matches!(
                    command,
                    BackendCommand::LoadAttachmentPreview { mail_id, attachment_id, key }
                        if mail_id == "personal-005"
                            && attachment_id == "preview-1"
                            && key == "attachment-preview:personal-005:preview-1"
                ))
        );
        let (x, y) = runtime
            .find("attachment-preview-button-preview-1")
            .expect("hide preview button");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find("attachment-preview-panel-preview-1").is_none());
    }

    #[test]
    fn busy_attachment_download_shows_and_sends_cancel() {
        let mut state = AppState::demo();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "personal-005")
                .expect("fixture mail");
            mail.attachments = Some(vec![emc2_core::MailAttachment {
                id: "download-1".into(),
                filename: "large.png".into(),
                content_type: "image/png".into(),
                size: 1024,
                unavailable: Some(true),
                content_id: None,
                upload_id: None,
                source_index: Some(0),
                remote_part: Some("2".into()),
                size_is_estimate: None,
                content: None,
            }]);
        }
        state.open_mail("personal-005");
        state
            .attachment_downloads_busy
            .insert("personal-005:download-1".into());
        state.pending_commands.clear();
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let all_text = visible_text(&runtime);
        assert!(all_text.contains("large.png"), "{all_text}");
        assert!(all_text.contains("(1 KB)"), "{all_text}");
        assert!(
            all_text.contains("Attachment not downloaded within the import limits"),
            "{all_text}"
        );
        let (x, y) = runtime
            .find("attachment-cancel-download-1")
            .expect("cancel control");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find("attachment-cancel-download-1").is_none());
        assert!(
            runtime
                .state
                .pending_commands
                .iter()
                .any(|command| matches!(
                    command,
                    BackendCommand::CancelAttachmentDownload { mail_id, attachment_id }
                        if mail_id == "personal-005" && attachment_id == "download-1"
                ))
        );
    }

    #[test]
    fn attachment_download_uses_unique_browser_style_target_names() {
        let root = std::env::temp_dir().join(format!(
            "emc2-download-test-{}",
            chrono::Local::now()
                .timestamp_nanos_opt()
                .unwrap_or_default()
        ));
        std::fs::create_dir(&root).expect("temp dir");
        std::fs::write(root.join("report.pdf"), b"one").expect("first file");
        std::fs::write(root.join("report (1).pdf"), b"two").expect("second file");
        assert_eq!(
            crate::downloads::unique_download_path(&root, "report.pdf"),
            root.join("report (2).pdf")
        );
        assert_eq!(
            crate::downloads::unique_download_path(&root, "../unsafe/name.txt"),
            root.join("_unsafe_name.txt")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unavailable_attachment_click_queues_automatic_browser_style_download() {
        let mut state = AppState::demo();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "personal-005")
                .expect("fixture mail");
            mail.attachments = Some(vec![emc2_core::MailAttachment {
                id: "download-1".into(),
                filename: "large.png".into(),
                content_type: "image/png".into(),
                size: 1024,
                unavailable: Some(true),
                content_id: None,
                upload_id: None,
                source_index: Some(0),
                remote_part: Some("2".into()),
                size_is_estimate: None,
                content: None,
            }]);
        }
        state.open_mail("personal-005");
        state.pending_commands.clear();
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime
            .find("attachment-download-download-1")
            .expect("download control");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .state
                .attachment_downloads_busy
                .contains("personal-005:download-1")
        );
        assert!(
            runtime
                .state
                .pending_commands
                .iter()
                .any(|command| matches!(
                    command,
                    BackendCommand::DownloadAttachment { mail_id, attachment_id, path }
                        if mail_id == "personal-005"
                            && attachment_id == "download-1"
                            && path.file_name().and_then(|name| name.to_str()) == Some("large.png")
                ))
        );
    }

    #[test]
    fn plain_quoted_text_toggle_mounts() {
        let runtime = runtime_with("work-001");
        assert!(
            runtime.elements().iter().any(|element| element
                .key
                .as_deref()
                .is_some_and(|key| key.starts_with("quote-toggle-")))
                || runtime.elements().iter().any(|element| element
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("plain-body-")))
        );
    }

    #[test]
    fn plain_text_urls_become_clickable_spans() {
        let theme = Emc2Theme::resolve(&crate::theme::ThemeConfig::default(), true);
        let (content, spans, links) =
            linkified_plain_text("See https://example.com/docs, then reply.", &theme);
        assert_eq!(content, "See https://example.com/docs, then reply.");
        assert_eq!(spans.len(), 1);
        assert_eq!(links.len(), 1);
        assert_eq!(spans[0].start, 4);
        assert_eq!(spans[0].end as usize, 4 + "https://example.com/docs".len());
    }

    #[test]
    fn sender_styles_expose_safe_typography_and_legacy_attributes() {
        let mut attributes = std::collections::BTreeMap::new();
        attributes.insert(
            "style".into(),
            "font-size:18px;font-weight:700;color:#ff0000".into(),
        );
        attributes.insert("bgcolor".into(), "#ffffff".into());
        let style = sender_inline_style(&attributes, InlineStyle::default());
        assert_eq!(style.size, Some(18.0));
        assert_eq!(style.weight, Some(700.0));
        assert!(style.color.is_some());
        assert!(style.background.is_some());
        assert_eq!(html_dimension("640"), Some(640.0));
        assert_eq!(html_dimension("320px"), Some(320.0));
    }

    #[test]
    fn privacy_mode_redacts_names_and_addresses() {
        let mut state = AppState::demo();
        state.privacy_mode = true;
        state.open_mail("work-001");
        state.finish_demo_mail_mutations();
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let joined = visible_text(&runtime);
        assert!(joined.contains(emc2_core::PRIVACY_MASK));
        assert!(!joined.contains("Maya Chen"));
        assert!(!joined.contains("maya.chen@example.org"));
    }

    #[test]
    fn plain_scanner_strips_prose_delimiters_and_rejects_malformed_urls() {
        let theme = Emc2Theme::resolve(&crate::theme::ThemeConfig::default(), true);
        let (_, spans, links) = linkified_plain_text(
            "See (https://example.com/a(b)), and https://example.com/%zz plus wordhttps://example.com/no",
            &theme,
        );
        assert_eq!(spans.len(), 1);
        assert_eq!(links.len(), 1);
        assert!(
            links[0]
                .href
                .as_deref()
                .is_some_and(|href| href.ends_with("a(b)"))
        );
    }

    #[test]
    fn semicolon_recipients_expose_reply_all() {
        let mut state = AppState::demo();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "work-001")
                .unwrap();
            mail.to = "one@example.com; two@example.com".into();
        }
        state.open_mail("work-001");
        state.finish_demo_mail_mutations();
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(visible_text(&runtime).contains("Reply all"));
    }

    #[test]
    fn non_rendering_html_falls_back_to_plain_text_and_gallery_surface() {
        let mut state = AppState::demo();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "work-001")
                .unwrap();
            mail.body = "Plain fallback sentinel".into();
            mail.html = Some(Some("<div><hr><br></div>".into()));
            mail.images = Some(vec![emc2_core::MailImage {
                src: "https://images.example.com/fallback.png".into(),
                alt: "Fallback image".into(),
            }]);
        }
        state.open_mail("work-001");
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let text = visible_text(&runtime);
        assert!(text.contains("Plain fallback sentinel"), "{text}");
        assert!(text.contains("Loading image"), "{text}");
        assert!(text.contains("Fallback image"), "{text}");
    }

    #[test]
    fn reader_toolbar_modes_control_categories_and_actions_row() {
        for (mode, expect_tabs, expect_actions) in [
            (ReaderToolbarMode::CompactOneRow, true, true),
            (ReaderToolbarMode::ActionsOnly, false, false),
            (ReaderToolbarMode::TwoRows, true, true),
        ] {
            let mut state = AppState::demo();
            state.route = NavRoute::Mail(MailView::Inbox);
            state.search_applied.clear();
            state.reader_toolbar_mode = mode;
            state.open_mail("work-001");
            let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            assert_eq!(
                runtime.find("reader-categories").is_some(),
                expect_tabs,
                "{mode:?} categories"
            );
            assert_eq!(
                runtime.find("reader-actions").is_some(),
                expect_actions,
                "{mode:?} actions"
            );
            for key in [
                "reader-archive",
                "reader-handled",
                "reader-trash",
                "reader-snooze",
                "reader-reply",
                "reader-close",
            ] {
                assert!(runtime.find(key).is_some(), "{mode:?} missing {key}");
            }
        }
    }

    #[test]
    fn hidden_remote_images_have_no_body_banner() {
        let mut state = AppState::demo();
        state.remote_images_default = false;
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "work-001")
                .expect("fixture mail");
            mail.images = Some(vec![emc2_core::MailImage {
                src: "https://images.example.com/hidden.png".into(),
                alt: "Hidden image".into(),
            }]);
        }
        state.open_mail("work-001");
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(!runtime.elements().iter().any(|element| {
            element
                .key
                .as_deref()
                .is_some_and(|key| key.starts_with("remote-images-banner-"))
        }));
        assert!(
            visible_text(&runtime).contains("Image hidden. Use the images toggle"),
            "{}",
            visible_text(&runtime)
        );
    }

    #[test]
    fn handled_and_snoozed_notices_expose_inline_actions() {
        let mut state = AppState::demo();
        let now = state.now_ms();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "work-001")
                .expect("fixture mail");
            mail.handled = Some(emc2_core::MailHandled {
                at: now,
                by: MailHandledBy::You,
                agent_id: None,
                agent_name: None,
                reason: Some("Reviewed by hand".into()),
            });
            mail.snoozed_until = Some(now + 3_600_000);
        }
        state.open_mail("work-001");
        state.finish_demo_mail_mutations();
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let text = visible_text(&runtime);
        assert!(text.contains("Handled by you"), "{text}");
        assert!(text.contains("Reviewed by hand"), "{text}");
        assert!(text.contains("Returns to Inbox"), "{text}");
        assert!(text.contains("(local time)"), "{text}");
        assert!(text.contains("Change time"), "{text}");
        for key in [
            "handled-return-work-001",
            "snooze-return-work-001",
            "snooze-change-work-001",
        ] {
            assert!(runtime.find(key).is_some(), "missing {key}");
        }

        let (x, y) = runtime
            .find("handled-return-work-001")
            .expect("handled return action");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .state
                .pending_commands
                .iter()
                .any(|command| matches!(
                    command,
                    BackendCommand::SaveMail(saved)
                        if saved.id == "work-001" && saved.handled.is_none()
                ))
        );
        assert!(
            runtime
                .state
                .messages
                .iter()
                .find(|mail| mail.id == "work-001")
                .is_some_and(|mail| mail.handled.is_some()),
            "unhandle is not optimistic"
        );
        runtime.state.finish_demo_mail_mutations();
        let mail = runtime
            .state
            .messages
            .iter()
            .find(|mail| mail.id == "work-001")
            .expect("fixture mail");
        assert!(mail.handled.is_none());
        assert!(mail.snoozed_until.is_some());
    }

    #[test]
    fn gmail_label_ids_render_without_system_labels() {
        let mut state = AppState::demo();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "work-001")
                .expect("fixture mail");
            mail.label_ids = Some(vec![
                "INBOX".into(),
                "CATEGORY_UPDATES".into(),
                "Label_7".into(),
            ]);
        }
        state.open_mail("work-001");
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let text = visible_text(&runtime);
        assert!(runtime.find("message-labels-work-001").is_some());
        assert!(text.contains("Label_7"), "{text}");
        assert!(
            !text
                .lines()
                .any(|line| line.trim() == "INBOX" || line.trim() == "CATEGORY_UPDATES"),
            "{text}"
        );

        let mut state = AppState::demo();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "work-001")
                .expect("fixture mail");
            mail.label_ids = Some(vec!["INBOX".into()]);
        }
        state.open_mail("work-001");
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(visible_text(&runtime).contains("No labels"));

        let mut state = AppState::demo();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "personal-005")
                .expect("fixture mail");
            mail.label_ids = Some(vec!["Label_9".into()]);
        }
        state.open_mail("personal-005");
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("message-labels-personal-005").is_none());
        assert!(
            !visible_text(&runtime)
                .lines()
                .any(|line| line.trim() == "Label_9")
        );
    }

    #[test]
    fn reader_header_actions_reply_buttons_and_body_indent_use_browser_metrics() {
        let runtime = runtime_with("work-001");
        let rect = |key: &str| {
            runtime
                .elements()
                .iter()
                .find(|element| element.key.as_deref() == Some(key))
                .map(|element| element.rect)
                .unwrap_or_else(|| panic!("missing {key}"))
        };
        for key in [
            "reader-pin-work-001",
            "reader-message-reply-work-001",
            "reader-message-more-work-001",
        ] {
            let rect = rect(key);
            assert!((rect[2] - 30.0).abs() < 0.01, "{key} width {rect:?}");
            assert!((rect[3] - 30.0).abs() < 0.01, "{key} height {rect:?}");
        }
        let reply = rect("footer-reply-work-001");
        assert!((reply[3] - 32.0).abs() < 0.01, "reply height {reply:?}");
        let header = rect("reader-header-work-001");
        if let Some(body) = runtime
            .elements()
            .iter()
            .find(|element| element.key.as_deref() == Some("plain-body-work-001"))
        {
            assert!(
                (body.rect[0] - (header[0] + 48.0)).abs() < 0.01,
                "body x {:?}, header {header:?}",
                body.rect
            );
        }
    }

    #[test]
    fn expanded_thread_messages_have_scoped_reply_controls_and_selection_marker() {
        let runtime = runtime_with("work-001");
        for key in [
            "footer-reply-work-001",
            "footer-forward-work-001",
            "thread-collapsed-work-002",
            "thread-collapsed-work-003",
            "conversation-expand-toggle",
            "reader-message-more-work-001",
        ] {
            assert!(runtime.find(key).is_some(), "missing {key}");
        }
        assert!(runtime.find("thread-collapse-work-003").is_none());
        assert!(runtime.find("reader-teach-work-001").is_none());
        let text = visible_text(&runtime);
        assert!(text.contains("Selected for actions"), "{text}");
        assert!(text.contains("Expand all messages"), "{text}");
    }

    #[test]
    fn gmail_reader_loads_full_conversation_through_backend_command() {
        let mut runtime = runtime_with("work-001");
        let (x, y) = runtime
            .find("load-full-conversation-work-001")
            .expect("Gmail full-conversation control");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.conversation_expansions.contains("work-001"));
        assert!(
            runtime
                .state
                .pending_commands
                .iter()
                .any(|command| matches!(
                    command,
                    BackendCommand::ExpandConversation { mail_id, account_id }
                        if mail_id == "work-001" && account_id == "acct-work"
                )),
            "full-conversation command was not queued"
        );
        assert!(visible_text(&runtime).contains("Loading conversation…"));

        let mut state = runtime.state.clone();
        state.finish_conversation_expansion(
            "work-001",
            "acct-work",
            Err(
                "Conversation refresh could not be completed. Cached messages remain available."
                    .into(),
            ),
        );
        let mut failed = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        failed.frame(0.0);
        let text = visible_text(&failed);
        assert!(
            text.contains(
                "Conversation refresh could not be completed. Cached messages remain available."
            ),
            "{text}"
        );
    }

    #[test]
    fn single_gmail_message_can_expand_without_a_conversation_count() {
        let runtime = runtime_with("work-008");
        assert!(
            runtime.find("load-full-conversation-work-008").is_some(),
            "single Gmail messages still expose provider expansion"
        );
        assert!(runtime.find("conversation-expand-toggle").is_none());
        let text = visible_text(&runtime);
        assert!(!text.contains("1 messages in this conversation"), "{text}");
    }

    #[test]
    fn selected_message_collapses_and_expands_again() {
        let mut runtime = runtime_with("work-001");
        let (x, y) = runtime
            .find("thread-collapse-work-001")
            .expect("selected chevron is interactive");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime.find("thread-collapsed-work-001").is_some(),
            "selected message renders collapsed"
        );
        assert!(
            runtime.find("thread-collapse-work-001").is_none(),
            "expanded header unmounts while collapsed"
        );
        assert!(
            runtime.state.collapsed_thread_ids.contains("work-001"),
            "collapse is recorded in state"
        );

        let (x, y) = runtime
            .find("thread-collapsed-work-001")
            .expect("collapsed row mounted");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find("thread-collapse-work-001").is_some());
        assert!(!runtime.state.collapsed_thread_ids.contains("work-001"));
    }

    #[test]
    fn nonselected_conversation_message_can_be_selected_for_actions() {
        let mut runtime = runtime_with("work-001");
        let (x, y) = runtime
            .find("conversation-select-work-002")
            .expect("non-selected conversation message exposes selection");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.open_mail_id.as_deref(), Some("work-002"));
        assert_eq!(runtime.state.route, NavRoute::Mail(MailView::Sent));
        assert!(runtime.state.search_applied.is_empty());
        assert!(runtime.state.account_filter.is_none());
        assert!(runtime.find("conversation-select-work-001").is_some());
        let text = visible_text(&runtime);
        assert!(text.contains("Selected for actions"), "{text}");
    }

    #[test]
    fn conversation_rows_support_exact_expansion_and_navigation_keys() {
        let mut runtime = runtime_with("work-001");
        runtime.update(|_, tx| tx.focus("thread-collapsed-work-002", true));
        runtime.frame(1.0 / 60.0);
        runtime.key(rune::KeyEvent {
            key: Key::Right,
            mods: Default::default(),
        });
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.expanded_thread_ids.contains("work-002"));
        assert_eq!(
            runtime.presented_focus_key(),
            Some("thread-collapse-work-002")
        );

        runtime.key(rune::KeyEvent {
            key: Key::Down,
            mods: Default::default(),
        });
        runtime.frame(1.0 / 60.0);
        assert_eq!(
            runtime.presented_focus_key(),
            Some("thread-collapsed-work-003")
        );

        runtime.key(rune::KeyEvent {
            key: Key::Right,
            mods: Default::default(),
        });
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.expanded_thread_ids.contains("work-003"));
        assert_eq!(
            runtime.presented_focus_key(),
            Some("thread-collapse-work-003")
        );

        runtime.key(rune::KeyEvent {
            key: Key::Left,
            mods: Default::default(),
        });
        runtime.frame(1.0 / 60.0);
        assert!(!runtime.state.expanded_thread_ids.contains("work-003"));
        assert_eq!(
            runtime.presented_focus_key(),
            Some("thread-collapsed-work-003")
        );

        runtime.key(rune::KeyEvent {
            key: Key::Enter,
            mods: Default::default(),
        });
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.expanded_thread_ids.contains("work-003"));
    }

    #[test]
    fn conversation_coverage_disclosure_uses_exact_notes_without_local_caveat() {
        let mut state = AppState::demo();
        {
            let mail = state
                .messages
                .iter_mut()
                .find(|mail| mail.id == "work-003")
                .expect("fixture mail");
            mail.references
                .as_mut()
                .expect("fixture references")
                .push("<missing@example.org>".into());
        }
        if let Some(coverage) = state
            .sent_coverage
            .iter_mut()
            .find(|coverage| coverage.account_id == "acct-work")
        {
            coverage.truncated = true;
        }
        state.open_mail("work-001");
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("conversation-coverage-toggle").is_some());
        let closed = visible_text(&runtime);
        assert!(
            closed.contains("Why some messages may be missing"),
            "{closed}"
        );
        assert!(
            !closed.contains("Referenced message unavailable"),
            "{closed}"
        );

        let (x, y) = runtime
            .find("conversation-coverage-toggle")
            .expect("coverage disclosure");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        let text = visible_text(&runtime);
        assert!(
            text.contains(
                "Older or Sent messages may be missing. Local Inbox and bounded Sent history do not prove completeness."
            ),
            "{text}"
        );
        assert!(
            text.contains("Referenced message unavailable: <missing@example.org>"),
            "{text}"
        );
        assert!(
            text.contains("Sent evidence is limited to 500 messages."),
            "{text}"
        );
        assert!(
            !text.contains(
                "Local evidence only. Inbox and bounded Sent imports do not prove conversation completeness."
            ),
            "{text}"
        );
        assert!(!text.contains("IMAP history uses cached"), "{text}");
    }

    #[test]
    fn collapsed_conversation_row_secondary_click_scopes_menu_to_that_message() {
        let mut runtime = runtime_with("work-001");
        let (x, y) = runtime
            .find("thread-collapsed-work-002")
            .expect("collapsed row");
        runtime.secondary_down(x, y);
        runtime.secondary_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.menu_anchor.is_some());
        let menu = runtime.state.dialog.as_ref().expect("reader menu dialog");
        assert!(
            matches!(menu, DialogKind::ReaderMoreMenu(mail_id) if mail_id == "work-002"),
            "wrong menu target: {menu:?}"
        );
    }

    #[test]
    fn closing_or_changing_reader_resets_conversation_local_ui_state() {
        let mut state = AppState::demo();
        state.open_mail("work-001");
        state.expanded_thread_ids.insert("work-002".into());
        state.collapsed_thread_ids.insert("work-001".into());
        state.expanded_quote_ids.insert("work-001".into());
        state.conversation_notes_open.insert("work-001".into());
        state
            .conversation_expansion_errors
            .insert("work-001".into(), "error".into());
        state.close_reader();
        assert!(state.expanded_thread_ids.is_empty());
        assert!(state.collapsed_thread_ids.is_empty());
        assert!(state.expanded_quote_ids.is_empty());
        assert!(state.conversation_notes_open.is_empty());
        assert!(state.conversation_expansion_errors.is_empty());

        state.open_mail("work-001");
        state.expanded_thread_ids.insert("work-002".into());
        state.conversation_notes_open.insert("work-001".into());
        state.open_mail("work-003");
        assert!(!state.expanded_thread_ids.contains("work-002"));
        assert!(state.conversation_notes_open.is_empty());
    }

    #[test]
    fn gmail_labels_display_synced_custom_names() {
        let runtime = runtime_with("work-001");
        let text = visible_text(&runtime);
        assert!(text.contains("Clients"), "{text}");
        assert!(
            !text.lines().any(|line| line.trim() == "label-clients"),
            "{text}"
        );
    }

    #[test]
    fn offer_times_check_and_reply_draft_use_explicit_commands() {
        let settings = emc2_core::AvailabilitySettings {
            days: vec![1, 2, 3, 4, 5],
            start: "09:00".into(),
            end: "17:00".into(),
            duration_minutes: 30,
            buffer_minutes: 0,
            time_zone: "UTC".into(),
        };
        let mut state = AppState::demo();
        state.availability_settings = Some(settings.clone());
        state.open_mail("work-001");
        let mut runtime = Runtime::new(state, reader_view, (900.0, 1600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime
            .find("offer-times-toggle-work-001")
            .expect("offer toggle");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        for _ in 0..5 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(runtime.find("offer-times-form").is_some());

        let (x, y) = runtime
            .find("offer-local-only")
            .expect("local-only checkbox");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        for _ in 0..5 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(runtime.state.offer_times.local_only);
        let rect = runtime
            .elements()
            .iter()
            .find(|element| element.key.as_deref() == Some("check-free-times"))
            .expect("check action")
            .rect;
        let x = rect[0] + rect[2] * 0.5;
        let y = rect[1] + rect[3] * 0.5;
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .state
                .pending_commands
                .iter()
                .any(|command| matches!(
                    command,
                    BackendCommand::CheckOfferTimes(input)
                        if input.source_mail_id == "work-001"
                            && input.fingerprint.len() == 64
                            && input.google.is_empty()
                )),
            "pending={:?} error={:?} rect={rect:?} click=({x},{y})",
            runtime.state.offer_times.pending,
            runtime.state.offer_times.error
        );
        assert_eq!(runtime.state.offer_times.pending, Some("check"));

        let fingerprint = runtime
            .state
            .offer_source_info_command("work-001")
            .expect("source fingerprint")
            .0;
        let mut state = runtime.state.clone();
        state.offer_times.pending = None;
        state.calendar_offers = vec![emc2_core::CalendarOffer {
            id: "offer-1".into(),
            account_id: "acct-work".into(),
            source_mail_id: "work-001".into(),
            source_fingerprint: fingerprint.clone(),
            recipient: "maya.chen@example.org".into(),
            settings,
            from: "2099-01-04T00:00:00.000Z".into(),
            to: "2099-01-05T00:00:00.000Z".into(),
            google: vec![],
            slots: vec![
                emc2_core::BusyPeriod {
                    start: "2099-01-04T09:00:00.000Z".into(),
                    end: "2099-01-04T09:30:00.000Z".into(),
                },
                emc2_core::BusyPeriod {
                    start: "2099-01-04T10:00:00.000Z".into(),
                    end: "2099-01-04T10:30:00.000Z".into(),
                },
            ],
            input: "identity".into(),
            created_at: 1,
            selected: None,
            draft_id: None,
            booking: None,
        }];
        state.offer_times.preview_offer_id = Some("offer-1".into());
        let mut runtime = Runtime::new(state, reader_view, (900.0, 1600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let choice = runtime.find("offer-choice-check-0");
        assert!(
            choice.is_some(),
            "offer keys: {:?}",
            runtime
                .elements()
                .iter()
                .filter_map(|element| element.key.as_deref())
                .filter(|key| key.contains("offer"))
                .collect::<Vec<_>>()
        );
        let (x, y) = choice.expect("first slot choice");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.offer_times.selected, vec![0]);
        let rect = runtime
            .elements()
            .iter()
            .find(|element| element.key.as_deref() == Some("prepare-offer-draft"))
            .expect("prepare draft action")
            .rect;
        let x = rect[0] + rect[2] * 0.5;
        let y = rect[1] + rect[3] * 0.5;
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::PrepareOfferDraft { offer_id, source_mail_id, fingerprint: fp, selected }
                if offer_id == "offer-1"
                    && source_mail_id == "work-001"
                    && fp == &fingerprint
                    && selected == &vec![0]
        )));

        let mut state = runtime.state.clone();
        state.offer_times.pending = None;
        state.offer_times.preview_offer_id = None;
        state.calendar_offers[0].selected = Some(vec![0]);
        state.calendar_offers[0].draft_id = Some("draft-1".into());
        let mut runtime = Runtime::new(state, reader_view, (900.0, 1600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let rect = runtime
            .elements()
            .iter()
            .find(|element| element.key.as_deref() == Some("book-offer-offer-1-0"))
            .expect("book agreed time")
            .rect;
        let x = rect[0] + rect[2] * 0.5;
        let y = rect[1] + rect[3] * 0.5;
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .state
                .pending_commands
                .iter()
                .any(|command| matches!(
                    command,
                    BackendCommand::BookOffer { offer_id, source_mail_id, fingerprint: fp, slot }
                        if offer_id == "offer-1"
                            && source_mail_id == "work-001"
                            && fp == &fingerprint
                            && *slot == 0
                ))
        );
    }

    #[test]
    fn offer_times_google_calendar_selection_is_explicit() {
        let settings = emc2_core::AvailabilitySettings {
            days: vec![1, 2, 3, 4, 5],
            start: "09:00".into(),
            end: "17:00".into(),
            duration_minutes: 30,
            buffer_minutes: 0,
            time_zone: "UTC".into(),
        };
        let mut state = AppState::demo();
        state.availability_settings = Some(settings);
        state.google_calendars = vec![emc2_core::GoogleCalendarConnection {
            account_id: "acct-work".into(),
            access: true,
            free_busy_access: true,
            generation: "generation".into(),
            calendars: vec![emc2_core::GoogleCalendarInfo {
                id: "primary".into(),
                name: "Private calendar".into(),
                selected: true,
            }],
            selected_ids: None,
            error: None,
        }];
        state.open_mail("work-001");
        state.offer_times.open = true;
        state.offer_times.mail_id = Some("work-001".into());
        state.apply_offer_settings_to_form();
        let mut runtime = Runtime::new(state, reader_view, (900.0, 1600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let rect = runtime
            .elements()
            .iter()
            .find(|element| {
                element.key.as_deref() == Some("offer-google-calendar-acct-work-primary")
            })
            .expect("Google calendar choice")
            .rect;
        runtime.pointer_down(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        runtime.pointer_up(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        for _ in 0..5 {
            runtime.frame(1.0 / 60.0);
        }
        assert_eq!(runtime.state.offer_times.included.len(), 1);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("offer-selected-coverage"))
        );
        let rect = runtime
            .elements()
            .iter()
            .find(|element| element.key.as_deref() == Some("check-free-times"))
            .expect("check action")
            .rect;
        runtime.pointer_down(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        runtime.pointer_up(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .state
                .pending_commands
                .iter()
                .any(|command| matches!(
                    command,
                    BackendCommand::CheckOfferTimes(input)
                        if input.google.len() == 1
                            && input.google[0].account_id == "acct-work"
                            && input.google[0].calendar_ids == vec!["primary".to_string()]
                ))
        );
    }

    #[test]
    fn pending_read_shows_exact_toolbar_status_without_optimistic_read_state() {
        let mut state = AppState::demo();
        state.open_mail("work-001");
        assert!(state.pending_reads.iter().any(|(id, _)| id == "work-001"));
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let text = visible_text(&runtime);
        assert!(text.contains("Read update pending."), "{text}");
        let mail = runtime
            .state
            .messages
            .iter()
            .find(|mail| mail.id == "work-001")
            .expect("fixture mail");
        assert!(mail.unread);
    }

    #[test]
    fn reader_toolbar_exposes_exact_compact_triage_and_more_structure() {
        let runtime = runtime_with("work-001");
        for key in [
            "reader-back",
            "reader-archive",
            "reader-handled",
            "reader-trash",
            "reader-snooze",
            "reader-reply",
            "reader-more",
        ] {
            assert!(runtime.find(key).is_some(), "missing {key}");
        }
        assert!(runtime.find("reader-read-toggle").is_none());
        let text = visible_text(&runtime);
        assert!(text.contains("Archive"), "{text}");
        assert!(text.contains("Mark handled"), "{text}");
        assert!(text.contains("More email actions"), "{text}");
    }

    #[test]
    fn light_background_papers_only_the_selected_dark_scheme_message() {
        let mut state = AppState::demo();
        state.open_mail("work-001");
        state.toggle_reader_paper("work-001");
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("paper-body-work-001").is_some());

        let mut state = AppState::demo();
        state.open_mail("work-001");
        state.toggle_reader_paper("work-001");
        state.open_mail("work-002");
        let mut runtime = Runtime::new(state, reader_view, (900.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("paper-body-work-002").is_none());
    }
}
