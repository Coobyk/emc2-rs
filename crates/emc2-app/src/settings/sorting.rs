use emc2_core::{
    INBOX_AUTOPILOT_TABS, InboxTab, JevProvider, jev_provider_metadata, jev_provider_of,
};
use rune::{El, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{
    card, description_text, integration_note, label_text, plain_row, segmented, setting_row,
    settings_ui, settings_ui_mut, switch_control, switch_control_disabled,
};
use crate::state::{AppState, BackendCommand};
use crate::theme::Emc2Theme;

const AI_PROVIDER_ITEMS: &[&str] = &["TypeSafe", "Vercel", "OpenRouter"];

fn rule_destination(rule: &emc2_core::Rule) -> String {
    let category = match rule.category {
        emc2_core::Category::Important => "Important",
        emc2_core::Category::Other => "Other",
    };
    let tab = rule
        .tab
        .map(|tab| match tab {
            emc2_core::InboxTab::Primary => "Primary",
            emc2_core::InboxTab::Social => "Social",
            emc2_core::InboxTab::Promotions => "Promotions",
            emc2_core::InboxTab::Newsletters => "Newsletters",
            emc2_core::InboxTab::Transactions => "Transactions",
            emc2_core::InboxTab::Updates => "Updates",
        })
        .unwrap_or("Inbox");
    format!("{tab} · {category} · relevance {}", rule.relevance)
}

fn provider_id(value: &str) -> JevProvider {
    jev_provider_of(Some(value))
}

fn provider_index(value: &str) -> usize {
    match provider_id(value) {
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

fn ai_form_snapshot(state: &AppState) -> (bool, String, bool) {
    settings_ui(|ui| {
        let unedited = ui.ai_sort.provider.trim().is_empty();
        let provider = if unedited {
            if state.ai_sort.provider.trim().is_empty() {
                "typesafe".to_string()
            } else {
                state.ai_sort.provider.clone()
            }
        } else {
            ui.ai_sort.provider.clone()
        };
        let enabled = if unedited {
            state.ai_sort.enabled
        } else {
            ui.ai_sort.enabled
        };
        (enabled, provider, ui.ai_sort.reveal_key)
    })
}

fn set_ai_provider(state: &AppState, index: usize) {
    let enabled = ai_form_snapshot(state).0;
    settings_ui_mut(|ui| {
        ui.ai_sort.provider = provider_for_index(index).to_string();
        ui.ai_sort.enabled = enabled;
    });
}

fn optional_api_key(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn save_ai_sort_settings(s: &mut AppState) {
    let (enabled, provider, _) = ai_form_snapshot(s);
    let api_key = optional_api_key(&s.ai_sort_api_key.text);
    s.pending_commands.push(BackendCommand::SaveAiSortSettings {
        enabled,
        provider,
        api_key,
    });
    s.ai_sort_api_key.replace_text("");
    settings_ui_mut(|ui| ui.ai_sort.reveal_key = false);
}

fn test_ai_sort_settings(s: &mut AppState) {
    let (_, provider, _) = ai_form_snapshot(s);
    let api_key = optional_api_key(&s.ai_sort_api_key.text);
    s.pending_commands
        .push(BackendCommand::TestAiSortSettings { provider, api_key });
    s.ai_sort_api_key.replace_text("");
}

fn ai_status_banner(state: &AppState, theme: &Emc2Theme) -> Option<El> {
    let (key, message, fill, ink) = if state.ai_sort.testing {
        (
            "sorting-ai-status-testing",
            "Testing the AI sorting connection…".to_string(),
            theme.warning_soft,
            theme.warning,
        )
    } else if let Some(error) = &state.ai_sort.last_error {
        (
            "sorting-ai-status-error",
            format!("AI sorting test failed: {error}"),
            theme.danger_soft,
            theme.danger,
        )
    } else if let Some(message) = &state.ai_sort.last_test_ok {
        (
            "sorting-ai-status-success",
            format!("AI sorting test succeeded: {message}"),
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

fn save_inbox_autopilot(s: &mut AppState, settings: emc2_core::InboxAutopilotSettings) {
    if settings.validate().is_err() {
        return;
    }
    s.inbox_autopilot = settings.clone();
    s.pending_commands
        .push(BackendCommand::SaveInboxAutopilotSettings(settings));
}

fn toggle_autopilot_enabled(s: &mut AppState) {
    let mut settings = s.inbox_autopilot.clone();
    settings.enabled = !settings.enabled;
    if settings.enabled && settings.tabs.is_empty() {
        settings.tabs = emc2_core::InboxAutopilotSettings::default().tabs;
    }
    save_inbox_autopilot(s, settings);
}

fn toggle_autopilot_tab(s: &mut AppState, tab: InboxTab) {
    let mut settings = s.inbox_autopilot.clone();
    if let Some(index) = settings.tabs.iter().position(|current| *current == tab) {
        if settings.enabled && settings.tabs.len() == 1 {
            return;
        }
        settings.tabs.remove(index);
    } else {
        settings.tabs.push(tab);
    }
    if settings.tabs.is_empty() {
        settings.enabled = false;
    }
    save_inbox_autopilot(s, settings);
}

fn autopilot_tab_label(tab: InboxTab) -> &'static str {
    match tab {
        InboxTab::Primary => "Primary",
        InboxTab::Social => "Social",
        InboxTab::Promotions => "Promotions",
        InboxTab::Newsletters => "Newsletters",
        InboxTab::Transactions => "Transactions",
        InboxTab::Updates => "Updates",
    }
}

fn autopilot_row_key(tab: InboxTab) -> &'static str {
    match tab {
        InboxTab::Social => "inbox-autopilot-tab-social",
        InboxTab::Promotions => "inbox-autopilot-tab-promotions",
        InboxTab::Newsletters => "inbox-autopilot-tab-newsletters",
        InboxTab::Transactions => "inbox-autopilot-tab-transactions",
        InboxTab::Updates => "inbox-autopilot-tab-updates",
        InboxTab::Primary => "inbox-autopilot-tab-primary",
    }
}

fn autopilot_switch_key(tab: InboxTab) -> &'static str {
    match tab {
        InboxTab::Social => "inbox-autopilot-tab-switch-social",
        InboxTab::Promotions => "inbox-autopilot-tab-switch-promotions",
        InboxTab::Newsletters => "inbox-autopilot-tab-switch-newsletters",
        InboxTab::Transactions => "inbox-autopilot-tab-switch-transactions",
        InboxTab::Updates => "inbox-autopilot-tab-switch-updates",
        InboxTab::Primary => "inbox-autopilot-tab-switch-primary",
    }
}

fn inbox_autopilot_card(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut rows = vec![setting_row(
        "inbox-autopilot-enabled-row",
        theme,
        "Handle low-value mail automatically",
        "Uses AI sorting when configured, otherwise local sorting. Only new lowest-relevance mail in the selected categories is marked handled.",
        switch_control(
            kit,
            "inbox-autopilot-enabled-switch",
            "Handle low-value mail automatically",
            state.inbox_autopilot.enabled,
            toggle_autopilot_enabled,
        ),
    )];
    rows.push(integration_note(
        "inbox-autopilot-safety-note",
        theme,
        "Primary, important, pinned and security mail, senders with rules, and correspondents never change. Handled mail stays in the provider Inbox and can return from Handled.",
    ));
    rows.push(integration_note(
        "inbox-autopilot-categories-note",
        theme,
        "Categories autopilot may handle",
    ));
    for tab in INBOX_AUTOPILOT_TABS {
        let selected = state.inbox_autopilot.tabs.contains(&tab);
        let disabled =
            !state.inbox_autopilot.enabled || (selected && state.inbox_autopilot.tabs.len() == 1);
        rows.push(setting_row(
            autopilot_row_key(tab),
            theme,
            autopilot_tab_label(tab),
            "Allow autopilot to handle new lowest-relevance mail in this category.",
            switch_control_disabled(
                kit,
                autopilot_switch_key(tab),
                autopilot_tab_label(tab),
                selected,
                disabled,
                move |s| toggle_autopilot_tab(s, tab),
            ),
        ));
    }
    card(
        "inbox-autopilot-card",
        theme,
        "Inbox autopilot",
        "Conservatively move only new low-value category mail into reversible Handled. Autopilot is off by default and skips the first import.",
        rows,
    )
}

fn ai_sorting_card(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let (enabled, provider, reveal_key) = ai_form_snapshot(state);
    let selected_provider = provider_id(&provider);
    let metadata = jev_provider_metadata(selected_provider);
    let endpoint = if state.ai_sort.endpoint.trim().is_empty() {
        metadata.endpoint.to_string()
    } else {
        state.ai_sort.endpoint.clone()
    };
    let model = if state.ai_sort.model.trim().is_empty() {
        metadata.model.to_string()
    } else {
        state.ai_sort.model.clone()
    };
    let key_input = TextInput::new(&state.ai_sort_api_key)
        .placeholder("Paste provider API key…")
        .label("AI sorting provider API key")
        .description(metadata.console)
        .width(Some(230.0))
        .secure()
        .revealed(reveal_key)
        .on_edit(|s: &mut AppState| &mut s.ai_sort_api_key);

    let mut rows = vec![
        setting_row(
            "sorting-ai-enabled-row",
            theme,
            "Remote AI sorting",
            "When off, unavailable, or missing a key, sorting falls back to the local heuristic sorter.",
            switch_control(
                kit,
                "sorting-ai-enabled-switch",
                "Remote AI sorting",
                enabled,
                |s: &mut AppState| {
                    let current = ai_form_snapshot(s).0;
                    let provider = ai_form_snapshot(s).1;
                    settings_ui_mut(|ui| {
                        ui.ai_sort.provider = provider;
                        ui.ai_sort.enabled = !current;
                    });
                },
            ),
        ),
        setting_row(
            "sorting-ai-provider-row",
            theme,
            "Provider",
            "Supported typed-answer providers. The exact provider id is saved with the settings.",
            segmented(
                kit,
                "sorting-ai-provider",
                "AI sorting provider",
                AI_PROVIDER_ITEMS,
                provider_index(&provider),
                |s, index| set_ai_provider(s, index),
            ),
        ),
        plain_row("sorting-ai-endpoint-row", theme, "Endpoint", endpoint),
        plain_row("sorting-ai-model-row", theme, "Model", model),
        plain_row(
            "sorting-ai-key-present-row",
            theme,
            "Stored key",
            if state.ai_sort.key_present {
                "Stored; never displayed"
            } else {
                "Not stored"
            },
        ),
        setting_row(
            "sorting-ai-key-row",
            theme,
            "API key",
            "Enter a replacement key. A blank key on Save keeps the stored key unchanged.",
            row()
                .key("sorting-ai-key-controls")
                .center_y()
                .gap(8.0)
                .child(key_input.build(kit).key("sorting-ai-key-input"))
                .child(
                    Button::new(if reveal_key { "Hide" } else { "Reveal" })
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press(|_: &mut AppState| {
                            settings_ui_mut(|ui| ui.ai_sort.reveal_key = !ui.ai_sort.reveal_key);
                        })
                        .build(kit)
                        .key("sorting-ai-reveal-key-button"),
                ),
        ),
        setting_row(
            "sorting-ai-actions-row",
            theme,
            "Settings actions",
            "Save encrypted settings, test the selected provider, or remove only the stored key.",
            row()
                .key("sorting-ai-action-buttons")
                .center_y()
                .gap(8.0)
                .child(
                    Button::new("Save")
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Small)
                        .on_press(save_ai_sort_settings)
                        .build(kit)
                        .key("sorting-ai-save-button"),
                )
                .child(
                    Button::new(if state.ai_sort.testing {
                        "Testing…"
                    } else {
                        "Test connection"
                    })
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .disabled(state.ai_sort.testing)
                    .on_press(test_ai_sort_settings)
                    .build(kit)
                    .key("sorting-ai-test-button"),
                )
                .child(
                    Button::new("Clear stored key")
                        .variant(ButtonVariant::Danger)
                        .control_size(ControlSize::Small)
                        .disabled(!state.ai_sort.key_present)
                        .on_press(|s: &mut AppState| {
                            s.pending_commands.push(BackendCommand::ClearAiSortKey);
                        })
                        .build(kit)
                        .key("sorting-ai-clear-key-button"),
                ),
        ),
    ];
    if let Some(status) = ai_status_banner(state, theme) {
        rows.push(status);
    }
    rows.push(integration_note(
        "sorting-ai-privacy-note",
        theme,
        "Remote classification sends bounded sender, subject and preview metadata to the selected provider. Local rules and the heuristic sorter remain the fallback when remote sorting is disabled or unavailable.",
    ));
    card(
        "sorting-provider-card",
        theme,
        "AI sorter",
        "Configure the optional typed remote sorter. Keys are write-only here and are never displayed after storage.",
        rows,
    )
}

pub(crate) fn sorting_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut rows = Vec::new();
    for rule in &state.rules {
        let id = rule.id.clone();
        let provenance = if rule.agent_id.is_some() {
            "Created by a reviewed agent proposal"
        } else {
            "Created through Teach"
        };
        rows.push(
            row()
                .key(format!("sorting-rule-{}", rule.id))
                .w_full()
                .min_h(44.0)
                .center_y()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(label_text(state.display_text(&rule.sender, None), theme))
                        .child(description_text(
                            format!(
                                "{} · {} · {}",
                                rule_destination(rule),
                                provenance,
                                state.display_text(&rule.instruction, None)
                            ),
                            theme,
                        )),
                )
                .child(
                    Button::new("Delete rule")
                        .variant(ButtonVariant::Danger)
                        .control_size(ControlSize::Small)
                        .on_press(move |s: &mut AppState| {
                            s.pending_commands
                                .push(BackendCommand::DeleteRule(id.clone()));
                        })
                        .build(kit)
                        .key(format!("delete-rule-{}", rule.id)),
                ),
        );
    }
    if rows.is_empty() {
        rows.push(setting_row(
            "sorting-empty-row",
            theme,
            "No teach rules",
            "Use Teach from a message to create sender rules.",
            el(),
        ));
    }
    rows.push(integration_note(
        "sorting-delete-gap",
        theme,
        "The backend exposes no per-command completion or rollback signal in this shell, so deletion is queued without optimistic removal; rows disappear only after the authoritative backend snapshot updates.",
    ));
    col()
        .key("settings-sorting")
        .w_full()
        .gap(14.0)
        .child(card(
            "sorting-rules-card",
            theme,
            "Teach rules",
            "Sender rules sort matching mail into tabs and categories. Instructions and sender names are redacted in privacy mode.",
            rows,
        ))
        .child(inbox_autopilot_card(state, theme, kit))
        .child(ai_sorting_card(state, theme, kit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsUiState;
    use crate::theme::ThemeConfig;
    use rune::{Cx, Key, KeyEvent};

    fn sorting_test_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), true);
        let kit = theme.to_kit();
        sorting_section(state, &theme, &kit)
    }

    fn runtime() -> rune::Runtime<AppState> {
        settings_ui_mut(|ui| *ui = SettingsUiState::default());
        rune::Runtime::new(
            AppState::demo(),
            sorting_test_view,
            (1120.0, 1500.0),
            rune::Env::new(true, 1.0),
        )
    }

    fn click_key(rt: &mut rune::Runtime<AppState>, key: &str) {
        let element = rt
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing clickable element {key}"));
        let x = element.rect[0] + element.rect[2] * 0.5;
        let y = element.rect[1] + element.rect[3] * 0.5;
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn provider_contract_uses_exact_ids_and_metadata() {
        assert_eq!(provider_for_index(0), "typesafe");
        assert_eq!(provider_for_index(1), "vercel");
        assert_eq!(provider_for_index(2), "openrouter");
        assert_eq!(provider_index("typesafe"), 0);
        assert_eq!(provider_index("vercel"), 1);
        assert_eq!(provider_index("openrouter"), 2);
        let metadata = jev_provider_metadata(provider_id("openrouter"));
        assert_eq!(
            metadata.endpoint,
            "https://openrouter.ai/api/alpha/decisions"
        );
        assert_eq!(metadata.model, "typesafe/jev-1.13");
    }

    #[test]
    fn ai_card_renders_controls_and_never_exposes_key_text() {
        let mut rt = runtime();
        rt.update(|state, _| state.ai_sort_api_key.replace_text("secret-test-key"));
        rt.frame(0.0);
        for key in [
            "sorting-provider-card",
            "sorting-ai-enabled-switch",
            "sorting-ai-provider",
            "sorting-ai-endpoint-row",
            "sorting-ai-model-row",
            "sorting-ai-key-present-row",
            "sorting-ai-key-input",
            "sorting-ai-reveal-key-button",
            "sorting-ai-save-button",
            "sorting-ai-test-button",
            "sorting-ai-clear-key-button",
        ] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
        assert!(
            !rt.accessibility_json()
                .to_string()
                .contains("secret-test-key")
        );
    }

    #[test]
    fn save_trims_key_sends_command_and_clears_secret_edit() {
        let mut rt = runtime();
        settings_ui_mut(|ui| {
            ui.ai_sort.enabled = true;
            ui.ai_sort.provider = "vercel".into();
        });
        rt.update(|state, _| state.ai_sort_api_key.replace_text("  provider-secret  "));
        rt.frame(0.0);
        click_key(&mut rt, "sorting-ai-save-button");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SaveAiSortSettings { enabled: true, provider, api_key: Some(key) }
                if provider == "vercel" && key == "provider-secret"
        )));
        assert!(rt.state.ai_sort_api_key.text.is_empty());
    }

    #[test]
    fn save_blank_key_sends_none_and_test_uses_selected_provider() {
        let mut rt = runtime();
        settings_ui_mut(|ui| {
            ui.ai_sort.enabled = false;
            ui.ai_sort.provider = "openrouter".into();
        });
        rt.update(|state, _| state.ai_sort_api_key.replace_text("   "));
        rt.frame(0.0);
        click_key(&mut rt, "sorting-ai-save-button");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SaveAiSortSettings { enabled: false, provider, api_key: None }
                if provider == "openrouter"
        )));
        rt.update(|state, _| state.ai_sort_api_key.replace_text("test-secret"));
        rt.frame(0.0);
        click_key(&mut rt, "sorting-ai-test-button");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::TestAiSortSettings { provider, api_key: Some(key) }
                if provider == "openrouter" && key == "test-secret"
        )));
    }

    #[test]
    fn clear_stored_key_queues_clear_command() {
        let mut rt = runtime();
        rt.update(|state, _| state.ai_sort.key_present = true);
        rt.frame(0.0);
        click_key(&mut rt, "sorting-ai-clear-key-button");
        assert!(
            rt.state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::ClearAiSortKey))
        );
    }

    #[test]
    fn status_feedback_has_testing_error_and_success_landmarks() {
        for (key, update) in [
            ("sorting-ai-status-testing", "testing"),
            ("sorting-ai-status-error", "error"),
            ("sorting-ai-status-success", "success"),
        ] {
            let mut rt = runtime();
            rt.update(|state, _| match update {
                "testing" => state.ai_sort.testing = true,
                "error" => state.ai_sort.last_error = Some("synthetic failure".into()),
                _ => state.ai_sort.last_test_ok = Some("synthetic success".into()),
            });
            rt.frame(0.0);
            assert!(rt.find(key).is_some(), "missing {key}");
        }
    }

    #[test]
    fn typing_in_secret_input_round_trips_into_ai_form_and_clears_bridge() {
        let mut rt = runtime();
        rt.frame(0.0);
        click_key(&mut rt, "sorting-ai-key-input");
        rt.key(KeyEvent::from(Key::Text("x".into())));
        rt.frame(0.0);
        assert_eq!(rt.state.ai_sort_api_key.text, "x");
        assert!(rt.state.connect_form.oauth_client_secret.text.is_empty());
    }
    #[test]
    fn autopilot_card_renders_and_toggle_queues_valid_settings() {
        let mut rt = runtime();
        rt.frame(0.0);
        for key in [
            "inbox-autopilot-card",
            "inbox-autopilot-enabled-switch",
            "inbox-autopilot-tab-switch-social",
            "inbox-autopilot-tab-switch-promotions",
            "inbox-autopilot-tab-switch-newsletters",
            "inbox-autopilot-tab-switch-transactions",
            "inbox-autopilot-tab-switch-updates",
        ] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
        click_key(&mut rt, "inbox-autopilot-enabled-switch");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SaveInboxAutopilotSettings(settings)
                if settings.enabled
                    && settings.tabs == vec![InboxTab::Newsletters, InboxTab::Promotions]
        )));
        assert!(rt.state.inbox_autopilot.enabled);
    }

    #[test]
    fn autopilot_keeps_one_enabled_category_and_rejects_invalid_commands() {
        let mut rt = runtime();
        rt.update(|state, _| {
            state.inbox_autopilot.enabled = true;
            state.inbox_autopilot.tabs = vec![InboxTab::Newsletters, InboxTab::Promotions];
        });
        rt.frame(0.0);
        click_key(&mut rt, "inbox-autopilot-tab-switch-promotions");
        assert_eq!(rt.state.inbox_autopilot.tabs, vec![InboxTab::Newsletters]);
        let command_count = rt.state.pending_commands.len();
        click_key(&mut rt, "inbox-autopilot-tab-switch-newsletters");
        assert_eq!(rt.state.inbox_autopilot.tabs, vec![InboxTab::Newsletters]);
        assert_eq!(rt.state.pending_commands.len(), command_count);
    }
}
