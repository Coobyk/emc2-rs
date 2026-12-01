use std::borrow::Cow;

use chrono::{Datelike, TimeZone, Utc};
use emc2_core::{INBOX_TABS, InboxTab, Mail, inbox_tab, reply_preview};
use rune::{
    Color, El, GrowthSpec, ScrollSpec, Span, TextStyle, col, el, hairline, icon, rich, row, text,
};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, Kit, SegmentedControl};

use crate::icons;
use crate::state::{AppState, MailSort, MailView, NavRoute, ReadFilter};
use crate::theme::{CATEGORY_RAIL_HEIGHT, Emc2Theme, RADIUS_CONTROL, RADIUS_PANE};

const ROW_INSET: f32 = 16.0;

pub fn view_mail_list(state: &AppState, theme: &Emc2Theme, kit: &Kit, side_by_side: bool) -> El {
    let (visible, typo_fallback) = state.visible_messages();
    let searching = !state.search_edit.text.trim().is_empty();
    let view = match state.route {
        NavRoute::Mail(view) => view,
        _ => MailView::Inbox,
    };
    let visible: Vec<&Mail> = visible
        .into_iter()
        .filter(|mail| {
            view != MailView::Inbox
                || searching
                || inbox_tab(*mail, &state.rules) == state.inbox_tab
        })
        .collect();

    let mut root = col()
        .key("mail-list")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(theme.surface);
    root = root.child(category_rail(
        state,
        theme,
        kit,
        view,
        searching,
        visible.len(),
        side_by_side,
    ));
    if typo_fallback {
        root = root.child(typo_banner(theme));
    }
    root.child(mail_scroll(state, theme, kit, side_by_side, view, visible))
}

fn category_rail(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    view: MailView,
    searching: bool,
    visible_count: usize,
    compact_tabs: bool,
) -> El {
    let selection_count = state.selected_mail_ids.len();
    let mut rail = row()
        .key("category-rail")
        .w_full()
        .h(CATEGORY_RAIL_HEIGHT)
        .px(ROW_INSET)
        .gap(10.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.line)
        .border_layout();

    rail = rail.child(select_all_checkbox(state, kit));

    let content = if selection_count > 0 {
        bulk_actions(state, theme, kit)
    } else if view == MailView::Inbox && !searching {
        inbox_tabs(state, theme, compact_tabs)
    } else {
        summary_controls(state, theme, kit, view, visible_count)
    };
    rail.child(content.grow(1.0).min_w(0.0).shrink())
}

fn select_all_checkbox(state: &AppState, kit: &Kit) -> El {
    let ids: Vec<String> = state
        .visible_messages()
        .0
        .into_iter()
        .take(200)
        .map(|mail| mail.id.clone())
        .collect();
    let selected = !ids.is_empty() && ids.iter().all(|id| state.selected_mail_ids.contains(id));
    let some_selected = ids.iter().any(|id| state.selected_mail_ids.contains(id));
    Checkbox::new(selected)
        .label("Select all visible messages")
        .hide_label()
        .indeterminate(some_selected && !selected)
        .on_toggle(|state: &mut AppState| state.toggle_select_all())
        .build(kit)
        .key("select-all-checkbox")
}

fn bulk_actions(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let selected: Vec<&Mail> = state
        .messages
        .iter()
        .filter(|mail| state.selected_mail_ids.contains(&mail.id))
        .collect();
    let count = state.selected_mail_ids.len();
    let any_unarchived = selected.iter().any(|mail| !mail.archived);
    let any_unhandled = selected.iter().any(|mail| mail.handled.is_none());
    let any_unread = selected.iter().any(|mail| mail.unread);
    let any_read = selected.iter().any(|mail| !mail.unread);
    let all_pinned =
        !selected.is_empty() && selected.iter().all(|mail| mail.pinned.unwrap_or(false));

    let mut bar = row()
        .key("bulk-actions")
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            text(format!("{count} selected"))
                .font(TextStyle::new(13.0, 600.0))
                .color(theme.text),
        );
    if any_unarchived {
        bar = bar.child(bulk_button(
            kit,
            "bulk-archive",
            "Archive",
            |state: &mut AppState| state.bulk_archive(),
        ));
    }
    if any_unhandled {
        bar = bar.child(bulk_button(
            kit,
            "bulk-handled",
            "Handled",
            |state: &mut AppState| state.bulk_mark_handled(),
        ));
    }
    if any_unread {
        bar = bar.child(bulk_button(
            kit,
            "bulk-mark-read",
            "Mark read",
            |state: &mut AppState| state.bulk_mark_read(false),
        ));
    }
    if any_read {
        bar = bar.child(bulk_button(
            kit,
            "bulk-mark-unread",
            "Mark unread",
            |state: &mut AppState| state.bulk_mark_read(true),
        ));
    }
    bar = bar.child(bulk_button(
        kit,
        "bulk-pin",
        if all_pinned { "Unpin" } else { "Pin" },
        |state: &mut AppState| state.bulk_toggle_pin(),
    ));
    bar.child(
        Button::new("Clear selection")
            .variant(ButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .on_press(|state: &mut AppState| state.selected_mail_ids.clear())
            .build(kit)
            .key("bulk-clear-selection"),
    )
}

fn bulk_button(
    kit: &Kit,
    key: &'static str,
    label: &'static str,
    action: impl Fn(&mut AppState) + Clone + 'static,
) -> El {
    Button::new(label)
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .on_press(move |state: &mut AppState| action(state))
        .build(kit)
        .key(key)
}

fn inbox_tabs(state: &AppState, theme: &Emc2Theme, compact_tabs: bool) -> El {
    let mut tabs = row().key("inbox-tabs").h_full().center_y().gap(2.0);
    for (index, meta) in INBOX_TABS.iter().enumerate() {
        let active = state.inbox_tab == meta.id;
        let count = state.inbox_tab_unread_count(meta.id);
        let show_label = !compact_tabs || active;
        tabs = tabs.child(inbox_tab_button(
            theme, meta.id, meta.label, index, count, active, show_label,
        ));
    }
    tabs
}

fn inbox_tab_button(
    theme: &Emc2Theme,
    tab: InboxTab,
    label: &'static str,
    index: usize,
    unread_count: usize,
    active: bool,
    show_label: bool,
) -> El {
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
        .key(format!("inbox-tab-{}", inbox_tab_slug(tab)))
        .role("tab")
        .label(label)
        .focusable(true)
        .h_full()
        .px(if show_label { 8.0 } else { 7.0 })
        .gap(5.0)
        .center_y()
        .border_sides(
            [0.0, 0.0, if active { 2.0 } else { 0.0 }, 0.0],
            if active {
                theme.accent
            } else {
                Color::TRANSPARENT
            },
        )
        .hover(theme.hover)
        .on_press(move |state: &mut AppState| state.inbox_tab = tab)
        .child(icon(glyph, 15.0).color(hue).a11y_hidden());
    if show_label {
        button = button.child(
            text(label)
                .font(TextStyle::new(12.5, if active { 600.0 } else { 400.0 }))
                .color(if active {
                    theme.text
                } else {
                    theme.text_secondary
                })
                .truncate()
                .a11y_hidden(),
        );
    }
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

fn inbox_tab_slug(tab: InboxTab) -> &'static str {
    match tab {
        InboxTab::Primary => "primary",
        InboxTab::Social => "social",
        InboxTab::Promotions => "promotions",
        InboxTab::Newsletters => "newsletters",
        InboxTab::Transactions => "transactions",
        InboxTab::Updates => "updates",
    }
}

fn summary_controls(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    view: MailView,
    visible_count: usize,
) -> El {
    let title = match view {
        MailView::Inbox => "Inbox",
        MailView::Sent => "Sent",
        MailView::Drafts => "Drafts",
        MailView::Scheduled => "Scheduled",
        MailView::Snoozed => "Snoozed",
        MailView::Handled => "Handled",
        MailView::Archive => "Archive",
        MailView::AllCached => "All cached",
        MailView::Trash => "Trash",
    };
    let read_selected = usize::from(state.read_filter == ReadFilter::Unread);
    let sort_selected = match state.mail_sort {
        MailSort::Newest => 0,
        MailSort::Oldest => 1,
        MailSort::Relevance => 2,
    };
    row()
        .key("mail-summary-controls")
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(format!("{visible_count} in {title}"))
                .font(TextStyle::new(13.0, 500.0))
                .color(theme.text_secondary)
                .truncate()
                .shrink(),
        )
        .child(rune::spacer())
        .child(
            SegmentedControl::new(&["All", "Unread"], Some(read_selected))
                .label("Read filter")
                .width(Some(112.0))
                .on_pick(|state: &mut AppState, index, _| {
                    state.read_filter = if index == 1 {
                        ReadFilter::Unread
                    } else {
                        ReadFilter::All
                    };
                })
                .build(kit)
                .key("mail-read-filter"),
        )
        .child(
            SegmentedControl::new(&["Newest", "Oldest", "Relevance"], Some(sort_selected))
                .label("Sort mail")
                .width(Some(218.0))
                .on_pick(|state: &mut AppState, index, _| {
                    state.mail_sort = match index {
                        1 => MailSort::Oldest,
                        2 => MailSort::Relevance,
                        _ => MailSort::Newest,
                    };
                })
                .build(kit)
                .key("mail-sort-selector"),
        )
}

fn typo_banner(theme: &Emc2Theme) -> El {
    row()
        .key("typo-fallback-banner")
        .w_full()
        .h(28.0)
        .px(ROW_INSET)
        .center_y()
        .fill(theme.accent_soft.alpha(theme.accent_soft.a * 0.55))
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.line_subtle)
        .border_layout()
        .child(
            text("No exact matches; including close matches with one typo.")
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.text_secondary)
                .truncate(),
        )
}

fn mail_scroll(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    side_by_side: bool,
    view: MailView,
    visible: Vec<&Mail>,
) -> El {
    let content = if visible.is_empty() {
        empty_state(theme, view, state)
    } else {
        populated_list(state, theme, kit, side_by_side, visible)
    };
    col()
        .key("mail-list-scroll")
        .scroll(ScrollSpec::default())
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .child(content)
}

#[derive(Clone)]
enum MailListItem {
    Heading(&'static str),
    Mail(String),
}

fn populated_list(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    side_by_side: bool,
    visible: Vec<&Mail>,
) -> El {
    let mut items = Vec::with_capacity(visible.len());
    let mut keys = Vec::with_capacity(visible.len());
    let mut last_bucket: Option<&'static str> = None;
    let group_dates = state.mail_sort != MailSort::Relevance;
    for mail in visible {
        if group_dates {
            let bucket = date_bucket(mail.date, state.now_ms());
            if last_bucket != Some(bucket) {
                items.push(MailListItem::Heading(bucket));
                keys.push(format!(
                    "date-group-{}",
                    bucket.to_ascii_lowercase().replace(' ', "-")
                ));
                last_bucket = Some(bucket);
            }
        }
        items.push(MailListItem::Mail(mail.id.clone()));
        keys.push(format!("mail-row-{}", mail.id));
    }

    let theme = *theme;
    let kit = kit.clone();
    let row_height = if side_by_side || theme.density == crate::theme::Density::Comfortable {
        theme.density.card_height()
    } else {
        theme.density.full_width_row_height()
    };
    let build_items = items.clone();
    col()
        .key("mail-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            items.len(),
            row_height,
            move |_: &AppState, index| Cow::Owned(keys[index].clone()),
            move |state: &AppState, index| match &build_items[index] {
                MailListItem::Heading(bucket) => date_heading(&theme, bucket),
                MailListItem::Mail(id) => {
                    let Some(mail) = state.messages.iter().find(|mail| mail.id == *id) else {
                        return el().key(format!("missing-mail-row-{id}"));
                    };
                    mail_row(state, &theme, &kit, mail, side_by_side)
                }
            },
        )
        .virtual_overscan(0.75, 0.35)
}

fn date_heading(theme: &Emc2Theme, label: &'static str) -> El {
    row()
        .key(format!(
            "date-group-{}",
            label.to_ascii_lowercase().replace(' ', "-")
        ))
        .w_full()
        .h(27.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .fill(theme.surface)
        .sticky_top(0.0)
        .child(
            text(label)
                .font(TextStyle::new(11.0, 500.0))
                .color(theme.text_faint)
                .a11y_hidden(),
        )
        .child(hairline(theme.line_subtle).grow(1.0).min_w(0.0))
        .label(label)
}

fn date_bucket(date_ms: i64, now_ms: i64) -> &'static str {
    let day = 86_400_000_i64;
    let today = now_ms.div_euclid(day);
    let date = date_ms.div_euclid(day);
    match today - date {
        0 => "Today",
        1 => "Yesterday",
        2..=6 => "This week",
        _ => "Earlier",
    }
}

fn mail_row(state: &AppState, theme: &Emc2Theme, kit: &Kit, mail: &Mail, side_by_side: bool) -> El {
    if side_by_side || theme.density == crate::theme::Density::Comfortable {
        card_mail_row(state, theme, kit, mail)
    } else {
        full_width_mail_row(state, theme, kit, mail)
    }
}

fn row_surface(state: &AppState, theme: &Emc2Theme, mail: &Mail, element: El) -> El {
    let open = state.open_mail_id.as_deref() == Some(mail.id.as_str());
    let selected = state.selected_mail_ids.contains(&mail.id);
    let cursor = state.cursor_mail_id.as_deref() == Some(mail.id.as_str());
    let mut element = element.hover(theme.hover);
    if open {
        element = element.fill(theme.selected_soft);
    } else if selected {
        element = element.fill(theme.selected);
    }
    if cursor && state.open_mail_id.is_none() {
        element = element.outline(1.0, -1.0, theme.accent);
    }
    element
}

fn full_width_mail_row(state: &AppState, theme: &Emc2Theme, kit: &Kit, mail: &Mail) -> El {
    let id = mail.id.clone();
    let open_id = mail.id.clone();
    let height = theme.density.full_width_row_height();
    let compact = theme.density == crate::theme::Density::Compact;
    let font_size = if compact { 13.0 } else { 14.0 };
    let mut content = row()
        .key(format!("mail-row-{id}"))
        .role("row")
        .label(format!(
            "{}: {}",
            state.display_text(&mail.sender, Some(mail)),
            state.display_text(&mail.subject, Some(mail))
        ))
        .w_full()
        .h(height)
        .px(ROW_INSET)
        .gap(10.0)
        .center_y()
        .hover_group()
        .focusable(true)
        .on_press(move |state: &mut AppState| state.open_mail(&open_id))
        .child(sender_avatar(state, theme, mail, 24.0))
        .child(sender_column(state, theme, mail, font_size));

    if let Some(chip) = reason_chip(state, theme, mail, false) {
        content = content.child(chip);
    }
    if mail.pinned.unwrap_or(false) {
        content = content.child(
            icon(&icons::PIN, 13.0)
                .key(format!("mail-pin-{id}"))
                .color(theme.accent)
                .label("Pinned"),
        );
    }

    content = content
        .child(
            subject_preview(state, theme, mail, font_size, true)
                .grow(1.0)
                .min_w(0.0),
        )
        .child(full_width_trailing(state, theme, kit, mail));

    row_surface(state, theme, mail, content)
}

fn sender_column(state: &AppState, theme: &Emc2Theme, mail: &Mail, font_size: f32) -> El {
    let mut sender = row()
        .w(196.0)
        .min_w(0.0)
        .shrink()
        .gap(5.0)
        .center_y()
        .child(
            text(state.display_text(&mail.sender, Some(mail)))
                .font(TextStyle::new(
                    font_size,
                    if mail.unread { 600.0 } else { 400.0 },
                ))
                .color(if mail.unread {
                    theme.text
                } else {
                    theme.text_secondary
                })
                .truncate()
                .shrink(),
        );
    if mail.relevance >= 3 {
        sender = sender.child(
            icon(&icons::SPARKLES, 12.0)
                .color(theme.accent)
                .label("Important")
                .shrink(),
        );
    }
    if state.account_filter.is_none()
        && let Some(index) = account_index(state, mail)
    {
        sender = sender.child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(theme.account_dot(index))
                .label("Account color"),
        );
    }
    sender
}

fn full_width_trailing(state: &AppState, theme: &Emc2Theme, kit: &Kit, mail: &Mail) -> El {
    row()
        .center_y()
        .gap(6.0)
        .child(
            text(format_mail_date(mail.date, state.now_ms()))
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.text_muted)
                .align(rune::Align::End),
        )
        .child(row_quick_actions(theme, mail).group_opacity(0.0, 1.0))
        .child(selection_checkbox(state, kit, mail))
}

fn row_quick_actions(theme: &Emc2Theme, mail: &Mail) -> El {
    let archive_id = mail.id.clone();
    let handled_id = mail.id.clone();
    let pin_id = mail.id.clone();
    row()
        .key(format!("mail-actions-{}", mail.id))
        .center_y()
        .gap(2.0)
        .child(quick_icon_button(
            theme,
            &icons::ARCHIVE,
            format!("mail-archive-{archive_id}"),
            "Archive",
            move |state: &mut AppState| state.archive_mail(&archive_id),
        ))
        .child(quick_icon_button(
            theme,
            &icons::HANDLED,
            format!("mail-handled-{handled_id}"),
            "Handled",
            move |state: &mut AppState| state.mark_handled(&handled_id),
        ))
        .child(quick_icon_button(
            theme,
            &icons::PIN,
            format!("mail-pin-action-{pin_id}"),
            "Pin",
            move |state: &mut AppState| state.toggle_pin(&pin_id),
        ))
}

fn quick_icon_button(
    theme: &Emc2Theme,
    glyph: &'static rune::Icon,
    key: String,
    label: &'static str,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .size(25.0, 24.0)
        .center()
        .radius(RADIUS_CONTROL)
        .hover(theme.hover)
        .on_press(action)
        .child(icon(glyph, 14.0).color(theme.text_secondary).a11y_hidden())
}

fn selection_checkbox(state: &AppState, kit: &Kit, mail: &Mail) -> El {
    let id = mail.id.clone();
    let checked = state.selected_mail_ids.contains(&mail.id);
    Checkbox::new(checked)
        .label(format!(
            "Select message from {}",
            state.display_text(&mail.sender, Some(mail))
        ))
        .hide_label()
        .on_toggle(move |state: &mut AppState| {
            if state.selected_mail_ids.contains(&id) {
                state.selected_mail_ids.remove(&id);
            } else {
                state.selected_mail_ids.insert(id.clone());
            }
        })
        .build(kit)
        .key(format!("mail-check-{}", mail.id))
}

fn card_mail_row(state: &AppState, theme: &Emc2Theme, kit: &Kit, mail: &Mail) -> El {
    let id = mail.id.clone();
    let open_id = mail.id.clone();
    let compact = theme.density == crate::theme::Density::Compact;
    let font_size = if compact { 13.0 } else { 14.0 };
    let mut first_line = row().w_full().h(21.0).center_y().gap(6.0).child(
        text(state.display_text(&mail.sender, Some(mail)))
            .font(TextStyle::new(
                font_size,
                if mail.unread { 600.0 } else { 400.0 },
            ))
            .color(if mail.unread {
                theme.text
            } else {
                theme.text_secondary
            })
            .truncate()
            .shrink(),
    );
    if state.account_filter.is_none()
        && let Some(index) = account_index(state, mail)
    {
        first_line = first_line.child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(theme.account_dot(index))
                .label("Account color"),
        );
    }
    if let Some(chip) = reason_chip(state, theme, mail, true) {
        first_line = first_line.child(chip);
    }
    if mail.pinned.unwrap_or(false) {
        first_line = first_line.child(icon(&icons::PIN, 12.0).color(theme.accent).label("Pinned"));
    }
    first_line = first_line.child(rune::spacer()).child(
        text(format_mail_date(mail.date, state.now_ms()))
            .font(TextStyle::new(11.5, 400.0))
            .color(theme.text_muted)
            .align(rune::Align::End),
    );

    let second_line = subject_preview(state, theme, mail, font_size, !compact)
        .w_full()
        .min_w(0.0);

    let content = row()
        .key(format!("mail-row-{id}"))
        .role("row")
        .label(format!(
            "{}: {}",
            state.display_text(&mail.sender, Some(mail)),
            state.display_text(&mail.subject, Some(mail))
        ))
        .w_full()
        .h(theme.density.card_height())
        .px(12.0)
        .gap(10.0)
        .center_y()
        .hover_group()
        .focusable(true)
        .on_press(move |state: &mut AppState| state.open_mail(&open_id))
        .child(sender_avatar(state, theme, mail, 30.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .shrink()
                .gap(1.0)
                .child(first_line)
                .child(second_line),
        )
        .child(selection_checkbox(state, kit, mail));

    row_surface(state, theme, mail, content)
}

fn sender_avatar(state: &AppState, theme: &Emc2Theme, mail: &Mail, size: f32) -> El {
    let (fill, ink) = theme.avatar_colors(&mail.address);
    let sender = state.display_text(&mail.sender, Some(mail));
    let initial = sender
        .chars()
        .find(|ch| ch.is_alphanumeric())
        .unwrap_or('•')
        .to_uppercase()
        .to_string();
    let mut avatar = el()
        .key(format!("mail-avatar-{}", mail.id))
        .size(size, size)
        .radius(size * 0.34)
        .fill(fill)
        .center()
        .label(format!("Avatar for {sender}"))
        .child(
            text(initial)
                .font(TextStyle::new(size * 0.48, 650.0))
                .color(ink)
                .a11y_hidden(),
        );
    if mail.unread {
        avatar = avatar.child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(theme.accent)
                .border(1.0, theme.surface)
                .pin(None, None, Some(0.0), Some(0.0))
                .label("Unread"),
        );
    }
    avatar
}

fn reason_chip(state: &AppState, theme: &Emc2Theme, mail: &Mail, compact: bool) -> Option<El> {
    let reason = mail.reason.trim();
    if reason.is_empty() || (mail.relevance < 3 && !reason.starts_with("May need")) {
        return None;
    }
    let attention = reason.starts_with("May need");
    let (fill, ink) = if attention {
        (theme.reason_bg, theme.reason_ink)
    } else {
        (theme.hover, theme.text_secondary)
    };
    let label = state.display_text(reason, Some(mail));
    Some(
        el().h(if compact { 18.0 } else { 22.0 })
            .max_w(if compact { 112.0 } else { 164.0 })
            .px(6.0)
            .center()
            .radius(6.0)
            .fill(fill)
            .border(1.0, theme.line_subtle)
            .label(label.clone())
            .child(
                text(label)
                    .font(TextStyle::new(if compact { 10.5 } else { 12.0 }, 500.0))
                    .color(ink)
                    .truncate()
                    .a11y_hidden(),
            ),
    )
}

fn subject_preview(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    font_size: f32,
    include_preview: bool,
) -> El {
    let subject = state.display_text(&mail.subject, Some(mail));
    let preview = if include_preview {
        state.display_text(&reply_preview(&mail.body, &mail.preview), Some(mail))
    } else {
        String::new()
    };
    let separator = if preview.is_empty() { "" } else { " — " };
    let content = format!("{subject}{separator}{preview}");
    let subject_weight = if mail.unread { 500.0 } else { 400.0 };
    let mut spans = vec![Span::new(0, subject.len()).weight(subject_weight)];
    if !preview.is_empty() {
        spans.push(
            Span::new(subject.len() + separator.len(), content.len()).color(theme.text_faint),
        );
    }
    rich(content, spans)
        .font(TextStyle::new(font_size, 400.0))
        .color(if mail.unread {
            theme.text
        } else {
            theme.text_secondary
        })
        .truncate()
}

fn account_index(state: &AppState, mail: &Mail) -> Option<usize> {
    state
        .accounts
        .iter()
        .position(|account| account.id == mail.account_id)
}

fn format_mail_date(date_ms: i64, now_ms: i64) -> String {
    let Some(date) = Utc.timestamp_millis_opt(date_ms).single() else {
        return String::new();
    };
    let Some(now) = Utc.timestamp_millis_opt(now_ms).single() else {
        return date.format("%Y-%m-%d").to_string();
    };
    let day = 86_400_000_i64;
    if date_ms.div_euclid(day) == now_ms.div_euclid(day) {
        return date.format("%H:%M").to_string();
    }
    if date.year() == now.year() {
        return date.format("%b %d, %H:%M").to_string();
    }
    date.format("%b %d, %Y").to_string()
}

fn empty_state(theme: &Emc2Theme, view: MailView, state: &AppState) -> El {
    let searching = !state.search_edit.text.trim().is_empty();
    let (glyph, heading, explanation) = match view {
        MailView::Handled => (
            &icons::CHECK,
            "Nothing handled yet",
            "Handled mail appears here as a local, reversible record. Use it when a message needs no more work; archiving still keeps Done mail out of the inbox without deleting it.",
        ),
        MailView::Inbox if searching => (
            &icons::INBOX,
            "No matching mail",
            "Try fewer words, check the spelling, or reset filters to search across every cached message.",
        ),
        MailView::Inbox => (
            &icons::INBOX,
            "This tab is clear",
            "New incoming mail for this category will appear here. Other inbox categories stay available above.",
        ),
        MailView::Sent => (
            &icons::SENT,
            "No sent mail",
            "Messages you send from Emc² will appear here after delivery.",
        ),
        MailView::Snoozed => (
            &icons::SNOOZED,
            "Nothing snoozed",
            "Snoozed messages wait here locally and return to the inbox when their time comes.",
        ),
        MailView::Archive => (
            &icons::ARCHIVE,
            "Archive is empty",
            "Archived mail is out of the inbox but still searchable here. Emc² archives mail and never uses Done to delete it.",
        ),
        MailView::Trash => (
            &icons::TRASH,
            "Trash is empty",
            "Deleted conversations from connected mailboxes will appear here.",
        ),
        MailView::AllCached => (
            &icons::ALL_MAIL,
            "No cached mail",
            "Connect an account or broaden the current filters to see cached mail.",
        ),
        MailView::Drafts => (
            &icons::DRAFTS,
            "No drafts",
            "Saved drafts will appear here until you send or delete them.",
        ),
        MailView::Scheduled => (
            &icons::SCHEDULED,
            "Nothing scheduled",
            "Messages scheduled for later delivery will wait here.",
        ),
    };

    col()
        .key("mail-empty-state")
        .w_full()
        .min_h(360.0)
        .center()
        .gap(12.0)
        .padding(32.0)
        .child(
            el().size(48.0, 48.0)
                .radius(RADIUS_PANE)
                .fill(theme.raised)
                .center()
                .child(icon(glyph, 28.0).color(theme.text_muted).a11y_hidden())
                .label(heading),
        )
        .child(
            text(heading)
                .font(TextStyle::new(17.0, 600.0))
                .color(theme.text)
                .align(rune::Align::Center),
        )
        .child(
            text(explanation)
                .font(TextStyle::new(13.5, 400.0).lh(20.0))
                .color(theme.text_secondary)
                .align(rune::Align::Center)
                .max_w(440.0)
                .wrap(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    fn list_view(state: &AppState, _: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&state.theme, true);
        let kit = theme.to_kit();
        view_mail_list(state, &theme, &kit, false)
    }

    fn runtime() -> Runtime<AppState> {
        let mut runtime = Runtime::new(
            AppState::demo(),
            list_view,
            (1120.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        runtime
    }

    #[test]
    fn inbox_tabs_and_demo_rows_render() {
        let runtime = runtime();
        for key in [
            "inbox-tab-primary",
            "inbox-tab-social",
            "inbox-tab-promotions",
            "inbox-tab-newsletters",
            "inbox-tab-transactions",
            "inbox-tab-updates",
        ] {
            assert!(runtime.find(key).is_some(), "missing {key}");
        }
        assert!(runtime.find("select-all-checkbox").is_some());
        assert!(
            runtime.elements().iter().any(|element| element
                .key
                .as_deref()
                .is_some_and(|key| key.starts_with("mail-row-"))),
            "demo mail rows render"
        );
    }

    #[test]
    fn clicking_a_mail_row_opens_it() {
        let mut runtime = runtime();
        let id = {
            let state = &runtime.state;
            state
                .visible_messages()
                .0
                .into_iter()
                .find(|mail| inbox_tab(*mail, &state.rules) == state.inbox_tab)
                .expect("demo has visible primary mail")
                .id
                .clone()
        };
        let key = format!("mail-row-{id}");
        let (x, y) = runtime.find(&key).expect("mail row is mounted");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.open_mail_id.as_deref(), Some(id.as_str()));
    }
}
