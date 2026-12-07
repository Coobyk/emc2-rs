use std::borrow::Cow;
use std::cell::RefCell;

use chrono::{Datelike, Local, TimeZone};
use emc2_core::{INBOX_TABS, InboxTab, Mail, MailDirection, inbox_tab, reply_preview};
use rune::{
    Color, El, GrowthSpec, Key, KeyEvent, ScrollSpec, Span, SurfaceFit, TextStyle, Tx, col, el,
    hairline, icon, rich, row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use crate::icons;
use crate::state::{
    AppState, BackendCommand, BulkMailItemStatus, BulkMailOutcome, MailSort, MailView, NavRoute,
    ReadFilter, RelevanceFilter,
};
use crate::theme::{CATEGORY_RAIL_HEIGHT, Emc2Theme, MailRowLayout, RADIUS_CONTROL, RADIUS_PANE};

const ROW_INSET: f32 = 16.0;
const SELECT_ALL_LIMIT: usize = 200;
const KEY_SEPARATOR: char = '\u{1f}';

#[derive(Default)]
struct ListInteractionState {
    anchor: Option<String>,
}

thread_local! {
    static LIST_INTERACTION: RefCell<ListInteractionState> =
        RefCell::new(ListInteractionState::default());
}

fn interaction_read<T>(f: impl FnOnce(&ListInteractionState) -> T) -> T {
    LIST_INTERACTION.with(|state| f(&state.borrow()))
}

fn interaction_update(f: impl FnOnce(&mut ListInteractionState)) {
    LIST_INTERACTION.with(|state| f(&mut state.borrow_mut()));
}

fn encode_key_part(value: &str) -> String {
    value.replace('%', "%25").replace(KEY_SEPARATOR, "%1F")
}

fn decode_key_part(value: &str) -> String {
    value
        .replace("%1F", &KEY_SEPARATOR.to_string())
        .replace("%25", "%")
}

/// Collision-proof row identity used by the list. AppState still uses bare ids in its
/// reader/backend contract; selection, anchors and exact list mutations use this composite key.
fn mail_key(mail: &Mail) -> String {
    format!(
        "{}{}{}",
        encode_key_part(&mail.account_id),
        KEY_SEPARATOR,
        encode_key_part(&mail.id)
    )
}

fn split_mail_key(key: &str) -> (Option<String>, String) {
    if let Some((account, id)) = key.split_once(KEY_SEPARATOR) {
        (Some(decode_key_part(account)), decode_key_part(id))
    } else {
        (None, decode_key_part(key))
    }
}

fn key_matches(mail: &Mail, key: &str) -> bool {
    match split_mail_key(key) {
        (Some(account), id) => mail.account_id == account && mail.id == id,
        (None, id) => mail.id == id,
    }
}

fn canonical_visible_messages(state: &AppState) -> (Vec<&Mail>, bool) {
    let (visible, typo_fallback) = state.visible_messages();
    let searching = !state.search_edit.text.trim().is_empty();
    let view = match state.route {
        NavRoute::Mail(view) => view,
        _ => MailView::Inbox,
    };
    let visible = visible
        .into_iter()
        .filter(|mail| {
            view != MailView::Inbox
                || searching
                || inbox_tab(*mail, &state.rules) == state.inbox_tab
        })
        .collect();
    (visible, typo_fallback)
}

fn canonical_keys(state: &AppState) -> Vec<String> {
    canonical_visible_messages(state)
        .0
        .iter()
        .map(|mail| mail_key(mail))
        .collect()
}

fn row_element_key(key: &str) -> String {
    let encoded: String = key.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!("mail-row-{encoded}")
}

fn selected_in_scope(state: &AppState) -> Vec<String> {
    let canonical = canonical_keys(state);
    state
        .selected_mail_ids
        .iter()
        .filter_map(|selected| {
            if canonical.iter().any(|key| key == selected) {
                return Some(selected.clone());
            }
            let bare = split_mail_key(selected).1;
            if bare == *selected
                && state.messages.iter().filter(|mail| mail.id == bare).count() == 1
            {
                canonical
                    .iter()
                    .find(|key| split_mail_key(key).1 == bare)
                    .cloned()
            } else {
                None
            }
        })
        .collect()
}

fn set_selected(state: &mut AppState, key: &str, selected: bool) {
    if selected {
        state.selected_mail_ids.insert(key.to_string());
    } else {
        state.selected_mail_ids.remove(key);
        state.selected_mail_ids.remove(&split_mail_key(key).1);
    }
}

fn clear_list_selection(state: &mut AppState) {
    state.selected_mail_ids.clear();
    interaction_update(|interaction| {
        interaction.anchor = None;
    });
}

fn selection_range(keys: &[String], anchor: Option<&str>, target: &str) -> Vec<String> {
    let Some(end) = keys.iter().position(|key| key == target) else {
        return Vec::new();
    };
    let start = anchor
        .and_then(|anchor| keys.iter().position(|key| key == anchor))
        .unwrap_or(end);
    let (start, end) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    keys[start..=end].to_vec()
}

fn apply_range_selection(state: &mut AppState, target: &str, additive: bool) {
    let keys = canonical_keys(state);
    let anchor = interaction_read(|interaction| interaction.anchor.clone())
        .or_else(|| state.cursor_mail_id.clone());
    let range = selection_range(&keys, anchor.as_deref(), target);
    if !additive {
        state.selected_mail_ids.clear();
    }
    for key in range.iter().take(SELECT_ALL_LIMIT) {
        set_selected(state, key, true);
    }
    state.cursor_mail_id = Some(target.to_string());
}

/// Open the exact account/message pair. The reader still receives the current bare-id
/// contract, but read persistence and cursor state are anchored to the composite row key.
fn open_mail_exact(state: &mut AppState, key: &str) {
    if !state.messages.iter().any(|mail| key_matches(mail, key)) {
        return;
    }
    state.open_mail(key);
}

fn mail_is_sent(mail: &Mail) -> bool {
    mail.direction == Some(MailDirection::Sent)
}

fn handle_list_key(state: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let keys = canonical_keys(state);
    if ev.key == Key::Escape {
        if !state.selected_mail_ids.is_empty() {
            clear_list_selection(state);
            return true;
        }
        if state.open_mail_id.is_some() {
            state.close_reader();
            return true;
        }
        return false;
    }

    let command = if cfg!(target_os = "macos") {
        ev.mods.cmd
    } else {
        ev.mods.ctrl
    };
    let select_all_text = matches!(&ev.key, Key::Text(text) if text.eq_ignore_ascii_case("a"));
    if command && !ev.mods.alt && !ev.mods.shift && select_all_text {
        let capped: Vec<String> = keys.iter().take(SELECT_ALL_LIMIT).cloned().collect();
        let selected = selected_in_scope(state);
        if !capped.is_empty() && capped.iter().all(|key| selected.contains(key)) {
            clear_list_selection(state);
        } else {
            for key in &capped {
                set_selected(state, key, true);
            }
            if keys.len() > SELECT_ALL_LIMIT {
                state.status_note = Some(format!(
                    "Selected first {SELECT_ALL_LIMIT} visible messages"
                ));
            }
        }
        return true;
    }

    let plain = !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt && !ev.mods.logo;
    let x_key = matches!(&ev.key, Key::Text(text) if text.eq_ignore_ascii_case("x"));
    if plain && !ev.mods.shift && x_key {
        let key = state
            .cursor_mail_id
            .clone()
            .filter(|cursor| keys.iter().any(|key| key == cursor))
            .or_else(|| keys.first().cloned());
        if let Some(key) = key {
            let selected = state.selected_mail_ids.contains(&key);
            set_selected(state, &key, !selected);
            interaction_update(|interaction| interaction.anchor = Some(key));
        }
        return true;
    }

    let vertical = if ev.key == Key::Up {
        Some(true)
    } else if ev.key == Key::Down {
        Some(false)
    } else {
        None
    };
    if let Some(previous) = vertical.filter(|_| plain) {
        if keys.is_empty() {
            return true;
        }
        let cursor_matches = |key: &String| {
            state.cursor_mail_id.as_deref() == Some(key.as_str())
                || state
                    .cursor_mail_id
                    .as_deref()
                    .is_some_and(|cursor| split_mail_key(key).1 == cursor)
                || state
                    .open_mail_id
                    .as_deref()
                    .is_some_and(|open| split_mail_key(key).1 == open)
        };
        let current = keys.iter().position(cursor_matches);
        let next = match current {
            Some(0) if previous => 0,
            Some(index) if previous => index - 1,
            Some(index) => (index + 1).min(keys.len() - 1),
            None if previous => keys.len() - 1,
            None => 0,
        };
        let key = keys[next].clone();
        if ev.mods.shift {
            apply_range_selection(state, &key, true);
        } else if state.open_mail_id.is_some() {
            open_mail_exact(state, &key);
        } else {
            state.cursor_mail_id = Some(key.clone());
            interaction_update(|interaction| interaction.anchor = Some(key.clone()));
        }
        let element_key = row_element_key(&key);
        tx.focus(element_key.clone(), true);
        tx.scroll_into_view_in("mail-list-scroll", element_key);
        return true;
    }

    if ev.key == Key::Enter && plain && !ev.mods.shift {
        if let Some(key) = keys
            .iter()
            .find(|key| {
                state.cursor_mail_id.as_deref() == Some(key.as_str())
                    || state.cursor_mail_id.as_deref() == Some(split_mail_key(key).1.as_str())
            })
            .cloned()
            .or_else(|| keys.first().cloned())
        {
            open_mail_exact(state, &key);
        }
        return true;
    }

    false
}

pub fn view_mail_list(state: &AppState, theme: &Emc2Theme, kit: &Kit, side_by_side: bool) -> El {
    let (visible, typo_fallback) = canonical_visible_messages(state);
    let searching = !state.search_edit.text.trim().is_empty();
    let view = match state.route {
        NavRoute::Mail(view) => view,
        _ => MailView::Inbox,
    };

    let mut root = col()
        .key("mail-list")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(theme.surface)
        .focusable(true)
        .on_key(|state: &mut AppState, ev: &KeyEvent, tx: &mut Tx| handle_list_key(state, ev, tx));
    root = root.child(category_rail(
        state,
        theme,
        kit,
        view,
        searching,
        visible.len(),
        side_by_side,
        typo_fallback,
    ));
    if state.bulk_mail_batch_pending() {
        root = root.child(bulk_progress(theme));
    }
    if let Some(outcome) = &state.bulk_mail_outcome {
        root = root.child(bulk_outcome_panel(state, theme, kit, outcome));
    }
    root = root.child(mail_scroll(state, theme, kit, side_by_side, view, visible));
    root
}

fn bulk_progress(theme: &Emc2Theme) -> El {
    row()
        .key("bulk-progress")
        .role("status")
        .w_full()
        .px(12.0)
        .py(6.0)
        .child(
            text("Applying message actions… You can keep using the app.")
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.text_muted),
        )
}

fn bulk_outcome_panel(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    outcome: &BulkMailOutcome,
) -> El {
    let count = |status| {
        outcome
            .results
            .iter()
            .filter(|result| result.status == status)
            .count()
    };
    let done = count(BulkMailItemStatus::Done);
    let failed = count(BulkMailItemStatus::Failed);
    let unknown = count(BulkMailItemStatus::Unknown);
    let mut panel = col()
        .key("bulk-result")
        .w_full()
        .padding(8.0)
        .gap(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.line)
        .border_layout()
        .child(
            row()
                .key("bulk-result-summary")
                .role("button")
                .label(if state.bulk_outcome_open {
                    "Hide action results"
                } else {
                    "Review action results"
                })
                .focusable(true)
                .center_y()
                .gap(6.0)
                .on_press(|state: &mut AppState| {
                    state.bulk_outcome_open = !state.bulk_outcome_open;
                })
                .child(
                    icon(
                        if state.bulk_outcome_open {
                            &crate::icons::CHEVRON_UP
                        } else {
                            &crate::icons::CHEVRON_DOWN
                        },
                        12.0,
                    )
                    .color(theme.text_muted),
                )
                .child(
                    text("Review action results")
                        .font(TextStyle::new(12.5, 550.0))
                        .color(theme.text),
                ),
        );
    if state.bulk_outcome_open {
        panel = panel.child(
            text(format!("{done} done, {failed} failed, {unknown} unknown."))
                .font(TextStyle::new(12.0, 400.0))
                .color(theme.text_muted),
        );
        if failed + unknown > 0 {
            panel = panel.child(
                text("Failed items were not applied. Check your provider and sync before acting on unknown items. No actions were retried.")
                    .font(TextStyle::new(12.0, 400.0))
                    .color(theme.text_muted),
            );
            panel = panel.child(
                row()
                    .key("bulk-result-rows-summary")
                    .role("button")
                    .label(if state.bulk_outcome_rows_open {
                        "Hide failed and unknown messages"
                    } else {
                        "See failed and unknown messages"
                    })
                    .focusable(true)
                    .center_y()
                    .gap(6.0)
                    .on_press(|state: &mut AppState| {
                        state.bulk_outcome_rows_open = !state.bulk_outcome_rows_open;
                    })
                    .child(
                        icon(
                            if state.bulk_outcome_rows_open {
                                &crate::icons::CHEVRON_UP
                            } else {
                                &crate::icons::CHEVRON_DOWN
                            },
                            12.0,
                        )
                        .color(theme.text_muted),
                    )
                    .child(
                        text("See failed and unknown messages")
                            .font(TextStyle::new(12.0, 500.0))
                            .color(theme.text),
                    ),
            );
            if state.bulk_outcome_rows_open {
                let mut rows = col().key("bulk-result-rows").w_full().gap(3.0);
                for (index, result) in outcome.results.iter().enumerate() {
                    if result.status == BulkMailItemStatus::Done {
                        continue;
                    }
                    let status = match result.status {
                        BulkMailItemStatus::Done => "done",
                        BulkMailItemStatus::Failed => "failed",
                        BulkMailItemStatus::Unknown => "unknown",
                    };
                    let account = state
                        .accounts
                        .iter()
                        .enumerate()
                        .find(|(_, account)| account.id == result.account_id)
                        .map(|(account_index, account)| {
                            crate::shell::account_label(state, account_index, account)
                        })
                        .unwrap_or_else(|| "Unavailable account".into());
                    let subject = outcome
                        .items
                        .iter()
                        .find(|mail| {
                            mail.id == result.mail_id && mail.account_id == result.account_id
                        })
                        .map(|mail| {
                            state.display_text(
                                if mail.subject.trim().is_empty() {
                                    "(no subject)"
                                } else {
                                    &mail.subject
                                },
                                Some(mail),
                            )
                        })
                        .unwrap_or_default();
                    rows = rows.child(
                        text(format!(
                            "Message {}, {account}: {status} · {subject}",
                            index + 1
                        ))
                        .font(TextStyle::new(12.0, 400.0))
                        .color(theme.text_muted),
                    );
                }
                panel = panel.child(rows);
            }
        }
        panel = panel.child(
            Button::new("Dismiss results")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .on_press(|state: &mut AppState| state.dismiss_bulk_mail_outcome())
                .build(kit)
                .key("bulk-result-dismiss"),
        );
    }
    panel
}

#[allow(clippy::too_many_arguments)]
fn category_rail(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    view: MailView,
    searching: bool,
    visible_count: usize,
    compact_tabs: bool,
    typo_fallback: bool,
) -> El {
    let selection_count = selected_in_scope(state).len();
    let mut rail = row()
        .key("category-rail")
        .w_full()
        .h(CATEGORY_RAIL_HEIGHT)
        .px(ROW_INSET)
        .gap(10.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.line)
        .border_layout();

    rail = rail.child(select_all_checkbox(state, theme));

    let content = if selection_count > 0 {
        bulk_actions(state, theme, kit)
    } else if view == MailView::Inbox && !searching {
        row()
            .key("inbox-primary-controls")
            .w_full()
            .center_y()
            .gap(8.0)
            .child(inbox_tabs(state, theme, compact_tabs))
            .child(rune::spacer())
    } else {
        summary_controls(state, theme, kit, view, visible_count, typo_fallback)
    };
    rail.child(content.grow(1.0).min_w(0.0).shrink())
}

fn mail_checkbox(
    theme: &Emc2Theme,
    checked: bool,
    indeterminate: bool,
    label: String,
    key: String,
    on_toggle: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let on = checked || indeterminate;
    let mark = if indeterminate {
        el().size(8.0, 2.0)
            .radius(1.0)
            .fill(theme.primary_ink)
            .a11y_hidden()
    } else {
        icon(&icons::CHECK, 10.0)
            .color(theme.primary_ink)
            .opacity(if checked { 1.0 } else { 0.0 })
            .a11y_hidden()
    };
    let control = el()
        .key("control")
        .size(16.0, 16.0)
        .center()
        .radius(4.0)
        .fill(if on { theme.accent } else { Color::TRANSPARENT })
        .border(1.0, if on { theme.accent } else { theme.control_edge })
        .child(mark);
    let root = row()
        .key(key)
        .role("checkbox")
        .label(label)
        .focusable(true)
        .focus_ring(1.5, 2.0, theme.accent)
        .focus_ring_radius(6.0)
        .center_y()
        .child(control.a11y_hidden())
        .on_press_tx(on_toggle);
    if indeterminate {
        root.checked_mixed()
    } else {
        root.checked(checked)
    }
}

fn select_all_checkbox(state: &AppState, theme: &Emc2Theme) -> El {
    let ids = canonical_keys(state);
    let capped: Vec<String> = ids.iter().take(SELECT_ALL_LIMIT).cloned().collect();
    let selected_keys = selected_in_scope(state);
    let selected = !capped.is_empty()
        && capped
            .iter()
            .all(|id| selected_keys.contains(id) || state.selected_mail_ids.contains(id));
    let some_selected = capped
        .iter()
        .any(|id| selected_keys.contains(id) || state.selected_mail_ids.contains(id));
    mail_checkbox(
        theme,
        selected,
        some_selected && !selected,
        "Select all visible messages".to_string(),
        "select-all-checkbox".to_string(),
        move |state: &mut AppState, _: &mut Tx| {
            if selected {
                for id in &capped {
                    set_selected(state, id, false);
                }
            } else {
                for id in &capped {
                    set_selected(state, id, true);
                }
                if ids.len() > SELECT_ALL_LIMIT {
                    state.status_note = Some(format!(
                        "Selected first {SELECT_ALL_LIMIT} visible messages"
                    ));
                }
            }
        },
    )
}

fn bulk_actions(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let keys = selected_in_scope(state);
    let selected: Vec<&Mail> = keys
        .iter()
        .filter_map(|key| state.messages.iter().find(|mail| key_matches(mail, key)))
        .collect();
    let count = keys.len();
    let view = match state.route {
        NavRoute::Mail(view) => view,
        _ => MailView::Inbox,
    };
    let sent_only = !selected.is_empty() && selected.iter().all(|mail| mail_is_sent(mail));
    let any_unarchived = selected.iter().any(|mail| !mail.archived);
    let any_archived = selected.iter().any(|mail| mail.archived);
    let any_unread = selected.iter().any(|mail| mail.unread);
    let any_read = selected.iter().any(|mail| !mail.unread);
    let any_unpinned = selected.iter().any(|mail| !mail.pinned.unwrap_or(false));
    let any_pinned = selected.iter().any(|mail| mail.pinned.unwrap_or(false));
    let actions_blocked = state.syncing
        || state.bulk_mail_batch_pending()
        || keys.iter().any(|key| state.mail_mutation_busy(key));

    let mut bar = row()
        .key("bulk-actions")
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            text(if count >= SELECT_ALL_LIMIT {
                format!("{count} selected (first {SELECT_ALL_LIMIT})")
            } else {
                format!("{count} selected")
            })
            .font(TextStyle::new(13.0, 600.0))
            .color(theme.text),
        );

    if any_unread {
        let keys = keys.clone();
        bar = bar.child(bulk_button(
            kit,
            "bulk-mark-read",
            "Mark as read",
            actions_blocked,
            move |state| {
                state.run_bulk_action(&keys, crate::state::BulkMailAction::Read, None);
            },
        ));
    }
    if any_read {
        let keys = keys.clone();
        bar = bar.child(bulk_button(
            kit,
            "bulk-mark-unread",
            "Mark as unread",
            actions_blocked,
            move |state| {
                state.run_bulk_action(&keys, crate::state::BulkMailAction::Unread, None);
            },
        ));
    }
    if !sent_only && any_unarchived {
        let keys = keys.clone();
        bar = bar.child(bulk_button(
            kit,
            "bulk-archive",
            if view == MailView::Inbox {
                "Done"
            } else {
                "Archive"
            },
            actions_blocked,
            move |state| {
                state.run_bulk_action(&keys, crate::state::BulkMailAction::Archive, None);
            },
        ));
    }
    if !sent_only && any_archived {
        let keys = keys.clone();
        bar = bar.child(bulk_button(
            kit,
            "bulk-move-inbox",
            "Move to Inbox",
            actions_blocked,
            move |state| {
                state.run_bulk_action(&keys, crate::state::BulkMailAction::Inbox, None);
            },
        ));
    }
    if !sent_only {
        let keys = keys.clone();
        bar = bar.child(bulk_button(
            kit,
            "bulk-snooze",
            "Snooze",
            actions_blocked,
            move |state| {
                state.open_bulk_snooze_dialog(keys.clone());
            },
        ));
    }

    if any_unpinned {
        let pin_keys = keys.clone();
        bar = bar.child(bulk_button(
            kit,
            "bulk-pin",
            "Pin",
            actions_blocked,
            move |state| {
                state.run_bulk_action(&pin_keys, crate::state::BulkMailAction::Pin, None);
            },
        ));
    }
    if any_pinned {
        let pin_keys = keys.clone();
        bar = bar.child(bulk_button(
            kit,
            "bulk-unpin",
            "Unpin",
            actions_blocked,
            move |state| {
                state.run_bulk_action(&pin_keys, crate::state::BulkMailAction::Unpin, None);
            },
        ));
    }

    let trash_keys = keys.clone();
    bar = bar.child(bulk_button(
        kit,
        "bulk-trash",
        "Move to Trash",
        actions_blocked,
        move |state| {
            state.open_bulk_trash_dialog(trash_keys.clone());
        },
    ));
    bar.child(
        Button::new("Clear selection")
            .variant(ButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .on_press(|state: &mut AppState| clear_list_selection(state))
            .build(kit)
            .key("bulk-clear-selection"),
    )
}

fn bulk_button(
    kit: &Kit,
    key: &'static str,
    label: &'static str,
    disabled: bool,
    action: impl Fn(&mut AppState) + Clone + 'static,
) -> El {
    Button::new(label)
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .disabled(disabled)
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
    typo_fallback: bool,
) -> El {
    let mut controls = row()
        .key("mail-summary-controls")
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(format!(
                "{visible_count} cached {}{}",
                if visible_count == 1 {
                    "message"
                } else {
                    "messages"
                },
                if typo_fallback {
                    " · No exact match, showing close spellings"
                } else {
                    ""
                }
            ))
            .font(TextStyle::new(13.0, 500.0))
            .color(theme.text_secondary)
            .truncate()
            .shrink(),
        )
        .child(rune::spacer());
    if matches!(view, MailView::Sent | MailView::AllCached) {
        let all_accounts = state.account_filter.is_none();
        let scope_busy = if let Some(account_id) = state.account_filter.as_deref() {
            state.account_mail_busy(account_id)
        } else {
            state
                .accounts
                .iter()
                .any(|account| state.account_mail_busy(&account.id))
        };
        let disabled = state.accounts.is_empty()
            || state.syncing
            || state.sent_sync_pending
            || scope_busy
            || !state.pending_sends.is_empty();
        controls = controls.child(
            Button::new("Fetch Sent")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .disabled(disabled)
                .help(if all_accounts {
                    "Fetch up to 50 Sent messages per account"
                } else {
                    "Fetch up to 50 Sent messages"
                })
                .on_press(move |state: &mut AppState| {
                    if state.sent_sync_pending {
                        return;
                    }
                    let account_ids = if all_accounts {
                        state
                            .accounts
                            .iter()
                            .map(|account| account.id.clone())
                            .collect()
                    } else {
                        state
                            .account_filter
                            .as_ref()
                            .map(|id| vec![id.clone()])
                            .unwrap_or_default()
                    };
                    let scope = if all_accounts {
                        crate::state::ActionScope::Accounts
                    } else {
                        crate::state::ActionScope::Account(
                            state.account_filter.clone().unwrap_or_default(),
                        )
                    };
                    if state.perform_scoped(
                        scope,
                        BackendCommand::SyncSent {
                            account_ids: account_ids.clone(),
                            notice: true,
                        },
                    ) {
                        state.sent_sync_pending = true;
                        state.sent_sync_accounts = account_ids.iter().cloned().collect();
                        state.sent_sync_notice_pending = true;
                    }
                })
                .build(kit)
                .key("fetch-sent"),
        );
    }
    controls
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
        if state.syncing && state.messages.is_empty() {
            loading_skeleton(theme)
        } else if let Some(error) = list_load_error(state) {
            load_error_state(theme, kit, &error)
        } else {
            empty_state(theme, view, state, kit)
        }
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
        let key = mail_key(mail);
        items.push(MailListItem::Mail(key.clone()));
        keys.push(row_element_key(&key));
    }

    let theme = *theme;
    let kit = kit.clone();
    let geometry = theme.mail_row_geometry(
        if side_by_side {
            MailRowLayout::Card
        } else {
            MailRowLayout::FullWidth
        },
        side_by_side,
    );
    let row_height = geometry.height;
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
                MailListItem::Mail(key) => {
                    let Some(mail) = state.messages.iter().find(|mail| key_matches(mail, key))
                    else {
                        return el().key(format!("missing-mail-row-{}", row_element_key(key)));
                    };
                    let position = build_items[..=index]
                        .iter()
                        .filter(|item| matches!(item, MailListItem::Mail(_)))
                        .count();
                    let count = build_items
                        .iter()
                        .filter(|item| matches!(item, MailListItem::Mail(_)))
                        .count();
                    mail_row(state, &theme, &kit, mail, side_by_side, position, count)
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
        .h(if theme.density == crate::theme::Density::Compact {
            27.0
        } else {
            30.0
        })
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

fn local_day_number(timestamp_ms: i64) -> i32 {
    Local
        .timestamp_millis_opt(timestamp_ms)
        .single()
        .unwrap_or_else(Local::now)
        .date_naive()
        .num_days_from_ce()
}

fn date_bucket(date_ms: i64, now_ms: i64) -> &'static str {
    match local_day_number(now_ms) - local_day_number(date_ms) {
        0 => "Today",
        1 => "Yesterday",
        diff if diff < 7 => "This week",
        diff if diff < 30 => "This month",
        _ => "Earlier",
    }
}

fn mail_row(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    mail: &Mail,
    side_by_side: bool,
    position: usize,
    count: usize,
) -> El {
    if side_by_side {
        card_mail_row(state, theme, kit, mail, position, count)
    } else {
        full_width_mail_row(state, theme, kit, mail, position, count)
    }
}

fn row_surface(state: &AppState, theme: &Emc2Theme, mail: &Mail, element: El) -> El {
    let open = state.open_mail_id.as_deref() == Some(mail.id.as_str());
    let key = mail_key(mail);
    let (_, bare_id) = split_mail_key(&key);
    let legacy_unique = state
        .messages
        .iter()
        .filter(|candidate| candidate.id == bare_id)
        .count()
        == 1;
    let selected = state.selected_mail_ids.contains(&key)
        || (legacy_unique && state.selected_mail_ids.contains(&bare_id));
    let cursor = state.cursor_mail_id.as_deref() == Some(key.as_str())
        || (legacy_unique && state.cursor_mail_id.as_deref() == Some(mail.id.as_str()));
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

fn full_width_mail_row(
    state: &AppState,
    theme: &Emc2Theme,
    _kit: &Kit,
    mail: &Mail,
    position: usize,
    count: usize,
) -> El {
    let id = mail.id.clone();
    let key = mail_key(mail);
    let key_for_press = key.clone();
    let key_for_double = key.clone();
    let narrow = false;
    let geometry = theme.mail_row_geometry(MailRowLayout::FullWidth, narrow);
    let height = geometry.height;
    let font_size = geometry.font_size;
    let mut content = row()
        .key(row_element_key(&key))
        .role("row")
        .label(accessible_row_label(state, mail, position, count))
        .w_full()
        .h(height)
        .px(ROW_INSET)
        .gap(geometry.avatar_gap)
        .center_y()
        .hover_group()
        .focusable(true)
        .on_press_tx(move |state: &mut AppState, tx: &mut Tx| {
            if tx.mods().shift {
                apply_range_selection(state, &key_for_press, true);
            } else {
                state.cursor_mail_id = Some(key_for_press.clone());
                interaction_update(|interaction| interaction.anchor = Some(key_for_press.clone()));
                if state.single_click_open {
                    open_mail_exact(state, &key_for_press);
                }
            }
            tx.focus(row_element_key(&key_for_press), false);
        })
        .on_double_press(move |state: &mut AppState| {
            if !state.single_click_open {
                open_mail_exact(state, &key_for_double);
            }
        })
        .on_secondary_press({
            let key = key.clone();
            move |state: &mut AppState, point, _tx| {
                state.cursor_mail_id = Some(key.clone());
                state.open_reader_menu(
                    &split_mail_key(&key).1,
                    crate::state::MenuAnchor::Pointer {
                        x: point.x,
                        y: point.y,
                        return_key: row_element_key(&key),
                    },
                );
            }
        })
        .child(selection_checkbox(state, theme, mail))
        .child(sender_avatar(
            state,
            theme,
            mail,
            geometry.avatar_size,
            false,
        ))
        .child(full_width_text_line(state, theme, mail, font_size));

    if mail.pinned.unwrap_or(false) {
        content = content.child(
            icon(&icons::PIN, theme.scaled(12.0))
                .key(format!("mail-pin-{id}"))
                .color(theme.text_muted)
                .label("Pinned")
                .a11y_hidden(),
        );
    }

    content = content
        .child(full_width_trailing(state, theme, mail))
        .child(overlay_quick_actions(state, theme, mail, ROW_INSET));

    row_surface(state, theme, mail, content)
}

fn accessible_row_label(state: &AppState, mail: &Mail, position: usize, count: usize) -> String {
    let mut parts = Vec::new();
    if mail.pinned.unwrap_or(false) {
        parts.push("Pinned".to_string());
    }
    if mail.relevance >= 3 {
        parts.push("Important".to_string());
    }
    parts.push(if mail.unread {
        "Unread".into()
    } else {
        "Read".into()
    });
    parts.push(format!(
        "message from {}",
        state.display_text(&mail.sender, Some(mail))
    ));
    parts.push(format!(
        "subject {}",
        state.display_text(&mail.subject, Some(mail))
    ));
    if state.account_filter.is_none()
        && let Some(account) = state
            .accounts
            .iter()
            .find(|account| account.id == mail.account_id)
    {
        parts.push(format!(
            "account {}",
            account.name.as_deref().unwrap_or(&account.email)
        ));
    }
    parts.push(format_mail_date(mail.date, state.now_ms()));
    if state.open_mail_id.as_deref() == Some(mail.id.as_str()) {
        parts.push("current".into());
    }
    parts.push(format!("{position} of {count}"));
    parts.join(", ")
}

fn full_width_text_line(state: &AppState, theme: &Emc2Theme, mail: &Mail, font_size: f32) -> El {
    let mut line = row()
        .w_full()
        .min_w(0.0)
        .center_y()
        .child(sender_column(state, theme, mail, font_size))
        .child(
            subject_preview(
                state,
                theme,
                mail,
                SubjectPreviewStyle {
                    font_size,
                    preview_size: font_size,
                    include_preview: true,
                    no_subject_fallback: false,
                    unread_preview_color: theme.row_read_preview,
                },
            )
            .grow(1.0)
            .min_w(0.0),
        );
    let show_account = state.account_filter.is_none() && state.accounts.len() > 1;
    let chip = reason_chip(state, theme, mail, false);
    if show_account || chip.is_some() {
        let mut metadata = row().center_y().gap(6.0).ml(12.0).shrink();
        if show_account && let Some(index) = account_index(state, mail) {
            let dot = theme.scaled(6.0);
            metadata = metadata.child(
                el().size(dot, dot)
                    .radius(dot / 2.0)
                    .fill(theme.account_dot(index))
                    .label("Account color"),
            );
        }
        if let Some(chip) = chip {
            metadata = metadata.child(chip);
        }
        line = line.child(metadata);
    }
    row().grow(1.0).min_w(0.0).center_y().child(line)
}

fn sender_column(state: &AppState, theme: &Emc2Theme, mail: &Mail, font_size: f32) -> El {
    let mut sender = row()
        .w(200.0)
        .max_w(200.0)
        .min_w(0.0)
        .mr(24.0)
        .shrink()
        .gap(4.0)
        .center_y();
    if mail.relevance >= 3 {
        sender = sender.child(
            icon(&icons::IMPORTANT, theme.scaled(12.0))
                .color(theme.accent)
                .label("Important")
                .a11y_hidden(),
        );
    }
    sender.child(
        text(state.display_text(&mail.sender, Some(mail)))
            .font(TextStyle::new(
                font_size,
                if mail.unread { 600.0 } else { 400.0 },
            ))
            .color(if mail.unread {
                theme.text
            } else {
                theme.row_read_ink
            })
            .truncate()
            .shrink(),
    )
}

fn full_width_trailing(state: &AppState, theme: &Emc2Theme, mail: &Mail) -> El {
    row()
        .center_y()
        .min_w(56.0)
        .justify_end()
        .child(
            text(format_mail_date(mail.date, state.now_ms()))
                .font(TextStyle::new(theme.scaled(12.0), 400.0))
                .color(if mail.unread {
                    theme.text_secondary
                } else {
                    theme.text_muted
                })
                .align(rune::Align::End),
        )
        .group_opacity(1.0, 0.0)
}

fn overlay_quick_actions(state: &AppState, theme: &Emc2Theme, mail: &Mail, inset: f32) -> El {
    let key = mail_key(mail);
    let (_, bare_id) = split_mail_key(&key);
    let legacy_unique = state
        .messages
        .iter()
        .filter(|candidate| candidate.id == bare_id)
        .count()
        == 1;
    let open = state.open_mail_id.as_deref() == Some(mail.id.as_str());
    let selected = state.selected_mail_ids.contains(&key)
        || (legacy_unique && state.selected_mail_ids.contains(&bare_id));
    let wash = if open || selected {
        theme.selected_card
    } else {
        theme.surface
    };
    // A stepped horizontal fade (Rune gradients are vertical) softens the
    // edge where the action backing covers the row's trailing metadata.
    let mut backing = row().center_y().h_full();
    for step in 0..4 {
        backing = backing.child(el().w(4.0).h_full().fill(wash.alpha(step as f32 / 4.0)));
    }
    backing = backing.child(
        row_quick_actions(theme, mail)
            .h_full()
            .center_y()
            .pl(4.0)
            .pr(8.0)
            .fill(wash),
    );
    let _ = inset;
    backing
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .group_opacity(0.0, 1.0)
}

fn row_quick_actions(theme: &Emc2Theme, mail: &Mail) -> El {
    let key = mail_key(mail);
    let archive_key = key.clone();
    let snooze_key = key.clone();
    let trash_key = key.clone();
    let read_key = key.clone();
    let pin_key = key.clone();
    let reply_key = key.clone();
    let more_key = key.clone();
    let sent = mail_is_sent(mail);
    let archived = mail.archived;
    let snoozed = mail.snoozed_until.is_some();
    let unread = mail.unread;

    let mut actions = row()
        .key(format!("mail-actions-{}", row_element_key(&key)))
        .center_y()
        .gap(2.0);

    if !sent {
        actions = actions.child(quick_icon_button(
            theme,
            if archived {
                &icons::INBOX
            } else {
                &icons::ARCHIVE
            },
            format!("mail-archive-{}", row_element_key(&key)),
            if archived { "Move to Inbox" } else { "Archive" },
            move |state: &mut AppState| {
                let id = split_mail_key(&archive_key).1;
                if archived {
                    state.restore_mail_to_inbox(&id);
                } else {
                    state.archive_mail(&id);
                }
            },
        ));
        actions = actions.child(quick_icon_button(
            theme,
            if snoozed {
                &icons::CLOCK
            } else {
                &icons::SNOOZED
            },
            format!("mail-snooze-{}", row_element_key(&key)),
            if snoozed { "Return to Inbox" } else { "Snooze" },
            move |state: &mut AppState| {
                if snoozed {
                    state.unsnooze_mail(&split_mail_key(&snooze_key).1);
                } else {
                    // DialogKind currently carries only a bare id; this is the remaining exactness
                    // integration seam. Collision-free composite keys are used once the result returns.
                    state.open_snooze_menu(
                        &split_mail_key(&snooze_key).1,
                        crate::state::MenuAnchor::Trigger(format!(
                            "mail-snooze-{}",
                            row_element_key(&snooze_key)
                        )),
                    );
                }
            },
        ));
    }

    actions = actions.child(quick_icon_button(
        theme,
        &icons::TRASH,
        format!("mail-trash-{}", row_element_key(&key)),
        "Trash",
        move |state: &mut AppState| {
            let bare = split_mail_key(&trash_key).1;
            state.open_reader_menu(
                &format!("{bare}\u{1f}trash-confirm"),
                crate::state::MenuAnchor::Trigger(format!(
                    "mail-trash-{}",
                    row_element_key(&trash_key)
                )),
            );
        },
    ));

    if !sent {
        actions = actions.child(quick_icon_button(
            theme,
            &icons::REPLY,
            format!("mail-reply-{}", row_element_key(&key)),
            "Reply",
            move |state: &mut AppState| {
                state.open_reply(&split_mail_key(&reply_key).1, false, true);
            },
        ));
    }

    actions = actions
        .child(quick_icon_button(
            theme,
            if mail.unread {
                &icons::CHECK
            } else {
                &icons::UNREAD
            },
            format!("mail-read-{}", row_element_key(&key)),
            if mail.unread {
                "Mark read"
            } else {
                "Mark unread"
            },
            move |state: &mut AppState| {
                state.set_mail_unread(&split_mail_key(&read_key).1, !unread);
            },
        ))
        .child(quick_icon_button(
            theme,
            &icons::PIN,
            format!("mail-pin-action-{}", row_element_key(&key)),
            if mail.pinned.unwrap_or(false) {
                "Unpin"
            } else {
                "Pin"
            },
            move |state: &mut AppState| {
                state.toggle_pin(&split_mail_key(&pin_key).1);
            },
        ))
        .child(quick_icon_button(
            theme,
            &icons::MORE,
            format!("mail-more-{}", row_element_key(&key)),
            "More actions",
            move |state: &mut AppState| {
                state.open_reader_menu(
                    &split_mail_key(&more_key).1,
                    crate::state::MenuAnchor::Trigger(format!(
                        "mail-more-{}",
                        row_element_key(&more_key)
                    )),
                );
            },
        ));
    actions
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
        .size(26.0, 24.0)
        .center()
        .radius(RADIUS_CONTROL)
        .hover(theme.selected)
        .on_press(action)
        .child(icon(glyph, 16.0).color(theme.text_muted).a11y_hidden())
}

fn selection_checkbox(state: &AppState, theme: &Emc2Theme, mail: &Mail) -> El {
    let key = mail_key(mail);
    let id = key.clone();
    let (_, bare_id) = split_mail_key(&key);
    let legacy_unique = state
        .messages
        .iter()
        .filter(|candidate| candidate.id == bare_id)
        .count()
        == 1;
    let checked = state.selected_mail_ids.contains(&key)
        || (legacy_unique && state.selected_mail_ids.contains(&bare_id));
    mail_checkbox(
        theme,
        checked,
        false,
        format!(
            "Select message from {}",
            state.display_text(&mail.sender, Some(mail))
        ),
        format!("mail-check-{}", mail.id),
        move |state: &mut AppState, tx: &mut Tx| {
            if tx.mods().shift {
                apply_range_selection(state, &id, true);
            } else {
                let checked = state.selected_mail_ids.contains(&id);
                set_selected(state, &id, !checked);
                state.cursor_mail_id = Some(id.clone());
                if !checked {
                    interaction_update(|interaction| interaction.anchor = Some(id.clone()));
                }
            }
        },
    )
}

fn card_mail_row(
    state: &AppState,
    theme: &Emc2Theme,
    _kit: &Kit,
    mail: &Mail,
    position: usize,
    count: usize,
) -> El {
    let key = mail_key(mail);
    let key_for_press = key.clone();
    let key_for_double = key.clone();
    let geometry = theme.mail_row_geometry(MailRowLayout::Card, true);
    let font_size = geometry.font_size;
    let mut first_line = row()
        .w_full()
        .h(theme.scaled(18.0))
        .center_y()
        .gap(8.0)
        .child(
            text(state.display_text(&mail.sender, Some(mail)))
                .font(TextStyle::new(
                    font_size,
                    if mail.unread { 600.0 } else { 400.0 },
                ))
                .color(if mail.unread {
                    theme.text
                } else {
                    theme.row_read_ink
                })
                .truncate()
                .shrink(),
        );
    if mail.relevance >= 3 {
        first_line = first_line.child(
            icon(&icons::IMPORTANT, theme.scaled(12.0))
                .color(theme.accent)
                .label("Important")
                .a11y_hidden(),
        );
    }
    if mail.pinned.unwrap_or(false) {
        first_line = first_line.child(
            icon(&icons::PIN, theme.scaled(12.0))
                .color(theme.text_muted)
                .label("Pinned")
                .a11y_hidden(),
        );
    }
    let mut trailing = row().center_y().gap(6.0);
    let show_account = state.account_filter.is_none() && state.accounts.len() > 1;
    if show_account && let Some(index) = account_index(state, mail) {
        let dot = theme.scaled(6.0);
        trailing = trailing.child(
            el().size(dot, dot)
                .radius(dot / 2.0)
                .fill(theme.account_dot(index))
                .label("Account color"),
        );
    }
    if let Some(chip) = reason_chip(state, theme, mail, true) {
        trailing = trailing.child(chip);
    }
    trailing = trailing.child(
        text(format_mail_date(mail.date, state.now_ms()))
            .font(TextStyle::new(theme.scaled(12.0), 400.0))
            .color(if mail.unread {
                theme.text_secondary
            } else {
                theme.text_muted
            })
            .align(rune::Align::End)
            .group_opacity(1.0, 0.0),
    );
    first_line = first_line.child(rune::spacer()).child(trailing);

    let comfortable = theme.density != crate::theme::Density::Compact;
    let mut subject = state.display_text(&mail.subject, Some(mail));
    if subject.is_empty() {
        subject = "(no subject)".to_string();
    }
    let subject_line = text(subject)
        .font(TextStyle::new(
            font_size,
            if mail.unread { 500.0 } else { 400.0 },
        ))
        .color(theme.text)
        .truncate()
        .w_full()
        .min_w(0.0);
    let preview_text = if comfortable {
        state.display_text(&stored_or_legacy_preview(mail), Some(mail))
    } else {
        String::new()
    };
    let preview_line = text(preview_text)
        .font(TextStyle::new(theme.scaled(13.0), 400.0))
        .color(theme.row_read_preview)
        .truncate()
        .w_full()
        .min_w(0.0);
    let second_line = if comfortable {
        col()
            .w_full()
            .min_w(0.0)
            .gap(theme.scaled(1.0))
            .child(subject_line)
            .child(preview_line)
    } else {
        col().w_full().min_w(0.0).child(
            subject_preview(
                state,
                theme,
                mail,
                SubjectPreviewStyle {
                    font_size,
                    preview_size: theme.scaled(13.0),
                    include_preview: false,
                    no_subject_fallback: true,
                    unread_preview_color: theme.row_read_preview,
                },
            )
            .w_full()
            .min_w(0.0),
        )
    };

    let content = row()
        .key(row_element_key(&key))
        .role("row")
        .label(accessible_row_label(state, mail, position, count))
        .w_full()
        .h(geometry.height)
        .px(geometry.horizontal_inset)
        .gap(geometry.avatar_gap)
        .center_y()
        .hover_group()
        .focusable(true)
        .on_press_tx(move |state: &mut AppState, tx: &mut Tx| {
            if tx.mods().shift {
                apply_range_selection(state, &key_for_press, true);
            } else {
                state.cursor_mail_id = Some(key_for_press.clone());
                interaction_update(|interaction| interaction.anchor = Some(key_for_press.clone()));
                if state.single_click_open {
                    open_mail_exact(state, &key_for_press);
                }
            }
            tx.focus(row_element_key(&key_for_press), false);
        })
        .on_double_press(move |state: &mut AppState| {
            if !state.single_click_open {
                open_mail_exact(state, &key_for_double);
            }
        })
        .on_secondary_press({
            let key = key.clone();
            move |state: &mut AppState, point, _tx| {
                state.cursor_mail_id = Some(key.clone());
                state.open_reader_menu(
                    &split_mail_key(&key).1,
                    crate::state::MenuAnchor::Pointer {
                        x: point.x,
                        y: point.y,
                        return_key: row_element_key(&key),
                    },
                );
            }
        })
        .child(selection_checkbox(state, theme, mail))
        .child(sender_avatar(
            state,
            theme,
            mail,
            geometry.avatar_size,
            true,
        ))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .shrink()
                .gap(if theme.density == crate::theme::Density::Compact {
                    theme.scaled(1.0)
                } else {
                    theme.scaled(2.0)
                })
                .child(first_line)
                .child(second_line),
        )
        .child(overlay_quick_actions(
            state,
            theme,
            mail,
            geometry.horizontal_inset,
        ));

    row_surface(state, theme, mail, content)
}

fn sender_avatar(state: &AppState, theme: &Emc2Theme, mail: &Mail, size: f32, card: bool) -> El {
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
    let letter_size = theme.scaled(if theme.density == crate::theme::Density::Compact {
        9.0
    } else if card {
        12.0
    } else {
        10.5
    });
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
            .font(TextStyle::new(letter_size, 500.0))
            .color(ink)
            .a11y_hidden()
    };
    let radius = theme.avatar_radius(size);
    let mut avatar = el()
        .key(format!("mail-avatar-{}", mail.id))
        .size(size, size)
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
        .child(content);
    if mail.unread {
        let dot = theme.scaled(7.0);
        let ringed = dot + 4.0;
        avatar = avatar.child(
            el().size(ringed, ringed)
                .radius(ringed / 2.0)
                .fill(theme.surface)
                .center()
                .pin(None, None, Some(-2.0), Some(-2.0))
                .label("Unread")
                .child(
                    el().size(dot, dot)
                        .radius(dot / 2.0)
                        .fill(theme.accent)
                        .a11y_hidden(),
                ),
        );
    }
    avatar
}

fn short_reason_label(reason: &str) -> String {
    const TRAILING_WORDS: &[&str] = &[
        "a", "an", "and", "or", "the", "to", "of", "for", "your", "with",
    ];
    let words = reason.split_whitespace().collect::<Vec<_>>();
    let mut kept = Vec::<&str>::new();
    for word in words.iter().copied() {
        if kept
            .iter()
            .copied()
            .chain([word])
            .collect::<Vec<_>>()
            .join(" ")
            .len()
            > 14
        {
            break;
        }
        kept.push(word);
    }
    while kept.len() > 1 && TRAILING_WORDS.contains(&kept[kept.len() - 1].to_lowercase().as_str()) {
        kept.pop();
    }
    if kept.is_empty() {
        words.first().copied().unwrap_or("").to_string()
    } else {
        kept.join(" ")
    }
}

fn reason_chip(state: &AppState, theme: &Emc2Theme, mail: &Mail, compact: bool) -> Option<El> {
    let reason = mail.reason.trim();
    if reason.is_empty() || mail.relevance != 3 {
        return None;
    }
    let label = state.display_text(&short_reason_label(reason), Some(mail));
    Some(
        el().max_w(if compact { 112.0 } else { 164.0 })
            .px(6.0)
            .py(1.0)
            .center()
            .radius(RADIUS_CONTROL)
            .border(1.0, theme.line_2)
            .label(label.clone())
            .child(
                text(label)
                    .font(TextStyle::new(theme.scaled(11.0), 400.0))
                    .color(theme.text_secondary)
                    .truncate()
                    .a11y_hidden(),
            ),
    )
}

fn stored_or_legacy_preview(mail: &Mail) -> String {
    let raw = if mail.preview.trim().is_empty() {
        // Compatibility for rows synchronized before persisted sanitized previews existed.
        reply_preview(&mail.body, &mail.preview)
    } else {
        mail.preview.clone()
    };
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(240)
        .collect()
}

#[derive(Clone, Copy)]
struct SubjectPreviewStyle {
    font_size: f32,
    preview_size: f32,
    include_preview: bool,
    no_subject_fallback: bool,
    unread_preview_color: Color,
}

fn subject_preview(
    state: &AppState,
    theme: &Emc2Theme,
    mail: &Mail,
    style: SubjectPreviewStyle,
) -> El {
    let SubjectPreviewStyle {
        font_size,
        preview_size,
        include_preview,
        no_subject_fallback,
        unread_preview_color,
    } = style;
    let mut subject = state.display_text(&mail.subject, Some(mail));
    if subject.is_empty() && no_subject_fallback {
        subject = "(no subject)".to_string();
    }
    let preview = if include_preview {
        state.display_text(&stored_or_legacy_preview(mail), Some(mail))
    } else {
        String::new()
    };
    let separator = if preview.is_empty() { "" } else { "  " };
    let content = format!("{subject}{separator}{preview}");
    let subject_weight = if mail.unread { 500.0 } else { 400.0 };
    let mut spans = vec![Span::new(0, subject.len()).weight(subject_weight)];
    if !preview.is_empty() {
        spans.push(
            Span::new(subject.len() + separator.len(), content.len())
                .size(preview_size)
                .color(if mail.unread {
                    unread_preview_color
                } else {
                    theme.row_read_preview
                }),
        );
    }
    rich(content, spans)
        .font(TextStyle::new(font_size, 400.0))
        .color(if mail.unread {
            theme.text
        } else {
            theme.row_read_ink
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
    let elapsed = (now_ms - date_ms).max(0);
    let minutes = elapsed / 60_000;
    if minutes < 1 {
        "now".into()
    } else if minutes < 60 {
        format!("{minutes}m")
    } else if minutes < 24 * 60 {
        format!("{}h", minutes / 60)
    } else {
        format!("{}d", minutes / (24 * 60))
    }
}

fn list_load_error(state: &AppState) -> Option<String> {
    if let Some(note) = state.status_note.as_deref().filter(|note| {
        let lower = note.to_lowercase();
        lower.contains("error") || lower.contains("failed") || lower.contains("unable")
    }) {
        return Some(note.to_string());
    }
    state.accounts.iter().find_map(|account| {
        account.error.clone().or_else(|| {
            account
                .sync_failure
                .as_ref()
                .map(|failure| failure.code.clone())
        })
    })
}

fn loading_skeleton(theme: &Emc2Theme) -> El {
    col()
        .key("mail-loading-skeleton")
        .role("status")
        .label("Loading mail")
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .children((0..8).map(|index| {
            row()
                .key(format!("mail-skeleton-{index}"))
                .h(58.0)
                .w_full()
                .px(ROW_INSET)
                .center_y()
                .gap(10.0)
                .child(el().size(32.0, 32.0).radius(15.0).fill(theme.hover))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(6.0)
                        .child(el().h(10.0).w_full().radius(3.0).fill(theme.hover))
                        .child(el().h(9.0).w_full().radius(3.0).fill(theme.hover)),
                )
        }))
}

fn load_error_state(theme: &Emc2Theme, kit: &Kit, error: &str) -> El {
    col()
        .key("mail-load-error")
        .role("alert")
        .w_full()
        .min_h(280.0)
        .center()
        .gap(10.0)
        .padding(28.0)
        .child(
            text("Mail could not be loaded")
                .font(TextStyle::new(16.0, 650.0))
                .color(theme.text),
        )
        .child(
            text(error.to_string())
                .font(TextStyle::new(13.0, 400.0).lh(19.0))
                .color(theme.text_secondary)
                .align(rune::Align::Center)
                .max_w(440.0)
                .wrap(),
        )
        .child(
            Button::new("Retry")
                .variant(ButtonVariant::Submit)
                .on_press(|state: &mut AppState| {
                    state.pending_commands.push(BackendCommand::SyncAll);
                })
                .build(kit)
                .key("mail-load-retry"),
        )
}

fn empty_state(theme: &Emc2Theme, view: MailView, state: &AppState, kit: &Kit) -> El {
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

    let filters_active = state.account_filter.is_some()
        || state.label_filter.is_some()
        || state.read_filter != ReadFilter::All
        || state.relevance_filter != RelevanceFilter::All
        || state.mail_sort != MailSort::Newest;
    let mut actions = row().gap(8.0).center_y();
    let mut has_action = false;
    if state.accounts.is_empty() {
        actions = actions.child(
            Button::new("Connect account")
                .variant(ButtonVariant::Submit)
                .control_size(ControlSize::Small)
                .on_press(|state: &mut AppState| {
                    state.dialog = Some(crate::state::DialogKind::ConnectAccount);
                })
                .build(kit),
        );
        has_action = true;
    }
    if searching {
        actions = actions.child(
            Button::new("Clear search")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .on_press(|state: &mut AppState| state.clear_search())
                .build(kit),
        );
        has_action = true;
    }
    if filters_active {
        actions = actions.child(
            Button::new("Reset filters")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .on_press(|state: &mut AppState| {
                    state.account_filter = None;
                    state.label_filter = None;
                    state.read_filter = ReadFilter::All;
                    state.relevance_filter = RelevanceFilter::All;
                    state.mail_sort = MailSort::Newest;
                })
                .build(kit),
        );
        has_action = true;
    }
    if !state.accounts.is_empty()
        && matches!(
            view,
            MailView::AllCached | MailView::Archive | MailView::Inbox
        )
    {
        actions = actions.child(
            Button::new("Sync now")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .on_press(|state: &mut AppState| {
                    state.pending_commands.push(BackendCommand::SyncAll);
                })
                .build(kit),
        );
        has_action = true;
    }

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
        .child(if has_action { actions } else { el().h(0.0) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{BulkMailAction, BulkMailItemResult};
    use rune::{Cx, Env, Mods, Runtime};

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

    fn app_runtime(mut state: AppState, height: f32) -> Runtime<AppState> {
        fn app_view(state: &AppState, cx: &mut Cx<AppState>) -> El {
            crate::view(state, cx)
        }
        state.route = NavRoute::Mail(MailView::Inbox);
        let mut runtime = Runtime::new(state, app_view, (1800.0, height), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime
    }

    fn first_row_key(runtime: &Runtime<AppState>) -> String {
        runtime
            .elements()
            .into_iter()
            .find(|element| {
                element
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("mail-row-"))
            })
            .and_then(|element| element.key)
            .expect("mail row")
    }

    #[test]
    fn bulk_outcome_review_disclosure_lists_and_dismisses_failures() {
        let mut state = AppState::demo();
        let mail = state.messages[0].clone();
        state.bulk_mail_outcome = Some(BulkMailOutcome {
            action: BulkMailAction::Archive,
            results: vec![BulkMailItemResult {
                mail_id: mail.id.clone(),
                account_id: mail.account_id.clone(),
                status: BulkMailItemStatus::Failed,
            }],
            items: vec![mail],
        });
        let mut runtime = app_runtime(state, 1000.0);
        assert!(runtime.find("bulk-result").is_some());
        assert!(runtime.find("bulk-result-rows-summary").is_none());

        let (x, y) = runtime.find("bulk-result-summary").expect("outer summary");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        for _ in 0..30 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(runtime.find("bulk-result-rows-summary").is_some());
        assert!(runtime.find("bulk-result-rows").is_none());

        let (x, y) = runtime
            .find("bulk-result-rows-summary")
            .expect("rows summary");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find("bulk-result-rows").is_some());

        let (x, y) = runtime.find("bulk-result-dismiss").expect("dismiss");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.bulk_mail_outcome.is_none());
        assert!(runtime.find("bulk-result").is_none());
    }

    #[test]
    fn row_trash_quick_action_opens_the_single_message_confirmation_dialog() {
        let mut runtime = app_runtime(AppState::demo(), 1000.0);
        let row_key = first_row_key(&runtime);
        let (x, y) = runtime.find(&row_key).expect("row");
        runtime.pointer_move(x, y);
        for _ in 0..30 {
            runtime.frame(1.0 / 60.0);
        }
        let trash_key = runtime
            .elements()
            .iter()
            .find_map(|element| {
                element
                    .key
                    .as_deref()
                    .filter(|key| key.starts_with("mail-trash-"))
                    .map(str::to_string)
            })
            .expect("trash quick action");
        let (x, y) = runtime.find(&trash_key).expect("trash action");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(matches!(
            runtime.state.dialog,
            Some(crate::state::DialogKind::ReaderMoreMenu(ref target))
                if target.ends_with("\u{1f}trash-confirm")
        ));
        assert!(runtime.find("trash-confirmation-dialog").is_some());
    }

    #[test]
    fn row_secondary_click_opens_context_menu_at_pointer() {
        let mut runtime = app_runtime(AppState::demo(), 1000.0);
        let row_key = first_row_key(&runtime);
        let row_rect = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(row_key.as_str()))
            .expect("row element")
            .rect;
        let x = row_rect[0] + 24.0;
        let y = row_rect[1] + 4.0;
        runtime.secondary_down(x, y);
        runtime.secondary_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(matches!(
            runtime.state.dialog,
            Some(crate::state::DialogKind::ReaderMoreMenu(_))
        ));
        let menu_mail = match &runtime.state.dialog {
            Some(crate::state::DialogKind::ReaderMoreMenu(id)) => id.clone(),
            other => panic!("expected mail menu, got {other:?}"),
        };
        let cursor = runtime.state.cursor_mail_id.as_deref().expect("cursor");
        assert_eq!(split_mail_key(cursor).1, menu_mail);
        match &runtime.state.menu_anchor {
            Some(crate::state::MenuAnchor::Pointer {
                x: ax,
                y: ay,
                return_key,
            }) => {
                assert_eq!((*ax, *ay), (x, y));
                assert_eq!(return_key, &row_key);
            }
            other => panic!("expected pointer menu anchor, got {other:?}"),
        }
        for _ in 0..10 {
            runtime.frame(1.0 / 60.0);
        }
        let menu_rect = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("reader-more-menu"))
            .expect("context menu")
            .rect;
        assert_eq!(menu_rect[0], x.round());
        assert_eq!(menu_rect[1], y.round());
    }

    #[test]
    fn context_menu_key_on_focused_row_uses_bottom_left() {
        let mut runtime = app_runtime(AppState::demo(), 1000.0);
        let row_key = first_row_key(&runtime);
        let row_rect = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(row_key.as_str()))
            .expect("row element")
            .rect;
        let (x, y) = runtime.find(&row_key).expect("row");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        runtime.key(KeyEvent {
            key: Key::ContextMenu,
            mods: Mods::default(),
        });
        runtime.frame(1.0 / 60.0);
        match &runtime.state.menu_anchor {
            Some(crate::state::MenuAnchor::Pointer { x, y, return_key }) => {
                assert_eq!(*x, row_rect[0]);
                assert_eq!(*y, row_rect[1] + row_rect[3]);
                assert_eq!(return_key, &row_key);
            }
            other => panic!("expected keyboard menu anchor, got {other:?}"),
        }
    }

    #[test]
    fn trigger_context_menu_anchors_to_trigger_bottom_left() {
        let mut state = AppState::demo();
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.id == "work-001")
            .expect("demo mail")
            .clone();
        state.open_mail(&mail.id);
        let trigger = "reader-more".to_string();
        state.open_reader_menu(&mail.id, crate::state::MenuAnchor::Trigger(trigger.clone()));
        let mut runtime = app_runtime(state, 1000.0);
        runtime.frame(1.0 / 60.0);
        let elements = runtime.elements();
        let trigger_rect = elements
            .iter()
            .find(|element| element.key.as_deref() == Some(trigger.as_str()))
            .expect("trigger")
            .rect;
        for _ in 0..10 {
            runtime.frame(1.0 / 60.0);
        }
        let elements = runtime.elements();
        let menu_rect = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("reader-more-menu"))
            .expect("context menu")
            .rect;
        assert_eq!(menu_rect[0], trigger_rect[0].round());
        assert_eq!(menu_rect[1], (trigger_rect[1] + trigger_rect[3]).round());
    }

    #[test]
    fn context_menu_hover_tracks_browser_style_fill_target() {
        let mut runtime = app_runtime(AppState::demo(), 1000.0);
        let row_key = first_row_key(&runtime);
        let (x, y) = runtime.find(&row_key).expect("row");
        runtime.secondary_down(x, y);
        runtime.secondary_up(x, y);
        runtime.frame(1.0 / 60.0);
        for _ in 0..10 {
            runtime.frame(1.0 / 60.0);
        }
        let item_rect = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("menu-open"))
            .expect("menu item")
            .rect;
        let (item_x, item_y) = (item_rect[0] + 8.0, item_rect[1] + item_rect[3] / 2.0);
        runtime.pointer_move(item_x, item_y);
        for _ in 0..20 {
            runtime.frame(1.0 / 60.0);
        }
        assert_eq!(runtime.state.menu_hover_key.as_deref(), Some("menu-open"));
        let hovered_item = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("menu-open"))
            .expect("hovered menu item");
        let expected_fill = Emc2Theme::resolve(&runtime.state.theme, true).selected;
        assert!((hovered_item.fill.r - expected_fill.r).abs() < 0.001);
        assert!((hovered_item.fill.g - expected_fill.g).abs() < 0.001);
        assert!((hovered_item.fill.b - expected_fill.b).abs() < 0.001);
        assert!((hovered_item.fill.a - expected_fill.a).abs() < 0.001);
        assert_eq!(hovered_item.rect[3], 36.0);
        let read_item = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("menu-read"))
            .expect("next menu item");
        assert_eq!(read_item.rect[1], item_rect[1] + 36.0);
        runtime.pointer_move(990.0, 10.0);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.menu_hover_key, None);
    }

    #[test]
    fn context_menu_closes_on_window_blur_and_resize() {
        let mut runtime = app_runtime(AppState::demo(), 1000.0);
        let row_key = first_row_key(&runtime);
        let (x, y) = runtime.find(&row_key).expect("row");
        runtime.secondary_down(x, y);
        runtime.secondary_up(x, y);
        runtime.frame(1.0 / 60.0);
        runtime.window_focus(false);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.dialog.is_none());
        assert!(runtime.state.menu_anchor.is_none());

        runtime.window_focus(true);
        runtime.frame(1.0 / 60.0);
        runtime.secondary_down(x, y);
        runtime.secondary_up(x, y);
        runtime.frame(1.0 / 60.0);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.menu_viewport_size.is_some());
        runtime.set_viewport((900.0, 620.0), 1.0);
        runtime.frame(1.0 / 60.0);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.dialog.is_none());
        assert!(runtime.state.menu_anchor.is_none());
    }

    #[test]
    fn pointer_context_menu_slides_inside_viewport_instead_of_flipping() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.open_reader_menu(
            &mail_id,
            crate::state::MenuAnchor::Pointer {
                x: 1760.0,
                y: 660.0,
                return_key: String::new(),
            },
        );
        let mut runtime = app_runtime(state, 700.0);
        for _ in 0..60 {
            runtime.frame(1.0 / 60.0);
        }
        let elements = runtime.elements();
        let overlay_rect = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("reader-more-menu-overlay"))
            .expect("context menu overlay")
            .rect;
        let menu_rect = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("reader-more-menu"))
            .expect("context menu")
            .rect;
        let right_error =
            ((menu_rect[0] + menu_rect[2]) - (overlay_rect[0] + overlay_rect[2] - 8.0)).abs();
        let bottom_error =
            ((menu_rect[1] + menu_rect[3]) - (overlay_rect[1] + overlay_rect[3] - 8.0)).abs();
        assert!(right_error <= 1.0, "right edge error: {right_error}");
        assert!(bottom_error <= 1.0, "bottom edge error: {bottom_error}");
        assert!(menu_rect[1] > 100.0, "menu flipped above the pointer");
    }

    #[test]
    fn context_menu_entrance_matches_browser_fade_duration() {
        let mut runtime = app_runtime(AppState::demo(), 1000.0);
        let row_key = first_row_key(&runtime);
        let (x, y) = runtime.find(&row_key).expect("row");
        runtime.secondary_down(x, y);
        runtime.secondary_up(x, y);
        runtime.frame(1.0 / 60.0);
        let opacity = |runtime: &Runtime<AppState>| {
            runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("reader-more-menu"))
                .expect("context menu")
                .opacity
        };
        let first = opacity(&runtime);
        assert!(first < 1.0, "menu entrance should still be fading: {first}");
        for _ in 0..10 {
            runtime.frame(1.0 / 60.0);
        }
        assert_eq!(opacity(&runtime), 1.0);
    }

    #[test]
    fn context_menu_keyboard_cycles_enabled_items_and_tab_closes() {
        let mut runtime = app_runtime(AppState::demo(), 1000.0);
        let row_key = first_row_key(&runtime);
        let (x, y) = runtime.find(&row_key).expect("row");
        runtime.secondary_down(x, y);
        runtime.secondary_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.menu_focus_key.as_deref(), Some("menu-open"));
        for key in [Key::End, Key::Up, Key::Down, Key::Down, Key::Home] {
            runtime.key(KeyEvent {
                key,
                mods: Mods::default(),
            });
            runtime.frame(1.0 / 60.0);
        }
        assert_eq!(runtime.state.menu_focus_key.as_deref(), Some("menu-open"));
        runtime.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.dialog.is_none());
        assert!(runtime.state.menu_anchor.is_none());
        assert!(runtime.elements().iter().any(|element| {
            element.key.as_deref() == Some(row_key.as_str()) && element.focused
        }));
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
    fn label_filter_select_opens_and_applies_account_scoped_choice() {
        fn app_view(state: &AppState, cx: &mut Cx<AppState>) -> El {
            crate::view(state, cx)
        }

        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Archive);
        state.search_options_open = true;
        let mut runtime = Runtime::new(state, app_view, (1120.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime
            .find("mail-label-filter-trigger")
            .expect("label filter trigger");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.find("mail-label-filter-content").is_some());
        let (x, y) = runtime.find("option1").expect("custom label option");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert_eq!(
            runtime.state.label_filter.as_deref(),
            Some("acct-work:label-clients")
        );
        assert!(!runtime.state.label_filter_open);
    }

    #[test]
    fn ordinary_inbox_rail_leaves_label_filter_to_the_filter_popover() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        let mut runtime = Runtime::new(state, list_view, (1120.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("inbox-tabs").is_some());
        assert!(runtime.find("mail-label-filter-trigger").is_none());
    }

    #[test]
    fn sent_and_all_views_queue_bounded_sent_fetch() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Sent);
        let mut runtime = Runtime::new(state, list_view, (1120.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("fetch-sent").expect("fetch sent control");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.sent_sync_pending);
        assert!(runtime.state.sent_sync_notice_pending);
        assert!(
            runtime
                .state
                .pending_commands
                .iter()
                .any(|command| matches!(
                    command,
                    BackendCommand::SyncSent { account_ids, notice: true }
                        if account_ids.len() == runtime.state.accounts.len()
                ))
        );

        runtime.update(|state, _| {
            state.pending_commands.clear();
            state.sent_sync_pending = false;
            state.sent_sync_notice_pending = false;
            // The first scoped submission settles before the next click.
            state.active_action_scopes.clear();
            state.account_filter = Some("acct-work".into());
        });
        runtime.frame(0.0);
        let (x, y) = runtime.find("fetch-sent").expect("fetch sent control");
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
                    BackendCommand::SyncSent { account_ids, notice: true }
                        if account_ids.len() == 1 && account_ids[0] == "acct-work"
                ))
        );
    }

    #[test]
    fn account_scoped_label_filter_matches_only_that_gmail_label() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::AllCached);
        state.label_filter = Some("acct-work:label-clients".into());
        let (visible, _) = state.visible_messages();
        assert!(visible.iter().any(|mail| mail.id == "work-001"));
        assert!(!visible.iter().any(|mail| mail.id == "work-002"));
        state.labels.push(emc2_core::GmailLabel {
            id: "label-clients".into(),
            account_id: "acct-personal".into(),
            name: "Clients".into(),
            label_type: emc2_core::GmailLabelType::User,
        });
        state.label_filter = Some("acct-personal:label-clients".into());
        let (visible, _) = state.visible_messages();
        assert!(!visible.iter().any(|mail| mail.id == "work-001"));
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
        runtime.state.single_click_open = true;
        runtime.frame(1.0 / 60.0);
        let key = {
            let state = &runtime.state;
            let mail = state
                .messages
                .iter()
                .find(|mail| mail.id == id)
                .expect("mail exists");
            row_element_key(&mail_key(mail))
        };
        let (x, y) = runtime.find(&key).expect("mail row is mounted");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.open_mail_id.as_deref(), Some(id.as_str()));
    }
    fn test_mail(id: &str, account: &str, date: i64) -> Mail {
        let mut mail = Mail::new(
            id,
            account,
            format!("remote-{id}"),
            "Example Sender",
            "sender@example.com",
            "me@example.com",
            "Subject",
            "Stored preview",
            "Body",
            date,
        );
        mail.unread = true;
        mail
    }

    fn collision_state() -> AppState {
        let mut state = AppState::default();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.inbox_tab = InboxTab::Primary;
        let now = state.now_ms();
        state.messages = vec![
            test_mail("same", "account-a", now),
            test_mail("same", "account-b", now - 1),
        ];
        state
    }

    #[test]
    fn composite_keys_disambiguate_colliding_ids() {
        let mut state = collision_state();
        let first = mail_key(&state.messages[0]);
        let second = mail_key(&state.messages[1]);
        assert_ne!(first, second);
        state.selected_mail_ids.insert(first.clone());
        state.bulk_mark_read(false);
        assert!(state.messages[0].unread, "bulk read is not optimistic");
        assert!(state.messages[1].unread);
        assert!(state.pending_commands.iter().any(|command| {
            matches!(command, BackendCommand::SaveMailReadBatch(mails) if mails.iter().any(|mail| mail.account_id == "account-a"))
        }));
        state.finish_demo_mail_mutations();
        assert!(!state.messages[0].unread);
        assert!(state.messages[1].unread);
        state.selected_mail_ids.insert("same".to_string());
        state.bulk_mark_read(true);
        state.finish_demo_mail_mutations();
        assert!(!state.messages[0].unread);
        assert!(state.messages[1].unread);
    }

    #[test]
    fn canonical_list_applies_tab_only_outside_search() {
        let mut state = collision_state();
        state.messages[1].label_ids = Some(vec!["CATEGORY_SOCIAL".into()]);
        assert_eq!(canonical_keys(&state).len(), 1);
        state.inbox_tab = InboxTab::Social;
        assert_eq!(canonical_keys(&state).len(), 1);
        state.search_edit.text = "Subject".to_string();
        assert_eq!(canonical_keys(&state).len(), 2);
    }

    #[test]
    fn ctrl_a_selects_capped_canonical_composite_keys() {
        let mut state = collision_state();
        let now = state.now_ms();
        for index in 0..205 {
            state.messages.push(test_mail(
                &format!("extra-{index}"),
                "account-a",
                now - index as i64 - 10,
            ));
        }
        let mut tx = Tx::default();
        let handled = handle_list_key(
            &mut state,
            &KeyEvent {
                key: Key::Text("a".into()),
                mods: Mods {
                    ctrl: !cfg!(target_os = "macos"),
                    cmd: cfg!(target_os = "macos"),
                    ..Mods::default()
                },
            },
            &mut tx,
        );
        assert!(handled);
        assert_eq!(selected_in_scope(&state).len(), SELECT_ALL_LIMIT);
        assert!(
            state
                .selected_mail_ids
                .iter()
                .all(|key| key.contains(KEY_SEPARATOR))
        );
    }

    #[test]
    fn x_and_escape_follow_selection_contract() {
        let mut state = collision_state();
        let key = canonical_keys(&state)[0].clone();
        state.cursor_mail_id = Some(key.clone());
        let mut tx = Tx::default();
        let x = KeyEvent {
            key: Key::Text("x".into()),
            mods: Mods::default(),
        };
        assert!(handle_list_key(&mut state, &x, &mut tx));
        assert!(state.selected_mail_ids.contains(&key));
        state.open_mail_id = Some("same".into());
        let escape = KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        };
        assert!(handle_list_key(&mut state, &escape, &mut tx));
        assert!(state.selected_mail_ids.is_empty());
        assert_eq!(state.open_mail_id.as_deref(), Some("same"));
        assert!(handle_list_key(&mut state, &escape, &mut tx));
        assert!(state.open_mail_id.is_none());
    }

    #[test]
    fn exact_open_marks_only_target_account_read() {
        let mut state = collision_state();
        let key = mail_key(&state.messages[1]);
        open_mail_exact(&mut state, &key);
        assert!(state.messages[0].unread);
        assert!(
            state.messages[1].unread,
            "read-on-open waits for provider confirmation"
        );
        assert_eq!(
            state.pending_reads.iter().collect::<Vec<_>>(),
            vec![&(
                state.messages[1].id.clone(),
                state.messages[1].account_id.clone()
            )]
        );
        let remote_id = state.messages[1].remote_id.clone();
        let account_id = state.messages[1].account_id.clone();
        state.finish_opened_mail_read("same", &account_id, &remote_id, Ok(()));
        assert!(state.messages[0].unread);
        assert!(!state.messages[1].unread);
        assert_eq!(state.open_mail_id.as_deref(), Some("same"));
        assert_eq!(state.cursor_mail_id.as_deref(), Some(key.as_str()));
    }

    #[test]
    fn short_reason_label_uses_the_browser_word_cap() {
        assert_eq!(short_reason_label("May need your review"), "May need");
        assert_eq!(short_reason_label("Needs a decision"), "Needs");
        assert_eq!(short_reason_label("Important"), "Important");
    }

    #[test]
    fn snooze_validation_rejects_past_and_far_future() {
        let mut state = collision_state();
        let key = mail_key(&state.messages[0]);
        let now = state.now_ms();
        assert_eq!(
            state.bulk_snooze_keys(std::slice::from_ref(&key), now - 1),
            0
        );
        assert_eq!(
            state.bulk_snooze_keys(std::slice::from_ref(&key), now + 367 * 86_400_000),
            0
        );
        assert_eq!(state.bulk_snooze_keys(&[key], now + 60_000), 1);
    }
}
