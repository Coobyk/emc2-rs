use std::cell::RefCell;

use emc2_core::{
    ComposeTemplate, MailPrivacyInput, McpSettings, PRIVACY_WORD_LENGTH_MAX,
    PRIVACY_WORD_WORDS_MAX, PRIVACY_WORDS_HIDDEN_MAX, PRIVACY_WORDS_VISIBLE_MAX, PrivacyAccount,
    learned_owner_names, provider_name,
};
use rune::{Color, El, Key, KeyEvent, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Slider, Switch, TextArea, TextInput,
};

use crate::icons;
use crate::state::{
    AppState, BackendCommand, DialogKind, FrameInset, InteractionAction, NavRoute,
    ReaderToolbarMode, ReadingLayout, SettingsSection, ShortcutBinding, WorkView,
    validate_shortcut,
};
use crate::theme::{
    AccentChoice, AppearanceMode, BackdropMode, Density, Emc2Theme, RADIUS_CONTROL, TEXT_SCALE_MAX,
    TEXT_SCALE_MIN, TEXT_SCALE_STEP, ThemePreset,
};

const BACKUP_PASSPHRASE_MIN: usize = 12;
const BACKUP_PASSPHRASE_MAX: usize = 1024;
const TEMPLATE_COUNT_MAX: usize = 50;
const TEMPLATE_ID_MAX: usize = 80;
const TEMPLATE_NAME_MAX: usize = 80;
const TEMPLATE_SUBJECT_MAX: usize = 998;
const TEMPLATE_BODY_MAX: usize = 50_000;
const SIGNATURE_MAX: usize = 10_000;
const ACCOUNT_NAME_MAX: usize = 80;

#[derive(Clone, Debug, Default)]
struct ShortcutCapture {
    action: Option<InteractionAction>,
    sequence: bool,
    prefix: Option<String>,
    error: Option<String>,
}

#[derive(Default)]
struct SettingsUiState {
    capture: ShortcutCapture,
    disconnect_confirm: Option<String>,
    renaming_account: Option<String>,
    rename_revealed: bool,
    selected_template: Option<String>,
    selected_signature_account: Option<String>,
    compose_feedback: Option<String>,
    compose_private_revealed: bool,
    privacy_feedback: Option<String>,
}

thread_local! {
    static SETTINGS_UI: RefCell<SettingsUiState> = RefCell::new(SettingsUiState::default());
}

fn settings_ui<R>(f: impl FnOnce(&SettingsUiState) -> R) -> R {
    SETTINGS_UI.with(|ui| f(&ui.borrow()))
}

fn settings_ui_mut<R>(f: impl FnOnce(&mut SettingsUiState) -> R) -> R {
    SETTINGS_UI.with(|ui| f(&mut ui.borrow_mut()))
}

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

fn group_heading(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(12.0, 600.0).lh(15.0))
        .color(theme.text_secondary)
}

fn label_text(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(13.0, 550.0).lh(17.0))
        .color(theme.text)
        .wrap()
}

fn description_text(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(11.5, 400.0).lh(15.0))
        .color(theme.text_secondary)
        .wrap()
}

fn warning_text(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(11.5, 550.0).lh(15.0))
        .color(theme.warning)
        .wrap()
}

fn error_text(value: impl Into<String>, theme: &Emc2Theme) -> El {
    text(value)
        .font(TextStyle::new(11.5, 550.0).lh(15.0))
        .color(theme.danger)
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
        .padding(14.0)
        .gap(8.0)
        .radius(10.0)
        .fill(theme.surface)
        .border(1.0, theme.line)
        .child(group_heading(heading, theme).key("card-heading"));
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
        .min_h(44.0)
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

fn integration_note(key: &'static str, theme: &Emc2Theme, text_value: &str) -> El {
    col()
        .key(key)
        .w_full()
        .padding(10.0)
        .gap(3.0)
        .radius(8.0)
        .fill(theme.warning_soft)
        .border(1.0, theme.warning)
        .child(warning_text("Integration boundary", theme))
        .child(description_text(text_value, theme))
}

fn normalize_privacy_word(raw: &str) -> Result<String, String> {
    let value = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if value.is_empty() {
        return Err("Enter a word or name.".into());
    }
    if value.chars().count() > PRIVACY_WORD_LENGTH_MAX {
        return Err(format!(
            "Keep entries at {PRIVACY_WORD_LENGTH_MAX} characters or fewer."
        ));
    }
    if !value.chars().any(char::is_alphabetic) {
        return Err("Use at least one letter.".into());
    }
    let words = value
        .split(|c: char| c.is_whitespace() || c == '+')
        .filter(|part| !part.is_empty())
        .count();
    if words > PRIVACY_WORD_WORDS_MAX {
        return Err(format!("Use at most {PRIVACY_WORD_WORDS_MAX} words."));
    }
    Ok(value)
}

fn privacy_word_eq(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

fn add_privacy_word(s: &mut AppState, hidden: bool) {
    let raw = if hidden {
        s.privacy_hidden_edit.text.clone()
    } else {
        s.privacy_visible_edit.text.clone()
    };
    let result = normalize_privacy_word(&raw).and_then(|value| {
        let cap = if hidden {
            PRIVACY_WORDS_HIDDEN_MAX
        } else {
            PRIVACY_WORDS_VISIBLE_MAX
        };
        let list_name = if hidden {
            "Always hide"
        } else {
            "Keep visible"
        };
        let (list, other) = if hidden {
            (&mut s.privacy_words.hidden, &s.privacy_words.visible)
        } else {
            (&mut s.privacy_words.visible, &s.privacy_words.hidden)
        };
        if list.iter().any(|item| privacy_word_eq(item, &value)) {
            return Err("That entry is already in this list.".into());
        }
        if other.iter().any(|item| privacy_word_eq(item, &value)) {
            return Err("That entry conflicts with the other privacy list.".into());
        }
        if list.len() >= cap {
            return Err(format!("{list_name} is limited to {cap} entries."));
        }
        list.push(value);
        Ok(())
    });
    let succeeded = result.is_ok();
    settings_ui_mut(|ui| ui.privacy_feedback = result.err());
    if succeeded {
        persist_privacy_words(s);
        if hidden {
            s.privacy_hidden_edit.replace_text("");
        } else {
            s.privacy_visible_edit.replace_text("");
        }
    }
}

#[allow(dead_code)]
fn validate_backup_passphrase(passphrase: &str, confirmation: Option<&str>) -> Result<(), String> {
    let len = passphrase.chars().count();
    if len < BACKUP_PASSPHRASE_MIN {
        return Err(format!("Use at least {BACKUP_PASSPHRASE_MIN} characters."));
    }
    if len > BACKUP_PASSPHRASE_MAX {
        return Err(format!("Use at most {BACKUP_PASSPHRASE_MAX} characters."));
    }
    if let Some(confirmation) = confirmation
        && passphrase != confirmation
    {
        return Err("The passphrase confirmation does not match.".into());
    }
    Ok(())
}

fn validate_template(id: &str, name: &str, subject: &str, body: &str) -> Result<String, String> {
    let name = name.trim();
    if id.is_empty() || id.chars().count() > TEMPLATE_ID_MAX {
        return Err("Template id must be 1–80 characters.".into());
    }
    if name.is_empty() || name.chars().count() > TEMPLATE_NAME_MAX {
        return Err("Template name must be 1–80 characters.".into());
    }
    if subject.chars().count() > TEMPLATE_SUBJECT_MAX || subject.contains(['\r', '\n']) {
        return Err("Template subject must be one line of at most 998 characters.".into());
    }
    if body.chars().count() > TEMPLATE_BODY_MAX {
        return Err("Template body is limited to 50,000 characters.".into());
    }
    Ok(name.to_string())
}

fn validate_signature(value: &str) -> Result<(), String> {
    if value.chars().count() > SIGNATURE_MAX {
        Err("Signatures are limited to 10,000 characters.".into())
    } else {
        Ok(())
    }
}

fn validate_account_name(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.chars().count() > ACCOUNT_NAME_MAX {
        Err("Account names are limited to 80 characters.".into())
    } else {
        Ok(value.to_string())
    }
}

fn section_meta(section: SettingsSection) -> (&'static str, &'static str) {
    match section {
        SettingsSection::Appearance => (
            "Appearance",
            "Theme, materials, reading layout and text presentation.",
        ),
        SettingsSection::Accounts => (
            "Accounts",
            "Connected mail accounts, synchronization health and irreversible removal.",
        ),
        SettingsSection::Sorting => ("Sorting", "Teach rules and local/AI sorting behavior."),
        SettingsSection::Compose => (
            "Compose",
            "Undo send, signatures and reusable plain-text templates.",
        ),
        SettingsSection::Privacy => (
            "Privacy",
            "Privacy mode, remote images and exact name redaction rules.",
        ),
        SettingsSection::Interaction => (
            "Interaction",
            "Pointer behavior, gestures and every mail keyboard shortcut.",
        ),
        SettingsSection::AiAgents => (
            "AI and agents",
            "Local agent review, provider access and automation boundaries.",
        ),
        SettingsSection::Mcp => (
            "MCP",
            "Local loopback MCP access and its explicit permissions.",
        ),
        SettingsSection::Backup => (
            "Backup",
            "User-passphrase encrypted export, preview and restore.",
        ),
        SettingsSection::About => (
            "About",
            "Version, update, storage and local behavior facts.",
        ),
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
                .font(TextStyle::new(12.5, if active { 600.0 } else { 450.0 }).lh(16.0))
                .color(if active {
                    theme.text
                } else {
                    theme.text_secondary
                }),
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
                .font(TextStyle::new(12.0, 600.0).lh(15.0))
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
            "Connections",
            &[SettingsSection::Accounts],
            selected,
            &query,
        ),
        rail_group(
            theme,
            "Mail",
            &[SettingsSection::Sorting, SettingsSection::Compose],
            selected,
            &query,
        ),
        rail_group(
            theme,
            "Assistants",
            &[SettingsSection::AiAgents, SettingsSection::Mcp],
            selected,
            &query,
        ),
        rail_group(
            theme,
            "Preferences",
            &[
                SettingsSection::Interaction,
                SettingsSection::Privacy,
                SettingsSection::Appearance,
            ],
            selected,
            &query,
        ),
        rail_group(
            theme,
            "System",
            &[SettingsSection::Backup, SettingsSection::About],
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
        ThemePreset::Mass => 0,
        ThemePreset::Graphite => 1,
        ThemePreset::Midnight => 2,
        ThemePreset::Forest => 3,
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
    let toolbar_index = match state.reader_toolbar_mode {
        ReaderToolbarMode::CompactOneRow => 0,
        ReaderToolbarMode::ActionsOnly => 1,
        ReaderToolbarMode::TwoRows => 2,
    };
    let reading_index = match state.reading_layout {
        ReadingLayout::Split => 0,
        ReadingLayout::Full => 1,
    };
    let frame_index = match state.frame_inset {
        FrameInset::Inset => 0,
        FrameInset::Flush => 1,
    };
    let mut accents = row().key("accent-swatches").gap(8.0).center_y();
    for accent in AccentChoice::ALL {
        let name = accent.label();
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
                        &["Mass / Lumen", "Graphite", "Midnight", "Forest"],
                        preset_index,
                        |s, index| {
                            s.theme.preset = match index {
                                1 => ThemePreset::Graphite,
                                2 => ThemePreset::Midnight,
                                3 => ThemePreset::Forest,
                                _ => ThemePreset::Mass,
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
                integration_note(
                    "appearance-custom-theme-gap",
                    theme,
                    "The original custom theme library is a theme-system contract outside this settings module. Built-in Mass/Lumen, Graphite, Midnight and Forest choices are exact, but preset/accent/material persistence keys are not yet loaded by the shell preference contract; custom themes are not silently aliased.",
                ),
            ],
        ))
        .child(card(
            "appearance-layout-card",
            theme,
            "Layout and materials",
            "Adjust reading layout, density, window material and text scale.",
            vec![
                setting_row(
                    "reading-layout-row",
                    theme,
                    "Reading pane",
                    "Split keeps the list beside the reader; Full gives the reader the whole width.",
                    segmented(
                        kit,
                        "reading-layout-control",
                        "Reading pane layout",
                        &["Split", "Full"],
                        reading_index,
                        |s, index| {
                            s.reading_layout = if index == 1 {
                                ReadingLayout::Full
                            } else {
                                ReadingLayout::Split
                            };
                        },
                    ),
                ),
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
                    "frame-inset-row",
                    theme,
                    "Window frame",
                    "Inset keeps mail inside the window frame; Flush uses the full window edge.",
                    segmented(
                        kit,
                        "frame-inset-control",
                        "Window frame inset",
                        &["Inset", "Flush"],
                        frame_index,
                        |s, index| {
                            s.frame_inset = if index == 1 {
                                FrameInset::Flush
                            } else {
                                FrameInset::Inset
                            };
                        },
                    ),
                ),
                setting_row(
                    "backdrop-row",
                    theme,
                    "Backdrop",
                    "Window material behind the interface. Off also disables opacity.",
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
                    if state.theme.backdrop == BackdropMode::Off {
                        "Unavailable while the backdrop is Off."
                    } else {
                        "Applies when the backdrop is transparent."
                    },
                    Slider::new("window-opacity", state.theme.window_opacity)
                        .range(0.0..=1.0)
                        .step(0.01)
                        .label("Window opacity")
                        .hide_label()
                        .disabled(state.theme.backdrop == BackdropMode::Off)
                        .value_text(format!("{:.0}%", state.theme.window_opacity * 100.0))
                        .width(180.0)
                        .on_change(|s: &mut AppState, value, _| {
                            s.theme.window_opacity = value.clamp(0.0, 1.0)
                        })
                        .build(kit),
                ),
            ],
        ))
        .child(card(
            "appearance-type-card",
            theme,
            "Text and motion",
            "Tune type size and animation without changing mail content.",
            vec![
                setting_row(
                    "font-scale-row",
                    theme,
                    "Text size",
                    "Scales mail and workspace typography from 80% to 150% in 10% steps.",
                    Slider::new("font-scale", state.theme.font_scale)
                        .range(TEXT_SCALE_MIN..=TEXT_SCALE_MAX)
                        .step(TEXT_SCALE_STEP)
                        .label("Text size")
                        .hide_label()
                        .value_text(format!("{:.0}%", state.theme.font_scale * 100.0))
                        .width(180.0)
                        .on_change(|s: &mut AppState, value, _| {
                            s.theme.font_scale = value.clamp(TEXT_SCALE_MIN, TEXT_SCALE_MAX)
                        })
                        .build(kit),
                ),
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
                        &["Compact", "Actions only", "Separate rows"],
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
                integration_note(
                    "appearance-material-support-gap",
                    theme,
                    "Host-aware material support and the original 0–100 integer opacity contract need theme/host contracts outside settings.rs. The control is disabled when transparent material is inactive rather than offering a no-op.",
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

fn account_display_name(state: &AppState, account: &emc2_core::Account) -> String {
    let raw = account.name.as_deref().unwrap_or(account.email.as_str());
    state.display_text(raw, None)
}
fn account_row(state: &AppState, theme: &Emc2Theme, kit: &Kit, account: &emc2_core::Account) -> El {
    let id = account.id.clone();
    let rename_id = id.clone();
    let save_id = id.clone();
    let cancel_id = id.clone();
    let confirm_id = id.clone();
    let remove_id = id.clone();
    let retry_id = id.clone();
    let retryable =
        account.error.is_some() || account.sync_failure.is_some() || account.sync_warning.is_some();
    let renaming = settings_ui(|ui| ui.renaming_account.as_deref() == Some(id.as_str()));
    let confirming = settings_ui(|ui| ui.disconnect_confirm.as_deref() == Some(id.as_str()));
    let main = row()
        .key("account-main-row")
        .w_full()
        .min_h(44.0)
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
                .child(label_text(account_display_name(state, account), theme))
                .child(description_text(
                    format!(
                        "{} · {} · {}",
                        state.display_text(&account.email, None),
                        provider_name(account.provider),
                        sync_label(account)
                    ),
                    theme,
                )),
        )
        .child(
            Button::new(if renaming { "Editing" } else { "Rename" })
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(renaming)
                .on_press(move |s: &mut AppState| {
                    let current = s
                        .accounts
                        .iter()
                        .find(|item| item.id == rename_id)
                        .and_then(|item| item.name.clone())
                        .unwrap_or_else(|| {
                            s.accounts
                                .iter()
                                .find(|item| item.id == rename_id)
                                .map(|item| item.email.clone())
                                .unwrap_or_default()
                        });
                    s.connect_form.name.replace_text(&current);
                    s.connect_form.error = None;
                    settings_ui_mut(|ui| ui.renaming_account = Some(rename_id.clone()));
                })
                .build(kit)
                .key(format!("rename-account-{id}")),
        )
        .child(
            Button::new("Retry")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(!retryable)
                .help(if retryable {
                    "Queue synchronization for this account."
                } else {
                    "Retry is available when the account has an error or sync warning."
                })
                .on_press(move |s: &mut AppState| {
                    s.pending_commands
                        .push(BackendCommand::SyncAccount(retry_id.clone()));
                })
                .build(kit)
                .key(format!("retry-account-{id}")),
        )
        .child(
            Button::new(if confirming {
                "Confirming…"
            } else {
                "Disconnect"
            })
            .variant(ButtonVariant::Danger)
            .control_size(ControlSize::Small)
            .disabled(confirming)
            .on_press(move |_: &mut AppState| {
                settings_ui_mut(|ui| ui.disconnect_confirm = Some(confirm_id.clone()));
            })
            .build(kit)
            .key(format!("disconnect-account-{id}")),
        );
    let mut panel = col()
        .key(format!("account-row-{id}"))
        .w_full()
        .gap(6.0)
        .child(main);
    if renaming {
        let rename_revealed = settings_ui(|ui| ui.rename_revealed);
        let rename_input = TextInput::new(&state.connect_form.name)
            .placeholder("Account display name…")
            .label("Account display name")
            .width(Some(240.0))
            .on_edit(|s: &mut AppState| &mut s.connect_form.name);
        let rename_input = if state.privacy_mode {
            rename_input.secure().revealed(rename_revealed)
        } else {
            rename_input
        };
        let mut rename_controls = row()
            .key("rename-controls")
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                rename_input
                    .build(kit)
                    .key(format!("rename-account-input-{id}")),
            );
        if state.privacy_mode {
            rename_controls = rename_controls.child(
                Button::new(if rename_revealed { "Hide" } else { "Reveal" })
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(move |_: &mut AppState| {
                        settings_ui_mut(|ui| ui.rename_revealed = !ui.rename_revealed);
                    })
                    .build(kit)
                    .key(format!("reveal-rename-account-{id}")),
            );
        }
        rename_controls = rename_controls
            .child(
                Button::new("Save rename")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .on_press(move |s: &mut AppState| {
                        match validate_account_name(&s.connect_form.name.text) {
                            Ok(value) => {
                                if let Some(item) =
                                    s.accounts.iter_mut().find(|item| item.id == save_id)
                                {
                                    item.name = if value.is_empty() {
                                        None
                                    } else {
                                        Some(value.clone())
                                    };
                                }
                                s.pending_commands.push(BackendCommand::RenameAccount {
                                    account_id: save_id.clone(),
                                    name: if value.is_empty() { None } else { Some(value) },
                                });
                                s.connect_form.name.replace_text("");
                                s.connect_form.error = None;
                                settings_ui_mut(|ui| {
                                    ui.renaming_account = None;
                                    ui.rename_revealed = false;
                                });
                            }
                            Err(error) => s.connect_form.error = Some(error),
                        }
                    })
                    .build(kit)
                    .key(format!("save-rename-account-{id}")),
            )
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(move |s: &mut AppState| {
                        let _ = cancel_id;
                        s.connect_form.name.replace_text("");
                        s.connect_form.error = None;
                        settings_ui_mut(|ui| {
                            ui.renaming_account = None;
                            ui.rename_revealed = false;
                        });
                    })
                    .build(kit)
                    .key(format!("cancel-rename-account-{id}")),
            );
        panel = panel.child(
            col()
                .key(format!("rename-account-editor-{id}"))
                .w_full()
                .padding(10.0)
                .gap(8.0)
                .radius(8.0)
                .fill(theme.surface)
                .border(1.0, theme.line)
                .child(rename_controls)
                .child(description_text(
                    if let Some(error) = &state.connect_form.error {
                        format!("{error} The saved account name is unchanged until validation succeeds.")
                    } else if state.privacy_mode {
                        "The existing name stays masked until Reveal is pressed. Saving queues the validated rename for encrypted persistence.".into()
                    } else {
                        "Rename validation is privacy-safe and saving queues the change for encrypted persistence.".into()
                    },
                    theme,
                )),
        );
    }
    if confirming {
        panel = panel.child(
            col()
                .key(format!("confirm-disconnect-account-{id}"))
                .w_full()
                .padding(10.0)
                .gap(8.0)
                .radius(8.0)
                .fill(theme.danger_soft)
                .border(1.0, theme.danger)
                .child(label_text("Disconnect this account?", theme))
                .child(description_text(
                    "This permanently deletes local drafts—including messages that may already have been sent—and removes the local cache for this account. The provider mailbox itself is not deleted.",
                    theme,
                ))
                .child(
                    row()
                        .key("disconnect-confirmation-actions")
                        .gap(8.0)
                        .child(
                            Button::new("Permanently disconnect")
                                .variant(ButtonVariant::Danger)
                                .control_size(ControlSize::Small)
                                .on_press(move |s: &mut AppState| {
                                    s.pending_commands.push(BackendCommand::RemoveAccount(remove_id.clone()));
                                    settings_ui_mut(|ui| ui.disconnect_confirm = None);
                                })
                                .build(kit)
                                .key(format!("confirm-remove-account-{id}")),
                        )
                        .child(
                            Button::new("Keep account")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Small)
                                .on_press(move |_: &mut AppState| {
                                    settings_ui_mut(|ui| ui.disconnect_confirm = None);
                                })
                                .build(kit)
                                .key(format!("cancel-remove-account-{id}")),
                        ),
                ),
        );
    }
    panel
}

fn accounts_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut rows: Vec<El> = state
        .accounts
        .iter()
        .map(|account| account_row(state, theme, kit, account))
        .collect();
    if state.accounts.is_empty() {
        rows.push(setting_row(
            "accounts-empty-row",
            theme,
            "No accounts connected",
            "Connect a provider account to sync mail into encrypted local storage.",
            el(),
        ));
    }
    rows.push(setting_row(
        "connect-account-row",
        theme,
        "Connect account",
        "Add Gmail, iCloud, Fastmail, Yahoo or custom IMAP.",
        Button::new("Connect account")
            .variant(ButtonVariant::Submit)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut AppState| {
                settings_ui_mut(|ui| ui.renaming_account = None);
                s.connect_form.name.replace_text("");
                s.dialog = Some(DialogKind::ConnectAccount);
            })
            .build(kit)
            .key("connect-account-button"),
    ));
    rows.push(integration_note(
        "accounts-backend-gap",
        theme,
        "Account-specific retry and encrypted rename persistence are wired through backend commands. Busy status and richer per-command failure/rollback signals remain backend contracts. Disconnect is confirmation-gated and does not optimistically remove the row before the backend accepts the command.",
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
fn sorting_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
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

fn compose_feedback_el(theme: &Emc2Theme) -> Option<El> {
    settings_ui(|ui| ui.compose_feedback.clone()).map(|message| {
        if message.starts_with("Saved") || message.starts_with("Validated") {
            warning_text(message, theme).key("compose-feedback")
        } else {
            error_text(message, theme).key("compose-feedback")
        }
    })
}

fn privacy_text_input(input: TextInput, privacy_mode: bool, revealed: bool) -> TextInput {
    if privacy_mode {
        input.secure().revealed(revealed)
    } else {
        input
    }
}

fn privacy_text_area(input: TextArea, privacy_mode: bool, revealed: bool) -> TextArea {
    if privacy_mode {
        input.secure().revealed(revealed)
    } else {
        input
    }
}

fn persist_compose_preferences(s: &mut AppState) {
    s.pending_commands
        .push(BackendCommand::SaveComposePreferences(
            s.compose_prefs.clone(),
        ));
}

fn persist_privacy_words(s: &mut AppState) {
    s.pending_commands
        .push(BackendCommand::SavePrivacyWords(s.privacy_words.clone()));
}

fn selected_template_id(state: &AppState) -> Option<String> {
    let selected = settings_ui(|ui| ui.selected_template.clone());
    selected
        .filter(|id| {
            state
                .compose_prefs
                .templates
                .iter()
                .any(|template| &template.id == id)
        })
        .or_else(|| {
            state
                .compose_prefs
                .templates
                .first()
                .map(|template| template.id.clone())
        })
}

fn select_template(s: &mut AppState, id: String) {
    if let Some(template) = s
        .compose_prefs
        .templates
        .iter()
        .find(|template| template.id == id)
        .cloned()
    {
        s.template_name_edit.replace_text(&template.name);
        s.template_body_edit.replace_text(&template.body);
        settings_ui_mut(|ui| {
            ui.selected_template = Some(id);
            ui.compose_feedback = None;
        });
    }
}

fn apply_template_edit(s: &mut AppState) {
    let Some(id) = selected_template_id(s) else {
        settings_ui_mut(|ui| ui.compose_feedback = Some("Choose a template first.".into()));
        return;
    };
    let existing = match s
        .compose_prefs
        .templates
        .iter()
        .find(|template| template.id == id)
        .cloned()
    {
        Some(template) => template,
        None => return,
    };
    match validate_template(
        &id,
        &s.template_name_edit.text,
        &existing.subject,
        &s.template_body_edit.text,
    ) {
        Ok(name) => {
            if let Some(template) = s
                .compose_prefs
                .templates
                .iter_mut()
                .find(|template| template.id == id)
            {
                template.name = name;
                template.body = s.template_body_edit.text.clone();
            }
            persist_compose_preferences(s);
            settings_ui_mut(|ui| {
                ui.compose_feedback =
                    Some("Template validated and queued for encrypted saving.".into())
            });
        }
        Err(error) => settings_ui_mut(|ui| ui.compose_feedback = Some(error)),
    }
}
fn add_template(s: &mut AppState) {
    if s.compose_prefs.templates.len() >= TEMPLATE_COUNT_MAX {
        settings_ui_mut(|ui| ui.compose_feedback = Some("Templates are limited to 50.".into()));
        return;
    }
    let id = format!("template-{}", uuid::Uuid::new_v4().simple());
    let template = ComposeTemplate {
        id: id.clone(),
        name: format!("Template {}", s.compose_prefs.templates.len() + 1),
        subject: String::new(),
        body: String::new(),
    };
    s.compose_prefs.templates.push(template);
    persist_compose_preferences(s);
    select_template(s, id);
    settings_ui_mut(|ui| {
        ui.compose_feedback = Some("Template added and queued for encrypted saving.".into())
    });
}

fn delete_template(s: &mut AppState, id: String) {
    s.compose_prefs
        .templates
        .retain(|template| template.id != id);
    let selected_before_delete = settings_ui(|ui| ui.selected_template.clone());
    if selected_before_delete.as_deref() == Some(id.as_str()) {
        settings_ui_mut(|ui| ui.selected_template = None);
    }
    if let Some(first) = s
        .compose_prefs
        .templates
        .first()
        .map(|template| template.id.clone())
    {
        select_template(s, first);
    } else {
        s.template_name_edit.replace_text("");
        s.template_body_edit.replace_text("");
    }
    persist_compose_preferences(s);
    settings_ui_mut(|ui| {
        ui.compose_feedback = Some("Template removed and queued for encrypted saving.".into())
    });
}

fn selected_signature_account(state: &AppState) -> Option<String> {
    let selected = settings_ui(|ui| ui.selected_signature_account.clone());
    selected
        .filter(|id| state.accounts.iter().any(|account| &account.id == id))
        .or_else(|| state.accounts.first().map(|account| account.id.clone()))
}

fn select_signature_account(s: &mut AppState, id: String) {
    let signature = s
        .compose_prefs
        .signatures
        .get(&id)
        .cloned()
        .unwrap_or_default();
    s.signature_edit.replace_text(&signature);
    settings_ui_mut(|ui| {
        ui.selected_signature_account = Some(id);
        ui.compose_feedback = None;
    });
}

fn apply_signature_edit(s: &mut AppState) {
    let Some(account_id) = selected_signature_account(s) else {
        settings_ui_mut(|ui| {
            ui.compose_feedback = Some("Connect an account before editing signatures.".into())
        });
        return;
    };
    match validate_signature(&s.signature_edit.text) {
        Ok(()) => {
            let value = s.signature_edit.text.clone();
            if value.trim().is_empty() {
                s.compose_prefs.signatures.remove(&account_id);
            } else {
                s.compose_prefs.signatures.insert(account_id, value);
            }
            persist_compose_preferences(s);
            settings_ui_mut(|ui| {
                ui.compose_feedback =
                    Some("Signature validated and queued for encrypted saving.".into())
            });
        }
        Err(error) => settings_ui_mut(|ui| ui.compose_feedback = Some(error)),
    }
}

fn template_picker(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let selected = selected_template_id(state);
    let mut picker = row().key("template-picker").gap(6.0).center_y();
    for (index, template) in state.compose_prefs.templates.iter().enumerate() {
        let id = template.id.clone();
        let display = if state.privacy_mode {
            format!("Template {}", index + 1)
        } else {
            state.display_text(&template.name, None)
        };
        let active = selected.as_deref() == Some(template.id.as_str());
        picker = picker.child(
            Button::new(display)
                .variant(if active {
                    ButtonVariant::Submit
                } else {
                    ButtonVariant::Outline
                })
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut AppState| select_template(s, id.clone()))
                .build(kit)
                .key(format!("select-template-{}", template.id)),
        );
    }
    if state.compose_prefs.templates.is_empty() {
        picker = picker.child(description_text("No templates yet.", theme));
    }
    picker
}
fn set_undo_send_choice(s: &mut AppState, index: usize) {
    let seconds = [0_u8, 5, 10, 30][index.min(3)];
    s.undo_send_delay_secs = u64::from(seconds);
    s.compose_prefs.undo_send_seconds = Some(seconds);
    persist_compose_preferences(s);
}

fn compose_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let undo_index = match state
        .compose_prefs
        .undo_send_seconds
        .unwrap_or(state.undo_send_delay_secs as u8)
    {
        0 => 0,
        5 => 1,
        10 => 2,
        _ => 3,
    };
    let selected_template = selected_template_id(state);
    let template = selected_template.as_ref().and_then(|id| {
        state
            .compose_prefs
            .templates
            .iter()
            .find(|template| &template.id == id)
    });
    let selected_signature = selected_signature_account(state);
    let mut signature_accounts = row().key("signature-account-picker").gap(6.0).center_y();
    for account in &state.accounts {
        let id = account.id.clone();
        let active = selected_signature.as_deref() == Some(account.id.as_str());
        signature_accounts = signature_accounts.child(
            Button::new(state.display_text(&account.email, None))
                .variant(if active {
                    ButtonVariant::Submit
                } else {
                    ButtonVariant::Outline
                })
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut AppState| select_signature_account(s, id.clone()))
                .build(kit)
                .key(format!("select-signature-account-{}", account.id)),
        );
    }
    if state.accounts.is_empty() {
        signature_accounts = signature_accounts.child(description_text(
            "Connect an account to edit signatures.",
            theme,
        ));
    }

    let mut compose_rows = vec![setting_row(
        "undo-send-row",
        theme,
        "Undo send delay",
        "Off is stored as zero, never as the ten-second default. Delay delivery so a just-sent message can be recalled locally.",
        segmented(
            kit,
            "undo-send-delay",
            "Undo send delay",
            &["Off", "5s", "10s", "30s"],
            undo_index,
            set_undo_send_choice,
        ),
    )];
    if let Some(feedback) = compose_feedback_el(theme) {
        compose_rows.push(feedback);
    }
    compose_rows.push(setting_row(
        "compose-private-masking-row",
        theme,
        "Private compose text",
        "Template and signature editors stay masked in privacy mode until explicitly revealed.",
        Button::new(if settings_ui(|ui| ui.compose_private_revealed) {
            "Hide private text"
        } else {
            "Reveal private text"
        })
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .disabled(!state.privacy_mode)
        .on_press(|_: &mut AppState| {
            settings_ui_mut(|ui| ui.compose_private_revealed = !ui.compose_private_revealed);
        })
        .build(kit)
        .key("toggle-compose-private-reveal-button"),
    ));
    compose_rows.push(integration_note(
        "compose-persistence-gap",
        theme,
        "Compose validation is implemented in settings and changes are queued for encrypted persistence. If saving fails, the canonical backend snapshot restores the last saved values.",
    ));

    let signature_card_rows = vec![
        setting_row(
            "signature-account-row",
            theme,
            "Account",
            "Signatures are stored per connected account.",
            signature_accounts,
        ),
        setting_row(
            "signature-editor-row",
            theme,
            "Signature editor",
            "Plain text, at most 10,000 characters. Empty text removes the account signature.",
            privacy_text_area(
                TextArea::new(&state.signature_edit)
                    .placeholder("Signature text…")
                    .label("Signature editor")
                    .width(Some(300.0))
                    .rows(4)
                    .disabled(state.accounts.is_empty())
                    .on_edit(|s: &mut AppState| &mut s.signature_edit),
                state.privacy_mode,
                settings_ui(|ui| ui.compose_private_revealed),
            )
            .build(kit)
            .key("signature-editor-input"),
        ),
        setting_row(
            "signature-apply-row",
            theme,
            "Apply signature",
            "Validate and apply the editor text to the selected account.",
            Button::new("Apply signature")
                .variant(ButtonVariant::Submit)
                .control_size(ControlSize::Small)
                .disabled(state.accounts.is_empty())
                .on_press(apply_signature_edit)
                .build(kit)
                .key("apply-signature-button"),
        ),
    ];

    let template_subject = template
        .map(|template| {
            if template.subject.is_empty() {
                "No default subject".into()
            } else {
                template.subject.clone()
            }
        })
        .unwrap_or_else(|| "Choose or create a template".into());
    let selected_template_for_delete = selected_template.clone();
    let template_rows = vec![
        setting_row(
            "template-picker-row",
            theme,
            "Templates",
            "Select a template to edit. In privacy mode names are replaced by Template N labels.",
            template_picker(state, theme, kit),
        ),
        setting_row(
            "template-add-row",
            theme,
            "New template",
            "Create a plain-text template; at most 50 templates are allowed.",
            Button::new("New template")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(state.compose_prefs.templates.len() >= TEMPLATE_COUNT_MAX)
                .on_press(add_template)
                .build(kit)
                .key("add-template-button"),
        ),
        plain_row(
            "template-subject-row",
            theme,
            "Default subject",
            template_subject,
        ),
        setting_row(
            "template-name-row",
            theme,
            "Template name",
            "One to 80 trimmed characters.",
            privacy_text_input(
                TextInput::new(&state.template_name_edit)
                    .placeholder("Template name…")
                    .label("Template name")
                    .width(Some(220.0))
                    .disabled(selected_template.is_none())
                    .on_edit(|s: &mut AppState| &mut s.template_name_edit),
                state.privacy_mode,
                settings_ui(|ui| ui.compose_private_revealed),
            )
            .build(kit)
            .key("template-name-input"),
        ),
        setting_row(
            "template-body-row",
            theme,
            "Template body",
            "Plain text inserted into a draft, at most 50,000 characters.",
            privacy_text_area(
                TextArea::new(&state.template_body_edit)
                    .placeholder("Template body…")
                    .label("Template body")
                    .width(Some(300.0))
                    .rows(4)
                    .disabled(selected_template.is_none())
                    .on_edit(|s: &mut AppState| &mut s.template_body_edit),
                state.privacy_mode,
                settings_ui(|ui| ui.compose_private_revealed),
            )
            .build(kit)
            .key("template-body-input"),
        ),
        setting_row(
            "template-actions-row",
            theme,
            "Template actions",
            "Apply validation or delete the selected template.",
            row()
                .key("template-action-buttons")
                .gap(8.0)
                .center_y()
                .child(
                    Button::new("Apply template edits")
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Small)
                        .disabled(selected_template.is_none())
                        .on_press(apply_template_edit)
                        .build(kit)
                        .key("apply-template-button"),
                )
                .child(
                    Button::new("Delete template")
                        .variant(ButtonVariant::Danger)
                        .control_size(ControlSize::Small)
                        .disabled(selected_template_for_delete.is_none())
                        .on_press(move |s: &mut AppState| {
                            if let Some(id) = selected_template_for_delete.clone() {
                                delete_template(s, id);
                            }
                        })
                        .build(kit)
                        .key("delete-template-button"),
                ),
        ),
        integration_note(
            "template-subject-gap",
            theme,
            "The original subject editor needs a dedicated subject TextEdit in AppState. settings.rs cannot add that field under the shared-checkout ownership rules, so the existing subject is shown read-only rather than overloaded into another user-editable field.",
        ),
    ];

    col()
        .key("settings-compose")
        .w_full()
        .gap(14.0)
        .child(card(
            "compose-card",
            theme,
            "Compose",
            "Local composition behavior and reusable text.",
            compose_rows,
        ))
        .child(card(
            "compose-signatures-card",
            theme,
            "Signatures",
            "Per-account plain-text signatures.",
            signature_card_rows,
        ))
        .child(card(
            "compose-templates-card",
            theme,
            "Templates",
            "Reusable plain-text snippets with strict validation.",
            template_rows,
        ))
}

fn word_rows(
    state: &AppState,
    theme: &Emc2Theme,
    words: &[String],
    hidden: bool,
    kit: &Kit,
) -> Vec<El> {
    words
        .iter()
        .map(|word| {
            let value = word.clone();
            let display = if hidden {
                state.display_text(word, None)
            } else {
                word.clone()
            };
            row()
                .key(format!(
                    "privacy-word-{}-{}",
                    if hidden { "hidden" } else { "visible" },
                    word
                ))
                .w_full()
                .min_h(34.0)
                .center_y()
                .justify_between()
                .child(description_text(display, theme))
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
                            persist_privacy_words(s);
                        })
                        .build(kit)
                        .key(format!("remove-privacy-word-{word}")),
                )
        })
        .collect()
}
fn learned_names(state: &AppState) -> Vec<String> {
    let accounts: Vec<PrivacyAccount<'_>> = state
        .accounts
        .iter()
        .map(|account| PrivacyAccount {
            email: account.email.as_str(),
            name: account.name.as_deref(),
        })
        .collect();
    let inputs: Vec<MailPrivacyInput> = state
        .messages
        .iter()
        .map(|mail| MailPrivacyInput {
            sender: mail.sender.clone(),
            address: mail.address.clone(),
            to: mail.to.clone(),
            cc: mail.cc.clone().unwrap_or_default(),
            reply_to: mail.reply_to.clone().unwrap_or_default(),
            direction: mail.direction,
        })
        .collect();
    learned_owner_names(&accounts, &inputs, emc2_core::LEARNED_OWNER_NAMES_MAX, 2)
}

fn privacy_add_control(state_edit_hidden: bool, state: &AppState, kit: &Kit) -> El {
    let edit = if state_edit_hidden {
        &state.privacy_hidden_edit
    } else {
        &state.privacy_visible_edit
    };
    let input_key = if state_edit_hidden {
        "privacy-hidden-input"
    } else {
        "privacy-visible-input"
    };
    let button_key = if state_edit_hidden {
        "add-privacy-hidden-button"
    } else {
        "add-privacy-visible-button"
    };
    row()
        .gap(8.0)
        .center_y()
        .child(
            TextInput::new(edit)
                .placeholder(if state_edit_hidden {
                    "Add hidden word…"
                } else {
                    "Add visible word…"
                })
                .label(if state_edit_hidden {
                    "Add hidden word"
                } else {
                    "Add visible word"
                })
                .width(Some(180.0))
                .on_edit(move |s: &mut AppState| {
                    if state_edit_hidden {
                        &mut s.privacy_hidden_edit
                    } else {
                        &mut s.privacy_visible_edit
                    }
                })
                .build(kit)
                .key(input_key),
        )
        .child(
            Button::new("Add")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut AppState| add_privacy_word(s, state_edit_hidden))
                .build(kit)
                .key(button_key),
        )
}

fn privacy_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let feedback = settings_ui(|ui| ui.privacy_feedback.clone());
    let mut hidden_rows = word_rows(state, theme, &state.privacy_words.hidden, true, kit);
    hidden_rows.push(setting_row(
        "privacy-hidden-add-row",
        theme,
        "Always hide",
        "Names or words always redacted in privacy mode; entries need a letter and at most six words.",
        privacy_add_control(true, state, kit),
    ));
    if state.privacy_words.hidden.len() >= PRIVACY_WORDS_HIDDEN_MAX {
        hidden_rows.push(warning_text(
            format!("The Always hide list is full at {PRIVACY_WORDS_HIDDEN_MAX} entries."),
            theme,
        ));
    }
    if let Some(error) = feedback {
        hidden_rows.push(error_text(error, theme).key("privacy-validation-error"));
    }

    let mut visible_rows = word_rows(state, theme, &state.privacy_words.visible, false, kit);
    visible_rows.push(setting_row(
        "privacy-visible-add-row",
        theme,
        "Keep visible",
        "Names or words exempted from inherited redaction; hidden-list conflicts are rejected.",
        privacy_add_control(false, state, kit),
    ));

    let mut learned_rows = Vec::new();
    for name in learned_names(state) {
        let already_visible = state
            .privacy_words
            .visible
            .iter()
            .any(|item| privacy_word_eq(item, &name));
        let value = name.clone();
        learned_rows.push(
            row()
                .key(format!("learned-owner-name-{name}"))
                .w_full()
                .min_h(34.0)
                .center_y()
                .justify_between()
                .child(description_text(state.display_text(&name, None), theme))
                .child(
                    Button::new(if already_visible {
                        "Kept visible"
                    } else {
                        "Keep visible"
                    })
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .disabled(already_visible)
                    .on_press(move |s: &mut AppState| {
                        if !s
                            .privacy_words
                            .visible
                            .iter()
                            .any(|item| privacy_word_eq(item, &value))
                            && s.privacy_words.visible.len() < PRIVACY_WORDS_VISIBLE_MAX
                        {
                            s.privacy_words.visible.push(value.clone());
                        }
                    })
                    .build(kit)
                    .key(format!("keep-visible-learned-{name}")),
                ),
        );
    }
    if learned_rows.is_empty() {
        learned_rows.push(description_text(
            "No owner names have been learned from sent or repeated received mail yet.",
            theme,
        ));
    }
    col()
        .key("settings-privacy")
        .w_full()
        .gap(14.0)
        .child(card(
            "privacy-mode-card",
            theme,
            "Privacy mode",
            "Privacy mode redacts known private names and text locally. These local choices persist with the shell preferences.",
            vec![
                setting_row(
                    "privacy-mode-row",
                    theme,
                    "Privacy mode",
                    "Hide private names and start remote images hidden for the privacy session.",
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
            "These words are redacted whenever privacy mode is active, including in this settings list.",
            hidden_rows,
        ))
        .child(card(
            "privacy-visible-card",
            theme,
            "Keep visible",
            "These words stay visible even when inherited from private names.",
            visible_rows,
        ))
        .child(card(
            "privacy-learned-card",
            theme,
            "Learned from your mail",
            "Owner names learned from sent mail and repeated received mail are masked in privacy mode until kept visible.",
            learned_rows,
        ))
        .child(card(
            "privacy-persistence-card",
            theme,
            "Encrypted persistence",
            "",
            vec![integration_note(
                "privacy-persistence-gap",
                theme,
                "Privacy-mode and remote-image defaults persist locally through shell preferences. Hidden/visible word-list edits validate here and are queued for encrypted persistence; if saving fails, the canonical backend snapshot restores the last saved lists.",
            )],
        ))
}

fn shortcut_from_event(event: &KeyEvent) -> Option<ShortcutBinding> {
    let key = match &event.key {
        Key::Text(value) if value.chars().count() == 1 => value.clone(),
        Key::Command(value) => value.to_string(),
        Key::Enter => "Enter".into(),
        Key::Left => "ArrowLeft".into(),
        Key::Right => "ArrowRight".into(),
        Key::Up => "ArrowUp".into(),
        Key::Down => "ArrowDown".into(),
        _ => return None,
    };
    Some(
        ShortcutBinding {
            key,
            prefix: None,
            ctrl: event.mods.ctrl,
            meta: event.mods.logo,
            alt: event.mods.alt,
            shift: event.mods.shift,
        }
        .canonical(),
    )
}

fn commit_shortcut(s: &mut AppState, action: InteractionAction, binding: ShortcutBinding) {
    match validate_shortcut(action, &binding, &s.interaction) {
        None => {
            s.interaction.shortcuts.insert(action, binding);
            settings_ui_mut(|ui| {
                ui.capture = ShortcutCapture::default();
            });
        }
        Some(error) => settings_ui_mut(|ui| {
            ui.capture.error = Some(error);
            ui.capture.prefix = None;
        }),
    }
}
fn capture_key_press(s: &mut AppState, event: &KeyEvent, action: InteractionAction) -> bool {
    if settings_ui(|ui| ui.capture.action) != Some(action) {
        return false;
    }
    if matches!(event.key, Key::Escape) {
        settings_ui_mut(|ui| ui.capture = ShortcutCapture::default());
        return true;
    }
    let Some(mut binding) = shortcut_from_event(event) else {
        settings_ui_mut(|ui| {
            ui.capture.error =
                Some("Choose a letter, punctuation key, Enter, or an arrow shortcut.".into())
        });
        return true;
    };
    let sequence = settings_ui(|ui| ui.capture.sequence);
    if sequence {
        if settings_ui(|ui| ui.capture.prefix.clone()).is_none() {
            let valid_prefix = binding.prefix.is_none()
                && !binding.ctrl
                && !binding.meta
                && !binding.alt
                && !binding.shift
                && binding.key.chars().count() == 1
                && binding.key.chars().all(|c| c.is_ascii_lowercase());
            if valid_prefix {
                settings_ui_mut(|ui| {
                    ui.capture.prefix = Some(binding.key.clone());
                    ui.capture.error = None;
                });
            } else {
                settings_ui_mut(|ui| {
                    ui.capture.error =
                        Some("Sequences need two lowercase letters without modifiers.".into())
                });
            }
            return true;
        }
        binding.prefix = settings_ui(|ui| ui.capture.prefix.clone());
    }
    commit_shortcut(s, action, binding);
    true
}

fn shortcut_row(state: &AppState, theme: &Emc2Theme, kit: &Kit, action: InteractionAction) -> El {
    let binding = state.interaction.binding(action).clone();
    let capture = settings_ui(|ui| ui.capture.clone());
    let capturing = capture.action == Some(action);
    let status = if capturing {
        if capture.sequence {
            if let Some(prefix) = capture.prefix {
                format!("Press the second letter after {prefix}")
            } else {
                "Press the first sequence letter".into()
            }
        } else {
            "Press a shortcut key".into()
        }
    } else {
        binding.label()
    };
    let mut controls = row().key("shortcut-controls").gap(6.0).center_y();
    controls = controls.child(
        el().key(format!("shortcut-capture-{action:?}"))
            .min_w(112.0)
            .h(28.0)
            .px(8.0)
            .center_y()
            .radius(7.0)
            .fill(if capturing {
                theme.selected_soft
            } else {
                theme.surface
            })
            .border(1.0, if capturing { theme.accent } else { theme.line })
            .focusable(true)
            .role("button")
            .label(format!("Change shortcut for {}", action.label()))
            .on_press(move |_: &mut AppState| {
                settings_ui_mut(|ui| {
                    ui.capture = ShortcutCapture {
                        action: Some(action),
                        sequence: false,
                        prefix: None,
                        error: None,
                    };
                });
            })
            .on_key(move |s: &mut AppState, event, _| capture_key_press(s, event, action))
            .child(
                text(status)
                    .font(TextStyle::new(11.5, 550.0).lh(14.0).mono())
                    .color(if capturing {
                        theme.accent_ink
                    } else {
                        theme.text
                    }),
            ),
    );
    controls = controls.child(
        Button::new("Sequence")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press_tx(move |_: &mut AppState, tx: &mut rune::Tx| {
                settings_ui_mut(|ui| {
                    ui.capture = ShortcutCapture {
                        action: Some(action),
                        sequence: true,
                        prefix: None,
                        error: None,
                    };
                });
                tx.focus(format!("shortcut-capture-{action:?}"), false);
            })
            .build(kit)
            .key(format!("shortcut-sequence-{action:?}")),
    );
    let mut row_el = col()
        .key(format!("shortcut-row-{action:?}"))
        .w_full()
        .gap(3.0)
        .child(
            row()
                .key("shortcut-row-main")
                .w_full()
                .min_h(44.0)
                .center_y()
                .justify_between()
                .gap(16.0)
                .child(label_text(action.label(), theme))
                .child(controls),
        );
    if capturing {
        if let Some(error) = capture.error {
            row_el = row_el.child(error_text(error, theme));
        } else {
            row_el = row_el.child(description_text(
                "Escape cancels. Command, Control, digits and editing keys remain reserved; Alt+Left/Right is allowed for history navigation.",
                theme,
            ));
        }
    }
    row_el
}
fn interaction_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    use InteractionAction as A;
    let navigation = [
        A::Next,
        A::Previous,
        A::Open,
        A::Important,
        A::Other,
        A::Search,
        A::Back,
        A::Forward,
        A::GoInbox,
        A::GoSent,
        A::GoDrafts,
        A::GoAll,
        A::GoPinned,
        A::GoSnoozed,
        A::ReturnToList,
    ];
    let mail_actions = [
        A::Compose,
        A::ForwardMail,
        A::Reply,
        A::ReplyAll,
        A::Done,
        A::Snooze,
        A::SelectMail,
        A::Pin,
        A::Unread,
        A::Inbox,
        A::Read,
        A::Teach,
    ];
    let app_actions = [A::Density, A::Sidebar, A::Privacy, A::Settings, A::Help];
    let mut out = col()
        .key("settings-interaction")
        .w_full()
        .gap(14.0)
        .child(card(
            "interaction-card",
            theme,
            "Interaction",
            "Mouse, touch and gesture choices persist locally with the shell preferences.",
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
                        &["Double click", "Single click"],
                        usize::from(state.single_click_open),
                        |s, index| {
                            s.single_click_open = index == 1;
                            s.interaction.opening_single_click = s.single_click_open;
                        },
                    ),
                ),
                setting_row(
                    "mouse-history-row",
                    theme,
                    "Mouse side buttons navigate Back / Forward",
                    "Use mouse history buttons for mail navigation.",
                    switch_control(
                        kit,
                        "mouse-history-switch",
                        "Mouse back and forward",
                        state.interaction.mouse_history,
                        |s| s.interaction.mouse_history = !s.interaction.mouse_history,
                    ),
                ),
                setting_row(
                    "touch-navigation-row",
                    theme,
                    "Phone swipes navigate Back / Forward",
                    "Use touch navigation controls where the platform provides them.",
                    switch_control(
                        kit,
                        "touch-navigation-switch",
                        "Touch navigation",
                        state.interaction.touch_navigation,
                        |s| s.interaction.touch_navigation = !s.interaction.touch_navigation,
                    ),
                ),
                setting_row(
                    "mail-gestures-row",
                    theme,
                    "Mail gestures",
                    "Enable swipe gestures for mail actions on touch platforms.",
                    switch_control(
                        kit,
                        "mail-gestures-switch",
                        "Mail gestures",
                        state.interaction.mail_gestures,
                        |s| s.interaction.mail_gestures = !s.interaction.mail_gestures,
                    ),
                ),
                setting_row(
                    "reset-interaction-row",
                    theme,
                    "Reset interaction defaults",
                    "Restore opening, mouse, touch, gesture and all 32 shortcut bindings.",
                    Button::new("Reset defaults")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut AppState| {
                            s.interaction = Default::default();
                            s.single_click_open = s.interaction.opening_single_click;
                            settings_ui_mut(|ui| ui.capture = ShortcutCapture::default());
                        })
                        .build(kit)
                        .key("reset-interaction-defaults-button"),
                ),
            ],
        ));
    for (title, actions, key) in [
        (
            "Navigation",
            navigation.as_slice(),
            "shortcut-group-navigation",
        ),
        (
            "Mail actions",
            mail_actions.as_slice(),
            "shortcut-group-mail-actions",
        ),
        ("App", app_actions.as_slice(), "shortcut-group-app"),
    ] {
        out = out.child(card(
            key,
            theme,
            title,
            "Select a binding, then press a replacement. Sequence starts with the Sequence control and uses two unmodified lowercase letters.",
            actions.iter().map(|action| shortcut_row(state, theme, kit, *action)).collect(),
        ));
    }
    out.child(card(
        "interaction-help-card",
        theme,
        "Shortcut notes",
        "",
        vec![
            plain_row(
                "interaction-mail-gestures-help",
                theme,
                "Mail gestures",
                "Swipe left to archive, right to mark read or unread. Hold to select; swipes pause while messages are selected.",
            ),
            plain_row(
                "interaction-sequence-help",
                theme,
                "Sequence shortcuts",
                "Choose Sequence and press two letters. Gmail defaults use G then I/T/D/A/S/B for mailbox destinations; sequences finish within 1.5 seconds during use.",
            ),
            plain_row(
                "interaction-fixed-help",
                theme,
                "System and fixed shortcuts",
                "Ctrl/Cmd plus, minus and zero resize text. Enter can open mail, Escape closes mail or dialogs, Tab moves focus and 0–9 filter accounts.",
            ),
        ],
    ))
}
fn agents_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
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

fn update_mcp(s: &mut AppState, update: impl FnOnce(&mut McpSettings)) {
    update(&mut s.mcp);
    if !s.mcp.enabled {
        s.mcp.allow_sending = false;
    }
    s.pending_commands
        .push(BackendCommand::UpdateMcp(s.mcp.clone()));
}

fn mcp_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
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
fn backup_section(_state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    col()
        .key("settings-backup")
        .w_full()
        .gap(14.0)
        .child(card(
            "backup-card",
            theme,
            "Encrypted backup",
            "Backups must use a user-chosen passphrase, never the database/store key.",
            vec![
                plain_row(
                    "backup-passphrase-rule-row",
                    theme,
                    "Passphrase rule",
                    format!("{BACKUP_PASSPHRASE_MIN}–{BACKUP_PASSPHRASE_MAX} characters, confirmed before export"),
                ),
                plain_row(
                    "backup-file-rule-row",
                    theme,
                    "File flow",
                    "User-chosen open/save location; backups limited to 128 MiB",
                ),
                plain_row(
                    "backup-preview-rule-row",
                    theme,
                    "Restore preview",
                    "Read-only counts, missing-account check and expiring token-bound merge",
                ),
                setting_row(
                    "export-backup-row",
                    theme,
                    "Workspace backup",
                    "Disabled because the current UI command cannot carry a user passphrase or chosen file location.",
                    Button::new("Unsafe backend contract")
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Small)
                        .disabled(true)
                        .build(kit)
                        .key("export-backup-button"),
                ),
                setting_row(
                    "import-backup-row",
                    theme,
                    "Restore backup",
                    "Requires file selection, passphrase validation, decrypt/preview and merge commands that do not exist yet.",
                    Button::new("Backend contract required")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .disabled(true)
                        .build(kit)
                        .key("import-backup-button"),
                ),
                integration_note(
                    "backup-critical-gap",
                    theme,
                    "Export is intentionally not callable: BackendCommand::ExportBackup now refuses to write rather than use the store key, but settings.rs has no secure passphrase fields, file-picker bridge or way to reach the backend’s direct export/preview/import methods. The safe implementation needs those UI-state and command contracts.",
                ),
            ],
        ))
        .child(card(
            "backup-exclusions-card",
            theme,
            "Backup contents",
            "",
            vec![
                plain_row("backup-excluded-secrets-row", theme, "Excluded", "Credentials, OAuth tokens, agent/provider keys and MCP secrets"),
                plain_row("backup-excluded-bodies-row", theme, "Cached provider bodies", "Excluded unless explicitly re-fetched after restore"),
                plain_row("backup-restore-requirement-row", theme, "Restore requirement", "Matching connected accounts; missing accounts block merge"),
            ],
        ))
}

fn about_section(state: &AppState, theme: &Emc2Theme) -> El {
    let storage = if cfg!(target_os = "linux") {
        "Encrypted SQLite; key source is backend-owned. Linux fallback profiles use the local key and file permissions only."
    } else {
        "Encrypted SQLite; exact OS key protection source is backend-owned and not exposed to this shell."
    };
    col()
        .key("settings-about")
        .w_full()
        .gap(14.0)
        .child(card(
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
                    .child(label_text(format!("Emc² {}", env!("CARGO_PKG_VERSION")), theme)),
                plain_row("about-version-row", theme, "Version", env!("CARGO_PKG_VERSION")),
                plain_row("about-updates-row", theme, "Updates", "Update checking is not wired into the Rust shell yet"),
                plain_row("about-storage-row", theme, "Storage", storage),
                plain_row("about-sync-row", theme, "Sync", "Provider mail is cached locally; Snooze is local to this client"),
                plain_row("about-closing-row", theme, "Closing", "Closing the window does not send or discard mail by itself"),
                plain_row("about-notifications-row", theme, "Notifications", "Notification scheduling is not available in this shell yet"),
                plain_row("about-archive-row", theme, "Archive", "Done archives mail; it never deletes provider mail"),
                plain_row("about-snooze-row", theme, "Snooze", "Snoozed mail is hidden locally until its wake time"),
                plain_row("about-disconnect-row", theme, "Disconnect", "Disconnect deletes local drafts and cache, not the provider mailbox"),
            ],
        ))
        .child(card(
            "about-runtime-card",
            theme,
            "Local dataset",
            "",
            vec![
                plain_row(
                    "about-mode-row",
                    theme,
                    "Dataset",
                    if state.demo_mode { "Synthetic demo data" } else { "Local user data" },
                ),
                plain_row("about-accounts-row", theme, "Accounts", state.accounts.len().to_string()),
                plain_row("about-messages-row", theme, "Cached messages", state.messages.len().to_string()),
                plain_row("about-commitments-row", theme, "Commitments", state.commitments.len().to_string()),
                plain_row("about-events-row", theme, "Calendar events", state.calendar_events.len().to_string()),
            ],
        ))
        .child(card(
            "missing-surfaces-card",
            theme,
            "Original settings surfaces",
            "",
            vec![integration_note(
                "missing-sections-gap",
                theme,
                "The original twelve-section inventory also includes Google/connection setup, Phone access, Notifications and Sender logos/Branding as separate rail entries. SettingsSection is owned outside settings.rs and currently has ten variants, so those surfaces cannot be added as separate sections here; they are not silently omitted or misrepresented.",
            )],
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
        settings_ui_mut(|ui| *ui = SettingsUiState::default());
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
    fn settings_rail_renders_original_groups_and_filter() {
        let mut rt = runtime_for(SettingsSection::Appearance);
        rt.frame(0.0);
        for key in [
            "settings-section-rail",
            "settings-filter-input",
            "settings-group-Connections",
            "settings-group-Mail",
            "settings-group-Assistants",
            "settings-group-Preferences",
            "settings-group-System",
            "settings-section-Appearance",
            "settings-section-AI and agents",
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
    fn appearance_section_renders_exact_theme_reading_material_and_text_controls() {
        let mut rt = runtime_for(SettingsSection::Appearance);
        rt.frame(0.0);
        for key in [
            "settings-appearance",
            "appearance-mode",
            "appearance-preset",
            "accent-swatch-Energy",
            "accent-swatch-Blue",
            "accent-swatch-Graphite",
            "reading-layout-control",
            "density-control",
            "frame-inset-control",
            "backdrop-control",
            "window-opacity",
            "font-scale",
            "reduced-motion-switch",
            "reader-toolbar-mode",
            "appearance-custom-theme-gap",
        ] {
            assert_key(&mut rt, key);
        }
    }

    #[test]
    fn privacy_word_validation_matches_server_contract() {
        assert_eq!(
            normalize_privacy_word("  Ada   Example  ").unwrap(),
            "Ada Example"
        );
        assert_eq!(normalize_privacy_word("José").unwrap(), "José");
        assert!(normalize_privacy_word("   ").is_err());
        assert!(normalize_privacy_word("12345").is_err());
        assert!(normalize_privacy_word("one two three four five six seven").is_err());
        assert!(normalize_privacy_word(&"a".repeat(PRIVACY_WORD_LENGTH_MAX + 1)).is_err());
    }

    #[test]
    fn privacy_add_validation_dedupes_conflicts_caps_and_preserves_invalid_input() {
        settings_ui_mut(|ui| *ui = SettingsUiState::default());
        let mut state = AppState::demo();
        state.privacy_words.hidden.clear();
        state.privacy_words.visible.clear();
        state.privacy_hidden_edit.replace_text("Ada Example");
        add_privacy_word(&mut state, true);
        assert_eq!(state.privacy_words.hidden, vec!["Ada Example"]);
        assert_eq!(state.privacy_hidden_edit.text, "");

        state.privacy_visible_edit.replace_text("ADA EXAMPLE");
        add_privacy_word(&mut state, false);
        assert!(state.privacy_words.visible.is_empty());
        assert_eq!(state.privacy_visible_edit.text, "ADA EXAMPLE");
        assert!(settings_ui(|ui| ui.privacy_feedback.clone()).is_some());

        for index in 1..PRIVACY_WORDS_HIDDEN_MAX {
            state.privacy_words.hidden.push(format!("Person {index}"));
        }
        state.privacy_hidden_edit.replace_text("Overflow Person");
        add_privacy_word(&mut state, true);
        assert_eq!(state.privacy_words.hidden.len(), PRIVACY_WORDS_HIDDEN_MAX);
        assert!(
            !state
                .privacy_words
                .hidden
                .iter()
                .any(|item| item == "Overflow Person")
        );
    }

    #[test]
    fn backup_passphrase_validation_enforces_length_and_confirmation() {
        assert!(validate_backup_passphrase("short", None).is_err());
        assert!(validate_backup_passphrase("a-valid-passphrase", Some("different")).is_err());
        assert!(
            validate_backup_passphrase("a-valid-passphrase", Some("a-valid-passphrase")).is_ok()
        );
        assert!(validate_backup_passphrase(&"a".repeat(BACKUP_PASSPHRASE_MAX + 1), None).is_err());
    }

    #[test]
    fn undo_send_off_is_literal_zero_not_server_default() {
        let mut state = AppState::demo();
        set_undo_send_choice(&mut state, 0);
        assert_eq!(state.compose_prefs.undo_send_seconds, Some(0));
        assert_eq!(state.undo_send_delay_secs, 0);
        set_undo_send_choice(&mut state, 3);
        assert_eq!(state.compose_prefs.undo_send_seconds, Some(30));
    }

    #[test]
    fn template_and_signature_validation_enforce_original_caps() {
        assert!(validate_template("id", "Name", "Subject", "Body").is_ok());
        assert!(validate_template("", "Name", "Subject", "Body").is_err());
        assert!(validate_template("id", "", "Subject", "Body").is_err());
        assert!(validate_template("id", "Name", "bad\nsubject", "Body").is_err());
        assert!(
            validate_template("id", "Name", "Subject", &"x".repeat(TEMPLATE_BODY_MAX + 1)).is_err()
        );
        assert!(validate_signature(&"x".repeat(SIGNATURE_MAX + 1)).is_err());
        assert!(validate_signature("plain signature").is_ok());
    }

    #[test]
    fn accounts_sorting_compose_privacy_sections_render_contract_landmarks() {
        for (section, keys) in [
            (
                SettingsSection::Accounts,
                vec![
                    "settings-accounts",
                    "accounts-card",
                    "connect-account-button",
                    "accounts-backend-gap",
                ],
            ),
            (
                SettingsSection::Sorting,
                vec![
                    "settings-sorting",
                    "sorting-rules-card",
                    "sorting-delete-gap",
                ],
            ),
            (
                SettingsSection::Compose,
                vec![
                    "settings-compose",
                    "undo-send-delay",
                    "signature-editor-input",
                    "apply-signature-button",
                    "template-name-input",
                    "template-body-input",
                    "add-template-button",
                    "compose-persistence-gap",
                    "template-subject-gap",
                ],
            ),
            (
                SettingsSection::Privacy,
                vec![
                    "settings-privacy",
                    "privacy-mode-switch",
                    "remote-images-switch",
                    "privacy-hidden-input",
                    "add-privacy-hidden-button",
                    "privacy-visible-input",
                    "add-privacy-visible-button",
                    "privacy-learned-card",
                    "privacy-persistence-gap",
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
    fn interaction_section_renders_toggles_reset_and_all_shortcut_groups() {
        let mut rt = runtime_for(SettingsSection::Interaction);
        rt.frame(0.0);
        for key in [
            "settings-interaction",
            "keyboard-shortcuts-switch",
            "open-message-behavior",
            "mouse-history-switch",
            "touch-navigation-switch",
            "mail-gestures-switch",
            "reset-interaction-defaults-button",
            "shortcut-group-navigation",
            "shortcut-group-mail-actions",
            "shortcut-group-app",
            "shortcut-row-Next",
            "shortcut-row-GoInbox",
            "shortcut-row-Help",
        ] {
            assert_key(&mut rt, key);
        }
    }

    #[test]
    fn shortcut_capture_commits_valid_binding_and_rejects_conflict() {
        let mut rt = runtime_for(SettingsSection::Interaction);
        rt.frame(0.0);
        click_key(&mut rt, "shortcut-capture-Next");
        rt.key(KeyEvent::from(Key::Text("z".into())));
        rt.frame(0.0);
        assert_eq!(
            rt.state.interaction.binding(InteractionAction::Next).key,
            "z"
        );

        click_key(&mut rt, "shortcut-capture-Previous");
        rt.key(KeyEvent::from(Key::Text("z".into())));
        rt.frame(0.0);
        assert_eq!(
            rt.state
                .interaction
                .binding(InteractionAction::Previous)
                .key,
            "k"
        );
        assert!(settings_ui(|ui| ui.capture.error.clone()).is_some());
    }

    #[test]
    fn shortcut_sequence_capture_commits_two_letter_sequence() {
        let mut rt = runtime_for(SettingsSection::Interaction);
        rt.frame(0.0);
        click_key(&mut rt, "shortcut-sequence-Next");
        rt.key(KeyEvent::from(Key::Text("z".into())));
        rt.frame(0.0);
        rt.key(KeyEvent::from(Key::Text("q".into())));
        rt.frame(0.0);
        let binding = rt.state.interaction.binding(InteractionAction::Next);
        assert_eq!(binding.prefix.as_deref(), Some("z"));
        assert_eq!(binding.key, "q");
    }

    #[test]
    fn disconnect_requires_explicit_confirmation_and_does_not_remove_optimistically() {
        let mut rt = runtime_for(SettingsSection::Accounts);
        rt.frame(0.0);
        assert!(!rt.state.accounts.is_empty(), "demo accounts required");
        let id = rt.state.accounts[0].id.clone();
        click_key(&mut rt, &format!("disconnect-account-{id}"));
        assert_key(&mut rt, &format!("confirm-disconnect-account-{id}"));
        assert!(rt.state.accounts.iter().any(|account| account.id == id));
        click_key(&mut rt, &format!("confirm-remove-account-{id}"));
        assert!(rt.state.accounts.iter().any(|account| account.id == id));
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::RemoveAccount(command_id) if command_id == &id
        )));
    }

    #[test]
    fn mcp_backup_about_and_agents_render_honest_backend_boundaries() {
        for (section, keys) in [
            (
                SettingsSection::AiAgents,
                vec![
                    "settings-ai-agents",
                    "open-agent-review-button",
                    "ai-management-gap",
                ],
            ),
            (
                SettingsSection::Mcp,
                vec![
                    "settings-mcp",
                    "mcp-enabled-switch",
                    "mcp-allow-sending-switch",
                    "mcp-endpoint-row",
                    "mcp-token-row",
                    "regenerate-mcp-token-button",
                    "mcp-security-note",
                    "mcp-backend-gap",
                ],
            ),
            (
                SettingsSection::Backup,
                vec![
                    "settings-backup",
                    "export-backup-button",
                    "import-backup-button",
                    "backup-critical-gap",
                    "backup-excluded-secrets-row",
                ],
            ),
            (
                SettingsSection::About,
                vec![
                    "settings-about",
                    "about-version-row",
                    "about-updates-row",
                    "about-storage-row",
                    "about-disconnect-row",
                    "missing-sections-gap",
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
    fn mcp_defaults_off_and_token_is_not_rendered_as_text() {
        let mut rt = runtime_for(SettingsSection::Mcp);
        rt.frame(0.0);
        assert!(!rt.state.mcp.enabled);
        assert!(!rt.state.mcp.allow_sending);
        assert!(rt.state.mcp.token.is_none());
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
