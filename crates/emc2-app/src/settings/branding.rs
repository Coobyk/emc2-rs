use rune::{El, col};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::{card, setting_row};
use crate::state::{AppState, BackendCommand, SettingsScopeSection};
use crate::theme::Emc2Theme;

pub(crate) fn branding_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    col()
        .key("settings-branding")
        .w_full()
        .gap(14.0)
        .child(card(
            "branding-logos-card",
            theme,
            "Sender logos",
            "Fetch missing company logos for cached senders from theSVG, an open brand icon library. Logos stay cached on this computer; unknown companies keep their letter.",
            vec![setting_row(
                "branding-sync-row",
                theme,
                "Company logos",
                if state.logo_scan_busy {
                    "Scanning sender domains…"
                } else {
                    "Scan cached sender domains and refresh missing logo cache entries."
                },
                Button::new(if state.logo_scan_busy {
                    "Fetching company logos…"
                } else {
                    "Fetch company logos"
                })
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(state.logo_scan_busy || state.settings_scope_busy(SettingsScopeSection::Branding))
                .on_press(|s: &mut AppState| {
                    if !s.logo_scan_busy {
                        s.logo_scan_busy = true;
                        s.pending_commands.push(BackendCommand::SyncLogos);
                    }
                })
                .build(kit)
                .key("fetch-company-logos-button"),
            )],
        ))
}
