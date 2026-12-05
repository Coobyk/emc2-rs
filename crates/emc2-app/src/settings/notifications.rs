use rune::{El, FileDialogOptions, TextStyle, col, row, text};
use rune_kit::{Button, ButtonVariant, Collapsible, ControlSize, Kit, SegmentedControl, State};

use super::{
    card, description_text, error_text, segmented, setting_row, settings_ui, settings_ui_mut,
    switch_control,
};
use crate::state::AppState;
use crate::state::BackendCommand;
use crate::theme::Emc2Theme;

fn choose_notification_audio(state: &mut AppState, tx: &mut rune::Tx) {
    if state.notification_audio_busy {
        return;
    }
    state.notification_audio_busy = true;
    settings_ui_mut(|ui| ui.notification_audio_error = None);
    let options = FileDialogOptions {
        title: "Choose notification audio".into(),
        ..Default::default()
    }
    .filter("Audio", &["wav", "mp3", "ogg"]);
    tx.open_files(options, |state: &mut AppState, result, _| match result {
        Ok(Some(paths)) => {
            if let Some(path) = paths.first() {
                state
                    .pending_commands
                    .push(BackendCommand::ImportNotificationSound { path: path.clone() });
                state.status_note = Some("Importing notification audio…".into());
            } else {
                state.notification_audio_busy = false;
            }
        }
        Ok(None) => {
            state.notification_audio_busy = false;
        }
        Err(error) => {
            state.notification_audio_busy = false;
            let message = format!("Could not open the audio file dialog: {error}");
            settings_ui_mut(|ui| ui.notification_audio_error = Some(message.clone()));
            state.status_note = Some(message);
        }
    });
}

fn remove_notification_audio(state: &mut AppState) {
    if state.notification_audio_busy {
        return;
    }
    state.notification_audio_busy = true;
    settings_ui_mut(|ui| ui.notification_audio_error = None);
    state
        .pending_commands
        .push(BackendCommand::RemoveNotificationSound);
    state.status_note = Some("Removing custom notification audio…".into());
}

fn preview_fact(key: &'static str, label: &'static str, value: String, theme: &Emc2Theme) -> El {
    row()
        .key(key)
        .w_full()
        .center_y()
        .justify_between()
        .gap(12.0)
        .child(
            text(label)
                .font(TextStyle::new(12.0, 500.0).lh(15.0))
                .color(theme.text_secondary),
        )
        .child(
            text(value)
                .font(TextStyle::new(12.0, 400.0).lh(15.0))
                .color(theme.text)
                .align(rune::Align::End)
                .wrap(),
        )
}

pub(crate) fn notifications_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let prefs = &state.notifications;
    let position_index = match prefs.position {
        emc2_core::NotificationPosition::BottomRight => 0,
        emc2_core::NotificationPosition::BottomCenter => 1,
        emc2_core::NotificationPosition::TopRight => 2,
    };
    let duration_index = match prefs.duration_ms {
        3000 => 0,
        10000 => 2,
        0 => 3,
        _ => 1,
    };
    let sound_index = match prefs.sound {
        emc2_core::NotificationSound::System => 0,
        emc2_core::NotificationSound::Off => 1,
        emc2_core::NotificationSound::Custom => 2,
    };
    col()
        .key("settings-notifications")
        .w_full()
        .gap(14.0)
        .child(card(
            "notifications-in-app-card",
            theme,
            "In-app notifications",
            "Control new-mail notices, confirmations, position and duration.",
            vec![
                setting_row(
                    "notification-new-mail-row",
                    theme,
                    "In-app new mail",
                    "Show a notice inside Emc² when new unread mail arrives.",
                    switch_control(
                        kit,
                        "notification-new-mail-switch",
                        "In-app new mail",
                        prefs.new_mail,
                        |s| s.notifications.new_mail = !s.notifications.new_mail,
                    ),
                ),
                setting_row(
                    "notification-confirmations-row",
                    theme,
                    "Action confirmations",
                    "Show successful action confirmations. Errors remain visible.",
                    switch_control(
                        kit,
                        "notification-confirmations-switch",
                        "Action confirmations",
                        prefs.confirmations,
                        |s| s.notifications.confirmations = !s.notifications.confirmations,
                    ),
                ),
                setting_row(
                    "notification-position-row",
                    theme,
                    "Position",
                    "Choose where in-app notices appear.",
                    segmented(
                        kit,
                        "notification-position",
                        "Notification position",
                        &["Bottom right", "Bottom center", "Top right"],
                        position_index,
                        |s, index| {
                            s.notifications.position = match index {
                                1 => emc2_core::NotificationPosition::BottomCenter,
                                2 => emc2_core::NotificationPosition::TopRight,
                                _ => emc2_core::NotificationPosition::BottomRight,
                            };
                        },
                    ),
                ),
                setting_row(
                    "notification-duration-row",
                    theme,
                    "Duration",
                    "Errors stay until dismissed; other notices use this duration.",
                    segmented(
                        kit,
                        "notification-duration",
                        "Notification duration",
                        &["3 seconds", "6 seconds", "10 seconds", "Until dismissed"],
                        duration_index,
                        |s, index| {
                            s.notifications.duration_ms = match index {
                                0 => 3000,
                                2 => 10000,
                                3 => 0,
                                _ => 6000,
                            };
                        },
                    ),
                ),
            ],
        ))
        .child(card(
            "notifications-desktop-card",
            theme,
            "Desktop notifications",
            "Choose how much mail content the operating system notification may show.",
            vec![
                setting_row(
                    "notification-desktop-row",
                    theme,
                    "Desktop new mail",
                    "Post native operating-system notifications for newly arrived unread mail.",
                    switch_control(
                        kit,
                        "notification-desktop-switch",
                        "Desktop new mail",
                        prefs.desktop,
                        |s| s.notifications.desktop = !s.notifications.desktop,
                    ),
                ),
                setting_row(
                    "notification-sender-row",
                    theme,
                    "Show sender",
                    "Include the sender when privacy mode is off.",
                    switch_control(
                        kit,
                        "notification-sender-switch",
                        "Show sender",
                        prefs.sender,
                        |s| s.notifications.sender = !s.notifications.sender,
                    ),
                ),
                setting_row(
                    "notification-subject-row",
                    theme,
                    "Show subject",
                    "Include the subject when privacy mode is off.",
                    switch_control(
                        kit,
                        "notification-subject-switch",
                        "Show subject",
                        prefs.subject,
                        |s| s.notifications.subject = !s.notifications.subject,
                    ),
                ),
                setting_row(
                    "notification-preview-text-row",
                    theme,
                    "Show email preview",
                    "Include a short preview when privacy mode is off.",
                    switch_control(
                        kit,
                        "notification-preview-switch",
                        "Show email preview",
                        prefs.preview,
                        |s| s.notifications.preview = !s.notifications.preview,
                    ),
                ),
                setting_row(
                    "notification-open-mail-row",
                    theme,
                    "Click to open the email",
                    "Opening a notification selects its email when it is still cached locally.",
                    switch_control(
                        kit,
                        "notification-open-mail-switch",
                        "Click to open the email",
                        prefs.open_mail,
                        |s| s.notifications.open_mail = !s.notifications.open_mail,
                    ),
                ),
                setting_row(
                    "notification-sound-row",
                    theme,
                    "New-mail sound",
                    "Use the system notification sound or silence notifications.",
                    {
                        let control = SegmentedControl::new(
                            &["System default", "Off", "Custom audio"],
                            Some(sound_index),
                        )
                        .label("New-mail sound")
                        .fit()
                        .on_pick(|s: &mut AppState, index, _| {
                            if index == 2 && !s.custom_notification_sound {
                                return;
                            }
                            s.notifications.sound = match index {
                                1 => emc2_core::NotificationSound::Off,
                                2 => emc2_core::NotificationSound::Custom,
                                _ => emc2_core::NotificationSound::System,
                            };
                        });
                        if state.notification_audio_busy {
                            control
                                .segment_state(0, State::Disabled)
                                .segment_state(1, State::Disabled)
                                .segment_state(2, State::Disabled)
                                .build(kit)
                                .key("notification-sound")
                        } else if state.custom_notification_sound {
                            control.build(kit).key("notification-sound")
                        } else {
                            control
                                .segment_state(2, State::Disabled)
                                .build(kit)
                                .key("notification-sound")
                        }
                    }
                ),
                setting_row(
                    "notification-audio-file-row",
                    theme,
                    if state.custom_notification_sound {
                        "Custom audio selected"
                    } else {
                        "Local audio file"
                    },
                    "WAV, MP3 or Ogg up to 2 MB; playback stops after 30 seconds.",
                    row()
                        .key("notification-audio-actions")
                        .gap(8.0)
                        .center_y()
                        .child(
                            Button::new("Choose audio file")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Small)
                                .disabled(state.notification_audio_busy)
                                .on_press_tx(choose_notification_audio)
                                .build(kit)
                                .key("choose-notification-audio-button"),
                        )
                        .child(if state.custom_notification_sound {
                            Button::new("Remove audio")
                                .variant(ButtonVariant::Ghost)
                                .control_size(ControlSize::Small)
                                .disabled(state.notification_audio_busy)
                                .on_press(remove_notification_audio)
                                .build(kit)
                                .key("remove-notification-audio-button")
                        } else {
                            col().key("remove-notification-audio-absent")
                        }),
                ),
            ],
        ))
        .child(
            Collapsible::new(
                "Audio file requirements",
                settings_ui(|ui| ui.notification_audio_help_open),
            )
            .arrow_always()
            .on_toggle(|_: &mut AppState| {
                settings_ui_mut(|ui| {
                    ui.notification_audio_help_open = !ui.notification_audio_help_open;
                });
            })
            .child(description_text(
                "Choose a WAV, MP3 or Ogg file up to 2 MB. Playback stops after 30 seconds. Custom audio replaces the system sound, including while the window is hidden.",
                theme,
            ))
            .build(kit)
            .key("notification-audio-requirements"),
        )
        .child(
            settings_ui(|ui| ui.notification_audio_error.clone())
                .map(|message| error_text(message, theme).key("notification-audio-error"))
                .unwrap_or_else(|| col().key("notification-audio-error-absent")),
        )
        .child(card(
            "notifications-preview-card",
            theme,
            "Preview and defaults",
            "Preview uses synthetic sample content only.",
            vec![
                setting_row(
                    "notification-preview-row",
                    theme,
                    "Preview notification",
                    "Creates a sample in-app notice and, when enabled, a desktop notification.",
                    row()
                        .key("notification-preview-actions")
                        .gap(8.0)
                        .center_y()
                        .child(
                            Button::new("Preview notification")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Small)
                                .on_press(|s: &mut AppState| {
                                    settings_ui_mut(|ui| ui.notification_preview_open = true);
                                    crate::notifications::preview_notification(s);
                                })
                                .build(kit)
                                .key("preview-notification-button"),
                        )
                        .child(
                            Button::new("Reset notification defaults")
                                .variant(ButtonVariant::Ghost)
                                .control_size(ControlSize::Small)
                                .disabled(state.notification_audio_busy)
                                .on_press(|s: &mut AppState| {
                                    if s.custom_notification_sound {
                                        s.notification_audio_busy = true;
                                        settings_ui_mut(|ui| ui.notification_audio_error = None);
                                        s.pending_commands.push(BackendCommand::ResetNotificationSound);
                                    } else {
                                        s.notifications = emc2_core::NotificationPreferences::default();
                                    }
                                })
                                .build(kit)
                                .key("reset-notification-defaults-button"),
                        ),
                ),
                col()
                    .key("notification-preview-summary")
                    .w_full()
                    .gap(6.0)
                    .child(if settings_ui(|ui| ui.notification_preview_open) {
                        let sample = emc2_core::Mail::new(
                            "sample",
                            "",
                            "sample",
                            "Sample sender",
                            "sample@example.com",
                            "you@example.com",
                            "Sample subject",
                            "A short sample email preview.",
                            "",
                            0,
                        );
                        let details = if state.privacy_mode {
                            "Hidden by privacy mode".into()
                        } else {
                            [
                                prefs.sender.then_some("Sender"),
                                prefs.subject.then_some("Subject"),
                                prefs.preview.then_some("Preview"),
                            ]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join(", ")
                        };
                        col()
                            .key("notification-preview-settings")
                            .w_full()
                            .gap(6.0)
                            .child(
                                text(if prefs.new_mail || prefs.desktop {
                                    "New-mail preview"
                                } else {
                                    "New-mail notifications are off"
                                })
                                .font(TextStyle::new(12.5, 650.0).lh(16.0))
                                .color(theme.text),
                            )
                            .child(if prefs.new_mail || prefs.desktop {
                                description_text(
                                    emc2_core::mail_notice((&sample).into(), prefs, state.privacy_mode),
                                    theme,
                                )
                                .key("notification-preview-sample")
                            } else {
                                col().key("notification-preview-sample-absent")
                            })
                            .child(preview_fact(
                                "notification-preview-in-app",
                                "In-app",
                                if prefs.new_mail {
                                    format!(
                                        "{} · {}",
                                        match prefs.position {
                                            emc2_core::NotificationPosition::BottomRight => "bottom right",
                                            emc2_core::NotificationPosition::BottomCenter => "bottom center",
                                            emc2_core::NotificationPosition::TopRight => "top right",
                                        },
                                        if prefs.duration_ms == 0 {
                                            "until dismissed".into()
                                        } else {
                                            format!("{} seconds", prefs.duration_ms / 1000)
                                        }
                                    )
                                } else {
                                    "Off".into()
                                },
                                theme,
                            ))
                            .child(preview_fact(
                                "notification-preview-desktop",
                                "Desktop",
                                if prefs.desktop { "On".into() } else { "Off".into() },
                                theme,
                            ))
                            .child(preview_fact(
                                "notification-preview-sound",
                                "Sound",
                                if !prefs.new_mail && !prefs.desktop || prefs.sound == emc2_core::NotificationSound::Off {
                                    "Off".into()
                                } else if prefs.sound == emc2_core::NotificationSound::Custom {
                                    "Custom audio".into()
                                } else {
                                    "System default".into()
                                },
                                theme,
                            ))
                            .child(preview_fact(
                                "notification-preview-details",
                                "Details",
                                if details.is_empty() { "Hidden".into() } else { details },
                                theme,
                            ))
                            .child(preview_fact(
                                "notification-preview-open-email",
                                "Open email",
                                if prefs.open_mail { "On".into() } else { "Off".into() },
                                theme,
                            ))
                            .child(preview_fact(
                                "notification-preview-confirmations",
                                "Confirmations",
                                if prefs.confirmations { "On".into() } else { "Off".into() },
                                theme,
                            ))
                    } else {
                        col().key("notification-preview-settings-absent")
                    }),
            ],
        ))
}
