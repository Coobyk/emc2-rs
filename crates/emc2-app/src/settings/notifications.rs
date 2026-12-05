use rune::{El, TextStyle, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, SegmentedControl, State};

use super::{card, integration_note, segmented, setting_row, switch_control};
use crate::state::AppState;
use crate::theme::Emc2Theme;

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
                    SegmentedControl::new(
                        &["System default", "Off", "Custom audio"],
                        Some(sound_index),
                    )
                    .label("New-mail sound")
                    .fit()
                    .segment_state(2, State::Disabled)
                    .on_pick(|s: &mut AppState, index, _| {
                        s.notifications.sound = if index == 1 {
                            emc2_core::NotificationSound::Off
                        } else {
                            emc2_core::NotificationSound::System
                        };
                    })
                    .build(kit)
                    .key("notification-sound"),
                ),
            ],
        ))
        .child(integration_note(
            "notifications-custom-audio-gap",
            theme,
            "Custom notification audio files are not implemented in the native shell, so Custom audio is disabled rather than pretending it can play.",
        ))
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
                                .on_press(|s: &mut AppState| crate::notifications::preview_notification(s))
                                .build(kit)
                                .key("preview-notification-button"),
                        )
                        .child(
                            Button::new("Reset notification defaults")
                                .variant(ButtonVariant::Ghost)
                                .control_size(ControlSize::Small)
                                .on_press(|s: &mut AppState| {
                                    s.notifications = emc2_core::NotificationPreferences::default();
                                })
                                .build(kit)
                                .key("reset-notification-defaults-button"),
                        ),
                ),
                row().key("notification-preview-summary").w_full().child(
                    text(if prefs.new_mail || prefs.desktop {
                        format!(
                            "In-app {} · Desktop {} · Sound {} · Details {}",
                            if prefs.new_mail { "on" } else { "off" },
                            if prefs.desktop { "on" } else { "off" },
                            match prefs.sound {
                                emc2_core::NotificationSound::System => "system default",
                                emc2_core::NotificationSound::Off => "off",
                                emc2_core::NotificationSound::Custom => "custom (not implemented)",
                            },
                            if state.privacy_mode {
                                "hidden by privacy mode".to_string()
                            } else {
                                [
                                    prefs.sender.then_some("sender"),
                                    prefs.subject.then_some("subject"),
                                    prefs.preview.then_some("preview"),
                                ]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join(", ")
                            }
                        )
                    } else {
                        "New-mail notifications are off".to_string()
                    })
                    .font(TextStyle::new(11.5, 450.0).lh(15.0))
                    .color(theme.text_secondary)
                    .wrap(),
                ),
            ],
        ))
}
