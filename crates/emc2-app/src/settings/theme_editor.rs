use rune::{Color, El, FileDialogOptions, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{
    card, description_text, error_text, label_text, segmented, setting_row, switch_control,
};
use crate::state::{AppState, CustomThemeEditorState, CustomThemeImportState};
use crate::theme::Emc2Theme;

const THEME_FILE_EXTENSION: &str = "json";
const FIELDS: [(&str, &str); 12] = [
    ("Canvas", "Window and page background"),
    ("Surface", "Cards and large reading surfaces"),
    ("Raised", "Menus, dialogs and raised controls"),
    ("Text", "Primary reading text"),
    ("Secondary text", "Supporting copy and metadata"),
    ("Muted text", "Placeholders and faint details"),
    ("Accent", "Primary actions, selection and focus"),
    ("Links", "Links inside mail and settings"),
    ("Borders", "Separators and control edges"),
    ("Danger", "Destructive and invalid states"),
    ("Reason", "Explanation and classification highlights"),
    ("Veil", "Wells, quoted content and subdued fills"),
];

fn color(value: &str) -> Color {
    rune::color::hex(value).unwrap_or(Color::TRANSPARENT)
}

fn refresh_preview(state: &mut AppState) {
    state.theme.preview_palette = state.custom_theme_editor.as_ref().and_then(|editor| {
        editor.palette(editor.dark_scheme).ok().map(|palette| {
            (
                if editor.dark_scheme {
                    emc2_core::ThemeScheme::Dark
                } else {
                    emc2_core::ThemeScheme::Light
                },
                palette,
            )
        })
    });
}

fn new_editor_for_state(
    state: &AppState,
    source: Option<&emc2_core::CustomTheme>,
) -> CustomThemeEditorState {
    let mut editor = CustomThemeEditorState::new_blank();
    if let Some(source) = source {
        editor.replace_palette(true, &source.palettes.dark);
        editor.replace_palette(false, &source.palettes.light);
        editor.name.replace_text(emc2_core::unique_theme_name(
            &format!("{} copy", source.name.chars().take(43).collect::<String>()),
            &state.theme.custom_themes,
        ));
    } else {
        for dark in [true, false] {
            let palette = emc2_core::generate_palette(
                state.theme.preset.seed_color(dark),
                &state.theme.accent.color(dark).hex(),
                if dark {
                    emc2_core::ThemeScheme::Dark
                } else {
                    emc2_core::ThemeScheme::Light
                },
            );
            editor.replace_palette(dark, &palette);
        }
        editor.name.replace_text(emc2_core::unique_theme_name(
            "My theme",
            &state.theme.custom_themes,
        ));
    }
    editor
}

fn open_editor(state: &mut AppState, editor: CustomThemeEditorState) {
    state.custom_theme_editor = Some(editor);
    state.custom_theme_feedback = None;
    refresh_preview(state);
}

fn cancel_editor(state: &mut AppState) {
    state.custom_theme_editor = None;
    state.theme.preview_palette = None;
}

fn save_editor(state: &mut AppState) {
    let Some(editor) = &state.custom_theme_editor else {
        return;
    };
    match editor.theme() {
        Ok(mut custom) => {
            if state.theme.custom_themes.iter().any(|theme| {
                Some(&theme.id) != editor.id.as_ref()
                    && theme.name.eq_ignore_ascii_case(&custom.name)
            }) {
                if let Some(editor) = &mut state.custom_theme_editor {
                    editor.error =
                        Some("A theme already has this name. Choose another name.".into());
                }
                return;
            }
            if editor.id.is_none()
                && state.theme.custom_themes.len() >= emc2_core::MAX_CUSTOM_THEMES
            {
                if let Some(editor) = &mut state.custom_theme_editor {
                    editor.error = Some(
                        "You can save up to 32 custom themes. Delete one before adding another."
                            .into(),
                    );
                }
                return;
            }
            if let Some(existing) = state
                .theme
                .custom_themes
                .iter_mut()
                .find(|theme| Some(&theme.id) == editor.id.as_ref())
            {
                *existing = custom.clone();
            } else {
                custom.id = format!("custom:{}", uuid::Uuid::new_v4());
                state.theme.custom_themes.push(custom.clone());
            }
            state.theme.selected_custom_theme = Some(custom.id.clone());
            state.custom_theme_feedback = Some(format!("{} is now your theme.", custom.name));
            cancel_editor(state);
        }
        Err(error) => {
            if let Some(editor) = &mut state.custom_theme_editor {
                editor.error = Some(error);
            }
        }
    }
}

fn sync_simple_palette(state: &mut AppState) {
    let Some(editor) = &mut state.custom_theme_editor else {
        return;
    };
    if editor.advanced {
        refresh_preview(state);
        return;
    }
    let dark = editor.dark_scheme;
    let canvas = editor.dark[0].text.clone();
    let accent = editor.dark[6].text.clone();
    let (canvas, accent) = if dark {
        (canvas, accent)
    } else {
        (editor.light[0].text.clone(), editor.light[6].text.clone())
    };
    if let (Ok(canvas), Ok(accent)) = (
        emc2_core::normalize_theme_color(&canvas),
        emc2_core::normalize_theme_color(&accent),
    ) {
        let palette = emc2_core::generate_palette(
            &canvas,
            &accent,
            if dark {
                emc2_core::ThemeScheme::Dark
            } else {
                emc2_core::ThemeScheme::Light
            },
        );
        editor.replace_palette(dark, &palette);
    }
    refresh_preview(state);
}

fn palette_input(state: &AppState, kit: &Kit, theme: &Emc2Theme, field: usize) -> El {
    let Some(editor) = &state.custom_theme_editor else {
        return el().key("missing-theme-editor");
    };
    let dark = editor.dark_scheme;
    let edits = if dark { &editor.dark } else { &editor.light };
    let edit = &edits[field];
    let (label, description) = FIELDS[field];
    let valid = emc2_core::normalize_theme_color(&edit.text).is_ok();
    let input = TextInput::new(edit)
        .label(label)
        .placeholder("#RRGGBB")
        .width(Some(132.0))
        .invalid(!valid)
        .on_edit(move |s: &mut AppState| {
            let editor = s
                .custom_theme_editor
                .as_mut()
                .expect("theme editor missing");
            if dark {
                &mut editor.dark[field]
            } else {
                &mut editor.light[field]
            }
        })
        .on_change(move |s: &mut AppState, _| sync_simple_palette(s));
    setting_row(
        format!("theme-field-{dark}-{field}"),
        theme,
        label,
        description,
        row()
            .key("theme-color-input")
            .center_y()
            .gap(8.0)
            .child(
                el().key("theme-color-swatch")
                    .size(24.0, 24.0)
                    .radius(6.0)
                    .fill(color(&edit.text))
                    .border(1.0, theme.line_2)
                    .label(format!("{label} color")),
            )
            .child(input.build(kit).key(format!("theme-color-input-{field}"))),
    )
}

fn editor_panel(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Option<El> {
    let editor = state.custom_theme_editor.as_ref()?;
    let dark = editor.dark_scheme;
    let scheme_index = if dark { 0 } else { 1 };
    let mut panel = col()
        .key("custom-theme-editor")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(8.0)
        .fill(theme.raised)
        .border(1.0, theme.line)
        .child(label_text(
            if editor.id.is_some() {
                "Edit custom theme"
            } else {
                "New custom theme"
            },
            theme,
        ))
        .child(description_text(
            "Changes preview immediately. Cancel restores the previous appearance.",
            theme,
        ))
        .child(setting_row(
            "custom-theme-name-row",
            theme,
            "Theme name",
            "1 to 48 characters.",
            TextInput::new(&editor.name)
                .label("Theme name")
                .placeholder("Theme name…")
                .width(Some(220.0))
                .on_edit(|s: &mut AppState| {
                    &mut s
                        .custom_theme_editor
                        .as_mut()
                        .expect("theme editor missing")
                        .name
                })
                .on_change(|s: &mut AppState, _| refresh_preview(s))
                .build(kit)
                .key("custom-theme-name-input"),
        ))
        .child(setting_row(
            "custom-theme-scheme-row",
            theme,
            "Palette",
            "Edit the dark or light palette.",
            segmented(
                kit,
                "custom-theme-scheme",
                "Palette scheme",
                &["Dark", "Light"],
                scheme_index,
                |s, index| {
                    if let Some(editor) = &mut s.custom_theme_editor {
                        editor.dark_scheme = index == 0;
                    }
                    refresh_preview(s);
                },
            ),
        ))
        .child(setting_row(
            "custom-theme-advanced-row",
            theme,
            "Advanced palette",
            "Simple mode derives the full palette from canvas and accent.",
            switch_control(
                kit,
                "custom-theme-advanced-switch",
                "Advanced palette",
                editor.advanced,
                |s| {
                    if let Some(editor) = &mut s.custom_theme_editor {
                        editor.advanced = !editor.advanced;
                        if editor.advanced {
                            let dark = editor.dark_scheme;
                            if let Ok(palette) = editor.palette(dark) {
                                editor.replace_palette(dark, &palette);
                            }
                        }
                    }
                    refresh_preview(s);
                },
            ),
        ));
    let fields: &[usize] = if editor.advanced {
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]
    } else {
        &[0, 6]
    };
    for field in fields {
        panel = panel.child(palette_input(state, kit, theme, *field));
    }
    if let Some(error) = &editor.error {
        panel = panel.child(error_text(error.clone(), theme).key("custom-theme-editor-error"));
    }
    panel = panel.child(
        row()
            .key("custom-theme-editor-actions")
            .gap(8.0)
            .center_y()
            .child(
                Button::new("Save theme")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .on_press(save_editor)
                    .build(kit)
                    .key("save-custom-theme-button"),
            )
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(cancel_editor)
                    .build(kit)
                    .key("cancel-custom-theme-button"),
            ),
    );
    Some(panel)
}

fn choose_import_file(_: &mut AppState, tx: &mut rune::Tx) {
    let options = FileDialogOptions {
        title: "Import Emc² theme".into(),
        ..Default::default()
    }
    .filter("Emc² theme", &[THEME_FILE_EXTENSION, "json"]);
    tx.open_files(options, |state: &mut AppState, result, _| match result {
        Ok(Some(paths)) => {
            let Some(path) = paths.first() else { return };
            let Some(import) = state.custom_theme_import.as_mut() else {
                return;
            };
            import.error = None;
            let size = std::fs::metadata(path).ok().map(|metadata| metadata.len());
            if size.is_none_or(|size| size > emc2_core::MAX_THEME_FILE_BYTES as u64) {
                import.error = Some(if size.is_some() {
                    "Theme files must be 64 KB or smaller.".into()
                } else {
                    "This file could not be read. Try pasting its JSON.".into()
                });
                return;
            }
            match std::fs::read_to_string(path) {
                Ok(contents) => import.text.replace_text(contents),
                Err(_) => {
                    import.error = Some("This file could not be read. Try pasting its JSON.".into())
                }
            }
        }
        Ok(None) => {}
        Err(error) => {
            if let Some(import) = state.custom_theme_import.as_mut() {
                import.error = Some(format!("Could not open the theme file dialog: {error}"));
            }
        }
    });
}

fn save_imported_theme(
    state: &mut AppState,
    name: String,
    palettes: emc2_core::ThemePalettes,
) -> Result<(), String> {
    if state.theme.custom_themes.len() >= emc2_core::MAX_CUSTOM_THEMES {
        return Err(
            "You can save up to 32 custom themes. Delete one before adding another.".into(),
        );
    }
    let mut theme = emc2_core::CustomTheme {
        id: format!("custom:{}", uuid::Uuid::new_v4()),
        name: emc2_core::unique_theme_name(&name, &state.theme.custom_themes),
        palettes,
    };
    emc2_core::validate_custom_theme(&mut theme).map_err(str::to_string)?;
    state.theme.selected_custom_theme = Some(theme.id.clone());
    state.theme.custom_themes.push(theme.clone());
    state.custom_theme_feedback = Some(format!("{} is now your theme.", theme.name));
    Ok(())
}

fn import_pasted_theme(state: &mut AppState) {
    let Some(import) = state.custom_theme_import.as_ref() else {
        return;
    };
    let text = import.text.text.clone();
    let result = emc2_core::parse_theme_file(&text)
        .map_err(|error| error.to_string())
        .and_then(|(name, palettes)| {
            save_imported_theme(state, name, palettes).map_err(|error| error.to_string())
        });
    match result {
        Ok(()) => state.custom_theme_import = None,
        Err(error) => {
            if let Some(import) = state.custom_theme_import.as_mut() {
                import.error = Some(error);
            }
        }
    }
}

fn cancel_import_theme(state: &mut AppState) {
    state.custom_theme_import = None;
}

fn import_panel(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Option<El> {
    let import = state.custom_theme_import.as_ref()?;
    let mut panel = col()
        .key("custom-theme-import")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(8.0)
        .fill(theme.raised)
        .border(1.0, theme.line)
        .child(label_text("Import theme", theme))
        .child(description_text(
            "Import a theme from a JSON file or pasted text.",
            theme,
        ))
        .child(setting_row(
            "custom-theme-import-file-row",
            theme,
            "Theme file",
            "Choose an Emc² theme JSON file up to 64 KB.",
            Button::new("Choose theme file")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press_tx(choose_import_file)
                .build(kit)
                .key("choose-theme-import-file-button"),
        ))
        .child(setting_row(
            "custom-theme-import-json-row",
            theme,
            "Theme JSON",
            "Paste an Emc² version 1 theme document.",
            TextInput::new(&import.text)
                .label("Theme JSON")
                .placeholder("{\"format\":\"emc2-theme\",…}")
                .height(132.0)
                .width(Some(360.0))
                .on_edit(|s: &mut AppState| {
                    &mut s
                        .custom_theme_import
                        .as_mut()
                        .expect("theme import missing")
                        .text
                })
                .build(kit)
                .key("custom-theme-import-json-input"),
        ));
    if let Some(error) = &import.error {
        panel = panel.child(error_text(error.clone(), theme).key("custom-theme-import-error"));
    }
    panel = panel.child(
        row()
            .key("custom-theme-import-actions")
            .gap(8.0)
            .center_y()
            .child(
                Button::new("Import theme")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .disabled(import.text.text.trim().is_empty())
                    .on_press(import_pasted_theme)
                    .build(kit)
                    .key("import-pasted-theme-button"),
            )
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(cancel_import_theme)
                    .build(kit)
                    .key("cancel-theme-import-button"),
            ),
    );
    Some(panel)
}

fn theme_export_slug(name: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for ch in name.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            dash = false;
        } else if !dash && !slug.is_empty() {
            slug.push('-');
            dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "theme".into()
    } else {
        slug
    }
}

fn export_theme(id: String) -> impl Fn(&mut AppState, &mut rune::Tx) {
    move |state, tx| {
        let Some(theme) = state
            .theme
            .custom_themes
            .iter()
            .find(|theme| theme.id == id)
            .cloned()
        else {
            return;
        };
        let Ok(contents) = emc2_core::serialize_theme_file(&theme) else {
            state.custom_theme_feedback = Some("The theme could not be exported.".into());
            return;
        };
        let file_name = format!("{}.emc2-theme.json", theme_export_slug(&theme.name));
        let options = FileDialogOptions {
            title: "Export Emc² theme".into(),
            file_name: Some(file_name),
            ..Default::default()
        }
        .filter("Emc² theme", &[THEME_FILE_EXTENSION]);
        tx.save_file::<AppState>(options, move |state, result, _| match result {
            Ok(Some(path)) => match std::fs::write(&path, &contents) {
                Ok(()) => state.custom_theme_feedback = Some("Theme exported.".into()),
                Err(error) => {
                    state.custom_theme_feedback = Some(format!("Theme export failed: {error}"))
                }
            },
            Ok(None) => {}
            Err(error) => {
                state.custom_theme_feedback =
                    Some(format!("Could not open the theme save dialog: {error}"))
            }
        });
    }
}

fn library_row(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    custom: &emc2_core::CustomTheme,
) -> El {
    let id = custom.id.clone();
    let selected = state.theme.selected_custom_theme.as_ref() == Some(&custom.id);
    let confirming = state.custom_theme_delete.as_ref() == Some(&custom.id);
    let palette = if theme.is_dark {
        &custom.palettes.dark
    } else {
        &custom.palettes.light
    };
    let swatches = row()
        .key("custom-theme-swatches")
        .gap(3.0)
        .child(
            el().key("swatch-canvas")
                .size(18.0, 18.0)
                .radius(9.0)
                .fill(color(&palette.canvas))
                .border(1.0, theme.line),
        )
        .child(
            el().key("swatch-surface")
                .size(18.0, 18.0)
                .radius(9.0)
                .fill(color(&palette.surface))
                .border(1.0, theme.line),
        )
        .child(
            el().key("swatch-accent")
                .size(18.0, 18.0)
                .radius(9.0)
                .fill(color(&palette.accent))
                .border(1.0, theme.line),
        );
    let actions = row()
        .key("custom-theme-actions")
        .gap(6.0)
        .center_y()
        .child(
            Button::new(if selected { "Using" } else { "Use" })
                .variant(if selected {
                    ButtonVariant::Submit
                } else {
                    ButtonVariant::Outline
                })
                .control_size(ControlSize::Small)
                .disabled(selected)
                .on_press(move |s: &mut AppState| {
                    s.theme.selected_custom_theme = Some(id.clone());
                    s.custom_theme_feedback = None;
                })
                .build(kit)
                .key("use-custom-theme"),
        )
        .child(
            Button::new("Edit")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press({
                    let custom = custom.clone();
                    move |s: &mut AppState| {
                        open_editor(s, CustomThemeEditorState::from_theme(&custom))
                    }
                })
                .build(kit)
                .key("edit-custom-theme"),
        )
        .child(
            Button::new("Duplicate")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .disabled(state.theme.custom_themes.len() >= emc2_core::MAX_CUSTOM_THEMES)
                .on_press({
                    let custom = custom.clone();
                    move |s: &mut AppState| {
                        open_editor(s, new_editor_for_state(s, Some(&custom)));
                    }
                })
                .build(kit)
                .key("duplicate-custom-theme"),
        )
        .child(
            Button::new("Export")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press_tx(export_theme(custom.id.clone()))
                .build(kit)
                .key("export-custom-theme"),
        )
        .child(
            Button::new(if confirming {
                "Confirm delete"
            } else {
                "Delete"
            })
            .variant(ButtonVariant::Danger)
            .control_size(ControlSize::Small)
            .on_press({
                let id = custom.id.clone();
                move |s: &mut AppState| {
                    if s.custom_theme_delete.as_ref() == Some(&id) {
                        s.theme.custom_themes.retain(|theme| theme.id != id);
                        if s.theme.selected_custom_theme.as_ref() == Some(&id) {
                            s.theme.selected_custom_theme = None;
                            s.theme.preset = crate::theme::ThemePreset::Graphite;
                        }
                        s.custom_theme_delete = None;
                        s.custom_theme_feedback = Some("Custom theme deleted.".into());
                    } else {
                        s.custom_theme_delete = Some(id.clone());
                        s.custom_theme_feedback =
                            Some("Press Confirm delete to remove this theme.".into());
                    }
                }
            })
            .build(kit)
            .key("delete-custom-theme"),
        );
    row()
        .key(format!("custom-theme-row-{}", custom.id))
        .w_full()
        .min_h(44.0)
        .center_y()
        .gap(12.0)
        .child(swatches)
        .child(
            col()
                .key("custom-theme-copy")
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(custom.name.clone())
                        .font(TextStyle::new(13.0, 550.0).lh(17.0))
                        .color(theme.text)
                        .wrap(),
                )
                .child(description_text(
                    if selected {
                        "Active custom theme"
                    } else {
                        "Saved custom theme"
                    },
                    theme,
                )),
        )
        .child(actions)
}

pub(crate) fn custom_theme_card(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut rows = Vec::new();
    if state.theme.custom_themes.is_empty() {
        rows.push(setting_row(
            "custom-theme-empty-row",
            theme,
            "No custom themes yet",
            "Create a theme or import an Emc² version 1 theme file.",
            text("").font(TextStyle::new(1.0, 1.0)),
        ));
    } else {
        for custom in &state.theme.custom_themes {
            rows.push(library_row(state, theme, kit, custom));
        }
    }
    rows.push(setting_row(
        "custom-theme-create-row",
        theme,
        "Theme library",
        "Up to 32 themes can be saved locally.",
        row()
            .key("custom-theme-library-actions")
            .gap(8.0)
            .center_y()
            .child(
                Button::new("Create theme")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .disabled(state.theme.custom_themes.len() >= emc2_core::MAX_CUSTOM_THEMES)
                    .on_press(|s: &mut AppState| {
                        let editor = new_editor_for_state(
                            s,
                            s.theme.selected_custom_theme.as_ref().and_then(|id| {
                                s.theme.custom_themes.iter().find(|theme| &theme.id == id)
                            }),
                        );
                        open_editor(s, editor);
                    })
                    .build(kit)
                    .key("new-custom-theme-button"),
            )
            .child(
                Button::new("Import theme")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .disabled(state.theme.custom_themes.len() >= emc2_core::MAX_CUSTOM_THEMES)
                    .on_press(|s: &mut AppState| {
                        s.custom_theme_import = Some(CustomThemeImportState::default());
                    })
                    .build(kit)
                    .key("import-custom-theme-button"),
            ),
    ));
    if let Some(feedback) = &state.custom_theme_feedback {
        rows.push(
            row()
                .key("custom-theme-feedback")
                .w_full()
                .min_h(24.0)
                .center_y()
                .child(
                    text(feedback.clone())
                        .font(TextStyle::new(11.5, 550.0).lh(15.0))
                        .color(theme.text_secondary)
                        .wrap(),
                ),
        );
    }
    if let Some(import) = import_panel(state, theme, kit) {
        rows.push(import);
    }
    if let Some(editor) = editor_panel(state, theme, kit) {
        rows.push(editor);
    }
    card(
        "custom-theme-library-card",
        theme,
        "Custom themes",
        "Create, import, export and apply complete dark and light palettes.",
        rows,
    )
}
