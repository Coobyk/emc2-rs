use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rune::{El, FileDialogOptions, TextStyle, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{card, plain_row, setting_row, settings_details_summary, settings_ui, settings_ui_mut};
use crate::state::{AppState, BackendCommand, BackupPreviewState, SettingsScopeSection};
use crate::theme::Emc2Theme;

const BACKUP_PASSPHRASE_MIN: usize = 12;
pub(crate) const BACKUP_PASSPHRASE_MAX: usize = 1024;
const BACKUP_FILE_EXTENSION: &str = "emc2backup";
const BACKUP_FILE_NAME: &str = "emc2-backup.emc2backup";

pub(crate) fn validate_backup_passphrase(
    passphrase: &str,
    confirmation: Option<&str>,
) -> Result<(), String> {
    let len = passphrase.len();
    if !(BACKUP_PASSPHRASE_MIN..=BACKUP_PASSPHRASE_MAX).contains(&len) {
        return Err(format!(
            "Use a passphrase of {BACKUP_PASSPHRASE_MIN} to {BACKUP_PASSPHRASE_MAX} bytes of UTF-8."
        ));
    }
    if let Some(confirmation) = confirmation
        && passphrase != confirmation
    {
        return Err("The passphrase confirmation does not match.".into());
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum FeedbackTone {
    Neutral,
    Valid,
    Invalid,
}

fn feedback_row(
    key: &'static str,
    theme: &Emc2Theme,
    message: impl Into<String>,
    tone: FeedbackTone,
) -> El {
    let color = match tone {
        FeedbackTone::Neutral => theme.text_secondary,
        FeedbackTone::Valid => theme.success,
        FeedbackTone::Invalid => theme.danger,
    };
    row().key(key).w_full().min_h(28.0).center_y().child(
        text(message)
            .font(TextStyle::new(11.5, 550.0).lh(15.0))
            .color(color)
            .wrap(),
    )
}

fn reveal_button(kit: &Kit, key: &'static str, revealed: bool) -> El {
    Button::new(if revealed { "Hide" } else { "Reveal" })
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(|_: &mut AppState| {
            settings_ui_mut(|ui| ui.backup.reveal_passphrase = !ui.backup.reveal_passphrase);
        })
        .build(kit)
        .key(key)
}

fn backup_status_banner(state: &AppState, theme: &Emc2Theme) -> Option<El> {
    let (key, message, fill, ink) = if state.backup_busy {
        (
            "backup-status-busy",
            "Backup operation in progress…".to_string(),
            theme.warning_soft,
            theme.warning,
        )
    } else if let Some(error) = &state.backup_error {
        (
            "backup-status-error",
            error.clone(),
            theme.danger_soft,
            theme.danger,
        )
    } else if let Some(notice) = &state.backup_notice {
        (
            "backup-status-notice",
            notice.clone(),
            theme.success_soft,
            theme.success,
        )
    } else {
        return None;
    };
    Some(
        col()
            .key(key)
            .w_full()
            .max_w(780.0)
            .padding(8.0)
            .radius(8.0)
            .fill(fill)
            .child(
                text(message)
                    .font(TextStyle::new(11.5, 550.0).lh(15.0))
                    .color(ink)
                    .wrap(),
            ),
    )
}

fn queue_backup_export(state: &mut AppState, passphrase: String, path: PathBuf) {
    if state.perform_scoped(
        crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Backup),
        BackendCommand::ExportBackup { passphrase, path },
    ) {
        state.backup_busy = true;
        state.backup_notice = None;
        state.backup_error = None;
    }
}

fn start_backup_export(state: &mut AppState, tx: &mut rune::Tx) {
    let passphrase = state.backup_export_passphrase.text.clone();
    let confirmation = state.backup_export_confirm.text.clone();
    if validate_backup_passphrase(&passphrase, Some(&confirmation)).is_err() {
        return;
    }
    let options = FileDialogOptions {
        title: "Export encrypted backup".into(),
        file_name: Some(BACKUP_FILE_NAME.into()),
        ..Default::default()
    }
    .filter("Emc² encrypted backup", &[BACKUP_FILE_EXTENSION]);
    tx.save_file::<AppState>(options, move |state, result, _| match result {
        Ok(Some(path)) => queue_backup_export(state, passphrase, path),
        Ok(None) => {}
        Err(error) => {
            state.backup_error = Some(format!("Could not open the backup save dialog: {error}"));
        }
    });
    state.backup_export_passphrase.replace_text("");
    state.backup_export_confirm.replace_text("");
}

fn choose_backup_file(_: &mut AppState, tx: &mut rune::Tx) {
    let options = FileDialogOptions {
        title: "Choose encrypted backup".into(),
        ..Default::default()
    }
    .filter(
        "Emc² encrypted backup",
        &[BACKUP_FILE_EXTENSION, "emc2-backup"],
    );
    tx.open_files(options, |state: &mut AppState, result, _| match result {
        Ok(Some(paths)) => {
            if let Some(path) = paths.first() {
                settings_ui_mut(|ui| ui.backup.import_path = Some(path.clone()));
                state.backup_preview = None;
                state.backup_error = None;
            }
        }
        Ok(None) => {}
        Err(error) => {
            state.backup_error = Some(format!("Could not open the backup file dialog: {error}"));
        }
    });
}

fn preview_command(passphrase: &str, path: Option<&Path>) -> Result<BackendCommand, String> {
    let path = path.ok_or_else(|| "Choose a backup file before previewing.".to_string())?;
    validate_backup_passphrase(passphrase, None)?;
    Ok(BackendCommand::PreviewBackup {
        passphrase: passphrase.to_string(),
        path: path.to_path_buf(),
    })
}

fn import_command(
    passphrase: &str,
    path: Option<&Path>,
    preview: Option<&BackupPreviewState>,
) -> Result<BackendCommand, String> {
    let path = path.ok_or_else(|| "Choose a backup file before importing.".to_string())?;
    let preview = preview.ok_or_else(|| "Preview the backup before importing.".to_string())?;
    validate_backup_passphrase(passphrase, None)?;
    Ok(BackendCommand::ImportBackup {
        passphrase: passphrase.to_string(),
        path: path.to_path_buf(),
        token: preview.token.clone(),
        expected_sha256: preview.digest.clone(),
    })
}

fn selected_import_path() -> Option<PathBuf> {
    settings_ui(|ui| ui.backup.import_path.clone())
}

fn queue_backup_preview(state: &mut AppState) {
    let path = selected_import_path();
    match preview_command(&state.backup_import_passphrase.text, path.as_deref()) {
        Ok(command) => {
            if state.perform_scoped(
                crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Backup),
                command,
            ) {
                state.backup_busy = true;
                state.backup_notice = None;
                state.backup_error = None;
                state.backup_preview = None;
            }
        }
        Err(error) => state.backup_error = Some(error),
    }
}

fn confirm_backup_import(state: &mut AppState) {
    let path = selected_import_path();
    match import_command(
        &state.backup_import_passphrase.text,
        path.as_deref(),
        state.backup_preview.as_ref(),
    ) {
        Ok(command) => {
            if state.perform_scoped(
                crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Backup),
                command,
            ) {
                state.backup_busy = true;
                state.backup_notice = None;
                state.backup_error = None;
                state.backup_import_passphrase.replace_text("");
                state.backup_preview = None;
            }
        }
        Err(error) => state.backup_error = Some(error),
    }
}

fn cancel_backup_preview(state: &mut AppState) {
    state.backup_preview = None;
    state.backup_notice = None;
}

fn format_count_map(counts: &BTreeMap<String, usize>) -> String {
    let parts = counts
        .iter()
        .filter(|(_, count)| **count > 0)
        .map(|(kind, count)| format!("{kind}: {count}"))
        .collect::<Vec<_>>();
    if parts.is_empty() {
        "none".into()
    } else {
        parts.join(" · ")
    }
}

fn short_digest(digest: &str) -> String {
    digest.chars().take(12).collect()
}

fn backup_preview_summary(
    preview: &BackupPreviewState,
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    col()
        .key("backup-preview-summary")
        .w_full()
        .padding(10.0)
        .gap(6.0)
        .radius(8.0)
        .fill(theme.veil)
        .border(1.0, theme.line)
        .child(
            text("Restore preview")
                .font(TextStyle::new(12.0, 600.0).lh(15.0))
                .color(theme.text),
        )
        .child(plain_row(
            "backup-preview-created-row",
            theme,
            "Created",
            preview.created_at.clone(),
        ))
        .child(plain_row(
            "backup-preview-version-row",
            theme,
            "App version",
            preview.app_version.clone(),
        ))
        .child(plain_row(
            "backup-preview-added-row",
            theme,
            "Added counts",
            format_count_map(&preview.added),
        ))
        .child(plain_row(
            "backup-preview-skipped-row",
            theme,
            "Skipped counts",
            format_count_map(&preview.skipped),
        ))
        .child(plain_row(
            "backup-preview-missing-accounts-row",
            theme,
            "Missing accounts",
            preview.missing_accounts.to_string(),
        ))
        .child(plain_row(
            "backup-preview-sha256-row",
            theme,
            "SHA-256",
            format!("{}…", short_digest(&preview.digest)),
        ))
        .child(
            row()
                .key("backup-preview-actions")
                .center_y()
                .gap(8.0)
                .child(
                    Button::new(if state.backup_busy {
                        "Importing…"
                    } else {
                        "Confirm & Import"
                    })
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .disabled(
                        state.backup_busy
                            || state.settings_scope_busy(SettingsScopeSection::Backup),
                    )
                    .on_press(confirm_backup_import)
                    .build(kit)
                    .key("confirm-import-backup-button"),
                )
                .child(
                    Button::new("Cancel preview")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .disabled(
                            state.backup_busy
                                || state.settings_scope_busy(SettingsScopeSection::Backup),
                        )
                        .on_press(cancel_backup_preview)
                        .build(kit)
                        .key("cancel-backup-preview-button"),
                ),
        )
}

fn export_card(state: &AppState, theme: &Emc2Theme, kit: &Kit, revealed: bool) -> El {
    let export_validation = validate_backup_passphrase(
        &state.backup_export_passphrase.text,
        Some(&state.backup_export_confirm.text),
    );
    let export_touched = !state.backup_export_passphrase.text.is_empty()
        || !state.backup_export_confirm.text.is_empty();
    let (export_feedback, export_tone) = if export_validation.is_ok() {
        (
            "Passphrase confirmed; ready to export.".to_string(),
            FeedbackTone::Valid,
        )
    } else if export_touched {
        (
            export_validation.clone().unwrap_err(),
            FeedbackTone::Invalid,
        )
    } else {
        (
            "Enter and confirm a passphrase before exporting.".to_string(),
            FeedbackTone::Neutral,
        )
    };
    let export_input = TextInput::new(&state.backup_export_passphrase)
        .placeholder("Export passphrase…")
        .label("Backup export passphrase")
        .description("12 to 1024 bytes of UTF-8")
        .width(Some(250.0))
        .secure()
        .revealed(revealed)
        .invalid(export_touched && export_validation.is_err())
        .on_edit(|s: &mut AppState| &mut s.backup_export_passphrase);
    let confirm_input = TextInput::new(&state.backup_export_confirm)
        .placeholder("Confirm passphrase…")
        .label("Confirm backup export passphrase")
        .description("Must exactly match the export passphrase")
        .width(Some(250.0))
        .secure()
        .revealed(revealed)
        .invalid(export_touched && export_validation.is_err())
        .on_edit(|s: &mut AppState| &mut s.backup_export_confirm);

    card(
        "backup-export-card",
        theme,
        "Export encrypted backup",
        "The backup is encrypted with this user-chosen passphrase, never the database or store key.",
        vec![
            plain_row(
                "backup-passphrase-rule-row",
                theme,
                "Passphrase rule",
                format!("{BACKUP_PASSPHRASE_MIN}–{BACKUP_PASSPHRASE_MAX} bytes of UTF-8"),
            ),
            plain_row(
                "backup-file-rule-row",
                theme,
                "File flow",
                "User-chosen save location; backups limited to 128 MiB",
            ),
            setting_row(
                "backup-export-passphrase-row",
                theme,
                "Export passphrase",
                "Use a unique passphrase. It is required again for preview and restore.",
                row()
                    .key("backup-export-passphrase-controls")
                    .center_y()
                    .gap(8.0)
                    .child(
                        export_input
                            .build(kit)
                            .key("backup-export-passphrase-input"),
                    )
                    .child(reveal_button(kit, "backup-export-reveal-button", revealed)),
            ),
            setting_row(
                "backup-export-confirm-row",
                theme,
                "Confirm passphrase",
                "Confirmation prevents exporting with a typing mistake.",
                confirm_input.build(kit).key("backup-export-confirm-input"),
            ),
            feedback_row(
                "backup-export-validation",
                theme,
                export_feedback,
                export_tone,
            ),
            setting_row(
                "export-backup-row",
                theme,
                "Workspace backup",
                "Choose where the encrypted backup file is written. Existing files are never overwritten.",
                Button::new(if state.backup_busy {
                    "Exporting…"
                } else {
                    "Export encrypted backup"
                })
                .variant(ButtonVariant::Submit)
                .control_size(ControlSize::Small)
                .disabled(
                    state.backup_busy
                        || state.settings_scope_busy(SettingsScopeSection::Backup)
                        || export_validation.is_err(),
                )
                .on_press_tx(start_backup_export)
                .build(kit)
                .key("export-backup-button"),
            ),
        ],
    )
}

fn import_card(state: &AppState, theme: &Emc2Theme, kit: &Kit, revealed: bool) -> El {
    let import_path = selected_import_path();
    let import_validation =
        preview_command(&state.backup_import_passphrase.text, import_path.as_deref());
    let import_touched = import_path.is_some() || !state.backup_import_passphrase.text.is_empty();
    let (import_feedback, import_tone) = if import_validation.is_ok() {
        (
            "Ready to preview this backup.".to_string(),
            FeedbackTone::Valid,
        )
    } else if import_touched {
        (
            import_validation.clone().unwrap_err(),
            FeedbackTone::Invalid,
        )
    } else {
        (
            "Choose a backup file and enter its passphrase.".to_string(),
            FeedbackTone::Neutral,
        )
    };
    let import_input = TextInput::new(&state.backup_import_passphrase)
        .placeholder("Backup passphrase…")
        .label("Backup import passphrase")
        .description("The passphrase chosen when this backup was exported")
        .width(Some(250.0))
        .secure()
        .revealed(revealed)
        .invalid(import_touched && import_validation.is_err())
        .on_edit(|s: &mut AppState| &mut s.backup_import_passphrase);
    let chosen_path = import_path
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "No backup file chosen".to_string());

    let mut rows = vec![
        setting_row(
            "backup-import-file-row",
            theme,
            "Backup file",
            "Choose an encrypted .emc2backup file. Preview reads it without writing to the profile.",
            col()
                .key("backup-import-file-controls")
                .gap(4.0)
                .child(
                    Button::new("Choose backup file")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .disabled(
                            state.backup_busy
                                || state.settings_scope_busy(SettingsScopeSection::Backup),
                        )
                        .on_press_tx(choose_backup_file)
                        .build(kit)
                        .key("choose-backup-file-button"),
                )
                .child(
                    text(chosen_path)
                        .font(TextStyle::new(11.0, 450.0).lh(14.0).mono())
                        .color(theme.text_secondary)
                        .wrap(),
                ),
        ),
        setting_row(
            "backup-import-passphrase-row",
            theme,
            "Import passphrase",
            "The passphrase stays local and is cleared when import is confirmed.",
            row()
                .key("backup-import-passphrase-controls")
                .center_y()
                .gap(8.0)
                .child(
                    import_input
                        .build(kit)
                        .key("backup-import-passphrase-input"),
                )
                .child(reveal_button(kit, "backup-import-reveal-button", revealed)),
        ),
        feedback_row(
            "backup-import-validation",
            theme,
            import_feedback,
            import_tone,
        ),
        setting_row(
            "backup-preview-row",
            theme,
            "Preview before restore",
            "Decrypts and validates counts, missing accounts and the file checksum before any merge.",
            Button::new(if state.backup_busy {
                "Working…"
            } else {
                "Preview backup"
            })
            .variant(ButtonVariant::Submit)
            .control_size(ControlSize::Small)
            .disabled(
                state.backup_busy
                    || state.settings_scope_busy(SettingsScopeSection::Backup)
                    || import_validation.is_err(),
            )
            .on_press(queue_backup_preview)
            .build(kit)
            .key("preview-backup-button"),
        ),
    ];
    if let Some(preview) = &state.backup_preview {
        rows.push(backup_preview_summary(preview, state, theme, kit));
    }

    card(
        "backup-import-card",
        theme,
        "Import encrypted backup",
        "Preview first, then confirm the token-bound merge. Import never deletes local records or contacts a provider.",
        rows,
    )
}

pub(crate) fn backup_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let revealed = settings_ui(|ui| ui.backup.reveal_passphrase);
    let contents_open = settings_ui(|ui| ui.backup_details_open);
    let mut section = col()
        .key("settings-backup-details")
        .w_full()
        .gap(14.0)
        .child(settings_details_summary(
            "backup-contents-summary",
            "Backup contents",
            contents_open,
            theme,
            |_: &mut AppState| {
                settings_ui_mut(|ui| ui.backup_details_open = !ui.backup_details_open);
            },
        ))
        .child(export_card(state, theme, kit, revealed))
        .child(import_card(state, theme, kit, revealed));
    if contents_open {
        section = section.child(card(
            "backup-exclusions-card",
            theme,
            "Backup contents",
            "",
            vec![
                plain_row(
                    "backup-included-workspace-row",
                    theme,
                    "Included",
                    "Commitments, projects, decisions, Teach rules, drafts, templates, signatures, proposals and local mail state",
                ),
                plain_row(
                    "backup-excluded-secrets-row",
                    theme,
                    "Excluded",
                    "Credentials, OAuth tokens, agent/provider keys and MCP secrets",
                ),
                plain_row(
                    "backup-excluded-bodies-row",
                    theme,
                    "Cached provider bodies",
                    "Excluded unless explicitly re-fetched after restore",
                ),
                plain_row(
                    "backup-restore-requirement-row",
                    theme,
                    "Restore requirement",
                    "Matching connected accounts; missing accounts block merge",
                ),
            ],
        ));
    }
    if let Some(status) = backup_status_banner(state, theme) {
        section = section.child(status);
    }
    section
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview() -> BackupPreviewState {
        BackupPreviewState {
            token: "preview-token".into(),
            digest: "0123456789abcdef".into(),
            expires_at: 0,
            created_at: "2026-01-02T03:04:05Z".into(),
            app_version: "0.3.0".into(),
            added: BTreeMap::from([("rule".to_string(), 2), ("draft".to_string(), 0)]),
            skipped: BTreeMap::from([("project".to_string(), 1)]),
            missing_accounts: 0,
        }
    }

    #[test]
    fn passphrase_validation_uses_utf8_byte_length() {
        assert!(validate_backup_passphrase("aaaaaaaaaaa", None).is_err());
        assert!(validate_backup_passphrase("aaaaaaaaaaaa", None).is_ok());
        assert!(validate_backup_passphrase(&"a".repeat(1024), None).is_ok());
        assert!(validate_backup_passphrase(&"a".repeat(1025), None).is_err());
        assert!(validate_backup_passphrase(&"é".repeat(6), Some(&"é".repeat(6))).is_ok());
        assert!(validate_backup_passphrase(&"é".repeat(513), None).is_err());
    }

    #[test]
    fn passphrase_validation_requires_matching_confirmation() {
        assert!(
            validate_backup_passphrase("a-valid-passphrase", Some("different-passphrase")).is_err()
        );
        assert!(
            validate_backup_passphrase("a-valid-passphrase", Some("a-valid-passphrase")).is_ok()
        );
    }

    #[test]
    fn count_summary_omits_zero_counts() {
        let counts = BTreeMap::from([
            ("draft".to_string(), 0),
            ("rule".to_string(), 2),
            ("project".to_string(), 1),
        ]);
        assert_eq!(format_count_map(&counts), "project: 1 · rule: 2");
        assert_eq!(format_count_map(&BTreeMap::new()), "none");
    }

    #[test]
    fn preview_command_requires_file_and_valid_passphrase() {
        assert!(preview_command("a-valid-passphrase", None).is_err());
        assert!(preview_command("short", Some(Path::new("backup.emc2backup"))).is_err());
        let command = preview_command("a-valid-passphrase", Some(Path::new("backup.emc2backup")))
            .expect("valid preview command");
        assert!(matches!(
            command,
            BackendCommand::PreviewBackup { ref passphrase, ref path }
                if passphrase == "a-valid-passphrase" && path == Path::new("backup.emc2backup")
        ));
    }

    #[test]
    fn confirm_import_queues_command_and_clears_secret_and_preview() {
        settings_ui_mut(|ui| ui.backup.import_path = Some(PathBuf::from("backup.emc2backup")));
        let mut state = AppState::demo();
        state
            .backup_import_passphrase
            .replace_text("a-valid-passphrase");
        state.backup_preview = Some(preview());
        confirm_backup_import(&mut state);
        assert!(state.backup_busy);
        assert_eq!(state.backup_import_passphrase.text, "");
        assert!(state.backup_preview.is_none());
        assert!(state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::ImportBackup { passphrase, path, token, expected_sha256 }
                if passphrase == "a-valid-passphrase"
                    && path == Path::new("backup.emc2backup")
                    && token == "preview-token"
                    && expected_sha256 == "0123456789abcdef"
        )));
        settings_ui_mut(|ui| ui.backup.import_path = None);
    }

    #[test]
    fn queue_export_marks_busy_and_carries_passphrase_and_path() {
        let mut state = AppState::demo();
        queue_backup_export(
            &mut state,
            "a-valid-passphrase".into(),
            PathBuf::from("backup.emc2backup"),
        );
        assert!(state.backup_busy);
        assert!(state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::ExportBackup { passphrase, path }
                if passphrase == "a-valid-passphrase" && path == Path::new("backup.emc2backup")
        )));
    }
}
