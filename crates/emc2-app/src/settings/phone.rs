use rune::{El, TextStyle, col, row, text};
use rune_kit::{Button, ButtonVariant, Collapsible, ControlSize, Kit};

use super::{card, description_text, label_text, settings_ui, settings_ui_mut};
use crate::state::AppState;
use crate::theme::Emc2Theme;

pub(crate) fn phone_access_section(_state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let help_open = settings_ui(|ui| ui.phone_help_open);
    let help_steps = col()
        .key("phone-connection-help-steps")
        .w_full()
        .gap(4.0)
        .child(description_text(
            "1. Keep the browser host running and connect both devices to Tailscale.",
            theme,
        ))
        .child(description_text(
            "2. Enable phone access there, then choose Connect phone.",
            theme,
        ))
        .child(description_text(
            "3. Scan the QR from another screen, or open the setup link on your phone.",
            theme,
        ))
        .child(description_text(
            "4. Compare the code, approve there and save the passkey on your phone.",
            theme,
        ));
    col()
        .key("settings-phone-access")
        .w_full()
        .gap(14.0)
        .child(card(
            "phone-access-card",
            theme,
            "Private browser access",
            "Open Emc² securely from your phone through private Tailscale HTTPS.",
            vec![
                Collapsible::new("Connection help", help_open)
                    .arrow_always()
                    .on_toggle(|_: &mut AppState| {
                        settings_ui_mut(|ui| ui.phone_help_open = !ui.phone_help_open);
                    })
                    .child(help_steps)
                    .build(kit)
                    .key("phone-connection-help"),
                col()
                    .key("phone-browser-host-required")
                    .w_full()
                    .gap(6.0)
                    .child(label_text("Start the browser host first", theme))
                    .child(description_text(
                        "Phone access uses the protected browser host, not the desktop app. Start it using the Local browser access instructions in the README, then open its localhost address and unlock with your recovery passphrase. Return to Settings → Phone access there.",
                        theme,
                    ))
                    .child(description_text(
                        "The browser host has a separate encrypted profile. Your desktop accounts do not move automatically.",
                        theme,
                    )),
                row()
                    .key("phone-access-status-row")
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .child(
                        text("Phone access is configured in the browser web app running on a Tailscale host.")
                            .font(TextStyle::new(12.0, 450.0).lh(16.0))
                            .color(theme.text_secondary)
                            .grow(1.0)
                            .wrap(),
                    )
                    .child(
                        Button::new("Refresh")
                            .variant(ButtonVariant::Outline)
                            .control_size(ControlSize::Small)
                            .on_press(|s: &mut AppState| {
                                s.status_note = Some(
                                    "Phone access is configured in the browser web app running on a Tailscale host.".into(),
                                );
                            })
                            .build(kit)
                            .key("refresh-phone-access-button"),
                    ),
            ],
        ))
        .child(card(
            "phone-pairing-unavailable-card",
            theme,
            "Paired phones",
            "Pairing and passkey management are available from the browser host once its private route is ready.",
            vec![col()
                .key("phone-pairing-unavailable-note")
                .w_full()
                .child(description_text(
                    "Enable and verify the private route in the browser host before connecting another phone.",
                    theme,
                ))],
        ))
}
