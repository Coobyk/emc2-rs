use chrono::{Datelike, Duration, TimeZone, Timelike, Utc, Weekday};
use emc2_core::{
    Commitment, CommitmentChange, CommitmentStatus, INBOX_TABS, Provider, Unsubscribe,
    UnsubscribeBlockedReason, app_password_help, provider_name,
};
use rune::{Color, El, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, State, TextInput,
};

use crate::compose;
use crate::icons;
use crate::state::{
    AppState, BackendCommand, ComposeMode, ComposeState, DialogKind, MailView, NavRoute,
    SettingsSection, ToastKind, WorkView,
};
use crate::theme::{AppearanceMode, Emc2Theme, FOOTER_HEIGHT, RADIUS_CONTROL, RADIUS_PANE};

fn close_dialog(s: &mut AppState) {
    s.dialog = None;
    s.command_palette_edit.focused = false;
}

fn text_button(
    label: impl Into<String>,
    key: impl Into<String>,
    kit: &Kit,
    variant: ButtonVariant,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    Button::new(label)
        .variant(variant)
        .control_size(ControlSize::Regular)
        .on_press(action)
        .build(kit)
        .key(key)
}

fn close_button(key: &'static str, kit: &Kit) -> El {
    IconButton::new(&icons::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Regular)
        .label("Close")
        .help("Close")
        .on_press(close_dialog)
        .build(kit)
        .key(key)
}

fn dialog_frame(
    key: &'static str,
    title: &'static str,
    width: f32,
    theme: &Emc2Theme,
    kit: &Kit,
    body: El,
) -> El {
    let panel = col()
        .key(key)
        .role("dialog")
        .label(title)
        .w(width)
        .max_w(width)
        .max_h(680.0)
        .radius(RADIUS_PANE)
        .fill(theme.surface)
        .border(1.0, theme.control_border)
        .shadow(
            14.0,
            38.0,
            Color::BLACK.alpha(if theme.is_dark { 0.46 } else { 0.2 }),
        )
        .clip_rounded(RADIUS_PANE)
        .child(
            row()
                .key("dialog-header")
                .w_full()
                .h(44.0)
                .pl(16.0)
                .pr(10.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], theme.line_subtle)
                .child(
                    text(title)
                        .key("dialog-title")
                        .font(kit.ty.ui_medium)
                        .color(theme.text)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(close_button("dialog-close", kit)),
        )
        .child(body)
        .modal(true, close_dialog);

    el().key(format!("{key}-overlay"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(
            el().key(format!("{key}-scrim"))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(theme.bg.alpha(0.48))
                .on_background_press(close_dialog),
        )
        .child(
            col()
                .key(format!("{key}-center"))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .padding(16.0)
                .center()
                .child(panel),
        )
}

fn input_field(
    edit: &rune::TextEdit,
    label: &'static str,
    placeholder: &'static str,
    key: &'static str,
    kit: &Kit,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    TextInput::new(edit)
        .width(None)
        .label(label)
        .placeholder(placeholder)
        .on_edit(select)
        .build(kit)
        .key(key)
}

fn secure_input_field(
    edit: &rune::TextEdit,
    label: &'static str,
    placeholder: &'static str,
    key: &'static str,
    kit: &Kit,
    select: impl for<'a> Fn(&'a mut AppState) -> &'a mut rune::TextEdit + 'static,
) -> El {
    TextInput::new(edit)
        .secure()
        .width(None)
        .label(label)
        .placeholder(placeholder)
        .on_edit(select)
        .build(kit)
        .key(key)
}

#[derive(Clone)]
enum PaletteAction {
    NewMessage,
    Route(NavRoute),
    TogglePrivacy,
    ToggleImages,
    ToggleTheme,
    SyncAll,
    ConnectAccount,
    Shortcuts,
    SavedView(String),
}

struct PaletteCommand {
    id: String,
    title: String,
    section: &'static str,
    action: PaletteAction,
}

fn palette_commands(state: &AppState) -> Vec<PaletteCommand> {
    let mut commands = vec![
        PaletteCommand {
            id: "new-message".into(),
            title: "New message".into(),
            section: "Actions",
            action: PaletteAction::NewMessage,
        },
        PaletteCommand {
            id: "go-inbox".into(),
            title: "Go to Inbox".into(),
            section: "Navigation",
            action: PaletteAction::Route(NavRoute::Mail(MailView::Inbox)),
        },
        PaletteCommand {
            id: "go-today".into(),
            title: "Go to Today".into(),
            section: "Navigation",
            action: PaletteAction::Route(NavRoute::Work(WorkView::Today)),
        },
        PaletteCommand {
            id: "go-projects".into(),
            title: "Go to Projects".into(),
            section: "Navigation",
            action: PaletteAction::Route(NavRoute::Work(WorkView::Projects)),
        },
        PaletteCommand {
            id: "go-calendar".into(),
            title: "Go to Calendar".into(),
            section: "Navigation",
            action: PaletteAction::Route(NavRoute::Work(WorkView::Calendar)),
        },
        PaletteCommand {
            id: "go-contacts".into(),
            title: "Go to Contacts".into(),
            section: "Navigation",
            action: PaletteAction::Route(NavRoute::Work(WorkView::Contacts)),
        },
        PaletteCommand {
            id: "go-settings".into(),
            title: "Go to Settings".into(),
            section: "Navigation",
            action: PaletteAction::Route(NavRoute::Settings(SettingsSection::Appearance)),
        },
        PaletteCommand {
            id: "toggle-privacy".into(),
            title: "Toggle Privacy mode".into(),
            section: "Actions",
            action: PaletteAction::TogglePrivacy,
        },
        PaletteCommand {
            id: "toggle-images".into(),
            title: "Toggle Remote images".into(),
            section: "Actions",
            action: PaletteAction::ToggleImages,
        },
        PaletteCommand {
            id: "toggle-theme".into(),
            title: "Toggle Dark/Light theme".into(),
            section: "Actions",
            action: PaletteAction::ToggleTheme,
        },
        PaletteCommand {
            id: "sync-all".into(),
            title: "Sync all accounts".into(),
            section: "Actions",
            action: PaletteAction::SyncAll,
        },
        PaletteCommand {
            id: "connect-account".into(),
            title: "Connect account".into(),
            section: "Actions",
            action: PaletteAction::ConnectAccount,
        },
        PaletteCommand {
            id: "keyboard-shortcuts".into(),
            title: "Keyboard shortcuts".into(),
            section: "Actions",
            action: PaletteAction::Shortcuts,
        },
    ];
    commands.extend(state.saved_views.iter().map(|view| PaletteCommand {
        id: format!("saved-view-{}", view.id),
        title: format!("Saved view: {}", view.name),
        section: "Saved views",
        action: PaletteAction::SavedView(view.id.clone()),
    }));
    commands
}

fn execute_palette_action(s: &mut AppState, action: PaletteAction) {
    let mut next_dialog = None;
    match action {
        PaletteAction::NewMessage => s.open_new_compose(),
        PaletteAction::Route(route) => {
            s.route = route;
            s.close_reader();
        }
        PaletteAction::TogglePrivacy => s.toggle_privacy_mode(),
        PaletteAction::ToggleImages => s.toggle_remote_images(),
        PaletteAction::ToggleTheme => {
            s.theme.appearance = if s.theme.appearance == AppearanceMode::Dark {
                AppearanceMode::Light
            } else {
                AppearanceMode::Dark
            };
        }
        PaletteAction::SyncAll => {
            s.pending_commands.push(BackendCommand::SyncAll);
            s.syncing = true;
        }
        PaletteAction::ConnectAccount => next_dialog = Some(DialogKind::ConnectAccount),
        PaletteAction::Shortcuts => next_dialog = Some(DialogKind::Shortcuts),
        PaletteAction::SavedView(id) => s.apply_saved_view(&id),
    }
    s.command_palette_edit.focused = false;
    s.dialog = next_dialog;
}

fn command_row(command: PaletteCommand, theme: &Emc2Theme, kit: &Kit) -> El {
    let action = command.action.clone();
    row()
        .key(format!("command-{}", command.id))
        .role("button")
        .label(command.title.clone())
        .focusable(true)
        .hit()
        .w_full()
        .min_h(34.0)
        .px(10.0)
        .center_y()
        .gap(8.0)
        .radius(RADIUS_CONTROL)
        .hover(theme.hover)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(command.title)
                        .key("command-title")
                        .font(kit.ty.ui)
                        .color(theme.text)
                        .truncate(),
                )
                .child(
                    text(command.section)
                        .key("command-section")
                        .font(kit.ty.text_xsmall)
                        .color(theme.text_faint),
                ),
        )
        .child(
            text("↵")
                .key("command-enter")
                .font(kit.ty.text_xsmall)
                .color(theme.text_faint),
        )
        .on_press(move |s: &mut AppState| execute_palette_action(s, action.clone()))
}

fn filtered_palette_commands(state: &AppState) -> Vec<PaletteCommand> {
    let query = state.command_palette_edit.text.trim().to_lowercase();
    palette_commands(state)
        .into_iter()
        .filter(|command| {
            query.is_empty()
                || command.title.to_lowercase().contains(&query)
                || command.section.to_lowercase().contains(&query)
        })
        .collect()
}

fn execute_first_palette_command(s: &mut AppState) {
    if let Some(command) = filtered_palette_commands(s).first() {
        execute_palette_action(s, command.action.clone());
    }
}

fn command_palette(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let commands = filtered_palette_commands(state);
    let list = if commands.is_empty() {
        col().key("command-results").w_full().padding(12.0).child(
            text("No matching commands")
                .key("command-empty")
                .font(kit.ty.ui)
                .color(theme.text_muted),
        )
    } else {
        col()
            .key("command-results")
            .w_full()
            .max_h(360.0)
            .padding(6.0)
            .gap(2.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .children(
                commands
                    .into_iter()
                    .map(|command| command_row(command, theme, kit)),
            )
    };
    let body = col()
        .key("command-palette-body")
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .child(
            TextInput::new(&state.command_palette_edit)
                .width(None)
                .label("Command search")
                .placeholder("Type a command or search")
                .on_edit(|s: &mut AppState| &mut s.command_palette_edit)
                .on_submit(|s: &mut AppState, _| execute_first_palette_command(s))
                .build(kit)
                .key("command-palette-search"),
        )
        .child(list);
    dialog_frame("command-palette", "Commands", 560.0, theme, kit, body)
}

fn snooze_presets(now_ms: i64) -> [(&'static str, i64); 4] {
    [
        ("Later today (+3h)", now_ms + 3 * 60 * 60 * 1_000),
        ("Tomorrow morning (8:00 AM)", next_day_at(now_ms, 1, 8)),
        ("This weekend", next_weekday_at(now_ms, Weekday::Sat, 8)),
        (
            "Next week",
            next_weekday_at(now_ms, Weekday::Mon, 8).max(now_ms + 6 * 24 * 60 * 60 * 1_000),
        ),
    ]
}

fn next_day_at(now_ms: i64, days: i64, hour: u32) -> i64 {
    let now = Utc
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Utc::now);
    let date = now.date_naive() + Duration::days(days);
    date.and_hms_opt(hour, 0, 0)
        .and_then(|time| Utc.from_local_datetime(&time).single())
        .map(|time| time.timestamp_millis())
        .unwrap_or(now_ms + days * 24 * 60 * 60 * 1_000)
}

fn next_weekday_at(now_ms: i64, weekday: Weekday, hour: u32) -> i64 {
    let now = Utc
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Utc::now);
    let today = now.date_naive();
    let current = today.weekday().num_days_from_monday() as i64;
    let target = weekday.num_days_from_monday() as i64;
    let mut days = (target - current).rem_euclid(7);
    if days == 0 && now.hour() >= hour {
        days = 7;
    }
    next_day_at(now_ms, days, hour)
}

fn snooze_dialog(mail_id: &str, state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let now = state.now_ms();
    let body = col()
        .key("snooze-body")
        .w_full()
        .padding(12.0)
        .gap(6.0)
        .child(
            text("Hide this message until:")
                .key("snooze-copy")
                .font(kit.ty.ui)
                .color(theme.text_secondary),
        )
        .children(snooze_presets(now).into_iter().map(|(label, timestamp)| {
            let id = mail_id.to_string();
            row()
                .key(format!(
                    "snooze-preset-{}",
                    label.replace(' ', "-").replace(['(', ')', '+'], "")
                ))
                .role("button")
                .label(label)
                .focusable(true)
                .hit()
                .w_full()
                .min_h(38.0)
                .px(10.0)
                .center_y()
                .radius(RADIUS_CONTROL)
                .hover(theme.hover)
                .child(
                    text(label)
                        .key("snooze-preset-label")
                        .font(kit.ty.ui)
                        .color(theme.text)
                        .grow(1.0),
                )
                .child(
                    text(format_timestamp(timestamp))
                        .key("snooze-preset-time")
                        .font(kit.ty.text_xsmall)
                        .color(theme.text_faint),
                )
                .on_press(move |s: &mut AppState| {
                    s.snooze_mail(&id, timestamp);
                    close_dialog(s);
                })
        }));
    dialog_frame("snooze-dialog", "Snooze", 420.0, theme, kit, body)
}

fn teach_dialog(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let Some(form) = state.teach_form.as_ref() else {
        return el().key("teach-dialog-empty");
    };
    let mut body = col()
        .key("teach-body")
        .w_full()
        .padding(14.0)
        .gap(12.0)
        .child(
            col()
                .key("teach-preview")
                .w_full()
                .padding(10.0)
                .gap(3.0)
                .radius(RADIUS_CONTROL)
                .fill(theme.raised)
                .child(
                    text(state.display_text(&form.sender, None))
                        .key("teach-sender")
                        .font(kit.ty.ui_medium)
                        .color(theme.text)
                        .truncate(),
                )
                .child(
                    text(state.display_text(&form.subject, None))
                        .key("teach-subject")
                        .font(kit.ty.text_xsmall)
                        .color(theme.text_muted)
                        .truncate(),
                ),
        )
        .child(
            col()
                .key("teach-tabs")
                .w_full()
                .gap(6.0)
                .child(
                    text("Inbox tab")
                        .font(kit.ty.text_xsmall_medium)
                        .color(theme.text_muted),
                )
                .child(
                    row()
                        .key("teach-tab-pills")
                        .w_full()
                        .gap(5.0)
                        .flex_wrap()
                        .children(INBOX_TABS.iter().map(|tab| {
                            let target = tab.id;
                            text_button(
                                tab.label,
                                format!("teach-tab-{}", tab.label.to_lowercase()),
                                kit,
                                if form.target_tab == target {
                                    ButtonVariant::Contrast
                                } else {
                                    ButtonVariant::GhostMuted
                                },
                                move |s: &mut AppState| {
                                    if let Some(form) = &mut s.teach_form {
                                        form.target_tab = target;
                                    }
                                },
                            )
                        })),
                ),
        )
        .child(
            col()
                .key("teach-importance")
                .w_full()
                .gap(6.0)
                .child(
                    text("Importance")
                        .font(kit.ty.text_xsmall_medium)
                        .color(theme.text_muted),
                )
                .child(
                    row()
                        .key("teach-importance-pills")
                        .w_full()
                        .gap(5.0)
                        .children([1u8, 2, 3].into_iter().map(|level| {
                            text_button(
                                level.to_string(),
                                format!("teach-importance-{level}"),
                                kit,
                                if form.relevance == level {
                                    ButtonVariant::Contrast
                                } else {
                                    ButtonVariant::GhostMuted
                                },
                                move |s: &mut AppState| {
                                    if let Some(form) = &mut s.teach_form {
                                        form.relevance = level;
                                    }
                                },
                            )
                        })),
                ),
        )
        .child(text_button(
            if form.account_scoped {
                "Account-scoped: On"
            } else {
                "Account-scoped: Off"
            },
            "teach-account-scoped",
            kit,
            ButtonVariant::Outline,
            |s: &mut AppState| {
                if let Some(form) = &mut s.teach_form {
                    form.account_scoped = !form.account_scoped;
                }
            },
        ))
        .child(input_field(
            &form.instruction,
            "Instruction",
            "Optional instruction for future sorting",
            "teach-instruction",
            kit,
            |s: &mut AppState| {
                &mut s
                    .teach_form
                    .as_mut()
                    .expect("teach form is open")
                    .instruction
            },
        ))
        .child(
            row()
                .key("teach-actions")
                .w_full()
                .justify_end()
                .center_y()
                .gap(6.0)
                .child(text_button(
                    "Cancel",
                    "teach-cancel",
                    kit,
                    ButtonVariant::GhostMuted,
                    close_dialog,
                ))
                .child(text_button(
                    "Save rule",
                    "teach-save-rule",
                    kit,
                    ButtonVariant::Submit,
                    |s: &mut AppState| s.commit_teach_rule(),
                )),
        );
    body = body.key("teach-body");
    dialog_frame("teach-dialog", "Teach sorting", 500.0, theme, kit, body)
}

fn connect_dialog(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let form = &state.connect_form;
    let providers = [
        Provider::Gmail,
        Provider::Icloud,
        Provider::Fastmail,
        Provider::Yahoo,
        Provider::Imap,
    ];
    let note = if form.provider == Provider::Gmail {
        "Gmail uses OAuth when available. No account password is stored in this form.".to_string()
    } else if let Some(help) = app_password_help(form.provider) {
        format!("Use an app password for this provider. Provider help: {help}")
    } else {
        "Use an app password for this provider. The password is sent only to the local mail service.".to_string()
    };
    let mut body = col()
        .key("connect-body")
        .w_full()
        .padding(14.0)
        .gap(10.0)
        .child(
            row()
                .key("connect-provider-pills")
                .w_full()
                .gap(5.0)
                .flex_wrap()
                .children(providers.into_iter().map(|provider| {
                    text_button(
                        provider_name(provider),
                        format!(
                            "connect-provider-{}",
                            provider_name(provider).replace(' ', "-").to_lowercase()
                        ),
                        kit,
                        if form.provider == provider {
                            ButtonVariant::Contrast
                        } else {
                            ButtonVariant::GhostMuted
                        },
                        move |s: &mut AppState| {
                            s.connect_form.provider = provider;
                            s.connect_form.error = None;
                        },
                    )
                })),
        )
        .child(input_field(
            &form.email,
            "Email",
            "name@example.com",
            "connect-email",
            kit,
            |s: &mut AppState| &mut s.connect_form.email,
        ))
        .child(input_field(
            &form.name,
            "Display name",
            "Display name (optional)",
            "connect-name",
            kit,
            |s: &mut AppState| &mut s.connect_form.name,
        ))
        .child(secure_input_field(
            &form.password,
            "App password",
            "App password or OAuth credential",
            "connect-password",
            kit,
            |s: &mut AppState| &mut s.connect_form.password,
        ))
        .child(
            text(note)
                .key("connect-auth-note")
                .font(kit.ty.text_xsmall)
                .color(theme.text_muted)
                .wrap()
                .w_full(),
        );

    if form.provider == Provider::Imap {
        body = body
            .child(
                row()
                    .key("connect-imap-row")
                    .w_full()
                    .gap(8.0)
                    .child(
                        input_field(
                            &form.imap_host,
                            "IMAP host",
                            "imap.example.com",
                            "connect-imap-host",
                            kit,
                            |s: &mut AppState| &mut s.connect_form.imap_host,
                        )
                        .grow(1.0),
                    )
                    .child(
                        input_field(
                            &form.imap_port,
                            "IMAP port",
                            "993",
                            "connect-imap-port",
                            kit,
                            |s: &mut AppState| &mut s.connect_form.imap_port,
                        )
                        .w(92.0),
                    ),
            )
            .child(
                row()
                    .key("connect-smtp-row")
                    .w_full()
                    .gap(8.0)
                    .child(
                        input_field(
                            &form.smtp_host,
                            "SMTP host",
                            "smtp.example.com",
                            "connect-smtp-host",
                            kit,
                            |s: &mut AppState| &mut s.connect_form.smtp_host,
                        )
                        .grow(1.0),
                    )
                    .child(
                        input_field(
                            &form.smtp_port,
                            "SMTP port",
                            "465",
                            "connect-smtp-port",
                            kit,
                            |s: &mut AppState| &mut s.connect_form.smtp_port,
                        )
                        .w(92.0),
                    ),
            );
    }

    if let Some(error) = &form.error {
        body = body.child(
            text(error.clone())
                .key("connect-error")
                .font(kit.ty.text_xsmall_medium)
                .color(theme.danger)
                .wrap()
                .w_full(),
        );
    }

    body = body.child(
        row()
            .key("connect-actions")
            .w_full()
            .justify_end()
            .center_y()
            .gap(6.0)
            .child(text_button(
                "Cancel",
                "connect-cancel",
                kit,
                ButtonVariant::GhostMuted,
                close_dialog,
            ))
            .child(text_button(
                if form.pending {
                    "Connecting…"
                } else {
                    "Connect"
                },
                "connect-submit",
                kit,
                ButtonVariant::Submit,
                connect_account,
            )),
    );
    dialog_frame("connect-dialog", "Connect account", 520.0, theme, kit, body)
}

fn parse_port(value: &str) -> Result<Option<u16>, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    trimmed
        .parse::<u16>()
        .map(Some)
        .map_err(|_| format!("Invalid port: {trimmed}"))
}

fn connect_account(s: &mut AppState) {
    if s.connect_form.pending {
        return;
    }
    let form = s.connect_form.clone();
    let email = form.email.text.trim().to_string();
    if email.is_empty() || !email.contains('@') {
        s.connect_form.error = Some("Enter a valid email address.".into());
        return;
    }
    let imap_port = match parse_port(&form.imap_port.text) {
        Ok(port) => port,
        Err(error) => {
            s.connect_form.error = Some(error);
            return;
        }
    };
    let smtp_port = match parse_port(&form.smtp_port.text) {
        Ok(port) => port,
        Err(error) => {
            s.connect_form.error = Some(error);
            return;
        }
    };
    if form.provider == Provider::Imap
        && (form.imap_host.text.trim().is_empty() || form.smtp_host.text.trim().is_empty())
    {
        s.connect_form.error = Some("Custom IMAP needs both IMAP and SMTP hosts.".into());
        return;
    }
    if form.provider != Provider::Gmail && form.password.text.trim().is_empty() {
        s.connect_form.error = Some("Enter the provider app password.".into());
        return;
    }

    let name = nonempty(form.name.text.trim());
    let password = nonempty(form.password.text.trim());
    let imap_host = nonempty(form.imap_host.text.trim());
    let smtp_host = nonempty(form.smtp_host.text.trim());
    s.pending_commands.push(BackendCommand::ConnectAccount {
        provider: form.provider,
        email: email.clone(),
        name: name.clone(),
        password,
        imap_host,
        imap_port,
        smtp_host,
        smtp_port,
    });
    s.connect_form.pending = true;
    s.connect_form.error = None;
    s.status_note = Some("Checking account credentials…".into());
}

fn nonempty(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_string())
}

fn shortcut_section(
    title: &'static str,
    entries: &[(&'static str, &'static str)],
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    col()
        .key(format!("shortcuts-{}", title.to_lowercase()))
        .w_full()
        .gap(6.0)
        .child(
            text(title)
                .key("shortcut-section-title")
                .font(kit.ty.text_xsmall_medium)
                .color(theme.text_muted),
        )
        .children(entries.iter().map(|(keys, action)| {
            row()
                .key(format!(
                    "shortcut-{}",
                    action.replace(' ', "-").to_lowercase()
                ))
                .w_full()
                .min_h(28.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(*keys)
                        .key("shortcut-keys")
                        .font(kit.ty.mono)
                        .color(theme.text)
                        .w(92.0)
                        .px(5.0)
                        .py(2.0)
                        .radius(4.0)
                        .fill(theme.raised),
                )
                .child(
                    text(*action)
                        .key("shortcut-action")
                        .font(kit.ty.ui)
                        .color(theme.text_secondary)
                        .grow(1.0)
                        .shrink(),
                )
        }))
}

fn shortcuts_dialog(theme: &Emc2Theme, kit: &Kit) -> El {
    let navigation = shortcut_section(
        "Navigation",
        &[
            ("j / Down", "Next message"),
            ("k / Up", "Previous message"),
            ("Enter", "Open message"),
            ("Escape", "Close or go back"),
        ],
        theme,
        kit,
    );
    let actions = shortcut_section(
        "Actions",
        &[
            ("e", "Archive"),
            ("c", "Compose"),
            ("r", "Reply"),
            ("s", "Snooze"),
        ],
        theme,
        kit,
    );
    let global = shortcut_section(
        "Global",
        &[
            ("/", "Search"),
            ("Ctrl+K / Cmd+K", "Commands"),
            ("Ctrl+Z / Cmd+Z", "Undo send"),
            ("?", "Shortcuts"),
        ],
        theme,
        kit,
    );
    let body = col().key("shortcuts-body").w_full().padding(14.0).child(
        row()
            .key("shortcuts-columns")
            .w_full()
            .items_start()
            .gap(18.0)
            .child(col().w_full().gap(16.0).child(navigation).child(actions))
            .child(col().w_full().gap(16.0).child(global)),
    );
    dialog_frame(
        "shortcuts-dialog",
        "Keyboard shortcuts",
        620.0,
        theme,
        kit,
        body,
    )
}

fn unsubscribe_destination(action: &Unsubscribe) -> String {
    match action {
        Unsubscribe::Post { url } | Unsubscribe::Link { url } => url.clone(),
        Unsubscribe::Mailto {
            address, subject, ..
        } => {
            if subject.is_empty() {
                format!("mailto:{address}")
            } else {
                format!("mailto:{address}?subject={subject}")
            }
        }
        Unsubscribe::Blocked { reason } => match reason {
            UnsubscribeBlockedReason::Headers => {
                "Blocked: unsafe or inconsistent unsubscribe headers".into()
            }
            UnsubscribeBlockedReason::Destination => {
                "Blocked: unsafe unsubscribe destination".into()
            }
        },
    }
}

fn unsubscribe_dialog(mail_id: &str, state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mail = state
        .messages
        .iter()
        .find(|mail| mail.id == mail_id)
        .cloned();
    let action = mail.as_ref().and_then(|mail| mail.unsubscribe.clone());
    let destination = action
        .as_ref()
        .map(unsubscribe_destination)
        .unwrap_or_else(|| "No unsubscribe destination is available".into());
    let can_confirm = matches!(
        action,
        Some(Unsubscribe::Post { .. })
            | Some(Unsubscribe::Link { .. })
            | Some(Unsubscribe::Mailto { .. })
    );
    let mail_id_owned = mail_id.to_string();
    let mut confirm = Button::new(match &action {
        Some(Unsubscribe::Mailto { .. }) => "Create draft",
        Some(Unsubscribe::Post { .. }) => "Confirm destination",
        Some(Unsubscribe::Link { .. }) => "Confirm destination",
        _ => "Confirm",
    })
    .variant(ButtonVariant::Submit)
    .control_size(ControlSize::Regular);
    if !can_confirm {
        confirm = confirm.state(State::Disabled);
    }
    let confirm = confirm
        .on_press(move |s: &mut AppState| confirm_unsubscribe(s, &mail_id_owned))
        .build(kit)
        .key("unsubscribe-confirm");

    let body = col()
        .key("unsubscribe-body")
        .w_full()
        .padding(14.0)
        .gap(12.0)
        .child(
            col()
                .key("unsubscribe-destination-box")
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .radius(RADIUS_CONTROL)
                .fill(theme.raised)
                .child(
                    text("Destination")
                        .key("unsubscribe-destination-label")
                        .font(kit.ty.text_xsmall_medium)
                        .color(theme.text_muted),
                )
                .child(
                    text(destination)
                        .key("unsubscribe-destination")
                        .font(kit.ty.mono)
                        .color(theme.text)
                        .wrap()
                        .w_full(),
                ),
        )
        .child(
            text("Sender-supplied destination is not authenticated. Review it exactly before continuing; uncertain outcomes are never retried automatically.")
                .key("unsubscribe-security-note")
                .font(kit.ty.ui)
                .color(theme.warning)
                .wrap()
                .w_full(),
        )
        .child(
            row()
                .key("unsubscribe-actions")
                .w_full()
                .justify_end()
                .center_y()
                .gap(6.0)
                .child(text_button("Cancel", "unsubscribe-cancel", kit, ButtonVariant::GhostMuted, close_dialog))
                .child(confirm),
        );
    dialog_frame(
        "unsubscribe-dialog",
        "Review unsubscribe",
        540.0,
        theme,
        kit,
        body,
    )
}

fn confirm_unsubscribe(s: &mut AppState, mail_id: &str) {
    let Some(mail) = s.messages.iter().find(|mail| mail.id == mail_id).cloned() else {
        close_dialog(s);
        return;
    };
    match mail.unsubscribe.clone() {
        Some(Unsubscribe::Mailto {
            address,
            subject,
            body,
        }) => {
            if s.compose.is_some() {
                s.save_current_draft();
            }
            let mut compose = ComposeState::new(mail.account_id.clone(), ComposeMode::New);
            compose.to.replace_text(address);
            compose.subject.replace_text(subject);
            compose.body.replace_text(body);
            compose.save_status = "Unsaved unsubscribe draft".into();
            s.compose = Some(compose);
        }
        Some(Unsubscribe::Post { .. }) | Some(Unsubscribe::Link { .. }) => {
            s.status_note = Some(
                "Unsubscribe destination confirmed; no automatic request or retry was started"
                    .into(),
            );
        }
        _ => {}
    }
    close_dialog(s);
}

fn menu_action(
    label: String,
    key: impl Into<String>,
    theme: &Emc2Theme,
    kit: &Kit,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .hit()
        .w_full()
        .min_h(34.0)
        .px(10.0)
        .center_y()
        .radius(RADIUS_CONTROL)
        .hover(theme.hover)
        .child(
            text(label)
                .key("menu-action-label")
                .font(kit.ty.ui)
                .color(theme.text),
        )
        .on_press(action)
}

fn reader_more_menu(mail_id: &str, state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mail = state
        .messages
        .iter()
        .find(|mail| mail.id == mail_id)
        .cloned();
    let unread = mail.as_ref().is_some_and(|mail| mail.unread);
    let pinned = mail.as_ref().and_then(|mail| mail.pinned).unwrap_or(false);
    let id = mail_id.to_string();
    let body = col()
        .key("reader-more-menu-body")
        .w_full()
        .padding(6.0)
        .gap(2.0)
        .child(menu_action(
            if unread {
                "Mark read".into()
            } else {
                "Mark unread".into()
            },
            "reader-menu-toggle-read",
            theme,
            kit,
            {
                let id = id.clone();
                move |s: &mut AppState| {
                    s.toggle_unread(&id);
                    close_dialog(s);
                }
            },
        ))
        .child(menu_action(
            if pinned { "Unpin".into() } else { "Pin".into() },
            "reader-menu-toggle-pin",
            theme,
            kit,
            {
                let id = id.clone();
                move |s: &mut AppState| {
                    s.toggle_pin(&id);
                    close_dialog(s);
                }
            },
        ))
        .child(menu_action(
            "Teach sorting".into(),
            "reader-menu-teach",
            theme,
            kit,
            {
                let id = id.clone();
                move |s: &mut AppState| s.open_teach_dialog(&id)
            },
        ))
        .child(menu_action(
            "Track as commitment".into(),
            "reader-menu-track",
            theme,
            kit,
            {
                let id = id.clone();
                move |s: &mut AppState| {
                    track_as_commitment(s, &id);
                    close_dialog(s);
                }
            },
        ))
        .child(menu_action(
            "Forward".into(),
            "reader-menu-forward",
            theme,
            kit,
            {
                let id = id.clone();
                move |s: &mut AppState| {
                    s.open_forward(&id);
                    close_dialog(s);
                }
            },
        ))
        .child(menu_action(
            "Move to Trash".into(),
            "reader-menu-trash",
            theme,
            kit,
            move |s: &mut AppState| {
                s.move_to_trash(&id);
                close_dialog(s);
            },
        ));
    dialog_frame("reader-more-menu", "Email actions", 300.0, theme, kit, body)
}

fn track_as_commitment(s: &mut AppState, mail_id: &str) {
    let Some(mail) = s.messages.iter().find(|mail| mail.id == mail_id).cloned() else {
        return;
    };
    let now = s.now_ms();
    let id = format!("local-commitment-{now}-{}", s.commitments.len() + 1);
    let text_value = if mail.subject.trim().is_empty() {
        format!("Follow up with {}", mail.sender)
    } else {
        mail.subject.clone()
    };
    let commitment = Commitment {
        id,
        account_id: mail.account_id.clone(),
        source_mail_id: mail.id.clone(),
        text: text_value.clone(),
        reason: "Tracked from email".into(),
        status: CommitmentStatus::NeedsWork,
        due_at: None,
        due_date: None,
        follow_up_at: None,
        evidence_mail_ids: vec![mail.id.clone()],
        project_id: s.selected_project_id.clone(),
        revision: 1,
        updated_at: now,
        history: vec![CommitmentChange {
            at: now,
            status: CommitmentStatus::NeedsWork,
            due_at: None,
            due_date: None,
            follow_up_at: None,
            reason: "Tracked from email".into(),
            text: text_value,
            evidence_mail_ids: vec![mail.id],
        }],
        source_unavailable: None,
    };
    s.commitments.push(commitment.clone());
    s.pending_commands
        .push(BackendCommand::SaveCommitment(commitment));
    s.status_note = Some("Email tracked as a commitment".into());
}

fn toast_stack(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let bottom_clearance = if state.compose.is_some() {
        FOOTER_HEIGHT + 18.0
    } else {
        16.0
    };
    el().key("toast-stack-overlay")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(
            col()
                .key("toast-stack")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .pl(16.0)
                .pb(bottom_clearance)
                .items_start()
                .justify_end()
                .gap(8.0)
                .children(
                    state
                        .toasts
                        .iter()
                        .map(|toast| toast_view(toast, theme, kit)),
                ),
        )
}

fn toast_view(toast: &crate::state::AppToast, theme: &Emc2Theme, kit: &Kit) -> El {
    let tone = match toast.kind {
        ToastKind::Info => theme.accent,
        ToastKind::Success => theme.success,
        ToastKind::Warning => theme.warning,
        ToastKind::Error => theme.danger,
    };
    let id = toast.id;
    let mut actions = row().key("toast-actions").center_y().gap(4.0);
    if toast.undo_action.is_some() {
        actions = actions.child(text_button(
            "Undo",
            format!("toast-undo-{id}"),
            kit,
            ButtonVariant::Ghost,
            move |s: &mut AppState| s.undo_toast(id),
        ));
    }
    actions = actions.child(text_button(
        "×",
        format!("toast-dismiss-{id}"),
        kit,
        ButtonVariant::GhostMuted,
        move |s: &mut AppState| s.toasts.retain(|toast| toast.id != id),
    ));

    row()
        .key(format!("toast-{id}"))
        .w(380.0)
        .max_w(380.0)
        .padding(10.0)
        .center_y()
        .gap(9.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .border(1.0, theme.control_border)
        .shadow(
            6.0,
            18.0,
            Color::BLACK.alpha(if theme.is_dark { 0.35 } else { 0.14 }),
        )
        .child(el().key("toast-tone").size(8.0, 8.0).radius(4.0).fill(tone))
        .child(
            text(toast.message.clone())
                .key("toast-message")
                .font(kit.ty.ui)
                .color(theme.text)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(actions)
}

pub fn view_overlays(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> Vec<El> {
    let mut overlays = Vec::new();
    if let Some(composer) = compose::view_composer_overlay(state, theme, kit) {
        overlays.push(composer);
    }
    if let Some(dialog) = &state.dialog {
        let element = match dialog {
            DialogKind::CommandPalette => command_palette(state, theme, kit),
            DialogKind::Snooze(mail_id) => snooze_dialog(mail_id, state, theme, kit),
            DialogKind::Teach => teach_dialog(state, theme, kit),
            DialogKind::ConnectAccount => connect_dialog(state, theme, kit),
            DialogKind::Shortcuts => shortcuts_dialog(theme, kit),
            DialogKind::UnsubscribeReview(mail_id) => {
                unsubscribe_dialog(mail_id, state, theme, kit)
            }
            DialogKind::ReaderMoreMenu(mail_id) => reader_more_menu(mail_id, state, theme, kit),
        };
        overlays.push(element);
    }
    if !state.toasts.is_empty() {
        overlays.push(toast_stack(state, theme, kit));
    }
    overlays
}

fn format_timestamp(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms)
        .single()
        .map(|time| time.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_else(|| "Unknown time".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Key, KeyEvent, Mods, Runtime, el};

    fn overlays_view(s: &AppState, _: &mut Cx<AppState>) -> El {
        let theme = Emc2Theme::resolve(&s.theme, false);
        let kit = theme.to_kit();
        rune_kit::root(el().key("base"), view_overlays(s, &theme, &kit))
    }

    fn runtime(state: AppState) -> Runtime<AppState> {
        let mut rt = Runtime::new(state, overlays_view, (1100.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    fn click<S: 'static>(rt: &mut Runtime<S>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    fn has_key(rt: &Runtime<AppState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|element| element.key.as_deref() == Some(key) && !element.exiting)
    }

    #[test]
    fn command_palette_renders_filters_and_executes_commands() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::CommandPalette);
        let mut rt = runtime(state);
        assert!(has_key(&rt, "command-palette"));
        assert!(has_key(&rt, "command-go-inbox"));

        rt.update(|state, _| state.command_palette_edit.replace_text("today"));
        rt.frame(0.0);
        assert!(has_key(&rt, "command-go-today"));
        assert!(!has_key(&rt, "command-go-inbox"));

        click(&mut rt, "command-go-today");
        rt.update(|state, _| {
            assert_eq!(state.route, NavRoute::Work(WorkView::Today));
            assert!(state.dialog.is_none());
        });
    }

    #[test]
    fn snooze_dialog_renders_cleanly() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.dialog = Some(DialogKind::Snooze(mail_id));
        let rt = runtime(state);
        assert!(has_key(&rt, "snooze-dialog"));
    }

    #[test]
    fn teach_dialog_renders_cleanly() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.open_teach_dialog(&mail_id);
        let rt = runtime(state);
        assert!(has_key(&rt, "teach-dialog"));
        assert!(has_key(&rt, "teach-save-rule"));
    }

    #[test]
    fn connect_dialog_renders_cleanly() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::ConnectAccount);
        let rt = runtime(state);
        assert!(has_key(&rt, "connect-dialog"));
        assert!(has_key(&rt, "connect-submit"));
    }

    #[test]
    fn shortcuts_dialog_renders_cleanly() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::Shortcuts);
        let rt = runtime(state);
        assert!(has_key(&rt, "shortcuts-dialog"));
    }

    #[test]
    fn toast_undo_button_restores_undo_send_draft() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("composer opens");
            compose.to.replace_text("maya.chen@example.org");
            compose.subject.replace_text("Toast undo subject");
            compose.body.replace_text("Toast undo body");
        }
        state.send_current_compose(None);
        let toast = state
            .toasts
            .last()
            .expect("send creates undo toast")
            .clone();
        let undo_key = format!("toast-undo-{}", toast.id);

        let mut rt = runtime(state);
        assert!(has_key(&rt, &undo_key));
        click(&mut rt, &undo_key);

        rt.update(|state, _| {
            let compose = state
                .compose
                .as_ref()
                .expect("undo restores composer draft");
            assert_eq!(compose.subject.text, "Toast undo subject");
            assert_eq!(compose.body.text, "Toast undo body");
            assert_eq!(compose.to.text, "maya.chen@example.org");
            assert!(
                state
                    .drafts
                    .iter()
                    .any(|draft| draft.subject == "Toast undo subject")
            );
        });
    }

    #[test]
    fn connect_button_queues_backend_command_and_waits_for_validation() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::ConnectAccount);
        state.connect_form.provider = Provider::Gmail;
        state
            .connect_form
            .email
            .replace_text("new.person@example.org");
        state.connect_form.name.replace_text("New Person");
        let account_count = state.accounts.len();
        let mut rt = runtime(state);

        click(&mut rt, "connect-submit");
        click(&mut rt, "connect-submit");
        rt.update(|state, _| {
            assert_eq!(state.accounts.len(), account_count);
            assert!(state.connect_form.pending);
            assert_eq!(state.dialog, Some(DialogKind::ConnectAccount));
            let connect_commands = state
                .pending_commands
                .iter()
                .filter(|command| {
                    matches!(
                        command,
                        BackendCommand::ConnectAccount { provider: Provider::Gmail, email, .. }
                            if email == "new.person@example.org"
                    )
                })
                .count();
            assert_eq!(connect_commands, 1);
        });
    }

    #[test]
    fn unsubscribe_mailto_confirmation_prepares_unsent_draft() {
        let mut state = AppState::demo();
        let mail_id = state.messages[0].id.clone();
        state.messages[0].unsubscribe = Some(Unsubscribe::Mailto {
            address: "unsubscribe@example.org".into(),
            subject: "Unsubscribe".into(),
            body: "Please unsubscribe me".into(),
        });
        state.dialog = Some(DialogKind::UnsubscribeReview(mail_id));
        let outbox_count = state.outbox.len();
        let mut rt = runtime(state);
        assert!(has_key(&rt, "unsubscribe-dialog"));

        click(&mut rt, "unsubscribe-confirm");
        rt.update(|state, _| {
            let compose = state.compose.as_ref().expect("mailto creates a draft");
            assert_eq!(compose.to.text, "unsubscribe@example.org");
            assert_eq!(compose.subject.text, "Unsubscribe");
            assert_eq!(compose.body.text, "Please unsubscribe me");
            assert_eq!(state.outbox.len(), outbox_count);
            assert!(
                !state
                    .pending_commands
                    .iter()
                    .any(|command| matches!(command, BackendCommand::SendMail { .. }))
            );
        });
    }

    #[test]
    fn command_palette_enter_executes_first_filtered_command() {
        let mut state = AppState::demo();
        state.dialog = Some(DialogKind::CommandPalette);
        state.command_palette_edit.replace_text("today");
        let mut rt = runtime(state);
        click(&mut rt, "command-palette-search");

        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(0.0);

        rt.update(|state, _| {
            assert_eq!(state.route, NavRoute::Work(WorkView::Today));
            assert!(state.dialog.is_none());
        });
    }
}
