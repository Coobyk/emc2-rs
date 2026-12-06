use emc2_core::{Account, provider_name};
use rune::{
    Align, Anim, Color, Curve, Easing, El, ScrollSpec, Side, TextStyle, Transition, Tx, col, el,
    icon, row, text, text_input,
};
use rune_kit::{Kit, Loader, Placement, Select, SelectAppearance};

use crate::icons;
use crate::state::{
    AppState, BackendCommand, DialogKind, FrameInset, MailView, NavRoute, SettingsSection,
    WindowControlStyle, WorkView,
};
use crate::theme::{
    BackdropMode, Emc2Theme, RADIUS_CONTROL, RADIUS_PANE, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, hex,
};

pub fn view_sidebar(state: &AppState, theme: &Emc2Theme, kit: &Kit, maximized: bool) -> El {
    let sidebar_fill = if theme.backdrop == BackdropMode::Off {
        theme.sidebar_bg
    } else {
        Color::TRANSPARENT
    };

    let compose_ink = theme.primary_ink;
    let mut header = row()
        .key("sidebar-header")
        .w_full()
        .h(TOOLBAR_HEIGHT)
        .pl(20.0)
        .pr(12.0)
        .center_y()
        .gap(6.0)
        .window_drag();
    if !state.window_controls_right {
        header = header.child(custom_window_controls(state, theme, false, maximized));
    }
    header = header.child(icons::emc2_lockup(theme.is_dark, theme.accent, theme.text));

    let compose = row()
        .key("new-message-btn")
        .label("New message")
        .w_full()
        .min_h(38.0)
        .px(12.0)
        .py(8.0)
        .center_y()
        .gap(10.0)
        .corners([3.0, 10.0, 3.0, 10.0])
        .fill(theme.primary_fill)
        .hover_fill(theme.accent.alpha(0.88))
        .press_fill(theme.accent.alpha(0.76))
        .focusable(true)
        .child(icon(&icons::COMPOSE, 16.0).color(compose_ink))
        .child(
            text("New message")
                .font(type_style(kit, 13.0, 500.0, theme))
                .color(compose_ink),
        )
        .on_press(|s: &mut AppState| s.open_new_compose());

    let compose_group = el().key("sidebar-primary").w_full().pb(6.0).child(compose);
    let mut navigation = col()
        .key("sidebar-nav-content")
        .w_full()
        .px(12.0)
        .pt(6.0)
        .pb(16.0)
        .child(compose_group);

    let mut workspace_rows = Vec::new();
    if !state.sidebar_folded.contains("workspace") {
        for (key, glyph, label, route, count) in workspace_items(state) {
            workspace_rows.push(nav_item(
                key,
                glyph,
                label,
                count,
                false,
                !state.settings_modal && state.route == route,
                theme,
                kit,
                move |s| navigate_to(s, route),
            ));
        }
    }
    navigation = navigation.child(sidebar_group(
        "workspace",
        "Workspace",
        state,
        theme,
        kit,
        workspace_rows,
    ));

    let mut mail_rows = Vec::new();
    if !state.sidebar_folded.contains("mail") {
        for (view, key, glyph, label, count) in mail_items(state) {
            let route = NavRoute::Mail(view);
            mail_rows.push(nav_item(
                key,
                glyph,
                label,
                count,
                view == MailView::Drafts,
                !state.settings_modal && state.route == route,
                theme,
                kit,
                move |s| navigate_to(s, route),
            ));
        }
    }
    navigation = navigation.child(sidebar_group("mail", "Mail", state, theme, kit, mail_rows));

    let mut account_rows = Vec::new();
    if !state.sidebar_folded.contains("accounts") {
        if !state.accounts.is_empty() {
            account_rows.push(account_item(state, None, theme, kit));
        }
        for (index, account) in state.accounts.iter().enumerate() {
            account_rows.push(account_entry(state, index, account, theme, kit));
        }
        account_rows.push(
            row()
                .key("nav-connect-account")
                .label("Add account")
                .w_full()
                .min_h(30.0 * theme.font_scale)
                .px(10.0)
                .center_y()
                .gap(10.0)
                .radius(RADIUS_CONTROL)
                .hover_fill(theme.hover)
                .press_fill(theme.selected)
                .focusable(true)
                .child(icon(&icons::PLUS, 16.0 * theme.font_scale).color(theme.text_muted))
                .child(
                    text("Add account")
                        .font(type_style(kit, 13.0, 400.0, theme))
                        .color(theme.text_secondary)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .on_press(|s: &mut AppState| {
                    s.dialog = Some(DialogKind::ConnectAccount);
                    s.mobile_sidebar_open = false;
                }),
        );
    }
    navigation = navigation.child(sidebar_group(
        "accounts",
        "Accounts",
        state,
        theme,
        kit,
        account_rows,
    ));

    if !state.saved_views.is_empty() {
        let mut saved_rows = Vec::new();
        if !state.sidebar_folded.contains("saved-views") {
            for view in &state.saved_views {
                let id = view.id.clone();
                let name = state.display_text(&view.name, None);
                saved_rows.push(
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
                        .on_press(move |s: &mut AppState| {
                            s.apply_saved_view(&id);
                            s.mobile_sidebar_open = false;
                        }),
                );
            }
        }
        navigation = navigation.child(sidebar_group(
            "saved-views",
            "Saved views",
            state,
            theme,
            kit,
            saved_rows,
        ));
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
        .child(scroll)
        .child(sidebar_footer(state, theme, kit))
}

fn window_control_dot(
    key: &'static str,
    label: &'static str,
    color: Color,
    inactive_color: Color,
    inactive: bool,
    action: impl Fn(&mut rune::Tx) + 'static,
) -> El {
    el().key(key)
        .label(label)
        .size(12.0, 12.0)
        .radius(6.0)
        .fill(if inactive { inactive_color } else { color })
        .border(0.5, Color::BLACK.alpha(0.18))
        .focusable(true)
        .on_press_tx(move |_: &mut AppState, tx: &mut rune::Tx| action(tx))
}

fn custom_window_controls(state: &AppState, theme: &Emc2Theme, right: bool, maximized: bool) -> El {
    if cfg!(target_os = "macos") || state.window_controls != WindowControlStyle::Mac {
        return col().key(if right {
            "custom-window-controls-right-hidden"
        } else {
            "custom-window-controls-left-hidden"
        });
    }
    let inactive = !state.window_focused;
    let close = window_control_dot(
        if right {
            "window-close-right"
        } else {
            "window-close"
        },
        "Close window",
        hex("#ff5f57"),
        theme.lights_off,
        inactive,
        |tx| tx.close_window(),
    );
    let minimize = window_control_dot(
        if right {
            "window-minimize-right"
        } else {
            "window-minimize"
        },
        "Minimize window",
        hex("#febc2e"),
        theme.lights_off,
        inactive,
        |tx| tx.minimize(),
    );
    let maximize = window_control_dot(
        if right {
            "window-maximize-right"
        } else {
            "window-maximize"
        },
        if maximized {
            "Restore window"
        } else {
            "Maximize window"
        },
        hex("#28c840"),
        theme.lights_off,
        inactive,
        |tx| tx.toggle_maximized(),
    );
    let controls = if right {
        row().child(maximize).child(minimize).child(close)
    } else {
        row().child(close).child(minimize).child(maximize)
    };
    controls
        .key(if right {
            "custom-window-controls-right"
        } else {
            "custom-window-controls-left"
        })
        .center_y()
        .gap(8.0)
        .pr(if right { 0.0 } else { 4.0 })
        .pl(if right { 12.0 } else { 0.0 })
        .role("group")
        .label("Window controls")
}

pub fn view_toolbar(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    narrow: bool,
    maximized: bool,
) -> El {
    let mut left = row()
        .key("toolbar-left")
        .h_full()
        .center_y()
        .gap(6.0)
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
            move |s| {
                if narrow {
                    s.mobile_sidebar_open = !s.mobile_sidebar_open;
                } else {
                    s.sidebar_open = !s.sidebar_open;
                }
            },
        ));
    if !state.window_controls_right && (narrow || !state.sidebar_open) {
        left = left.child(custom_window_controls(state, theme, false, maximized));
    }
    left = left.child(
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
    let placeholder = if state.privacy_mode {
        "Search (hidden while privacy is on)"
    } else {
        "Search cached mail and saved drafts"
    };
    let input = text_input(&state.search_edit, input_style)
        .key("toolbar-search")
        .label("Search")
        .placeholder(placeholder, theme.text_faint)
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
        .max_w(430.0)
        .min_w(0.0)
        .center_y()
        .gap(7.0)
        .pl(10.0)
        .pr(6.0)
        .radius(RADIUS_CONTROL)
        .fill(theme.raised)
        .border(
            1.0,
            if state.search_invalid.is_some() {
                theme.danger
            } else if state.search_options_open {
                theme.accent
            } else {
                theme.control_border
            },
        )
        .child(icon(&icons::SEARCH, 14.0).color(theme.text_muted))
        .child(input);

    if state.search_pending {
        search = search.child(Loader::new().size(13.0).color(theme.text_muted).build(kit));
    } else if state.search_invalid.is_some() {
        search = search.child(
            text("!")
                .key("toolbar-search-invalid")
                .font(type_style(kit, 12.0, 750.0, theme))
                .color(theme.danger)
                .label("Invalid search"),
        );
    } else if state.search_typos {
        search = search.child(
            text("fuzzy")
                .key("toolbar-search-typo")
                .font(type_style(kit, 10.0, 650.0, theme))
                .color(theme.warning)
                .label("Showing typo-tolerant matches"),
        );
    }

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
                    s.clear_search();
                    s.search_edit.focused = true;
                }),
        );
    }

    let filters_active = state.read_filter != crate::state::ReadFilter::All
        || state.relevance_filter != crate::state::RelevanceFilter::All
        || state.label_filter.is_some()
        || state.mail_sort != crate::state::MailSort::Newest;
    let save_view_enabled = state.can_save_current_view();
    let images_on = state.effective_show_images();

    let mail_route = matches!(state.route, NavRoute::Mail(_));
    let mut center = row()
        .key("toolbar-center")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .center_y()
        .justify_center()
        .gap(5.0)
        .child(search);

    if mail_route {
        center = center
            .child(
                el().key("toolbar-filters")
                    .label(if filters_active {
                        "Search filters, active"
                    } else {
                        "Search filters"
                    })
                    .size(32.0, 32.0)
                    .center()
                    .radius(RADIUS_CONTROL)
                    .fill(if filters_active || state.search_options_open {
                        theme.accent_soft
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(theme.hover)
                    .press_fill(theme.selected)
                    .focusable(true)
                    .child(icon(&icons::FILTER, 15.0).color(if filters_active {
                        theme.accent
                    } else {
                        theme.text_secondary
                    }))
                    .on_press(|s: &mut AppState| {
                        if s.search_options_open {
                            s.close_search_options();
                        } else {
                            s.search_options_open = true;
                        }
                    }),
            )
            .child(
                el().key("toolbar-save-view")
                    .label("Save search as view")
                    .size(32.0, 32.0)
                    .center()
                    .radius(RADIUS_CONTROL)
                    .disabled(!save_view_enabled)
                    .hover_fill(theme.hover)
                    .press_fill(theme.selected)
                    .focusable(save_view_enabled)
                    .child(icon(&icons::PLUS, 15.0).color(if save_view_enabled {
                        theme.text_secondary
                    } else {
                        theme.text_faint
                    }))
                    .on_press(move |s: &mut AppState| {
                        if save_view_enabled {
                            s.open_saved_view_create();
                        }
                    }),
            )
            .child(shell_icon_button(
                "toolbar-images",
                if images_on {
                    &icons::IMAGES
                } else {
                    &icons::IMAGES_OFF
                },
                if images_on {
                    "Remote images shown; hide remote images"
                } else {
                    "Remote images hidden; show remote images"
                },
                !images_on,
                theme,
                |s| s.toggle_remote_images(),
            ));
    }

    center = center.child(shell_icon_button(
        "toolbar-privacy",
        if state.privacy_mode {
            &icons::PRIVACY_OFF
        } else {
            &icons::PRIVACY
        },
        if state.privacy_mode {
            "Privacy on; show personal information"
        } else {
            "Privacy off; hide personal information"
        },
        state.privacy_mode,
        theme,
        |s| s.toggle_privacy_mode(),
    ));

    let right = row()
        .key("toolbar-right")
        .h_full()
        .center_y()
        .gap(4.0)
        .child(history_button(
            "toolbar-back",
            &icons::CHEVRON_LEFT,
            "Back",
            state.can_go_back(),
            theme,
            |s| {
                s.go_back();
            },
        ))
        .child(history_button(
            "toolbar-forward",
            &icons::CHEVRON_RIGHT,
            "Forward",
            state.can_go_forward(),
            theme,
            |s| {
                s.go_forward();
            },
        ))
        .child(shell_icon_button(
            "toolbar-commands",
            &icons::COMMANDS,
            "Commands",
            false,
            theme,
            |s| s.dialog = Some(DialogKind::CommandPalette),
        ))
        .child(shell_icon_button(
            "toolbar-shortcuts",
            &icons::KEYBOARD,
            "Keyboard shortcuts",
            false,
            theme,
            |s| s.dialog = Some(DialogKind::Shortcuts),
        ));

    let mut toolbar = row()
        .key("toolbar")
        .w_full()
        .h(TOOLBAR_HEIGHT)
        .fill(theme.bg)
        .pl(20.0)
        .pr(12.0)
        .center_y()
        .gap(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.line)
        .window_drag()
        .child(left)
        .child(center)
        .child(right);
    if state.window_controls_right {
        toolbar = toolbar.child(custom_window_controls(state, theme, true, maximized));
    }
    toolbar
}

fn filter_select_kit(theme: &Emc2Theme, kit: &Kit) -> Kit {
    let mut select_kit = kit.clone();
    select_kit.c.hover = theme.selected;
    select_kit
}

fn label_filter_row(state: &AppState, theme: &Emc2Theme, kit: &Kit, layer: &mut Vec<El>) -> El {
    let select_kit = filter_select_kit(theme, kit);
    let mut entries = Vec::new();
    for label in &state.labels {
        if label.label_type != emc2_core::GmailLabelType::User
            || state
                .account_filter
                .as_ref()
                .is_some_and(|account| account != &label.account_id)
        {
            continue;
        }
        let owner = state
            .accounts
            .iter()
            .position(|account| account.id == label.account_id)
            .map(|index| account_label(state, index, &state.accounts[index]))
            .unwrap_or_else(|| "Gmail".into());
        let name = state.display_text(&label.name, None);
        let display = if state.account_filter.is_some() {
            name
        } else {
            format!("{name} ({owner})")
        };
        entries.push((display, format!("{}:{}", label.account_id, label.id)));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    entries.dedup_by(|left, right| left.0 == right.0);
    if entries.is_empty() {
        return el().key("mail-label-filter-empty").size(0.0, 0.0);
    }
    let mut displays = vec!["All labels".to_string()];
    displays.extend(entries.iter().map(|(display, _)| display.clone()));
    let current = entries
        .iter()
        .find(|(_, value)| Some(value) == state.label_filter.as_ref())
        .map(|(display, _)| display.clone());
    let select = Select::new("mail-label-filter", &displays)
        .appearance(SelectAppearance::Field)
        .fill()
        .menu_width(186.0)
        .placement(Placement::BottomStart)
        .backdrop_blur(12.0)
        .surface_fill(theme.raised.alpha(0.78))
        .label("Filter by Gmail label")
        .placeholder("All labels")
        .current(current.as_deref().or(Some("All labels")))
        .open(state.label_filter_open)
        .on_toggle(|state: &mut AppState| {
            state.label_filter_open = !state.label_filter_open;
        })
        .on_close(|state: &mut AppState| state.label_filter_open = false)
        .on_choose(move |state: &mut AppState, value: &str, _tx: &mut Tx| {
            state.label_filter = if value == "All labels" {
                None
            } else {
                entries
                    .iter()
                    .find(|(display, _)| display == value)
                    .map(|(_, value)| value.clone())
            };
            state.label_filter_open = false;
        })
        .build(&select_kit, layer)
        .w_full()
        .h(30.0)
        .fill(theme.surface)
        .hover_fill(theme.veil_hover);
    row()
        .key("filter-label-row")
        .w_full()
        .gap(14.0)
        .center_y()
        .child(
            text("Gmail label")
                .font(type_style(kit, 12.5, 400.0, theme))
                .color(theme.text_secondary)
                .w(72.0),
        )
        .child(select.grow(1.0).min_w(0.0))
}

#[allow(clippy::too_many_arguments)]
fn filter_select_row(
    row_label: &'static str,
    select_label: &'static str,
    key: &'static str,
    options: &[&'static str],
    current: &'static str,
    open: bool,
    theme: &Emc2Theme,
    kit: &Kit,
    layer: &mut Vec<El>,
    toggle: impl Fn(&mut AppState) + 'static,
    close: impl Fn(&mut AppState) + 'static,
    choose: impl Fn(&mut AppState, &str) + Clone + 'static,
) -> El {
    let select_kit = filter_select_kit(theme, kit);
    row()
        .key(format!("{key}-row"))
        .gap(14.0)
        .center_y()
        .child(
            text(row_label)
                .font(type_style(kit, 12.5, 400.0, theme))
                .color(theme.text_secondary)
                .w(72.0),
        )
        .child(
            Select::new(key, options)
                .appearance(SelectAppearance::Field)
                .fill()
                .menu_width(186.0)
                .placement(Placement::BottomStart)
                .backdrop_blur(12.0)
                .surface_fill(theme.raised.alpha(0.78))
                .label(select_label)
                .current(Some(current))
                .open(open)
                .on_toggle(toggle)
                .on_close(close)
                .on_choose(move |state: &mut AppState, value: &str, _tx: &mut Tx| {
                    choose(state, value);
                })
                .build(&select_kit, layer)
                .w_full()
                .h(30.0)
                .fill(theme.surface)
                .hover_fill(theme.veil_hover),
        )
}

fn filter_action_button(
    key: &'static str,
    label: String,
    enabled: bool,
    theme: &Emc2Theme,
    kit: &Kit,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .label(label.clone())
        .h(28.0)
        .px(8.0)
        .center_y()
        .radius(RADIUS_CONTROL)
        .fill(theme.accent_soft)
        .hover_fill(if enabled {
            theme.hover
        } else {
            theme.accent_soft
        })
        .press_fill(theme.selected)
        .focusable(enabled)
        .child(
            text(label)
                .font(type_style(kit, 11.5, 600.0, theme))
                .color(if enabled {
                    theme.accent
                } else {
                    theme.text_faint
                }),
        )
        .on_press(move |state: &mut AppState| {
            if enabled {
                action(state);
            }
        })
}

fn provider_search_row(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let query = state.search_applied.clone();
    if query.trim().is_empty()
        || matches!(
            state.route,
            NavRoute::Mail(MailView::Drafts)
                | NavRoute::Mail(MailView::Scheduled)
                | NavRoute::Mail(MailView::Trash)
        )
        || state.search_pending
        || state.search_invalid.is_some()
    {
        return el().key("provider-search-hidden").size(0.0, 0.0);
    }
    let Some(account_id) = state.account_filter.clone() else {
        return row().key("provider-search-row").w_full().child(
            text("Choose an account to search older mail.")
                .font(type_style(kit, 11.5, 450.0, theme))
                .color(theme.text_muted),
        );
    };
    let Some((index, account)) = state
        .accounts
        .iter()
        .enumerate()
        .find(|(_, account)| account.id == account_id)
    else {
        return el().key("provider-search-hidden").size(0.0, 0.0);
    };
    let account_name = account_label(state, index, account);
    let key = AppState::provider_search_key(&account_id, &query);
    let run = state.provider_search.as_ref().filter(|run| run.key == key);
    if let Some(run) = run {
        return match &run.phase {
            crate::state::ProviderSearchPhase::Running => row()
                .key("provider-search-row")
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(format!("Searching {account_name}…"))
                        .font(type_style(kit, 11.5, 500.0, theme))
                        .color(theme.text_secondary)
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(filter_action_button(
                    "provider-search-cancel",
                    "Cancel".into(),
                    true,
                    theme,
                    kit,
                    |state: &mut AppState| state.cancel_provider_search(),
                )),
            crate::state::ProviderSearchPhase::Done(result) => {
                row().key("provider-search-row").w_full().child(
                    text(emc2_core::provider_search_coverage(result))
                        .font(type_style(kit, 11.5, 450.0, theme))
                        .color(theme.text_secondary),
                )
            }
            crate::state::ProviderSearchPhase::Failed(message) => {
                row().key("provider-search-row").w_full().child(
                    text(message.clone())
                        .font(type_style(kit, 11.5, 450.0, theme))
                        .color(theme.danger),
                )
            }
        };
    }
    row()
        .key("provider-search-row")
        .w_full()
        .child(filter_action_button(
            "provider-search-start",
            format!("Search older mail in {account_name}"),
            true,
            theme,
            kit,
            move |state: &mut AppState| {
                let account_id = account_id.clone();
                state.start_provider_search(&account_id);
            },
        ))
}

pub(crate) fn search_options_popover(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    layer: &mut Vec<El>,
) -> El {
    if !matches!(state.route, NavRoute::Mail(_)) {
        return col().key("toolbar-search-options-hidden");
    }
    let reset_visible = state.account_filter.is_some()
        || state.label_filter.is_some()
        || !state.search_applied.trim().is_empty()
        || state.read_filter != crate::state::ReadFilter::All
        || state.relevance_filter != crate::state::RelevanceFilter::All
        || state.mail_sort != crate::state::MailSort::Newest;

    fn option_button(
        key: impl Into<String>,
        label: &'static str,
        selected: bool,
        theme: &Emc2Theme,
        kit: &Kit,
        action: impl Fn(&mut AppState) + 'static,
    ) -> El {
        el().key(key)
            .label(label)
            .h(28.0)
            .px(8.0)
            .center_y()
            .radius(RADIUS_CONTROL)
            .fill(if selected {
                theme.accent_soft
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(theme.hover)
            .press_fill(theme.selected)
            .focusable(true)
            .child(
                text(label)
                    .font(type_style(
                        kit,
                        11.5,
                        if selected { 650.0 } else { 500.0 },
                        theme,
                    ))
                    .color(if selected {
                        theme.accent
                    } else {
                        theme.text_secondary
                    }),
            )
            .on_press(action)
    }

    let read_options = ["All mail", "Unread"];
    let read_current = match state.read_filter {
        crate::state::ReadFilter::All => "All mail",
        crate::state::ReadFilter::Unread => "Unread",
    };
    let relevance_options = [
        "All relevance",
        "High relevance",
        "Medium relevance",
        "Low relevance",
    ];
    let relevance_current = match state.relevance_filter {
        crate::state::RelevanceFilter::All => "All relevance",
        crate::state::RelevanceFilter::High => "High relevance",
        crate::state::RelevanceFilter::Medium => "Medium relevance",
        crate::state::RelevanceFilter::Low => "Low relevance",
    };
    let sort_options = ["Newest", "Oldest", "Relevance"];
    let sort_current = match state.mail_sort {
        crate::state::MailSort::Newest => "Newest",
        crate::state::MailSort::Oldest => "Oldest",
        crate::state::MailSort::Relevance => "Relevance",
    };

    let mut popover = col()
        .key("toolbar-search-options")
        .role("dialog")
        .label("Mail filters and sort")
        .w(300.0)
        .padding(14.0)
        .gap(8.0)
        .radius(12.0)
        .fill(theme.raised.alpha(0.86))
        .border(1.0, theme.line_2)
        .shadow(
            12.0,
            32.0,
            Color::BLACK.alpha(if theme.is_dark { 0.5 } else { 0.12 }),
        )
        .transition(Transition::offset(0.0, -3.0).combined(Transition::opacity()))
        .transition_motion(
            Curve::tween(0.18, Easing::cubic(0.22, 1.0, 0.36, 1.0)),
            Anim::INSTANT,
        )
        .backdrop_blur(12.0)
        .child(filter_select_row(
            "Show",
            "Read status",
            "filter-read",
            &read_options,
            read_current,
            state.read_filter_open,
            theme,
            kit,
            layer,
            |s| s.read_filter_open = !s.read_filter_open,
            |s| s.read_filter_open = false,
            |s, value| {
                s.read_filter = if value == "Unread" {
                    crate::state::ReadFilter::Unread
                } else {
                    crate::state::ReadFilter::All
                };
                s.read_filter_open = false;
                s.record_navigation_visit(false);
            },
        ))
        .child(filter_select_row(
            "Relevance",
            "Relevance filter",
            "filter-relevance",
            &relevance_options,
            relevance_current,
            state.relevance_filter_open,
            theme,
            kit,
            layer,
            |s| s.relevance_filter_open = !s.relevance_filter_open,
            |s| s.relevance_filter_open = false,
            |s, value| {
                s.relevance_filter = match value {
                    "High relevance" => crate::state::RelevanceFilter::High,
                    "Medium relevance" => crate::state::RelevanceFilter::Medium,
                    "Low relevance" => crate::state::RelevanceFilter::Low,
                    _ => crate::state::RelevanceFilter::All,
                };
                s.relevance_filter_open = false;
                s.record_navigation_visit(false);
            },
        ))
        .child(filter_select_row(
            "Sort by",
            "Sort mail",
            "filter-sort",
            &sort_options,
            sort_current,
            state.sort_filter_open,
            theme,
            kit,
            layer,
            |s| s.sort_filter_open = !s.sort_filter_open,
            |s| s.sort_filter_open = false,
            |s, value| {
                s.mail_sort = match value {
                    "Oldest" => crate::state::MailSort::Oldest,
                    "Relevance" => crate::state::MailSort::Relevance,
                    _ => crate::state::MailSort::Newest,
                };
                s.sort_filter_open = false;
                s.record_navigation_visit(false);
            },
        ))
        .child(label_filter_row(state, theme, kit, layer))
        .child(
            row()
                .gap(14.0)
                .child(
                    text("Pinned")
                        .font(type_style(kit, 12.5, 400.0, theme))
                        .color(theme.text_secondary)
                        .w(72.0),
                )
                .child(option_button(
                    "filter-pinned-view",
                    "In this view",
                    false,
                    theme,
                    kit,
                    |s| {
                        let route = s.route;
                        let account_filter = s.account_filter.clone();
                        let label_filter = s.label_filter.clone();
                        let read_filter = s.read_filter;
                        let relevance_filter = s.relevance_filter;
                        s.set_search_text_programmatic("is:pinned");
                        s.route = route;
                        s.account_filter = account_filter;
                        s.label_filter = label_filter;
                        s.read_filter = read_filter;
                        s.relevance_filter = relevance_filter;
                        s.close_search_options();
                        s.record_navigation_visit(true);
                    },
                ))
                .child(option_button(
                    "filter-pinned-all",
                    "All cached",
                    false,
                    theme,
                    kit,
                    |s| {
                        let account_filter = s.account_filter.clone();
                        let label_filter = s.label_filter.clone();
                        let read_filter = s.read_filter;
                        let relevance_filter = s.relevance_filter;
                        s.set_search_text_programmatic("is:pinned");
                        s.route = NavRoute::Mail(MailView::AllCached);
                        s.account_filter = account_filter;
                        s.label_filter = label_filter;
                        s.read_filter = read_filter;
                        s.relevance_filter = relevance_filter;
                        s.close_search_options();
                        s.record_navigation_visit(true);
                    },
                )),
        )
        .child(provider_search_row(state, theme, kit))
        .child(
            text("Use from:, to:, subject:, body:, account:, is:unread, is:pinned, before:YYYY-MM-DD or after:YYYY-MM-DD. Words match anywhere in sender, recipients, subject or text. When nothing matches exactly, unquoted words of 4 or more letters allow one typo. Searches imported mail and saved drafts on this device, including Sent, Archive and Snoozed. Provider history may be incomplete. With one account selected, searching older mail asks the provider for up to 100 more matches: Gmail uses Gmail search, IMAP searches Archive (or All Mail) and Sent, and account: and is:pinned apply only on this device.")
                .key("search-syntax-help")
                .font(type_style(kit, 10.5, 400.0, theme))
                .color(theme.text_faint),
        );

    if reset_visible {
        popover = popover.child(row().key("filter-reset-row").w_full().child(option_button(
            "filter-reset-all",
            "Reset filters and sort",
            false,
            theme,
            kit,
            |s| {
                s.account_filter = None;
                s.label_filter = None;
                s.read_filter = crate::state::ReadFilter::All;
                s.relevance_filter = crate::state::RelevanceFilter::All;
                s.mail_sort = crate::state::MailSort::Newest;
                s.clear_search();
            },
        )));
    }

    popover
        .anchored_fit("toolbar-filters", Side::Bottom, Align::End, 6.0)
        .modal(true, |s: &mut AppState| {
            s.close_search_options();
        })
}

pub fn wrap_viewport(content: El, theme: &Emc2Theme, sidebar_open: bool, window_width: f32) -> El {
    wrap_viewport_with_inset(
        content,
        theme,
        sidebar_open,
        window_width,
        FrameInset::Inset,
    )
}

pub fn wrap_viewport_with_inset(
    content: El,
    theme: &Emc2Theme,
    sidebar_open: bool,
    window_width: f32,
    frame_inset: FrameInset,
) -> El {
    let flush = window_width < 760.0 || frame_inset == FrameInset::Flush;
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

fn sidebar_group(
    id: &'static str,
    label: &'static str,
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
    rows: Vec<El>,
) -> El {
    let mut group = col()
        .key(format!("sidebar-group-{id}"))
        .w_full()
        .mt(16.0)
        .gap(1.0)
        .child(fold_heading(id, label, state, theme, kit));
    for row in rows {
        group = group.child(row);
    }
    group
}

fn fold_heading(
    id: &'static str,
    label: &'static str,
    state: &AppState,
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    let folded = state.sidebar_folded.contains(id);
    let reveal = folded
        || state.sidebar_heading_hovered.as_deref() == Some(id)
        || state.sidebar_heading_focused.as_deref() == Some(id);
    row()
        .key(format!("sidebar-fold-{id}"))
        .label(if folded {
            format!("Expand {label}")
        } else {
            format!("Fold {label}")
        })
        .w_full()
        .min_h(28.0 * theme.font_scale)
        .px(10.0)
        .center_y()
        .justify_between()
        .focusable(true)
        .child(
            text(label)
                .font(type_style(kit, 12.0, 600.0, theme))
                .color(theme.text_muted)
                .single_line(),
        )
        .child(
            icon(
                if folded {
                    &icons::CHEVRON_RIGHT
                } else {
                    &icons::CHEVRON_DOWN
                },
                11.0,
            )
            .color(theme.text_faint)
            .opacity(if reveal { 1.0 } else { 0.0 }),
        )
        .sticky_top(0.0)
        .fill(theme.sidebar_bg)
        .on_hover_change(move |s: &mut AppState, inside, _| {
            if inside {
                s.sidebar_heading_hovered = Some(id.to_string());
            } else if s.sidebar_heading_hovered.as_deref() == Some(id) {
                s.sidebar_heading_hovered = None;
            }
        })
        .on_focus_within_change(move |s: &mut AppState, within, tx: &mut rune::Tx| {
            if within && tx.focus_visible() {
                s.sidebar_heading_focused = Some(id.to_string());
            } else if !within && s.sidebar_heading_focused.as_deref() == Some(id) {
                s.sidebar_heading_focused = None;
            }
        })
        .on_press(move |s: &mut AppState| s.toggle_sidebar_fold(id))
}

fn navigate_to(state: &mut AppState, route: NavRoute) {
    state.close_reader();
    state.selected_mail_ids.clear();
    state.cursor_mail_id = None;
    state.navigate_to(route);
    state.mobile_sidebar_open = false;
}

fn workspace_items(
    state: &AppState,
) -> [(
    &'static str,
    &'static rune::Icon,
    &'static str,
    NavRoute,
    Option<usize>,
); 5] {
    [
        (
            "nav-today",
            &icons::TODAY,
            "Today",
            NavRoute::Work(WorkView::Today),
            state.due_count(),
        ),
        (
            "nav-calendar",
            &icons::CALENDAR,
            "Calendar",
            NavRoute::Work(WorkView::Calendar),
            None,
        ),
        (
            "nav-projects",
            &icons::PROJECTS,
            "Projects",
            NavRoute::Work(WorkView::Projects),
            None,
        ),
        (
            "nav-agent-review",
            &icons::AGENT,
            "Agent review",
            NavRoute::Work(WorkView::AgentReview),
            None,
        ),
        (
            "nav-contacts",
            &icons::CONTACTS,
            "Contacts",
            NavRoute::Work(WorkView::Contacts),
            None,
        ),
    ]
}

fn mail_items(
    state: &AppState,
) -> Vec<(
    MailView,
    &'static str,
    &'static rune::Icon,
    &'static str,
    Option<usize>,
)> {
    let snoozed = state.snoozed_count();
    let mut items = vec![
        (
            MailView::Inbox,
            "nav-inbox",
            &icons::INBOX,
            "Inbox",
            Some(state.visible_inbox_count()),
        ),
        (
            MailView::Drafts,
            "nav-drafts",
            &icons::DRAFTS,
            "Drafts",
            Some(state.mail_view_count(MailView::Drafts)),
        ),
    ];
    if snoozed > 0 || state.route == NavRoute::Mail(MailView::Snoozed) {
        items.push((
            MailView::Snoozed,
            "nav-snoozed",
            &icons::SNOOZED,
            "Snoozed",
            Some(snoozed),
        ));
    }
    items.extend([
        (
            MailView::Handled,
            "nav-handled",
            &icons::HANDLED,
            "Handled",
            Some(state.handled_count()),
        ),
        (
            MailView::Archive,
            "nav-archive",
            &icons::ARCHIVE,
            "Archive",
            None,
        ),
        (MailView::Sent, "nav-sent", &icons::SENT, "Sent", None),
        (
            MailView::AllCached,
            "nav-all-cached",
            &icons::ALL_MAIL,
            "All cached",
            None,
        ),
    ]);
    items
}

#[allow(clippy::too_many_arguments)]
fn nav_item(
    key: &'static str,
    glyph: &'static rune::Icon,
    label: &'static str,
    count: Option<usize>,
    show_zero: bool,
    selected: bool,
    theme: &Emc2Theme,
    kit: &Kit,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let ink = if selected {
        theme.accent_ink
    } else {
        theme.nav_ink
    };
    let icon_ink = if selected {
        theme.accent_ink
    } else {
        theme.text_muted
    };
    let mut item = row()
        .key(key)
        .label(label)
        .w_full()
        .min_h(30.0 * theme.font_scale)
        .px(10.0)
        .center_y()
        .gap(10.0)
        .radius(RADIUS_CONTROL)
        .hover_fill(if selected {
            theme.accent_soft
        } else {
            theme.hover
        })
        .press_fill(theme.selected)
        .focusable(true)
        .child(icon(glyph, 16.0 * theme.font_scale).color(icon_ink))
        .child(
            text(label)
                .font(type_style(
                    kit,
                    13.0,
                    if selected { 500.0 } else { 400.0 },
                    theme,
                ))
                .color(ink)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if selected {
        item = item
            .fill(theme.accent_soft)
            .corners([3.0, 10.0, 3.0, 10.0])
            .border(1.0, crate::theme::mix_srgb(theme.accent, theme.line, 0.22));
    }
    if let Some(count) = count.filter(|count| *count > 0 || show_zero) {
        item = item.child(count_badge(key, count, theme, kit));
    }
    item.on_press(on_press)
}

fn count_badge(key: &str, count: usize, theme: &Emc2Theme, kit: &Kit) -> El {
    let mut style = type_style(kit, 11.0, 600.0, theme);
    style.features = "'tnum' 1";
    el().key(format!("{key}-count"))
        .h(18.0)
        .min_w(18.0)
        .px(7.0)
        .py(1.0)
        .center()
        .radius(999.0)
        .fill(theme.accent_soft)
        .child(
            text(count.to_string())
                .font(style)
                .color(if count == 0 {
                    theme.text_faint
                } else {
                    theme.accent_ink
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
    let (key, label, dot, account_id) = if let Some((index, account)) = account {
        (
            format!("nav-account-{}", account.id),
            account_label(state, index, account),
            theme.account_dot(index),
            Some(account.id.clone()),
        )
    } else {
        (
            "nav-account-all".to_string(),
            "All accounts".to_string(),
            theme.text_faint,
            None,
        )
    };
    let selected = state.account_filter == account_id;
    let ticked = selected;
    let ink = if selected {
        theme.accent
    } else {
        theme.nav_ink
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
        .min_h(30.0 * theme.font_scale)
        .px(10.0)
        .center_y()
        .gap(10.0)
        .radius(RADIUS_CONTROL)
        .hover_fill(theme.hover)
        .press_fill(theme.selected)
        .focusable(true)
        .child(if let Some((_, account)) = account {
            provider_mark(account, 13.0 * theme.font_scale, theme)
        } else {
            icon(&icons::MAIL_STACK, 16.0 * theme.font_scale).color(icon_ink)
        })
        .child({
            let mut name_row = row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(6.0 * theme.font_scale);
            if account.is_some() {
                name_row = name_row.child(
                    el().size(6.0 * theme.font_scale, 6.0 * theme.font_scale)
                        .radius(3.0 * theme.font_scale)
                        .fill(dot)
                        .a11y_hidden(),
                );
            }
            name_row.child(
                text(label)
                    .font(type_style(
                        kit,
                        13.0,
                        if selected { 600.0 } else { 400.0 },
                        theme,
                    ))
                    .color(ink)
                    .min_w(0.0)
                    .truncate(),
            )
        });
    if ticked {
        item = item.child(
            el().key("account-active-tick")
                .absolute(0.0, 7.0)
                .size(2.0, 16.0)
                .fill(theme.accent)
                .a11y_hidden(),
        );
    }
    item.on_press(move |s: &mut AppState| {
        s.set_account_filter_nav(account_id.clone());
        s.mobile_sidebar_open = false;
    })
}

fn account_entry(
    state: &AppState,
    index: usize,
    account: &Account,
    theme: &Emc2Theme,
    kit: &Kit,
) -> El {
    let item = account_item(state, Some((index, account)), theme, kit);
    if account.error.is_none()
        && account.sync_failure.is_none()
        && account.sync_warning.is_none()
        && account.sync_status.is_none()
    {
        return item;
    }
    row()
        .w_full()
        .center_y()
        .child(el().grow(1.0).min_w(0.0).child(item))
        .child(account_warning(state, index, account, theme))
}

fn account_warning(state: &AppState, index: usize, account: &Account, theme: &Emc2Theme) -> El {
    let account_id = account.id.clone();
    let busy = account.sync_status.is_some()
        && account.error.is_none()
        && account.sync_failure.is_none()
        && account.sync_warning.is_none();
    el().key(format!("account-warning-{}", account.id))
        .label(format!(
            "{}: {} Open account settings.",
            account_label(state, index, account),
            account_status_copy(account)
        ))
        .size(24.0, 24.0)
        .center()
        .focusable(true)
        .child(
            el().size(5.0, 5.0)
                .radius(2.5)
                .fill(if busy { theme.text_faint } else { theme.danger })
                .a11y_hidden(),
        )
        .on_press_tx(move |s: &mut AppState, tx: &mut rune::Tx| {
            s.open_settings(SettingsSection::Accounts);
            s.mobile_sidebar_open = false;
            tx.focus_when_shown(format!("settings-account-{account_id}"), tx.focus_visible());
        })
}

pub(crate) fn account_status_copy(account: &Account) -> String {
    let mut status = if account.sync_status == Some(emc2_core::SyncStatus::Queued) {
        "Connection retry queued.".to_string()
    } else if account.sync_status == Some(emc2_core::SyncStatus::Running) {
        "Mail sync running.".to_string()
    } else if account.error.is_some() || account.sync_failure.is_some() {
        "Connection needs attention. Retry connection in Settings.".to_string()
    } else {
        "Connected. Cached mail may be incomplete.".to_string()
    };
    if account.sync_warning.is_some() {
        status.push_str(" Mail result retained; connection cleanup failed.");
    }
    status
}

pub(crate) fn provider_mark_for(
    provider: emc2_core::Provider,
    email: &str,
    size: f32,
    theme: &Emc2Theme,
) -> El {
    let content = if let Some(mark) = crate::provider_marks::brand_mark(provider, email) {
        icon(mark, size)
    } else if matches!(
        provider,
        emc2_core::Provider::Gmail | emc2_core::Provider::GmailImap
    ) {
        icon(&crate::provider_marks::GMAIL_MARK, size)
    } else if provider == emc2_core::Provider::Icloud {
        icon(&crate::provider_marks::ICLOUD_MARK, size * 0.68).color(if theme.is_dark {
            hex("#3d9bff")
        } else {
            hex("#1877d6")
        })
    } else {
        icon(&icons::MAIL, size).color(theme.text_muted)
    };
    el().size(size, size)
        .center()
        .radius(3.0)
        .child(content)
        .a11y_hidden()
}

pub(crate) fn provider_mark(account: &Account, size: f32, theme: &Emc2Theme) -> El {
    provider_mark_for(account.provider, &account.email, size, theme)
}

fn account_dot(color: Color) -> El {
    el().size(8.0, 8.0).radius(4.0).fill(color).a11y_hidden()
}

pub(crate) fn account_label(state: &AppState, index: usize, account: &Account) -> String {
    if state.privacy_mode {
        return format!(
            "Account {} · {}",
            index + 1,
            provider_name(account.provider)
        );
    }
    let Some(name) = account
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
    else {
        return state.display_text(&account.email, None);
    };
    let duplicate = state
        .accounts
        .iter()
        .filter(|other| other.name.as_deref().map(str::trim) == Some(name))
        .count()
        > 1;
    let label = if duplicate {
        format!("{name} · {}", index + 1)
    } else {
        name.to_string()
    };
    state.display_text(&label, None)
}

fn sidebar_footer(state: &AppState, theme: &Emc2Theme, kit: &Kit) -> El {
    let selected = state.account_filter.as_deref().and_then(|id| {
        state
            .accounts
            .iter()
            .enumerate()
            .find(|(_, account)| account.id == id)
    });
    let footer_label = selected
        .map(|(index, account)| account_label(state, index, account))
        .unwrap_or_else(|| "All accounts".to_string());
    let connected = state.accounts.len();
    let account_subtitle = if connected == 0 {
        "Connect an account".to_string()
    } else if connected == 1 {
        "1 connected account".to_string()
    } else {
        format!("{connected} connected accounts")
    };
    let footer_target = selected.map(|(_, account)| account.id.clone());
    let account_card = row()
        .key("sidebar-account-card")
        .label(format!(
            "Manage accounts, {footer_label}{}",
            if state.accounts.is_empty() {
                ", Connect an account"
            } else {
                ""
            }
        ))
        .w_full()
        .min_h(44.0)
        .padding(4.0)
        .items_start()
        .gap(10.0)
        .radius(RADIUS_CONTROL)
        .hover_fill(theme.hover)
        .press_fill(theme.selected)
        .focusable(true)
        .child(
            el().size(30.0, 30.0)
                .mt(1.0)
                .center()
                .radius(RADIUS_CONTROL)
                .fill(theme.surface)
                .border(1.0, theme.line)
                .child(if let Some((_, account)) = selected {
                    provider_mark(account, 13.0 * theme.font_scale, theme)
                } else {
                    icon(&icons::MAIL, 18.0 * theme.font_scale).color(theme.text_muted)
                })
                .a11y_hidden(),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(footer_label)
                        .font(type_style(kit, 12.0, 500.0, theme))
                        .color(theme.text)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    text(account_subtitle)
                        .font(type_style(kit, 11.0, 400.0, theme))
                        .color(theme.text_faint)
                        .min_w(0.0)
                        .wrap(),
                ),
        )
        .on_press_tx(move |s: &mut AppState, tx: &mut rune::Tx| {
            s.open_settings(SettingsSection::Accounts);
            s.mobile_sidebar_open = false;
            if let Some(id) = footer_target.clone() {
                tx.focus_when_shown(format!("settings-account-{id}"), tx.focus_visible());
            }
        });

    let attention = state.account_attention_count();
    let sync_label = if state.syncing {
        "Syncing".to_string()
    } else if attention == 1 {
        "Needs attention".to_string()
    } else if attention > 1 {
        format!("{attention} need attention")
    } else if let Some(last_sync) = state.last_sync {
        format!("Synced {}", relative_sync(state.now_ms(), last_sync))
    } else {
        "Not synced".to_string()
    };

    let mut sync_button = row()
        .key("sidebar-sync")
        .label(if state.accounts.is_empty() {
            "Sync unavailable until an account is connected".to_string()
        } else {
            format!("Sync mail, {sync_label}")
        })
        .py(6.0)
        .center_y()
        .gap(5.0)
        .disabled(state.syncing || state.accounts.is_empty())
        .focusable(true);
    if attention > 0 {
        sync_button = sync_button.child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(theme.danger)
                .a11y_hidden(),
        );
    }
    sync_button = sync_button.child(
        text(sync_label)
            .font(type_style(kit, 11.0, 400.0, theme))
            .color(if attention > 0 {
                theme.danger
            } else {
                theme.text_secondary
            })
            .min_w(0.0)
            .truncate(),
    );
    sync_button = sync_button.on_press(|s: &mut AppState| {
        if !s.syncing && !s.accounts.is_empty() {
            request_sync(s);
        }
    });

    col()
        .key("sidebar-footer")
        .w_full()
        .child(
            col()
                .key("sidebar-account-footer")
                .w_full()
                .px(12.0)
                .pt(8.0)
                .pb(4.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], theme.line)
                .child(account_card),
        )
        .child(
            row()
                .key("sidebar-footer-actions")
                .w_full()
                .h(48.0)
                .px(16.0)
                .center_y()
                .gap(8.0)
                .child(sync_button)
                .child(el().grow(1.0))
                .child(
                    el().key("sidebar-settings")
                        .label(if state.settings_modal {
                            "Close settings"
                        } else {
                            "Settings"
                        })
                        .size(24.0, 24.0)
                        .center()
                        .radius(RADIUS_CONTROL)
                        .fill(if state.settings_modal {
                            theme.accent_soft
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover_fill(theme.hover)
                        .press_fill(theme.selected)
                        .focusable(true)
                        .child(icon(&icons::SETTINGS, 16.0).color(if state.settings_modal {
                            theme.accent_ink
                        } else {
                            theme.text_muted
                        }))
                        .on_press(|s: &mut AppState| {
                            if s.settings_modal {
                                s.close_settings();
                            } else {
                                s.open_settings(SettingsSection::Appearance);
                            }
                            s.mobile_sidebar_open = false;
                        }),
                ),
        )
}

fn relative_sync(now_ms: i64, at: i64) -> String {
    let minutes = (now_ms.saturating_sub(at) / 60_000).max(0);
    if minutes < 1 {
        "now".into()
    } else if minutes < 60 {
        format!("{minutes}m")
    } else if minutes < 1440 {
        format!("{}h", minutes / 60)
    } else {
        format!("{}d", minutes / 1440)
    }
}

fn history_button(
    key: &'static str,
    glyph: &'static rune::Icon,
    label: &'static str,
    enabled: bool,
    theme: &Emc2Theme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .label(label)
        .size(32.0, 32.0)
        .center()
        .radius(RADIUS_CONTROL)
        .disabled(!enabled)
        .hover_fill(theme.hover)
        .press_fill(theme.selected)
        .focusable(enabled)
        .child(icon(glyph, 15.0).color(if enabled {
            theme.text_secondary
        } else {
            theme.text_faint
        }))
        .on_press(move |s: &mut AppState| {
            if enabled {
                on_press(s);
            }
        })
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
        button = button
            .fill(theme.accent_soft)
            .border(1.0, theme.accent.alpha(0.62));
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
        view_sidebar(state, &theme, &kit, false)
    }

    fn toolbar_view(state: &AppState, _cx: &mut Cx<AppState>) -> El {
        let theme = shell_theme();
        let kit = Kit::neutral(false);
        view_toolbar(state, &theme, &kit, false, false)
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
        mount_with_state(AppState::demo(), view, size)
    }

    fn mount_with_state(
        state: AppState,
        view: fn(&AppState, &mut Cx<AppState>) -> El,
        size: (f32, f32),
    ) -> Runtime<AppState> {
        let mut rt = Runtime::new(state, view, size, Env::new(false, 1.0));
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
    fn drawn_window_controls_follow_sidebar_and_side_placement() {
        let rt = mount(sidebar_view, (SIDEBAR_WIDTH, 720.0));
        let tree = rt.accessibility_json();
        for key in [
            "custom-window-controls-left",
            "window-close",
            "window-minimize",
            "window-maximize",
        ] {
            assert_node(&tree, key);
        }

        let mut state = AppState::demo();
        state.sidebar_open = false;
        let rt = mount_with_state(state, toolbar_view, (1100.0, TOOLBAR_HEIGHT));
        let tree = rt.accessibility_json();
        for key in [
            "custom-window-controls-left",
            "window-close",
            "window-minimize",
            "window-maximize",
        ] {
            assert_node(&tree, key);
        }

        let mut state = AppState::demo();
        state.window_controls_right = true;
        let rt = mount_with_state(state, toolbar_view, (1100.0, TOOLBAR_HEIGHT));
        let tree = rt.accessibility_json();
        for key in [
            "custom-window-controls-right",
            "window-close-right",
            "window-minimize-right",
            "window-maximize-right",
        ] {
            assert_node(&tree, key);
        }
        assert!(find_node(&tree, "custom-window-controls-left").is_none());
    }

    #[test]
    fn sidebar_renders_sections_and_interactive_navigation() {
        let mut rt = mount(sidebar_view, (SIDEBAR_WIDTH, 720.0));
        let tree = rt.accessibility_json();
        for key in [
            "sidebar",
            "new-message-btn",
            "sidebar-nav-scroll",
            "sidebar-group-workspace",
            "sidebar-group-mail",
            "sidebar-group-accounts",
            "nav-today",
            "nav-calendar",
            "nav-projects",
            "nav-agent-review",
            "nav-contacts",
            "nav-inbox",
            "nav-sent",
            "nav-drafts",
            "nav-snoozed",
            "nav-handled",
            "nav-archive",
            "nav-all-cached",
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
            "nav-calendar",
            "nav-projects",
            "nav-agent-review",
            "nav-contacts",
            "nav-inbox",
            "nav-drafts",
            "nav-snoozed",
            "nav-handled",
            "nav-archive",
            "nav-sent",
            "nav-all-cached",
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
        assert!(rt.find("nav-drafts-count").is_some());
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
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        let mut rt = mount_with_state(state, toolbar_view, (1100.0, TOOLBAR_HEIGHT));
        let tree = rt.accessibility_json();
        for key in [
            "sidebar-toggle",
            "toolbar-search",
            "toolbar-commands",
            "toolbar-images",
            "toolbar-privacy",
            "toolbar-filters",
            "toolbar-save-view",
            "toolbar-back",
            "toolbar-forward",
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
    fn filter_popover_finds_pinned_mail_in_view_or_all_cached() {
        fn app_view(state: &AppState, cx: &mut Cx<AppState>) -> El {
            crate::view(state, cx)
        }

        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Archive);
        state.search_options_open = true;
        let mut rt = mount_with_state(state, app_view, (1100.0, 720.0));
        assert_node(&rt.accessibility_json(), "filter-pinned-view");
        assert!(rt.accessibility_action("filter-pinned-view", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.search_applied, "is:pinned");
        assert_eq!(rt.state.route, NavRoute::Mail(MailView::Archive));
        assert!(!rt.state.search_options_open);

        rt.update(|state, _| {
            state.clear_search();
            state.route = NavRoute::Mail(MailView::Inbox);
            state.search_options_open = true;
        });
        settle(&mut rt);
        assert!(rt.accessibility_action("filter-pinned-all", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.search_applied, "is:pinned");
        assert_eq!(rt.state.route, NavRoute::Mail(MailView::AllCached));
        assert!(!rt.state.search_options_open);
    }

    #[test]
    fn filter_popover_uses_dropdowns_and_stays_open_after_choice() {
        fn app_view(state: &AppState, cx: &mut Cx<AppState>) -> El {
            crate::view(state, cx)
        }

        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.search_options_open = true;
        let mut rt = mount_with_state(state, app_view, (1100.0, 720.0));
        assert_node(&rt.accessibility_json(), "filter-read-trigger");
        assert!(rt.accessibility_action("filter-read-trigger", Action::Click, None));
        settle(&mut rt);
        assert!(rt.state.read_filter_open);
        assert!(rt.accessibility_action("option1", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.read_filter, crate::state::ReadFilter::Unread);
        assert!(!rt.state.read_filter_open);
        assert!(rt.state.search_options_open);

        assert!(rt.accessibility_action("filter-sort-trigger", Action::Click, None));
        settle(&mut rt);
        assert!(rt.accessibility_action("option2", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.mail_sort, crate::state::MailSort::Relevance);
        assert!(rt.state.search_options_open);
    }

    #[test]
    fn filter_popover_starts_and_cancels_provider_history_search() {
        fn app_view(state: &AppState, cx: &mut Cx<AppState>) -> El {
            crate::view(state, cx)
        }

        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.account_filter = Some("acct-work".into());
        state.search_applied = "invoice".into();
        state.search_edit.replace_text("invoice");
        state.search_options_open = true;
        let mut rt = mount_with_state(state, app_view, (1100.0, 720.0));
        assert_node(&rt.accessibility_json(), "provider-search-start");
        assert!(rt.accessibility_action("provider-search-start", Action::Click, None));
        settle(&mut rt);
        let run_id = rt
            .state
            .provider_search
            .as_ref()
            .expect("provider search running")
            .run_id;
        assert!(rt.state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SearchProvider { account_id, query, run_id: id }
                if account_id == "acct-work" && query == "invoice" && *id == run_id
        )));
        assert_node(&rt.accessibility_json(), "provider-search-cancel");
        assert!(rt.accessibility_action("provider-search-cancel", Action::Click, None));
        settle(&mut rt);
        assert!(rt.state.provider_search.is_none());
        assert!(
            rt.state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::CancelProviderSearch))
        );
    }

    #[test]
    fn filter_popover_resets_list_controls_and_closes_outside() {
        fn app_view(state: &AppState, cx: &mut Cx<AppState>) -> El {
            crate::view(state, cx)
        }

        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.account_filter = Some("acct-work".into());
        state.read_filter = crate::state::ReadFilter::Unread;
        state.relevance_filter = crate::state::RelevanceFilter::High;
        state.mail_sort = crate::state::MailSort::Oldest;
        state.search_options_open = true;
        let mut rt = mount_with_state(state, app_view, (1100.0, 720.0));
        assert_node(&rt.accessibility_json(), "filter-reset-all");
        assert!(rt.accessibility_action("filter-reset-all", Action::Click, None));
        settle(&mut rt);
        assert_eq!(rt.state.account_filter, None);
        assert_eq!(rt.state.read_filter, crate::state::ReadFilter::All);
        assert_eq!(
            rt.state.relevance_filter,
            crate::state::RelevanceFilter::All
        );
        assert_eq!(rt.state.mail_sort, crate::state::MailSort::Newest);
        assert!(!rt.state.search_options_open);

        rt.update(|state, _| state.search_options_open = true);
        settle(&mut rt);
        rt.pointer_down(600.0, 700.0);
        rt.pointer_up(600.0, 700.0);
        settle(&mut rt);
        assert!(!rt.state.search_options_open);
    }

    #[test]
    fn mail_only_toolbar_controls_hide_outside_mail_routes() {
        let rt = mount(toolbar_view, (1100.0, TOOLBAR_HEIGHT));
        let tree = rt.accessibility_json();
        assert_node(&tree, "toolbar-search");
        assert_node(&tree, "toolbar-privacy");
        for key in ["toolbar-filters", "toolbar-save-view", "toolbar-images"] {
            assert!(
                find_node(&tree, key).is_none(),
                "mail-only control {key} rendered outside mail"
            );
        }
    }

    #[test]
    fn sidebar_sections_fold_and_persist_in_state() {
        let mut rt = mount(sidebar_view, (SIDEBAR_WIDTH, 720.0));
        assert!(find_node(&rt.accessibility_json(), "nav-inbox").is_some());
        assert!(rt.accessibility_action("sidebar-fold-mail", Action::Click, None));
        settle(&mut rt);
        assert!(rt.state.sidebar_folded.contains("mail"));
        assert!(find_node(&rt.accessibility_json(), "nav-inbox").is_none());
        assert!(rt.accessibility_action("sidebar-fold-mail", Action::Click, None));
        settle(&mut rt);
        assert!(!rt.state.sidebar_folded.contains("mail"));
        assert!(find_node(&rt.accessibility_json(), "nav-inbox").is_some());
    }

    #[test]
    fn account_warning_is_a_separate_control_that_focuses_its_settings_row() {
        fn app_view(state: &AppState, cx: &mut Cx<AppState>) -> El {
            crate::view(state, cx)
        }

        let mut rt = mount(app_view, (1100.0, 720.0));
        let Some(account_id) = rt.state.accounts.first().map(|account| account.id.clone()) else {
            panic!("demo state has accounts");
        };
        rt.update(|state, _| state.accounts[0].error = Some("connection failed".into()));
        rt.frame(0.0);
        let warning = format!("account-warning-{account_id}");
        assert_node(&rt.accessibility_json(), &warning);
        assert!(rt.accessibility_action(&warning, Action::Click, None));
        settle(&mut rt);
        assert_eq!(
            rt.state.route,
            NavRoute::Settings(SettingsSection::Accounts)
        );
        let focused = rt
            .elements()
            .into_iter()
            .find(|element| element.focused)
            .and_then(|element| element.key);
        assert_eq!(
            focused.as_deref(),
            Some(format!("settings-account-{account_id}").as_str())
        );
    }

    #[test]
    fn account_labels_match_original_duplicate_and_address_rules() {
        let mut state = AppState::demo();
        state.privacy_mode = false;
        state.accounts[0].name = Some(" Same ".into());
        state.accounts[1].name = Some("Same".into());
        assert_eq!(account_label(&state, 0, &state.accounts[0]), "Same · 1");
        assert_eq!(account_label(&state, 1, &state.accounts[1]), "Same · 2");
        state.accounts[1].name = None;
        let email = state.accounts[1].email.clone();
        assert_eq!(account_label(&state, 1, &state.accounts[1]), email);
    }

    #[test]
    fn account_status_copy_is_fixed_and_does_not_expose_provider_errors() {
        let mut state = AppState::demo();
        state.accounts[0].error = Some("private provider detail".into());
        let copy = account_status_copy(&state.accounts[0]);
        assert_eq!(
            copy,
            "Connection needs attention. Retry connection in Settings."
        );
        assert!(!copy.contains("private provider detail"));
    }

    #[test]
    fn sidebar_footer_exposes_account_card_and_sync_truth() {
        let rt = mount(sidebar_view, (SIDEBAR_WIDTH, 720.0));
        let tree = rt.accessibility_json();
        assert_node(&tree, "sidebar-account-card");
        assert_node(&tree, "sidebar-sync");
        let sync = find_node(&tree, "sidebar-sync").expect("sync node");
        assert_ne!(sync["label"], "Sync");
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
