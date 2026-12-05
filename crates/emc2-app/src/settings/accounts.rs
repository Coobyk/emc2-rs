use emc2_core::provider_name;
use rune::{El, col, el, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{
    card, description_text, integration_note, label_text, provider_badge, setting_row, settings_ui,
    settings_ui_mut,
};
use crate::state::{AppState, BackendCommand, DialogKind};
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

fn sync_label(account: &emc2_core::Account) -> String {
    if let Some(error) = &account.error {
        return format!("Error: {error}");
    }
    if let Some(failure) = &account.sync_failure {
        return format!("Sync failure: {}", failure.code);
    }
    if let Some(warning) = &account.sync_warning {
        return format!("Sync warning: {}", warning.code);
    }
    match account.sync_status {
        Some(emc2_core::SyncStatus::Queued) => "Sync queued".into(),
        Some(emc2_core::SyncStatus::Running) => "Syncing".into(),
        None => "Up to date".into(),
    }
}

fn account_display_name(state: &AppState, account: &emc2_core::Account) -> String {
    let raw = account.name.as_deref().unwrap_or(account.email.as_str());
    state.display_text(raw, None)
}
fn account_row(state: &AppState, theme: &Emc2Theme, kit: &Kit, account: &emc2_core::Account) -> El {
    let id = account.id.clone();
    let rename_id = id.clone();
    let save_id = id.clone();
    let cancel_id = id.clone();
    let confirm_id = id.clone();
    let remove_id = id.clone();
    let retry_id = id.clone();
    let retryable =
        account.error.is_some() || account.sync_failure.is_some() || account.sync_warning.is_some();
    let renaming = settings_ui(|ui| ui.renaming_account.as_deref() == Some(id.as_str()));
    let confirming = settings_ui(|ui| ui.disconnect_confirm.as_deref() == Some(id.as_str()));
    let main = row()
        .key(format!("settings-account-{id}"))
        .label(account_display_name(state, account))
        .focusable(true)
        .keyboard_focus_only()
        .tab_index(-1)
        .w_full()
        .min_h(44.0)
        .center_y()
        .gap(12.0)
        .child(
            el().size(9.0, 9.0)
                .radius(5.0)
                .fill(theme.account_dots[0])
                .a11y_hidden(),
        )
        .child(provider_badge(provider_name(account.provider), theme))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(label_text(account_display_name(state, account), theme))
                .child(description_text(
                    format!(
                        "{} · {} · {}",
                        state.display_text(&account.email, None),
                        provider_name(account.provider),
                        sync_label(account)
                    ),
                    theme,
                )),
        )
        .child(
            Button::new(if renaming { "Editing" } else { "Rename" })
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(renaming)
                .on_press(move |s: &mut AppState| {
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
                })
                .build(kit)
                .key(format!("rename-account-{id}")),
        )
        .child(
            Button::new("Retry")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(!retryable)
                .help(if retryable {
                    "Queue synchronization for this account."
                } else {
                    "Retry is available when the account has an error or sync warning."
                })
                .on_press(move |s: &mut AppState| {
                    s.pending_commands
                        .push(BackendCommand::SyncAccount(retry_id.clone()));
                })
                .build(kit)
                .key(format!("retry-account-{id}")),
        )
        .child(
            Button::new(if confirming {
                "Confirming…"
            } else {
                "Disconnect"
            })
            .variant(ButtonVariant::Danger)
            .control_size(ControlSize::Small)
            .disabled(confirming)
            .on_press(move |_: &mut AppState| {
                settings_ui_mut(|ui| ui.disconnect_confirm = Some(confirm_id.clone()));
            })
            .build(kit)
            .key(format!("disconnect-account-{id}")),
        );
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

pub(crate) fn accounts_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut rows: Vec<El> = state
        .accounts
        .iter()
        .map(|account| account_row(state, theme, kit, account))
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
    rows.push(setting_row(
        "connect-account-row",
        theme,
        "Connect account",
        "Add Gmail, iCloud, Fastmail, Yahoo or custom IMAP.",
        Button::new("Connect account")
            .variant(ButtonVariant::Submit)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut AppState| {
                settings_ui_mut(|ui| ui.renaming_account = None);
                s.connect_form.name.replace_text("");
                s.dialog = Some(DialogKind::ConnectAccount);
            })
            .build(kit)
            .key("connect-account-button"),
    ));
    rows.push(integration_note(
        "accounts-backend-gap",
        theme,
        "Account-specific retry and encrypted rename persistence are wired through backend commands. Busy status and richer per-command failure/rollback signals remain backend contracts. Disconnect is confirmation-gated and does not optimistically remove the row before the backend accepts the command.",
    ));
    col()
        .key("settings-accounts")
        .w_full()
        .gap(14.0)
        .child(card(
            "accounts-card",
            theme,
            "Connected accounts",
            "Accounts are synced locally into encrypted storage.",
            rows,
        ))
}
