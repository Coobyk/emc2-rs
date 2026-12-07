#![forbid(unsafe_code)]

pub mod backend;
pub mod compose;
pub mod datetime_picker;
pub mod dialogs;
pub mod downloads;
pub mod icons;
pub mod imap_watch;
pub mod mail_list;
mod notifications;
mod provider_marks;
pub mod reader;
pub mod settings;
pub mod shell;
pub mod state;
pub mod theme;
pub mod workspace;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use backend::{BackendBridge, BackendEvent, ProfileConfig, StateSnapshot, default_profile_dir};
use emc2_core::Provider;
use rune::{AppSpec, CloseResponse, Color, Cx, El, TextStyle, Tx, col, el, row, text};
use state::{
    AppState, AppToast, BackendCommand, ComposeState, DialogKind, MailView, NavRoute,
    OutboxCancelCompletion, ReadingLayout, SettingsSection, ShellPreferenceStore, ToastKind,
    WindowControlStyle, WorkView,
};
use theme::{AppearanceMode, Emc2Theme, TOOLBAR_HEIGHT};

static PROFILE: OnceLock<ProfileConfig> = OnceLock::new();
static BACKEND: Mutex<Option<BackendBridge>> = Mutex::new(None);
static NEXT_NOTICE_ID: AtomicU64 = AtomicU64::new(1 << 62);
static TRAY: Mutex<Option<rune::Tray>> = Mutex::new(None);
static PROFILE_ORIGIN: OnceLock<ProfileOrigin> = OnceLock::new();

pub(crate) fn active_profile_dir() -> Option<PathBuf> {
    match PROFILE.get() {
        Some(ProfileConfig::IsolatedProfile(path)) => Some(path.clone()),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProfileOrigin {
    /// Safe synthetic startup used unless a real profile is explicitly selected.
    #[default]
    Demo,
    /// The operating-system default profile selected by the `default` sentinel.
    DefaultSentinel,
    /// An explicitly supplied profile path.
    ExplicitPath,
}

type SceneEntry = (&'static str, fn(&mut AppState));

const DEFAULT_WIDTH: f32 = 1440.0;

const SCENES: &[SceneEntry] = &[
    ("inbox", scene_inbox),
    ("reader", scene_reader),
    ("compose", scene_compose),
    ("today", scene_today),
    ("calendar", scene_calendar),
    ("settings", scene_settings),
    ("command-palette", scene_command_palette),
    ("privacy", scene_privacy),
    ("light", scene_light),
];

fn linux_local_key_warning(theme: &Emc2Theme) -> El {
    row()
        .key("linux-local-key-warning")
        .label("Linux credential fallback warning")
        .w_full()
        .h(30.0)
        .px(12.0)
        .center_y()
        .fill(theme.warning_soft)
        .child(
            text("Linux credential fallback active: the mail key is protected only by file permissions.")
                .font(TextStyle::new(12.0, 550.0))
                .color(theme.warning)
                .truncate(),
        )
}

pub fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    let theme = Emc2Theme::resolve(&state.theme, cx.system_dark());
    let kit = theme.to_kit();
    cx.foreground(theme.text);
    cx.set_titlebar(rune::Titlebar::new(TOOLBAR_HEIGHT).controls(
        cfg!(target_os = "macos") || state.window_controls == WindowControlStyle::Windows,
    ));
    cx.caption_color(theme.bg);
    let viewport_size = cx
        .layout_size("app-root")
        .map_or((DEFAULT_WIDTH, 900.0), |size| (size[0], size[1]));
    let window_width = viewport_size.0;

    let narrow = window_width < 760.0;
    let settings_open = matches!(state.route, NavRoute::Settings(_));
    let content_route = match state.route {
        NavRoute::Settings(_) => state
            .settings_return_route
            .filter(|route| !matches!(route, NavRoute::Settings(_)))
            .unwrap_or(NavRoute::Work(WorkView::Today)),
        route => route,
    };

    let content = match content_route {
        NavRoute::Mail(MailView::Drafts) => compose::view_drafts_page(state, &theme, &kit),
        NavRoute::Mail(MailView::Scheduled) => compose::view_scheduled_page(state, &theme, &kit),
        NavRoute::Mail(_) => {
            let split_reader = state.open_mail_id.is_some()
                && state.reading_layout == ReadingLayout::Split
                && window_width >= 1200.0;
            if split_reader {
                let list_width = theme::mail_list_width(window_width, state.theme.font_scale);
                row()
                    .key("mail-split")
                    .w_full()
                    .h_full()
                    .min_h(0.0)
                    .child(
                        mail_list::view_mail_list(state, &theme, &kit, true)
                            .w(list_width)
                            .h_full()
                            .min_h(0.0),
                    )
                    .child(el().key("mail-split-line").w(1.0).h_full().fill(theme.line))
                    .child(
                        reader::view_reader(state, &theme, &kit, false)
                            .grow(1.0)
                            .min_w(0.0)
                            .h_full()
                            .min_h(0.0),
                    )
            } else if state.open_mail_id.is_some() {
                reader::view_reader(state, &theme, &kit, true)
                    .w_full()
                    .h_full()
                    .min_w(0.0)
                    .min_h(0.0)
            } else {
                mail_list::view_mail_list(state, &theme, &kit, false)
                    .w_full()
                    .h_full()
                    .min_w(0.0)
                    .min_h(0.0)
            }
        }
        NavRoute::Work(work_view) => workspace::view_workspace(state, &theme, &kit, work_view),
        NavRoute::Settings(section) => settings::view_settings(state, &theme, &kit, section),
    };

    let mut base = row()
        .key("app-root")
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(theme.bg)
        .on_window_focus(|s: &mut AppState, focused, _| {
            s.window_focused = focused;
        })
        .on_key(|s: &mut AppState, ev, tx| {
            let key = ev.key.clone();
            let offer_mail = (key == rune::Key::Escape && s.offer_times.open)
                .then(|| s.offer_times.mail_id.clone())
                .flatten();
            let handled = s.handle_key_shortcut(key.clone(), ev.mods);
            if handled && matches!(key, rune::Key::Function(6)) {
                tx.focus(s.focus_key_for_region(), true);
            }
            if handled
                && key == rune::Key::Escape
                && !s.offer_times.open
                && let Some(mail_id) = offer_mail
            {
                tx.focus(format!("offer-times-toggle-{mail_id}"), true);
            }
            handled
        });
    if !narrow && state.sidebar_open {
        base = base.child(shell::view_sidebar(state, &theme, &kit, cx.is_maximized()));
    }
    let chrome_insets = cx.chrome_insets();
    let mut toolbar = shell::view_toolbar(state, &theme, &kit, narrow, cx.is_maximized());
    if cfg!(target_os = "macos") && (narrow || !state.sidebar_open) {
        toolbar = toolbar.pl(20.0 + chrome_insets.leading);
    }
    if state.window_controls == WindowControlStyle::Windows {
        toolbar = toolbar.pr(12.0 + chrome_insets.trailing);
    }
    let mut main_column = col()
        .key("main-column")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .child(toolbar);
    if state.linux_local_key_fallback {
        main_column = main_column.child(linux_local_key_warning(&theme));
    }
    let base = base.child(
        main_column.child(
            shell::wrap_viewport_with_inset(
                content,
                &theme,
                state.sidebar_open,
                window_width,
                state.frame_inset,
            )
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0),
        ),
    );
    let mut overlays = Vec::new();
    if narrow && state.mobile_sidebar_open {
        overlays.push(mobile_sidebar_overlay(state, &theme, &kit));
    }
    if state.search_options_open {
        let mut filter_layer = Vec::new();
        overlays.push(shell::search_options_popover(
            state,
            &theme,
            &kit,
            &mut filter_layer,
        ));
        overlays.extend(filter_layer);
    }
    if settings_open && let NavRoute::Settings(section) = state.route {
        overlays.push(settings_overlay(state, &theme, &kit, section));
    }
    overlays.extend(workspace::take_workspace_modal_layer());
    overlays.extend(dialogs::view_overlays(state, &theme, &kit, viewport_size));
    overlays.extend(settings::theme_editor::view_theme_overlays(
        state, &theme, &kit,
    ));
    rune_kit::root(base, overlays).on_window_focus(|state: &mut AppState, focused, _| {
        if !focused && state.menu_anchor.is_some() {
            dialogs::close_dialog(state);
        }
    })
}

fn close_settings_action(state: &mut AppState) {
    settings::reset_settings_ui();
    state.close_settings();
}

fn close_mobile_sidebar(state: &mut AppState) {
    state.mobile_sidebar_open = false;
    state.focus_region = state::ShellRegion::List;
}

fn mobile_sidebar_overlay(state: &AppState, theme: &Emc2Theme, kit: &rune_kit::Kit) -> El {
    el().key("mobile-sidebar-overlay")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(
            el().key("mobile-sidebar-backdrop")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(Color::BLACK.alpha(0.32))
                .on_background_press(close_mobile_sidebar),
        )
        .child(
            el().key("mobile-sidebar-drawer")
                .absolute(0.0, 0.0)
                .h_full()
                .fill(theme.surface)
                .shadow(18.0, 34.0, Color::BLACK.alpha(0.28))
                .child(shell::view_sidebar(state, theme, kit, false)),
        )
}

fn settings_overlay(
    state: &AppState,
    theme: &Emc2Theme,
    kit: &rune_kit::Kit,
    section: SettingsSection,
) -> El {
    let panel = col()
        .key("settings-dialog")
        .role("dialog")
        .label("Settings")
        .w(920.0)
        .max_w(920.0)
        .h(680.0)
        .max_h(680.0)
        .radius(crate::theme::RADIUS_PANE)
        .fill(theme.surface)
        .border(1.0, theme.control_border)
        .shadow(
            14.0,
            38.0,
            Color::BLACK.alpha(if theme.is_dark { 0.46 } else { 0.2 }),
        )
        .clip_rounded(crate::theme::RADIUS_PANE)
        .child(
            row()
                .key("settings-dialog-header")
                .w_full()
                .h(42.0)
                .pl(16.0)
                .pr(10.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], theme.line_subtle)
                .child(
                    text("Settings")
                        .font(kit.ty.ui_medium)
                        .color(theme.text)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(
                    el().key("settings-close")
                        .label("Close settings")
                        .size(30.0, 30.0)
                        .center()
                        .radius(crate::theme::RADIUS_CONTROL)
                        .hover_fill(theme.hover)
                        .press_fill(theme.selected)
                        .focusable(true)
                        .child(rune::icon(&icons::CLOSE, 14.0).color(theme.text_muted))
                        .on_press(close_settings_action),
                ),
        )
        .child(
            settings::view_settings(state, theme, kit, section)
                .grow(1.0)
                .min_h(0.0)
                .w_full(),
        )
        .modal(true, close_settings_action);

    el().key("settings-overlay")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(
            el().key("settings-scrim")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(theme.bg.alpha(0.52))
                .on_background_press(close_settings_action),
        )
        .child(
            col()
                .key("settings-center")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .padding(18.0)
                .center()
                .child(panel),
        )
}

fn open_app_url(_state: &mut AppState, url: &str, _tx: &mut Tx) {
    if let Some(click) = rune_notify::click_from_url(url) {
        notifications::handle_notification_click(click);
    }
}

pub fn run() {
    install_app_icon();
    rune::url_schemes(["emc2"]);
    if !headless_requested() && !rune::single_instance("com.emc2.mail") {
        return;
    }
    let (profile, origin) = command_line_profile();
    let _ = PROFILE.set(profile);
    let _ = PROFILE_ORIGIN.set(origin);
    let app = rune::App::new(app_spec())
        .titlebar(rune::Titlebar::new(TOOLBAR_HEIGHT).controls(cfg!(target_os = "macos")))
        .keep_running()
        .on_close_request(emc2_close_request)
        .on_open_url(open_app_url);
    notifications::install_app_handle(app.handle());
    notifications::register_notifications();
    if !headless_requested() && !cfg!(target_os = "macos") {
        install_tray(&app);
    }
    app.run();
}

fn emc2_close_request(state: &mut AppState, _tx: &mut Tx) -> CloseResponse {
    if state.close_guarded_unsaved_work() {
        state.close_confirmation_open = true;
        CloseResponse::Defer
    } else {
        CloseResponse::Close
    }
}

fn tray_menu() -> Vec<rune::TrayItem> {
    vec![
        rune::TrayItem::action("open", "Open Emc²"),
        rune::TrayItem::Separator,
        rune::TrayItem::action("quit", "Quit"),
    ]
}

fn tray_icon_pixels() -> (u32, Vec<u8>) {
    let size = if cfg!(target_os = "linux") { 22 } else { 32 };
    let decoded = rune::image::png_rgba8(include_bytes!("../assets/icon.png"));
    if let Ok(icon) = decoded {
        let resized =
            image::imageops::resize(&icon, size, size, image::imageops::FilterType::Lanczos3);
        return (size, resized.into_raw());
    }
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&[42, 103, 242, 255]);
    }
    (size, rgba)
}

fn tray_icon() -> rune::TrayIcon {
    let (size, rgba) = tray_icon_pixels();
    rune::TrayIcon::rgba(size, size, rgba)
}

fn install_tray(app: &rune::App<AppState>) {
    let handle = app.handle();
    let spec = rune::TraySpec::new("dev.emc2.mail", "Emc²", tray_icon())
        .tooltip("Emc²")
        .menu(tray_menu());
    match rune::Tray::new(spec, move |event| match event {
        rune::TrayEvent::Activate { .. } => handle.open(),
        rune::TrayEvent::Menu(id) if id == "open" => handle.open(),
        rune::TrayEvent::Menu(id) if id == "quit" => handle.quit(),
        rune::TrayEvent::Menu(_) => {}
        _ => {}
    }) {
        Ok(tray) => {
            if let Ok(mut slot) = TRAY.lock() {
                *slot = Some(tray);
            }
        }
        Err(error) => {
            tracing::debug!("System tray unavailable; continuing without it: {error}");
        }
    }
}

fn install_app_icon() {
    const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");
    if let Err(error) = rune::set_app_icon(ICON_PNG.to_vec()) {
        tracing::warn!("Unable to install the Emc² application icon: {error}");
    }
}

fn app_spec() -> AppSpec<AppState> {
    AppSpec {
        title: "Emc²",
        size: (1440.0, 900.0),
        min_size: Some((900.0, 560.0)),
        init: init_app_state,
        view,
        scenes: SCENES,
        setup: Some(setup_backend),
        poll: Some(poll_backend),
        on_key: Some(app_key),
        ..AppSpec::new("Emc²", (1440.0, 900.0), init_app_state, view)
    }
}

fn migrate_default_user_data(target: &Path) -> Result<(), String> {
    let Some(app_data) = target.parent() else {
        return Ok(());
    };
    emc2_store::migrate_legacy_user_data(app_data, target)
        .map(|_| ())
        .map_err(|error| format!("Unable to migrate the previous Emc² profile: {error}"))
}

fn init_app_state() -> AppState {
    if headless_requested() {
        return finalize_app_state(AppState::demo());
    }
    let profile = PROFILE.get().cloned().unwrap_or_default();
    let ProfileConfig::IsolatedProfile(path) = profile else {
        return finalize_app_state(AppState::demo());
    };
    if PROFILE_ORIGIN.get().copied().unwrap_or_default() == ProfileOrigin::DefaultSentinel
        && let Err(error) = migrate_default_user_data(&path)
    {
        return finalize_app_state(profile_error_state(error));
    }
    match BackendBridge::connect(&ProfileConfig::IsolatedProfile(path.clone())) {
        Ok(Some(bridge)) => match bridge.initial_state() {
            Ok(mut state) => {
                state.profile_mode_label = match PROFILE_ORIGIN.get().copied().unwrap_or_default() {
                    ProfileOrigin::Demo => "Demo profile".into(),
                    ProfileOrigin::DefaultSentinel => "Default encrypted profile".into(),
                    ProfileOrigin::ExplicitPath => "Explicit encrypted profile".into(),
                };
                if let Ok(mut slot) = BACKEND.lock() {
                    *slot = Some(bridge);
                }
                finalize_app_state(state)
            }
            Err(error) => finalize_app_state(profile_error_state(format!(
                "Unable to load the selected profile: {error}",
            ))),
        },
        Ok(None) => finalize_app_state(AppState::demo()),
        Err(error) => finalize_app_state(profile_error_state(format!(
            "Unable to open the selected profile: {error}",
        ))),
    }
}

fn finalize_app_state(mut state: AppState) -> AppState {
    state.install_shell_preferences(ShellPreferenceStore::open("dev.emc2.mail"));
    state.custom_notification_sound = active_profile_dir()
        .as_deref()
        .and_then(notifications::existing_notification_sound)
        .is_some();
    if !state.custom_notification_sound
        && state.notifications.sound == emc2_core::NotificationSound::Custom
    {
        state.notifications.sound = emc2_core::NotificationSound::System;
    }
    state
}

fn profile_error_state(message: String) -> AppState {
    let mut state = AppState::empty();
    state.demo_mode = false;
    state.status_note = Some(message);
    state
}

fn command_line_profile() -> (ProfileConfig, ProfileOrigin) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let value = if arg == "--profile" {
            index += 1;
            args.get(index).cloned()
        } else {
            arg.strip_prefix("--profile=").map(str::to_string)
        };
        if let Some(value) = value {
            if value == "default" {
                return (
                    ProfileConfig::IsolatedProfile(default_profile_dir()),
                    ProfileOrigin::DefaultSentinel,
                );
            }
            if !value.trim().is_empty() {
                return (
                    ProfileConfig::IsolatedProfile(PathBuf::from(value)),
                    ProfileOrigin::ExplicitPath,
                );
            }
        }
        index += 1;
    }
    match std::env::var("MAIL_DATA_DIR")
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        Some(value) if value == "default" => (
            ProfileConfig::IsolatedProfile(default_profile_dir()),
            ProfileOrigin::DefaultSentinel,
        ),
        Some(value) => (
            ProfileConfig::IsolatedProfile(PathBuf::from(value)),
            ProfileOrigin::ExplicitPath,
        ),
        None => (ProfileConfig::Demo, ProfileOrigin::Demo),
    }
}

fn headless_requested() -> bool {
    const HEADLESS_FLAGS: &[&str] = &[
        "--scene",
        "--list-scenes",
        "--snap",
        "--frames",
        "--script",
        "--tree",
        "--html",
    ];
    std::env::args().skip(1).any(|arg| {
        HEADLESS_FLAGS
            .iter()
            .any(|flag| arg == *flag || arg.starts_with(&format!("{flag}=")))
    })
}

fn with_backend<T>(f: impl FnOnce(&BackendBridge) -> T) -> Option<T> {
    BACKEND.lock().ok()?.as_ref().map(f)
}

fn setup_backend(state: &mut AppState, waker: rune::Waker) {
    state.install_image_cache(waker.clone());
    with_backend(|bridge| bridge.set_waker(waker));
}

fn app_key(state: &mut AppState, event: &rune::KeyEvent, tx: &mut Tx) -> bool {
    let key = event.key.clone();
    let handled = state.handle_key_shortcut(key.clone(), event.mods);
    if handled && matches!(key, rune::Key::Function(6)) {
        tx.focus(state.focus_key_for_region(), true);
    }
    handled
}

const GMAIL_BROWSER_OPEN_ERROR: &str = "Could not open the browser for Google sign-in.";

fn gmail_oauth_browser_open_failed(state: &mut AppState, error: impl std::fmt::Display) {
    state.status_note = Some(GMAIL_BROWSER_OPEN_ERROR.into());
    push_backend_toast(
        state,
        ToastKind::Error,
        format!("Could not open the system browser: {error}"),
    );
    state
        .pending_commands
        .push(BackendCommand::CancelGmailOAuth);
}

fn poll_backend(state: &mut AppState, time: f64, tx: &mut Tx) -> bool {
    let mut shell_changed = state.poll_shell(time as f32);
    let custom_sound_inactive = state.notifications.sound != emc2_core::NotificationSound::Custom
        || !state.custom_notification_sound;
    let sound_expired = state
        .notification_sound_started_at
        .is_some_and(|started| started.elapsed() >= std::time::Duration::from_secs(30));
    if state.notification_sound_player.is_some() && (custom_sound_inactive || sound_expired) {
        if let Some(player) = state.notification_sound_player.take() {
            player.pause();
        }
        state.notification_sound_started_at = None;
        shell_changed = true;
    }
    for id in notifications::drain_notification_clicks() {
        if state.notifications.open_mail && state.messages.iter().any(|mail| mail.id == id) {
            state.open_mail(&id);
            shell_changed = true;
        }
    }
    if state.notification_delivery_changed() {
        notifications::close_desktop_notifications();
    }
    shell_changed |= state.persist_shell_preferences_if_changed();
    let commands = state.drain_pending_commands();
    let Some((failed, events, snapshot)) = with_backend(|bridge| {
        let mut failed = 0usize;
        for command in commands {
            if bridge.send(command).is_err() {
                failed += 1;
            }
        }
        (failed, bridge.drain_events(), bridge.take_snapshot())
    }) else {
        // Demo and headless scenes intentionally have no backend worker. Complete
        // their synthetic sends through the same acknowledgement path instead of
        // leaving a frozen composer pending forever.
        let demo_changed = state.finish_demo_pending_sends() | state.finish_demo_mail_mutations();
        let scopes_released = !state.active_action_scopes.is_empty();
        state.active_action_scopes.clear();
        state.pending_scope_success.clear();
        return shell_changed || demo_changed || scopes_released;
    };

    let mut changed = failed > 0 || shell_changed;
    if failed > 0 {
        state.status_note = Some("The backend stopped before every change could be saved.".into());
    }
    for event in events {
        match event {
            BackendEvent::SecretReadyForClipboard { label, secret } => {
                changed = true;
                let _copy = tx.copy_secret(secret, std::time::Duration::from_secs(90));
                let message = format!("{label} copied to clipboard");
                state.status_note = Some(message.clone());
                push_backend_toast(state, ToastKind::Success, message);
            }
            BackendEvent::GmailOAuthStarted { url } => {
                changed = true;
                let open = tx.open_url_then(&url, |state: &mut AppState, result, _| {
                    if let Err(error) = result {
                        gmail_oauth_browser_open_failed(state, error);
                    }
                });
                if let Err(error) = open {
                    gmail_oauth_browser_open_failed(state, error);
                } else {
                    state.status_note = Some("Finish Google sign-in in the browser.".into());
                }
            }
            event => {
                changed |= apply_backend_event(state, event);
            }
        }
    }
    if let Some(snapshot) = snapshot {
        apply_snapshot(state, snapshot);
        changed = true;
    }
    changed
}

fn outbox_cancel_completion_copy(completion: OutboxCancelCompletion) -> (&'static str, ToastKind) {
    if completion.send_unknown {
        (
            if completion.composer_preserved {
                "Draft restored in Drafts; the open composer was preserved. Check your provider before resending an unknown outcome."
            } else {
                "Draft restored. Check your provider before resending an unknown outcome."
            },
            ToastKind::Warning,
        )
    } else if completion.composer_preserved {
        (
            "Draft restored in Drafts; the open composer was preserved.",
            ToastKind::Warning,
        )
    } else if completion.schedule_only {
        (
            "Schedule cancelled. The exact draft is saved in Drafts.",
            ToastKind::Success,
        )
    } else {
        (
            "Send cancelled before submission. Exact draft restored.",
            ToastKind::Success,
        )
    }
}

fn apply_backend_event(state: &mut AppState, event: BackendEvent) -> bool {
    match event {
        BackendEvent::ScopedActionFinished { scope, ok } => {
            state.finish_scoped_action(&scope);
            let copy = state.pending_scope_success.remove(&scope);
            if ok && let Some(copy) = copy {
                push_backend_toast(state, ToastKind::Success, copy);
            }
            if let crate::state::ActionScope::Account(account_id) = &scope
                && state.pending_rename_account.as_deref() == Some(account_id.as_str())
            {
                state.pending_rename_account = None;
                if ok {
                    state.connect_form.name.replace_text("");
                    state.connect_form.error = None;
                    crate::settings::close_rename_form();
                } else {
                    state.connect_form.error = Some("Could not rename account. Try again.".into());
                }
            }
        }
        BackendEvent::ConnectAccountFinished { error } => {
            state.connect_form.pending = false;
            let calendar_connect = state.google_calendar_connect_pending.take().is_some();
            match error {
                Some(error) => {
                    state.connect_form.error = Some(error.clone());
                    state.status_note = Some(if calendar_connect {
                        "Google Calendar connection failed.".into()
                    } else {
                        "Account connection failed.".into()
                    });
                    if state.dialog != Some(DialogKind::ConnectAccount) {
                        push_backend_toast(state, ToastKind::Error, error);
                    }
                }
                None => {
                    state.connect_form = Default::default();
                    if state.dialog == Some(DialogKind::ConnectAccount) {
                        state.dialog = None;
                    }
                    state.status_note = Some(if calendar_connect {
                        "Google Calendar connected.".into()
                    } else {
                        "Account connected. Syncing mail…".into()
                    });
                }
            }
        }
        BackendEvent::GmailOAuthCancelled => {
            if state.connect_form.provider == Provider::Gmail {
                state.connect_form.pending = false;
                state.connect_form.error = None;
                if state.status_note.as_deref() != Some(GMAIL_BROWSER_OPEN_ERROR) {
                    state.status_note = Some("Google sign-in was cancelled.".into());
                }
            }
        }
        BackendEvent::GmailOAuthStarted { .. } => {
            // poll_backend opens this URL because backend workers intentionally
            // have no access to the platform Tx/browser bridge.
        }
        BackendEvent::SyncStarted => {
            state.syncing = true;
            state.status_note = Some("Syncing mail…".into());
        }
        BackendEvent::SentSyncFinished {
            failed,
            refresh_failed,
            notice,
            ..
        } => {
            state.sent_sync_pending = false;
            state.sent_sync_accounts.clear();
            let notify = state.sent_sync_notice_pending && notice;
            state.sent_sync_notice_pending = false;
            if notify {
                if failed {
                    let message = if refresh_failed {
                        "Some Sent imports failed, and the cached mail could not be refreshed."
                    } else {
                        "Some Sent imports failed. Existing cached mail remains available."
                    };
                    push_backend_toast(state, ToastKind::Error, message.to_string());
                } else {
                    push_backend_toast(
                        state,
                        ToastKind::Success,
                        "Sent cache refreshed.".to_string(),
                    );
                    if refresh_failed {
                        push_backend_toast(
                            state,
                            ToastKind::Error,
                            "Sent cache refreshed. Inbox refresh failed. Refresh the inbox separately."
                                .to_string(),
                        );
                    }
                }
            }
        }
        BackendEvent::NewMailArrived(mails) => {
            notifications::notify_new_mail_batch(state, &mails);
        }
        BackendEvent::NotificationSoundFinished {
            imported,
            reset,
            result,
        } => {
            state.notification_audio_busy = false;
            match result {
                Ok(present) => {
                    state.custom_notification_sound = present;
                    settings::set_notification_audio_error(None);
                    if imported {
                        if let Some(player) = state.notification_sound_player.take() {
                            player.pause();
                        }
                        state.notification_sound_started_at = None;
                    }
                    if imported && present {
                        state.notifications.sound = emc2_core::NotificationSound::Custom;
                        state.status_note = Some("Custom notification audio selected.".into());
                    } else if !present && reset {
                        state.notifications = emc2_core::NotificationPreferences::default();
                    } else if !present
                        && state.notifications.sound == emc2_core::NotificationSound::Custom
                    {
                        state.notifications.sound = emc2_core::NotificationSound::System;
                    }
                }
                Err(error) => {
                    settings::set_notification_audio_error(Some(error.clone()));
                    state.status_note = Some("Notification audio could not be changed.".into());
                    push_backend_toast(state, ToastKind::Error, error);
                }
            }
        }
        BackendEvent::SyncFinished {
            accounts,
            messages,
            last_sync,
            error,
        } => {
            state.syncing = false;
            if let Some(last_sync) = last_sync {
                state.last_sync = Some(last_sync);
            }
            state.status_note = Some(match error {
                Some(error) => format!("Sync failed: {error}"),
                None => format!("Sync complete: {messages} messages across {accounts} accounts"),
            });
        }
        BackendEvent::MailSaveFinished {
            mail_id,
            account_id,
            result,
            provider_attempted,
            fingerprint,
        } => {
            let key = (mail_id.clone(), account_id.clone());
            let action_command = state.pending_mail_action_commands.remove(&key);
            let success_notice = state.pending_mail_success_notices.remove(&key);
            let undo_spec = state.pending_mail_undo_specs.remove(&key);
            let error_style = state.pending_mail_error_styles.remove(&key);
            let was_bulk =
                state.record_bulk_mail_result(&mail_id, &account_id, &result, provider_attempted);
            state.mail_mutations.remove(&key);
            if state.pending_undo_key.as_ref() == Some(&key) {
                state.pending_undo_key = None;
            }
            let individual_trash = matches!(
                action_command,
                Some(BackendCommand::SaveMailBulkAction {
                    action: crate::state::BulkMailAction::Trash,
                    ..
                })
            );
            match result {
                Ok(()) => {
                    if let Some(success_notice) = success_notice {
                        let undo_action = undo_spec.and_then(|spec| {
                            let fingerprint = fingerprint?;
                            Some(match spec {
                                crate::state::PendingUndoCompletion::Pin { previous } => {
                                    crate::state::UndoAction::Pin {
                                        mail_id: mail_id.clone(),
                                        account_id: account_id.clone(),
                                        previous,
                                        fingerprint,
                                    }
                                }
                                crate::state::PendingUndoCompletion::Snooze { previous } => {
                                    crate::state::UndoAction::Snooze {
                                        mail_id: mail_id.clone(),
                                        account_id: account_id.clone(),
                                        previous,
                                        fingerprint,
                                    }
                                }
                                crate::state::PendingUndoCompletion::Handled { previous } => {
                                    crate::state::UndoAction::Handled {
                                        mail_id: mail_id.clone(),
                                        account_id: account_id.clone(),
                                        previous,
                                        fingerprint,
                                    }
                                }
                            })
                        });
                        push_backend_toast_with_undo(
                            state,
                            ToastKind::Success,
                            success_notice,
                            undo_action,
                        );
                    }
                    if individual_trash
                        && !was_bulk
                        && state.open_mail_id.as_deref() == Some(mail_id.as_str())
                    {
                        state.close_reader();
                    }
                }
                Err(error) => {
                    if !was_bulk {
                        let copy = match error_style {
                            Some(crate::state::MailErrorStyle::TrashProvider) => {
                                format!("{error} Check your provider before trying again.")
                            }
                            Some(crate::state::MailErrorStyle::UndoUnconfirmed) => {
                                format!(
                                    "Undo was not confirmed and was not retried. Refresh mail before acting again. {error}"
                                )
                            }
                            _ if individual_trash => {
                                format!("{error} Check your provider before trying again.")
                            }
                            _ => error,
                        };
                        push_backend_toast(state, ToastKind::Error, copy);
                    }
                }
            }
        }
        BackendEvent::OpenedMailReadFinished {
            mail_id,
            account_id,
            remote_id,
            result,
            refresh_failed,
        } => {
            state.finish_opened_mail_read(&mail_id, &account_id, &remote_id, result);
            if refresh_failed {
                push_backend_toast(
                    state,
                    ToastKind::Error,
                    "Email marked as read. Inbox refresh failed. Refresh the inbox separately."
                        .to_string(),
                );
            }
        }
        BackendEvent::DraftSaveFinished {
            client_draft_id,
            result,
        } => match result {
            Ok(draft) => state.reconcile_saved_draft(&client_draft_id, &draft),
            Err(error) => {
                state.note_draft_save_failure(&client_draft_id, &error);
                state.status_note = Some("Draft could not be saved.".into());
                push_backend_toast(
                    state,
                    ToastKind::Error,
                    format!("Draft could not be saved: {error}"),
                );
            }
        },
        BackendEvent::ConversationExpansionFinished {
            mail_id,
            account_id,
            result,
        } => {
            state.finish_conversation_expansion(&mail_id, &account_id, result);
        }
        BackendEvent::ForwardFinished {
            mail_id,
            account_id,
            request_id,
            result,
        } => {
            state.finish_forward_preparation(&mail_id, &account_id, request_id, result);
        }
        BackendEvent::EventInvitationFinished(result) => match result {
            Ok(draft) => {
                state.open_composer(ComposeState::from_draft(&draft));
                state.status_note =
                    Some("Draft prepared. Review it and press Send to notify attendees.".into());
            }
            Err(error) => {
                push_backend_toast(state, ToastKind::Error, error);
            }
        },
        BackendEvent::InvitationReplyFinished(result) => match result {
            Ok(draft) => {
                state.open_composer(ComposeState::from_draft(&draft));
                state.status_note = Some(
                    "Response saved locally. Review the reply draft and press Send to notify the organizer.".into(),
                );
            }
            Err(error) => {
                push_backend_toast(state, ToastKind::Error, error);
            }
        },
        BackendEvent::CalendarMessageApplied(result) => match result {
            Ok(_) => {
                state.status_note =
                    Some("Calendar message applied to the matching local event.".into());
            }
            Err(error) => {
                push_backend_toast(state, ToastKind::Error, error);
            }
        },
        BackendEvent::OutboxEnqueueFinished {
            client_outbox_id,
            result,
        } => {
            let error = result.as_ref().err().cloned();
            state.apply_outbox_enqueue_result(&client_outbox_id, result);
            if let Some(error) = error {
                state.status_note = Some("Send was not queued.".into());
                push_backend_toast(
                    state,
                    ToastKind::Error,
                    format!("Send was not queued: {error}"),
                );
            }
        }
        BackendEvent::OutboxCancelFinished {
            requested_outbox_id,
            outbox_id,
            result,
        } => match state.apply_outbox_cancel_result(&requested_outbox_id, &outbox_id, result) {
            Ok(completion) => {
                let (message, kind) = outbox_cancel_completion_copy(completion);
                state.status_note = Some(message.into());
                push_backend_toast(state, kind, message.into());
            }
            Err(error) => {
                state.status_note = Some("This send could not be undone.".into());
                push_backend_toast(state, ToastKind::Error, error);
            }
        },
        BackendEvent::OutboxUpdated(outbox) => {
            let newly_missed = notifications::track_newly_missed_schedules(
                &outbox,
                state.now_ms(),
                &mut state.notified_missed_schedule_keys,
            );
            if newly_missed > 0 {
                notifications::play_missed_schedule_sound(state);
                let _ = notifications::post_missed_schedule(&state.notifications, newly_missed);
            }
            if state.outbox != outbox {
                state.reconcile_canonical_outbox(outbox);
            }
        }
        BackendEvent::McpStatus { endpoint, error } => {
            state.mcp.endpoint = endpoint.clone();
            state.status_note = match error {
                Some(error) => Some(format!("Local MCP unavailable: {error}")),
                None if endpoint.is_some() => Some("Local MCP is running on loopback.".into()),
                None => Some("Local MCP is off.".into()),
            };
        }
        BackendEvent::AttachmentDownloadFinished {
            key,
            cancelled,
            error,
        } => {
            state.attachment_downloads_busy.remove(&key);
            if let Some(error) = error {
                push_backend_toast(state, ToastKind::Error, error.clone());
                state.status_note = Some(error);
            } else if cancelled {
                state.status_note = Some("Attachment download cancelled.".into());
            }
        }
        BackendEvent::RemoteImageLoaded { src, result } => {
            state.receive_remote_image(&src, result);
        }
        BackendEvent::LogoLoaded { domain, result } => {
            state.receive_logo_image(&domain, result);
        }
        BackendEvent::LogoSyncFinished(summary) => {
            state.logo_scan_busy = false;
            let plural = if summary.total == 1 {
                "domain"
            } else {
                "domains"
            };
            let failed = if summary.failed == 0 {
                String::new()
            } else {
                format!(", {} failed", summary.failed)
            };
            push_backend_toast(
                state,
                ToastKind::Success,
                format!(
                    "Logos scanned: {} company {}, {} found, {} not in the library{}.",
                    summary.total, plural, summary.found, summary.missing, failed
                ),
            );
        }
        BackendEvent::AiSortStatusUpdated(status) => {
            state.ai_sort = status;
        }
        BackendEvent::BackupExportFinished(result) => {
            state.backup_busy = false;
            match result {
                Ok(digest) => {
                    state.backup_error = None;
                    state.backup_notice = Some(format!("Backup exported. SHA-256 {digest}"));
                }
                Err(error) => {
                    state.backup_notice = None;
                    state.backup_error = Some(error);
                }
            }
        }
        BackendEvent::BackupPreviewFinished(result) => {
            state.backup_busy = false;
            match result {
                Ok(preview) => {
                    state.backup_error = None;
                    state.backup_notice = Some("Backup preview ready.".into());
                    state.backup_preview = Some(preview);
                }
                Err(error) => {
                    state.backup_notice = None;
                    state.backup_error = Some(error);
                }
            }
        }
        BackendEvent::BackupImportFinished(result) => {
            state.backup_busy = false;
            match result {
                Ok(message) => {
                    state.backup_error = None;
                    state.backup_notice = Some(message);
                    state.backup_preview = None;
                }
                Err(error) => {
                    state.backup_notice = None;
                    state.backup_error = Some(error);
                }
            }
        }
        BackendEvent::SecretReadyForClipboard { .. } => {}
        BackendEvent::AgentGrantNotice(result) => {
            let (kind, message): (ToastKind, String) = match result {
                Ok(message) => (ToastKind::Success, message),
                Err(message) => (ToastKind::Error, message),
            };
            state.status_note = Some(message.clone());
            push_backend_toast(state, kind, message);
        }
        BackendEvent::OpenCodeSetupFinished { grant_id, result } => {
            use emc2_core::OpenCodeSetupResult;
            let (kind, message): (ToastKind, String) = match result {
                OpenCodeSetupResult::Saved => {
                    if state.opencode_replace_confirmation.as_deref() == Some(grant_id.as_str()) {
                        state.opencode_replace_confirmation = None;
                    }
                    (
                        ToastKind::Success,
                        "OpenCode config saved. Restart OpenCode and run `opencode mcp list`."
                            .into(),
                    )
                }
                OpenCodeSetupResult::ConfirmReplace => {
                    state.opencode_setup_saved_id = None;
                    state.opencode_replace_confirmation = Some(grant_id.clone());
                    (
                        ToastKind::Warning,
                        "OpenCode already has a different emc2 entry. Review replacement before continuing.".into(),
                    )
                }
                OpenCodeSetupResult::Cancelled => {
                    state.opencode_setup_saved_id = None;
                    state.opencode_replace_confirmation = None;
                    (ToastKind::Info, "OpenCode setup cancelled.".into())
                }
                OpenCodeSetupResult::Manual => {
                    state.opencode_setup_saved_id = None;
                    state.opencode_replace_confirmation = None;
                    (
                        ToastKind::Warning,
                        "OpenCode automatic setup is unavailable for this config location; use manual setup.".into(),
                    )
                }
                OpenCodeSetupResult::Failed => {
                    state.opencode_setup_saved_id = None;
                    state.opencode_replace_confirmation = None;
                    (
                        ToastKind::Error,
                        "OpenCode config was not changed. Use manual setup or fix the config file."
                            .into(),
                    )
                }
            };
            state.status_note = Some(message.clone());
            push_backend_toast(state, kind, message);
        }
        BackendEvent::UpdateCheckFinished(status) => {
            state.update_status = status;
        }
        BackendEvent::ProviderSearchFinished {
            key,
            run_id,
            cancelled,
            result,
        } => {
            let matches = state
                .provider_search
                .as_ref()
                .is_some_and(|run| run.key == key && run.run_id == run_id);
            if matches {
                if cancelled {
                    state.provider_search = None;
                } else {
                    state.provider_search = Some(crate::state::ProviderSearchState {
                        key,
                        run_id,
                        phase: match result {
                            Ok(result) => crate::state::ProviderSearchPhase::Done(result),
                            Err(message) => {
                                crate::state::ProviderSearchPhase::Failed(if message.is_empty() {
                                    "Older mail search failed. Cached results are unchanged.".into()
                                } else {
                                    message
                                })
                            }
                        },
                    });
                }
            }
        }
        BackendEvent::ContactImportFinished { result, refreshed } => {
            state.contact_import.pending = false;
            match result {
                Ok(preview) => {
                    state.contact_import.reset_file();
                    state.contact_import.status = Some(format!(
                        "Added {}, updated {}, skipped {} already saved and {} invalid or repeated. None removed.",
                        preview.added,
                        preview.updated,
                        preview.unchanged + preview.changed - preview.updated,
                        preview.skipped
                    ));
                }
                Err(message) => {
                    if let Some(preview) = refreshed {
                        state.contact_import.preview = Some(preview);
                        state.contact_import.update_names = false;
                        state.contact_import.error = Some(
                            "Contacts changed since your preview. Review the updated preview before importing."
                                .into(),
                        );
                    } else {
                        let _ = message;
                        state.contact_import.error = Some(
                            "Import could not be confirmed. Preview the file again to check what remains; existing contacts are never removed.".into(),
                        );
                    }
                }
            }
        }
        BackendEvent::OfferTimesFinished { action, result } => {
            state.offer_times.pending = None;
            match (action, result) {
                (
                    crate::backend::OfferTimesAction::SaveSettings,
                    Ok(crate::backend::OfferTimesOutcome::Settings),
                ) => {
                    state.offer_times.error = None;
                    state.offer_times.preferences_open = false;
                    state.status_note = Some("Availability preferences saved.".into());
                }
                (
                    crate::backend::OfferTimesAction::Check,
                    Ok(crate::backend::OfferTimesOutcome::Check(offer)),
                ) => {
                    state.offer_times.error = None;
                    state.offer_times.preview_offer_id = Some(offer.id.clone());
                    state.offer_times.selected.clear();
                    state.status_note = Some(format!(
                        "{} offered times are available.",
                        offer.slots.len()
                    ));
                }
                (
                    crate::backend::OfferTimesAction::PrepareDraft,
                    Ok(crate::backend::OfferTimesOutcome::Draft(draft)),
                ) => {
                    state.offer_times.error = None;
                    state.open_composer(ComposeState::from_draft(&draft));
                    state.status_note = Some("Draft prepared. Review it and press Send.".into());
                }
                (
                    crate::backend::OfferTimesAction::Book,
                    Ok(crate::backend::OfferTimesOutcome::Booking(_)),
                ) => {
                    state.offer_times.error = None;
                    state.status_note = Some("Chosen time booked in Calendar.".into());
                }
                (_, Err(error)) => {
                    state.offer_times.error = Some(error.clone());
                    state.status_note = Some("Offer times action failed.".into());
                }
                _ => {}
            }
        }
        BackendEvent::Notice { kind, message } => {
            state.status_note = Some(message.clone());
            push_backend_toast(state, kind, message);
        }
    }
    true
}

fn apply_snapshot(state: &mut AppState, snapshot: StateSnapshot) {
    for ((account_id, legacy_id), canonical_id) in &snapshot.draft_id_aliases {
        state.remember_draft_alias(account_id, legacy_id, canonical_id);
        if snapshot
            .drafts
            .iter()
            .any(|draft| draft.account_id == *account_id && draft.id == *canonical_id)
        {
            state.reconcile_draft_alias(account_id, legacy_id, canonical_id);
        }
    }
    for (legacy_id, canonical_id) in &snapshot.outbox_id_aliases {
        if snapshot
            .outbox
            .iter()
            .any(|entry| entry.id == *canonical_id)
        {
            state.reconcile_outbox_alias(legacy_id, canonical_id);
        }
    }
    state.accounts = snapshot.accounts;
    state.messages = snapshot.messages;
    state.labels = snapshot.labels;
    state.reconcile_canonical_drafts(snapshot.drafts);
    state.reconcile_canonical_outbox(snapshot.outbox);
    state.rules = snapshot.rules;
    state.commitments = snapshot.commitments;
    state.projects = snapshot.projects;
    state.decisions = snapshot.decisions;
    state.sent_coverage = snapshot.sent_coverage;
    state.calendar_events = snapshot.calendar_events;
    state.availability_settings = snapshot.availability_settings;
    state.calendar_offers = snapshot.calendar_offers;
    state.google_calendars = snapshot.google_calendars;
    state.google_calendar_windows = snapshot.google_calendar_windows;
    state.calendar_operations = snapshot.calendar_operations;
    state.contacts = snapshot.contacts;
    state.recent_recipients = snapshot.recent_recipients;
    state.proposals = snapshot.proposals;
    state.saved_views = snapshot.saved_views;
    state.mcp = snapshot.mcp;
    state.compose_prefs = snapshot.compose_prefs;
    state.inbox_autopilot = snapshot.inbox_autopilot;
    state.privacy_words = snapshot.privacy_words;
    state.ai_sort = snapshot.ai_sort;
    state.google_configured = snapshot.google_configured;
    state.google_client_id = snapshot.google_client_id;
    state.agent_grants = snapshot.agent_grants;
    state.key_source_label = snapshot.key_source_label;
    state.profile_mode_label = snapshot.profile_mode_label;
    state.legacy_import_summary = snapshot.legacy_import_summary;
    state.profile_mode_label = match PROFILE_ORIGIN.get().copied().unwrap_or_default() {
        ProfileOrigin::Demo => "Demo profile".into(),
        ProfileOrigin::DefaultSentinel => "Default encrypted profile".into(),
        ProfileOrigin::ExplicitPath => "Explicit encrypted profile".into(),
    };
    state.last_sync = snapshot.last_sync;
    state.request_logo_images();
}

fn push_backend_toast_with_undo(
    state: &mut AppState,
    kind: ToastKind,
    message: String,
    undo_action: Option<crate::state::UndoAction>,
) {
    if kind == ToastKind::Success && !state.notifications.confirmations {
        return;
    }
    let id = NEXT_NOTICE_ID.fetch_add(1, Ordering::Relaxed);
    state.toasts.push(AppToast {
        id,
        message,
        kind,
        undo_action,
        mail_id: None,
        created_ms: state.now_ms(),
        duration_ms: state.notifications.duration_ms,
    });
}

fn push_backend_toast(state: &mut AppState, kind: ToastKind, message: String) {
    push_backend_toast_with_undo(state, kind, message, None);
}

fn prepare_scene(state: &mut AppState, appearance: AppearanceMode) {
    state.theme.appearance = appearance;
    state.sidebar_open = true;
    state.route = NavRoute::Mail(MailView::Inbox);
    state.dialog = None;
    state.compose = None;
    state.open_mail_id = None;
    state.selected_mail_ids.clear();
    state.privacy_mode = false;
    state.privacy_session_show_images = false;
    state.status_note = None;
    state.syncing = false;
}

fn open_demo_reader(state: &mut AppState) {
    let mail_id = state
        .messages
        .iter()
        .find(|mail| mail.thread_id.as_deref() == Some("thread-atlas"))
        .or_else(|| state.messages.first())
        .map(|mail| mail.id.clone());
    if let Some(mail_id) = mail_id {
        let conversation: Vec<String> = state
            .conversation_for(&mail_id)
            .into_iter()
            .map(|mail| mail.id.clone())
            .collect();
        for id in conversation {
            state.expanded_thread_ids.insert(id);
        }
        state.open_mail(&mail_id);
        state.pending_commands.clear();
    }
}

fn scene_inbox(state: &mut AppState) {
    prepare_scene(state, AppearanceMode::Dark);
}

fn scene_reader(state: &mut AppState) {
    prepare_scene(state, AppearanceMode::Dark);
    open_demo_reader(state);
}

fn scene_compose(state: &mut AppState) {
    prepare_scene(state, AppearanceMode::Dark);
    state.open_new_compose();
    state.pending_commands.clear();
}

fn scene_today(state: &mut AppState) {
    prepare_scene(state, AppearanceMode::Dark);
    state.route = NavRoute::Work(WorkView::Today);
    state.selected_commitment_id = state
        .commitments
        .iter()
        .find(|commitment| commitment.id == "com-overdue")
        .or_else(|| state.commitments.first())
        .map(|commitment| commitment.id.clone());
}

fn scene_calendar(state: &mut AppState) {
    prepare_scene(state, AppearanceMode::Dark);
    state.route = NavRoute::Work(WorkView::Calendar);
}

fn scene_settings(state: &mut AppState) {
    prepare_scene(state, AppearanceMode::Dark);
    state.route = NavRoute::Settings(SettingsSection::Appearance);
}

fn scene_command_palette(state: &mut AppState) {
    prepare_scene(state, AppearanceMode::Dark);
    state.dialog = Some(DialogKind::CommandPalette);
    state.command_palette_edit.focused = true;
}

fn scene_privacy(state: &mut AppState) {
    prepare_scene(state, AppearanceMode::Dark);
    state.privacy_mode = true;
    state.privacy_session_show_images = false;
    open_demo_reader(state);
}

fn scene_light(state: &mut AppState) {
    prepare_scene(state, AppearanceMode::Light);
    open_demo_reader(state);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn full_app_scenes_render_at_desktop_and_narrow_sizes() {
        for (name, scene) in SCENES {
            for size in [(1360.0, 860.0), (900.0, 720.0)] {
                let mut state = AppState::demo();
                scene(&mut state);
                let mut runtime = Runtime::new(state, view, size, Env::new(true, 1.0));
                runtime.frame(0.0);
                runtime.frame(1.0 / 60.0);
                assert!(
                    runtime
                        .elements()
                        .iter()
                        .any(|element| element.key.as_deref() == Some("app-root")),
                    "scene {name} did not mount app-root at {size:?}"
                );
            }
        }
    }

    #[test]
    fn full_app_profile_defaults_to_demo() {
        assert_eq!(ProfileConfig::default(), ProfileConfig::Demo);
        let state = AppState::demo();
        assert!(state.demo_mode);
        assert!(!state.linux_local_key_fallback);
    }

    #[test]
    fn linux_local_key_fallback_renders_persistent_warning() {
        let mut state = AppState::demo();
        state.linux_local_key_fallback = true;
        let mut runtime = Runtime::new(state, view, (1100.0, 760.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("linux-local-key-warning"))
        );
    }

    #[test]
    fn default_profile_startup_migration_carries_legacy_entries_once() {
        let root = std::env::temp_dir().join(format!(
            "emc2-startup-migration-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        let legacy = root.join("Aggregate Mail");
        let target = root.join("emc2");
        std::fs::create_dir_all(legacy.join("mail")).expect("create legacy mail");
        std::fs::write(legacy.join("mail").join("mail.sqlite"), b"store").expect("write legacy");
        migrate_default_user_data(&target).expect("migrate legacy profile");
        assert_eq!(
            std::fs::read(target.join("mail").join("mail.sqlite")).expect("read migrated"),
            b"store"
        );
        assert!(target.join(".renamed-to-emc2").exists());
        migrate_default_user_data(&target).expect("second migration is a no-op");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn shell_window_spec_uses_original_desktop_dimensions() {
        let spec = app_spec();
        assert_eq!(spec.size, (1440.0, 900.0));
        assert_eq!(spec.min_size, Some((900.0, 560.0)));
    }

    #[test]
    fn reading_layout_controls_split_reader_at_wide_viewport() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.open_mail(state.visible_messages().0[0].id.clone().as_str());
        state.reading_layout = ReadingLayout::Split;
        let mut runtime = Runtime::new(state.clone(), view, (1300.0, 820.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("mail-split"))
        );

        let mut full = state;
        full.reading_layout = ReadingLayout::Full;
        let mut runtime = Runtime::new(full, view, (1300.0, 820.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        assert!(
            !runtime
                .elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("mail-split"))
        );
    }

    #[test]
    fn settings_mounts_as_modal_over_the_return_route() {
        let mut state = AppState::demo();
        state.navigate_to(NavRoute::Mail(MailView::Inbox));
        state.open_settings(SettingsSection::Interaction);
        let mut runtime = Runtime::new(state, view, (1100.0, 760.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("settings-dialog"))
        );
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("mail-list"))
        );
    }

    #[test]
    fn narrow_viewport_uses_mobile_sidebar_overlay_state() {
        let mut state = AppState::demo();
        state.mobile_sidebar_open = true;
        let mut runtime = Runtime::new(state, view, (700.0, 760.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("mobile-sidebar-overlay"))
        );
    }

    #[test]
    fn connect_success_closes_dialog_and_clears_pending_form() {
        let mut state = AppState::empty();
        state.dialog = Some(DialogKind::ConnectAccount);
        state.connect_form.pending = true;

        apply_backend_event(
            &mut state,
            BackendEvent::ConnectAccountFinished { error: None },
        );

        assert_eq!(state.dialog, None);
        assert!(!state.connect_form.pending);
        assert_eq!(state.connect_form.error, None);
    }

    #[test]
    fn connect_failure_keeps_dialog_open_with_error() {
        let mut state = AppState::empty();
        state.dialog = Some(DialogKind::ConnectAccount);
        state.connect_form.pending = true;

        apply_backend_event(
            &mut state,
            BackendEvent::ConnectAccountFinished {
                error: Some("authentication failed".into()),
            },
        );

        assert_eq!(state.dialog, Some(DialogKind::ConnectAccount));
        assert!(!state.connect_form.pending);
        assert_eq!(
            state.connect_form.error.as_deref(),
            Some("authentication failed")
        );
        assert!(state.toasts.is_empty());
    }

    #[test]
    fn sent_sync_completion_uses_exact_success_and_failure_notices() {
        for (failed, refresh_failed, expected) in [
            (false, false, "Sent cache refreshed."),
            (
                true,
                false,
                "Some Sent imports failed. Existing cached mail remains available.",
            ),
            (
                true,
                true,
                "Some Sent imports failed, and the cached mail could not be refreshed.",
            ),
        ] {
            let mut state = AppState::empty();
            state.sent_sync_pending = true;
            state.sent_sync_notice_pending = true;
            apply_backend_event(
                &mut state,
                BackendEvent::SentSyncFinished {
                    accounts: 1,
                    failed,
                    refresh_failed,
                    notice: true,
                },
            );
            assert!(!state.sent_sync_pending);
            assert!(!state.sent_sync_notice_pending);
            assert_eq!(
                state.toasts.last().map(|toast| toast.message.as_str()),
                Some(expected)
            );
        }

        let mut state = AppState::empty();
        state.sent_sync_pending = true;
        state.sent_sync_notice_pending = true;
        apply_backend_event(
            &mut state,
            BackendEvent::SentSyncFinished {
                accounts: 1,
                failed: false,
                refresh_failed: true,
                notice: true,
            },
        );
        assert_eq!(
            state
                .toasts
                .iter()
                .map(|toast| toast.message.as_str())
                .collect::<Vec<_>>(),
            vec![
                "Sent cache refreshed.",
                "Sent cache refreshed. Inbox refresh failed. Refresh the inbox separately."
            ]
        );

        let mut state = AppState::empty();
        state.sent_sync_pending = true;
        apply_backend_event(
            &mut state,
            BackendEvent::SentSyncFinished {
                accounts: 1,
                failed: false,
                refresh_failed: false,
                notice: false,
            },
        );
        assert!(!state.sent_sync_pending);
        assert!(state.toasts.is_empty());
    }

    #[test]
    fn outbox_cancel_completion_copy_uses_completion_state() {
        let (unknown, unknown_kind) = outbox_cancel_completion_copy(OutboxCancelCompletion {
            send_unknown: true,
            ..OutboxCancelCompletion::default()
        });
        assert!(unknown.contains("Check your provider before resending"));
        assert_eq!(unknown_kind, ToastKind::Warning);

        let (preserved, _) = outbox_cancel_completion_copy(OutboxCancelCompletion {
            composer_preserved: true,
            ..OutboxCancelCompletion::default()
        });
        assert!(preserved.contains("restored in Drafts"));
        assert!(preserved.contains("open composer was preserved"));

        let (schedule, schedule_kind) = outbox_cancel_completion_copy(OutboxCancelCompletion {
            schedule_only: true,
            ..OutboxCancelCompletion::default()
        });
        assert!(schedule.contains("Schedule cancelled"));
        assert_eq!(schedule_kind, ToastKind::Success);
    }

    #[test]
    fn outbox_cancel_success_event_emits_one_completion_toast() {
        let mut state = AppState::demo();
        let entry = state.outbox[0].clone();
        assert!(state.record_outbox_cancel_intent(entry.id.clone(), true));
        let mut restored = state
            .drafts
            .iter()
            .find(|draft| draft.id == entry.source_draft_id)
            .cloned()
            .expect("source draft");
        restored.revision = entry.source_revision.saturating_add(1);

        apply_backend_event(
            &mut state,
            BackendEvent::OutboxCancelFinished {
                requested_outbox_id: entry.id.clone(),
                outbox_id: entry.id.clone(),
                result: Ok(restored),
            },
        );

        assert_eq!(
            state
                .toasts
                .iter()
                .filter(|toast| toast.kind == ToastKind::Success)
                .count(),
            1
        );
        assert_eq!(
            state
                .toasts
                .iter()
                .filter(|toast| toast.kind == ToastKind::Error)
                .count(),
            0
        );
        assert!(state.pending_outbox_cancels.is_empty());
    }

    #[test]
    fn outbox_cancel_error_event_emits_one_completion_toast() {
        let mut state = AppState::demo();
        let entry = state.outbox[0].clone();
        assert!(state.record_outbox_cancel_intent(entry.id.clone(), true));

        apply_backend_event(
            &mut state,
            BackendEvent::OutboxCancelFinished {
                requested_outbox_id: entry.id.clone(),
                outbox_id: entry.id.clone(),
                result: Err("submission already started".into()),
            },
        );

        assert_eq!(
            state
                .toasts
                .iter()
                .filter(|toast| toast.kind == ToastKind::Error)
                .count(),
            1
        );
        assert_eq!(
            state
                .toasts
                .iter()
                .filter(|toast| toast.kind == ToastKind::Success)
                .count(),
            0
        );
        assert!(state.pending_outbox_cancels.is_empty());
    }

    #[test]
    fn gmail_browser_open_failure_preserves_error_and_queues_cancellation() {
        let mut state = AppState::empty();

        gmail_oauth_browser_open_failed(&mut state, "synthetic browser failure");

        assert_eq!(
            state.status_note.as_deref(),
            Some("Could not open the browser for Google sign-in.")
        );
        assert!(
            state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::CancelGmailOAuth))
        );
        assert!(
            state
                .toasts
                .iter()
                .any(|toast| toast.message.contains("synthetic browser failure"))
        );
    }

    #[test]
    fn gmail_cancellation_resets_pending_without_replacing_browser_error() {
        let mut state = AppState::empty();
        state.connect_form.pending = true;
        state.status_note = Some(GMAIL_BROWSER_OPEN_ERROR.into());

        apply_backend_event(&mut state, BackendEvent::GmailOAuthCancelled);

        assert!(!state.connect_form.pending);
        assert_eq!(state.connect_form.error, None);
        assert_eq!(state.status_note.as_deref(), Some(GMAIL_BROWSER_OPEN_ERROR));
    }

    #[test]
    fn tray_icon_uses_the_application_artwork_at_the_platform_size() {
        let (size, rgba) = tray_icon_pixels();
        assert_eq!(size, if cfg!(target_os = "linux") { 22 } else { 32 });
        assert_eq!(rgba.len(), (size * size * 4) as usize);
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[..3] != [42, 103, 242])
        );
    }
    #[test]
    fn close_guard_detects_dirty_event_form() {
        let mut state = AppState::empty();
        state.open_new_calendar_event();
        assert!(!state.close_guarded_unsaved_work());
        state
            .calendar_event_form
            .as_mut()
            .expect("form")
            .title
            .replace_text("Changed");
        assert!(state.close_guarded_unsaved_work());
    }

    #[test]
    fn close_guard_ignores_saved_event_form() {
        let mut state = AppState::empty();
        state.open_new_calendar_event();
        let form = state.calendar_event_form.as_mut().expect("form");
        form.title.replace_text("Changed");
        form.title.replace_text("");
        assert!(!state.close_guarded_unsaved_work());
    }

    #[test]
    fn scoped_success_copy_follows_the_scoped_outcome() {
        let mut state = AppState::demo();
        let scope =
            crate::state::ActionScope::Settings(crate::state::SettingsScopeSection::Sorting);
        state.active_action_scopes.insert(scope.clone());
        state
            .pending_scope_success
            .insert(scope.clone(), "Inbox autopilot saved.".into());
        apply_backend_event(
            &mut state,
            BackendEvent::ScopedActionFinished {
                scope: scope.clone(),
                ok: false,
            },
        );
        assert!(
            state
                .toasts
                .iter()
                .all(|toast| toast.message != "Inbox autopilot saved."),
            "a failed scoped operation surfaces no success copy"
        );
        state.active_action_scopes.insert(scope.clone());
        state
            .pending_scope_success
            .insert(scope.clone(), "Inbox autopilot saved.".into());
        apply_backend_event(
            &mut state,
            BackendEvent::ScopedActionFinished { scope, ok: true },
        );
        assert!(
            state
                .toasts
                .iter()
                .any(|toast| toast.message == "Inbox autopilot saved."
                    && toast.kind == ToastKind::Success)
        );
    }

    #[test]
    fn confirmed_pin_builds_server_fingerprint_undo_receipt() {
        let mut state = AppState::demo();
        let mail = state.messages[0].clone();
        state.toggle_pin(&mail.id);
        assert!(
            state.toasts.is_empty(),
            "pin is not optimistic and stays quiet before confirmation"
        );
        apply_backend_event(
            &mut state,
            BackendEvent::MailSaveFinished {
                mail_id: mail.id.clone(),
                account_id: mail.account_id.clone(),
                result: Ok(()),
                provider_attempted: false,
                fingerprint: Some("server-fingerprint".into()),
            },
        );
        let toast = state.toasts.last().expect("pin toast");
        assert_eq!(toast.message, "Email pinned.");
        match &toast.undo_action {
            Some(crate::state::UndoAction::Pin {
                fingerprint,
                previous,
                ..
            }) => {
                assert_eq!(fingerprint, "server-fingerprint");
                assert_eq!(*previous, None);
            }
            other => panic!("expected pin undo receipt, got {other:?}"),
        }
    }

    #[test]
    fn undo_failure_uses_exact_unconfirmed_copy() {
        let mut state = AppState::demo();
        let mail = state.messages[0].clone();
        let key = (mail.id.clone(), mail.account_id.clone());
        state.mail_mutations.insert(key.clone());
        state
            .pending_mail_success_notices
            .insert(key.clone(), "Local action undone.".into());
        state
            .pending_mail_error_styles
            .insert(key, crate::state::MailErrorStyle::UndoUnconfirmed);
        apply_backend_event(
            &mut state,
            BackendEvent::MailSaveFinished {
                mail_id: mail.id.clone(),
                account_id: mail.account_id.clone(),
                result: Err("write conflict".into()),
                provider_attempted: false,
                fingerprint: None,
            },
        );
        let toast = state.toasts.last().expect("undo failure toast");
        assert_eq!(toast.kind, ToastKind::Error);
        assert_eq!(
            toast.message,
            "Undo was not confirmed and was not retried. Refresh mail before acting again. write conflict"
        );
    }

    #[test]
    fn confirmed_archive_toasts_exact_copy_after_backend_completion() {
        let mut state = AppState::demo();
        let mail = state.messages[0].clone();
        state.archive_mail(&mail.id);
        assert!(
            state
                .toasts
                .iter()
                .all(|toast| toast.message != "Email archived.")
        );
        apply_backend_event(
            &mut state,
            BackendEvent::MailSaveFinished {
                mail_id: mail.id.clone(),
                account_id: mail.account_id.clone(),
                result: Ok(()),
                provider_attempted: true,
                fingerprint: None,
            },
        );
        assert!(
            state
                .toasts
                .iter()
                .any(|toast| toast.message == "Email archived." && toast.kind == ToastKind::Success)
        );
        assert!(state.mail_mutations.is_empty());
    }

    #[test]
    fn confirmed_trash_closes_reader_and_failure_uses_exact_retry_copy() {
        let mut state = AppState::demo();
        let mail = state.messages[0].clone();
        state.open_mail(&mail.id);
        state.finish_demo_mail_mutations();
        state.open_mail_id = Some(mail.id.clone());
        state.move_to_trash(&mail.id);
        apply_backend_event(
            &mut state,
            BackendEvent::MailSaveFinished {
                mail_id: mail.id.clone(),
                account_id: mail.account_id.clone(),
                result: Err("server loss".into()),
                provider_attempted: true,
                fingerprint: None,
            },
        );
        assert!(
            state.toasts.iter().any(|toast| toast.message
                == "server loss Check your provider before trying again."
                && toast.kind == ToastKind::Error),
            "trash failure must use the exact Electron retry copy"
        );
        assert!(
            state
                .toasts
                .iter()
                .all(|toast| toast.message != "server loss")
        );
        assert!(
            state.open_mail_id.is_some(),
            "failed trash keeps the reader open"
        );

        state.move_to_trash(&mail.id);
        apply_backend_event(
            &mut state,
            BackendEvent::MailSaveFinished {
                mail_id: mail.id.clone(),
                account_id: mail.account_id.clone(),
                result: Ok(()),
                provider_attempted: true,
                fingerprint: None,
            },
        );
        assert!(
            state
                .toasts
                .iter()
                .any(|toast| toast.message == "Email moved to Trash.")
        );
        assert_eq!(
            state.open_mail_id, None,
            "confirmed trash closes the reader"
        );
    }

    #[test]
    fn bulk_action_failure_stays_in_outcome_review_without_an_error_toast() {
        let mut state = AppState::demo();
        let keys: Vec<String> = state
            .messages
            .iter()
            .take(2)
            .map(|mail| format!("{}\u{1f}{}", mail.account_id, mail.id))
            .collect();
        for key in &keys {
            state.selected_mail_ids.insert(key.clone());
        }
        state.bulk_archive();
        assert!(
            state.bulk_mail_batch_pending(),
            "the demo rows must enter a pending bulk batch"
        );
        let (mail_id, account_id) = state
            .mail_mutations
            .iter()
            .next()
            .expect("bulk row mutation")
            .clone();
        let before = state.toasts.len();
        apply_backend_event(
            &mut state,
            BackendEvent::MailSaveFinished {
                mail_id,
                account_id,
                result: Err("provider loss".into()),
                provider_attempted: true,
                fingerprint: None,
            },
        );
        let _ = before;
        assert!(
            state
                .toasts
                .iter()
                .all(|toast| !toast.message.contains("provider loss")),
            "bulk rows must not produce raw error toasts"
        );
    }
}
