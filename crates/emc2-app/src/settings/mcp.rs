use emc2_core::McpSettings;
use rune::{El, col};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Switch};

use super::{
    card, description_text, integration_note, label_text, plain_row, setting_row, switch_control,
};
use crate::state::{AppState, BackendCommand};
use crate::theme::Emc2Theme;

fn update_mcp(s: &mut AppState, update: impl FnOnce(&mut McpSettings)) {
    update(&mut s.mcp);
    if !s.mcp.enabled {
        s.mcp.allow_sending = false;
    }
    s.pending_commands
        .push(BackendCommand::UpdateMcp(s.mcp.clone()));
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
    col().key("settings-mcp").w_full().gap(14.0)
        .child(card("mcp-access-card", theme, "Local MCP", "MCP is loopback-only and remains off unless explicitly enabled.", vec![
            setting_row("mcp-enabled-row", theme, "Enable local loopback MCP", "Off by default. Enables local tools over 127.0.0.1 only.", switch_control(kit, "mcp-enabled-switch", "Enable local loopback MCP", state.mcp.enabled, |s| update_mcp(s, |mcp| mcp.enabled = !mcp.enabled))),
            setting_row("mcp-send-row", theme, "Allow sending replies", "Separate opt-in, disabled while MCP itself is off. Approved replies still open in Drafts for review.", Switch::new(state.mcp.allow_sending).label("Allow sending replies").hide_label().disabled(!state.mcp.enabled)
                .on_toggle(|s: &mut AppState| update_mcp(s, |mcp| mcp.allow_sending = !mcp.allow_sending)).build(kit).key("mcp-allow-sending-switch")),
            plain_row("mcp-endpoint-row", theme, "Loopback endpoint", endpoint),
            plain_row("mcp-token-row", theme, "Bearer token", "Generated and held by the backend; never displayed"),
            setting_row("mcp-token-regenerate-row", theme, "Regenerate legacy token", "The original legacy token has no account access. Backend-owned regeneration is unavailable in this shell.",
                Button::new("Backend contract required").variant(ButtonVariant::Outline).control_size(ControlSize::Small)
                    .disabled(true)
                    .build(kit).key("regenerate-mcp-token-button")),
            integration_note("mcp-backend-gap", theme, "Endpoint copy and token regeneration need backend-owned commands and clipboard integration. The UI deliberately does not expose or locally invent bearer tokens."),
        ]))
        .child(card("mcp-security-card", theme, "Security note", "", vec![
            col().key("mcp-security-note").w_full().gap(4.0)
                .child(label_text("Mailbox state can change", theme))
                .child(description_text("MCP read and archive tools can change mailbox state even when sending is off. Agents never send directly; approved replies open in Drafts. Keep bearer tokens private and regenerate them only through a backend-owned flow.", theme)),
        ]))
}
