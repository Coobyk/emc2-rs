use rune::{El, col};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::{card, integration_note, plain_row, setting_row};
use crate::state::AppState;
use crate::theme::Emc2Theme;

const BACKUP_PASSPHRASE_MIN: usize = 12;
pub(crate) const BACKUP_PASSPHRASE_MAX: usize = 1024;

#[allow(dead_code)]
pub(crate) fn validate_backup_passphrase(
    passphrase: &str,
    confirmation: Option<&str>,
) -> Result<(), String> {
    let len = passphrase.chars().count();
    if len < BACKUP_PASSPHRASE_MIN {
        return Err(format!("Use at least {BACKUP_PASSPHRASE_MIN} characters."));
    }
    if len > BACKUP_PASSPHRASE_MAX {
        return Err(format!("Use at most {BACKUP_PASSPHRASE_MAX} characters."));
    }
    if let Some(confirmation) = confirmation
        && passphrase != confirmation
    {
        return Err("The passphrase confirmation does not match.".into());
    }
    Ok(())
}

pub(crate) fn backup_section(_state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    col()
        .key("settings-backup")
        .w_full()
        .gap(14.0)
        .child(card(
            "backup-card",
            theme,
            "Encrypted backup",
            "Backups must use a user-chosen passphrase, never the database/store key.",
            vec![
                plain_row(
                    "backup-passphrase-rule-row",
                    theme,
                    "Passphrase rule",
                    format!("{BACKUP_PASSPHRASE_MIN}–{BACKUP_PASSPHRASE_MAX} characters, confirmed before export"),
                ),
                plain_row(
                    "backup-file-rule-row",
                    theme,
                    "File flow",
                    "User-chosen open/save location; backups limited to 128 MiB",
                ),
                plain_row(
                    "backup-preview-rule-row",
                    theme,
                    "Restore preview",
                    "Read-only counts, missing-account check and expiring token-bound merge",
                ),
                setting_row(
                    "export-backup-row",
                    theme,
                    "Workspace backup",
                    "Disabled because the current UI command cannot carry a user passphrase or chosen file location.",
                    Button::new("Unsafe backend contract")
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Small)
                        .disabled(true)
                        .build(kit)
                        .key("export-backup-button"),
                ),
                setting_row(
                    "import-backup-row",
                    theme,
                    "Restore backup",
                    "Requires file selection, passphrase validation, decrypt/preview and merge commands that do not exist yet.",
                    Button::new("Backend contract required")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .disabled(true)
                        .build(kit)
                        .key("import-backup-button"),
                ),
                integration_note(
                    "backup-critical-gap",
                    theme,
                    "Export is intentionally not callable: BackendCommand::ExportBackup now refuses to write rather than use the store key, but settings.rs has no secure passphrase fields, file-picker bridge or way to reach the backend’s direct export/preview/import methods. The safe implementation needs those UI-state and command contracts.",
                ),
            ],
        ))
        .child(card(
            "backup-exclusions-card",
            theme,
            "Backup contents",
            "",
            vec![
                plain_row("backup-excluded-secrets-row", theme, "Excluded", "Credentials, OAuth tokens, agent/provider keys and MCP secrets"),
                plain_row("backup-excluded-bodies-row", theme, "Cached provider bodies", "Excluded unless explicitly re-fetched after restore"),
                plain_row("backup-restore-requirement-row", theme, "Restore requirement", "Matching connected accounts; missing accounts block merge"),
            ],
        ))
}
