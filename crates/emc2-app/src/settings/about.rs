use rune::{El, col};

use super::{card, integration_note, label_text, plain_row};
use crate::icons;
use crate::state::AppState;
use crate::theme::Emc2Theme;

pub(crate) fn about_section(state: &AppState, theme: &Emc2Theme) -> El {
    let storage = if state.linux_local_key_fallback {
        "Encrypted SQLite; Linux credential fallback is active, so key.local is protected only by file permissions."
    } else if cfg!(target_os = "linux") {
        "Encrypted SQLite; the mail key is OS-protected when a system keyring is available."
    } else {
        "Encrypted SQLite; exact OS key protection source is backend-owned and not exposed to this shell."
    };
    col()
        .key("settings-about")
        .w_full()
        .gap(14.0)
        .child(card(
            "about-card",
            theme,
            "About Emc²",
            "A local-first, encrypted email client.",
            vec![
                col()
                    .key("about-brand")
                    .w_full()
                    .center()
                    .gap(10.0)
                    .py(8.0)
                    .child(icons::emc2_lockup(theme.is_dark, theme.accent, theme.text))
                    .child(label_text(format!("Emc² {}", env!("CARGO_PKG_VERSION")), theme)),
                plain_row("about-version-row", theme, "Version", env!("CARGO_PKG_VERSION")),
                plain_row("about-updates-row", theme, "Updates", "Update checking is not wired into the Rust shell yet"),
                plain_row("about-storage-row", theme, "Storage", storage),
                plain_row("about-sync-row", theme, "Sync", "Provider mail is cached locally; Snooze is local to this client"),
                plain_row("about-closing-row", theme, "Closing", "Closing the window does not send or discard mail by itself"),
                plain_row("about-notifications-row", theme, "Notifications", "Notification scheduling is not available in this shell yet"),
                plain_row("about-archive-row", theme, "Archive", "Done archives mail; it never deletes provider mail"),
                plain_row("about-snooze-row", theme, "Snooze", "Snoozed mail is hidden locally until its wake time"),
                plain_row("about-disconnect-row", theme, "Disconnect", "Disconnect deletes local drafts and cache, not the provider mailbox"),
            ],
        ))
        .child(card(
            "about-runtime-card",
            theme,
            "Local dataset",
            "",
            vec![
                plain_row(
                    "about-mode-row",
                    theme,
                    "Dataset",
                    if state.demo_mode { "Synthetic demo data" } else { "Local user data" },
                ),
                plain_row("about-accounts-row", theme, "Accounts", state.accounts.len().to_string()),
                plain_row("about-messages-row", theme, "Cached messages", state.messages.len().to_string()),
                plain_row("about-commitments-row", theme, "Commitments", state.commitments.len().to_string()),
                plain_row("about-events-row", theme, "Calendar events", state.calendar_events.len().to_string()),
            ],
        ))
        .child(card(
            "missing-surfaces-card",
            theme,
            "Original settings surfaces",
            "",
            vec![integration_note(
                "missing-sections-gap",
                theme,
                "The original twelve-section inventory also includes Google/connection setup, Phone access, Notifications and Sender logos/Branding as separate rail entries. SettingsSection is owned outside settings.rs and currently has ten variants, so those surfaces cannot be added as separate sections here; they are not silently omitted or misrepresented.",
            )],
        ))
}
