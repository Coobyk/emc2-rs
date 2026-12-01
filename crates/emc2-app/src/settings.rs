use emc2_core::{ComposeTemplate, McpSettings, provider_name};
use rune::{Color, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Slider, Switch, TextArea, TextInput,
};

use crate::icons;
use crate::state::{
    AppState, BackendCommand, DialogKind, NavRoute, ReaderToolbarMode, SettingsSection, WorkView,
};
use crate::theme::{
    AccentChoice, AppearanceMode, BackdropMode, Density, Emc2Theme, RADIUS_CONTROL, RADIUS_PANE,
    ThemePreset,
};

pub fn view_settings(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    section: SettingsSection,
) -> El {
    row()
        .key("settings")
        .w_full()
        .h_full()
        .fill(theme.bg)
        .child(section_rail(state, theme, kit, section))
        .child(settings_content(state, theme, kit, section))
}

fn title_text(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(20.0, 600.0).lh(25.0))
        .color(theme.text)
}

fn section_description(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(12.5, 400.0).lh(17.0))
        .color(theme.text_secondary)
        .wrap()
}

fn label_text(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(13.0, 550.0).lh(17.0))
        .color(theme.text)
}

fn description_text(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(11.5, 400.0).lh(15.0))
        .color(theme.text_secondary)
        .wrap()
}

fn provider_badge(value: impl Into<String>, theme: &Emc2Theme) -> El {
    let value = value.into();
    el().key(format!("provider-badge-{value}"))
        .h(20.0)
        .px(7.0)
        .center()
        .radius(10.0)
        .fill(theme.accent_soft)
        .label(value.clone())
        .child(
            text(value)
                .font(TextStyle::new(10.5, 650.0).lh(12.0))
                .color(theme.accent_ink)
                .a11y_hidden(),
        )
}

fn card(
    key: &'static str,
    theme: &Emc2Theme,
    heading: &str,
    description: &str,
    rows: Vec<El>,
) -> El {
    let mut content = col()
        .key(key)
        .w_full()
        .max_w(780.0)
        .padding(16.0)
        .gap(10.0)
        .radius(RADIUS_PANE)
        .fill(theme.raised)
        .border(1.0, theme.line)
        .child(
            text(heading)
                .key("card-heading")
                .font(TextStyle::new(13.0, 650.0).lh(17.0))
                .color(theme.text),
        );
    if !description.is_empty() {
        content = content.child(description_text(description, theme).key("card-description"));
    }
    for (index, row_el) in rows.into_iter().enumerate() {
        if index > 0 {
            content = content.child(
                el().key(format!("separator-{index}"))
                    .h(1.0)
                    .w_full()
                    .fill(theme.line_subtle)
                    .a11y_hidden(),
            );
        }
        content = content.child(row_el);
    }
    content
}

fn setting_row(
    key: impl Into<String>,
    theme: &Emc2Theme,
    label: &str,
    description: &str,
    control: El,
) -> El {
    row()
        .key(key.into())
        .w_full()
        .min_h(46.0)
        .center_y()
        .gap(16.0)
        .child(
            col()
                .key("setting-copy")
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(label_text(label, theme))
                .child(description_text(description, theme)),
        )
        .child(control)
}

fn plain_row(
    key: impl Into<String>,
    theme: &Emc2Theme,
    label: &str,
    value: impl Into<String>,
) -> El {
    row()
        .key(key.into())
        .w_full()
        .min_h(34.0)
        .center_y()
        .justify_between()
        .gap(16.0)
        .child(label_text(label, theme))
        .child(
            text(value)
                .font(TextStyle::new(12.0, 450.0).lh(15.0).mono())
                .color(theme.text_secondary)
                .wrap(),
        )
}

fn switch_control(
    kit: &Kit,
    key: impl Into<String>,
    label: &'static str,
    checked: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    Switch::new(checked)
        .label(label)
        .hide_label()
        .on_toggle(action)
        .build(kit)
        .key(key)
}

fn segmented(
    kit: &Kit,
    key: &'static str,
    label: &'static str,
    items: &'static [&'static str],
    selected: usize,
    action: impl Fn(&mut AppState, usize) + Clone + 'static,
) -> El {
    SegmentedControl::new(items, Some(selected))
        .label(label)
        .fit()
        .on_pick(move |s: &mut AppState, index, _| action(s, index))
        .build(kit)
        .key(key)
}

fn section_meta(section: SettingsSection) -> (&'static str, &'static str) {
    match section {
        SettingsSection::Appearance => (
            "Appearance",
            "Theme, density, motion and text presentation.",
        ),
        SettingsSection::Accounts => (
            "Accounts",
            "Connected mail accounts and synchronization health.",
        ),
        SettingsSection::Sorting => ("Sorting", "Sender rules and local/AI sorting behavior."),
        SettingsSection::Compose => (
            "Compose",
            "Undo send, signatures and reusable plain-text templates.",
        ),
        SettingsSection::Privacy => (
            "Privacy",
            "Privacy mode, remote images and name redaction words.",
        ),
        SettingsSection::Interaction => (
            "Interaction",
            "Keyboard shortcuts and message opening behavior.",
        ),
        SettingsSection::AiAgents => (
            "AI & Agents",
            "Local agent review and creation permissions.",
        ),
        SettingsSection::Mcp => (
            "MCP",
            "Local loopback MCP access and its explicit permissions.",
        ),
        SettingsSection::Backup => (
            "Backup",
            "Encrypted workspace backup and storage protection.",
        ),
        SettingsSection::About => ("About", "Version, runtime and local storage facts."),
    }
}

#[cfg(test)]
fn all_sections() -> [SettingsSection; 10] {
    [
        SettingsSection::Appearance,
        SettingsSection::Accounts,
        SettingsSection::Sorting,
        SettingsSection::Compose,
        SettingsSection::Privacy,
        SettingsSection::Interaction,
        SettingsSection::AiAgents,
        SettingsSection::Mcp,
        SettingsSection::Backup,
        SettingsSection::About,
    ]
}

fn rail_section_button(
    theme: &Emc2Theme,
    section: SettingsSection,
    selected: SettingsSection,
) -> El {
    let (label, _) = section_meta(section);
    let active = section == selected;
    row()
        .key(format!("settings-section-{label}"))
        .w_full()
        .h(32.0)
        .px(10.0)
        .center_y()
        .radius(RADIUS_CONTROL)
        .fill(if active {
            theme.selected_soft
        } else {
            Color::TRANSPARENT
        })
        .hover(theme.hover)
        .press(theme.selected)
        .focusable(true)
        .role("button")
        .label(format!("Open {label} settings"))
        .on_press(move |s: &mut AppState| s.route = NavRoute::Settings(section))
        .child(
            text(label)
                .font(TextStyle::new(12.5, if active { 650.0 } else { 450.0 }).lh(16.0))
                .color(if active { theme.accent_ink } else { theme.text }),
        )
}

fn rail_group(
    theme: &Emc2Theme,
    title: &'static str,
    sections: &[SettingsSection],
    selected: SettingsSection,
    query: &str,
) -> Option<El> {
    let visible: Vec<SettingsSection> = sections
        .iter()
        .copied()
        .filter(|section| {
            query.is_empty() || section_meta(*section).0.to_lowercase().contains(query)
        })
        .collect();
    if visible.is_empty() {
        return None;
    }
    let mut group = col()
        .key(format!("settings-group-{}", title.replace(' ', "-")))
        .w_full()
        .gap(3.0)
        .child(
            text(title)
                .font(TextStyle::new(10.5, 650.0).lh(13.0))
                .color(theme.text_faint)
                .px(10.0),
        );
    for section in visible {
        group = group.child(rail_section_button(theme, section, selected));
    }
    Some(group)
}

fn section_rail(state: &AppState, theme: &Emc2Theme, kit: &Kit, selected: SettingsSection) -> El {
    let query = state.settings_filter_edit.text.trim().to_lowercase();
    let mut groups = col().key("settings-section-groups").w_full().gap(14.0);
    let mut visible = 0;
    for group in [
        rail_group(
            theme,
            "Interface",
            &[
                SettingsSection::Appearance,
                SettingsSection::Interaction,
                SettingsSection::Privacy,
            ],
            selected,
            &query,
        ),
        rail_group(
            theme,
            "Mail",
            &[
                SettingsSection::Accounts,
                SettingsSection::Sorting,
                SettingsSection::Compose,
            ],
            selected,
            &query,
        ),
        rail_group(
            theme,
            "Automation & Local",
            &[
                SettingsSection::AiAgents,
                SettingsSection::Mcp,
                SettingsSection::Backup,
                SettingsSection::About,
            ],
            selected,
            &query,
        ),
    ]
    .into_iter()
    .flatten()
    {
        visible += 1;
        groups = groups.child(group);
    }
    if visible == 0 {
        groups = groups.child(
            col()
                .key("settings-filter-empty")
                .w_full()
                .padding(12.0)
                .gap(3.0)
                .child(label_text("No matching settings", theme))
                .child(description_text("Try a different filter.", theme)),
        );
    }
    col()
        .key("settings-section-rail")
        .w(216.0)
        .h_full()
        .border_sides([0.0, 1.0, 0.0, 0.0], theme.line)
        .child(
            col()
                .key("settings-section-rail-scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .padding(12.0)
                .gap(14.0)
                .child(
                    TextInput::new(&state.settings_filter_edit)
                        .placeholder("Filter settings…")
                        .label("Filter settings")
                        .leading_icon(&icons::SEARCH)
                        .width(None)
                        .on_edit(|s: &mut AppState| &mut s.settings_filter_edit)
                        .build(kit)
                        .key("settings-filter-input")
                        .w_full(),
                )
                .child(groups),
        )
}

fn settings_content(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    section: SettingsSection,
) -> El {
    let (title, description) = section_meta(section);
    let body = match section {
        SettingsSection::Appearance => appearance_section(state, theme, kit),
        SettingsSection::Accounts => accounts_section(state, theme, kit),
        SettingsSection::Sorting => sorting_section(state, theme, kit),
        SettingsSection::Compose => compose_section(state, theme, kit),
        SettingsSection::Privacy => privacy_section(state, theme, kit),
        SettingsSection::Interaction => interaction_section(state, theme, kit),
        SettingsSection::AiAgents => agents_section(state, theme, kit),
        SettingsSection::Mcp => mcp_section(state, theme, kit),
        SettingsSection::Backup => backup_section(state, theme, kit),
        SettingsSection::About => about_section(state, theme),
    };
    col()
        .key("settings-content-pane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(
            col()
                .key("settings-scroll")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(ScrollSpec::default())
                .px(24.0)
                .py(20.0)
                .gap(16.0)
                .items_center()
                .child(
                    col()
                        .key(format!("settings-heading-{}", title.replace(' ', "-")))
                        .w_full()
                        .max_w(780.0)
                        .gap(4.0)
                        .child(title_text(title, theme))
                        .child(section_description(description, theme)),
                )
                .child(body),
        )
}

fn appearance_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let appearance_index = match state.theme.appearance {
        AppearanceMode::System => 0,
        AppearanceMode::Dark => 1,
        AppearanceMode::Light => 2,
    };
    let preset_index = match state.theme.preset {
        ThemePreset::Default => 0,
        ThemePreset::Graphite => 1,
        ThemePreset::Warm => 2,
        ThemePreset::Ocean => 3,
        ThemePreset::Forest => 4,
        ThemePreset::Rose => 5,
    };
    let density_index = match state.theme.density {
        Density::Comfortable => 0,
        Density::Compact => 1,
    };
    let backdrop_index = match state.theme.backdrop {
        BackdropMode::Off => 0,
        BackdropMode::Subtle => 1,
        BackdropMode::Glass => 2,
    };
    let font_index = if state.theme.font_scale < 0.95 {
        0
    } else if state.theme.font_scale < 1.05 {
        1
    } else if state.theme.font_scale < 1.15 {
        2
    } else {
        3
    };
    let toolbar_index = match state.reader_toolbar_mode {
        ReaderToolbarMode::CompactOneRow => 0,
        ReaderToolbarMode::ActionsOnly => 1,
        ReaderToolbarMode::TwoRows => 2,
    };
    let mut accents = row().key("accent-swatches").gap(8.0).center_y();
    for (index, accent) in [
        AccentChoice::Blue,
        AccentChoice::Violet,
        AccentChoice::Rose,
        AccentChoice::Amber,
        AccentChoice::Emerald,
        AccentChoice::Teal,
    ]
    .into_iter()
    .enumerate()
    {
        let name = ["Blue", "Violet", "Rose", "Amber", "Emerald", "Teal"][index];
        accents = accents.child(
            el().key(format!("accent-swatch-{name}"))
                .size(28.0, 28.0)
                .radius(14.0)
                .fill(accent.color(theme.is_dark))
                .border(
                    2.0,
                    if state.theme.accent == accent {
                        theme.text
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .focusable(true)
                .role("button")
                .label(format!("Use {name} accent"))
                .on_press(move |s: &mut AppState| s.theme.accent = accent),
        );
    }
    col()
        .key("settings-appearance")
        .w_full()
        .gap(14.0)
        .child(card(
            "appearance-theme-card",
            theme,
            "Theme",
            "Choose the application theme and accent color.",
            vec![
                setting_row(
                    "appearance-mode-row",
                    theme,
                    "Theme mode",
                    "Follow the operating system or pin dark or light.",
                    segmented(
                        kit,
                        "appearance-mode",
                        "Theme mode",
                        &["System", "Dark", "Light"],
                        appearance_index,
                        |s, index| {
                            s.theme.appearance = match index {
                                1 => AppearanceMode::Dark,
                                2 => AppearanceMode::Light,
                                _ => AppearanceMode::System,
                            };
                        },
                    ),
                ),
                setting_row(
                    "appearance-preset-row",
                    theme,
                    "Theme preset",
                    "Neutral color families tuned for mail reading.",
                    segmented(
                        kit,
                        "appearance-preset",
                        "Theme preset",
                        &["Default", "Graphite", "Warm", "Ocean", "Forest", "Rose"],
                        preset_index,
                        |s, index| {
                            s.theme.preset = match index {
                                1 => ThemePreset::Graphite,
                                2 => ThemePreset::Warm,
                                3 => ThemePreset::Ocean,
                                4 => ThemePreset::Forest,
                                5 => ThemePreset::Rose,
                                _ => ThemePreset::Default,
                            };
                        },
                    ),
                ),
                setting_row(
                    "accent-row",
                    theme,
                    "Accent color",
                    "Used for selection, primary actions and focus.",
                    accents,
                ),
            ],
        ))
        .child(card(
            "appearance-layout-card",
            theme,
            "Layout",
            "Adjust density, window material and text scale.",
            vec![
                setting_row(
                    "density-row",
                    theme,
                    "Density",
                    "Compact rows fit more mail on screen.",
                    segmented(
                        kit,
                        "density-control",
                        "Density",
                        &["Comfortable", "Compact"],
                        density_index,
                        |s, index| {
                            s.theme.density = if index == 1 {
                                Density::Compact
                            } else {
                                Density::Comfortable
                            }
                        },
                    ),
                ),
                setting_row(
                    "backdrop-row",
                    theme,
                    "Backdrop",
                    "Window material behind the interface.",
                    segmented(
                        kit,
                        "backdrop-control",
                        "Backdrop",
                        &["Off", "Subtle", "Glass"],
                        backdrop_index,
                        |s, index| {
                            s.theme.backdrop = match index {
                                1 => BackdropMode::Subtle,
                                2 => BackdropMode::Glass,
                                _ => BackdropMode::Off,
                            };
                        },
                    ),
                ),
                setting_row(
                    "opacity-row",
                    theme,
                    "Window opacity",
                    "Applies when the backdrop is transparent.",
                    Slider::new("window-opacity", state.theme.window_opacity)
                        .range(0.45..=1.0)
                        .step(0.05)
                        .label("Window opacity")
                        .hide_label()
                        .value_text(format!("{:.0}%", state.theme.window_opacity * 100.0))
                        .width(180.0)
                        .on_change(|s: &mut AppState, value, _| s.theme.window_opacity = value)
                        .build(kit),
                ),
                setting_row(
                    "font-scale-row",
                    theme,
                    "Text size",
                    "Scales mail and workspace typography.",
                    segmented(
                        kit,
                        "font-scale",
                        "Text size",
                        &["90%", "100%", "110%", "120%"],
                        font_index,
                        |s, index| s.theme.font_scale = [0.9, 1.0, 1.1, 1.2][index],
                    ),
                ),
            ],
        ))
        .child(card(
            "appearance-motion-card",
            theme,
            "Motion & reader",
            "Reduce animation and choose the reader toolbar layout.",
            vec![
                setting_row(
                    "reduced-motion-row",
                    theme,
                    "Reduced motion",
                    "Minimize animated transitions.",
                    switch_control(
                        kit,
                        "reduced-motion-switch",
                        "Reduced motion",
                        state.theme.reduced_motion,
                        |s| s.theme.reduced_motion = !s.theme.reduced_motion,
                    ),
                ),
                setting_row(
                    "reader-toolbar-row",
                    theme,
                    "Reader toolbar",
                    "Choose how much mail actions occupy in the reader.",
                    segmented(
                        kit,
                        "reader-toolbar-mode",
                        "Reader toolbar mode",
                        &["One compact row", "Actions only", "Two rows"],
                        toolbar_index,
                        |s, index| {
                            s.reader_toolbar_mode = match index {
                                1 => ReaderToolbarMode::ActionsOnly,
                                2 => ReaderToolbarMode::TwoRows,
                                _ => ReaderToolbarMode::CompactOneRow,
                            };
                        },
                    ),
                ),
            ],
        ))
}

fn sync_label(account: &emc2_core::Account) -> String {
    if let Some(error) = &account.error {
        return format!("Error: {error}");
    }
    if let Some(failure) = &account.sync_failure {
        return format!("Sync failure: {}", failure.code);
    }
    if let Some(warning) = &account.sync_warning {
        return format!("Sync warning: {}", warning.code);
    }
    match account.sync_status {
        Some(emc2_core::SyncStatus::Queued) => "Sync queued".into(),
        Some(emc2_core::SyncStatus::Running) => "Syncing".into(),
        None => "Up to date".into(),
    }
}

fn accounts_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut rows = Vec::new();
    for account in &state.accounts {
        let id = account.id.clone();
        rows.push(
            row()
                .key(format!("account-row-{}", account.id))
                .w_full()
                .min_h(54.0)
                .center_y()
                .gap(12.0)
                .child(
                    el().size(9.0, 9.0)
                        .radius(5.0)
                        .fill(theme.account_dots[0])
                        .a11y_hidden(),
                )
                .child(provider_badge(provider_name(account.provider), theme))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(label_text(state.display_text(&account.email, None), theme))
                        .child(description_text(
                            format!(
                                "{} · {}",
                                provider_name(account.provider),
                                sync_label(account)
                            ),
                            theme,
                        )),
                )
                .child(
                    Button::new("Remove")
                        .variant(ButtonVariant::Danger)
                        .control_size(ControlSize::Small)
                        .on_press(move |s: &mut AppState| {
                            s.accounts.retain(|item| item.id != id);
                            s.pending_commands
                                .push(BackendCommand::RemoveAccount(id.clone()));
                        })
                        .build(kit)
                        .key(format!("remove-account-{}", account.id)),
                ),
        );
    }
    rows.push(setting_row(
        "connect-account-row",
        theme,
        "Connect account",
        "Add Gmail, iCloud, Fastmail, Yahoo or custom IMAP.",
        Button::new("Connect account")
            .variant(ButtonVariant::Submit)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut AppState| s.dialog = Some(DialogKind::ConnectAccount))
            .build(kit)
            .key("connect-account-button"),
    ));
    col()
        .key("settings-accounts")
        .w_full()
        .gap(14.0)
        .child(card(
            "accounts-card",
            theme,
            "Connected accounts",
            "Accounts are synced locally into encrypted storage.",
            rows,
        ))
}

fn sorting_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut rows = Vec::new();
    for rule in &state.rules {
        let id = rule.id.clone();
        rows.push(
            row()
                .key(format!("sorting-rule-{}", rule.id))
                .w_full()
                .min_h(52.0)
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
                                "{} · {:?} · priority {} · {}",
                                rule.tab
                                    .map(|tab| format!("{tab:?}"))
                                    .unwrap_or_else(|| "Inbox".into()),
                                rule.category,
                                rule.relevance,
                                rule.instruction
                            ),
                            theme,
                        )),
                )
                .child(
                    Button::new("Delete rule")
                        .variant(ButtonVariant::Danger)
                        .control_size(ControlSize::Small)
                        .on_press(move |s: &mut AppState| {
                            s.rules.retain(|item| item.id != id);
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
    col().key("settings-sorting").w_full().gap(14.0)
        .child(card("sorting-rules-card", theme, "Teach rules", "Sender rules sort matching mail into tabs and categories.", rows))
        .child(card("sorting-provider-card", theme, "AI sorter", "Sorting can use local heuristics or a configured AI provider.", vec![
            plain_row("sorter-provider-row", theme, "Provider", "Local heuristic sorter"),
            plain_row("sorter-privacy-row", theme, "Data handling", "Local rules are reviewed before use; remote AI sorting is not configured in this build."),
        ]))
}

fn compose_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let undo_index = match state.undo_send_delay_secs {
        0 => 0,
        5 => 1,
        10 => 2,
        _ => 3,
    };
    let mut rows = vec![setting_row(
        "undo-send-row",
        theme,
        "Undo send delay",
        "Delay delivery so a just-sent message can be recalled locally.",
        segmented(
            kit,
            "undo-send-delay",
            "Undo send delay",
            &["Off", "5s", "10s", "30s"],
            undo_index,
            |s, index| {
                s.undo_send_delay_secs = [0, 5, 10, 30][index];
                s.compose_prefs.undo_send_seconds = if s.undo_send_delay_secs == 0 {
                    None
                } else {
                    Some(s.undo_send_delay_secs as u8)
                };
            },
        ),
    )];
    let mut signature_rows = Vec::new();
    for account in &state.accounts {
        let account_id = account.id.clone();
        let signature = state
            .compose_prefs
            .signatures
            .get(&account.id)
            .cloned()
            .unwrap_or_default();
        signature_rows.push(
            row()
                .key(format!("signature-account-{}", account.id))
                .w_full()
                .center_y()
                .gap(10.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(label_text(state.display_text(&account.email, None), theme))
                        .child(description_text(
                            if signature.is_empty() {
                                "No signature"
                            } else {
                                signature.as_str()
                            },
                            theme,
                        )),
                )
                .child(
                    Button::new("Use editor text")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .on_press(move |s: &mut AppState| {
                            let value = s.signature_edit.text.clone();
                            s.compose_prefs.signatures.insert(account_id.clone(), value);
                        })
                        .build(kit)
                        .key(format!("save-signature-{}", account.id)),
                ),
        );
    }
    signature_rows.push(setting_row(
        "signature-editor-row",
        theme,
        "Signature editor",
        "Write plain text, then assign it to an account.",
        TextArea::new(&state.signature_edit)
            .placeholder("Signature text…")
            .label("Signature editor")
            .width(Some(280.0))
            .rows(4)
            .on_edit(|s: &mut AppState| &mut s.signature_edit)
            .build(kit)
            .key("signature-editor-input"),
    ));
    rows.push(
        col()
            .key("signatures-row")
            .w_full()
            .gap(8.0)
            .children(signature_rows),
    );

    let mut template_rows = Vec::new();
    for template in &state.compose_prefs.templates {
        template_rows.push(
            col()
                .key(format!("template-{}", template.id))
                .w_full()
                .gap(2.0)
                .child(label_text(template.name.clone(), theme))
                .child(description_text(
                    format!("{} — {}", template.subject, template.body),
                    theme,
                )),
        );
    }
    template_rows.push(setting_row(
        "template-name-row",
        theme,
        "Template name",
        "Name for the reusable plain-text snippet.",
        TextInput::new(&state.template_name_edit)
            .placeholder("Template name…")
            .label("Template name")
            .width(Some(200.0))
            .on_edit(|s: &mut AppState| &mut s.template_name_edit)
            .build(kit)
            .key("template-name-input"),
    ));
    template_rows.push(setting_row(
        "template-body-row",
        theme,
        "Template body",
        "Plain text inserted into a draft.",
        TextArea::new(&state.template_body_edit)
            .placeholder("Template body…")
            .label("Template body")
            .width(Some(300.0))
            .rows(4)
            .on_edit(|s: &mut AppState| &mut s.template_body_edit)
            .build(kit)
            .key("template-body-input"),
    ));
    template_rows.push(setting_row(
        "template-add-row",
        theme,
        "Quick add",
        "Save the editor fields as a template.",
        Button::new("Add template")
            .variant(ButtonVariant::Submit)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut AppState| {
                let name = s.template_name_edit.text.trim().to_string();
                let body = s.template_body_edit.text.trim().to_string();
                if !name.is_empty() && !body.is_empty() {
                    s.compose_prefs.templates.push(ComposeTemplate {
                        id: format!("template-{}", s.now_ms()),
                        name,
                        subject: String::new(),
                        body,
                    });
                    s.template_name_edit.replace_text("");
                    s.template_body_edit.replace_text("");
                }
            })
            .build(kit)
            .key("add-template-button"),
    ));
    rows.push(
        col()
            .key("templates-row")
            .w_full()
            .gap(8.0)
            .children(template_rows),
    );

    col().key("settings-compose").w_full().gap(14.0).child(card(
        "compose-card",
        theme,
        "Compose",
        "Local composition behavior and reusable text.",
        rows,
    ))
}

fn word_rows(theme: &Emc2Theme, words: &[String], hidden: bool, kit: &Kit) -> Vec<El> {
    words
        .iter()
        .map(|word| {
            let value = word.clone();
            row()
                .key(format!(
                    "privacy-word-{}-{}",
                    if hidden { "hidden" } else { "visible" },
                    word
                ))
                .w_full()
                .min_h(30.0)
                .center_y()
                .justify_between()
                .child(description_text(word.clone(), theme))
                .child(
                    Button::new("Remove")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press(move |s: &mut AppState| {
                            if hidden {
                                s.privacy_words.hidden.retain(|item| item != &value);
                            } else {
                                s.privacy_words.visible.retain(|item| item != &value);
                            }
                        })
                        .build(kit)
                        .key(format!("remove-privacy-word-{word}")),
                )
        })
        .collect()
}

fn privacy_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut hidden_rows = word_rows(theme, &state.privacy_words.hidden, true, kit);
    hidden_rows.push(setting_row(
        "privacy-hidden-add-row",
        theme,
        "Always hide",
        "Names or words always redacted in privacy mode.",
        row()
            .gap(8.0)
            .center_y()
            .child(
                TextInput::new(&state.privacy_hidden_edit)
                    .placeholder("Add hidden word…")
                    .label("Add hidden word")
                    .width(Some(180.0))
                    .on_edit(|s: &mut AppState| &mut s.privacy_hidden_edit)
                    .build(kit)
                    .key("privacy-hidden-input"),
            )
            .child(
                Button::new("Add")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut AppState| {
                        let value = s.privacy_hidden_edit.text.trim().to_string();
                        if !value.is_empty() && !s.privacy_words.hidden.contains(&value) {
                            s.privacy_words.hidden.push(value);
                        }
                        s.privacy_hidden_edit.replace_text("");
                    })
                    .build(kit)
                    .key("add-privacy-hidden-button"),
            ),
    ));
    let mut visible_rows = word_rows(theme, &state.privacy_words.visible, false, kit);
    visible_rows.push(setting_row(
        "privacy-visible-add-row",
        theme,
        "Keep visible",
        "Names or words exempted from inherited redaction.",
        row()
            .gap(8.0)
            .center_y()
            .child(
                TextInput::new(&state.privacy_visible_edit)
                    .placeholder("Add visible word…")
                    .label("Add visible word")
                    .width(Some(180.0))
                    .on_edit(|s: &mut AppState| &mut s.privacy_visible_edit)
                    .build(kit)
                    .key("privacy-visible-input"),
            )
            .child(
                Button::new("Add")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut AppState| {
                        let value = s.privacy_visible_edit.text.trim().to_string();
                        if !value.is_empty() && !s.privacy_words.visible.contains(&value) {
                            s.privacy_words.visible.push(value);
                        }
                        s.privacy_visible_edit.replace_text("");
                    })
                    .build(kit)
                    .key("add-privacy-visible-button"),
            ),
    ));
    col()
        .key("settings-privacy")
        .w_full()
        .gap(14.0)
        .child(card(
            "privacy-mode-card",
            theme,
            "Privacy mode",
            "Privacy mode redacts known private names and text locally.",
            vec![
                setting_row(
                    "privacy-mode-row",
                    theme,
                    "Privacy mode",
                    "Hide private names and start remote images hidden.",
                    switch_control(
                        kit,
                        "privacy-mode-switch",
                        "Privacy mode",
                        state.privacy_mode,
                        |s| s.toggle_privacy_mode(),
                    ),
                ),
                setting_row(
                    "remote-images-row",
                    theme,
                    "Default remote images",
                    "When off, remote images begin hidden outside privacy mode too.",
                    switch_control(
                        kit,
                        "remote-images-switch",
                        "Default remote images",
                        state.remote_images_default,
                        |s| s.remote_images_default = !s.remote_images_default,
                    ),
                ),
            ],
        ))
        .child(card(
            "privacy-hidden-card",
            theme,
            "Always hide",
            "These words are redacted whenever privacy mode is active.",
            hidden_rows,
        ))
        .child(card(
            "privacy-visible-card",
            theme,
            "Keep visible",
            "These words stay visible even when inherited from private names.",
            visible_rows,
        ))
}

fn interaction_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    col()
        .key("settings-interaction")
        .w_full()
        .gap(14.0)
        .child(card(
            "interaction-card",
            theme,
            "Interaction",
            "Keyboard and pointer behavior for mail reading.",
            vec![
                setting_row(
                    "keyboard-shortcuts-row",
                    theme,
                    "Keyboard shortcuts",
                    "Enable single-key mail actions and navigation.",
                    switch_control(
                        kit,
                        "keyboard-shortcuts-switch",
                        "Keyboard shortcuts",
                        state.keyboard_shortcuts_enabled,
                        |s| s.keyboard_shortcuts_enabled = !s.keyboard_shortcuts_enabled,
                    ),
                ),
                setting_row(
                    "open-message-row",
                    theme,
                    "Open message",
                    "Choose whether one click opens a message or selects it first.",
                    segmented(
                        kit,
                        "open-message-behavior",
                        "Open message behavior",
                        &["Double-click (default)", "Single-click"],
                        usize::from(state.single_click_open),
                        |s, index| s.single_click_open = index == 1,
                    ),
                ),
            ],
        ))
}

fn agents_section(_state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    col()
        .key("settings-ai-agents")
        .w_full()
        .gap(14.0)
        .child(card(
            "ai-agents-card",
            theme,
            "AI & Agents",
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
                    "agent-local-permissions-row",
                    theme,
                    "Local creation permissions",
                    "Off by default",
                ),
                plain_row(
                    "agent-execution-row",
                    theme,
                    "Execution model",
                    "Exact proposal review required",
                ),
            ],
        ))
}

fn update_mcp(s: &mut AppState, update: impl FnOnce(&mut McpSettings)) {
    update(&mut s.mcp);
    if !s.mcp.enabled {
        s.mcp.allow_sending = false;
    }
    s.pending_commands
        .push(BackendCommand::UpdateMcp(s.mcp.clone()));
}

fn mcp_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let endpoint = state
        .mcp
        .endpoint
        .clone()
        .unwrap_or_else(|| "http://127.0.0.1:39231/mcp".into());
    let token = state
        .mcp
        .token
        .clone()
        .unwrap_or_else(|| "No token generated".into());
    col().key("settings-mcp").w_full().gap(14.0)
        .child(card("mcp-access-card", theme, "Local MCP", "MCP is loopback-only and remains off unless explicitly enabled.", vec![
            setting_row("mcp-enabled-row", theme, "Enable local loopback MCP", "Off by default. Enables local tools over 127.0.0.1 only.", switch_control(kit, "mcp-enabled-switch", "Enable local loopback MCP", state.mcp.enabled, |s| update_mcp(s, |mcp| mcp.enabled = !mcp.enabled))),
            setting_row("mcp-send-row", theme, "Allow sending replies", "Separate opt-in, disabled while MCP itself is off.", Switch::new(state.mcp.allow_sending).label("Allow sending replies").hide_label().disabled(!state.mcp.enabled)
                .on_toggle(|s: &mut AppState| update_mcp(s, |mcp| mcp.allow_sending = !mcp.allow_sending)).build(kit).key("mcp-allow-sending-switch")),
            plain_row("mcp-endpoint-row", theme, "Loopback endpoint", endpoint),
            plain_row("mcp-token-row", theme, "Bearer token", if token.len() > 20 { format!("{}…", &token[..20]) } else { token }),
            setting_row("mcp-token-regenerate-row", theme, "Regenerate bearer token", "Invalidates local clients using the previous token.",
                Button::new("Regenerate token").variant(ButtonVariant::Outline).control_size(ControlSize::Small)
                    .on_press(|s: &mut AppState| {
                        let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
                        update_mcp(s, |mcp| mcp.token = Some(token));
                    })
                    .build(kit).key("regenerate-mcp-token-button")),
        ]))
        .child(card("mcp-security-card", theme, "Security note", "", vec![
            col().key("mcp-security-note").w_full().gap(4.0)
                .child(label_text("Mailbox state can change", theme))
                .child(description_text("MCP read and archive tools can change mailbox state even when sending is off. Keep the bearer token private and regenerate it if it is exposed.", theme)),
        ]))
}

fn backup_section(_state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    col().key("settings-backup").w_full().gap(14.0).child(card(
        "backup-card",
        theme,
        "Encrypted backup",
        "Export a restorable encrypted copy of the local workspace.",
        vec![
            setting_row(
                "export-backup-row",
                theme,
                "Workspace backup",
                "Creates an encrypted backup package for local restoration.",
                Button::new("Export backup")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut AppState| {
                        s.pending_commands.push(BackendCommand::ExportBackup)
                    })
                    .build(kit)
                    .key("export-backup-button"),
            ),
            plain_row(
                "backup-encryption-row",
                theme,
                "Storage encryption",
                "AES-256-GCM encrypted SQLite",
            ),
            plain_row(
                "backup-key-row",
                theme,
                "Key protection",
                "OS credential protection where available",
            ),
        ],
    ))
}

fn about_section(state: &AppState, theme: &Emc2Theme) -> El {
    col().key("settings-about").w_full().gap(14.0).child(card(
        "about-card",
        theme,
        "About Emc²",
        "A local-first, encrypted email client.",
        vec![
            col()
                .key("about-brand")
                .w_full()
                .center()
                .gap(10.0)
                .py(8.0)
                .child(icons::emc2_lockup(theme.is_dark, theme.accent, theme.text))
                .child(label_text(
                    format!("Emc² {}", env!("CARGO_PKG_VERSION")),
                    theme,
                )),
            plain_row(
                "about-runtime-row",
                theme,
                "Runtime stack",
                "Rust + Rune GPU Renderer + Encrypted SQLite",
            ),
            plain_row(
                "about-mode-row",
                theme,
                "Dataset",
                if state.demo_mode {
                    "Synthetic demo data"
                } else {
                    "Local user data"
                },
            ),
            plain_row(
                "about-accounts-row",
                theme,
                "Accounts",
                state.accounts.len().to_string(),
            ),
            plain_row(
                "about-messages-row",
                theme,
                "Cached messages",
                state.messages.len().to_string(),
            ),
            plain_row(
                "about-commitments-row",
                theme,
                "Commitments",
                state.commitments.len().to_string(),
            ),
            plain_row(
                "about-events-row",
                theme,
                "Calendar events",
                state.calendar_events.len().to_string(),
            ),
        ],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeConfig;
    use rune::Cx;

    fn settings_test_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), true);
        let kit = theme.to_kit();
        let section = match state.route {
            NavRoute::Settings(section) => section,
            _ => SettingsSection::Appearance,
        };
        view_settings(state, &theme, &kit, section)
    }

    fn runtime_for(section: SettingsSection) -> rune::Runtime<AppState> {
        let mut state = AppState::demo();
        state.route = NavRoute::Settings(section);
        rune::Runtime::new(
            state,
            settings_test_view,
            (1120.0, 760.0),
            rune::Env::new(true, 1.0),
        )
    }

    fn assert_key(rt: &mut rune::Runtime<AppState>, key: &str) {
        assert!(rt.find(key).is_some(), "missing landmark {key}");
    }

    #[test]
    fn settings_rail_renders_filter_and_grouped_sections() {
        let mut rt = runtime_for(SettingsSection::Appearance);
        rt.frame(0.0);
        for key in [
            "settings-section-rail",
            "settings-filter-input",
            "settings-group-Interface",
            "settings-group-Mail",
            "settings-group-Automation-&-Local",
            "settings-section-Appearance",
            "settings-section-MCP",
            "settings-section-About",
        ] {
            assert_key(&mut rt, key);
        }
    }

    #[test]
    fn settings_filter_visibly_narrows_sections() {
        let mut rt = runtime_for(SettingsSection::Appearance);
        rt.update(|state, _| state.settings_filter_edit.replace_text("mcp"));
        rt.frame(0.0);
        assert_key(&mut rt, "settings-section-MCP");
        assert!(rt.find("settings-section-Appearance").is_none());
        rt.update(|state, _| state.settings_filter_edit.replace_text("zzzz-no-match"));
        rt.frame(0.0);
        assert_key(&mut rt, "settings-filter-empty");
    }

    #[test]
    fn appearance_section_renders_theme_density_motion_and_reader_controls() {
        let mut rt = runtime_for(SettingsSection::Appearance);
        rt.frame(0.0);
        for key in [
            "settings-appearance",
            "appearance-mode",
            "appearance-preset",
            "accent-swatch-Blue",
            "accent-swatch-Teal",
            "density-control",
            "backdrop-control",
            "window-opacity",
            "reduced-motion-switch",
            "font-scale",
            "reader-toolbar-mode",
        ] {
            assert_key(&mut rt, key);
        }
    }

    #[test]
    fn accounts_sorting_and_compose_sections_render() {
        for (section, keys) in [
            (
                SettingsSection::Accounts,
                vec![
                    "settings-accounts",
                    "accounts-card",
                    "connect-account-button",
                ],
            ),
            (
                SettingsSection::Sorting,
                vec![
                    "settings-sorting",
                    "sorting-rules-card",
                    "sorting-provider-card",
                ],
            ),
            (
                SettingsSection::Compose,
                vec![
                    "settings-compose",
                    "undo-send-delay",
                    "signature-editor-input",
                    "template-name-input",
                    "template-body-input",
                    "add-template-button",
                ],
            ),
        ] {
            let mut rt = runtime_for(section);
            rt.frame(0.0);
            for key in keys {
                assert_key(&mut rt, key);
            }
        }
    }

    #[test]
    fn privacy_section_renders_mode_images_and_word_editors() {
        let mut rt = runtime_for(SettingsSection::Privacy);
        rt.frame(0.0);
        for key in [
            "settings-privacy",
            "privacy-mode-switch",
            "remote-images-switch",
            "privacy-hidden-input",
            "add-privacy-hidden-button",
            "privacy-visible-input",
            "add-privacy-visible-button",
        ] {
            assert_key(&mut rt, key);
        }
    }

    #[test]
    fn interaction_ai_backup_and_about_sections_render() {
        for (section, keys) in [
            (
                SettingsSection::Interaction,
                vec![
                    "settings-interaction",
                    "keyboard-shortcuts-switch",
                    "open-message-behavior",
                ],
            ),
            (
                SettingsSection::AiAgents,
                vec!["settings-ai-agents", "open-agent-review-button"],
            ),
            (
                SettingsSection::Backup,
                vec!["settings-backup", "export-backup-button"],
            ),
            (
                SettingsSection::About,
                vec!["settings-about", "about-runtime-row", "about-mode-row"],
            ),
        ] {
            let mut rt = runtime_for(section);
            rt.frame(0.0);
            for key in keys {
                assert_key(&mut rt, key);
            }
        }
    }

    #[test]
    fn mcp_section_renders_default_off_switches_and_loopback_security() {
        let mut rt = runtime_for(SettingsSection::Mcp);
        rt.frame(0.0);
        assert!(!rt.state.mcp.enabled);
        assert!(!rt.state.mcp.allow_sending);
        for key in [
            "settings-mcp",
            "mcp-enabled-switch",
            "mcp-allow-sending-switch",
            "mcp-endpoint-row",
            "mcp-token-row",
            "regenerate-mcp-token-button",
            "mcp-security-note",
        ] {
            assert_key(&mut rt, key);
        }
    }

    #[test]
    fn all_ten_settings_sections_render_without_panic() {
        for (section, key) in all_sections().into_iter().map(|section| {
            let key = match section {
                SettingsSection::Appearance => "settings-appearance",
                SettingsSection::Accounts => "settings-accounts",
                SettingsSection::Sorting => "settings-sorting",
                SettingsSection::Compose => "settings-compose",
                SettingsSection::Privacy => "settings-privacy",
                SettingsSection::Interaction => "settings-interaction",
                SettingsSection::AiAgents => "settings-ai-agents",
                SettingsSection::Mcp => "settings-mcp",
                SettingsSection::Backup => "settings-backup",
                SettingsSection::About => "settings-about",
            };
            (section, key)
        }) {
            let mut rt = runtime_for(section);
            rt.frame(0.0);
            assert_key(&mut rt, key);
        }
    }
}
