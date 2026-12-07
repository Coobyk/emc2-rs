use emc2_core::{INBOX_AUTOPILOT_TABS, InboxTab};
use rune::{El, TextStyle, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::{
    card, description_text, integration_note, label_text, setting_row, settings_ui,
    settings_ui_mut, switch_control, switch_control_disabled,
};
use crate::state::{AppState, BackendCommand, SettingsScopeSection};
use crate::theme::Emc2Theme;

fn tab_label(tab: InboxTab) -> &'static str {
    match tab {
        InboxTab::Primary => "Primary",
        InboxTab::Social => "Social",
        InboxTab::Promotions => "Promotions",
        InboxTab::Newsletters => "Newsletters",
        InboxTab::Transactions => "Transactions",
        InboxTab::Updates => "Updates",
    }
}

fn rule_destination(rule: &emc2_core::Rule) -> String {
    if let Some(tab) = rule.tab {
        format!("Routed to {}", tab_label(tab))
    } else if rule.category == emc2_core::Category::Important {
        "Pinned to Primary".into()
    } else {
        "Sorted by type".into()
    }
}

fn relevance_label(relevance: u8) -> &'static str {
    match relevance {
        1 => "low",
        3 => "high",
        _ => "medium",
    }
}
fn save_inbox_autopilot(s: &mut AppState, settings: emc2_core::InboxAutopilotSettings) {
    if settings.validate().is_err() {
        return;
    }
    s.perform_scoped_with_copy(
        crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Sorting),
        BackendCommand::SaveInboxAutopilotSettings(settings),
        "Inbox autopilot saved.",
    );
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
        let disabled = state.settings_scope_busy(SettingsScopeSection::Sorting)
            || !state.inbox_autopilot.enabled
            || (selected && state.inbox_autopilot.tabs.len() == 1);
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

pub(crate) fn sorting_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut rows = Vec::new();
    for rule in &state.rules {
        let id = rule.id.clone();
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
                                "{}{}{} · {} relevance",
                                rule_destination(rule),
                                if rule.agent_id.is_some() {
                                    " · Set by an assistant"
                                } else {
                                    ""
                                },
                                state.display_text(&rule.sender, None),
                                relevance_label(rule.relevance),
                            ),
                            theme,
                        )),
                )
                .child(
                    Button::new("Remove")
                        .variant(ButtonVariant::Danger)
                        .control_size(ControlSize::Small)
                        .disabled(state.settings_scope_busy(SettingsScopeSection::Sorting))
                        .on_press(move |s: &mut AppState| {
                            s.perform_scoped_with_copy(
                                crate::state::ActionScope::Settings(
                                    crate::state::SettingsScopeSection::Sorting,
                                ),
                                BackendCommand::DeleteRule(id.clone()),
                                "Rule removed. Local sorting reapplied.",
                            );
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
            "No sender rules yet.",
            "Press m on any email to teach Emc² how to sort that sender.",
            el(),
        ));
    }
    rows.push(integration_note(
        "sorting-delete-gap",
        theme,
        "The backend exposes no per-command completion or rollback signal in this shell, so deletion is queued without optimistic removal; rows disappear only after the authoritative backend snapshot updates.",
    ));
    let provider = emc2_core::jev_provider_metadata(emc2_core::jev_provider_of(Some(
        state.ai_sort.provider.as_str(),
    )));
    let details = format!(
        "{} Sender rules take priority. Use Teach on any email to correct it.",
        if state.ai_sort.key_present {
            format!(
                "AI sorting is configured for Jev through {}. Sender, subject and preview text of new mail are sent to that provider.",
                provider.name
            )
        } else {
            "Local sorting is on. Optional AI sorting keys are under Google and connections.".into()
        }
    );
    let details_open = settings_ui(|ui| ui.sorting_details_open);
    let mut details_disclosure = col().key("sorting-details").w_full().gap(6.0).child(
        row()
            .key("sorting-details-summary")
            .label(if details_open {
                "Hide sorting details"
            } else {
                "Show sorting details"
            })
            .role("button")
            .focusable(true)
            .w_full()
            .min_h(28.0)
            .center_y()
            .gap(6.0)
            .on_press(|_: &mut AppState| {
                settings_ui_mut(|ui| ui.sorting_details_open = !ui.sorting_details_open);
            })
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
            )
            .child(
                text("Sorting details")
                    .font(TextStyle::new(13.0, 500.0).lh(17.0))
                    .color(theme.text),
            ),
    );
    if details_open {
        details_disclosure =
            details_disclosure.child(integration_note("sorting-details-note", theme, &details));
    }
    col()
        .key("settings-sorting")
        .w_full()
        .gap(14.0)
        .child(details_disclosure)
        .child(inbox_autopilot_card(state, theme, kit))
        .child(card(
            "sorting-rules-card",
            theme,
            "Teach rules",
            "Sender rules sort matching mail into tabs and categories. Instructions and sender names are redacted in privacy mode.",
            rows,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeConfig;
    use rune::Cx;

    fn sorting_test_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), true);
        let kit = theme.to_kit();
        sorting_section(state, &theme, &kit)
    }

    fn runtime() -> rune::Runtime<AppState> {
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
        assert!(
            !rt.state.inbox_autopilot.enabled,
            "autopilot saves are not optimistic; the snapshot carries the change back"
        );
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
        assert!(
            rt.state.pending_commands.iter().any(|command| matches!(
                command,
                BackendCommand::SaveInboxAutopilotSettings(settings)
                    if settings.tabs == vec![InboxTab::Newsletters]
            )),
            "the tab toggle submits the validated narrowing"
        );
        assert_eq!(
            rt.state.inbox_autopilot.tabs,
            vec![InboxTab::Newsletters, InboxTab::Promotions],
            "autopilot saves are not optimistic"
        );
        let command_count = rt.state.pending_commands.len();
        click_key(&mut rt, "inbox-autopilot-tab-switch-newsletters");
        assert_eq!(
            rt.state.inbox_autopilot.tabs,
            vec![InboxTab::Newsletters, InboxTab::Promotions]
        );
        assert_eq!(
            rt.state.pending_commands.len(),
            command_count,
            "a scoped save in flight blocks further autopilot toggles"
        );
    }
}
