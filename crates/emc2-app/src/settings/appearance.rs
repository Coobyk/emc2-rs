use rune::{Color, El, Key, TextStyle, col, el, row, text};
use rune_kit::{Kit, Slider};

use super::theme_editor::theme_library_rows;
use super::{card, integration_note, segmented, setting_row, switch_control};
use crate::state::{AppState, FrameInset, ReaderToolbarMode, ReadingLayout};
use crate::theme::{
    AccentChoice, AppearanceMode, BackdropMode, Density, Emc2Theme, TEXT_SCALE_MAX, TEXT_SCALE_MIN,
    TEXT_SCALE_STEP, ThemePreset,
};

fn preview_color(value: &str) -> Color {
    rune::color::hex(value).unwrap_or(Color::TRANSPARENT)
}

fn select_theme_choice(state: &mut AppState, index: usize) {
    if let Some(preset) = ThemePreset::ALL.get(index).copied() {
        state.theme.preset = preset;
        state.theme.selected_custom_theme = None;
        state.theme.preview_palette = None;
    } else if let Some(custom) = state
        .theme
        .custom_themes
        .get(index.saturating_sub(ThemePreset::ALL.len()))
    {
        state.theme.selected_custom_theme = Some(custom.id.clone());
        state.theme.preview_palette = None;
    }
}

fn theme_choice_key(index: usize) -> String {
    format!("theme-choice-{index}")
}

fn theme_choice_count(state: &AppState) -> usize {
    ThemePreset::ALL.len() + state.theme.custom_themes.len()
}

fn theme_choice_key_handler(
    index: usize,
) -> impl Fn(&mut AppState, &rune::KeyEvent, &mut rune::Tx) -> bool {
    move |state, event, tx| {
        if event.mods.ctrl || event.mods.logo || event.mods.alt {
            return false;
        }
        let count = theme_choice_count(state);
        if count == 0 {
            return false;
        }
        let next = match event.key {
            Key::Home => Some(0),
            Key::End => Some(count - 1),
            Key::Left | Key::Up => Some((index + count - 1) % count),
            Key::Right | Key::Down => Some((index + 1) % count),
            _ => None,
        };
        let Some(next) = next else {
            return false;
        };
        tx.focus(theme_choice_key(next), false);
        select_theme_choice(state, next);
        true
    }
}

fn theme_preview(
    canvas: Color,
    raised: Color,
    surface: Color,
    accent: Option<Color>,
    theme: &Emc2Theme,
    selected: bool,
) -> El {
    el().key("theme-preview")
        .w_full()
        .h(46.0)
        .radius(10.0)
        .fill(canvas)
        .border(
            1.0,
            if selected {
                Color::TRANSPARENT
            } else {
                theme.line_2
            },
        )
        .child(
            el().key("theme-preview-sidebar")
                .absolute(8.0, 8.0)
                .size(21.0, 30.0)
                .radius(5.0)
                .fill(raised)
                .a11y_hidden(),
        )
        .child(
            el().key("theme-preview-content")
                .absolute(35.0, 8.0)
                .size(53.0, 30.0)
                .radius(5.0)
                .fill(surface)
                .a11y_hidden(),
        )
        .child(if let Some(accent) = accent {
            el().key("theme-preview-accent")
                .absolute(35.0, 8.0)
                .size(2.0, 30.0)
                .fill(accent)
                .a11y_hidden()
        } else {
            el().key("theme-preview-accent-absent").a11y_hidden()
        })
}

struct ThemePreviewColors {
    canvas: Color,
    raised: Color,
    surface: Color,
    accent: Option<Color>,
}

fn theme_choice(
    theme: &Emc2Theme,
    index: usize,
    label: &str,
    preview: ThemePreviewColors,
    selected: bool,
) -> El {
    col()
        .key(theme_choice_key(index))
        .w(112.0)
        .items_center()
        .gap(8.0)
        .padding(8.0)
        .radius(10.0)
        .fill(if selected {
            theme.accent_soft
        } else {
            Color::TRANSPARENT
        })
        .border(1.0, if selected { theme.accent } else { theme.line })
        .focusable(true)
        .focus_selected(selected)
        .role("radio")
        .checked(selected)
        .label(format!("Use {label} theme"))
        .on_key(theme_choice_key_handler(index))
        .on_press(move |s: &mut AppState| select_theme_choice(s, index))
        .child(theme_preview(
            preview.canvas,
            preview.raised,
            preview.surface,
            preview.accent,
            theme,
            selected,
        ))
        .child(
            text(label.to_string())
                .key("theme-choice-name")
                .font(TextStyle::new(12.0, 400.0).lh(15.0))
                .align(rune::Align::Center)
                .color(if selected {
                    theme.accent_ink
                } else {
                    theme.text_secondary
                })
                .wrap(),
        )
}

fn theme_chooser(state: &AppState, theme: &Emc2Theme) -> El {
    let dark = theme.is_dark;
    let mixed_raised = theme.text.alpha(0.09);
    let mixed_surface = theme.text.alpha(0.05);
    let mut choices = row()
        .key("theme-choices")
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .role("radiogroup")
        .label("Theme")
        .focus_group();
    for (index, preset) in ThemePreset::ALL.into_iter().enumerate() {
        let selected = state.theme.selected_custom_theme.is_none() && state.theme.preset == preset;
        choices = choices.child(theme_choice(
            theme,
            index,
            preset.label(dark),
            ThemePreviewColors {
                canvas: preview_color(preset.seed_color(dark)),
                raised: mixed_raised,
                surface: mixed_surface,
                accent: None,
            },
            selected,
        ));
    }
    for (custom_index, custom) in state.theme.custom_themes.iter().enumerate() {
        let index = ThemePreset::ALL.len() + custom_index;
        let palette = if dark {
            &custom.palettes.dark
        } else {
            &custom.palettes.light
        };
        choices = choices.child(theme_choice(
            theme,
            index,
            &custom.name,
            ThemePreviewColors {
                canvas: preview_color(&palette.canvas),
                raised: preview_color(&palette.raised),
                surface: preview_color(&palette.surface),
                accent: Some(preview_color(&palette.accent)),
            },
            state.theme.selected_custom_theme.as_ref() == Some(&custom.id),
        ));
    }
    col()
        .key("appearance-theme-row")
        .w_full()
        .gap(8.0)
        .child(super::label_text("Theme", theme))
        .child(choices)
}

const ACCENT_ORDER: [AccentChoice; 6] = [
    AccentChoice::Blue,
    AccentChoice::Purple,
    AccentChoice::Orange,
    AccentChoice::Green,
    AccentChoice::Energy,
    AccentChoice::Graphite,
];

fn reading_layout_key(index: usize) -> &'static str {
    match index {
        0 => "reading-layout-choice-0",
        _ => "reading-layout-choice-1",
    }
}

fn select_reading_layout(state: &mut AppState, index: usize) {
    state.reading_layout = if index == 1 {
        ReadingLayout::Full
    } else {
        ReadingLayout::Split
    };
}

fn reading_layout_key_handler(
    index: usize,
) -> impl Fn(&mut AppState, &rune::KeyEvent, &mut rune::Tx) -> bool {
    move |state, event, tx| {
        if event.mods.alt || event.mods.ctrl || event.mods.logo {
            return false;
        }
        let next = match event.key {
            rune::Key::Home => Some(0),
            rune::Key::End => Some(1),
            rune::Key::Left | rune::Key::Up => Some((index + 1) % 2),
            rune::Key::Right | rune::Key::Down => Some((index + 1) % 2),
            _ => None,
        };
        let Some(next) = next else {
            return false;
        };
        tx.focus(reading_layout_key(next), false);
        select_reading_layout(state, next);
        true
    }
}

fn reading_layout_mockup(full: bool, selected: bool, theme: &Emc2Theme) -> El {
    let ink = if selected {
        theme.accent_ink
    } else {
        theme.text_secondary
    }
    .alpha(0.5);
    let mockup = el()
        .key("reading-layout-mockup")
        .size(66.0, 36.0)
        .radius(4.0)
        .border(1.0, if selected { Color::TRANSPARENT } else { ink });
    if full {
        mockup.child(
            el().key("reading-layout-mockup-full")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(ink.alpha(0.18))
                .a11y_hidden(),
        )
    } else {
        mockup
            .child(
                el().key("reading-layout-mockup-list")
                    .absolute(0.0, 0.0)
                    .size(21.0, 36.0)
                    .fill(ink)
                    .a11y_hidden(),
            )
            .child(
                el().key("reading-layout-mockup-reader")
                    .absolute(24.0, 0.0)
                    .size(42.0, 36.0)
                    .fill(ink.alpha(0.18))
                    .a11y_hidden(),
            )
    }
}

fn reading_layout_choice(
    theme: &Emc2Theme,
    index: usize,
    label: &'static str,
    full: bool,
    selected: bool,
) -> El {
    col()
        .key(reading_layout_key(index))
        .items_center()
        .gap(6.0)
        .px(10.0)
        .py(8.0)
        .radius(8.0)
        .fill(if selected {
            theme.accent_soft
        } else {
            Color::TRANSPARENT
        })
        .focusable(true)
        .focus_selected(selected)
        .role("radio")
        .checked(selected)
        .label(label)
        .on_key(reading_layout_key_handler(index))
        .on_press(move |s: &mut AppState| select_reading_layout(s, index))
        .child(reading_layout_mockup(full, selected, theme))
        .child(
            text(label)
                .font(TextStyle::new(13.0, 400.0).lh(16.0))
                .align(rune::Align::Center)
                .color(if selected {
                    theme.accent_ink
                } else {
                    theme.text_secondary
                }),
        )
}

fn reading_layout_control(state: &AppState, theme: &Emc2Theme) -> El {
    row()
        .key("reading-layout-control")
        .gap(4.0)
        .padding(2.0)
        .radius(10.0)
        .fill(theme.chrome)
        .border(1.0, theme.line)
        .role("radiogroup")
        .label("Reading pane layout")
        .focus_group()
        .child(reading_layout_choice(
            theme,
            0,
            "Side by side",
            false,
            state.reading_layout == ReadingLayout::Split,
        ))
        .child(reading_layout_choice(
            theme,
            1,
            "Full width",
            true,
            state.reading_layout == ReadingLayout::Full,
        ))
}

pub(crate) fn appearance_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let appearance_index = match state.theme.appearance {
        AppearanceMode::System => 0,
        AppearanceMode::Light => 1,
        AppearanceMode::Dark => 2,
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
    let frame_index = match state.frame_inset {
        FrameInset::Inset => 0,
        FrameInset::Flush => 1,
    };
    let mut accent_choices = ACCENT_ORDER.to_vec();
    if state.theme.accent == AccentChoice::Pink {
        accent_choices.insert(2, AccentChoice::Pink);
    }
    let mut accents = row()
        .key("accent-swatches")
        .gap(10.0)
        .center_y()
        .role("radiogroup")
        .label("Accent");
    for accent in accent_choices {
        let name = accent.label();
        let selected = state.theme.accent == accent;
        accents = accents.child(
            el().key(format!("accent-swatch-{name}"))
                .size(22.0, 22.0)
                .radius(11.0)
                .fill(accent.color(theme.is_dark))
                .box_shadow(rune::Shadow {
                    spread: if selected { 2.0 } else { 0.0 },
                    color: if selected {
                        theme.surface
                    } else {
                        Color::TRANSPARENT
                    },
                    ..rune::Shadow::default()
                })
                .box_shadow(rune::Shadow {
                    spread: if selected { 3.5 } else { 0.0 },
                    color: if selected {
                        theme.text
                    } else {
                        Color::TRANSPARENT
                    },
                    ..rune::Shadow::default()
                })
                .focusable(true)
                .role("radio")
                .checked(selected)
                .label(name)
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
        theme_chooser(state, theme),
    ];
    theme_rows.extend(theme_library_rows(state, theme, kit));
    if state.theme.selected_custom_theme.is_none() {
        theme_rows.push(setting_row(
            "accent-row",
            theme,
            "Accent",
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
                    reading_layout_control(state, theme),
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
    use crate::settings::theme_editor::view_theme_overlays;
    use crate::state::{
        AppState, CustomThemeEditorState, CustomThemeImportState, ShellPreferenceStore,
    };
    use crate::theme::Emc2Theme;
    use rune::{Cx, El, Key, KeyEvent};

    fn appearance_test_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&state.theme, true);
        let kit = theme.to_kit();
        rune_kit::root(
            appearance_section(state, &theme, &kit),
            view_theme_overlays(state, &theme, &kit),
        )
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
            "theme-choices",
            "theme-choice-0",
            "theme-choice-1",
            "theme-choice-2",
            "theme-choice-3",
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
            "custom-theme-library-actions",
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
    fn reading_layout_mockup_choices_wrap_keyboard_selection() {
        let mut rt = runtime();
        rt.frame(0.0);
        for key in [
            "reading-layout-control",
            "reading-layout-choice-0",
            "reading-layout-choice-1",
            "reading-layout-mockup-list",
            "reading-layout-mockup-full",
        ] {
            assert_key(&rt, key);
        }
        click_key(&mut rt, "reading-layout-choice-1");
        assert_eq!(rt.state.reading_layout, crate::state::ReadingLayout::Full);
        rt.key(KeyEvent::from(Key::Right));
        rt.frame(0.0);
        assert_eq!(rt.state.reading_layout, crate::state::ReadingLayout::Split);
        rt.key(KeyEvent::from(Key::Left));
        rt.frame(0.0);
        assert_eq!(rt.state.reading_layout, crate::state::ReadingLayout::Full);
        rt.key(KeyEvent::from(Key::Home));
        rt.frame(0.0);
        assert_eq!(rt.state.reading_layout, crate::state::ReadingLayout::Split);
        rt.key(KeyEvent::from(Key::End));
        rt.frame(0.0);
        assert_eq!(rt.state.reading_layout, crate::state::ReadingLayout::Full);
    }

    #[test]
    fn theme_choice_grid_selects_presets_and_custom_themes_with_keyboard_wrapping() {
        let mut state = AppState::demo();
        let custom = emc2_core::CustomTheme {
            id: format!("custom:{}", uuid::Uuid::new_v4()),
            name: "Keyboard theme".into(),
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
        let custom_id = custom.id.clone();
        state.theme.custom_themes = vec![custom];
        let mut rt = runtime_with_state_height(state, 2400.0);
        rt.frame(0.0);
        click_key(&mut rt, "theme-choice-1");
        assert_eq!(rt.state.theme.preset, crate::theme::ThemePreset::Graphite);
        assert!(rt.state.theme.selected_custom_theme.is_none());
        rt.key(KeyEvent::from(Key::Right));
        rt.frame(0.0);
        assert_eq!(rt.state.theme.preset, crate::theme::ThemePreset::Midnight);
        rt.key(KeyEvent::from(Key::End));
        rt.frame(0.0);
        assert_eq!(
            rt.state.theme.selected_custom_theme.as_deref(),
            Some(custom_id.as_str())
        );
        rt.key(KeyEvent::from(Key::Right));
        rt.frame(0.0);
        assert!(rt.state.theme.selected_custom_theme.is_none());
        assert_eq!(rt.state.theme.preset, crate::theme::ThemePreset::Mass);
        rt.key(KeyEvent::from(Key::Left));
        rt.frame(0.0);
        assert_eq!(
            rt.state.theme.selected_custom_theme.as_deref(),
            Some(custom_id.as_str())
        );
    }

    #[test]
    fn custom_theme_editor_saves_selects_and_clears_preview() {
        let mut state = AppState::demo();
        let mut editor = CustomThemeEditorState::new_blank();
        editor.name.replace_text("Test theme");
        state.custom_theme_editor = Some(editor);
        let mut rt = runtime_with_state(state);
        rt.frame(0.0);
        assert_key(&rt, "theme-editor-dialog");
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
        assert_key(&rt, "theme-import-dialog");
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
    fn delete_theme_uses_modal_cancel_and_confirm() {
        let mut state = AppState::demo();
        let custom = emc2_core::CustomTheme {
            id: format!("custom:{}", uuid::Uuid::new_v4()),
            name: "Delete me".into(),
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
        let id = custom.id.clone();
        state.theme.custom_themes = vec![custom];
        state.theme.selected_custom_theme = Some(id.clone());
        state.custom_theme_delete = Some(id);
        let mut rt = runtime_with_state(state);
        rt.frame(0.0);
        assert_key(&rt, "theme-delete-dialog");
        click_key(&mut rt, "cancel-delete-theme-button");
        assert!(rt.state.custom_theme_delete.is_none());
        assert_eq!(rt.state.theme.custom_themes.len(), 1);
        rt.update(|state, _| {
            state.custom_theme_delete = state.theme.selected_custom_theme.clone();
        });
        rt.frame(0.0);
        click_key(&mut rt, "confirm-delete-theme-button");
        assert!(rt.state.theme.custom_themes.is_empty());
        assert!(rt.state.theme.selected_custom_theme.is_none());
        assert_eq!(rt.state.theme.preset, crate::theme::ThemePreset::Graphite);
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
