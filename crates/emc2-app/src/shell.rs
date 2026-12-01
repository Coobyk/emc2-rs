use emc2_core::{
    Account, AgentProposalStatus, CommitmentStatus, Mail, MailDirection, provider_name,
};
use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row, text, text_input};
use rune_kit::{Kit, Loader};

use crate::icons;
use crate::state::{
    AppState, BackendCommand, DialogKind, MailView, NavRoute, SettingsSection, WorkView,
};
use crate::theme::{
    BackdropMode, Emc2Theme, FOOTER_HEIGHT, RADIUS_CONTROL, RADIUS_PANE, RADIUS_PRIMARY,
    SIDEBAR_WIDTH, TOOLBAR_HEIGHT,
};

pub fn view_sidebar(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let sidebar_fill = if theme.backdrop == BackdropMode::Off {
        theme.sidebar_bg
    } else {
        Color::TRANSPARENT
    };

    let compose_ink = contrast_text_on(theme.accent);
    let header = row()
        .key("sidebar-header")
        .w_full()
        .h(54.0)
        .px(16.0)
        .center_y()
        .child(icons::emc2_lockup(theme.is_dark, theme.accent, theme.text));

    let compose = row()
        .key("new-message-btn")
        .label("New message")
        .w_full()
        .h(38.0)
        .center()
        .gap(7.0)
        .radius(RADIUS_PRIMARY)
        .fill(theme.accent)
        .gradient(Color::WHITE.alpha(0.14), Color::BLACK.alpha(0.08))
        .border_gradient(
            1.0,
            Color::WHITE.alpha(if theme.is_dark { 0.18 } else { 0.28 }),
            Color::BLACK.alpha(if theme.is_dark { 0.20 } else { 0.10 }),
        )
        .shadow(
            1.0,
            4.0,
            Color::BLACK.alpha(if theme.is_dark { 0.28 } else { 0.14 }),
        )
        .hover_fill(theme.accent.alpha(0.92))
        .press_fill(theme.accent.alpha(0.82))
        .focusable(true)
        .child(icon(&icons::COMPOSE, 16.0).color(compose_ink))
        .child(
            text("New message")
                .font(type_style(kit, 13.5, 650.0, theme))
                .color(compose_ink),
        )
        .on_press(|s: &mut AppState| s.open_new_compose());

    let mut navigation = col().key("sidebar-nav-content").w_full().px(10.0).pb(10.0);

    navigation = navigation.child(section_heading("Workspace", theme, kit));
    for (key, glyph, label, route, count) in workspace_items(state) {
        navigation = navigation.child(nav_item(
            key,
            glyph,
            label,
            count,
            state.route == route,
            theme,
            kit,
            move |s| navigate_to(s, route),
        ));
    }

    navigation = navigation.child(section_heading("Mail", theme, kit));
    for (view, key, glyph, label, count) in mail_items(state) {
        let route = NavRoute::Mail(view);
        navigation = navigation.child(nav_item(
            key,
            glyph,
            label,
            count,
            state.route == route,
            theme,
            kit,
            move |s| navigate_to(s, route),
        ));
    }

    navigation = navigation.child(section_heading("Accounts", theme, kit));
    navigation = navigation.child(account_item(state, None, theme, kit));
    for (index, account) in state.accounts.iter().enumerate() {
        navigation = navigation.child(account_item(state, Some((index, account)), theme, kit));
    }
    navigation = navigation.child(
        row()
            .key("nav-connect-account")
            .label("Connect account")
            .w_full()
            .h(30.0)
            .px(8.0)
            .center_y()
            .gap(8.0)
            .radius(RADIUS_CONTROL)
            .hover_fill(theme.hover)
            .press_fill(theme.selected)
            .focusable(true)
            .child(icon(&icons::PLUS, 14.0).color(theme.text_muted))
            .child(
                text("Connect account")
                    .font(type_style(kit, 12.5, 500.0, theme))
                    .color(theme.text_secondary)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .on_press(|s: &mut AppState| s.dialog = Some(DialogKind::ConnectAccount)),
    );

    if !state.saved_views.is_empty() {
        navigation = navigation.child(section_heading("Saved views", theme, kit));
        for view in &state.saved_views {
            let id = view.id.clone();
            let name = state.display_text(&view.name, None);
            navigation = navigation.child(
                row()
                    .key(format!("nav-saved-view-{id}"))
                    .label(name.clone())
                    .w_full()
                    .h(30.0)
                    .px(8.0)
                    .center_y()
                    .gap(8.0)
                    .radius(RADIUS_CONTROL)
                    .hover_fill(theme.hover)
                    .press_fill(theme.selected)
                    .focusable(true)
                    .child(icon(&icons::FILTER, 14.0).color(theme.text_muted))
                    .child(
                        text(name)
                            .font(type_style(kit, 12.5, 500.0, theme))
                            .color(theme.text_secondary)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .on_press(move |s: &mut AppState| s.apply_saved_view(&id)),
            );
        }
    }

    let scroll = col()
        .key("sidebar-nav-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(navigation);

    col()
        .key("sidebar")
        .w(SIDEBAR_WIDTH)
        .h_full()
        .min_h(0.0)
        .fill(sidebar_fill)
        .child(header)
        .child(col().w_full().px(12.0).pb(10.0).child(compose))
        .child(scroll)
        .child(sidebar_footer(state, theme, kit))
}

pub fn view_toolbar(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut left = row()
        .key("toolbar-left")
        .h_full()
        .center_y()
        .gap(8.0)
        .min_w(0.0)
        .child(shell_icon_button(
            "sidebar-toggle",
            &icons::SIDEBAR_TOGGLE,
            if state.sidebar_open {
                "Hide sidebar"
            } else {
                "Show sidebar"
            },
            false,
            theme,
            |s| s.sidebar_open = !s.sidebar_open,
        ))
        .child(
            text(view_title(state.route))
                .font(type_style(kit, 15.0, 600.0, theme))
                .color(theme.text)
                .single_line()
                .truncate(),
        );

    if let Some(account_id) = state.account_filter.as_deref()
        && let Some((index, account)) = state
            .accounts
            .iter()
            .enumerate()
            .find(|(_, account)| account.id == account_id)
    {
        left = left.child(
            row()
                .key("toolbar-account-chip")
                .label(format!(
                    "Account scope: {}",
                    account_label(state, index, account)
                ))
                .h(24.0)
                .px(8.0)
                .center_y()
                .gap(6.0)
                .radius(12.0)
                .fill(theme.raised)
                .border(1.0, theme.line_subtle)
                .child(account_dot(theme.account_dot(index)))
                .child(
                    text(account_label(state, index, account))
                        .font(type_style(kit, 11.5, 550.0, theme))
                        .color(theme.text_secondary)
                        .max_w(132.0)
                        .truncate(),
                ),
        );
    }

    let input_style = type_style(kit, 13.0, 400.0, theme);
    let input = text_input(&state.search_edit, input_style)
        .key("toolbar-search")
        .label("Search")
        .placeholder("Search", theme.text_faint)
        .placeholder_font(input_style)
        .caret(theme.accent, theme.accent.alpha(0.22))
        .color(theme.text)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .on_edit(|s: &mut AppState| &mut s.search_edit);

    let mut search = row()
        .key("toolbar-search-box")
        .h(34.0)
        .grow(1.0)
        .max_w(460.0)
        .min_w(0.0)
        .center_y()
        .gap(7.0)
        .pl(10.0)
        .pr(6.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .border(1.0, theme.control_border)
        .child(icon(&icons::SEARCH, 14.0).color(theme.text_muted))
        .child(input);

    if state.search_edit.text.is_empty() {
        search = search
            .child(hint_pill("/", theme, kit))
            .child(hint_pill("Ctrl+K", theme, kit));
    } else {
        search = search.child(
            el().key("toolbar-search-clear")
                .label("Clear search")
                .size(22.0, 22.0)
                .center()
                .radius(11.0)
                .hover_fill(theme.hover)
                .press_fill(theme.selected)
                .focusable(true)
                .child(icon(&icons::CLOSE, 12.0).color(theme.text_muted))
                .on_press(|s: &mut AppState| {
                    s.search_edit.replace_text("");
                    s.search_edit.focused = true;
                }),
        );
    }

    let center = row()
        .key("toolbar-center")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .center_y()
        .justify_center()
        .gap(6.0)
        .child(search)
        .child(shell_icon_button(
            "toolbar-commands",
            &icons::COMMANDS,
            "Commands",
            false,
            theme,
            |s| s.dialog = Some(DialogKind::CommandPalette),
        ));

    let images_on = state.effective_show_images();
    let right = row()
        .key("toolbar-right")
        .h_full()
        .center_y()
        .gap(4.0)
        .child(shell_icon_button(
            "toolbar-images",
            if images_on {
                &icons::IMAGES
            } else {
                &icons::IMAGES_OFF
            },
            if images_on {
                "Hide remote images"
            } else {
                "Show remote images"
            },
            !images_on,
            theme,
            |s| s.toggle_remote_images(),
        ))
        .child(shell_icon_button(
            "toolbar-privacy",
            if state.privacy_mode {
                &icons::PRIVACY_OFF
            } else {
                &icons::PRIVACY
            },
            if state.privacy_mode {
                "Show personal information"
            } else {
                "Hide personal information"
            },
            state.privacy_mode,
            theme,
            |s| s.toggle_privacy_mode(),
        ))
        .child(shell_icon_button(
            "toolbar-sync",
            &icons::SYNC,
            "Sync now",
            state.syncing,
            theme,
            request_sync,
        ))
        .child(shell_icon_button(
            "toolbar-shortcuts",
            &icons::KEYBOARD,
            "Keyboard shortcuts",
            false,
            theme,
            |s| s.dialog = Some(DialogKind::Shortcuts),
        ));

    row()
        .key("toolbar")
        .w_full()
        .h(TOOLBAR_HEIGHT)
        .fill(theme.bg)
        .px(10.0)
        .center_y()
        .gap(10.0)
        .child(left)
        .child(center)
        .child(right)
}

pub fn wrap_viewport(content: El, theme: &Emc2Theme, sidebar_open: bool, window_width: f32) -> El {
    let flush = window_width < 760.0;
    let inset = if flush { 0.0 } else { 8.0 };
    let left_inset = if flush || sidebar_open { 0.0 } else { 8.0 };
    let radius = if flush { 0.0 } else { RADIUS_PANE };

    el().key("viewport-frame")
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(theme.bg)
        .pl(left_inset)
        .pr(inset)
        .pb(inset)
        .child(
            el().key("working-viewport")
                .w_full()
                .h_full()
                .min_w(0.0)
                .min_h(0.0)
                .radius(radius)
                .fill(theme.surface)
                .border(1.0, theme.line)
                .clip_rounded(radius)
                .child(content.w_full().h_full().min_w(0.0).min_h(0.0)),
        )
}

fn type_style(kit: &Kit, size: f32, weight: f32, theme: &Emc2Theme) -> TextStyle {
    let mut style = kit.ty.ui;
    style.size = size * theme.font_scale;
    style.weight = weight;
    style.line_height = 0.0;
    style
}

fn contrast_ratio(first: Color, second: Color) -> f32 {
    let bright = first.luminance().max(second.luminance());
    let dark = first.luminance().min(second.luminance());
    (bright + 0.05) / (dark + 0.05)
}

fn contrast_text_on(fill: Color) -> Color {
    if contrast_ratio(Color::BLACK, fill) >= contrast_ratio(Color::WHITE, fill) {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

fn section_heading(label: &'static str, theme: &Emc2Theme, kit: &Kit) -> El {
    text(label)
        .font(type_style(kit, 11.0, 650.0, theme))
        .color(theme.text_faint)
        .px(8.0)
        .pt(14.0)
        .pb(5.0)
        .single_line()
}

fn navigate_to(state: &mut AppState, route: NavRoute) {
    state.route = route;
    state.close_reader();
    state.selected_mail_ids.clear();
    state.cursor_mail_id = None;
}

fn workspace_items(
    state: &AppState,
) -> [(
    &'static str,
    &'static rune::Icon,
    &'static str,
    NavRoute,
    usize,
); 5] {
    let open_commitments = state
        .commitments
        .iter()
        .filter(|commitment| {
            matches!(
                commitment.status,
                CommitmentStatus::NeedsReply
                    | CommitmentStatus::NeedsWork
                    | CommitmentStatus::Waiting
            )
        })
        .count();
    let pending_proposals = state
        .proposals
        .iter()
        .filter(|proposal| proposal.status == AgentProposalStatus::Pending)
        .count();
    [
        (
            "nav-today",
            &icons::TODAY,
            "Today",
            NavRoute::Work(WorkView::Today),
            open_commitments,
        ),
        (
            "nav-projects",
            &icons::PROJECTS,
            "Projects",
            NavRoute::Work(WorkView::Projects),
            0,
        ),
        (
            "nav-calendar",
            &icons::CALENDAR,
            "Calendar",
            NavRoute::Work(WorkView::Calendar),
            0,
        ),
        (
            "nav-agent-review",
            &icons::AGENT,
            "Agent review",
            NavRoute::Work(WorkView::AgentReview),
            pending_proposals,
        ),
        (
            "nav-contacts",
            &icons::CONTACTS,
            "Contacts",
            NavRoute::Work(WorkView::Contacts),
            0,
        ),
    ]
}

fn mail_items(
    state: &AppState,
) -> [(
    MailView,
    &'static str,
    &'static rune::Icon,
    &'static str,
    usize,
); 9] {
    [
        (
            MailView::Inbox,
            "nav-inbox",
            &icons::INBOX,
            "Inbox",
            inbox_unread_count(state),
        ),
        (MailView::Sent, "nav-sent", &icons::SENT, "Sent", 0),
        (
            MailView::Drafts,
            "nav-drafts",
            &icons::DRAFTS,
            "Drafts",
            state.mail_view_count(MailView::Drafts),
        ),
        (
            MailView::Scheduled,
            "nav-scheduled",
            &icons::SCHEDULED,
            "Scheduled",
            state.mail_view_count(MailView::Scheduled),
        ),
        (
            MailView::Snoozed,
            "nav-snoozed",
            &icons::SNOOZED,
            "Snoozed",
            state.mail_view_count(MailView::Snoozed),
        ),
        (
            MailView::Handled,
            "nav-handled",
            &icons::HANDLED,
            "Handled",
            state.mail_view_count(MailView::Handled),
        ),
        (
            MailView::Archive,
            "nav-archive",
            &icons::ARCHIVE,
            "Archive",
            0,
        ),
        (
            MailView::AllCached,
            "nav-all-cached",
            &icons::ALL_MAIL,
            "All cached",
            0,
        ),
        (MailView::Trash, "nav-trash", &icons::TRASH, "Trash", 0),
    ]
}

#[allow(clippy::too_many_arguments)]
fn nav_item(
    key: &'static str,
    glyph: &'static rune::Icon,
    label: &'static str,
    count: usize,
    selected: bool,
    theme: &Emc2Theme,
    kit: &Kit,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let ink = if selected {
        theme.accent
    } else {
        theme.text_secondary
    };
    let icon_ink = if selected {
        theme.accent
    } else {
        theme.text_muted
    };
    let mut item = row()
        .key(key)
        .label(label)
        .w_full()
        .h(30.0)
        .px(8.0)
        .center_y()
        .gap(8.0)
        .radius(RADIUS_CONTROL)
        .hover_fill(if selected {
            theme.selected_soft
        } else {
            theme.hover
        })
        .press_fill(theme.selected)
        .focusable(true)
        .child(icon(glyph, 15.0).color(icon_ink))
        .child(
            text(label)
                .font(type_style(
                    kit,
                    12.5,
                    if selected { 600.0 } else { 500.0 },
                    theme,
                ))
                .color(ink)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if selected {
        item = item.fill(theme.selected_soft);
    }
    if count > 0 {
        item = item.child(count_badge(count, selected, theme, kit));
    }
    item.on_press(on_press)
}

fn count_badge(count: usize, selected: bool, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut style = type_style(kit, 10.5, 650.0, theme);
    style.features = "'tnum' 1";
    el().h(18.0)
        .min_w(if count > 99 { 28.0 } else { 22.0 })
        .px(5.0)
        .center()
        .radius(9.0)
        .fill(if selected {
            theme.accent_soft
        } else {
            theme.raised
        })
        .child(
            text(count.to_string())
                .font(style)
                .color(if selected {
                    theme.accent
                } else {
                    theme.text_secondary
                })
                .single_line(),
        )
        .a11y_hidden()
}

fn account_item(
    state: &AppState,
    account: Option<(usize, &Account)>,
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    let (key, label, dot, account_id, unread) = if let Some((index, account)) = account {
        (
            format!("nav-account-{}", account.id),
            account_label(state, index, account),
            theme.account_dot(index),
            Some(account.id.clone()),
            state.account_unread_count(&account.id),
        )
    } else {
        (
            "nav-account-all".to_string(),
            "All accounts".to_string(),
            theme.text_faint,
            None,
            state
                .accounts
                .iter()
                .map(|account| state.account_unread_count(&account.id))
                .sum(),
        )
    };
    let selected = state.account_filter == account_id;
    let mail_active = matches!(state.route, NavRoute::Mail(_));
    let ticked = selected && mail_active;
    let filled = selected && !mail_active;
    let ink = if selected {
        theme.accent
    } else {
        theme.text_secondary
    };
    let icon_ink = if selected {
        theme.accent
    } else {
        theme.text_muted
    };

    let mut item = row()
        .key(key)
        .label(label.clone())
        .w_full()
        .h(30.0)
        .px(8.0)
        .center_y()
        .gap(8.0)
        .radius(RADIUS_CONTROL)
        .hover_fill(if filled {
            theme.selected_soft
        } else {
            theme.hover
        })
        .press_fill(theme.selected)
        .focusable(true)
        .child(if account.is_some() {
            account_dot(dot)
        } else {
            icon(&icons::INBOX, 13.0).color(icon_ink)
        })
        .child(
            text(label)
                .font(type_style(
                    kit,
                    12.5,
                    if selected { 600.0 } else { 500.0 },
                    theme,
                ))
                .color(ink)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if ticked {
        item = item.border_sides([0.0, 0.0, 0.0, 2.0], theme.accent);
    }
    if filled {
        item = item.fill(theme.selected_soft);
    }
    if unread > 0 {
        item = item.child(count_badge(unread, selected, theme, kit));
    }
    item.on_press(move |s: &mut AppState| {
        s.account_filter = account_id.clone();
        s.close_reader();
        s.selected_mail_ids.clear();
        s.cursor_mail_id = None;
    })
}

fn account_dot(color: Color) -> El {
    el().size(8.0, 8.0).radius(4.0).fill(color).a11y_hidden()
}

fn account_label(state: &AppState, index: usize, account: &Account) -> String {
    if state.privacy_mode {
        return format!(
            "Account {} · {}",
            index + 1,
            provider_name(account.provider)
        );
    }
    let base = account
        .name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(account.email.as_str());
    let duplicate = state
        .accounts
        .iter()
        .filter(|other| {
            other
                .name
                .as_deref()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(other.email.as_str())
                == base
        })
        .count()
        > 1;
    let label = if duplicate {
        format!("{base} {}", index + 1)
    } else {
        base.to_string()
    };
    state.display_text(&label, None)
}

fn sidebar_footer(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let attention = state
        .accounts
        .iter()
        .filter(|account| account.error.is_some() || account.sync_failure.is_some())
        .count();
    let sync_label = if state.syncing {
        "Syncing".to_string()
    } else if attention == 1 {
        "Needs attention".to_string()
    } else if attention > 1 {
        format!("{attention} need attention")
    } else if state.last_sync.is_some() {
        "Synced".to_string()
    } else {
        "Sync".to_string()
    };

    let sync_icon: El = if state.syncing {
        Loader::new().size(14.0).color(theme.text_muted).build(kit)
    } else {
        icon(&icons::SYNC, 14.0).color(if attention > 0 {
            theme.danger
        } else {
            theme.text_muted
        })
    };

    let mut sync_button = row()
        .key("sidebar-sync")
        .label("Sync")
        .h(30.0)
        .max_w(146.0)
        .px(7.0)
        .center_y()
        .gap(6.0)
        .radius(RADIUS_CONTROL)
        .hover_fill(theme.hover)
        .press_fill(theme.selected)
        .focusable(true)
        .child(sync_icon)
        .child(
            text(sync_label)
                .font(type_style(kit, 11.5, 500.0, theme))
                .color(if attention > 0 {
                    theme.danger
                } else {
                    theme.text_secondary
                })
                .min_w(0.0)
                .truncate(),
        );
    if attention > 0 {
        sync_button = sync_button.child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(theme.danger)
                .a11y_hidden(),
        );
    }
    sync_button = sync_button.on_press(request_sync);

    row()
        .key("sidebar-footer")
        .w_full()
        .h(FOOTER_HEIGHT)
        .px(8.0)
        .center_y()
        .justify_between()
        .border_sides([1.0, 0.0, 0.0, 0.0], theme.line)
        .child(sync_button)
        .child(
            el().key("sidebar-settings")
                .label("Settings")
                .size(30.0, 30.0)
                .center()
                .radius(RADIUS_CONTROL)
                .hover_fill(theme.hover)
                .press_fill(theme.selected)
                .focusable(true)
                .child(icon(&icons::SETTINGS, 15.0).color(theme.text_muted))
                .on_press(|s: &mut AppState| {
                    s.route = NavRoute::Settings(SettingsSection::Appearance);
                }),
        )
}

fn shell_icon_button(
    key: &'static str,
    glyph: &'static rune::Icon,
    label: &'static str,
    active: bool,
    theme: &Emc2Theme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let mut button = el()
        .key(key)
        .label(label)
        .size(32.0, 32.0)
        .center()
        .radius(RADIUS_CONTROL)
        .hover_fill(if active {
            theme.accent_soft
        } else {
            theme.hover
        })
        .press_fill(theme.selected)
        .focusable(true)
        .child(icon(glyph, 15.0).color(if active {
            theme.accent
        } else {
            theme.text_secondary
        }));
    if active {
        button = button.fill(theme.accent_soft);
    }
    button.on_press(on_press)
}

fn hint_pill(label: &'static str, theme: &Emc2Theme, kit: &Kit) -> El {
    el().h(20.0)
        .px(5.0)
        .center()
        .radius(5.0)
        .fill(theme.surface)
        .border(1.0, theme.line_subtle)
        .child(
            text(label)
                .font(type_style(kit, 10.0, 600.0, theme))
                .color(theme.text_faint)
                .single_line(),
        )
        .a11y_hidden()
}

fn request_sync(state: &mut AppState) {
    if !state
        .pending_commands
        .iter()
        .any(|command| matches!(command, BackendCommand::SyncAll))
    {
        state.pending_commands.push(BackendCommand::SyncAll);
    }
    state.syncing = true;
    state.status_note = Some("Syncing…".into());
}

fn view_title(route: NavRoute) -> &'static str {
    match route {
        NavRoute::Work(WorkView::Today) => "Today",
        NavRoute::Work(WorkView::Projects) => "Projects",
        NavRoute::Work(WorkView::Calendar) => "Calendar",
        NavRoute::Work(WorkView::AgentReview) => "Agent review",
        NavRoute::Work(WorkView::Contacts) => "Contacts",
        NavRoute::Mail(MailView::Inbox) => "Inbox",
        NavRoute::Mail(MailView::Sent) => "Sent",
        NavRoute::Mail(MailView::Drafts) => "Drafts",
        NavRoute::Mail(MailView::Scheduled) => "Scheduled",
        NavRoute::Mail(MailView::Snoozed) => "Snoozed",
        NavRoute::Mail(MailView::Handled) => "Handled",
        NavRoute::Mail(MailView::Archive) => "Archive",
        NavRoute::Mail(MailView::AllCached) => "All cached",
        NavRoute::Mail(MailView::Trash) => "Trash",
        NavRoute::Settings(_) => "Settings",
    }
}

fn inbox_unread_count(state: &AppState) -> usize {
    let now = state.now_ms();
    state
        .messages
        .iter()
        .filter(|mail| {
            state
                .account_filter
                .as_ref()
                .is_none_or(|account| *account == mail.account_id)
        })
        .filter(|mail| inbox_like(mail, now))
        .filter(|mail| mail.unread)
        .count()
}

fn inbox_like(mail: &Mail, now: i64) -> bool {
    !mail_is_trash(mail)
        && !mail.archived
        && mail.snoozed_until.is_none_or(|until| until <= now)
        && mail.handled.is_none()
        && mail.direction != Some(MailDirection::Sent)
}

fn mail_is_trash(mail: &Mail) -> bool {
    mail.mailbox
        .as_ref()
        .is_some_and(|mailbox| mailbox.path.eq_ignore_ascii_case("trash"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::accesskit::Action;
    use rune::{Cx, Env, Runtime};
    use serde_json::Value;

    fn shell_theme() -> Emc2Theme {
        Emc2Theme::resolve(&crate::theme::ThemeConfig::default(), false)
    }

    fn sidebar_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = shell_theme();
        let kit = Kit::neutral(false);
        view_sidebar(state, &theme, &kit)
    }

    fn toolbar_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = shell_theme();
        let kit = Kit::neutral(false);
        view_toolbar(state, &theme, &kit)
    }

    fn wide_viewport_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let _ = state;
        wrap_viewport(
            el().key("viewport-content").fill(Color::WHITE),
            &shell_theme(),
            false,
            1000.0,
        )
    }

    fn narrow_viewport_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let _ = state;
        wrap_viewport(
            el().key("viewport-content").fill(Color::WHITE),
            &shell_theme(),
            true,
            700.0,
        )
    }

    fn mount(view: fn(&AppState, &mut Cx<AppState>) -> El, size: (f32, f32)) -> Runtime<AppState> {
        let mut rt = Runtime::new(AppState::demo(), view, size, Env::new(false, 1.0));
        settle(&mut rt);
        rt
    }

    fn settle(rt: &mut Runtime<AppState>) {
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
    }

    fn find_node<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
        if value["key"] == key {
            return Some(value);
        }
        value["children"]
            .as_array()?
            .iter()
            .find_map(|child| find_node(child, key))
    }

    fn assert_node(tree: &Value, key: &str) {
        assert!(
            find_node(tree, key).is_some(),
            "missing node {key}: {}",
            serde_json::to_string_pretty(tree).unwrap_or_default()
        );
    }

    fn collect_keys<'a>(value: &'a Value, keys: &mut Vec<&'a str>) {
        if let Some(key) = value["key"].as_str() {
            keys.push(key);
        }
        for child in value["children"].as_array().into_iter().flatten() {
            collect_keys(child, keys);
        }
    }

    #[test]
    fn sidebar_renders_sections_and_interactive_navigation() {
        let mut rt = mount(sidebar_view, (SIDEBAR_WIDTH, 720.0));
        let tree = rt.accessibility_json();
        for key in [
            "sidebar",
            "new-message-btn",
            "sidebar-nav-scroll",
            "nav-today",
            "nav-projects",
            "nav-calendar",
            "nav-agent-review",
            "nav-contacts",
            "nav-inbox",
            "nav-sent",
            "nav-drafts",
            "nav-scheduled",
            "nav-snoozed",
            "nav-handled",
            "nav-archive",
            "nav-all-cached",
            "nav-trash",
            "nav-account-all",
            "nav-connect-account",
            "sidebar-sync",
            "sidebar-settings",
        ] {
            assert_node(&tree, key);
        }
        let mut keys = Vec::new();
        collect_keys(&tree, &mut keys);
        let expected_order = [
            "nav-today",
            "nav-projects",
            "nav-calendar",
            "nav-agent-review",
            "nav-contacts",
            "nav-inbox",
            "nav-sent",
            "nav-drafts",
            "nav-scheduled",
            "nav-snoozed",
            "nav-handled",
            "nav-archive",
            "nav-all-cached",
            "nav-trash",
            "nav-account-all",
        ];
        let positions: Vec<usize> = expected_order
            .iter()
            .map(|key| {
                keys.iter()
                    .position(|found| found == key)
                    .unwrap_or_else(|| panic!("missing ordered key {key}"))
            })
            .collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] < pair[1]),
            "sidebar navigation order changed: {keys:?}"
        );
        assert!(rt.accessibility_action("new-message-btn", Action::Click, None));
        settle(&mut rt);
        assert!(rt.state.compose.is_some());

        assert!(rt.accessibility_action("nav-today", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.route, NavRoute::Work(WorkView::Today));
        assert!(rt.accessibility_action("nav-inbox", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.route, NavRoute::Mail(MailView::Inbox));
    }

    #[test]
    fn sidebar_account_rows_render_for_connected_accounts() {
        let mut rt = mount(sidebar_view, (SIDEBAR_WIDTH, 720.0));
        let Some(account_id) = rt.state.accounts.first().map(|account| account.id.clone()) else {
            panic!("demo state has accounts");
        };
        rt.state.account_filter = Some(account_id);
        rt.frame(0.0);
        let tree = rt.accessibility_json();
        assert_node(&tree, "nav-account-all");
        assert!(rt.state.accounts.first().is_some_and(|account| {
            find_node(&tree, &format!("nav-account-{}", account.id)).is_some()
        }));
    }

    #[test]
    fn toolbar_renders_search_and_interactive_controls() {
        let mut rt = mount(toolbar_view, (1100.0, TOOLBAR_HEIGHT));
        let tree = rt.accessibility_json();
        for key in [
            "sidebar-toggle",
            "toolbar-search",
            "toolbar-commands",
            "toolbar-images",
            "toolbar-privacy",
            "toolbar-sync",
            "toolbar-shortcuts",
        ] {
            assert_node(&tree, key);
        }
        let search = find_node(&tree, "toolbar-search").expect("search node");
        assert_eq!(search["role"], "text-input");

        let initial_sidebar = rt.state.sidebar_open;
        assert!(rt.accessibility_action("sidebar-toggle", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.sidebar_open, !initial_sidebar);

        let initial_privacy = rt.state.privacy_mode;
        assert!(rt.accessibility_action("toolbar-privacy", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.privacy_mode, !initial_privacy);

        let initial_images = rt.state.effective_show_images();
        assert!(rt.accessibility_action("toolbar-images", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.effective_show_images(), !initial_images);

        assert!(rt.accessibility_action("toolbar-commands", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.dialog, Some(DialogKind::CommandPalette));
    }

    #[test]
    fn wide_viewport_is_inset_and_rounded() {
        let rt = mount(wide_viewport_view, (1000.0, 700.0));
        let tree = rt.accessibility_json();
        assert_node(&tree, "viewport-frame");
        assert_node(&tree, "working-viewport");
        let frame = rt.presented("viewport-frame").expect("viewport frame").0;
        let viewport = rt
            .presented("working-viewport")
            .expect("working viewport")
            .0;
        assert_eq!(frame, [0.0, 0.0, 1000.0, 700.0]);
        assert_eq!(viewport, [8.0, 0.0, 984.0, 692.0]);
    }

    #[test]
    fn narrow_viewport_is_flush_and_square() {
        let rt = mount(narrow_viewport_view, (700.0, 500.0));
        let tree = rt.accessibility_json();
        assert_node(&tree, "viewport-frame");
        assert_node(&tree, "working-viewport");
        let viewport = rt
            .presented("working-viewport")
            .expect("working viewport")
            .0;
        assert_eq!(viewport, [0.0, 0.0, 700.0, 500.0]);
    }
}
