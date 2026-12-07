use emc2_core::McpSettings;
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Switch};

use super::{
    card, description_text, integration_note, label_text, plain_row, setting_row,
    switch_control_disabled,
};
use crate::state::{AppState, BackendCommand, SettingsScopeSection};
use crate::theme::Emc2Theme;

fn update_mcp(s: &mut AppState, update: impl FnOnce(&mut McpSettings)) {
    update(&mut s.mcp);
    if !s.mcp.enabled {
        s.mcp.allow_sending = false;
    }
    s.perform_scoped(
        crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Mcp),
        BackendCommand::UpdateMcp(s.mcp.clone()),
    );
}

fn token_controls_enabled(state: &AppState) -> bool {
    state.mcp.enabled && !state.demo_mode && state.profile_mode_label != "Demo profile"
}

fn token_controls_help(state: &AppState) -> &'static str {
    if state.demo_mode || state.profile_mode_label == "Demo profile" {
        "Open an encrypted profile before copying or regenerating the MCP bearer token."
    } else if !state.mcp.enabled {
        "Enable local loopback MCP before copying or regenerating its bearer token."
    } else {
        "The backend copies the token without showing it; the clipboard copy expires after 90 seconds."
    }
}

fn copy_mcp_token(s: &mut AppState) {
    s.pending_commands.push(BackendCommand::CopyMcpToken);
}

fn regenerate_mcp_token(s: &mut AppState) {
    s.perform_scoped(
        crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Mcp),
        BackendCommand::RegenerateMcpToken,
    );
}

pub(crate) fn mcp_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let endpoint = if state.mcp.enabled {
        state
            .mcp
            .endpoint
            .clone()
            .unwrap_or_else(|| "Starting; endpoint not reported by backend yet".into())
    } else {
        "Unavailable while MCP is off".into()
    };
    let token_actions_enabled = token_controls_enabled(state);
    let token_help = token_controls_help(state);
    let token_controls = row()
        .key("mcp-token-actions")
        .gap(8.0)
        .center_y()
        .child(
            Button::new("Copy token")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(
                    !token_actions_enabled || state.settings_scope_busy(SettingsScopeSection::Mcp),
                )
                .help(token_help)
                .on_press(|s: &mut AppState| copy_mcp_token(s))
                .build(kit)
                .key("copy-mcp-token-button"),
        )
        .child(
            Button::new("Regenerate token")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(
                    !token_actions_enabled || state.settings_scope_busy(SettingsScopeSection::Mcp),
                )
                .help(token_help)
                .on_press(regenerate_mcp_token)
                .build(kit)
                .key("regenerate-mcp-token-button"),
        );
    col().key("settings-mcp-local").w_full().gap(14.0)
        .child(card("mcp-access-card", theme, "Local MCP", "MCP is loopback-only and remains off unless explicitly enabled.", vec![
            setting_row("mcp-enabled-row", theme, "Enable local loopback MCP", "Off by default. Enables local tools over 127.0.0.1 only.", switch_control_disabled(kit, "mcp-enabled-switch", "Enable local loopback MCP", state.mcp.enabled, state.settings_scope_busy(SettingsScopeSection::Mcp), |s| update_mcp(s, |mcp| mcp.enabled = !mcp.enabled))),
            setting_row("mcp-send-row", theme, "Allow sending replies", "Separate opt-in, disabled while MCP itself is off. Approved replies still open in Drafts for review.", Switch::new(state.mcp.allow_sending).label("Allow sending replies").hide_label().disabled(!state.mcp.enabled || state.settings_scope_busy(SettingsScopeSection::Mcp))
                .on_toggle(|s: &mut AppState| update_mcp(s, |mcp| mcp.allow_sending = !mcp.allow_sending)).build(kit).key("mcp-allow-sending-switch")),
            plain_row("mcp-endpoint-row", theme, "Loopback endpoint", endpoint),
            setting_row("mcp-token-row", theme, "Bearer token", "Generated and held by the backend; never displayed. Clipboard copies expire after 90 seconds.", token_controls),
            integration_note("mcp-backend-gap", theme, "Copy and regeneration are backend-owned clipboard handoffs. Tokens auto-expire from the clipboard after 90 seconds and are never rendered on screen; enable MCP in an encrypted profile to use them."),
        ]))
        .child(card("mcp-security-card", theme, "Security note", "", vec![
            col().key("mcp-security-note").w_full().gap(4.0)
                .child(label_text("Mailbox state can change", theme))
                .child(description_text("MCP read and archive tools can change mailbox state even when sending is off. Agents never send directly; approved replies open in Drafts. Keep bearer tokens private and regenerate them only through a backend-owned flow.", theme)),
        ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeConfig;
    use rune::Cx;

    const TOKEN_PLAINTEXT: &str = "mcp-test-token-plaintext-9f8e7d6c";

    fn mcp_test_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), true);
        let kit = theme.to_kit();
        mcp_section(state, &theme, &kit)
    }

    fn runtime_with_mcp_enabled() -> rune::Runtime<AppState> {
        let mut state = AppState::demo();
        state.demo_mode = false;
        state.profile_mode_label = "Encrypted profile".into();
        state.mcp.enabled = true;
        state.mcp.endpoint = Some("http://127.0.0.1:32145/mcp".into());
        state.mcp.token = Some(TOKEN_PLAINTEXT.into());
        rune::Runtime::new(
            state,
            mcp_test_view,
            (800.0, 620.0),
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
    fn copy_token_button_queues_backend_copy_command() {
        let mut rt = runtime_with_mcp_enabled();
        rt.frame(0.0);
        click_key(&mut rt, "copy-mcp-token-button");
        assert!(
            rt.state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::CopyMcpToken))
        );
    }

    #[test]
    fn regenerate_token_button_queues_backend_regenerate_command() {
        let mut rt = runtime_with_mcp_enabled();
        rt.frame(0.0);
        click_key(&mut rt, "regenerate-mcp-token-button");
        assert!(
            rt.state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::RegenerateMcpToken))
        );
    }

    #[test]
    fn bearer_token_plaintext_is_never_rendered() {
        let mut rt = runtime_with_mcp_enabled();
        rt.frame(0.0);
        assert!(
            !rt.elements().iter().any(|element| {
                element
                    .text
                    .as_deref()
                    .is_some_and(|text| text.contains(TOKEN_PLAINTEXT))
                    || element
                        .label
                        .as_deref()
                        .is_some_and(|label| label.contains(TOKEN_PLAINTEXT))
                    || element
                        .key
                        .as_deref()
                        .is_some_and(|key| key.contains(TOKEN_PLAINTEXT))
            }),
            "bearer token plaintext appeared in rendered element text, labels, or keys"
        );
    }

    #[test]
    fn token_buttons_do_not_queue_commands_while_mcp_is_off() {
        let mut state = AppState::demo();
        state.demo_mode = false;
        state.profile_mode_label = "Encrypted profile".into();
        state.mcp.enabled = false;
        let mut rt = rune::Runtime::new(
            state,
            mcp_test_view,
            (800.0, 620.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        click_key(&mut rt, "copy-mcp-token-button");
        click_key(&mut rt, "regenerate-mcp-token-button");
        assert!(!rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::CopyMcpToken | BackendCommand::RegenerateMcpToken
        )));
    }
}
