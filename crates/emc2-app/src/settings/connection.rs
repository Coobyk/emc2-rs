use emc2_core::{JevProvider, jev_provider_metadata, jev_provider_of};
use rune::{El, TextStyle, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{card, segmented, settings_ui, settings_ui_mut};
use crate::state::{AppState, BackendCommand, SettingsScopeSection};
use crate::theme::Emc2Theme;

const AI_PROVIDER_ITEMS: &[&str] = &["TypeSafe", "Vercel", "OpenRouter"];

fn nonempty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn provider_index(value: &str) -> usize {
    match jev_provider_of(Some(value)) {
        JevProvider::Typesafe => 0,
        JevProvider::Vercel => 1,
        JevProvider::Openrouter => 2,
    }
}

fn provider_for_index(index: usize) -> &'static str {
    match index {
        1 => "vercel",
        2 => "openrouter",
        _ => "typesafe",
    }
}

fn selected_provider(state: &AppState) -> String {
    settings_ui(|ui| {
        if ui.ai_sort.provider.trim().is_empty() {
            let stored = state.ai_sort.provider.trim();
            if stored.is_empty() || stored == "local" {
                "typesafe".into()
            } else {
                stored.to_string()
            }
        } else {
            ui.ai_sort.provider.clone()
        }
    })
}

fn set_provider(index: usize) {
    settings_ui_mut(|ui| ui.ai_sort.provider = provider_for_index(index).to_string());
}

fn form_label(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(12.0, 400.0).lh(15.0))
        .color(theme.text_secondary)
        .wrap()
}

fn form_field(key: &'static str, label: &'static str, control: El, theme: &Emc2Theme) -> El {
    col()
        .key(key)
        .w_full()
        .gap(6.0)
        .child(form_label(label, theme))
        .child(control)
}

fn stored_value(key: &'static str, present: bool, value: Option<String>, theme: &Emc2Theme) -> El {
    let content = if present {
        format!("Saved · {}", value.unwrap_or_else(|| "••••••••••••".into()))
    } else {
        "Not saved yet".into()
    };
    row().key(key).w_full().child(
        text(content)
            .font(TextStyle::new(12.0, 400.0).lh(15.0))
            .color(if present {
                theme.text_secondary
            } else {
                theme.text_muted
            })
            .wrap(),
    )
}

fn note(key: &'static str, value: impl Into<String>, theme: &Emc2Theme) -> El {
    row().key(key).w_full().child(
        text(value)
            .font(TextStyle::new(12.0, 400.0).lh(17.0))
            .color(theme.text_secondary)
            .wrap(),
    )
}

fn save_connection_settings(s: &mut AppState) {
    let client_id = nonempty(&s.connection_client_id.text);
    let client_secret = nonempty(&s.connection_client_secret.text);
    let provider = selected_provider(s);
    let api_key = nonempty(&s.ai_sort_api_key.text);
    s.perform_scoped_with_copy(
        crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Connection),
        BackendCommand::SaveConnectionSettings {
            client_id,
            client_secret,
            provider,
            api_key,
        },
        "Connection settings saved.",
    );
    s.connection_client_id.replace_text("");
    s.connection_client_secret.replace_text("");
    s.ai_sort_api_key.replace_text("");
    settings_ui_mut(|ui| ui.ai_sort.reveal_key = false);
    s.status_note = Some("Saving connection settings…".into());
}

pub(crate) fn connection_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let provider = selected_provider(state);
    let provider_id = jev_provider_of(Some(provider.as_str()));
    let metadata = jev_provider_metadata(provider_id);
    let stored_provider =
        if state.ai_sort.provider.trim().is_empty() || state.ai_sort.provider.trim() == "local" {
            "typesafe"
        } else {
            state.ai_sort.provider.trim()
        };
    let provider_changed = provider_id != jev_provider_of(Some(stored_provider));

    let client_id_input = TextInput::new(&state.connection_client_id)
        .placeholder(if state.google_client_id.is_some() {
            "Leave blank to keep the saved ID"
        } else {
            "Client ID from Google Cloud"
        })
        .label("Google OAuth client ID")
        .width(None)
        .disabled(state.settings_scope_busy(SettingsScopeSection::Connection))
        .on_edit(|s: &mut AppState| &mut s.connection_client_id);
    let secret_input = TextInput::new(&state.connection_client_secret)
        .placeholder(if state.google_configured {
            "Leave blank to keep the saved secret"
        } else {
            "Client secret from Google Cloud"
        })
        .label("Google OAuth client secret")
        .width(None)
        .secure()
        .disabled(state.settings_scope_busy(SettingsScopeSection::Connection))
        .on_edit(|s: &mut AppState| &mut s.connection_client_secret);
    let key_input = TextInput::new(&state.ai_sort_api_key)
        .placeholder(if state.ai_sort.key_present && !provider_changed {
            "Leave blank to keep the saved key"
        } else {
            metadata.console
        })
        .label(format!("{} API key", metadata.name))
        .width(None)
        .secure()
        .disabled(state.settings_scope_busy(SettingsScopeSection::Connection))
        .on_edit(|s: &mut AppState| &mut s.ai_sort_api_key);

    let mut rows = vec![
        note(
            "connection-google-status-note",
            if state.google_configured {
                "Google sign-in setup is saved. Connect an account under Accounts."
            } else {
                "Google sign-in needs an OAuth client from Google Cloud. Gmail with an app password connects under Accounts without this setup, if Google permits it."
            },
            theme,
        ),
        note(
            "connection-sorting-privacy-note",
            "Sorting keys are optional. Jev uses the selected decision model provider. AI sorting sends sender, subject and preview text to that provider. Without a key, sorting stays local.",
            theme,
        ),
    ];
    if !state.google_configured {
        rows.push(note(
            "connection-google-setup-steps",
            "In Google Cloud, enable the Gmail API and configure an OAuth consent screen. Create an OAuth client, add your email as a test user, then save the client ID and secret below and use Continue with Google.",
            theme,
        ));
        rows.push(
            row()
                .key("connection-google-cloud-link-row")
                .w_full()
                .child(
                    Button::new("Open Google Cloud")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .on_press_tx(|_: &mut AppState, tx| {
                            let _ =
                                tx.open_url("https://console.cloud.google.com/apis/credentials");
                        })
                        .build(kit)
                        .key("open-google-cloud-button"),
                ),
        );
        rows.push(note(
            "connection-google-access-note",
            "Access requested: read mail, update labels and send mail. Credentials stay on this computer.",
            theme,
        ));
    }

    rows.extend([
        form_field(
            "connection-client-id-row",
            "Google OAuth client ID",
            client_id_input.build(kit).key("connection-client-id-input"),
            theme,
        ),
        stored_value(
            "connection-client-id-stored-row",
            state.google_client_id.is_some(),
            state
                .google_client_id
                .as_deref()
                .map(|value| state.display_text(value, None)),
            theme,
        ),
        form_field(
            "connection-client-secret-row",
            "Google OAuth client secret",
            secret_input
                .build(kit)
                .key("connection-client-secret-input"),
            theme,
        ),
        stored_value(
            "connection-secret-stored-row",
            state.google_configured,
            None,
            theme,
        ),
        form_field(
            "connection-provider-row",
            "Decision model provider",
            segmented(
                kit,
                "connection-provider",
                "Decision model provider",
                AI_PROVIDER_ITEMS,
                provider_index(&provider),
                |_, index| set_provider(index),
            ),
            theme,
        ),
        form_field(
            "connection-ai-key-row",
            match provider_id {
                JevProvider::Typesafe => "TypeSafe API key",
                JevProvider::Vercel => "Vercel AI Gateway API key",
                JevProvider::Openrouter => "OpenRouter API key",
            },
            key_input.build(kit).key("connection-ai-key-input"),
            theme,
        ),
    ]);
    if state.ai_sort.key_present && provider_changed {
        rows.push(note(
            "connection-provider-change-clears-key",
            "Changing providers clears the saved key.",
            theme,
        ));
    } else {
        rows.push(stored_value(
            "connection-ai-key-stored-row",
            state.ai_sort.key_present,
            None,
            theme,
        ));
    }
    rows.push(
        row()
            .key("connection-save-row")
            .w_full()
            .center_y()
            .justify_between()
            .gap(16.0)
            .child(
                text("Stored on this computer.")
                    .font(TextStyle::new(12.0, 400.0).lh(15.0))
                    .color(theme.text_muted)
                    .wrap(),
            )
            .child(
                Button::new("Save settings")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Regular)
                    .disabled(state.settings_scope_busy(SettingsScopeSection::Connection))
                    .on_press(save_connection_settings)
                    .build(kit)
                    .key("connection-save-button"),
            ),
    );

    let details_open = settings_ui(|ui| ui.connection_details_open);
    let summary = row()
        .key("connection-details-summary")
        .label(if details_open {
            "Hide Google setup and sorting keys"
        } else {
            "Show Google setup and sorting keys"
        })
        .role("button")
        .focusable(true)
        .w_full()
        .max_w(780.0)
        .min_h(44.0)
        .px(14.0)
        .py(12.0)
        .center_y()
        .justify_between()
        .gap(12.0)
        .radius(10.0)
        .fill(theme.surface)
        .border(1.0, theme.line)
        .on_press(|_: &mut AppState| {
            settings_ui_mut(|ui| ui.connection_details_open = !ui.connection_details_open);
        })
        .child(
            text("Google setup and sorting keys")
                .font(TextStyle::new(13.0, 500.0).lh(17.0))
                .color(theme.text),
        )
        .child(
            icon(
                if details_open {
                    &crate::icons::CHEVRON_UP
                } else {
                    &crate::icons::CHEVRON_DOWN
                },
                12.0,
            )
            .color(theme.text_muted),
        );
    let mut section = col()
        .key("settings-connection")
        .w_full()
        .gap(10.0)
        .child(summary);
    if details_open {
        section = section.child(card(
            "connection-google-card",
            theme,
            "Google setup and sorting keys",
            "Set up Google sign-in and optional sorting providers on this computer.",
            rows,
        ));
    }
    section
}

#[cfg(test)]
mod tests {
    use super::connection_section;
    use crate::settings::settings_ui_mut;
    use crate::state::AppState;
    use crate::theme::Emc2Theme;
    use rune::{Cx, El};

    fn view(state: &AppState, _: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&state.theme, true);
        let kit = theme.to_kit();
        connection_section(state, &theme, &kit)
    }

    fn runtime(state: AppState) -> rune::Runtime<AppState> {
        let mut rt = rune::Runtime::new(state, view, (900.0, 1500.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    fn click(rt: &mut rune::Runtime<AppState>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn connection_form_groups_google_and_provider_keys() {
        let mut rt = runtime(AppState::demo());
        assert!(rt.find("connection-client-id-input").is_none());
        click(&mut rt, "connection-details-summary");
        for key in [
            "connection-google-card",
            "connection-client-id-input",
            "connection-client-secret-input",
            "connection-provider",
            "connection-ai-key-input",
            "connection-save-button",
        ] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
    }

    #[test]
    fn save_queues_one_connection_command_and_clears_secret_edits() {
        let mut rt = runtime(AppState::demo());
        click(&mut rt, "connection-details-summary");
        rt.update(|state, _| {
            state.connection_client_id.replace_text(" client-id ");
            state
                .connection_client_secret
                .replace_text(" client-secret ");
            state.ai_sort_api_key.replace_text(" provider-key ");
        });
        settings_ui_mut(|ui| ui.ai_sort.provider = "openrouter".into());
        rt.frame(0.0);
        click(&mut rt, "connection-save-button");
        let Some(crate::state::BackendCommand::SaveConnectionSettings {
            client_id,
            client_secret,
            provider,
            api_key,
        }) = rt.state.pending_commands.iter().find(|command| {
            matches!(
                command,
                crate::state::BackendCommand::SaveConnectionSettings { .. }
            )
        })
        else {
            panic!("missing connection command");
        };
        assert_eq!(client_id.as_deref(), Some("client-id"));
        assert_eq!(client_secret.as_deref(), Some("client-secret"));
        assert_eq!(provider, "openrouter");
        assert_eq!(api_key.as_deref(), Some("provider-key"));
        assert!(rt.state.connection_client_id.text.is_empty());
        assert!(rt.state.connection_client_secret.text.is_empty());
        assert!(rt.state.ai_sort_api_key.text.is_empty());
    }

    #[test]
    fn changing_provider_warns_that_saved_key_will_clear() {
        let mut state = AppState::demo();
        state.ai_sort.provider = "typesafe".into();
        state.ai_sort.key_present = true;
        settings_ui_mut(|ui| ui.ai_sort.provider = "vercel".into());
        let mut rt = runtime(state);
        click(&mut rt, "connection-details-summary");
        assert!(rt.find("connection-provider-change-clears-key").is_some());
        assert!(rt.find("connection-ai-key-stored-row").is_none());
        settings_ui_mut(|ui| ui.ai_sort.provider.clear());
    }
}
