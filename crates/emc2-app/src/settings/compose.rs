use emc2_core::ComposeTemplate;
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextArea, TextInput};

use super::{
    card, description_text, error_text, integration_note, plain_row, segmented, setting_row,
    settings_ui, settings_ui_mut, warning_text,
};
use crate::state::{AppState, BackendCommand, SettingsScopeSection};
use crate::theme::Emc2Theme;

const TEMPLATE_COUNT_MAX: usize = 50;
const TEMPLATE_ID_MAX: usize = 80;
const TEMPLATE_NAME_MAX: usize = 80;
const TEMPLATE_SUBJECT_MAX: usize = 998;
pub(crate) const TEMPLATE_BODY_MAX: usize = 50_000;
pub(crate) const SIGNATURE_MAX: usize = 10_000;

pub(crate) fn validate_template(
    id: &str,
    name: &str,
    subject: &str,
    body: &str,
) -> Result<String, String> {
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

pub(crate) fn validate_signature(value: &str) -> Result<(), String> {
    if value.chars().count() > SIGNATURE_MAX {
        Err("Signatures are limited to 10,000 characters.".into())
    } else {
        Ok(())
    }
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
    s.perform_scoped(
        crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Compose),
        BackendCommand::SaveComposePreferences(s.compose_prefs.clone()),
    );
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
pub(crate) fn set_undo_send_choice(s: &mut AppState, index: usize) {
    let seconds = [0_u8, 5, 10, 30][index.min(3)];
    s.undo_send_delay_secs = u64::from(seconds);
    s.compose_prefs.undo_send_seconds = Some(seconds);
    persist_compose_preferences(s);
}

pub(crate) fn compose_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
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
                .disabled(state.settings_scope_busy(SettingsScopeSection::Compose))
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
                .disabled(state.settings_scope_busy(SettingsScopeSection::Compose))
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
                        .disabled(state.settings_scope_busy(SettingsScopeSection::Compose))
                        .control_size(ControlSize::Small)
                        .disabled(selected_template.is_none())
                        .on_press(apply_template_edit)
                        .build(kit)
                        .key("apply-template-button"),
                )
                .child(
                    Button::new("Delete template")
                        .variant(ButtonVariant::Danger)
                        .disabled(state.settings_scope_busy(SettingsScopeSection::Compose))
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
