use rune::{El, TextStyle, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{card, integration_note, plain_row, setting_row};
use crate::state::{AppState, BackendCommand};
use crate::theme::Emc2Theme;

fn nonempty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

pub(crate) fn connection_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let client_id_input = TextInput::new(&state.connection_client_id)
        .placeholder(if state.google_client_id.is_some() {
            "Leave blank to keep the saved ID"
        } else {
            "Client ID from Google Cloud"
        })
        .label("Google OAuth client ID")
        .description("Desktop app client ID used for Google sign-in")
        .width(Some(300.0))
        .on_edit(|s: &mut AppState| &mut s.connection_client_id);
    let secret_input = TextInput::new(&state.connection_client_secret)
        .placeholder(if state.google_configured {
            "Leave blank to keep the saved secret"
        } else {
            "Client secret from Google Cloud"
        })
        .label("Google OAuth client secret")
        .description("Stored encrypted on this computer and never displayed")
        .width(Some(300.0))
        .secure()
        .on_edit(|s: &mut AppState| &mut s.connection_client_secret);
    let stored_id = state.google_client_id.as_deref().map_or_else(
        || "Not saved yet".to_string(),
        |value| format!("Saved · {}", state.display_text(value, None)),
    );
    col()
        .key("settings-connection")
        .w_full()
        .gap(14.0)
        .child(card(
            "connection-google-card",
            theme,
            "Google sign-in",
            "Save the Google Cloud Desktop app OAuth client used when connecting Gmail. These are Google application credentials, not a Gmail password.",
            vec![
                setting_row(
                    "connection-client-id-row",
                    theme,
                    "Google OAuth client ID",
                    "Blank keeps the saved client ID unchanged.",
                    client_id_input.build(kit).key("connection-client-id-input"),
                ),
                plain_row("connection-client-id-stored-row", theme, "Stored client ID", stored_id),
                setting_row(
                    "connection-client-secret-row",
                    theme,
                    "Google OAuth client secret",
                    "Blank keeps the saved client secret unchanged.",
                    secret_input.build(kit).key("connection-client-secret-input"),
                ),
                plain_row(
                    "connection-secret-stored-row",
                    theme,
                    "Stored client secret",
                    if state.google_configured { "Saved · ••••••••••••" } else { "Not saved yet" },
                ),
                setting_row(
                    "connection-save-row",
                    theme,
                    "Connection settings",
                    "Values are stored encrypted on this computer.",
                    Button::new("Save settings")
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut AppState| {
                            let client_id = nonempty(&s.connection_client_id.text);
                            let client_secret = nonempty(&s.connection_client_secret.text);
                            s.pending_commands.push(BackendCommand::SaveConnectionSettings {
                                client_id,
                                client_secret,
                            });
                            s.connection_client_id.replace_text("");
                            s.connection_client_secret.replace_text("");
                            s.status_note = Some("Saving connection settings…".into());
                        })
                        .build(kit)
                        .key("connection-save-button"),
                ),
            ],
        ))
        .child(card(
            "connection-sorting-card",
            theme,
            "Decision model provider",
            "The optional typed sorting provider is configured with encrypted write-only keys in Settings → Sorting.",
            vec![
                row().key("connection-sorting-summary").w_full().child(
                    text(format!(
                        "Current provider: {} · {}",
                        if state.ai_sort.provider.trim().is_empty() { "TypeSafe" } else { state.ai_sort.provider.as_str() },
                        if state.ai_sort.key_present { "key stored" } else { "no key stored" }
                    ))
                    .font(TextStyle::new(12.0, 450.0).lh(16.0))
                    .color(theme.text_secondary)
                    .wrap(),
                ),
            ],
        ))
        .child(integration_note(
            "connection-provider-location-note",
            theme,
            "Provider selection, connection testing and key clearing live in Settings → Sorting in the native shell; the underlying encrypted connection behavior is implemented.",
        ))
}
