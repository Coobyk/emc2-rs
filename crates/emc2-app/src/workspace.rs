use chrono::{Datelike, NaiveDate, TimeZone, Utc};
use emc2_core::{
    AgentAction, AgentApprovalContext, AgentProposalPayload, AgentProposalStatus,
    CalendarEntryItem, CalendarEvent, CalendarEventSource, CalendarResponse, Commitment,
    CommitmentPatch, CommitmentStatus, InvitationMethod, LOCAL_EVIDENCE_CAVEAT,
    MAX_CONTACT_FILE_BYTES, WorkSession, WorkSessionStatus, apply_commitment_patch,
    assess_agent_proposal_approval, calendar_entries, transition_work_session,
    validate_commitment_text,
};
use std::cell::RefCell;

use rune::{Color, El, FileDialogOptions, ScrollSpec, TextStyle, col, el, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Checkbox, Collapsible, ControlSize, Kit, SegmentedControl, Select,
    SelectAppearance, TextInput,
};

use crate::icons;
use crate::state::{AppState, BackendCommand, MailView, NavRoute, TodayFilter, WorkView};
use crate::theme::{Emc2Theme, RADIUS_CONTROL, RADIUS_PANE};

thread_local! {
    static WORKSPACE_MODAL_LAYER: RefCell<Vec<El>> = const { RefCell::new(Vec::new()) };
}

pub fn take_workspace_modal_layer() -> Vec<El> {
    WORKSPACE_MODAL_LAYER.with(|layer| std::mem::take(&mut *layer.borrow_mut()))
}

fn push_workspace_modal_layer(layer: Vec<El>) {
    if !layer.is_empty() {
        WORKSPACE_MODAL_LAYER.with(|target| target.borrow_mut().extend(layer));
    }
}

pub fn view_workspace(state: &AppState, theme: &Emc2Theme, kit: &Kit, view: WorkView) -> El {
    match view {
        WorkView::Today => today_view(state, theme, kit),
        WorkView::Projects => projects_view(state, theme, kit),
        WorkView::Calendar => calendar_view(state, theme, kit),
        WorkView::AgentReview => agent_review_view(state, theme, kit),
        WorkView::Contacts => contacts_view(state, theme, kit),
    }
}

fn title(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(20.0, 600.0).lh(25.0))
        .color(theme.text)
}

fn heading(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(13.0, 600.0).lh(17.0))
        .color(theme.text)
}

fn body(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(13.0, 400.0).lh(17.0))
        .color(theme.text)
}

fn muted(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(12.0, 400.0).lh(15.0))
        .color(theme.text_secondary)
        .wrap()
}

fn faint(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(11.0, 400.0).lh(14.0))
        .color(theme.text_faint)
        .wrap()
}

fn badge(value: impl Into<String>, fill: Color, ink: Color) -> El {
    let value = value.into();
    el().key(format!("badge-{value}"))
        .h(20.0)
        .px(7.0)
        .center()
        .radius(10.0)
        .fill(fill)
        .label(value.clone())
        .child(
            text(value)
                .font(TextStyle::new(10.5, 600.0).lh(12.0))
                .color(ink)
                .a11y_hidden(),
        )
}

fn accent_badge(value: impl Into<String>, theme: &Emc2Theme) -> El {
    badge(value, theme.accent_soft, theme.accent_ink)
}

fn neutral_badge(value: impl Into<String>, theme: &Emc2Theme) -> El {
    badge(value, theme.raised, theme.text_secondary)
}

fn success_badge(value: impl Into<String>, theme: &Emc2Theme) -> El {
    badge(value, theme.success_soft, theme.success)
}

fn warning_badge(value: impl Into<String>, theme: &Emc2Theme) -> El {
    badge(value, theme.warning_soft, theme.warning)
}

fn danger_badge(value: impl Into<String>, theme: &Emc2Theme) -> El {
    badge(value, theme.danger_soft, theme.danger)
}

fn workspace_button(
    theme: &Emc2Theme,
    key: String,
    label: &'static str,
    height: f32,
    active: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    let compact = height < 30.0;
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(height)
        .px(if compact { 9.0 } else { 12.0 })
        .center()
        .radius(RADIUS_CONTROL)
        .fill(if active {
            theme.accent_soft
        } else {
            theme.raised
        })
        .border(
            1.0,
            if active {
                theme.accent
            } else {
                theme.control_border
            },
        )
        .hover(if active {
            theme.selected_soft
        } else {
            theme.hover
        })
        .press(theme.selected)
        .on_press(action)
        .child(
            text(label)
                .font(
                    TextStyle::new(
                        if compact { 11.5 } else { 12.5 },
                        if active { 600.0 } else { 500.0 },
                    )
                    .lh(15.0),
                )
                .color(if active { theme.accent_ink } else { theme.text })
                .a11y_hidden(),
        )
}

fn mutation_lifecycle_notice(theme: &Emc2Theme) -> El {
    col()
        .key("workspace-mutation-lifecycle")
        .w_full()
        .padding(10.0)
        .gap(4.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.warning_soft)
        .child(
            text("Review local changes")
                .font(TextStyle::new(11.0, 650.0).lh(14.0))
                .color(theme.warning),
        )
        .child(faint(
            "Edits are checked before saving on this device. Refresh and review saved work before repeating an edit.",
            theme,
        ))
}

fn quick_add_commitment_validated(state: &mut AppState) {
    let text = state.quick_track_edit.text.clone();
    let validated = match validate_commitment_text(&text) {
        Ok(value) => value,
        Err(error) => {
            state.status_note = Some(error);
            return;
        }
    };
    if let Some(existing) = state
        .commitments
        .iter()
        .find(|item| is_open(item.status) && item.text.eq_ignore_ascii_case(&validated))
    {
        state.selected_commitment_id = Some(existing.id.clone());
        state.status_note = Some(
            "This work is already open. The existing commitment was selected instead of creating a duplicate."
                .into(),
        );
        state.quick_track_edit.replace_text("");
        return;
    }
    state.quick_add_commitment();
}

fn hairline(theme: &Emc2Theme) -> El {
    el().h(1.0).w_full().fill(theme.line).a11y_hidden()
}

fn page(key: &'static str) -> El {
    col().key(key).w_full().h_full()
}

fn scroll(key: &'static str) -> El {
    col()
        .key(key)
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .w_full()
        .scroll(ScrollSpec::default())
        .px(20.0)
        .py(16.0)
        .gap(14.0)
}

fn status_name(status: CommitmentStatus) -> &'static str {
    match status {
        CommitmentStatus::NeedsReply => "Needs reply",
        CommitmentStatus::NeedsWork => "Needs work",
        CommitmentStatus::Waiting => "Waiting",
        CommitmentStatus::Done => "Completed",
        CommitmentStatus::Cancelled => "Cancelled",
    }
}

fn status_chip(status: CommitmentStatus, theme: &Emc2Theme) -> El {
    match status {
        CommitmentStatus::NeedsReply => accent_badge(status_name(status), theme),
        CommitmentStatus::NeedsWork => {
            badge(status_name(status), theme.reason_bg, theme.reason_ink)
        }
        CommitmentStatus::Waiting => warning_badge(status_name(status), theme),
        CommitmentStatus::Done => success_badge(status_name(status), theme),
        CommitmentStatus::Cancelled => neutral_badge(status_name(status), theme),
    }
}

fn day_string(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .format("%Y-%m-%d")
        .to_string()
}

fn due_day(item: &Commitment) -> Option<String> {
    item.due_date
        .clone()
        .or_else(|| item.due_at.map(day_string))
}

fn due_label(item: &Commitment) -> String {
    due_day(item)
        .map(|day| format!("Due {day}"))
        .unwrap_or_else(|| {
            item.follow_up_at
                .map(|at| format!("Follow up {}", day_string(at)))
                .unwrap_or_else(|| "No date".into())
        })
}

fn time_label(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

fn is_open(status: CommitmentStatus) -> bool {
    matches!(
        status,
        CommitmentStatus::NeedsReply | CommitmentStatus::NeedsWork | CommitmentStatus::Waiting
    )
}

fn matches_today_filter(item: &Commitment, filter: TodayFilter) -> bool {
    match filter {
        TodayFilter::Open => is_open(item.status),
        TodayFilter::Waiting => item.status == CommitmentStatus::Waiting,
        TodayFilter::Completed => matches!(
            item.status,
            CommitmentStatus::Done | CommitmentStatus::Cancelled
        ),
    }
}

fn commitment_row(state: &AppState, theme: &Emc2Theme, kit: &Kit, item: &Commitment) -> El {
    let id = item.id.clone();
    let toggle_id = item.id.clone();
    let select_id = item.id.clone();
    let done = matches!(
        item.status,
        CommitmentStatus::Done | CommitmentStatus::Cancelled
    );
    let selected = state.selected_commitment_id.as_deref() == Some(item.id.as_str());
    let today = day_string(state.now_ms());
    let overdue = is_open(item.status) && due_day(item).is_some_and(|day| day < today);
    row()
        .key(format!("commitment-row-{id}"))
        .w_full()
        .min_h(48.0)
        .px(10.0)
        .py(7.0)
        .gap(10.0)
        .center_y()
        .radius(RADIUS_CONTROL)
        .fill(if selected {
            theme.selected_soft
        } else {
            Color::TRANSPARENT
        })
        .hover(theme.hover)
        .press(theme.selected)
        .focusable(true)
        .role("button")
        .label(format!("Select commitment {}", item.text))
        .on_press(move |s: &mut AppState| s.selected_commitment_id = Some(select_id.clone()))
        .child(
            Checkbox::new(done)
                .label("Toggle commitment completion")
                .hide_label()
                .on_toggle(move |s: &mut AppState| {
                    if done {
                        s.reopen_commitment(&toggle_id)
                    } else {
                        s.complete_commitment(&toggle_id)
                    }
                })
                .build(kit)
                .key(format!("commitment-check-{id}")),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(state.display_text(&item.text, None))
                        .font(TextStyle::new(13.0, if done { 400.0 } else { 550.0 }).lh(17.0))
                        .color(if done {
                            theme.text_secondary
                        } else {
                            theme.text
                        }),
                )
                .child(faint(item.reason.clone(), theme)),
        )
        .child(status_chip(item.status, theme))
        .child(
            text(due_label(item))
                .w(104.0)
                .font(TextStyle::new(11.0, if overdue { 650.0 } else { 500.0 }).lh(14.0))
                .color(if overdue {
                    theme.danger
                } else {
                    theme.text_secondary
                }),
        )
}

fn commitment_section(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    name: &str,
    items: &[&Commitment],
) -> El {
    let overdue = name == "Overdue" && !items.is_empty();
    let mut out = col()
        .key(format!("today-section-{name}"))
        .w_full()
        .gap(6.0)
        .child(
            row()
                .center_y()
                .gap(8.0)
                .child(
                    text(name)
                        .font(TextStyle::new(13.0, 600.0).lh(17.0))
                        .color(if overdue { theme.danger } else { theme.text }),
                )
                .child(if overdue {
                    danger_badge(items.len().to_string(), theme)
                } else {
                    neutral_badge(items.len().to_string(), theme)
                }),
        );
    if items.is_empty() {
        out = out.child(faint("Nothing in this group.", theme));
    } else {
        for item in items {
            out = out.child(commitment_row(state, theme, kit, item));
        }
    }
    out
}

fn metric(theme: &Emc2Theme, label: &str, count: usize) -> El {
    row()
        .key(format!("summary-{label}"))
        .w_full()
        .min_h(40.0)
        .px(10.0)
        .center_y()
        .justify_between()
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .child(body(label, theme))
        .child(
            text(count.to_string())
                .font(TextStyle::new(16.0, 650.0).lh(20.0))
                .color(theme.accent),
        )
}

fn today_summary(state: &AppState, theme: &Emc2Theme) -> El {
    let today = day_string(state.now_ms());
    let open = state
        .commitments
        .iter()
        .filter(|item| is_open(item.status))
        .count();
    let overdue = state
        .commitments
        .iter()
        .filter(|item| is_open(item.status) && due_day(item).is_some_and(|day| day < today))
        .count();
    let sessions = state
        .calendar_events
        .iter()
        .filter(|event| event.event_days(None).contains(&today))
        .count();
    col()
        .key("today-summary")
        .w_full()
        .gap(10.0)
        .child(heading("Today", theme))
        .child(muted(
            "Select a commitment to inspect evidence, history and completion controls.",
            theme,
        ))
        .child(metric(theme, "Open", open))
        .child(metric(theme, "Overdue", overdue))
        .child(metric(theme, "Calendar sessions today", sessions))
}

fn source_button(state: &AppState, theme: &Emc2Theme, kit: &Kit, item: &Commitment) -> El {
    if item.source_mail_id.trim().is_empty() {
        return faint("No source email is linked to this local commitment.", theme);
    }
    let mail_id = item.source_mail_id.clone();
    let available = item.source_unavailable != Some(true)
        && state.messages.iter().any(|mail| mail.id == mail_id);
    Button::new("Open source email")
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .disabled(!available)
        .on_press(move |s: &mut AppState| {
            s.route = NavRoute::Mail(MailView::AllCached);
            s.open_mail(&mail_id);
        })
        .build(kit)
        .key(format!("open-source-{}", item.source_mail_id))
}

fn save_commitment_patch(state: &mut AppState, id: &str, patch: CommitmentPatch) {
    let now = state.now_ms();
    let Some(current) = state.commitments.iter().find(|item| item.id == id).cloned() else {
        state.status_note = Some("Commitment not found.".into());
        return;
    };
    match apply_commitment_patch(&current, patch, now) {
        Ok(next) => {
            if let Some(existing) = state.commitments.iter_mut().find(|item| item.id == id) {
                *existing = next.clone();
            }
            state
                .pending_commands
                .push(BackendCommand::SaveCommitment(next));
            state.status_note = Some(
                "Commitment updated in this workspace. Refresh and review it before editing again."
                    .into(),
            );
        }
        Err(error) => state.status_note = Some(error),
    }
}

fn patch_button(
    theme: &Emc2Theme,
    key: String,
    label: &'static str,
    id: String,
    patch: CommitmentPatch,
    active: bool,
) -> El {
    workspace_button(theme, key, label, 26.0, active, move |s: &mut AppState| {
        save_commitment_patch(s, &id, patch.clone())
    })
}

fn commitment_context(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let Some(item) = state
        .selected_commitment_id
        .as_deref()
        .and_then(|id| state.commitments.iter().find(|item| item.id == id))
    else {
        return today_summary(state, theme);
    };
    let action_id = item.id.clone();
    let done = matches!(
        item.status,
        CommitmentStatus::Done | CommitmentStatus::Cancelled
    );
    let mut history = col().key("history-list").w_full().gap(8.0);
    for change in item.history.iter().rev() {
        history = history.child(
            col()
                .key(format!("history-{}", change.at))
                .w_full()
                .gap(2.0)
                .child(
                    row()
                        .center_y()
                        .gap(6.0)
                        .child(status_chip(change.status, theme))
                        .child(faint(time_label(change.at), theme)),
                )
                .child(body(state.display_text(&change.text, None), theme))
                .child(faint(change.reason.clone(), theme)),
        );
    }
    col()
        .key("today-context-selected")
        .w_full()
        .gap(12.0)
        .child(heading("Commitment", theme))
        .child(
            text(state.display_text(&item.text, None))
                .key("selected-commitment-text")
                .font(TextStyle::new(16.0, 600.0).lh(21.0))
                .color(theme.text)
                .wrap(),
        )
        .child(
            row()
                .center_y()
                .gap(6.0)
                .child(status_chip(item.status, theme))
                .child(neutral_badge(due_label(item), theme)),
        )
        .child(source_button(state, theme, kit, item))
        .child(hairline(theme))
        .child(heading("Edit work", theme))
        .child(
            row()
                .key("commitment-status-editor")
                .gap(6.0)
                .center_y()
                .child(patch_button(
                    theme,
                    format!("status-needs-reply-{}", item.id),
                    "Needs reply",
                    item.id.clone(),
                    CommitmentPatch {
                        expected_revision: Some(item.revision),
                        status: Some(CommitmentStatus::NeedsReply),
                        ..Default::default()
                    },
                    item.status == CommitmentStatus::NeedsReply,
                ))
                .child(patch_button(
                    theme,
                    format!("status-needs-work-{}", item.id),
                    "Needs work",
                    item.id.clone(),
                    CommitmentPatch {
                        expected_revision: Some(item.revision),
                        status: Some(CommitmentStatus::NeedsWork),
                        ..Default::default()
                    },
                    item.status == CommitmentStatus::NeedsWork,
                ))
                .child(patch_button(
                    theme,
                    format!("status-waiting-{}", item.id),
                    "Waiting",
                    item.id.clone(),
                    CommitmentPatch {
                        expected_revision: Some(item.revision),
                        status: Some(CommitmentStatus::Waiting),
                        ..Default::default()
                    },
                    item.status == CommitmentStatus::Waiting,
                )),
        )
        .child(
            row()
                .key("commitment-deadline-editor")
                .gap(6.0)
                .center_y()
                .flex_wrap()
                .child(patch_button(
                    theme,
                    format!("due-today-{}", item.id),
                    "Due today",
                    item.id.clone(),
                    CommitmentPatch {
                        expected_revision: Some(item.revision),
                        due_date: Some(Some(day_string(state.now_ms()))),
                        ..Default::default()
                    },
                    false,
                ))
                .child(patch_button(
                    theme,
                    format!("clear-deadline-{}", item.id),
                    "Clear deadline",
                    item.id.clone(),
                    CommitmentPatch {
                        expected_revision: Some(item.revision),
                        due_date: Some(None),
                        ..Default::default()
                    },
                    false,
                )),
        )
        .child(
            row()
                .key("commitment-project-editor")
                .gap(6.0)
                .center_y()
                .flex_wrap()
                .children(state.selected_project_id.clone().map(|project_id| {
                    patch_button(
                        theme,
                        format!("assign-project-{}", item.id),
                        "Assign selected project",
                        item.id.clone(),
                        CommitmentPatch {
                            expected_revision: Some(item.revision),
                            project_id: Some(Some(project_id)),
                            ..Default::default()
                        },
                        false,
                    )
                }))
                .child(patch_button(
                    theme,
                    format!("clear-project-{}", item.id),
                    "Remove project",
                    item.id.clone(),
                    CommitmentPatch {
                        expected_revision: Some(item.revision),
                        project_id: Some(None),
                        ..Default::default()
                    },
                    false,
                )),
        )
        .child(hairline(theme))
        .child(heading("History", theme))
        .child(history)
        .child(hairline(theme))
        .child(workspace_button(
            theme,
            format!("commitment-action-{}", item.id),
            if done { "Reopen" } else { "Mark complete" },
            32.0,
            false,
            move |s: &mut AppState| {
                if done {
                    s.reopen_commitment(&action_id)
                } else {
                    s.complete_commitment(&action_id)
                }
            },
        ))
        .child(
            col()
                .key("local-evidence-caveat")
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .radius(RADIUS_CONTROL)
                .fill(theme.raised)
                .border(1.0, theme.line)
                .child(
                    text("Evidence scope")
                        .font(TextStyle::new(11.0, 650.0).lh(14.0))
                        .color(theme.text_secondary),
                )
                .child(faint(LOCAL_EVIDENCE_CAVEAT, theme)),
        )
}

fn coverage_checked_at(at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at)
        .map(|date| {
            date.with_timezone(&chrono::Local)
                .format("%-m/%-d/%Y, %-I:%M:%S %p")
                .to_string()
        })
        .unwrap_or_else(|| "unknown time".into())
}

fn sent_coverage_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let open = state.workspace_coverage_open;
    let mut section = col()
        .key("sent-coverage")
        .w_full()
        .gap(5.0)
        .padding(10.0)
        .radius(RADIUS_PANE)
        .fill(theme.raised)
        .border(1.0, theme.line_subtle)
        .child(
            row()
                .key("coverage-footer")
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    text("Cached evidence may be incomplete.")
                        .font(TextStyle::new(12.0, 400.0).lh(15.0))
                        .color(theme.text_secondary),
                )
                .child(
                    Button::new("?")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .help("About sent and thread coverage")
                        .on_press(|state: &mut AppState| {
                            state.workspace_coverage_open = !state.workspace_coverage_open;
                        })
                        .build(kit)
                        .key("coverage-help")
                        .label("About sent and thread coverage"),
                ),
        );
    if open {
        let mut details = col()
            .key("coverage-details")
            .w_full()
            .gap(7.0)
            .child(muted(
                "Cached conversations are evidence, not a complete mailbox. Fetches are explicit and bounded. Coverage timestamps can become stale.",
                theme,
            ));
        for (index, account) in state.accounts.iter().enumerate().filter(|(_, account)| {
            state.account_filter.is_none()
                || state.account_filter.as_deref() == Some(account.id.as_str())
        }) {
            let coverage = state
                .sent_coverage
                .iter()
                .find(|coverage| coverage.account_id == account.id);
            let status = if let Some(coverage) = coverage {
                format!(
                    "{} Sent messages · checked {} · limit {}{}{}",
                    coverage.count,
                    coverage_checked_at(coverage.observed_at),
                    coverage.bound,
                    if coverage.truncated {
                        " · more messages omitted"
                    } else {
                        ""
                    },
                    if coverage.error.is_some() {
                        " · last attempt failed"
                    } else {
                        ""
                    }
                )
            } else {
                "Sent has not been checked".into()
            };
            let account_id = account.id.clone();
            let fetch_account_id = account_id.clone();
            details = details.child(
                col()
                    .key(format!("coverage-account-{account_id}"))
                    .w_full()
                    .gap(4.0)
                    .child(muted(
                        format!(
                            "{}: {status}",
                            crate::shell::account_label(state, index, account)
                        ),
                        theme,
                    ))
                    .child(
                        Button::new("Fetch up to 50 Sent messages")
                            .variant(ButtonVariant::Neutral)
                            .control_size(ControlSize::Small)
                            .disabled(state.sent_sync_pending || state.syncing)
                            .on_press(move |state: &mut AppState| {
                                if state.sent_sync_pending {
                                    return;
                                }
                                state.sent_sync_pending = true;
                                state.sent_sync_accounts.insert(fetch_account_id.clone());
                                state.pending_commands.push(BackendCommand::SyncSent {
                                    account_ids: vec![fetch_account_id.clone()],
                                    notice: false,
                                });
                            })
                            .build(kit)
                            .key(format!("coverage-fetch-{account_id}")),
                    ),
            );
        }
        section = section.child(details);
    }
    section
}

fn today_view(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let selected = match state.today_filter {
        TodayFilter::Open => 0,
        TodayFilter::Waiting => 1,
        TodayFilter::Completed => 2,
    };
    let topbar = row()
        .key("today-topbar")
        .w_full()
        .min_h(52.0)
        .px(16.0)
        .center_y()
        .gap(18.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.line)
        .child(
            SegmentedControl::new(&["Open", "Waiting", "Completed"], Some(selected))
                .label("Commitment status")
                .width(Some(286.0))
                .on_pick(|s: &mut AppState, index, _| {
                    s.today_filter = match index {
                        1 => TodayFilter::Waiting,
                        2 => TodayFilter::Completed,
                        _ => TodayFilter::Open,
                    };
                })
                .build(kit)
                .key("today-filter"),
        )
        .child(
            row()
                .key("quick-track-group")
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(8.0)
                .child(
                    TextInput::new(&state.quick_track_edit)
                        .placeholder("Track a commitment…")
                        .label("Quick track commitment")
                        .width(None)
                        .on_edit(|s: &mut AppState| &mut s.quick_track_edit)
                        .on_submit(|s: &mut AppState, _| quick_add_commitment_validated(s))
                        .build(kit)
                        .key("quick-track-input")
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(workspace_button(
                    theme,
                    "quick-track-button".into(),
                    "Track",
                    28.0,
                    false,
                    |s: &mut AppState| quick_add_commitment_validated(s),
                )),
        );
    let today = day_string(state.now_ms());
    let mut overdue = Vec::new();
    let mut due_today = Vec::new();
    let mut upcoming = Vec::new();
    let mut undated = Vec::new();
    let mut waiting = Vec::new();
    for item in state
        .commitments
        .iter()
        .filter(|item| matches_today_filter(item, state.today_filter))
    {
        if item.status == CommitmentStatus::Waiting {
            waiting.push(item);
        } else if let Some(day) = due_day(item) {
            if day < today {
                overdue.push(item)
            } else if day == today {
                due_today.push(item)
            } else {
                upcoming.push(item)
            }
        } else {
            undated.push(item);
        }
    }
    let mut list = scroll("today-list-scroll")
        .child(title("Today", theme))
        .child(mutation_lifecycle_notice(theme))
        .child(commitment_section(state, theme, kit, "Overdue", &overdue))
        .child(commitment_section(
            state,
            theme,
            kit,
            "Due today",
            &due_today,
        ))
        .child(commitment_section(state, theme, kit, "Upcoming", &upcoming))
        .child(commitment_section(state, theme, kit, "Undated", &undated))
        .child(commitment_section(state, theme, kit, "Waiting", &waiting))
        .child(sent_coverage_section(state, theme, kit));
    if overdue.is_empty()
        && due_today.is_empty()
        && upcoming.is_empty()
        && undated.is_empty()
        && waiting.is_empty()
    {
        list = list.child(
            col()
                .key("today-empty")
                .w_full()
                .padding(18.0)
                .center()
                .gap(5.0)
                .child(heading("No commitments in this view", theme))
                .child(muted(
                    "Track work from an email or use Quick Track above.",
                    theme,
                )),
        );
    }
    let context = col()
        .key("today-context-pane")
        .w(300.0)
        .h_full()
        .border_sides([0.0, 0.0, 0.0, 1.0], theme.line)
        .child(
            col()
                .key("today-context-scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .padding(16.0)
                .child(commitment_context(state, theme, kit)),
        );
    page("workspace-today").child(topbar).child(
        row()
            .key("today-main")
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .child(list)
            .child(context),
    )
}

fn project_row(state: &AppState, theme: &Emc2Theme, project: &emc2_core::Project) -> El {
    let id = project.id.clone();
    let selected = state.selected_project_id.as_deref() == Some(project.id.as_str());
    let commitments = state
        .commitments
        .iter()
        .filter(|item| item.project_id.as_deref() == Some(project.id.as_str()))
        .count();
    let confirmation = if project.cross_account_confirmed {
        success_badge("Cross-account confirmed", theme)
    } else if project.account_ids.len() > 1 {
        warning_badge("Needs confirmation", theme)
    } else {
        neutral_badge("Single account", theme)
    };
    col()
        .key(format!("project-row-{id}"))
        .w_full()
        .padding(12.0)
        .gap(6.0)
        .radius(RADIUS_PANE)
        .fill(if selected {
            theme.selected_soft
        } else {
            theme.raised
        })
        .border(1.0, if selected { theme.accent } else { theme.line })
        .hover(theme.hover)
        .focusable(true)
        .role("button")
        .label(format!("Select project {}", project.name))
        .on_press(move |s: &mut AppState| s.selected_project_id = Some(id.clone()))
        .child(
            row()
                .center_y()
                .justify_between()
                .child(heading(state.display_text(&project.name, None), theme))
                .child(confirmation),
        )
        .child(
            row()
                .gap(8.0)
                .child(neutral_badge(
                    format!("{} conversations", project.source_mail_ids.len()),
                    theme,
                ))
                .child(neutral_badge(format!("{commitments} commitments"), theme)),
        )
}

fn project_detail(state: &AppState, theme: &Emc2Theme) -> El {
    let Some(project) = state
        .selected_project_id
        .as_deref()
        .and_then(|id| state.projects.iter().find(|project| project.id == id))
    else {
        return col().key("project-overview").w_full().padding(14.0).gap(5.0).radius(RADIUS_PANE).fill(theme.raised)
            .child(heading("Project overview", theme))
            .child(muted("Projects group linked conversations, commitments and decisions. Select a project to inspect its local evidence.", theme));
    };
    let mut tasks = col().key("project-tasks").w_full().gap(6.0);
    let linked: Vec<&Commitment> = state
        .commitments
        .iter()
        .filter(|item| item.project_id.as_deref() == Some(project.id.as_str()))
        .collect();
    if linked.is_empty() {
        tasks = tasks.child(faint("No linked commitments.", theme));
    } else {
        for item in linked {
            tasks = tasks.child(
                row()
                    .key(format!("project-task-{}", item.id))
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .child(status_chip(item.status, theme))
                    .child(
                        body(state.display_text(&item.text, None), theme)
                            .grow(1.0)
                            .min_w(0.0),
                    ),
            );
        }
    }
    let mut conversations = col().key("project-conversations").w_full().gap(6.0);
    for mail_id in &project.source_mail_ids {
        let open_id = mail_id.clone();
        let label = state
            .messages
            .iter()
            .find(|mail| mail.id == *mail_id)
            .map(|mail| state.display_text(&mail.subject, Some(mail)))
            .unwrap_or_else(|| format!("Cached mail {mail_id}"));
        conversations = conversations.child(
            row()
                .key(format!("project-conversation-{mail_id}"))
                .w_full()
                .min_h(30.0)
                .px(8.0)
                .center_y()
                .radius(RADIUS_CONTROL)
                .hover(theme.hover)
                .focusable(true)
                .role("button")
                .label(format!("Open linked conversation {label}"))
                .on_press(move |s: &mut AppState| {
                    s.route = NavRoute::Mail(MailView::AllCached);
                    s.open_mail(&open_id);
                })
                .child(
                    icon(&icons::EXTERNAL_LINK, 13.0)
                        .color(theme.accent)
                        .a11y_hidden(),
                )
                .child(body(label, theme).grow(1.0).min_w(0.0)),
        );
    }
    col()
        .key("project-detail")
        .w_full()
        .padding(14.0)
        .gap(10.0)
        .radius(RADIUS_PANE)
        .fill(theme.raised)
        .border(1.0, theme.line)
        .child(heading(state.display_text(&project.name, None), theme))
        .child(heading("Linked tasks", theme))
        .child(tasks)
        .child(hairline(theme))
        .child(heading("Linked conversations", theme))
        .child(conversations)
}

fn project_decisions(state: &AppState, theme: &Emc2Theme) -> El {
    let Some(project) = state
        .selected_project_id
        .as_deref()
        .and_then(|id| state.projects.iter().find(|project| project.id == id))
    else {
        return col()
            .key("project-decisions-empty")
            .w_full()
            .gap(6.0)
            .child(heading("Project decisions", theme))
            .child(muted(
                "Select a project to review its decisions and evidence.",
                theme,
            ));
    };
    let mut list = col()
        .key("project-decisions-list")
        .w_full()
        .gap(10.0)
        .child(heading("Project decisions", theme));
    let decisions: Vec<&emc2_core::ProjectDecision> = state
        .decisions
        .iter()
        .filter(|decision| decision.project_id == project.id)
        .collect();
    if decisions.is_empty() {
        list = list.child(muted("No decisions recorded for this project.", theme));
    } else {
        for decision in decisions {
            let mut evidence = row().key("evidence-links").gap(6.0).center_y();
            for mail_id in &decision.source_mail_ids {
                let id = mail_id.clone();
                evidence = evidence.child(
                    el().key(format!("decision-evidence-{mail_id}"))
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(RADIUS_CONTROL)
                        .fill(theme.accent_soft)
                        .hover(theme.hover)
                        .focusable(true)
                        .role("button")
                        .label(format!("Open evidence {mail_id}"))
                        .on_press(move |s: &mut AppState| {
                            s.route = NavRoute::Mail(MailView::AllCached);
                            s.open_mail(&id);
                        })
                        .child(
                            text("Evidence")
                                .font(TextStyle::new(10.5, 600.0).lh(12.0))
                                .color(theme.accent_ink)
                                .a11y_hidden(),
                        ),
                );
            }
            list = list.child(
                col()
                    .key(format!("decision-{}", decision.id))
                    .w_full()
                    .padding(10.0)
                    .gap(5.0)
                    .radius(RADIUS_CONTROL)
                    .fill(theme.raised)
                    .child(body(state.display_text(&decision.text, None), theme))
                    .child(faint(time_label(decision.created_at), theme))
                    .child(evidence),
            );
        }
    }
    list
}

fn projects_view(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut list = col().key("projects-list").w_full().gap(8.0);
    for project in &state.projects {
        list = list.child(project_row(state, theme, project));
    }
    let main = scroll("projects-main-scroll")
        .child(title("Projects", theme))
        .child(mutation_lifecycle_notice(theme))
        .child(project_detail(state, theme))
        .child(list)
        .child(sent_coverage_section(state, theme, kit));
    let context = col()
        .key("projects-context-pane")
        .w(300.0)
        .h_full()
        .border_sides([0.0, 0.0, 0.0, 1.0], theme.line)
        .child(
            col()
                .key("projects-context-scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .padding(16.0)
                .child(project_decisions(state, theme)),
        );
    page("workspace-projects").child(
        row()
            .key("projects-main")
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .child(main)
            .child(context),
    )
}

fn shift_month((year, month): (i32, u32), delta: i32) -> (i32, u32) {
    let value = year * 12 + month as i32 - 1 + delta;
    (value.div_euclid(12), (value.rem_euclid(12) + 1) as u32)
}

fn month_title(year: i32, month: u32) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    format!(
        "{} {}",
        MONTHS[month.saturating_sub(1).min(11) as usize],
        year
    )
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (next_year, next_month) = shift_month((year, month), 1);
    NaiveDate::from_ymd_opt(next_year, next_month, 1)
        .and_then(|date| date.pred_opt())
        .map(|date| date.day())
        .unwrap_or(30)
}

fn event_time(value: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_rfc3339(value).ok()
}

fn event_range(event: &CalendarEvent) -> String {
    if event.all_day {
        return "All day".into();
    }
    match (event_time(&event.start), event_time(&event.end)) {
        (Some(start), Some(end)) => format!("{} – {}", start.format("%H:%M"), end.format("%H:%M")),
        (Some(start), None) => start.format("%H:%M").to_string(),
        _ => "Time unavailable".into(),
    }
}

fn work_session_label(session: &WorkSession) -> &'static str {
    if session.busy { "Busy" } else { "Free" }
}

fn work_session_status(status: WorkSessionStatus) -> &'static str {
    match status {
        WorkSessionStatus::Planned => "Planned",
        WorkSessionStatus::Finished => "Finished",
        WorkSessionStatus::Removed => "Removed",
    }
}

fn calendar_day_cell(state: &AppState, theme: &Emc2Theme, year: i32, month: u32, day: u32) -> El {
    let date = format!("{year:04}-{month:02}-{day:02}");
    let selected = state.selected_calendar_day == date;
    let events = calendar_entries(
        &state.commitments,
        &state.messages,
        state.now_ms(),
        &state.calendar_events,
        None,
    )
    .iter()
    .filter(|entry| entry.day == date)
    .count();
    let mut dots = row().key("event-dots").h(5.0).gap(2.0).center();
    for index in 0..events.min(3) {
        dots = dots.child(
            el().key(format!("dot-{index}"))
                .size(4.0, 4.0)
                .radius(2.0)
                .fill(if selected {
                    theme.accent_ink
                } else {
                    theme.accent
                })
                .a11y_hidden(),
        );
    }
    let pick = date.clone();
    col()
        .key(format!("calendar-day-{date}"))
        .w(38.0)
        .min_h(48.0)
        .py(4.0)
        .center()
        .gap(3.0)
        .radius(RADIUS_CONTROL)
        .fill(if selected {
            theme.accent_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if selected {
                theme.accent
            } else {
                Color::TRANSPARENT
            },
        )
        .hover(theme.hover)
        .focusable(true)
        .role("button")
        .label(format!("Select {date}"))
        .on_press(move |s: &mut AppState| s.selected_calendar_day = pick.clone())
        .child(
            text(day.to_string())
                .font(TextStyle::new(12.0, if selected { 650.0 } else { 450.0 }).lh(15.0))
                .color(if selected {
                    theme.accent_ink
                } else {
                    theme.text
                }),
        )
        .child(dots)
}

fn month_panel(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let (year, month) = state.calendar_month_year;
    let mut weekdays = row().key("calendar-weekdays").w_full().justify_between();
    for day in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
        weekdays = weekdays.child(
            text(day)
                .w(38.0)
                .align(rune::Align::Center)
                .font(TextStyle::new(10.5, 600.0).lh(13.0))
                .color(theme.text_faint),
        );
    }
    let first = NaiveDate::from_ymd_opt(year, month, 1)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(2000, 1, 1).unwrap());
    let leading = first.weekday().num_days_from_monday() as usize;
    let days = days_in_month(year, month) as usize;
    let mut grid = col().key("calendar-grid").w_full().gap(3.0);
    for week in 0..(leading + days).div_ceil(7) {
        let mut line = row()
            .key(format!("calendar-week-{week}"))
            .w_full()
            .justify_between();
        for weekday in 0..7 {
            let index = week * 7 + weekday;
            if index < leading || index >= leading + days {
                line = line.child(
                    el().key(format!("blank-{weekday}"))
                        .size(38.0, 48.0)
                        .a11y_hidden(),
                );
            } else {
                line = line.child(calendar_day_cell(
                    state,
                    theme,
                    year,
                    month,
                    (index - leading + 1) as u32,
                ));
            }
        }
        grid = grid.child(line);
    }
    col()
        .key("calendar-month-panel")
        .w(296.0)
        .h_full()
        .padding(16.0)
        .gap(12.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], theme.line)
        .child(
            row()
                .key("calendar-month-header")
                .w_full()
                .center_y()
                .justify_between()
                .child(
                    Button::new("‹")
                        .variant(ButtonVariant::Ghost)
                        .help("Previous month")
                        .on_press(|s: &mut AppState| {
                            s.calendar_month_year = shift_month(s.calendar_month_year, -1)
                        })
                        .build(kit)
                        .key("calendar-prev-month"),
                )
                .child(heading(month_title(year, month), theme))
                .child(
                    Button::new("›")
                        .variant(ButtonVariant::Ghost)
                        .help("Next month")
                        .on_press(|s: &mut AppState| {
                            s.calendar_month_year = shift_month(s.calendar_month_year, 1)
                        })
                        .build(kit)
                        .key("calendar-next-month"),
                ),
        )
        .child(weekdays)
        .child(grid)
}

fn agenda_commitment_row(state: &AppState, theme: &Emc2Theme, item: &Commitment, kind: &str) -> El {
    let id = item.id.clone();
    col()
        .key(format!("agenda-commitment-{kind}-{}", item.id))
        .w_full()
        .padding(10.0)
        .gap(5.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .hover(theme.hover)
        .focusable(true)
        .role("button")
        .label(format!("Select commitment {}", item.text))
        .on_press(move |s: &mut AppState| s.selected_commitment_id = Some(id.clone()))
        .child(
            row()
                .center_y()
                .justify_between()
                .child(
                    heading(state.display_text(&item.text, None), theme)
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(status_chip(item.status, theme))
                        .child(accent_badge(kind, theme)),
                ),
        )
        .child(muted(item.reason.clone(), theme))
}

fn agenda_mail_row(state: &AppState, theme: &Emc2Theme, mail: &emc2_core::Mail, kind: &str) -> El {
    let id = mail.id.clone();
    col()
        .key(format!("agenda-mail-{kind}-{}", mail.id))
        .w_full()
        .padding(10.0)
        .gap(5.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .hover(theme.hover)
        .focusable(true)
        .role("button")
        .label(format!("Open snoozed email {}", mail.subject))
        .on_press(move |s: &mut AppState| {
            s.route = NavRoute::Mail(MailView::Snoozed);
            s.open_mail(&id);
        })
        .child(
            row()
                .center_y()
                .justify_between()
                .child(
                    heading(state.display_text(&mail.subject, Some(mail)), theme)
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(warning_badge(kind, theme)),
        )
        .child(muted(
            format!(
                "{} · returns {}",
                state.display_text(&mail.address, Some(mail)),
                mail.snoozed_until.map(time_label).unwrap_or_default()
            ),
            theme,
        ))
}

fn transition_session_state(
    state: &mut AppState,
    event_id: &str,
    status: WorkSessionStatus,
    revision: u32,
) {
    let now = state.now_ms();
    let Some(current) = state
        .calendar_events
        .iter()
        .find(|event| event.id == event_id)
        .cloned()
    else {
        state.status_note = Some("Work session not found.".into());
        return;
    };
    match transition_work_session(&current, status, revision, now) {
        Ok(next) => {
            if let Some(existing) = state
                .calendar_events
                .iter_mut()
                .find(|event| event.id == event_id)
            {
                *existing = next.clone();
            }
            state
                .pending_commands
                .push(BackendCommand::SaveCalendarEvent(next));
            state.status_note = Some(
                "Work session updated. Refresh and review saved work before repeating this write."
                    .into(),
            );
        }
        Err(error) => state.status_note = Some(error),
    }
}

fn work_session_controls(theme: &Emc2Theme, kit: &Kit, event: &CalendarEvent) -> El {
    let key = format!("work-session-controls-{}", event.id);
    let Some(session) = &event.work_session else {
        return el().key(key).h(0.0).a11y_hidden();
    };
    let finish_id = event.id.clone();
    let remove_id = event.id.clone();
    let revision = event.revision;
    let planned = session.status == WorkSessionStatus::Planned;
    row()
        .key(key)
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            Button::new("Finish session")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(!planned)
                .on_press(move |s: &mut AppState| {
                    transition_session_state(s, &finish_id, WorkSessionStatus::Finished, revision)
                })
                .build(kit)
                .key(format!("finish-session-{}", event.id)),
        )
        .child(
            Button::new("Remove session")
                .variant(ButtonVariant::Danger)
                .control_size(ControlSize::Small)
                .disabled(session.status == WorkSessionStatus::Removed)
                .on_press(move |s: &mut AppState| {
                    transition_session_state(s, &remove_id, WorkSessionStatus::Removed, revision)
                })
                .build(kit)
                .key(format!("remove-session-{}", event.id)),
        )
        .child(faint(
            "Local only; it does not write to a connected calendar.",
            theme,
        ))
}

fn event_invitation_controls(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    event: &CalendarEvent,
) -> El {
    let key = format!("event-invitation-controls-{}", event.id);
    if event.source != CalendarEventSource::Local
        || event.work_session.is_some()
        || event.cancelled == Some(true)
    {
        return el().key(key).h(0.0).a11y_hidden();
    }
    let account_available = event.account_id.as_deref().is_some_and(|account_id| {
        state
            .accounts
            .iter()
            .any(|account| account.id == account_id)
    });
    if !account_available {
        return faint(
            "Choose a connected account in Edit event before preparing an invitation.",
            theme,
        )
        .key(key);
    }
    let request_id = event.id.clone();
    let cancel_id = event.id.clone();
    let revision = event.revision;
    row()
        .key(key)
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            Button::new("Prepare invitation draft")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut AppState| {
                    s.pending_commands
                        .push(BackendCommand::PrepareEventInvitation {
                            event_id: request_id.clone(),
                            revision,
                            method: InvitationMethod::Request,
                        });
                })
                .build(kit)
                .key(format!("prepare-invitation-{}", event.id)),
        )
        .child(
            Button::new("Prepare cancellation draft")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut AppState| {
                    s.pending_commands
                        .push(BackendCommand::PrepareEventInvitation {
                            event_id: cancel_id.clone(),
                            revision,
                            method: InvitationMethod::Cancel,
                        });
                })
                .build(kit)
                .key(format!("prepare-cancellation-{}", event.id)),
        )
}

fn google_meeting_controls(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    event: &CalendarEvent,
) -> El {
    let key = format!("google-meeting-controls-{}", event.id);
    let Some(account_id) = event.account_id.clone() else {
        return el().key(key).h(0.0).a11y_hidden();
    };
    if event.source != CalendarEventSource::Local
        || event.work_session.is_some()
        || event.cancelled == Some(true)
        || !state
            .google_calendars
            .iter()
            .any(|connection| connection.account_id == account_id && connection.access)
    {
        return el().key(key).h(0.0).a11y_hidden();
    }
    let operation = state.calendar_operations.iter().find(|operation| {
        operation.kind == "google-insert"
            && operation.account_id == account_id
            && operation.event_id == event.id
    });
    if operation.is_some_and(|operation| operation.state == "unknown") {
        let event_id = event.id.clone();
        let revision = event.revision;
        return col()
            .key(key)
            .w_full()
            .gap(5.0)
            .child(
                text("A Google action has an unknown outcome. No automatic retry is allowed.")
                    .font(TextStyle::new(12.0, 500.0))
                    .color(theme.danger)
                    .wrap(),
            )
            .child(
                Button::new("Check submitted Google action")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(move |s: &mut AppState| {
                        s.pending_commands
                            .push(BackendCommand::CreateGoogleMeeting {
                                event_id: event_id.clone(),
                                revision,
                                reconcile: true,
                            });
                    })
                    .build(kit)
                    .key(format!("check-google-insert-{}", event.id)),
            );
    }
    let event_id = event.id.clone();
    let revision = event.revision;
    let complete = operation.is_some_and(|operation| operation.state == "complete");
    row().key(key).w_full().child(
        Button::new("Create on Google and notify attendees")
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Small)
            .disabled(complete)
            .on_press(move |s: &mut AppState| {
                s.pending_commands
                    .push(BackendCommand::CreateGoogleMeeting {
                        event_id: event_id.clone(),
                        revision,
                        reconcile: false,
                    });
            })
            .build(kit)
            .key(format!("create-google-meeting-{}", event.id)),
    )
}

fn response_label(response: CalendarResponse) -> &'static str {
    match response {
        CalendarResponse::Accepted => "Accepted",
        CalendarResponse::Tentative => "Maybe",
        CalendarResponse::Declined => "Declined",
        CalendarResponse::NeedsAction => "RSVP needed",
    }
}

fn rsvp_controls(state: &AppState, theme: &Emc2Theme, kit: &Kit, event: &CalendarEvent) -> El {
    let key = format!("rsvp-controls-{}", event.id);
    let Some(account_id) = event.account_id.clone() else {
        return el().key(key).h(0.0).a11y_hidden();
    };
    if event.source != CalendarEventSource::Google
        || !state
            .google_calendars
            .iter()
            .any(|connection| connection.account_id == account_id && connection.access)
    {
        return el().key(key).h(0.0).a11y_hidden();
    }
    if let Some(operation) = state.calendar_operations.iter().find(|operation| {
        operation.kind == "google-rsvp"
            && operation.account_id == account_id
            && operation.event_id == event.id
            && operation.state == "unknown"
    }) {
        let request_id = operation.request_id.clone().unwrap_or_default();
        let response = operation.response;
        let account = account_id.clone();
        let event_id = event.id.clone();
        return col()
            .key(key)
            .w_full()
            .gap(5.0)
            .child(
                text("A Google action has an unknown outcome. No automatic retry is allowed.")
                    .font(TextStyle::new(12.0, 500.0))
                    .color(theme.danger)
                    .wrap(),
            )
            .child(
                Button::new("Check submitted Google action")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .disabled(
                        response.is_none_or(|response| response == CalendarResponse::NeedsAction),
                    )
                    .on_press(move |s: &mut AppState| {
                        if let Some(response) = response {
                            s.pending_commands.push(BackendCommand::GoogleEventRsvp {
                                account_id: account.clone(),
                                event_id: event_id.clone(),
                                response,
                                request_id: request_id.clone(),
                                reconcile: true,
                            });
                        }
                    })
                    .build(kit)
                    .key(format!("rsvp-reconcile-{}", event.id)),
            );
    }
    let mut controls = row().key(key).w_full().gap(6.0).center_y();
    for (label, response) in [
        (
            "Accept on Google and notify organizer",
            CalendarResponse::Accepted,
        ),
        (
            "Maybe on Google and notify organizer",
            CalendarResponse::Tentative,
        ),
        (
            "Decline on Google and notify organizer",
            CalendarResponse::Declined,
        ),
    ] {
        let account = account_id.clone();
        let event_id = event.id.clone();
        controls = controls.child(
            Button::new(label)
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut AppState| {
                    s.pending_commands.push(BackendCommand::GoogleEventRsvp {
                        account_id: account.clone(),
                        event_id: event_id.clone(),
                        response,
                        request_id: uuid::Uuid::new_v4().to_string(),
                        reconcile: false,
                    });
                })
                .build(kit)
                .key(format!("rsvp-{response:?}-{}", event.id)),
        );
    }
    controls
}

fn event_edit_controls(kit: &Kit, event: &CalendarEvent) -> El {
    let key = format!("event-edit-controls-{}", event.id);
    if event.source != CalendarEventSource::Local || event.work_session.is_some() {
        return el().key(key).h(0.0).a11y_hidden();
    }
    let edit_id = event.id.clone();
    row().key(key).w_full().gap(8.0).center_y().child(
        Button::new("Edit event")
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut AppState| s.open_calendar_event_editor(&edit_id))
            .build(kit)
            .key(format!("edit-event-{}", event.id)),
    )
}

fn agenda_row(state: &AppState, theme: &Emc2Theme, kit: &Kit, event: &CalendarEvent) -> El {
    let mut badges = row().key("event-badges").gap(6.0).center_y();
    if let Some(session) = &event.work_session {
        badges = badges
            .child(if session.busy {
                warning_badge(work_session_label(session), theme)
            } else {
                success_badge(work_session_label(session), theme)
            })
            .child(neutral_badge(work_session_status(session.status), theme));
    } else {
        badges = badges.child(accent_badge("Calendar event", theme));
    }
    if event.source == CalendarEventSource::Google {
        badges = badges.child(neutral_badge("Google read-only", theme));
    }
    if let Some(response) = event.my_response {
        badges = badges.child(if response == CalendarResponse::NeedsAction {
            warning_badge(response_label(response), theme)
        } else {
            neutral_badge(response_label(response), theme)
        });
    }
    col()
        .key(format!("agenda-event-{}", event.id))
        .w_full()
        .padding(10.0)
        .gap(5.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .child(
            row()
                .center_y()
                .justify_between()
                .child(
                    heading(state.display_text(&event.title, None), theme)
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(badges),
        )
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    icon(&icons::CLOCK, 13.0)
                        .color(theme.text_faint)
                        .a11y_hidden(),
                )
                .child(muted(event_range(event), theme)),
        )
        .children(event.location.as_ref().map(|location| {
            row()
                .key("location")
                .gap(8.0)
                .center_y()
                .child(
                    icon(&icons::PIN, 13.0)
                        .color(theme.text_faint)
                        .a11y_hidden(),
                )
                .child(muted(state.display_text(location, None), theme))
        }))
        .children((!event.attendees.is_empty()).then(|| {
            muted(
                format!(
                    "{} attendee{}",
                    event.attendees.len(),
                    if event.attendees.len() == 1 { "" } else { "s" }
                ),
                theme,
            )
        }))
        .children(
            event
                .meet_link
                .as_ref()
                .map(|link| muted(format!("Meeting link: {link}"), theme)),
        )
        .children(
            event
                .description
                .as_ref()
                .map(|notes| muted(state.display_text(notes, None), theme)),
        )
        .child(event_edit_controls(kit, event))
        .child(event_invitation_controls(state, theme, kit, event))
        .child(google_meeting_controls(state, theme, kit, event))
        .child(rsvp_controls(state, theme, kit, event))
        .child(work_session_controls(theme, kit, event))
}

fn make_local_session(state: &AppState) -> Option<CalendarEvent> {
    let day = NaiveDate::parse_from_str(&state.selected_calendar_day, "%Y-%m-%d").ok()?;
    let commitment = state
        .selected_commitment_id
        .as_deref()
        .and_then(|id| state.commitments.iter().find(|item| item.id == id))
        .filter(|item| is_open(item.status))?;
    let mut chosen = None;
    for hour in 8..18 {
        let Some(naive) = day.and_hms_opt(hour, 0, 0) else {
            continue;
        };
        let start = Utc.from_utc_datetime(&naive);
        let end = start + chrono::Duration::hours(1);
        let start_ms = start.timestamp_millis();
        let end_ms = end.timestamp_millis();
        let overlaps = state.calendar_events.iter().any(|event| {
            event
                .work_session
                .as_ref()
                .is_some_and(|session| session.status != WorkSessionStatus::Removed)
                && match (event_time(&event.start), event_time(&event.end)) {
                    (Some(existing_start), Some(existing_end)) => {
                        start_ms < existing_end.timestamp_millis()
                            && end_ms > existing_start.timestamp_millis()
                    }
                    _ => false,
                }
        });
        if !overlaps {
            chosen = Some((start, end));
            break;
        }
    }
    let (start, end) = chosen?;
    let title = format!(
        "Work session · {}",
        commitment.text.chars().take(80).collect::<String>()
    );
    Some(CalendarEvent {
        id: format!(
            "local-session-{}-{}",
            state.now_ms(),
            state.calendar_events.len()
        ),
        source: CalendarEventSource::Local,
        title,
        start: start.to_rfc3339(),
        end: end.to_rfc3339(),
        all_day: false,
        account_id: None,
        location: None,
        description: Some(
            "Created locally in Emc². This session is not written to a connected calendar.".into(),
        ),
        meet_link: None,
        attendees: Vec::new(),
        source_mail_id: Some(commitment.source_mail_id.clone()).filter(|id| !id.trim().is_empty()),
        remote_id: None,
        calendar_id: Some("local".into()),
        calendar_name: Some("Local".into()),
        color: None,
        html_link: None,
        my_response: None,
        uid: None,
        sequence: None,
        organizer: None,
        cancelled: None,
        revision: 1,
        updated_at: state.now_ms(),
        work_session: Some(WorkSession {
            commitment_id: commitment.id.clone(),
            busy: true,
            status: WorkSessionStatus::Planned,
            creation_input: format!(
                "{} {}–{} local busy",
                day,
                start.format("%H:%M"),
                end.format("%H:%M")
            ),
        }),
    })
}

fn google_month_range(month_year: (i32, u32)) -> (String, String) {
    let (year, month) = month_year;
    let start = chrono::NaiveDate::from_ymd_opt(year, month, 1).expect("valid calendar month");
    let (next_year, next_month) = shift_month(month_year, 1);
    let end =
        chrono::NaiveDate::from_ymd_opt(next_year, next_month, 1).expect("valid calendar month");
    let local_start = chrono::Local
        .from_local_datetime(&start.and_hms_opt(0, 0, 0).expect("midnight"))
        .single()
        .expect("midnight exists");
    let local_end = chrono::Local
        .from_local_datetime(&end.and_hms_opt(0, 0, 0).expect("midnight"))
        .single()
        .expect("midnight exists");
    (local_start.to_rfc3339(), local_end.to_rfc3339())
}

fn google_calendar_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let accounts: Vec<_> = state
        .accounts
        .iter()
        .enumerate()
        .filter(|(_, account)| account.provider == emc2_core::Provider::Gmail)
        .collect();
    if accounts.is_empty() {
        return el().key("google-calendar-empty").h(0.0).a11y_hidden();
    }
    let mut section = col()
        .key("google-calendar")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .border(1.0, theme.line)
        .child(heading("Google Calendar", theme))
        .child(faint(
            "Optional read sync. First Sync uses up to 20 Google-selected calendars. Choose Sync for each month. Synced events are read-only.",
            theme,
        ));
    for (index, account) in accounts {
        let connection = state
            .google_calendars
            .iter()
            .find(|value| value.account_id == account.id);
        let status = if connection
            .is_some_and(|value| value.error == Some(emc2_core::GoogleCalendarError::ApiDisabled))
        {
            "Calendar API disabled"
        } else if connection.is_some_and(|value| value.access) {
            "Connected"
        } else if connection.is_some() {
            "Needs consent"
        } else {
            "Not connected"
        };
        let account_id = account.id.clone();
        let label = state.display_text(&crate::shell::account_label(state, index, account), None);
        let mut row_el = row()
            .key(format!("google-calendar-account-{}", account.id))
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                text(label)
                    .font(TextStyle::new(13.0, 600.0).lh(17.0))
                    .color(theme.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(neutral_badge(status, theme));
        if state.google_configured {
            row_el = row_el.child(
                Button::new(if connection.is_some() {
                    "Reconnect Google Calendar"
                } else {
                    "Connect Google Calendar"
                })
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(state.google_calendar_connect_pending.is_some())
                .on_press(move |s: &mut AppState| {
                    s.google_calendar_connect_pending = Some(account_id.clone());
                    s.pending_commands
                        .push(BackendCommand::ConnectGoogleCalendar(account_id.clone()));
                    s.status_note = Some("Finish Google sign-in in the browser.".into());
                })
                .build(kit)
                .key(format!("connect-google-calendar-{}", account.id)),
            );
        }
        if connection.is_some_and(|value| value.access) {
            let (from, to) = google_month_range(state.calendar_month_year);
            let sync_account = account.id.clone();
            row_el = row_el.child(
                Button::new("Sync")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(move |s: &mut AppState| {
                        s.pending_commands.push(BackendCommand::SyncGoogleCalendar {
                            account_id: sync_account.clone(),
                            from: from.clone(),
                            to: to.clone(),
                        });
                        s.status_note = Some("Syncing Google Calendar…".into());
                    })
                    .build(kit)
                    .key(format!("sync-google-calendar-{}", account.id)),
            );
        }
        section = section.child(row_el);
        if !state.google_configured {
            section = section.child(faint(
                "Save your Google client ID and secret in Settings, Google and connections.",
                theme,
            ));
        }
        if status == "Calendar API disabled" {
            section = section.child(muted(
                "Enable Google Calendar API in your Google Cloud project, then reconnect Google Calendar.",
                theme,
            ));
        }
        if status == "Needs consent" {
            section = section.child(faint(
                "Reconnect and grant both calendar permissions. Gmail reconnect can remove calendar access.",
                theme,
            ));
        }
        if let Some(connection) =
            connection.filter(|value| value.access && !value.calendars.is_empty())
        {
            let selected_ids: Vec<String> = connection.selected_ids.clone().unwrap_or_else(|| {
                connection
                    .calendars
                    .iter()
                    .filter(|calendar| calendar.selected)
                    .map(|calendar| calendar.id.clone())
                    .collect()
            });
            let mut choices = col()
                .key(format!("google-calendar-choices-{}", account.id))
                .w_full()
                .gap(4.0)
                .child(faint("Calendars to sync (up to 20)", theme));
            for calendar in &connection.calendars {
                let checked = selected_ids.contains(&calendar.id);
                let choice_account = account.id.clone();
                let choice_id = calendar.id.clone();
                let choice_selected = selected_ids.clone();
                choices = choices.child(
                    row()
                        .key(format!(
                            "google-calendar-choice-{}-{}",
                            account.id, calendar.id
                        ))
                        .center_y()
                        .gap(6.0)
                        .child(
                            Checkbox::new(checked)
                                .label(state.display_text(&calendar.name, None))
                                .on_toggle(move |s: &mut AppState| {
                                    let mut ids = s
                                        .google_calendars
                                        .iter()
                                        .find(|connection| connection.account_id == choice_account)
                                        .map(|connection| {
                                            connection.selected_ids.clone().unwrap_or_else(|| {
                                                connection
                                                    .calendars
                                                    .iter()
                                                    .filter(|calendar| calendar.selected)
                                                    .map(|calendar| calendar.id.clone())
                                                    .collect()
                                            })
                                        })
                                        .unwrap_or_else(|| choice_selected.clone());
                                    if let Some(position) =
                                        ids.iter().position(|id| id == &choice_id)
                                    {
                                        ids.remove(position);
                                    } else if ids.len() < 20 {
                                        ids.push(choice_id.clone());
                                    } else {
                                        s.status_note = Some("Choose at most 20 calendars.".into());
                                        return;
                                    }
                                    s.pending_commands.push(
                                        BackendCommand::UpdateGoogleCalendarSelection {
                                            account_id: choice_account.clone(),
                                            selected_ids: ids.clone(),
                                        },
                                    );
                                    if let Some(connection) = s
                                        .google_calendars
                                        .iter_mut()
                                        .find(|connection| connection.account_id == choice_account)
                                    {
                                        connection.selected_ids = Some(ids);
                                    }
                                })
                                .build(kit)
                                .key(format!(
                                    "google-calendar-checkbox-{}-{}",
                                    account.id, calendar.id
                                )),
                        ),
                );
            }
            section = section.child(choices);
        }
        let (from, to) = google_month_range(state.calendar_month_year);
        if let Some(window) = state.google_calendar_windows.iter().find(|window| {
            window.account_id == account.id && window.from == from && window.to == to
        }) {
            section = section.child(faint(
                if window.stale {
                    "Cached Google events are stale."
                } else {
                    "Cached coverage"
                },
                theme,
            ));
        } else if connection.is_some_and(|value| value.access) {
            section = section.child(faint("No synced events for this month.", theme));
        }
    }
    section
}

fn calendar_view(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let selected = state.selected_calendar_day.clone();
    let entries = calendar_entries(
        &state.commitments,
        &state.messages,
        state.now_ms(),
        &state.calendar_events,
        None,
    );
    let day_entries: Vec<_> = entries
        .iter()
        .filter(|entry| entry.day == selected)
        .collect();
    let mut agenda = col().key("calendar-agenda-list").w_full().gap(8.0);
    if day_entries.is_empty() {
        agenda = agenda.child(
            col()
                .key("calendar-empty-day")
                .w_full()
                .padding(16.0)
                .center()
                .gap(4.0)
                .child(heading(
                    "No deadlines, mail, events or work sessions",
                    theme,
                ))
                .child(muted(
                    "This day has no projected local calendar work.",
                    theme,
                )),
        );
    } else {
        for entry in day_entries {
            let kind = entry.kind.label();
            agenda = agenda.child(match entry.item {
                CalendarEntryItem::Commitment(item) => {
                    agenda_commitment_row(state, theme, item, kind)
                }
                CalendarEntryItem::Mail(mail) => agenda_mail_row(state, theme, mail, kind),
                CalendarEntryItem::Event(event) => agenda_row(state, theme, kit, event),
            });
        }
    }
    let can_create = make_local_session(state).is_some();
    let agenda_panel = col()
        .key("calendar-agenda-panel")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .child(
            col()
                .key("calendar-agenda-scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .padding(18.0)
                .gap(12.0)
                .child(title(format!("Agenda · {selected}"), theme))
                .child(mutation_lifecycle_notice(theme))
                .child(google_calendar_section(state, theme, kit))
                .child(sent_coverage_section(state, theme, kit))
                .child(
                    row()
                        .key("calendar-actions")
                        .gap(8.0)
                        .center_y()
                        .child(
                            Button::new("New event")
                                .variant(ButtonVariant::Outline)
                                .icon(&icons::PLUS)
                                .on_press(|s: &mut AppState| s.open_new_calendar_event())
                                .build(kit)
                                .key("new-calendar-event"),
                        )
                        .child(
                            Button::new("New local session")
                                .variant(ButtonVariant::Submit)
                                .icon(&icons::PLUS)
                                .disabled(!can_create)
                                .help("Uses the selected open commitment and the first free hour between 08:00 and 18:00")
                                .on_press(|s: &mut AppState| {
                                    if let Some(event) = make_local_session(s) {
                                        s.calendar_events.push(event.clone());
                                        s.pending_commands.push(BackendCommand::SaveCalendarEvent(event));
                                        s.status_note = Some("Work session queued locally. Refresh and review it before repeating the write.".into());
                                    }
                                })
                                .build(kit)
                                .key("new-local-session"),
                        )
                        .child(neutral_badge("Local only", theme)),
                )
                .child(muted(
                    "Deadlines, follow-ups, undated open work, snoozed mail and events are projected into local days. Select a commitment in Today before creating a work session.",
                    theme,
                ))
                .child(agenda),
        );
    page("workspace-calendar").child(
        row()
            .key("calendar-main")
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .child(month_panel(state, theme, kit))
            .child(agenda_panel),
    )
}

fn action_name(action: AgentAction) -> &'static str {
    match action {
        AgentAction::Send => "Send",
        AgentAction::Draft => "Draft",
        AgentAction::Archive => "Archive",
        AgentAction::Read => "Read",
    }
}

fn proposal_status_name(status: AgentProposalStatus) -> &'static str {
    match status {
        AgentProposalStatus::Pending => "Pending",
        AgentProposalStatus::Executing => "Executing",
        AgentProposalStatus::Succeeded => "Succeeded",
        AgentProposalStatus::Failed => "Failed",
        AgentProposalStatus::Unknown => "Unknown",
        AgentProposalStatus::Rejected => "Rejected",
    }
}

fn payload_rows(payload: &AgentProposalPayload) -> Vec<(&'static str, String)> {
    match payload {
        AgentProposalPayload::Draft(draft) => vec![
            ("Account", draft.account_id.clone()),
            ("To", draft.to.join(", ")),
            ("Subject", draft.subject.clone()),
            ("Body", draft.body.clone()),
        ],
        AgentProposalPayload::Mail { mail_id } => vec![("Target mail ID", mail_id.clone())],
    }
}

fn proposal_row(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    proposal: &emc2_core::AgentProposal,
) -> El {
    let pending = proposal.status == AgentProposalStatus::Pending;
    let status = match proposal.status {
        AgentProposalStatus::Pending => warning_badge(proposal_status_name(proposal.status), theme),
        AgentProposalStatus::Succeeded => {
            success_badge(proposal_status_name(proposal.status), theme)
        }
        AgentProposalStatus::Failed | AgentProposalStatus::Rejected => {
            danger_badge(proposal_status_name(proposal.status), theme)
        }
        _ => neutral_badge(proposal_status_name(proposal.status), theme),
    };
    let mut payload = col().key("proposal-payload").w_full().gap(4.0);
    for (label, value) in payload_rows(&proposal.payload) {
        payload = payload.child(
            col()
                .key(format!("payload-{}", label.replace(' ', "-")))
                .w_full()
                .gap(1.0)
                .child(faint(label, theme))
                .child(
                    text(state.display_text(&value, None))
                        .font(TextStyle::new(12.0, 450.0).lh(16.0).mono())
                        .color(theme.text)
                        .wrap(),
                ),
        );
    }
    let account_exists = state
        .accounts
        .iter()
        .any(|account| account.id == proposal.account_id);
    let mut source_exists = proposal
        .source_mail_id
        .as_ref()
        .is_none_or(|id| state.messages.iter().any(|mail| mail.id == *id));
    if proposal.source_mail_id.is_none() {
        source_exists = true;
    }
    let assessment = assess_agent_proposal_approval(
        proposal,
        &proposal.digest,
        AgentApprovalContext {
            grant: None,
            account_exists,
            source_exists,
            current_source_fingerprint: None,
            mcp_enabled: state.mcp.enabled,
            agent_provider_key_exists: false,
        },
    );
    let mut review_notes = col().key("approval-assessment").w_full().gap(3.0);
    if assessment.blockers.is_empty() {
        review_notes = review_notes.child(faint(
            format!(
                "Exact digest and scoped {:?} permission are ready for review.",
                assessment.required_tool
            ),
            theme,
        ));
    } else {
        for blocker in &assessment.blockers {
            review_notes = review_notes.child(
                row()
                    .key(format!("blocker-{blocker:?}"))
                    .gap(6.0)
                    .center_y()
                    .child(danger_badge("Review required", theme))
                    .child(faint(blocker.copy(), theme).grow(1.0).min_w(0.0)),
            );
        }
    }
    if proposal.source_changed == Some(true) {
        review_notes = review_notes.child(faint(
            "Source evidence changed after this proposal was prepared.",
            theme,
        ));
    }
    let receipt = proposal.receipt.as_ref().map(|receipt| {
        col()
            .key("receipt")
            .w_full()
            .gap(1.0)
            .child(faint("Execution receipt", theme))
            .child(muted(
                format!("{} · {}", time_label(receipt.at), receipt.message),
                theme,
            ))
    });
    let approve_id = proposal.id.clone();
    let reject_id = proposal.id.clone();
    col()
        .key(format!("proposal-{}", proposal.id))
        .w_full()
        .padding(14.0)
        .gap(10.0)
        .radius(RADIUS_PANE)
        .fill(theme.raised)
        .border(1.0, theme.line)
        .child(
            row()
                .center_y()
                .gap(8.0)
                .child(accent_badge(action_name(proposal.action), theme))
                .child(status)
                .child(
                    faint(
                        format!("Created {}", time_label(proposal.created_at)),
                        theme,
                    )
                    .grow(1.0)
                    .min_w(0.0),
                ),
        )
        .child(payload)
        .child(
            col()
                .key("digest")
                .w_full()
                .gap(1.0)
                .child(faint("Digest fingerprint", theme))
                .child(
                    text(proposal.digest.clone())
                        .font(TextStyle::new(11.0, 450.0).lh(14.0).mono())
                        .color(theme.text_secondary)
                        .wrap(),
                ),
        )
        .child(review_notes)
        .children(receipt)
        .child(
            row()
                .key("proposal-actions")
                .gap(8.0)
                .center_y()
                .child(
                    Button::new("Approve")
                        .variant(ButtonVariant::Submit)
                        .disabled(!pending || !assessment.can_approve())
                        .on_press(move |s: &mut AppState| s.approve_proposal(&approve_id))
                        .build(kit)
                        .key(format!("approve-proposal-{}", proposal.id)),
                )
                .child(
                    Button::new("Reject")
                        .variant(ButtonVariant::Danger)
                        .disabled(!pending)
                        .on_press(move |s: &mut AppState| s.reject_proposal(&reject_id))
                        .build(kit)
                        .key(format!("reject-proposal-{}", proposal.id)),
                ),
        )
}

fn agent_review_view(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let pending = state
        .proposals
        .iter()
        .filter(|proposal| proposal.status == AgentProposalStatus::Pending)
        .count();
    let mut list = scroll("agent-review-scroll")
        .child(row().key("agent-review-heading").center_y().gap(8.0).child(title("Agent review", theme)).child(neutral_badge(format!("{pending} pending"), theme)))
        .child(col().key("agent-review-guidance").w_full().padding(12.0).gap(5.0).radius(RADIUS_PANE).fill(theme.raised).border(1.0, theme.line)
            .child(heading("About review and permissions", theme))
            .child(muted("Agent mail changes require review of the exact digest, scoped account/tool grant, source fingerprint and receipt before they run. Approval is disabled until grant state is available to this shell. Local creation permissions and MCP stay off by default; read and archive tools can still change mailbox state when MCP is enabled.", theme)));
    if state.proposals.is_empty() {
        list = list.child(
            col()
                .key("agent-review-empty")
                .w_full()
                .padding(18.0)
                .center()
                .gap(4.0)
                .child(heading("No proposed actions", theme))
                .child(muted(
                    "Agent activity will appear here for explicit review.",
                    theme,
                )),
        );
    } else {
        for proposal in &state.proposals {
            list = list.child(proposal_row(state, theme, kit, proposal));
        }
    }
    page("workspace-agent-review").child(list)
}

fn compose_button(kit: &Kit, key: String, email: String, variant: ButtonVariant) -> El {
    Button::new("Compose")
        .variant(variant)
        .control_size(ControlSize::Small)
        .on_press(move |s: &mut AppState| {
            s.open_new_compose();
            if let Some(compose) = s.compose.as_mut() {
                compose.to.replace_text(email.clone());
            }
        })
        .build(kit)
        .key(key)
}

fn submit_contact_edit(s: &mut AppState) {
    let Some(edit) = s.contact_edit.clone() else {
        return;
    };
    let name = edit.name.text.trim().to_string();
    let email = edit.email.text.trim().to_string();
    if !emc2_core::valid_contact_input(&name, &email) {
        return;
    }
    match edit.kind {
        crate::state::ContactEditKind::New => {
            if edit.account_id.is_empty() {
                return;
            }
            s.pending_commands.push(BackendCommand::CreateContact {
                account_id: edit.account_id,
                name,
                email,
            });
        }
        crate::state::ContactEditKind::Edit(id) => {
            let Some(mut contact) = s.contacts.iter().find(|contact| contact.id == id).cloned()
            else {
                return;
            };
            contact.name = name;
            contact.email = email;
            s.pending_commands
                .push(BackendCommand::SaveContact(contact));
        }
    }
    s.contact_edit = None;
}

fn contact_edit_form(state: &AppState, theme: &Emc2Theme, kit: &Kit, layer: &mut Vec<El>) -> El {
    let Some(edit) = &state.contact_edit else {
        return col().key("contact-edit-form-hidden").h(0.0).a11y_hidden();
    };
    let valid = emc2_core::valid_contact_input(&edit.name.text, &edit.email.text)
        && (!matches!(edit.kind, crate::state::ContactEditKind::New)
            || !edit.account_id.is_empty());
    let mut form = col()
        .key("contact-edit-form")
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.selected_soft);
    if matches!(edit.kind, crate::state::ContactEditKind::New) && state.accounts.len() > 1 {
        let entries = state
            .accounts
            .iter()
            .enumerate()
            .map(|(index, account)| {
                (
                    account.id.clone(),
                    crate::shell::account_label(state, index, account),
                )
            })
            .collect::<Vec<_>>();
        let options = entries
            .iter()
            .map(|(_, label)| label.clone())
            .collect::<Vec<_>>();
        let current = entries
            .iter()
            .find(|(id, _)| *id == edit.account_id)
            .map(|(_, label)| label.clone());
        let select = Select::new("contact-account-select", &options)
            .appearance(SelectAppearance::Field)
            .fill()
            .label("Account")
            .current(current.as_deref())
            .open(edit.account_open)
            .on_toggle(|s: &mut AppState| {
                if let Some(edit) = s.contact_edit.as_mut() {
                    edit.account_open = !edit.account_open;
                }
            })
            .on_close(|s: &mut AppState| {
                if let Some(edit) = s.contact_edit.as_mut() {
                    edit.account_open = false;
                }
            })
            .on_choose(move |s: &mut AppState, value: &str, _| {
                if let Some((id, _)) = entries.iter().find(|(_, label)| label == value)
                    && let Some(edit) = s.contact_edit.as_mut()
                {
                    edit.account_id = id.clone();
                    edit.account_open = false;
                }
            })
            .build(kit, layer);
        form = form.child(select.key("contact-account-select-field"));
    }
    let mut name_input = TextInput::new(&edit.name)
        .label("Name")
        .placeholder("Name")
        .width(None)
        .on_edit(|s: &mut AppState| &mut s.contact_edit.as_mut().expect("contact edit").name)
        .on_submit(|s: &mut AppState, _| submit_contact_edit(s));
    let mut email_input = TextInput::new(&edit.email)
        .label("Email address")
        .placeholder("Email address")
        .width(None)
        .on_edit(|s: &mut AppState| &mut s.contact_edit.as_mut().expect("contact edit").email)
        .on_submit(|s: &mut AppState, _| submit_contact_edit(s));
    if state.privacy_mode {
        name_input = name_input.secure().revealed(false);
        email_input = email_input.secure().revealed(false);
    }
    form.child(name_input.build(kit).key("contact-name-input"))
        .child(email_input.build(kit).key("contact-email-input"))
        .child(
            row()
                .key("contact-edit-actions")
                .justify_end()
                .gap(8.0)
                .child(
                    Button::new("Cancel")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut AppState| s.contact_edit = None)
                        .build(kit)
                        .key("cancel-contact-edit"),
                )
                .child(
                    Button::new("Save contact")
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Small)
                        .disabled(!valid)
                        .on_press(submit_contact_edit)
                        .build(kit)
                        .key("save-contact-button"),
                ),
        )
}

fn contact_account_group(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    key: String,
    label: String,
    contacts: &[&emc2_core::SavedContact],
) -> El {
    let mut group = col().key(key).w_full().gap(7.0).child(faint(label, theme));
    for &contact in contacts {
        group = group.child(contact_row(state, theme, kit, contact));
    }
    group
}

fn contact_row(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    contact: &emc2_core::SavedContact,
) -> El {
    let contact_id = contact.id.clone();
    let delete_contact_id = contact.id.clone();
    row()
        .key(format!("contact-row-{}", contact.id))
        .w_full()
        .min_h(52.0)
        .px(10.0)
        .center_y()
        .gap(10.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(heading(
                    state.display_text(
                        if contact.name.is_empty() {
                            &contact.email
                        } else {
                            &contact.name
                        },
                        None,
                    ),
                    theme,
                ))
                .child(if contact.name.is_empty() {
                    col()
                        .key(format!("contact-email-duplicate-hidden-{}", contact.id))
                        .h(0.0)
                        .a11y_hidden()
                } else {
                    faint(state.display_text(&contact.email, None), theme)
                }),
        )
        .child(neutral_badge(
            state
                .accounts
                .iter()
                .find(|account| account.id == contact.account_id)
                .map(|account| emc2_core::provider_name(account.provider))
                .unwrap_or("Account"),
            theme,
        ))
        .child(
            Button::new("Edit")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut AppState| s.open_contact_edit(&contact_id))
                .build(kit)
                .key(format!("edit-contact-{}", contact.id)),
        )
        .child(
            Button::new("Delete")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut AppState| {
                    s.dialog = Some(crate::state::DialogKind::DeleteContact(
                        delete_contact_id.clone(),
                    ));
                })
                .build(kit)
                .key(format!("delete-contact-{}", contact.id)),
        )
        .child(compose_button(
            kit,
            format!("compose-contact-{}", contact.id),
            contact.email.clone(),
            ButtonVariant::Outline,
        ))
}

fn recipient_row(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    recipient: &emc2_core::RecentRecipient,
) -> El {
    let recipient_id = recipient.id.clone();
    row()
        .key(format!("recent-recipient-{}", recipient.id))
        .w_full()
        .min_h(44.0)
        .px(10.0)
        .center_y()
        .gap(10.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(body(state.display_text(&recipient.email, None), theme))
                .child(faint(
                    format!("Last sent {}", time_label(recipient.last_sent_at)),
                    theme,
                )),
        )
        .child(
            Button::new("Remove")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut AppState| {
                    s.pending_commands
                        .push(BackendCommand::DeleteRecentRecipient(recipient_id.clone()));
                })
                .build(kit)
                .key(format!("remove-recent-{}", recipient.id)),
        )
        .child(compose_button(
            kit,
            format!("compose-recent-{}", recipient.id),
            recipient.email.clone(),
            ButtonVariant::Ghost,
        ))
}

const CONTACT_IMPORT_SOURCES: [(&str, &str, &str, &str); 5] = [
    (
        "google",
        "Google Contacts / Gmail",
        "https://contacts.google.com/",
        "In Google Contacts, select the people to bring over, choose Export, then Google CSV or vCard.",
    ),
    (
        "yahoo",
        "Yahoo",
        "https://mail.yahoo.com/",
        "In Yahoo Mail, open Contacts and export your contacts as a CSV file.",
    ),
    (
        "outlook",
        "Outlook / Microsoft",
        "https://outlook.live.com/people/",
        "In People, choose Manage contacts, then Export contacts to download a CSV file.",
    ),
    (
        "icloud",
        "iCloud / Apple Contacts",
        "https://www.icloud.com/contacts/",
        "In iCloud Contacts, select your contacts and choose Export vCard. Apple Contacts can also export a vCard.",
    ),
    (
        "other",
        "Another contacts provider",
        "",
        "Export a UTF-8 vCard (.vcf) or a Google, Yahoo or Outlook-compatible CSV from your address book.",
    ),
];

fn contact_import_account_id(state: &AppState) -> String {
    if state
        .accounts
        .iter()
        .any(|account| account.id == state.contact_import.account_id)
    {
        state.contact_import.account_id.clone()
    } else if state
        .account_filter
        .as_deref()
        .is_some_and(|id| state.accounts.iter().any(|account| account.id == id))
    {
        state.account_filter.clone().unwrap_or_default()
    } else {
        state
            .accounts
            .first()
            .map(|account| account.id.clone())
            .unwrap_or_default()
    }
}

fn contact_import_error(state: &mut AppState) {
    state.contact_import.error = Some(
        "Could not preview this file. Use a UTF-8 CSV or vCard, up to 512 KB, 5000 addresses and 1000 saved contacts per account. Existing contacts are unchanged."
            .into(),
    );
}

fn choose_contact_import_file(_: &mut AppState, tx: &mut rune::Tx) {
    let options = FileDialogOptions {
        title: "Choose contact file".into(),
        ..Default::default()
    }
    .filter("Contacts", &["csv", "vcf"]);
    tx.open_files(options, |state: &mut AppState, result, _| {
        let Ok(Some(paths)) = result else {
            if let Err(error) = result {
                state.contact_import.error =
                    Some(format!("Could not open the contact file dialog: {error}"));
            }
            return;
        };
        let Some(path) = paths.first() else { return };
        state.contact_import.reset_file();
        let account_id = contact_import_account_id(state);
        let valid_file = (|| {
            let extension = path.extension()?.to_str()?.to_ascii_lowercase();
            let format = match extension.as_str() {
                "csv" => emc2_core::ContactImportFormat::Csv,
                "vcf" => emc2_core::ContactImportFormat::Vcf,
                _ => return None,
            };
            let bytes = std::fs::read(path).ok()?;
            if bytes.len() > MAX_CONTACT_FILE_BYTES {
                return None;
            }
            let content = String::from_utf8(bytes).ok()?;
            Some((format, content))
        })();
        let Some((format, content)) = valid_file else {
            contact_import_error(state);
            return;
        };
        match emc2_core::preview_contact_import(
            &content,
            format,
            &account_id,
            &state.contacts,
            false,
        ) {
            Ok(preview) => {
                state.contact_import.account_id = account_id;
                state.contact_import.format = Some(format);
                state.contact_import.content = content;
                state.contact_import.preview = Some(preview);
            }
            Err(_) => contact_import_error(state),
        }
    });
}

fn apply_contact_import(state: &mut AppState) {
    if state.contact_import.pending {
        return;
    }
    let (Some(format), Some(preview)) = (
        state.contact_import.format,
        state.contact_import.preview.clone(),
    ) else {
        return;
    };
    if preview.added == 0 && !(state.contact_import.update_names && preview.changed > 0) {
        return;
    }
    state.contact_import.pending = true;
    state.contact_import.error = None;
    state.contact_import.status = None;
    state
        .pending_commands
        .push(BackendCommand::ApplyContactImport {
            content: state.contact_import.content.clone(),
            format,
            account_id: contact_import_account_id(state),
            update_names: state.contact_import.update_names,
            revision: preview.revision,
        });
}

fn cancel_contact_import(state: &mut AppState) {
    if !state.contact_import.pending {
        state.contact_import.reset_file();
    }
}

fn contact_import_panel(state: &AppState, theme: &Emc2Theme, kit: &Kit, layer: &mut Vec<El>) -> El {
    let import = &state.contact_import;
    let disabled = import.pending;
    let source = CONTACT_IMPORT_SOURCES
        .iter()
        .find(|(value, _, _, _)| *value == import.provider)
        .unwrap_or(&CONTACT_IMPORT_SOURCES[0]);
    let provider_options = CONTACT_IMPORT_SOURCES
        .iter()
        .map(|(_, label, _, _)| *label)
        .collect::<Vec<_>>();
    let provider_entries = CONTACT_IMPORT_SOURCES
        .iter()
        .map(|(value, label, _, _)| (*value, *label))
        .collect::<Vec<_>>();
    let provider_select = Select::new("contacts-import-provider-select", &provider_options)
        .appearance(SelectAppearance::Field)
        .fill()
        .label("Contacts provider")
        .current(Some(source.1))
        .open(import.provider_open)
        .disabled(disabled)
        .on_toggle(|s: &mut AppState| {
            s.contact_import.provider_open = !s.contact_import.provider_open;
            s.contact_import.account_open = false;
        })
        .on_close(|s: &mut AppState| s.contact_import.provider_open = false)
        .on_choose(move |s: &mut AppState, value: &str, _| {
            if let Some((provider, _)) = provider_entries.iter().find(|(_, label)| *label == value)
            {
                s.contact_import.provider = (*provider).into();
                s.contact_import.reset_file();
            }
            s.contact_import.provider_open = false;
        })
        .build(kit, layer);

    let account_entries = state
        .accounts
        .iter()
        .enumerate()
        .map(|(index, account)| {
            (
                account.id.clone(),
                crate::shell::account_label(state, index, account),
            )
        })
        .collect::<Vec<_>>();
    let account_options = account_entries
        .iter()
        .map(|(_, label)| label.clone())
        .collect::<Vec<_>>();
    let selected_account = contact_import_account_id(state);
    let current_account = account_entries
        .iter()
        .find(|(id, _)| *id == selected_account)
        .map(|(_, label)| label.clone());
    let account_select = Select::new("contacts-import-account-select", &account_options)
        .appearance(SelectAppearance::Field)
        .fill()
        .label("Destination account")
        .current(current_account.as_deref())
        .placeholder("Destination account")
        .open(import.account_open)
        .disabled(disabled)
        .on_toggle(|s: &mut AppState| {
            s.contact_import.account_open = !s.contact_import.account_open;
            s.contact_import.provider_open = false;
        })
        .on_close(|s: &mut AppState| s.contact_import.account_open = false)
        .on_choose(move |s: &mut AppState, value: &str, _| {
            if let Some((id, _)) = account_entries.iter().find(|(_, label)| label == value) {
                s.contact_import.account_id = id.clone();
                s.contact_import.reset_file();
            }
            s.contact_import.account_open = false;
        })
        .build(kit, layer);

    let mut panel = col()
        .key("contacts-import-panel")
        .w_full()
        .gap(12.0)
        .padding(12.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .child(heading("1. Export from your provider", theme))
        .child(
            row()
                .key("contacts-provider-row")
                .w_full()
                .center_y()
                .gap(10.0)
                .child(
                    text("Import from")
                        .font(kit.ty.ui)
                        .color(theme.text_secondary)
                        .w(120.0),
                )
                .child(el().grow(1.0).min_w(0.0).child(provider_select)),
        )
        .child(muted(source.3, theme));
    if !source.2.is_empty() {
        let url = source.2.to_string();
        let label = format!("Open {}", source.1);
        panel = panel.child(
            Button::new(label)
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press_tx(move |_: &mut AppState, tx| {
                    let _ = tx.open_url(&url);
                })
                .build(kit)
                .key("contacts-import-open-provider"),
        );
    }
    panel = panel
        .child(heading("2. Choose where to save", theme))
        .child(
            row().key("contacts-destination-row").w_full().center_y().gap(10.0)
                .child(text("Destination account").font(kit.ty.ui).color(theme.text_secondary).w(120.0))
                .child(el().grow(1.0).min_w(0.0).child(account_select)),
        )
        .child(heading("3. Preview and import", theme))
        .child(
            row().key("contacts-import-file-row").gap(8.0).center_y()
                .child(
                    Button::new("Choose contact file")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .disabled(disabled || state.accounts.is_empty())
                        .on_press_tx(choose_contact_import_file)
                        .build(kit)
                        .key("choose-contact-file-button"),
                )
                .child(if import.pending { muted("Processing contacts…", theme) } else { col().key("contacts-import-not-pending") }),
        )
        .child(muted(
            "Names and email addresses only. Saved on this device, encrypted with your mail. Existing contacts are never removed; their names change only if you choose to update them. This is a one-time import, not ongoing sync.",
            theme,
        ));

    if let Some(preview) = &import.preview {
        let mut preview_el = col()
            .key("contacts-import-preview")
            .w_full()
            .gap(8.0)
            .child(body(
                format!(
                    "{} new, {} with a changed name, {} unchanged, {} not in this file. {} invalid or repeated addresses skipped.",
                    preview.added, preview.changed, preview.unchanged, preview.missing, preview.skipped
                ),
                theme,
            ));
        if !preview.sample.is_empty() {
            let mut sample = col().key("contacts-import-sample").gap(3.0);
            for contact in &preview.sample {
                let name = if contact.name.is_empty() {
                    &contact.email
                } else {
                    &contact.name
                };
                let line = if contact.name.is_empty() {
                    state.display_text(&contact.email, None)
                } else {
                    format!(
                        "{} · {}",
                        state.display_text(name, None),
                        state.display_text(&contact.email, None)
                    )
                };
                sample = sample.child(muted(line, theme));
            }
            preview_el = preview_el.child(sample);
        }
        if !preview.changes.is_empty() {
            let mut changes = col().key("contacts-import-changes").gap(3.0);
            for change in preview.changes.iter().take(5) {
                let previous = if change.previous_name.is_empty() {
                    "No name".into()
                } else {
                    state.display_text(&change.previous_name, None)
                };
                changes = changes.child(muted(
                    format!(
                        "{} → {} · {}",
                        previous,
                        state.display_text(&change.name, None),
                        state.display_text(&change.email, None)
                    ),
                    theme,
                ));
            }
            preview_el = preview_el.child(changes);
            if preview.changes.len() > 5 {
                let mut rest = col().key("contacts-import-changes-rest").gap(3.0);
                for change in preview.changes.iter().skip(5) {
                    let previous = if change.previous_name.is_empty() {
                        "No name".into()
                    } else {
                        state.display_text(&change.previous_name, None)
                    };
                    rest = rest.child(muted(
                        format!(
                            "{} → {} · {}",
                            previous,
                            state.display_text(&change.name, None),
                            state.display_text(&change.email, None)
                        ),
                        theme,
                    ));
                }
                preview_el = preview_el.child(
                    Collapsible::new(
                        format!("Show all {} changed names", preview.changes.len()),
                        import.changes_open,
                    )
                    .arrow_always()
                    .on_toggle(|s: &mut AppState| {
                        s.contact_import.changes_open = !s.contact_import.changes_open
                    })
                    .child(rest)
                    .build(kit)
                    .key("contacts-import-changes-disclosure"),
                );
            }
        }
        if preview.changed > 0 {
            preview_el = preview_el.child(
                Checkbox::new(import.update_names)
                    .label(format!(
                        "Update {} existing {} from this file",
                        preview.changed,
                        if preview.changed == 1 {
                            "name"
                        } else {
                            "names"
                        }
                    ))
                    .disabled(disabled)
                    .on_toggle(|s: &mut AppState| {
                        s.contact_import.update_names = !s.contact_import.update_names
                    })
                    .build(kit)
                    .key("contacts-import-update-names"),
            );
        }
        if preview.missing > 0 {
            preview_el = preview_el.child(muted(
                "Saved contacts that are missing from the file stay saved.",
                theme,
            ));
        }
        let action_label = if preview.added > 0 && import.update_names && preview.changed > 0 {
            format!("Import {} and update {}", preview.added, preview.changed)
        } else if import.update_names && preview.changed > 0 {
            format!(
                "Update {} {}",
                preview.changed,
                if preview.changed == 1 {
                    "name"
                } else {
                    "names"
                }
            )
        } else {
            format!(
                "Import {} {}",
                preview.added,
                if preview.added == 1 {
                    "contact"
                } else {
                    "contacts"
                }
            )
        };
        preview_el = preview_el.child(
            row()
                .key("contacts-import-actions")
                .gap(8.0)
                .center_y()
                .child(
                    Button::new(action_label)
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Small)
                        .disabled(
                            disabled
                                || (preview.added == 0
                                    && !(import.update_names && preview.changed > 0)),
                        )
                        .on_press(apply_contact_import)
                        .build(kit)
                        .key("apply-contact-import-button"),
                )
                .child(
                    Button::new("Cancel import")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .disabled(disabled)
                        .on_press(cancel_contact_import)
                        .build(kit)
                        .key("cancel-contact-import-button"),
                ),
        );
        panel = panel.child(preview_el);
    }
    if let Some(error) = &import.error {
        panel = panel.child(
            text(error.clone())
                .font(kit.ty.ui)
                .color(theme.danger)
                .wrap()
                .key("contacts-import-error"),
        );
    }
    if let Some(status) = &import.status {
        panel = panel.child(
            text(status.clone())
                .font(kit.ty.ui)
                .color(theme.success)
                .wrap()
                .key("contacts-import-status"),
        );
    }
    panel
}

fn contacts_view(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut modal_layer = Vec::new();
    let query = state.contacts_search_edit.text.trim().to_lowercase();
    let matches = |name: &str, email: &str, account_id: &str| {
        state
            .account_filter
            .as_ref()
            .is_none_or(|account| account == account_id)
            && (query.is_empty()
                || name.to_lowercase().contains(&query)
                || email.to_lowercase().contains(&query))
    };
    let contacts: Vec<&emc2_core::SavedContact> = state
        .contacts
        .iter()
        .filter(|contact| matches(&contact.name, &contact.email, &contact.account_id))
        .collect();
    let recipients: Vec<&emc2_core::RecentRecipient> = state
        .recent_recipients
        .iter()
        .filter(|recipient| matches(&recipient.email, &recipient.email, &recipient.account_id))
        .collect();
    let mut filters = row()
        .key("contacts-account-filter")
        .gap(6.0)
        .center_y()
        .child(
            Button::new("All accounts")
                .variant(if state.account_filter.is_none() {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::Outline
                })
                .control_size(ControlSize::Small)
                .on_press(|s: &mut AppState| s.account_filter = None)
                .build(kit)
                .key("contacts-filter-all"),
        );
    for account in &state.accounts {
        let id = account.id.clone();
        let selected = state.account_filter.as_deref() == Some(account.id.as_str());
        filters = filters.child(
            Button::new(emc2_core::provider_name(account.provider))
                .variant(if selected {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::Outline
                })
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut AppState| s.account_filter = Some(id.clone()))
                .build(kit)
                .key(format!("contacts-filter-{}", account.id)),
        );
    }
    let header = col()
        .key("contacts-header")
        .w_full()
        .gap(10.0)
        .child(
            row()
                .center_y()
                .justify_between()
                .gap(10.0)
                .child(title("Contacts", theme))
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(
                            TextInput::new(&state.contacts_search_edit)
                                .placeholder("Find contacts…")
                                .label("Find contacts")
                                .leading_icon(&icons::SEARCH)
                                .width(Some(240.0))
                                .on_edit(|s: &mut AppState| &mut s.contacts_search_edit)
                                .build(kit)
                                .key("contacts-search"),
                        )
                        .child(
                            Button::new("Import CSV / vCard")
                                .variant(if state.contact_import.visible {
                                    ButtonVariant::Contrast
                                } else {
                                    ButtonVariant::Outline
                                })
                                .icon(&icons::UPLOAD)
                                .on_press(|s: &mut AppState| {
                                    s.contact_import.visible = !s.contact_import.visible;
                                    s.contact_import.close_dropdowns();
                                })
                                .build(kit)
                                .key("contacts-import-toggle"),
                        ),
                ),
        )
        .child(filters)
        .child(mutation_lifecycle_notice(theme));
    let mut saved = col().key("saved-contacts-section").w_full().gap(7.0).child(
        row()
            .center_y()
            .gap(8.0)
            .child(heading("Saved contacts", theme))
            .child(neutral_badge(contacts.len().to_string(), theme)),
    );
    saved = saved.child(contact_edit_form(state, theme, kit, &mut modal_layer));
    if state.contact_edit.is_none() {
        saved = saved.child(
            row().key("add-contact-row").justify_end().child(
                Button::new("Add contact")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .disabled(state.accounts.is_empty())
                    .on_press(|s: &mut AppState| s.open_new_contact())
                    .build(kit)
                    .key("add-contact-button"),
            ),
        );
    }
    if contacts.is_empty() {
        saved = saved.child(muted("No saved contacts match this filter.", theme));
    } else {
        for account in &state.accounts {
            let account_contacts: Vec<&emc2_core::SavedContact> = contacts
                .iter()
                .copied()
                .filter(|contact| contact.account_id == account.id)
                .collect();
            if !account_contacts.is_empty() {
                saved = saved.child(contact_account_group(
                    state,
                    theme,
                    kit,
                    format!("contact-account-group-{}", account.id),
                    format!(
                        "{} · {}",
                        emc2_core::provider_name(account.provider),
                        state.display_text(&account.email, None)
                    ),
                    &account_contacts,
                ));
            }
        }
        let other_contacts: Vec<&emc2_core::SavedContact> = contacts
            .iter()
            .copied()
            .filter(|contact| {
                !state
                    .accounts
                    .iter()
                    .any(|account| account.id == contact.account_id)
            })
            .collect();
        if !other_contacts.is_empty() {
            saved = saved.child(contact_account_group(
                state,
                theme,
                kit,
                "contact-account-group-other".into(),
                "Other accounts".into(),
                &other_contacts,
            ));
        }
    }
    let mut recent = col()
        .key("recent-recipients-section")
        .w_full()
        .gap(7.0)
        .child(
            row()
                .center_y()
                .gap(8.0)
                .child(heading("Recent recipients", theme))
                .child(neutral_badge(recipients.len().to_string(), theme)),
        );
    if recipients.is_empty() {
        recent = recent.child(muted("No recent recipients match this filter.", theme));
    } else {
        for recipient in recipients {
            recent = recent.child(recipient_row(state, theme, kit, recipient));
        }
    }
    let import_panel = if state.contact_import.visible {
        contact_import_panel(state, theme, kit, &mut modal_layer)
    } else {
        col()
            .key("contacts-import-panel-hidden")
            .h(0.0)
            .a11y_hidden()
    };
    let content = page("workspace-contacts").child(
        scroll("contacts-scroll")
            .child(header)
            .child(import_panel)
            .child(saved)
            .child(recent),
    );
    push_workspace_modal_layer(modal_layer);
    content
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeConfig;
    use rune::Cx;

    fn workspace_test_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), true);
        let kit = theme.to_kit();
        let view = match state.route {
            NavRoute::Work(view) => view,
            _ => WorkView::Today,
        };
        rune_kit::root(
            view_workspace(state, &theme, &kit, view),
            take_workspace_modal_layer(),
        )
    }

    fn runtime_for(view: WorkView) -> rune::Runtime<AppState> {
        let mut state = AppState::demo();
        state.route = NavRoute::Work(view);
        rune::Runtime::new(
            state,
            workspace_test_view,
            (1120.0, 760.0),
            rune::Env::new(true, 1.0),
        )
    }

    fn landmarks(rt: &mut rune::Runtime<AppState>, keys: &[&str]) {
        rt.frame(0.0);
        for key in keys {
            assert!(rt.find(key).is_some(), "missing landmark {key}");
        }
    }

    #[test]
    fn today_renders_sections_context_and_quick_track() {
        let mut rt = runtime_for(WorkView::Today);
        landmarks(
            &mut rt,
            &[
                "workspace-today",
                "today-filter",
                "quick-track-input",
                "quick-track-button",
                "today-section-Overdue",
                "today-section-Due today",
                "today-section-Upcoming",
                "today-section-Undated",
                "today-section-Waiting",
                "today-context-pane",
                "today-summary",
            ],
        );
        rt.update(|state, _| state.selected_commitment_id = Some("com-overdue".into()));
        rt.frame(0.0);
        assert!(rt.find("today-context-selected").is_some());
        assert!(rt.find("local-evidence-caveat").is_some());
        assert!(rt.find("open-source-work-001").is_some());
        assert!(rt.find("commitment-status-editor").is_some());
        assert!(rt.find("status-needs-work-com-overdue").is_some());
        assert!(rt.find("commitment-deadline-editor").is_some());
        assert!(rt.find("due-today-com-overdue").is_some());
        assert!(rt.find("commitment-project-editor").is_some());
    }

    #[test]
    fn workspace_coverage_disclosure_shows_exact_evidence_controls_and_queues_fetch() {
        let mut rt = runtime_for(WorkView::Today);
        rt.frame(0.0);
        assert!(rt.find("sent-coverage").is_some());
        assert!(rt.find("coverage-details").is_none());
        let (x, y) = rt.find("coverage-help").expect("coverage help");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("coverage-details").is_some());
        assert!(rt.find("coverage-account-acct-work").is_some());
        let tree = rt.accessibility_json().to_string();
        assert!(tree.contains("Cached conversations are evidence, not a complete mailbox. Fetches are explicit and bounded. Coverage timestamps can become stale."));
        assert!(
            tree.contains("Sent has not been checked") || tree.contains("Sent messages · checked")
        );
        let (x, y) = rt
            .find("coverage-fetch-acct-work")
            .expect("coverage fetch control");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.sent_sync_pending);
        assert!(!rt.state.sent_sync_notice_pending);
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SyncSent { account_ids, notice: false }
                if account_ids.len() == 1 && account_ids[0] == "acct-work"
        )));
    }

    #[test]
    fn projects_renders_projects_detail_and_decisions() {
        let mut rt = runtime_for(WorkView::Projects);
        landmarks(
            &mut rt,
            &[
                "workspace-projects",
                "project-row-proj-atlas",
                "project-overview",
                "project-decisions-empty",
            ],
        );
        rt.update(|state, _| state.selected_project_id = Some("proj-atlas".into()));
        rt.frame(0.0);
        assert!(rt.find("project-detail").is_some());
        assert!(rt.find("project-decisions-list").is_some());
        assert!(rt.find("decision-dec-1").is_some());
    }

    #[test]
    fn calendar_renders_month_grid_agenda_and_work_session_badges() {
        let mut rt = runtime_for(WorkView::Calendar);
        landmarks(
            &mut rt,
            &[
                "workspace-calendar",
                "calendar-month-panel",
                "calendar-prev-month",
                "calendar-next-month",
                "calendar-grid",
                "calendar-agenda-panel",
                "new-local-session",
            ],
        );
        let selected = rt.state.selected_calendar_day.clone();
        assert!(rt.find(&format!("calendar-day-{selected}")).is_some());
        rt.update(|state, _| {
            state.selected_calendar_day = day_string(emc2_core::DEMO_NOW + 4 * 3_600_000)
        });
        rt.frame(0.0);
        assert!(rt.find("agenda-event-cal-5").is_some());
        assert!(rt.find("work-session-controls-cal-5").is_some());
        assert!(rt.find("finish-session-cal-5").is_some());
        assert!(rt.find("remove-session-cal-5").is_some());
    }

    #[test]
    fn calendar_google_connection_control_queues_targeted_reconsent() {
        let mut rt = runtime_for(WorkView::Calendar);
        rt.update(|state, _| {
            state.google_configured = true;
        });
        rt.frame(0.0);
        let account = rt
            .state
            .accounts
            .iter()
            .find(|account| account.provider == emc2_core::Provider::Gmail)
            .expect("demo includes a Gmail account")
            .id
            .clone();
        landmarks(&mut rt, &["google-calendar"]);
        let key = format!("connect-google-calendar-{account}");
        assert!(rt.find(&key).is_some(), "missing {key}");
        let (x, y) = rt.find(&key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::ConnectGoogleCalendar(id) if id == &account
        )));
        assert_eq!(
            rt.state.google_calendar_connect_pending.as_deref(),
            Some(account.as_str())
        );

        rt.update(|state, _| {
            state.google_calendar_connect_pending = None;
            state
                .google_calendars
                .push(emc2_core::GoogleCalendarConnection {
                    account_id: account.clone(),
                    access: true,
                    free_busy_access: true,
                    generation: "synthetic".into(),
                    calendars: vec![
                        emc2_core::GoogleCalendarInfo {
                            id: "primary".into(),
                            name: "Primary".into(),
                            selected: true,
                        },
                        emc2_core::GoogleCalendarInfo {
                            id: "team".into(),
                            name: "Team".into(),
                            selected: false,
                        },
                    ],
                    selected_ids: None,
                    error: None,
                });
        });
        rt.frame(0.0);
        let sync_key = format!("sync-google-calendar-{account}");
        let (x, y) = rt.find(&sync_key).expect("sync button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SyncGoogleCalendar { account_id: id, .. } if id == &account
        )));

        let checkbox_key = format!("google-calendar-checkbox-{account}-team");
        let (x, y) = rt.find(&checkbox_key).expect("calendar choice");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::UpdateGoogleCalendarSelection { account_id: id, selected_ids }
                if id == &account && selected_ids == &vec!["primary".to_string(), "team".to_string()]
        )));
    }

    #[test]
    fn google_event_rsvp_control_queues_direct_write() {
        let mut rt = runtime_for(WorkView::Calendar);
        let account = rt
            .state
            .accounts
            .iter()
            .find(|account| account.provider == emc2_core::Provider::Gmail)
            .expect("demo includes a Gmail account")
            .id
            .clone();
        rt.update(|state, _| {
            state
                .google_calendars
                .push(emc2_core::GoogleCalendarConnection {
                    account_id: account.clone(),
                    access: true,
                    free_busy_access: true,
                    generation: "synthetic".into(),
                    calendars: Vec::new(),
                    selected_ids: None,
                    error: None,
                });
            let day = state.selected_calendar_day.clone();
            state.calendar_events.push(CalendarEvent {
                id: "google-event".into(),
                source: CalendarEventSource::Google,
                title: "Google event".into(),
                start: format!("{day}T10:00:00Z"),
                end: format!("{day}T11:00:00Z"),
                all_day: false,
                account_id: Some(account.clone()),
                location: None,
                description: None,
                meet_link: None,
                attendees: Vec::new(),
                source_mail_id: None,
                remote_id: Some("remote".into()),
                calendar_id: Some("primary".into()),
                calendar_name: None,
                color: None,
                html_link: None,
                my_response: Some(CalendarResponse::NeedsAction),
                uid: Some("uid".into()),
                sequence: Some(1),
                organizer: Some("organizer@example.test".into()),
                cancelled: None,
                revision: 1,
                updated_at: 1,
                work_session: None,
            });
        });
        rt.frame(0.0);
        let key = "rsvp-Accepted-google-event";
        let (x, y) = rt.find(key).expect("direct Google RSVP control");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::GoogleEventRsvp {
                account_id: id,
                event_id,
                response: CalendarResponse::Accepted,
                reconcile: false,
                ..
            } if id == &account && event_id == "google-event"
        )));
    }

    #[test]
    fn contacts_import_preview_renders_and_queues_revisioned_apply() {
        let mut rt = runtime_for(WorkView::Contacts);
        rt.update(|state, _| {
            let account_id = state.accounts[0].id.clone();
            state.contacts.push(emc2_core::SavedContact {
                kind: emc2_core::SavedContactKind::Saved,
                id: "contact-existing".into(),
                account_id: account_id.clone(),
                name: "Old Name".into(),
                email: "ada@example.com".into(),
                updated_at: 1,
            });
            let content = "Name,Email\nAda Example,ada@example.com\nNew Person,new@example.com\n";
            let preview = emc2_core::preview_contact_import(
                content,
                emc2_core::ContactImportFormat::Csv,
                &account_id,
                &state.contacts,
                false,
            )
            .expect("synthetic contact preview");
            state.contact_import.visible = true;
            state.contact_import.account_id = account_id;
            state.contact_import.format = Some(emc2_core::ContactImportFormat::Csv);
            state.contact_import.content = content.into();
            state.contact_import.preview = Some(preview);
        });
        rt.frame(0.0);
        for key in [
            "contacts-import-panel",
            "contacts-import-provider-select-trigger",
            "contacts-import-account-select-trigger",
            "choose-contact-file-button",
            "contacts-import-preview",
            "contacts-import-update-names",
            "apply-contact-import-button",
            "cancel-contact-import-button",
        ] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
        let (x, y) = rt
            .find("contacts-import-update-names")
            .expect("update checkbox");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.contact_import.update_names);
        let (x, y) = rt
            .find("apply-contact-import-button")
            .expect("apply button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.contact_import.pending);
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::ApplyContactImport {
                format: emc2_core::ContactImportFormat::Csv,
                update_names: true,
                revision,
                content,
                ..
            } if revision.len() == 64 && content.contains("new@example.com")
        )));
    }

    #[test]
    fn contacts_import_provider_dropdown_uses_original_sources() {
        let mut rt = runtime_for(WorkView::Contacts);
        rt.update(|state, _| state.contact_import.visible = true);
        rt.frame(0.0);
        let (x, y) = rt
            .find("contacts-import-provider-select-trigger")
            .expect("provider select");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.find("contacts-import-provider-select-content").is_some());
    }

    #[test]
    fn agent_review_renders_exact_payloads_and_review_controls() {
        let mut rt = runtime_for(WorkView::AgentReview);
        landmarks(
            &mut rt,
            &[
                "workspace-agent-review",
                "agent-review-guidance",
                "proposal-prop-1",
                "approve-proposal-prop-1",
                "reject-proposal-prop-1",
                "digest",
                "approval-assessment",
                "blocker-PermissionMissing",
            ],
        );
    }

    #[test]
    fn contacts_renders_saved_recent_search_import_and_compose() {
        let mut rt = runtime_for(WorkView::Contacts);
        landmarks(
            &mut rt,
            &[
                "workspace-contacts",
                "contacts-search",
                "contacts-import-toggle",
                "contacts-import-panel-hidden",
                "saved-contacts-section",
                "recent-recipients-section",
                "compose-contact-ct-1",
            ],
        );
        let (x, y) = rt.find("contacts-import-toggle").expect("import toggle");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        for key in [
            "contacts-import-panel",
            "choose-contact-file-button",
            "contacts-import-provider-select-trigger",
            "contacts-import-account-select-trigger",
        ] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
    }

    #[test]
    fn contacts_add_edit_delete_and_recent_removal_queue_commands() {
        let mut rt = runtime_for(WorkView::Contacts);
        rt.frame(0.0);
        assert!(rt.find("add-contact-button").is_some());
        let (x, y) = rt.find("add-contact-button").expect("add contact");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.find("contact-edit-form").is_some());
        rt.update(|state, _| {
            let edit = state.contact_edit.as_mut().expect("contact edit");
            edit.name.replace_text("New Person");
            edit.email.replace_text("new@example.com");
        });
        rt.frame(0.0);
        let (x, y) = rt.find("save-contact-button").expect("save contact");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::CreateContact { name, email, .. }
                if name == "New Person" && email == "new@example.com"
        )));

        rt.update(|state, _| state.pending_commands.clear());
        rt.frame(0.0);
        let (x, y) = rt.find("edit-contact-ct-1").expect("edit contact");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.find("contact-edit-form").is_some());
        rt.update(|state, _| {
            state
                .contact_edit
                .as_mut()
                .expect("contact edit")
                .name
                .replace_text("Renamed Person");
        });
        rt.frame(0.0);
        let (x, y) = rt.find("save-contact-button").expect("save contact");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SaveContact(contact)
                if contact.id == "ct-1" && contact.name == "Renamed Person"
        )));

        rt.update(|state, _| state.pending_commands.clear());
        rt.frame(0.0);
        let (x, y) = rt.find("delete-contact-ct-1").expect("delete contact");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(matches!(
            rt.state.dialog,
            Some(crate::state::DialogKind::DeleteContact(ref id)) if id == "ct-1"
        ));
        rt.update(|state, _| state.dialog = None);
        rt.frame(0.0);
        let recipient = rt.state.recent_recipients[0].id.clone();
        rt.wheel(550.0, 500.0, -500.0);
        rt.frame(1.0 / 60.0);
        let key = format!("remove-recent-{recipient}");
        let (x, y) = rt.find(&key).expect("remove recent");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::DeleteRecentRecipient(id) if id == &recipient
        )));
    }

    #[test]
    fn workspace_root_keys_are_stable_for_all_views() {
        for (view, key) in [
            (WorkView::Today, "workspace-today"),
            (WorkView::Projects, "workspace-projects"),
            (WorkView::Calendar, "workspace-calendar"),
            (WorkView::AgentReview, "workspace-agent-review"),
            (WorkView::Contacts, "workspace-contacts"),
        ] {
            let mut rt = runtime_for(view);
            rt.frame(0.0);
            assert!(rt.find(key).is_some(), "missing {key}");
        }
    }
}
