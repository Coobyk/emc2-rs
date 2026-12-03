use rune::{El, col, el, row};
use rune_kit::{Kit, Slider};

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
                )
                .gap(28.0),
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
            ],
        ))
        .child(integration_note(
            "appearance-custom-theme-gap",
            theme,
            "Not every appearance option persists across restarts yet; the built-in presets and accent colors are the supported choices.",
        ))
        .child(integration_note(
            "appearance-material-support-gap",
            theme,
            "Window transparency depends on your system's desktop effects. The opacity control is disabled when transparency isn't available.",
        ))
}
