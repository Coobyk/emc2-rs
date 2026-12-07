mod about;
mod accounts;
mod agents;
mod appearance;
mod backup;
mod branding;
mod compose;
mod connection;
mod interaction;
mod mcp;
mod notifications;
mod phone;
mod privacy;
mod sorting;
pub(crate) mod theme_editor;

use std::cell::RefCell;
use std::path::PathBuf;

use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row, text};
use rune_kit::{Kit, SegmentedControl, Switch, TextInput};

use self::about::about_section;
use self::accounts::accounts_section;
use self::agents::agents_section;
use self::appearance::appearance_section;
use self::backup::backup_section;
use self::branding::branding_section;
use self::compose::compose_section;
use self::connection::connection_section;
use self::interaction::interaction_section;
use self::mcp::mcp_section;
use self::notifications::notifications_section;
use self::phone::phone_access_section;
use self::privacy::privacy_section;
use self::sorting::sorting_section;
use crate::icons;
use crate::state::{AppState, InteractionAction, NavRoute, SettingsSection};
use crate::theme::{Emc2Theme, RADIUS_CONTROL};

#[derive(Clone, Debug, Default)]
struct ShortcutCapture {
    action: Option<InteractionAction>,
    sequence: bool,
    prefix: Option<String>,
    error: Option<String>,
}

#[derive(Default)]
#[allow(dead_code)]
struct SettingsUiState {
    capture: ShortcutCapture,
    ai_sort: AiSortFormState,
    backup: BackupFormState,
    agent_grant: AgentGrantFormState,
    renaming_account: Option<String>,
    rename_revealed: bool,
    phone_help_open: bool,
    notification_audio_help_open: bool,
    notification_preview_open: bool,
    notification_audio_error: Option<String>,
    selected_template: Option<String>,
    selected_signature_account: Option<String>,
    compose_feedback: Option<String>,
    compose_private_revealed: bool,
    privacy_feedback: Option<String>,
    sorting_details_open: bool,
    connection_details_open: bool,
    mcp_details_open: bool,
    backup_details_open: bool,
}

#[derive(Default)]
#[allow(dead_code)]
pub(crate) struct AiSortFormState {
    pub(crate) provider: String,
    pub(crate) enabled: bool,
    pub(crate) reveal_key: bool,
}

#[derive(Default)]
#[allow(dead_code)]
pub(crate) struct BackupFormState {
    pub(crate) import_path: Option<PathBuf>,
    pub(crate) reveal_passphrase: bool,
}

#[derive(Default)]
#[allow(dead_code)]
pub(crate) struct AgentGrantFormState {
    pub(crate) editing_id: Option<String>,
    pub(crate) selected_accounts: Vec<String>,
    pub(crate) selected_tools: Vec<String>,
    pub(crate) confirm_delete_id: Option<String>,
    pub(crate) open_setup_id: Option<String>,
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

pub(crate) fn close_rename_form() {
    settings_ui_mut(|ui| {
        ui.renaming_account = None;
        ui.rename_revealed = false;
    });
}

pub(crate) fn reset_settings_ui() {
    settings_ui_mut(|ui| *ui = SettingsUiState::default());
}

pub(crate) fn set_notification_audio_error(error: Option<String>) {
    settings_ui_mut(|ui| ui.notification_audio_error = error);
}

pub fn view_settings(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    section: SettingsSection,
) -> El {
    let mut kit = kit.clone();
    kit.c.layer_01 = theme.veil;
    row()
        .key("settings")
        .w_full()
        .h_full()
        .fill(theme.bg)
        .child(section_rail(state, theme, &kit, section))
        .child(settings_content(state, theme, &kit, section))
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
    switch_control_disabled(kit, key, label, checked, false, action)
}

fn switch_control_disabled(
    kit: &Kit,
    key: impl Into<String>,
    label: &'static str,
    checked: bool,
    disabled: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    Switch::new(checked)
        .label(label)
        .hide_label()
        .disabled(disabled)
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

pub(crate) fn settings_details_summary(
    key: &'static str,
    title: &'static str,
    open: bool,
    theme: &Emc2Theme,
    toggle: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .label(if open {
            format!("Hide {title}")
        } else {
            format!("Show {title}")
        })
        .role("button")
        .focusable(true)
        .w_full()
        .max_w(780.0)
        .min_h(44.0)
        .px(14.0)
        .py(12.0)
        .center_y()
        .justify_between()
        .gap(12.0)
        .radius(10.0)
        .fill(theme.surface)
        .border(1.0, theme.line)
        .on_press(toggle)
        .child(
            text(title)
                .font(TextStyle::new(13.0, 500.0).lh(17.0))
                .color(theme.text),
        )
        .child(
            icon(
                if open {
                    &icons::CHEVRON_UP
                } else {
                    &icons::CHEVRON_DOWN
                },
                12.0,
            )
            .color(theme.text_muted),
        )
}

fn integration_note(key: &'static str, theme: &Emc2Theme, text_value: &str) -> El {
    col()
        .key(key)
        .w_full()
        .padding(8.0)
        .gap(2.0)
        .radius(8.0)
        .fill(theme.veil)
        .border(1.0, theme.line)
        .child(
            text("Note")
                .font(TextStyle::new(11.5, 600.0).lh(15.0))
                .color(theme.text_secondary),
        )
        .child(description_text(text_value, theme))
}

fn section_meta(section: SettingsSection) -> (&'static str, &'static str) {
    match section {
        SettingsSection::Accounts => ("Accounts", "Connect email and check each account’s status."),
        SettingsSection::Mcp => (
            "AI and agents",
            "Set up assistants, keys and account permissions.",
        ),
        SettingsSection::PhoneAccess => (
            "Phone access",
            "Open Emc² securely from your phone through private Tailscale HTTPS.",
        ),
        SettingsSection::Connection => (
            "Google and connections",
            "Set up Google sign-in and optional sorting providers on this computer.",
        ),
        SettingsSection::Sorting => (
            "Sorting and Teach",
            "Review the rules you taught Emc² to organize your mail.",
        ),
        SettingsSection::Compose => (
            "Templates and signatures",
            "Reuse message text and add a sign-off to your emails.",
        ),
        SettingsSection::Notifications => (
            "Notifications",
            "Choose which floating notices appear and where they show.",
        ),
        SettingsSection::Interaction => (
            "Keyboard and mouse",
            "Choose how mail opens and customize your keyboard shortcuts.",
        ),
        SettingsSection::Privacy => (
            "Privacy",
            "Choose which names stay hidden or visible when personal information is hidden.",
        ),
        SettingsSection::Appearance => (
            "Appearance",
            "Choose a comfortable theme, reading layout and window style.",
        ),
        SettingsSection::Branding => ("Sender logos", "Fetch and cache company logos for senders."),
        SettingsSection::About => (
            "About and storage",
            "Understand local storage, sync and what happens when the app closes.",
        ),
    }
}

#[cfg(test)]
fn all_sections() -> [SettingsSection; 12] {
    [
        SettingsSection::Accounts,
        SettingsSection::Mcp,
        SettingsSection::PhoneAccess,
        SettingsSection::Connection,
        SettingsSection::Sorting,
        SettingsSection::Compose,
        SettingsSection::Notifications,
        SettingsSection::Interaction,
        SettingsSection::Privacy,
        SettingsSection::Appearance,
        SettingsSection::Branding,
        SettingsSection::About,
    ]
}

fn section_icon(section: SettingsSection) -> &'static rune::Icon {
    match section {
        SettingsSection::Accounts => &icons::AT_SIGN,
        SettingsSection::Mcp => &icons::CPU,
        SettingsSection::PhoneAccess | SettingsSection::Connection => &icons::PLUG,
        SettingsSection::Sorting => &icons::SORT,
        SettingsSection::Compose => &icons::COMPOSE,
        SettingsSection::Notifications => &icons::TAB_UPDATES,
        SettingsSection::Interaction => &icons::KEYBOARD,
        SettingsSection::Privacy => &icons::PRIVACY_OFF,
        SettingsSection::Appearance => &icons::PALETTE,
        SettingsSection::Branding => &icons::IMAGES,
        SettingsSection::About => &icons::INFO,
    }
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
        .gap(8.0)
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
        .child(icon(section_icon(section), 15.0).color(if active {
            theme.text
        } else {
            theme.text_secondary
        }))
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
            query.is_empty() || {
                let (label, description) = section_meta(*section);
                format!("{label} {description}")
                    .to_lowercase()
                    .contains(query)
            }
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
                .font(TextStyle::new(11.0, 600.0).lh(14.0).tracking(0.6))
                .color(theme.text_faint)
                .px(10.0)
                .pb(4.0),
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
            &[
                SettingsSection::Accounts,
                SettingsSection::PhoneAccess,
                SettingsSection::Connection,
            ],
            selected,
            &query,
        ),
        rail_group(
            theme,
            "Mail",
            &[
                SettingsSection::Sorting,
                SettingsSection::Compose,
                SettingsSection::Branding,
            ],
            selected,
            &query,
        ),
        rail_group(
            theme,
            "Assistants",
            &[SettingsSection::Mcp],
            selected,
            &query,
        ),
        rail_group(
            theme,
            "Preferences",
            &[
                SettingsSection::Notifications,
                SettingsSection::Interaction,
                SettingsSection::Privacy,
                SettingsSection::Appearance,
            ],
            selected,
            &query,
        ),
        rail_group(theme, "System", &[SettingsSection::About], selected, &query),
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
        SettingsSection::Branding => branding_section(state, theme, kit),
        SettingsSection::Connection => connection_section(state, theme, kit),
        SettingsSection::Notifications => notifications_section(state, theme, kit),
        SettingsSection::Privacy => privacy_section(state, theme, kit),
        SettingsSection::Interaction => interaction_section(state, theme, kit),
        SettingsSection::Mcp => {
            let open = settings_ui(|ui| ui.mcp_details_open);
            let mut section = col()
                .key("settings-assistants-combined")
                .w_full()
                .gap(14.0)
                .child(agents_section(state, theme, kit))
                .child(settings_details_summary(
                    "mcp-connection-controls-summary",
                    "Connection controls",
                    open,
                    theme,
                    |_: &mut AppState| {
                        settings_ui_mut(|ui| ui.mcp_details_open = !ui.mcp_details_open);
                    },
                ));
            if open {
                section = section.child(mcp_section(state, theme, kit));
            }
            section
        }
        SettingsSection::PhoneAccess => phone_access_section(state, theme, kit),
        SettingsSection::About => col()
            .key("settings-about-combined")
            .w_full()
            .gap(14.0)
            .child(about_section(state, theme))
            .child(backup_section(state, theme, kit)),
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
                .scroll_edge_fade(24.0)
                .px(24.0)
                .py(16.0)
                .gap(14.0)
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

#[cfg(test)]
mod tests {
    use super::backup::{BACKUP_PASSPHRASE_MAX, validate_backup_passphrase};
    use super::compose::{
        SIGNATURE_MAX, TEMPLATE_BODY_MAX, set_undo_send_choice, validate_signature,
        validate_template,
    };
    use super::privacy::{add_privacy_word, normalize_privacy_word};
    use super::*;
    use crate::state::BackendCommand;
    use crate::theme::ThemeConfig;
    use emc2_core::{PRIVACY_WORD_LENGTH_MAX, PRIVACY_WORDS_HIDDEN_MAX};
    use rune::{Cx, Key, KeyEvent};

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
            (1120.0, 1200.0),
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
            "settings-section-Phone access",
            "settings-section-Google and connections",
            "settings-section-About and storage",
        ] {
            assert_key(&mut rt, key);
        }
    }

    #[test]
    fn settings_filter_visibly_narrows_sections() {
        let mut rt = runtime_for(SettingsSection::Appearance);
        rt.update(|state, _| state.settings_filter_edit.replace_text("agents"));
        rt.frame(0.0);
        assert_key(&mut rt, "settings-section-AI and agents");
        assert!(rt.find("settings-section-Appearance").is_none());
        rt.update(|state, _| state.settings_filter_edit.replace_text("zzzz-no-match"));
        rt.frame(0.0);
        assert_key(&mut rt, "settings-filter-empty");
    }

    #[test]
    fn appearance_section_renders_exact_theme_reading_material_and_window_controls() {
        let mut rt = runtime_for(SettingsSection::Appearance);
        rt.frame(0.0);
        for key in [
            "settings-appearance",
            "appearance-mode",
            "theme-choices",
            "theme-choice-0",
            "theme-choice-3",
            "accent-swatch-Energy",
            "accent-swatch-Blue",
            "accent-swatch-Pink",
            "accent-swatch-Graphite",
            "reading-layout-control",
            "density-control",
            "frame-inset-control",
            "backdrop-control",
            "window-opacity",
            "window-controls-style",
            "window-controls-right-switch",
            "reader-toolbar-mode",
            "custom-theme-library-actions",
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
    fn connection_save_queues_write_only_google_settings() {
        let mut rt = runtime_for(SettingsSection::Connection);
        rt.frame(0.0);
        click_key(&mut rt, "connection-details-summary");
        rt.state
            .connection_client_id
            .replace_text("client.apps.googleusercontent.com");
        rt.state
            .connection_client_secret
            .replace_text("new-client-secret");
        click_key(&mut rt, "connection-save-button");
        let command = rt
            .state
            .pending_commands
            .iter()
            .find_map(|command| match command {
                BackendCommand::SaveConnectionSettings {
                    client_id,
                    client_secret,
                    ..
                } => Some((client_id.clone(), client_secret.clone())),
                _ => None,
            })
            .expect("connection settings command queued");
        assert_eq!(
            command.0.as_deref(),
            Some("client.apps.googleusercontent.com")
        );
        assert_eq!(command.1.as_deref(), Some("new-client-secret"));
        assert!(rt.state.connection_client_id.text.is_empty());
        assert!(rt.state.connection_client_secret.text.is_empty());
    }

    #[test]
    fn branding_scan_button_queues_one_backend_scan() {
        let mut rt = runtime_for(SettingsSection::Branding);
        rt.frame(0.0);
        click_key(&mut rt, "fetch-company-logos-button");
        assert!(rt.state.logo_scan_busy);
        assert_eq!(
            rt.state
                .pending_commands
                .iter()
                .filter(|command| matches!(command, BackendCommand::SyncLogos))
                .count(),
            1
        );
    }

    #[test]
    fn custom_notification_audio_remove_is_conditional_and_queues_removal() {
        let mut rt = runtime_for(SettingsSection::Notifications);
        rt.update(|state, _| {
            state.custom_notification_sound = true;
            state.notifications.sound = emc2_core::NotificationSound::Custom;
        });
        rt.frame(0.0);
        assert_key(&mut rt, "remove-notification-audio-button");
        click_key(&mut rt, "remove-notification-audio-button");
        assert!(rt.state.notification_audio_busy);
        assert_eq!(
            rt.state.notifications.sound,
            emc2_core::NotificationSound::Custom
        );
        assert!(
            rt.state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::RemoveNotificationSound))
        );
    }

    #[test]
    fn notification_preview_details_appear_only_after_preview() {
        let mut rt = runtime_for(SettingsSection::Notifications);
        rt.frame(0.0);
        assert!(rt.find("notification-preview-settings-absent").is_some());
        assert!(rt.find("notification-preview-sample").is_none());
        click_key(&mut rt, "preview-notification-button");
        for key in [
            "notification-preview-settings",
            "notification-preview-sample",
            "notification-preview-in-app",
            "notification-preview-desktop",
            "notification-preview-sound",
            "notification-preview-details",
            "notification-preview-open-email",
            "notification-preview-confirmations",
        ] {
            assert_key(&mut rt, key);
        }
    }

    #[test]
    fn notification_preferences_gate_mail_toasts_and_capture_expiry() {
        let mut state = AppState::demo();
        let mail = state.messages[0].clone();
        state.notifications.new_mail = false;
        assert!(state.push_mail_toast(&mail, false).is_none());
        assert!(state.toasts.is_empty());

        state.notifications.new_mail = true;
        state.notifications.duration_ms = 3000;
        let id = state.push_mail_toast(&mail, false).expect("mail toast");
        assert_eq!(state.toasts.len(), 1);
        assert_eq!(state.toasts[0].mail_id.as_deref(), Some(mail.id.as_str()));
        assert_eq!(state.toasts[0].duration_ms, 3000);
        state.toasts[0].created_ms -= 3001;
        state.poll_shell(1.0);
        assert!(state.toasts.iter().all(|toast| toast.id != id));

        state.notifications.duration_ms = 0;
        let id = state
            .push_mail_toast(&mail, false)
            .expect("persistent mail toast");
        state.toasts[0].created_ms -= 60_000;
        state.poll_shell(1.0);
        assert!(state.toasts.iter().any(|toast| toast.id == id));
    }

    #[test]
    fn unsupported_custom_notification_sound_loads_as_system() {
        let store = crate::state::ShellPreferenceStore::memory();
        let notifications = emc2_core::NotificationPreferences {
            sound: emc2_core::NotificationSound::Custom,
            ..emc2_core::NotificationPreferences::default()
        };
        assert!(store.set("notifications", &notifications));
        let mut state = AppState::demo();
        state.install_shell_preferences(store);
        assert_eq!(
            state.notifications.sound,
            emc2_core::NotificationSound::System
        );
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
                    "accounts-connected-group",
                    "accounts-connect-group",
                    "provider-choice-gmail-imap",
                    "connect-provider-gmail-imap",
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
                SettingsSection::Notifications,
                vec![
                    "settings-notifications",
                    "notifications-in-app-card",
                    "notification-new-mail-switch",
                    "notification-confirmations-switch",
                    "notification-position",
                    "notification-duration",
                    "notifications-desktop-card",
                    "notification-desktop-switch",
                    "notification-sender-switch",
                    "notification-subject-switch",
                    "notification-preview-switch",
                    "notification-open-mail-switch",
                    "notification-sound",
                    "notification-audio-file-row",
                    "choose-notification-audio-button",
                    "remove-notification-audio-absent",
                    "notification-audio-requirements",
                    "preview-notification-button",
                    "reset-notification-defaults-button",
                ],
            ),
            (
                SettingsSection::Connection,
                vec![
                    "settings-connection",
                    "connection-google-card",
                    "connection-client-id-input",
                    "connection-client-secret-input",
                    "connection-provider",
                    "connection-ai-key-input",
                    "connection-save-button",
                ],
            ),
            (
                SettingsSection::Branding,
                vec![
                    "settings-branding",
                    "branding-logos-card",
                    "branding-sync-row",
                    "fetch-company-logos-button",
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
            if section == SettingsSection::Connection {
                assert_key(&mut rt, "connection-details-summary");
                click_key(&mut rt, "connection-details-summary");
            }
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
        assert_eq!(
            rt.state.dialog,
            Some(crate::state::DialogKind::DisconnectAccount(id.clone()))
        );
        assert!(rt.state.accounts.iter().any(|account| account.id == id));
        assert!(!rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::RemoveAccount(command_id) if command_id == &id
        )));
    }

    #[test]
    fn mcp_backup_about_and_agents_render_backend_boundaries() {
        for (section, keys) in [
            (
                SettingsSection::Mcp,
                vec![
                    "settings-assistants-combined",
                    "settings-agent-grants",
                    "open-agent-review-button",
                    "ai-management-gap",
                    "settings-mcp-local",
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
                SettingsSection::PhoneAccess,
                vec![
                    "settings-phone-access",
                    "phone-access-card",
                    "phone-connection-help",
                    "phone-browser-host-required",
                    "refresh-phone-access-button",
                    "phone-pairing-unavailable-card",
                ],
            ),
            (
                SettingsSection::About,
                vec![
                    "settings-about-combined",
                    "settings-about-details",
                    "about-version-row",
                    "about-updates-row",
                    "about-storage-row",
                    "about-disconnect-row",
                    "missing-sections-gap",
                    "settings-backup-details",
                    "backup-export-card",
                    "backup-export-passphrase-input",
                    "backup-export-confirm-input",
                    "export-backup-button",
                    "backup-import-card",
                    "choose-backup-file-button",
                    "backup-import-passphrase-input",
                    "preview-backup-button",
                    "backup-excluded-secrets-row",
                ],
            ),
        ] {
            let mut rt = runtime_for(section);
            rt.frame(0.0);
            if section == SettingsSection::Mcp {
                assert_key(&mut rt, "mcp-connection-controls-summary");
                settings_ui_mut(|ui| ui.mcp_details_open = true);
                rt.update(|_, _| {});
                rt.frame(0.0);
            }
            if section == SettingsSection::About {
                assert_key(&mut rt, "backup-contents-summary");
                settings_ui_mut(|ui| ui.backup_details_open = true);
                rt.update(|_, _| {});
                rt.frame(0.0);
            }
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
    fn all_twelve_settings_sections_render_without_panic() {
        for (section, key) in all_sections().into_iter().map(|section| {
            let key = match section {
                SettingsSection::Accounts => "settings-accounts",
                SettingsSection::Mcp => "settings-assistants-combined",
                SettingsSection::PhoneAccess => "settings-phone-access",
                SettingsSection::Connection => "settings-connection",
                SettingsSection::Sorting => "settings-sorting",
                SettingsSection::Compose => "settings-compose",
                SettingsSection::Notifications => "settings-notifications",
                SettingsSection::Interaction => "settings-interaction",
                SettingsSection::Privacy => "settings-privacy",
                SettingsSection::Appearance => "settings-appearance",
                SettingsSection::Branding => "settings-branding",
                SettingsSection::About => "settings-about-combined",
            };
            (section, key)
        }) {
            let mut rt = runtime_for(section);
            rt.frame(0.0);
            assert_key(&mut rt, key);
        }
    }
}
