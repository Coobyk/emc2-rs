use emc2_core::{
    MailPrivacyInput, PRIVACY_WORD_LENGTH_MAX, PRIVACY_WORD_WORDS_MAX, PRIVACY_WORDS_HIDDEN_MAX,
    PRIVACY_WORDS_VISIBLE_MAX, PrivacyAccount, learned_owner_names,
};
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{
    card, description_text, error_text, integration_note, setting_row, settings_ui,
    settings_ui_mut, switch_control, warning_text,
};
use crate::state::{AppState, BackendCommand, SettingsScopeSection};
use crate::theme::Emc2Theme;

pub(crate) fn normalize_privacy_word(raw: &str) -> Result<String, String> {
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

pub(crate) fn add_privacy_word(s: &mut AppState, hidden: bool) {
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

fn persist_privacy_words(s: &mut AppState) {
    s.perform_scoped(
        crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Privacy),
        BackendCommand::SavePrivacyWords(s.privacy_words.clone()),
    );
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
                        .disabled(state.settings_scope_busy(SettingsScopeSection::Privacy))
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

pub(crate) fn privacy_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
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
