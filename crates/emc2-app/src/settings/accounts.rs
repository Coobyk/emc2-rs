use emc2_core::Provider;
use rune::{El, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{
    description_text, group_heading, integration_note, label_text, setting_row, settings_ui,
    settings_ui_mut,
};
use crate::state::{AppState, BackendCommand, ConnectAccountForm, DialogKind};
use crate::theme::Emc2Theme;

const ACCOUNT_NAME_MAX: usize = 80;

fn validate_account_name(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.chars().count() > ACCOUNT_NAME_MAX {
        Err("Account names are limited to 80 characters.".into())
    } else {
        Ok(value.to_string())
    }
}

fn account_action(
    key: String,
    label: &'static str,
    disabled: bool,
    theme: &Emc2Theme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .label(label)
        .ml(6.0)
        .center_y()
        .disabled(disabled)
        .focusable(!disabled)
        .child(
            text(label)
                .font(TextStyle::new(13.0 * theme.font_scale, 400.0).lh(17.0))
                .color(if disabled {
                    theme.text_faint
                } else {
                    theme.text_muted
                })
                .single_line(),
        )
        .on_press(on_press)
}

fn account_row(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    index: usize,
    account: &emc2_core::Account,
) -> El {
    let id = account.id.clone();
    let rename_id = id.clone();
    let save_id = id.clone();
    let cancel_id = id.clone();
    let confirm_id = id.clone();
    let remove_id = id.clone();
    let retry_id = id.clone();
    let renaming = settings_ui(|ui| ui.renaming_account.as_deref() == Some(id.as_str()));
    let confirming = settings_ui(|ui| ui.disconnect_confirm.as_deref() == Some(id.as_str()));
    let label = crate::shell::account_label(state, index, account);
    let status = crate::shell::account_status_copy(account);
    let attention =
        account.error.is_some() || account.sync_failure.is_some() || account.sync_warning.is_some();
    let main = row()
        .key(format!("settings-account-{id}"))
        .label(label.clone())
        .focusable(true)
        .keyboard_focus_only()
        .tab_index(-1)
        .w_full()
        .min_h(44.0)
        .py(12.0)
        .center_y()
        .gap(10.0)
        .child(crate::shell::provider_mark(account, 18.0, theme))
        .child(
            text(label)
                .font(TextStyle::new(13.0 * theme.font_scale, 500.0).lh(17.0))
                .color(theme.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(status)
                .font(TextStyle::new(12.0 * theme.font_scale, 400.0).lh(16.0))
                .color(if attention {
                    theme.danger
                } else {
                    theme.text_faint
                })
                .single_line(),
        )
        .child(account_action(
            format!("rename-account-{id}"),
            "Rename",
            renaming,
            theme,
            move |s: &mut AppState| {
                let current = s
                    .accounts
                    .iter()
                    .find(|item| item.id == rename_id)
                    .and_then(|item| item.name.clone())
                    .unwrap_or_else(|| {
                        s.accounts
                            .iter()
                            .find(|item| item.id == rename_id)
                            .map(|item| item.email.clone())
                            .unwrap_or_default()
                    });
                s.connect_form.name.replace_text(&current);
                s.connect_form.error = None;
                settings_ui_mut(|ui| ui.renaming_account = Some(rename_id.clone()));
            },
        ))
        .child(account_action(
            format!("retry-account-{id}"),
            "Retry connection",
            account.sync_status.is_some(),
            theme,
            move |s: &mut AppState| {
                s.pending_commands
                    .push(BackendCommand::SyncAccount(retry_id.clone()));
            },
        ))
        .child(account_action(
            format!("disconnect-account-{id}"),
            "Disconnect",
            confirming,
            theme,
            move |_: &mut AppState| {
                settings_ui_mut(|ui| ui.disconnect_confirm = Some(confirm_id.clone()));
            },
        ));
    let mut panel = col()
        .key(format!("account-panel-{id}"))
        .w_full()
        .gap(6.0)
        .child(main);
    if renaming {
        let rename_revealed = settings_ui(|ui| ui.rename_revealed);
        let rename_input = TextInput::new(&state.connect_form.name)
            .placeholder("Account display name…")
            .label("Account display name")
            .width(Some(240.0))
            .on_edit(|s: &mut AppState| &mut s.connect_form.name);
        let rename_input = if state.privacy_mode {
            rename_input.secure().revealed(rename_revealed)
        } else {
            rename_input
        };
        let mut rename_controls = row()
            .key("rename-controls")
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                rename_input
                    .build(kit)
                    .key(format!("rename-account-input-{id}")),
            );
        if state.privacy_mode {
            rename_controls = rename_controls.child(
                Button::new(if rename_revealed { "Hide" } else { "Reveal" })
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(move |_: &mut AppState| {
                        settings_ui_mut(|ui| ui.rename_revealed = !ui.rename_revealed);
                    })
                    .build(kit)
                    .key(format!("reveal-rename-account-{id}")),
            );
        }
        rename_controls = rename_controls
            .child(
                Button::new("Save rename")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .on_press(move |s: &mut AppState| {
                        match validate_account_name(&s.connect_form.name.text) {
                            Ok(value) => {
                                if let Some(item) =
                                    s.accounts.iter_mut().find(|item| item.id == save_id)
                                {
                                    item.name = if value.is_empty() {
                                        None
                                    } else {
                                        Some(value.clone())
                                    };
                                }
                                s.pending_commands.push(BackendCommand::RenameAccount {
                                    account_id: save_id.clone(),
                                    name: if value.is_empty() { None } else { Some(value) },
                                });
                                s.connect_form.name.replace_text("");
                                s.connect_form.error = None;
                                settings_ui_mut(|ui| {
                                    ui.renaming_account = None;
                                    ui.rename_revealed = false;
                                });
                            }
                            Err(error) => s.connect_form.error = Some(error),
                        }
                    })
                    .build(kit)
                    .key(format!("save-rename-account-{id}")),
            )
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(move |s: &mut AppState| {
                        let _ = cancel_id;
                        s.connect_form.name.replace_text("");
                        s.connect_form.error = None;
                        settings_ui_mut(|ui| {
                            ui.renaming_account = None;
                            ui.rename_revealed = false;
                        });
                    })
                    .build(kit)
                    .key(format!("cancel-rename-account-{id}")),
            );
        panel = panel.child(
            col()
                .key(format!("rename-account-editor-{id}"))
                .w_full()
                .padding(10.0)
                .gap(8.0)
                .radius(8.0)
                .fill(theme.surface)
                .border(1.0, theme.line)
                .child(rename_controls)
                .child(description_text(
                    if let Some(error) = &state.connect_form.error {
                        format!("{error} The saved account name is unchanged until validation succeeds.")
                    } else if state.privacy_mode {
                        "The existing name stays masked until Reveal is pressed. Saving queues the validated rename for encrypted persistence.".into()
                    } else {
                        "Rename validation is privacy-safe and saving queues the change for encrypted persistence.".into()
                    },
                    theme,
                )),
        );
    }
    if confirming {
        panel = panel.child(
            col()
                .key(format!("confirm-disconnect-account-{id}"))
                .w_full()
                .padding(10.0)
                .gap(8.0)
                .radius(8.0)
                .fill(theme.danger_soft)
                .border(1.0, theme.danger)
                .child(label_text("Disconnect this account?", theme))
                .child(description_text(
                    "This permanently deletes local drafts—including messages that may already have been sent—and removes the local cache for this account. The provider mailbox itself is not deleted.",
                    theme,
                ))
                .child(
                    row()
                        .key("disconnect-confirmation-actions")
                        .gap(8.0)
                        .child(
                            Button::new("Permanently disconnect")
                                .variant(ButtonVariant::Danger)
                                .control_size(ControlSize::Small)
                                .on_press(move |s: &mut AppState| {
                                    s.pending_commands.push(BackendCommand::RemoveAccount(remove_id.clone()));
                                    settings_ui_mut(|ui| ui.disconnect_confirm = None);
                                })
                                .build(kit)
                                .key(format!("confirm-remove-account-{id}")),
                        )
                        .child(
                            Button::new("Keep account")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Small)
                                .on_press(move |_: &mut AppState| {
                                    settings_ui_mut(|ui| ui.disconnect_confirm = None);
                                })
                                .build(kit)
                                .key(format!("cancel-remove-account-{id}")),
                        ),
                ),
        );
    }
    panel
}

fn provider_action(
    key: String,
    label: &'static str,
    disabled: bool,
    theme: &Emc2Theme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .label(label)
        .center_y()
        .disabled(disabled)
        .focusable(!disabled)
        .child(
            text(label)
                .font(TextStyle::new(13.0 * theme.font_scale, 400.0).lh(17.0))
                .color(if disabled {
                    theme.text_faint
                } else {
                    theme.link
                })
                .single_line(),
        )
        .on_press(on_press)
}

fn provider_choice_row(
    provider: Provider,
    title: &'static str,
    description: &'static str,
    action: &'static str,
    google: bool,
    busy: bool,
    theme: &Emc2Theme,
) -> El {
    row()
        .key(format!("provider-choice-{}", provider_name_key(provider)))
        .w_full()
        .min_h(44.0)
        .center_y()
        .child(crate::shell::provider_mark_for(provider, "", 20.0, theme).mr(12.0))
        .child(
            text(title)
                .font(TextStyle::new(13.0 * theme.font_scale, 500.0).lh(17.0))
                .color(theme.text)
                .w(130.0)
                .single_line(),
        )
        .child(
            text(description)
                .font(TextStyle::new(13.0 * theme.font_scale, 400.0).lh(17.0))
                .color(theme.text_faint)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(if google && busy {
            text("Wait for the current action")
                .font(TextStyle::new(13.0 * theme.font_scale, 400.0).lh(17.0))
                .color(theme.text_faint)
                .single_line()
        } else {
            provider_action(
                format!("connect-provider-{}", provider_name_key(provider)),
                action,
                busy,
                theme,
                move |s: &mut AppState| {
                    settings_ui_mut(|ui| ui.renaming_account = None);
                    s.connect_form = ConnectAccountForm {
                        provider,
                        form_visible: true,
                        ..ConnectAccountForm::default()
                    };
                    if provider == Provider::Imap {
                        s.connect_form.imap_port.replace_text("993");
                        s.connect_form.smtp_port.replace_text("465");
                    }
                    if google {
                        crate::dialogs::connect_account(s);
                    } else {
                        s.dialog = Some(DialogKind::ConnectAccount);
                    }
                },
            )
        })
}

fn provider_name_key(provider: Provider) -> &'static str {
    match provider {
        Provider::Gmail => "gmail",
        Provider::GmailImap => "gmail-imap",
        Provider::Icloud => "icloud",
        Provider::Fastmail => "fastmail",
        Provider::Yahoo => "yahoo",
        Provider::Imap => "imap",
    }
}

fn settings_group(key: &'static str, theme: &Emc2Theme, rows: Vec<El>) -> El {
    let mut group = col()
        .key(key)
        .w_full()
        .max_w(780.0)
        .px(14.0)
        .radius(10.0)
        .fill(crate::theme::mix_srgb(theme.text, theme.surface, 0.04))
        .border(1.0, theme.line);
    for (index, row_el) in rows.into_iter().enumerate() {
        if index > 0 {
            group = group.child(
                el().key(format!("{key}-separator-{index}"))
                    .h(1.0)
                    .w_full()
                    .fill(theme.line)
                    .a11y_hidden(),
            );
        }
        group = group.child(row_el);
    }
    group
}

pub(crate) fn accounts_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut rows: Vec<El> = state
        .accounts
        .iter()
        .enumerate()
        .map(|(index, account)| account_row(state, theme, kit, index, account))
        .collect();
    if state.accounts.is_empty() {
        rows.push(setting_row(
            "accounts-empty-row",
            theme,
            "No accounts connected",
            "Connect a provider account to sync mail into encrypted local storage.",
            el(),
        ));
    }
    let busy = state.connect_form.pending;
    let mut connect_rows = Vec::new();
    if state.google_configured {
        connect_rows.push(provider_choice_row(
            Provider::Gmail,
            "Gmail",
            "Gmail and Workspace",
            "Continue with Google",
            true,
            busy,
            theme,
        ));
    }
    for (provider, title, action) in [
        (Provider::GmailImap, "Gmail / Workspace", "Use app password"),
        (Provider::Icloud, "iCloud", "Connect"),
        (Provider::Fastmail, "Fastmail", "Connect"),
        (Provider::Yahoo, "Yahoo", "Connect"),
        (Provider::Imap, "Custom IMAP", "Connect"),
    ] {
        connect_rows.push(provider_choice_row(
            provider,
            title,
            if provider == Provider::Imap {
                "TLS IMAP and SMTP"
            } else {
                "Email and app password"
            },
            action,
            false,
            busy,
            theme,
        ));
    }
    col()
        .key("settings-accounts")
        .w_full()
        .gap(14.0)
        .child(group_heading("Connected", theme).key("accounts-connected-heading"))
        .child(settings_group("accounts-connected-group", theme, rows))
        .child(group_heading("Connect account", theme).key("accounts-connect-heading"))
        .child(settings_group("accounts-connect-group", theme, connect_rows))
        .child(integration_note(
            "accounts-backend-gap",
            theme,
            "Account-specific retry and encrypted rename persistence are wired through backend commands. Busy status and richer per-command failure/rollback signals remain backend contracts. Disconnect is confirmation-gated and does not optimistically remove the row before the backend accepts the command. The browser-style disconnect confirmation and exact wrapping behavior are still not fully mirrored.",
        ))
}
