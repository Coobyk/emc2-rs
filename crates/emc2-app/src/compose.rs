use chrono::{TimeZone, Utc};
use emc2_core::{Draft, OutboxState};
use rune::{Color, El, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, State, TextArea,
    TextInput,
};

use crate::icons;
use crate::state::{AppState, BackendCommand, ComposeMode, ComposeState};
use crate::theme::{Emc2Theme, FOOTER_HEIGHT, RADIUS_CONTROL, RADIUS_PANE, RADIUS_PRIMARY};

fn title_for(mode: ComposeMode) -> &'static str {
    match mode {
        ComposeMode::New => "New message",
        ComposeMode::Reply | ComposeMode::ReplyAll => "Reply",
        ComposeMode::Forward => "Forward",
    }
}

fn mark_unsaved(s: &mut AppState) {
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
                .on_press(|s: &mut AppState| s.send_current_compose(None))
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
            move |s: &mut AppState| s.send_current_compose(Some(tomorrow_8)),
        ))
        .child(text_button(
            "+2 hours",
            "compose-send-plus-two",
            kit,
            ButtonVariant::Outline,
            move |s: &mut AppState| s.send_current_compose(Some(plus_two_hours)),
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
        .on_press(|s: &mut AppState| {
            if s.accounts.len() < 2 {
                return;
            }
            let Some(compose) = &mut s.compose else {
                return;
            };
            let current = s
                .accounts
                .iter()
                .position(|account| account.id == compose.account_id)
                .unwrap_or(0);
            compose.account_id = s.accounts[(current + 1) % s.accounts.len()].id.clone();
            compose.save_status = "Unsaved changes".into();
        })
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
                        move |s: &mut AppState| s.apply_template(&id),
                    )
                })),
        );
    }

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

    col()
        .key("composer-panel")
        .w(if compose.expanded { 720.0 } else { 520.0 })
        .h(if compose.expanded { 700.0 } else { 560.0 })
        .max_w(720.0)
        .max_h(700.0)
        .radius(RADIUS_PANE)
        .fill(theme.surface)
        .border(1.0, theme.control_border)
        .shadow(
            12.0,
            32.0,
            Color::BLACK.alpha(if theme.is_dark { 0.42 } else { 0.18 }),
        )
        .clip_rounded(RADIUS_PANE)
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
                            .on_press(|s: &mut AppState| s.send_current_compose(None))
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
                        move |s: &mut AppState| s.send_current_compose(Some(tomorrow_8)),
                    ))
                    .child(text_button(
                        "+2 hours",
                        "inline-send-plus-two",
                        kit,
                        ButtonVariant::Outline,
                        move |s: &mut AppState| s.send_current_compose(Some(plus_two_hours)),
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

    let drafts: Vec<&Draft> = state
        .drafts
        .iter()
        .filter(|draft| {
            state
                .account_filter
                .as_ref()
                .is_none_or(|account| *account == draft.account_id)
        })
        .collect();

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
                ),
        )
        .child(text_button(
            "Resume",
            format!("draft-resume-{resume_id}"),
            kit,
            ButtonVariant::Outline,
            move |s: &mut AppState| {
                if let Some(draft) = s.drafts.iter().find(|draft| draft.id == draft_id).cloned() {
                    s.compose = Some(ComposeState::from_draft(&draft));
                }
            },
        ))
        .child(text_button(
            "Delete",
            format!("draft-delete-{delete_id}"),
            kit,
            ButtonVariant::GhostMuted,
            move |s: &mut AppState| {
                s.drafts.retain(|draft| draft.id != delete_id);
                s.pending_commands
                    .push(BackendCommand::DeleteDraft(delete_id.clone()));
            },
        ))
        .on_press(move |s: &mut AppState| {
            if let Some(draft) = s.drafts.iter().find(|draft| draft.id == resume_id).cloned() {
                s.compose = Some(ComposeState::from_draft(&draft));
            }
        })
}

pub fn view_scheduled_page(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let entries: Vec<&emc2_core::OutboxStatus> = state
        .outbox
        .iter()
        .filter(|entry| {
            entry.state != OutboxState::Sent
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
            .on_press(move |s: &mut AppState| {
                let Some(position) = s.outbox.iter().position(|item| item.id == edit_id) else {
                    return;
                };
                let source_id = s.outbox[position].source_draft_id.clone();
                let Some(draft) = s.drafts.iter().find(|draft| draft.id == source_id).cloned()
                else {
                    return;
                };
                s.outbox.remove(position);
                s.pending_commands
                    .push(BackendCommand::CancelOutbox(edit_id.clone()));
                s.compose = Some(ComposeState::from_draft(&draft));
            })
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
                    move |s: &mut AppState| {
                        s.outbox.retain(|item| item.id != cancel_id);
                        s.pending_commands
                            .push(BackendCommand::CancelOutbox(cancel_id.clone()));
                    },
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
        let draft_id = state.drafts[0].id.clone();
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
            assert!(!state.outbox.iter().any(|entry| entry.id == outbox_id));
            assert!(state.compose.as_ref().is_some_and(
                |compose| compose.draft_id.as_deref() == Some(source_draft_id.as_str())
            ));
        });
    }
}
