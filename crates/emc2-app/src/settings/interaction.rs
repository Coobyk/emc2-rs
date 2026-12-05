use rune::{El, Key, KeyEvent, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::{
    ShortcutCapture, card, description_text, error_text, label_text, plain_row, segmented,
    setting_row, settings_ui, settings_ui_mut, switch_control,
};
use crate::state::{AppState, InteractionAction, ShortcutBinding, validate_shortcut};
use crate::theme::Emc2Theme;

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
pub(crate) fn interaction_section(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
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
                    "Open email",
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
                    "Phone mail gestures",
                    "Swipe left to archive, right to mark read or unread. Hold to select. Swipes pause while messages are selected.",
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
