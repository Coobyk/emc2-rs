use rune::{El, col};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::{card, integration_note, plain_row, setting_row};
use crate::state::{AppState, NavRoute, WorkView};
use crate::theme::Emc2Theme;

pub(crate) fn agents_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    col()
        .key("settings-ai-agents")
        .w_full()
        .gap(14.0)
        .child(card(
            "ai-agents-card",
            theme,
            "AI and agents",
            "Local agents propose exact actions; nothing mutates mail without review.",
            vec![
                setting_row(
                    "agent-review-link-row",
                    theme,
                    "Agent review",
                    "Review pending send, draft, archive and read proposals.",
                    Button::new("Open agent review")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut AppState| {
                            s.route = NavRoute::Work(WorkView::AgentReview)
                        })
                        .build(kit)
                        .key("open-agent-review-button"),
                ),
                plain_row(
                    "agent-proposals-row",
                    theme,
                    "Pending proposals",
                    state.proposals.len().to_string(),
                ),
                plain_row(
                    "agent-local-permissions-row",
                    theme,
                    "Local creation permissions",
                    "Off by default",
                ),
                plain_row(
                    "agent-execution-row",
                    theme,
                    "Execution model",
                    "Exact proposal review required; agents never send directly",
                ),
                integration_note(
                    "ai-management-gap",
                    theme,
                    "Provider keys, grant lifecycle, automation scheduling and scoped client configuration require assistant backend contracts that are not present in the current AppState/BackendCommand API. They are not rendered as fake editable controls.",
                ),
            ],
        ))
}
