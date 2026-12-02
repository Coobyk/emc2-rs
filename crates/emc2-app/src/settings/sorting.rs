use rune::{El, col, el, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::{card, description_text, integration_note, label_text, plain_row, setting_row};
use crate::state::{AppState, BackendCommand};
use crate::theme::Emc2Theme;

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
    col().key("settings-sorting").w_full().gap(14.0)
        .child(card("sorting-rules-card", theme, "Teach rules", "Sender rules sort matching mail into tabs and categories. Instructions and sender names are redacted in privacy mode.", rows))
        .child(card("sorting-provider-card", theme, "AI sorter", "Sorting can use local heuristics or a configured AI provider.", vec![
            plain_row("sorter-provider-row", theme, "Provider", "Local heuristic sorter"),
            plain_row("sorter-privacy-row", theme, "Data handling", "Rules are reviewed locally before use; remote AI sorting is not configured in this build."),
        ]))
}
