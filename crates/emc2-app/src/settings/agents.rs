use emc2_core::{AgentTool, open_code_config_preview};
use rune::{El, col, el, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Switch, TextInput};

use super::{
    card, description_text, integration_note, label_text, plain_row, setting_row, settings_ui,
    settings_ui_mut,
};
use crate::state::{AgentGrantSummary, AppState, BackendCommand, NavRoute, WorkView};
use crate::theme::Emc2Theme;

const AGENT_TOOLS: [AgentTool; 15] = [
    AgentTool::ListAccounts,
    AgentTool::ListEmails,
    AgentTool::SearchEmails,
    AgentTool::ReadEmail,
    AgentTool::GetThread,
    AgentTool::ReplyToEmail,
    AgentTool::ArchiveEmail,
    AgentTool::MarkRead,
    AgentTool::ProposeDraft,
    AgentTool::ListProjects,
    AgentTool::ListCommitments,
    AgentTool::CreateProject,
    AgentTool::TrackCommitment,
    AgentTool::MarkHandled,
    AgentTool::ManageInboxRules,
];

fn tool_id(tool: AgentTool) -> &'static str {
    match tool {
        AgentTool::ListAccounts => "list_accounts",
        AgentTool::ListEmails => "list_emails",
        AgentTool::SearchEmails => "search_emails",
        AgentTool::ReadEmail => "read_email",
        AgentTool::GetThread => "get_thread",
        AgentTool::ReplyToEmail => "reply_to_email",
        AgentTool::ArchiveEmail => "archive_email",
        AgentTool::MarkRead => "mark_read",
        AgentTool::ProposeDraft => "propose_draft",
        AgentTool::ListProjects => "list_projects",
        AgentTool::ListCommitments => "list_commitments",
        AgentTool::CreateProject => "create_project",
        AgentTool::TrackCommitment => "track_commitment",
        AgentTool::MarkHandled => "mark_handled",
        AgentTool::ManageInboxRules => "manage_inbox_rules",
    }
}

fn tool_label(tool: AgentTool) -> &'static str {
    match tool {
        AgentTool::ListAccounts => "List accounts",
        AgentTool::ListEmails => "List emails",
        AgentTool::SearchEmails => "Search emails",
        AgentTool::ReadEmail => "Read email",
        AgentTool::GetThread => "Get thread",
        AgentTool::ReplyToEmail => "Reply to email",
        AgentTool::ArchiveEmail => "Archive email",
        AgentTool::MarkRead => "Mark read",
        AgentTool::ProposeDraft => "Propose draft",
        AgentTool::ListProjects => "List projects",
        AgentTool::ListCommitments => "List commitments",
        AgentTool::CreateProject => "Create project",
        AgentTool::TrackCommitment => "Track commitment",
        AgentTool::MarkHandled => "Mark handled",
        AgentTool::ManageInboxRules => "Manage inbox rules",
    }
}

fn tool_access(tool: AgentTool) -> &'static str {
    match tool {
        AgentTool::ReplyToEmail => "send/write",
        AgentTool::ArchiveEmail
        | AgentTool::MarkRead
        | AgentTool::ProposeDraft
        | AgentTool::CreateProject
        | AgentTool::TrackCommitment
        | AgentTool::MarkHandled
        | AgentTool::ManageInboxRules => "write",
        AgentTool::ListAccounts
        | AgentTool::ListEmails
        | AgentTool::SearchEmails
        | AgentTool::ReadEmail
        | AgentTool::GetThread
        | AgentTool::ListProjects
        | AgentTool::ListCommitments => "read",
    }
}

fn tool_summary(tool: AgentTool) -> String {
    format!("{} · {}", tool_label(tool), tool_access(tool))
}

fn tool_name_from_id(id: &str) -> String {
    AGENT_TOOLS
        .iter()
        .copied()
        .find(|tool| tool_id(*tool) == id)
        .map(tool_summary)
        .unwrap_or_else(|| format!("Unknown tool {id}"))
}

fn account_label(state: &AppState, account_id: &str) -> String {
    state
        .accounts
        .iter()
        .find(|account| account.id == account_id)
        .map(|account| {
            let label = account.name.as_deref().unwrap_or(account.email.as_str());
            if label == account.email {
                state.display_text(&account.email, None)
            } else {
                format!(
                    "{} · {}",
                    state.display_text(label, None),
                    state.display_text(&account.email, None)
                )
            }
        })
        .unwrap_or_else(|| format!("Unavailable account {account_id}"))
}

fn grant_account_scope(state: &AppState, grant: &AgentGrantSummary) -> String {
    if grant.account_ids.is_empty() {
        return "No accounts; this grant has no account access".into();
    }
    let known_accounts = grant
        .account_ids
        .iter()
        .all(|id| state.accounts.iter().any(|account| &account.id == id));
    let covers_accounts = !state.accounts.is_empty()
        && state
            .accounts
            .iter()
            .all(|account| grant.account_ids.contains(&account.id));
    if known_accounts && covers_accounts {
        "All accounts".into()
    } else {
        grant
            .account_ids
            .iter()
            .map(|id| account_label(state, id))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn reset_agent_grant_form(s: &mut AppState) {
    s.agent_grant_name.replace_text("");
    settings_ui_mut(|ui| {
        ui.agent_grant.editing_id = None;
        ui.agent_grant.selected_accounts.clear();
        ui.agent_grant.selected_tools.clear();
    });
}

fn begin_edit_grant(s: &mut AppState, grant: AgentGrantSummary) {
    s.agent_grant_name.replace_text(&grant.name);
    settings_ui_mut(|ui| {
        ui.agent_grant.editing_id = Some(grant.id);
        ui.agent_grant.selected_accounts = grant.account_ids;
        ui.agent_grant.selected_tools = grant.tools;
        ui.agent_grant.confirm_delete_id = None;
    });
}

fn submit_agent_grant(s: &mut AppState) {
    let name = s.agent_grant_name.text.trim().to_string();
    let (editing_id, account_ids, tools) = settings_ui(|ui| {
        (
            ui.agent_grant.editing_id.clone(),
            ui.agent_grant.selected_accounts.clone(),
            ui.agent_grant.selected_tools.clone(),
        )
    });
    if name.is_empty() || tools.is_empty() {
        return;
    }
    if let Some(id) = editing_id {
        s.pending_commands.push(BackendCommand::UpdateAgentGrant {
            id,
            name,
            account_ids,
            tools,
        });
    } else {
        s.pending_commands.push(BackendCommand::CreateAgentGrant {
            name,
            account_ids,
            tools,
        });
    }
    reset_agent_grant_form(s);
}

fn cancel_agent_grant_edit(s: &mut AppState) {
    reset_agent_grant_form(s);
}

fn toggle_value(values: &mut Vec<String>, value: String) {
    if let Some(index) = values.iter().position(|item| item == &value) {
        values.remove(index);
    } else {
        values.push(value);
    }
}

fn grant_row(state: &AppState, theme: &Emc2Theme, kit: &Kit, grant: &AgentGrantSummary) -> El {
    let id = grant.id.clone();
    let edit_grant = grant.clone();
    let rotate_id = id.clone();
    let revoke_id = id.clone();
    let confirm_id = id.clone();
    let confirming =
        settings_ui(|ui| ui.agent_grant.confirm_delete_id.as_deref() == Some(id.as_str()));
    let setup_open = settings_ui(|ui| ui.agent_grant.open_setup_id.as_deref() == Some(id.as_str()));
    let setup_toggle_id = id.clone();
    let copy_setup_id = id.clone();
    let setup_id = id.clone();
    let replace_setup_id = id.clone();
    let cancel_replace_id = id.clone();
    let tools = if grant.tools.is_empty() {
        "No tools".into()
    } else {
        grant
            .tools
            .iter()
            .map(|tool| tool_name_from_id(tool))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut panel = col()
        .key(format!("agent-grant-row-{id}"))
        .w_full()
        .gap(6.0)
        .child(
            row()
                .key("agent-grant-main-row")
                .w_full()
                .min_h(44.0)
                .center_y()
                .gap(12.0)
                .child(
                    col()
                        .key("agent-grant-copy")
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(label_text(state.display_text(&grant.name, None), theme))
                        .child(description_text(
                            format!(
                                "Created {} · {} · {}",
                                grant.created_at,
                                grant_account_scope(state, grant),
                                tools
                            ),
                            theme,
                        )),
                )
                .child(
                    Button::new("Edit")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .on_press(move |s: &mut AppState| begin_edit_grant(s, edit_grant.clone()))
                        .build(kit)
                        .key(format!("edit-agent-grant-{id}")),
                )
                .child(
                    Button::new("Rotate token")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .help("Queue token rotation. The backend copies the replacement secret to the clipboard for 90 seconds.")
                        .on_press(move |s: &mut AppState| {
                            s.pending_commands.push(BackendCommand::RotateAgentGrantToken {
                                id: rotate_id.clone(),
                            });
                        })
                        .build(kit)
                        .key(format!("rotate-agent-grant-{id}")),
                )
                .child(
                    Button::new(if confirming { "Revoking…" } else { "Revoke" })
                        .variant(ButtonVariant::Danger)
                        .control_size(ControlSize::Small)
                        .disabled(confirming)
                        .on_press(move |_: &mut AppState| {
                            settings_ui_mut(|ui| {
                                ui.agent_grant.confirm_delete_id = Some(revoke_id.clone())
                            });
                        })
                        .build(kit)
                        .key(format!("revoke-agent-grant-{id}")),
                ),
        )
        .child(
            row()
                .key(format!("agent-opencode-toggle-row-{id}"))
                .w_full()
                .child(
                    Button::new(if setup_open {
                        "Hide OpenCode setup"
                    } else {
                        "Connect OpenCode or another agent"
                    })
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(move |_: &mut AppState| {
                        settings_ui_mut(|ui| {
                            ui.agent_grant.open_setup_id = if ui.agent_grant.open_setup_id.as_deref()
                                == Some(setup_toggle_id.as_str())
                            {
                                None
                            } else {
                                Some(setup_toggle_id.clone())
                            };
                        });
                    })
                    .build(kit)
                    .key(format!("toggle-opencode-setup-{id}")),
                ),
        );
    if setup_open {
        panel = panel.child(
            col()
                .key(format!("agent-opencode-setup-panel-{id}"))
                .w_full()
                .padding(10.0)
                .gap(8.0)
                .radius(8.0)
                .fill(theme.raised)
                .border(1.0, theme.line)
                .child(description_text(
                    "Connects OpenCode to this assistant and its selected permissions. One-button setup edits only the user-level mcp.emc2 entry, keeps other settings and comments, and saves a private backup before replacing an entry. Never use a project config. Keep the app running, restart OpenCode and run opencode mcp list.",
                    theme,
                ))
                .child(
                    Button::new(if state.mcp.enabled {
                        "Set up OpenCode"
                    } else {
                        "Enable MCP and set up OpenCode"
                    })
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Small)
                        .on_press(move |s: &mut AppState| {
                            s.pending_commands.push(BackendCommand::SetupOpenCode {
                                id: setup_id.clone(),
                                replace_confirmed: false,
                            });
                        })
                        .build(kit)
                        .key(format!("setup-opencode-{id}")),
                )
                .child(if state.opencode_setup_saved_id.as_deref() == Some(id.as_str()) {
                    description_text("Setup saved. Restart OpenCode on this computer.", theme)
                } else {
                    el().key(format!("opencode-saved-empty-{id}")).h(0.0).w(0.0).a11y_hidden()
                })
                .child(if state.opencode_replace_confirmation.as_deref() == Some(id.as_str()) {
                    col()
                        .key(format!("opencode-replace-confirm-{id}"))
                        .w_full()
                        .gap(6.0)
                        .padding(8.0)
                        .radius(8.0)
                        .fill(theme.warning_soft)
                        .border(1.0, theme.warning)
                        .child(label_text("Replace the existing emc2 entry?", theme))
                        .child(description_text(
                            "OpenCode already has a different mcp.emc2 entry. Continuing replaces only that entry after keeping a private backup.",
                            theme,
                        ))
                        .child(
                            row()
                                .key("opencode-replace-actions")
                                .gap(8.0)
                                .child(
                                    Button::new("Replace entry")
                                        .variant(ButtonVariant::Danger)
                                        .control_size(ControlSize::Small)
                                        .on_press(move |s: &mut AppState| {
                                            s.pending_commands.push(BackendCommand::SetupOpenCode {
                                                id: replace_setup_id.clone(),
                                                replace_confirmed: true,
                                            });
                                            s.opencode_replace_confirmation = None;
                                        })
                                        .build(kit)
                                        .key("opencode-confirm-replace"),
                                )
                                .child(
                                    Button::new("Use manual setup")
                                        .variant(ButtonVariant::Outline)
                                        .control_size(ControlSize::Small)
                                        .on_press(move |s: &mut AppState| {
                                            if s.opencode_replace_confirmation.as_deref() == Some(cancel_replace_id.as_str()) {
                                                s.opencode_replace_confirmation = None;
                                            }
                                        })
                                        .build(kit)
                                        .key("opencode-cancel-replace"),
                                ),
                        )
                } else {
                    el().key(format!("opencode-replace-empty-{id}")).h(0.0).w(0.0).a11y_hidden()
                })
                .child(label_text("Advanced: manual setup", theme))
                .child(description_text(
                    "If one-button setup is unavailable and you have no user config yet, save the copied JSON as one (~/.config/opencode/opencode.json, or an existing opencode.jsonc). If you already have one, add only the copied mcp.emc2 entry to its mcp object, never the whole root.",
                    theme,
                ))
                .child(description_text(open_code_config_preview(), theme))
                .child(
                    row()
                        .key(format!("agent-opencode-copy-row-{id}"))
                        .gap(8.0)
                        .center_y()
                        .child(
                            Button::new("Copy OpenCode config")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Small)
                                .on_press(move |s: &mut AppState| {
                                    s.pending_commands.push(BackendCommand::CopyOpenCodeConfig {
                                        id: copy_setup_id.clone(),
                                    });
                                })
                                .build(kit)
                                .key(format!("copy-opencode-config-{id}")),
                        )
                        .child(description_text(
                            "The copied config contains this grant credential. Keep it private; the secure clipboard copy expires after 90 seconds.",
                            theme,
                        )),
                ),
        );
    }
    if confirming {
        panel = panel.child(
            col()
                .key(format!("confirm-revoke-agent-grant-panel-{id}"))
                .w_full()
                .padding(10.0)
                .gap(8.0)
                .radius(8.0)
                .fill(theme.danger_soft)
                .border(1.0, theme.danger)
                .child(label_text("Revoke this agent grant?", theme))
                .child(description_text(
                    "The bearer token stops authenticating after the backend deletes the grant. Mailbox data is not deleted.",
                    theme,
                ))
                .child(
                    row()
                        .key("agent-grant-revoke-actions")
                        .gap(8.0)
                        .child(
                            Button::new("Confirm revoke")
                                .variant(ButtonVariant::Danger)
                                .control_size(ControlSize::Small)
                                .on_press(move |s: &mut AppState| {
                                    s.pending_commands.push(BackendCommand::DeleteAgentGrant {
                                        id: confirm_id.clone(),
                                    });
                                    if settings_ui(|ui| {
                                        ui.agent_grant.editing_id.as_deref()
                                            == Some(confirm_id.as_str())
                                    }) {
                                        reset_agent_grant_form(s);
                                    }
                                    settings_ui_mut(|ui| ui.agent_grant.confirm_delete_id = None);
                                })
                                .build(kit)
                                .key(format!("confirm-revoke-agent-grant-{id}")),
                        )
                        .child(
                            Button::new("Cancel")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Small)
                                .on_press(move |_: &mut AppState| {
                                    settings_ui_mut(|ui| ui.agent_grant.confirm_delete_id = None);
                                })
                                .build(kit)
                                .key(format!("cancel-revoke-agent-grant-{id}")),
                        ),
                ),
        );
    }
    panel
}

fn account_toggles(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut toggles = col().key("agent-grant-account-toggles").gap(6.0);
    if state.accounts.is_empty() {
        return toggles.child(description_text(
            "Connect an account before a grant can access mail.",
            theme,
        ));
    }
    for account in &state.accounts {
        let id = account.id.clone();
        let checked = settings_ui(|ui| ui.agent_grant.selected_accounts.contains(&id));
        let label = account_label(state, &account.id);
        let key = format!("agent-grant-account-toggle-{id}");
        toggles = toggles.child(
            Switch::new(checked)
                .label(label)
                .control_size(ControlSize::Small)
                .on_toggle(move |_: &mut AppState| {
                    settings_ui_mut(|ui| {
                        toggle_value(&mut ui.agent_grant.selected_accounts, id.clone())
                    });
                })
                .build(kit)
                .key(key),
        );
    }
    toggles
}

fn tool_toggles(kit: &Kit) -> El {
    let mut toggles = col().key("agent-grant-tool-toggles").gap(6.0);
    for tool in AGENT_TOOLS {
        let id = tool_id(tool);
        let checked = settings_ui(|ui| ui.agent_grant.selected_tools.iter().any(|tool| tool == id));
        toggles = toggles.child(
            Switch::new(checked)
                .label(tool_summary(tool))
                .control_size(ControlSize::Small)
                .on_toggle(move |_: &mut AppState| {
                    settings_ui_mut(|ui| {
                        toggle_value(&mut ui.agent_grant.selected_tools, id.into())
                    });
                })
                .build(kit)
                .key(format!("agent-grant-tool-toggle-{id}")),
        );
    }
    toggles
}

fn grant_form(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let (editing, selected_tools) = settings_ui(|ui| {
        (
            ui.agent_grant.editing_id.clone(),
            ui.agent_grant.selected_tools.clone(),
        )
    });
    let name_blank = state.agent_grant_name.text.trim().is_empty();
    let submit_disabled = name_blank || selected_tools.is_empty();
    let heading = if editing.is_some() {
        "Edit grant"
    } else {
        "Create grant"
    };
    let submit_label = if editing.is_some() {
        "Save changes"
    } else {
        "Create grant"
    };
    let mut rows = vec![
        setting_row(
            "agent-grant-name-row",
            theme,
            "Grant name",
            "A local label for the assistant or client using this bearer token.",
            TextInput::new(&state.agent_grant_name)
                .placeholder("Assistant name…")
                .label("Grant name")
                .width(Some(260.0))
                .on_edit(|s: &mut AppState| &mut s.agent_grant_name)
                .build(kit)
                .key("agent-grant-name-input"),
        ),
        setting_row(
            "agent-grant-accounts-row",
            theme,
            "Account scope",
            "Exact accounts only. An empty account scope has no account access; it never means all accounts.",
            account_toggles(state, theme, kit),
        ),
        setting_row(
            "agent-grant-tools-row",
            theme,
            "Tool scope",
            "Choose exact MCP tools. Send/write and write permissions can create drafts, local work or mailbox-state changes.",
            tool_toggles(kit),
        ),
        setting_row(
            "agent-grant-submit-row",
            theme,
            heading,
            if submit_disabled {
                "Enter a grant name and choose at least one tool."
            } else {
                "Queue the grant change for encrypted backend persistence."
            },
            row()
                .key("agent-grant-form-actions")
                .gap(8.0)
                .child(
                    Button::new(submit_label)
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Small)
                        .disabled(submit_disabled)
                        .on_press(submit_agent_grant)
                        .build(kit)
                        .key("save-agent-grant-button"),
                )
                .child(
                    Button::new("Cancel")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .disabled(editing.is_none())
                        .on_press(cancel_agent_grant_edit)
                        .build(kit)
                        .key("cancel-agent-grant-edit-button"),
                ),
        ),
        integration_note(
            "agent-token-security-note",
            theme,
            "Grant tokens are never displayed in plaintext. Creating a grant or rotating its token makes the backend copy the new bearer token to the clipboard for 90 seconds; store it in the client you trust and rotate it again if exposure is uncertain.",
        ),
    ];
    if editing.is_some() {
        rows.push(integration_note(
            "agent-grant-edit-note",
            theme,
            "Saving changes keeps the current bearer token valid. Use Rotate token separately when the client secret must change.",
        ));
    }
    card(
        "agent-grant-form-card",
        theme,
        heading,
        "Create or update an exact account/tool-scoped assistant grant.",
        rows,
    )
}

pub(crate) fn agents_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut grant_rows: Vec<El> = state
        .agent_grants
        .iter()
        .map(|grant| grant_row(state, theme, kit, grant))
        .collect();
    if state.agent_grants.is_empty() {
        grant_rows.push(setting_row(
            "agent-grants-empty-row",
            theme,
            "No agent grants",
            "Create a grant before connecting an assistant through MCP.",
            el(),
        ));
    }
    grant_rows.push(integration_note(
        "agent-grant-scope-note",
        theme,
        "Grant account scopes are exact. Removing every account leaves the grant unable to access accounts rather than widening it to all accounts.",
    ));

    col()
        .key("settings-agent-grants")
        .w_full()
        .gap(14.0)
        .child(card(
            "ai-agents-card",
            theme,
            "AI and agents",
            "Local agents propose exact actions; nothing mutates mail without review unless its local creation tool is explicitly granted.",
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
                    "Off unless explicitly granted below",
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
                    "Agent grant creation, editing, revocation, token rotation and manual and one-click OpenCode client configuration are wired here. External AI provider keys and automation scheduling are not yet modeled in the current backend contract, so they are not rendered as fake editable controls.",
                ),
            ],
        ))
        .child(card(
            "agent-grants-card",
            theme,
            "Existing grants",
            "Revoke or rotate backend-held bearer tokens without displaying them.",
            grant_rows,
        ))
        .child(grant_form(state, theme, kit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsUiState;
    use crate::theme::ThemeConfig;
    use rune::{Cx, Key, KeyEvent};

    fn test_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), true);
        let kit = theme.to_kit();
        agents_section(state, &theme, &kit)
    }

    fn runtime() -> rune::Runtime<AppState> {
        settings_ui_mut(|ui| *ui = SettingsUiState::default());
        rune::Runtime::new(
            AppState::demo(),
            test_view,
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

    fn demo_grant(state: &AppState) -> AgentGrantSummary {
        AgentGrantSummary {
            id: "grant-1".into(),
            name: "Synthetic assistant".into(),
            account_ids: state
                .accounts
                .iter()
                .map(|account| account.id.clone())
                .collect(),
            tools: vec!["list_accounts".into(), "archive_email".into()],
            created_at: "2026-01-02T03:04:05Z".into(),
        }
    }

    #[test]
    fn tool_inventory_uses_wire_names_and_marks_writes() {
        assert_eq!(tool_id(AgentTool::ReplyToEmail), "reply_to_email");
        assert_eq!(tool_access(AgentTool::ReplyToEmail), "send/write");
        assert_eq!(tool_access(AgentTool::ArchiveEmail), "write");
        assert_eq!(tool_access(AgentTool::ReadEmail), "read");
        assert!(AGENT_TOOLS.contains(&AgentTool::ManageInboxRules));
    }

    #[test]
    fn empty_account_scope_is_not_reported_as_all_accounts() {
        let state = AppState::demo();
        let grant = AgentGrantSummary {
            id: "grant".into(),
            name: "Grant".into(),
            account_ids: Vec::new(),
            tools: vec!["list_accounts".into()],
            created_at: "now".into(),
        };
        assert!(grant_account_scope(&state, &grant).starts_with("No accounts"));
        let all = demo_grant(&state);
        assert_eq!(grant_account_scope(&state, &all), "All accounts");
    }

    #[test]
    fn edit_populates_form_and_save_queues_update_then_resets() {
        let mut rt = runtime();
        let grant = demo_grant(&rt.state);
        rt.frame(0.0);
        rt.update(|state, _| begin_edit_grant(state, grant.clone()));
        rt.frame(0.0);
        let form = settings_ui(|ui| {
            (
                ui.agent_grant.editing_id.clone(),
                ui.agent_grant.selected_accounts.clone(),
                ui.agent_grant.selected_tools.clone(),
            )
        });
        assert_eq!(form.0.as_deref(), Some("grant-1"));
        assert_eq!(rt.state.agent_grant_name.text, "Synthetic assistant");
        assert_eq!(form.1, grant.account_ids);
        assert_eq!(form.2, grant.tools);

        click_key(&mut rt, "save-agent-grant-button");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::UpdateAgentGrant { id, name, .. }
                if id == "grant-1" && name == "Synthetic assistant"
        )));
        assert!(settings_ui(|ui| ui.agent_grant.editing_id.is_none()));
        assert!(rt.state.agent_grant_name.text.is_empty());
    }

    #[test]
    fn create_validation_requires_name_and_tools() {
        settings_ui_mut(|ui| *ui = SettingsUiState::default());
        let mut state = AppState::demo();
        submit_agent_grant(&mut state);
        assert!(state.pending_commands.is_empty());

        settings_ui_mut(|ui| {
            ui.agent_grant.selected_tools = vec!["read_email".into()];
        });
        state.agent_grant_name.replace_text("Reader");
        submit_agent_grant(&mut state);
        assert!(state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::CreateAgentGrant { name, tools, .. }
                if name == "Reader" && tools == &vec!["read_email".to_string()]
        )));
    }

    #[test]
    fn revoke_requires_confirmation_and_rotate_queues_exact_command() {
        let mut rt = runtime();
        let grant = demo_grant(&rt.state);
        rt.state.agent_grants.push(grant);
        rt.frame(0.0);

        click_key(&mut rt, "rotate-agent-grant-grant-1");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::RotateAgentGrantToken { id } if id == "grant-1"
        )));

        click_key(&mut rt, "revoke-agent-grant-grant-1");
        assert!(rt.find("confirm-revoke-agent-grant-grant-1").is_some());
        click_key(&mut rt, "confirm-revoke-agent-grant-grant-1");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::DeleteAgentGrant { id } if id == "grant-1"
        )));
    }

    #[test]
    fn opencode_manual_setup_opens_and_queues_scoped_config_copy() {
        let mut rt = runtime();
        let grant = demo_grant(&rt.state);
        rt.state.agent_grants.push(grant);
        rt.frame(0.0);

        click_key(&mut rt, "toggle-opencode-setup-grant-1");
        assert!(rt.find("agent-opencode-setup-panel-grant-1").is_some());
        assert!(rt.find("copy-opencode-config-grant-1").is_some());
        click_key(&mut rt, "copy-opencode-config-grant-1");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::CopyOpenCodeConfig { id } if id == "grant-1"
        )));
    }

    #[test]
    fn opencode_one_click_setup_queues_command_and_replacement_confirmation() {
        let mut rt = runtime();
        let grant = demo_grant(&rt.state);
        rt.state.agent_grants.push(grant);
        rt.frame(0.0);

        click_key(&mut rt, "toggle-opencode-setup-grant-1");
        click_key(&mut rt, "setup-opencode-grant-1");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SetupOpenCode { id, replace_confirmed: false } if id == "grant-1"
        )));

        rt.update(|state, _| {
            state.pending_commands.clear();
            state.opencode_replace_confirmation = Some("grant-1".into());
        });
        rt.frame(0.0);
        assert!(rt.find("opencode-replace-confirm-grant-1").is_some());
        click_key(&mut rt, "opencode-confirm-replace");
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SetupOpenCode { id, replace_confirmed: true } if id == "grant-1"
        )));
        assert!(rt.state.opencode_replace_confirmation.is_none());
    }

    #[test]
    fn section_renders_empty_and_populated_grant_landmarks() {
        let mut rt = runtime();
        rt.frame(0.0);
        for key in [
            "settings-agent-grants",
            "open-agent-review-button",
            "ai-management-gap",
            "agent-grants-empty-row",
            "agent-grant-form-card",
            "agent-grant-name-input",
            "agent-grant-tool-toggle-reply_to_email",
            "agent-token-security-note",
        ] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }

        rt.update(|state, _| {
            let grant = demo_grant(state);
            state.agent_grants.push(grant);
        });
        rt.frame(0.0);
        assert!(rt.find("agent-grant-row-grant-1").is_some());
        assert!(rt.find("agent-grants-empty-row").is_none());
    }

    #[test]
    fn toggles_update_form_scope() {
        let mut rt = runtime();
        rt.frame(0.0);
        let account_id = rt.state.accounts[0].id.clone();
        click_key(&mut rt, &format!("agent-grant-account-toggle-{account_id}"));
        click_key(&mut rt, "agent-grant-tool-toggle-manage_inbox_rules");
        assert!(settings_ui(|ui| ui
            .agent_grant
            .selected_accounts
            .contains(&account_id)));
        assert!(settings_ui(|ui| ui
            .agent_grant
            .selected_tools
            .iter()
            .any(|tool| tool == "manage_inbox_rules")));
    }

    #[test]
    fn typing_in_name_input_round_trips_into_grant_form_and_clears_bridge() {
        let mut rt = runtime();
        rt.frame(0.0);
        click_key(&mut rt, "agent-grant-name-input");
        rt.key(KeyEvent::from(Key::Text("x".into())));
        rt.frame(0.0);
        assert_eq!(rt.state.agent_grant_name.text, "x");
        assert!(rt.state.connect_form.name.text.is_empty());
    }
}
