use emc2_core::updates::UpdateCheckStatus;
use rune::{El, col};
use rune_kit::{Button, ButtonVariant, ControlSize};

use super::{card, integration_note, label_text, plain_row, setting_row};
use crate::icons;
use crate::state::{AppState, BackendCommand};
use crate::theme::Emc2Theme;

fn update_status_text(status: &UpdateCheckStatus) -> String {
    match status {
        UpdateCheckStatus::Idle => "Not checked yet".into(),
        UpdateCheckStatus::Checking => "Checking GitHub releases…".into(),
        UpdateCheckStatus::UpToDate { current } => format!("Up to date (v{current})"),
        UpdateCheckStatus::Available(info) => format!(
            "Update available: {} ({}, verified SHA-256 listed)",
            info.tag, info.asset.name
        ),
        UpdateCheckStatus::UnsupportedPlatform => "No prebuilt archive for this platform".into(),
        UpdateCheckStatus::Failed(error) => format!("Update check failed: {error}"),
    }
}

fn request_update_check(state: &mut AppState) {
    if matches!(state.update_status, UpdateCheckStatus::Checking) {
        return;
    }
    state.update_status = UpdateCheckStatus::Checking;
    state.pending_commands.push(BackendCommand::CheckForUpdates);
}

pub(crate) fn about_section(state: &AppState, theme: &Emc2Theme) -> El {
    let mut kit = theme.to_kit();
    kit.c.layer_01 = theme.veil;
    let checking = matches!(state.update_status, UpdateCheckStatus::Checking);

    let mut diagnostic_rows = vec![
        plain_row(
            "about-profile-row",
            theme,
            "Profile",
            state.profile_mode_label.clone(),
        ),
        plain_row(
            "about-key-source-row",
            theme,
            "Key protection",
            state.key_source_label.clone(),
        ),
        plain_row(
            "about-storage-row",
            theme,
            "Storage",
            if state.linux_local_key_fallback {
                "Mail is stored on this computer protected by a local key and file permissions only (weaker than system credential encryption)."
            } else {
                "Mail is stored encrypted on this computer."
            },
        ),
        plain_row(
            "about-platform-row",
            theme,
            "Platform",
            std::env::consts::OS,
        ),
        plain_row(
            "about-architecture-row",
            theme,
            "Architecture",
            std::env::consts::ARCH,
        ),
    ];
    if let Some(summary) = &state.legacy_import_summary {
        diagnostic_rows.push(plain_row(
            "about-legacy-profile-row",
            theme,
            "Legacy profile",
            summary.clone(),
        ));
    }
    if state.linux_local_key_fallback {
        diagnostic_rows.push(integration_note(
            "about-linux-key-fallback-warning",
            theme,
            "Linux credential fallback is active, so key.local is protected only by file permissions.",
        ));
    }

    let mut update_rows = vec![plain_row(
        "about-updates-row",
        theme,
        "Status",
        update_status_text(&state.update_status),
    )];
    if let UpdateCheckStatus::Available(info) = &state.update_status {
        update_rows.push(plain_row(
            "about-update-sha256-row",
            theme,
            "SHA-256",
            info.asset.sha256.clone(),
        ));
    }
    update_rows.push(setting_row(
        "about-update-check-row",
        theme,
        "Check for updates",
        "Query GitHub releases once; there is no background polling or installation.",
        Button::new(if checking {
            "Checking…"
        } else {
            "Check for updates"
        })
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .disabled(checking)
        .on_press(|state: &mut AppState| request_update_check(state))
        .build(&kit)
        .key("check-for-updates-button"),
    ));
    update_rows.push(integration_note(
        "about-updates-note",
        theme,
        "The checker verifies release metadata against the GitHub release SHA256SUMS.txt. Downloading and installing an archive remain manual; there is no background auto-installer yet.",
    ));

    col()
        .key("settings-about-details")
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
                    .child(label_text(
                        format!("Emc² {}", env!("CARGO_PKG_VERSION")),
                        theme,
                    )),
                plain_row(
                    "about-version-row",
                    theme,
                    "Version",
                    env!("CARGO_PKG_VERSION"),
                ),
                plain_row(
                    "about-sync-row",
                    theme,
                    "Sync",
                    "IMAP watches for changes. Gmail checks every 15 seconds, with periodic full sync for recovery.",
                ),
                plain_row(
                    "about-closing-row",
                    theme,
                    "Closing",
                    "Closing the desktop window keeps it running in the tray. Use Quit in the tray menu to exit.",
                ),
                plain_row(
                    "about-notifications-row",
                    theme,
                    "Notifications",
                    "New unread mail can show a desktop notification when enabled and allowed by the system.",
                ),
                plain_row(
                    "about-archive-row",
                    theme,
                    "Archive",
                    "Moves mail out of your provider's inbox.",
                ),
                plain_row(
                    "about-snooze-row",
                    theme,
                    "Snooze",
                    "Local to this client.",
                ),
                plain_row(
                    "about-disconnect-row",
                    theme,
                    "Disconnect",
                    "Permanently deletes all local drafts for that account, including messages that may already have been sent, and removes its local account and cache. Your provider mailbox stays intact.",
                ),
            ],
        ))
        .child(card(
            "about-updates-card",
            theme,
            "Updates",
            "Manual release checks for this native build.",
            update_rows,
        ))
        .child(card(
            "about-diagnostics-card",
            theme,
            "Storage and runtime",
            "Backend-reported profile and key protection diagnostics; secrets remain redacted.",
            diagnostic_rows,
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
                    if state.demo_mode {
                        "Synthetic demo data"
                    } else {
                        "Local user data"
                    },
                ),
                plain_row(
                    "about-accounts-row",
                    theme,
                    "Accounts",
                    state.accounts.len().to_string(),
                ),
                plain_row(
                    "about-messages-row",
                    theme,
                    "Cached messages",
                    state.messages.len().to_string(),
                ),
                plain_row(
                    "about-commitments-row",
                    theme,
                    "Commitments",
                    state.commitments.len().to_string(),
                ),
                plain_row(
                    "about-events-row",
                    theme,
                    "Calendar events",
                    state.calendar_events.len().to_string(),
                ),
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
                "Phone access intentionally directs desktop users to the separate protected browser host, matching the Electron desktop surface. The Rust browser host itself is not implemented, and exact icons, spacing and some integration details are not yet pixel-identical.",
            )],
        ))
}

#[cfg(test)]
mod tests {
    use emc2_core::updates::{AppVersion, ReleaseAsset, UpdateInfo};
    use rune::Cx;

    use super::*;
    use crate::theme::ThemeConfig;

    fn update_info() -> UpdateInfo {
        UpdateInfo {
            version: AppVersion {
                major: 0,
                minor: 4,
                patch: 0,
            },
            tag: "v0.4.0".into(),
            notes: "release notes".into(),
            asset: ReleaseAsset {
                name: "emc2-0.4.0-linux-x64.tar.gz".into(),
                download_url: "https://github.com/example/emc2/releases/download/v0.4.0/emc2-0.4.0-linux-x64.tar.gz".into(),
                size_bytes: 42,
                sha256: "a".repeat(64),
            },
        }
    }

    #[test]
    fn update_status_text_covers_every_variant() {
        assert_eq!(
            update_status_text(&UpdateCheckStatus::Idle),
            "Not checked yet"
        );
        assert_eq!(
            update_status_text(&UpdateCheckStatus::Checking),
            "Checking GitHub releases…"
        );
        assert_eq!(
            update_status_text(&UpdateCheckStatus::UpToDate {
                current: AppVersion {
                    major: 0,
                    minor: 3,
                    patch: 0,
                },
            }),
            "Up to date (v0.3.0)"
        );
        assert_eq!(
            update_status_text(&UpdateCheckStatus::Available(update_info())),
            "Update available: v0.4.0 (emc2-0.4.0-linux-x64.tar.gz, verified SHA-256 listed)"
        );
        assert_eq!(
            update_status_text(&UpdateCheckStatus::UnsupportedPlatform),
            "No prebuilt archive for this platform"
        );
        assert_eq!(
            update_status_text(&UpdateCheckStatus::Failed("network offline".into())),
            "Update check failed: network offline"
        );
    }

    #[test]
    fn request_update_check_sets_checking_and_queues_one_command() {
        let mut state = AppState::demo();
        request_update_check(&mut state);
        assert!(matches!(state.update_status, UpdateCheckStatus::Checking));
        assert_eq!(
            state
                .pending_commands
                .iter()
                .filter(|command| matches!(command, BackendCommand::CheckForUpdates))
                .count(),
            1
        );

        request_update_check(&mut state);
        assert_eq!(
            state
                .pending_commands
                .iter()
                .filter(|command| matches!(command, BackendCommand::CheckForUpdates))
                .count(),
            1,
            "a second click while Checking must not queue duplicate backend work"
        );
    }

    fn about_test_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), true);
        about_section(state, &theme)
    }

    fn runtime_for(state: AppState) -> rune::Runtime<AppState> {
        rune::Runtime::new(
            state,
            about_test_view,
            (1120.0, 760.0),
            rune::Env::new(true, 1.0),
        )
    }

    fn assert_key(runtime: &mut rune::Runtime<AppState>, key: &str) {
        assert!(runtime.find(key).is_some(), "missing landmark {key}");
    }

    fn click_key(runtime: &mut rune::Runtime<AppState>, key: &str) {
        let element = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing clickable element {key}"));
        let x = element.rect[0] + element.rect[2] * 0.5;
        let y = element.rect[1] + element.rect[3] * 0.5;
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
    }

    #[test]
    fn about_section_renders_diagnostics_legacy_summary_updates_and_dataset() {
        let mut state = AppState::demo();
        state.profile_mode_label = "Isolated profile".into();
        state.key_source_label = "OS credential store".into();
        state.legacy_import_summary = Some("Legacy profile found; secrets redacted".into());
        state.update_status = UpdateCheckStatus::Available(update_info());
        let mut runtime = runtime_for(state);
        runtime.frame(0.0);

        for key in [
            "settings-about-details",
            "about-version-row",
            "about-updates-card",
            "about-updates-row",
            "about-update-sha256-row",
            "check-for-updates-button",
            "about-updates-note",
            "about-diagnostics-card",
            "about-profile-row",
            "about-key-source-row",
            "about-storage-row",
            "about-platform-row",
            "about-architecture-row",
            "about-legacy-profile-row",
            "about-runtime-card",
            "about-accounts-row",
            "about-messages-row",
            "about-commitments-row",
            "about-events-row",
            "missing-sections-gap",
        ] {
            assert_key(&mut runtime, key);
        }
    }

    #[test]
    fn storage_fact_matches_credential_protection_mode() {
        let mut secure = runtime_for(AppState::demo());
        secure.frame(0.0);
        assert!(
            secure
                .elements()
                .iter()
                .any(|element| element.text.as_deref()
                    == Some("Mail is stored encrypted on this computer."))
        );
        let mut state = AppState::demo();
        state.linux_local_key_fallback = true;
        let mut fallback = runtime_for(state);
        fallback.frame(0.0);
        assert!(fallback.elements().iter().any(|element| element.text.as_deref() == Some("Mail is stored on this computer protected by a local key and file permissions only (weaker than system credential encryption).")));
    }

    #[test]
    fn check_updates_button_queues_backend_command() {
        let mut runtime = runtime_for(AppState::demo());
        runtime.frame(0.0);
        click_key(&mut runtime, "check-for-updates-button");

        assert!(matches!(
            runtime.state.update_status,
            UpdateCheckStatus::Checking
        ));
        assert_eq!(
            runtime
                .state
                .pending_commands
                .iter()
                .filter(|command| matches!(command, BackendCommand::CheckForUpdates))
                .count(),
            1
        );
    }
}
