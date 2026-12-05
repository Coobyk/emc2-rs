use rune::{El, col, el, row};
use rune_kit::{Kit, Slider};

use super::theme_editor::custom_theme_card;
use super::{card, integration_note, segmented, setting_row, switch_control};
use crate::state::{AppState, FrameInset, ReaderToolbarMode, ReadingLayout};
use crate::theme::{
    AccentChoice, AppearanceMode, BackdropMode, Density, Emc2Theme, TEXT_SCALE_MAX, TEXT_SCALE_MIN,
    TEXT_SCALE_STEP, ThemePreset,
};

const ACCENT_ORDER: [AccentChoice; 6] = [
    AccentChoice::Blue,
    AccentChoice::Purple,
    AccentChoice::Orange,
    AccentChoice::Green,
    AccentChoice::Energy,
    AccentChoice::Graphite,
];

pub(crate) fn appearance_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let appearance_index = match state.theme.appearance {
        AppearanceMode::System => 0,
        AppearanceMode::Light => 1,
        AppearanceMode::Dark => 2,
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
    let mut accent_choices = ACCENT_ORDER.to_vec();
    if state.theme.accent == AccentChoice::Pink {
        accent_choices.insert(2, AccentChoice::Pink);
    }
    let mut accents = row().key("accent-swatches").gap(8.0).center_y();
    for accent in accent_choices {
        let name = accent.label();
        let selected = state.theme.accent == accent;
        accents = accents.child(
            el().key(format!("accent-swatch-{name}"))
                .size(28.0, 28.0)
                .radius(14.0)
                .fill(accent.color(theme.is_dark))
                .border(
                    if selected { 2.0 } else { 1.0 },
                    if selected { theme.text } else { theme.line },
                )
                .focusable(true)
                .role("button")
                .label(format!("Use {name} accent"))
                .on_press(move |s: &mut AppState| s.theme.accent = accent),
        );
    }
    let mut theme_rows = vec![
        setting_row(
            "appearance-mode-row",
            theme,
            "Mode",
            "Follow the operating system or pin light or dark.",
            segmented(
                kit,
                "appearance-mode",
                "Theme mode",
                &["System", "Light", "Dark"],
                appearance_index,
                |s, index| {
                    s.theme.appearance = match index {
                        1 => AppearanceMode::Light,
                        2 => AppearanceMode::Dark,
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
                    s.theme.selected_custom_theme = None;
                    s.theme.preview_palette = None;
                },
            ),
        )
        .gap(28.0),
    ];
    if state.theme.selected_custom_theme.is_none() {
        theme_rows.push(setting_row(
            "accent-row",
            theme,
            "Accent color",
            "Used for selection, primary actions and focus.",
            accents,
        ));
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
            theme_rows,
        ))
        .child(custom_theme_card(state, theme, kit))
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
                        &["Side by side", "Full width"],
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
                    "Viewport edges",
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
                    "Transparency",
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
            "appearance-window-card",
            theme,
            "Window & background",
            "",
            vec![setting_row(
                "keep-running-in-tray-row",
                theme,
                "Keep running in system tray on close",
                "Closing the window hides Emc² in the system tray when the OS tray host supports it; otherwise the app quits cleanly.",
                switch_control(
                    kit,
                    "keep-running-in-tray-switch",
                    "Keep running in system tray on close",
                    state.keep_running_in_tray,
                    |s| s.keep_running_in_tray = !s.keep_running_in_tray,
                ),
            )],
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
        .child(integration_note(
            "appearance-material-support-gap",
            theme,
            "Window transparency depends on your system's desktop effects. The opacity control is disabled when transparency isn't available.",
        ))
}

#[cfg(test)]
mod tests {
    use super::appearance_section;
    use crate::state::{
        AppState, CustomThemeEditorState, CustomThemeImportState, ShellPreferenceStore,
    };
    use crate::theme::Emc2Theme;
    use rune::{Cx, El};

    fn appearance_test_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&state.theme, true);
        let kit = theme.to_kit();
        appearance_section(state, &theme, &kit)
    }

    fn runtime_with_state_height(state: AppState, height: f32) -> rune::Runtime<AppState> {
        rune::Runtime::new(
            state,
            appearance_test_view,
            (900.0, height),
            rune::Env::new(true, 1.0),
        )
    }

    fn runtime_with_state(state: AppState) -> rune::Runtime<AppState> {
        runtime_with_state_height(state, 1800.0)
    }

    fn runtime() -> rune::Runtime<AppState> {
        runtime_with_state(AppState::demo())
    }

    fn assert_key(rt: &rune::Runtime<AppState>, key: &str) {
        assert!(rt.find(key).is_some(), "missing landmark {key}");
    }

    fn click_key(rt: &mut rune::Runtime<AppState>, key: &str) {
        let (x, y) = rt
            .find(key)
            .unwrap_or_else(|| panic!("missing clickable element {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    fn element_texts(rt: &rune::Runtime<AppState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter_map(|element| element.text)
            .collect()
    }

    #[test]
    fn appearance_section_keeps_existing_controls_and_adds_window_card() {
        let mut rt = runtime();
        rt.frame(0.0);
        for key in [
            "settings-appearance",
            "appearance-theme-card",
            "appearance-mode",
            "appearance-preset",
            "accent-swatch-Blue",
            "accent-swatch-Purple",
            "accent-swatch-Orange",
            "accent-swatch-Green",
            "accent-swatch-Energy",
            "accent-swatch-Graphite",
            "appearance-layout-card",
            "reading-layout-control",
            "density-control",
            "frame-inset-control",
            "backdrop-control",
            "window-opacity",
            "appearance-window-card",
            "keep-running-in-tray-row",
            "keep-running-in-tray-switch",
            "appearance-type-card",
            "font-scale",
            "reduced-motion-switch",
            "reader-toolbar-mode",
            "custom-theme-library-card",
            "new-custom-theme-button",
            "import-custom-theme-button",
            "appearance-material-support-gap",
        ] {
            assert_key(&rt, key);
        }
    }

    #[test]
    fn integration_notes_describe_current_gaps_without_stale_persistence_claim() {
        let mut rt = runtime();
        rt.frame(0.0);
        let texts = element_texts(&rt);
        assert!(
            !texts
                .iter()
                .any(|text| text == "User-authored custom themes are not implemented.")
        );
        assert!(texts.iter().any(
            |text| text == "Create, import, export and apply complete dark and light palettes."
        ));
        assert!(
            !texts
                .iter()
                .any(|text| text.contains("Not every appearance option persists"))
        );
        assert!(texts.iter().any(|text| {
            text.contains("hides Emc² in the system tray when the OS tray host supports it")
        }));
    }

    #[test]
    fn custom_theme_editor_saves_selects_and_clears_preview() {
        let mut state = AppState::demo();
        let mut editor = CustomThemeEditorState::new_blank();
        editor.name.replace_text("Test theme");
        state.custom_theme_editor = Some(editor);
        let mut rt = runtime_with_state(state);
        rt.frame(0.0);
        assert_key(&rt, "custom-theme-editor");
        click_key(&mut rt, "save-custom-theme-button");
        assert_eq!(rt.state.theme.custom_themes.len(), 1);
        assert!(rt.state.custom_theme_editor.is_none());
        assert!(rt.state.theme.preview_palette.is_none());
        assert_eq!(
            rt.state.theme.selected_custom_theme,
            Some(rt.state.theme.custom_themes[0].id.clone())
        );
    }

    #[test]
    fn pasted_theme_import_applies_unique_theme_and_cancel_discards_it() {
        let mut state = AppState::demo();
        let theme = emc2_core::CustomTheme {
            id: format!("custom:{}", uuid::Uuid::new_v4()),
            name: "Pasted theme".into(),
            palettes: emc2_core::ThemePalettes {
                dark: emc2_core::generate_palette(
                    "#101014",
                    "#286cf2",
                    emc2_core::ThemeScheme::Dark,
                ),
                light: emc2_core::generate_palette(
                    "#ffffff",
                    "#286cf2",
                    emc2_core::ThemeScheme::Light,
                ),
            },
        };
        state.custom_theme_import = Some(CustomThemeImportState {
            text: rune::TextEdit::new(emc2_core::serialize_theme_file(&theme).unwrap()),
            error: None,
        });
        let mut rt = runtime_with_state_height(state, 3200.0);
        rt.frame(0.0);
        assert_key(&rt, "custom-theme-import");
        assert_key(&rt, "custom-theme-import-json-input");
        click_key(&mut rt, "import-pasted-theme-button");
        assert_eq!(rt.state.theme.custom_themes.len(), 1);
        assert_eq!(rt.state.theme.custom_themes[0].name, "Pasted theme");
        assert!(rt.state.custom_theme_import.is_none());
        assert_eq!(
            rt.state.theme.selected_custom_theme,
            Some(rt.state.theme.custom_themes[0].id.clone())
        );

        let mut invalid_state = AppState::demo();
        invalid_state.custom_theme_import = Some(CustomThemeImportState {
            text: rune::TextEdit::new("not json"),
            error: None,
        });
        let mut rt = runtime_with_state_height(invalid_state, 3200.0);
        rt.frame(0.0);
        click_key(&mut rt, "import-pasted-theme-button");
        assert!(rt.state.theme.custom_themes.is_empty());
        assert!(rt.state.custom_theme_import.is_some());
        assert!(
            element_texts(&rt)
                .iter()
                .any(|text| text == "Choose a valid JSON theme file.")
        );
        click_key(&mut rt, "cancel-theme-import-button");
        assert!(rt.state.custom_theme_import.is_none());
    }

    #[test]
    fn custom_themes_persist_in_shell_preferences() {
        let store = ShellPreferenceStore::memory();
        let mut state = AppState::demo();
        state.install_shell_preferences(store.clone());
        let mut editor = CustomThemeEditorState::new_blank();
        editor.name.replace_text("Persisted theme");
        let theme = editor.theme().unwrap();
        state.theme.custom_themes = vec![theme.clone()];
        state.theme.selected_custom_theme = Some(theme.id.clone());
        assert!(state.persist_shell_preferences_if_changed());

        let mut restored = AppState::empty();
        restored.install_shell_preferences(store);
        let id = theme.id.clone();
        assert_eq!(restored.theme.custom_themes, vec![theme]);
        assert_eq!(restored.theme.selected_custom_theme, Some(id));
    }

    #[test]
    fn tray_switch_toggles_state_included_in_shell_preferences() {
        let store = ShellPreferenceStore::memory();
        let mut state = AppState::demo();
        state.install_shell_preferences(store.clone());
        let mut rt = runtime_with_state(state);
        rt.frame(0.0);
        assert!(!rt.state.keep_running_in_tray);

        click_key(&mut rt, "keep-running-in-tray-switch");
        assert!(rt.state.keep_running_in_tray);
        assert!(rt.state.persist_shell_preferences_if_changed());

        let mut restored = AppState::empty();
        restored.install_shell_preferences(store);
        assert!(restored.keep_running_in_tray);
    }
}
