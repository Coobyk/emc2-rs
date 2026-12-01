#![forbid(unsafe_code)]

pub mod backend;
pub mod compose;
pub mod dialogs;
pub mod icons;
pub mod mail_list;
pub mod reader;
pub mod settings;
pub mod shell;
pub mod state;
pub mod theme;
pub mod workspace;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use backend::{BackendBridge, BackendEvent, ProfileConfig, StateSnapshot, default_profile_dir};
use rune::{AppSpec, Cx, El, Tx, col, el, row};
use state::{
    AppState, AppToast, DialogKind, MailView, NavRoute, SettingsSection, ToastKind, WorkView,
};
use theme::{AppearanceMode, Emc2Theme};

static PROFILE: OnceLock<ProfileConfig> = OnceLock::new();
static BACKEND: Mutex<Option<BackendBridge>> = Mutex::new(None);
static NEXT_NOTICE_ID: AtomicU64 = AtomicU64::new(1 << 62);

type SceneEntry = (&'static str, fn(&mut AppState));

const DEFAULT_WIDTH: f32 = 1360.0;

fn mail_list_width(window_width: f32, font_scale: f32) -> f32 {
    let upper = (448.0 * font_scale.max(1.0)).min(560.0);
    (window_width * 0.31).clamp(320.0, upper)
}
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

pub fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    let theme = Emc2Theme::resolve(&state.theme, cx.system_dark());
    let kit = theme.to_kit();
    cx.reduced_motion(theme.reduced_motion);
    cx.foreground(theme.text);
    let window_width = cx
        .layout_size("app-root")
        .map_or(DEFAULT_WIDTH, |size| size[0]);

    let content = match state.route {
        NavRoute::Mail(MailView::Drafts) => compose::view_drafts_page(state, &theme, &kit),
        NavRoute::Mail(MailView::Scheduled) => compose::view_scheduled_page(state, &theme, &kit),
        NavRoute::Mail(_) => {
            if state.open_mail_id.is_some() && window_width >= 1200.0 {
                let list_width = mail_list_width(window_width, state.theme.font_scale);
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
                        reader::view_reader(state, &theme, &kit)
                            .grow(1.0)
                            .min_w(0.0)
                            .h_full()
                            .min_h(0.0),
                    )
            } else if state.open_mail_id.is_some() {
                reader::view_reader(state, &theme, &kit)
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
        .on_key(|s: &mut AppState, ev, _tx| s.handle_key_shortcut(ev.key.clone(), ev.mods));
    if state.sidebar_open {
        base = base.child(shell::view_sidebar(state, &theme, &kit));
    }
    let base = base.child(
        col()
            .key("main-column")
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .h_full()
            .child(shell::view_toolbar(state, &theme, &kit))
            .child(
                shell::wrap_viewport(content, &theme, state.sidebar_open, window_width)
                    .grow(1.0)
                    .min_w(0.0)
                    .min_h(0.0),
            ),
    );
    rune_kit::root(base, dialogs::view_overlays(state, &theme, &kit))
}

pub fn run() {
    let profile = command_line_profile();
    let _ = PROFILE.set(profile);
    rune::run(app_spec());
}

fn app_spec() -> AppSpec<AppState> {
    AppSpec {
        title: "Emc²",
        size: (1360.0, 860.0),
        min_size: Some((760.0, 560.0)),
        init: init_app_state,
        view,
        scenes: SCENES,
        setup: Some(setup_backend),
        poll: Some(poll_backend),
        on_key: Some(app_key),
        ..AppSpec::new("Emc²", (1360.0, 860.0), init_app_state, view)
    }
}

fn init_app_state() -> AppState {
    if headless_requested() {
        return AppState::demo();
    }
    let profile = PROFILE.get().cloned().unwrap_or_default();
    let ProfileConfig::IsolatedProfile(path) = profile else {
        return AppState::demo();
    };
    match BackendBridge::connect(&ProfileConfig::IsolatedProfile(path.clone())) {
        Ok(Some(bridge)) => match bridge.initial_state() {
            Ok(state) => {
                if let Ok(mut slot) = BACKEND.lock() {
                    *slot = Some(bridge);
                }
                state
            }
            Err(error) => {
                profile_error_state(format!("Unable to load the selected profile: {error}"))
            }
        },
        Ok(None) => AppState::demo(),
        Err(error) => profile_error_state(format!("Unable to open the selected profile: {error}")),
    }
}

fn profile_error_state(message: String) -> AppState {
    let mut state = AppState::empty();
    state.demo_mode = false;
    state.status_note = Some(message);
    state
}

fn command_line_profile() -> ProfileConfig {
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
                return ProfileConfig::IsolatedProfile(default_profile_dir());
            }
            if !value.trim().is_empty() {
                return ProfileConfig::IsolatedProfile(PathBuf::from(value));
            }
        }
        index += 1;
    }
    std::env::var("MAIL_DATA_DIR")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(|value| {
            if value == "default" {
                ProfileConfig::IsolatedProfile(default_profile_dir())
            } else {
                ProfileConfig::IsolatedProfile(PathBuf::from(value))
            }
        })
        .unwrap_or_default()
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

fn app_key(state: &mut AppState, event: &rune::KeyEvent, _tx: &mut Tx) -> bool {
    state.handle_key_shortcut(event.key.clone(), event.mods)
}

fn poll_backend(state: &mut AppState, _time: f64, _tx: &mut Tx) -> bool {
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
        return false;
    };

    let mut changed = failed > 0;
    if failed > 0 {
        state.status_note = Some("The backend stopped before every change could be saved.".into());
    }
    for event in events {
        changed |= apply_backend_event(state, event);
    }
    if let Some(snapshot) = snapshot {
        apply_snapshot(state, snapshot);
        changed = true;
    }
    changed
}

fn apply_backend_event(state: &mut AppState, event: BackendEvent) -> bool {
    match event {
        BackendEvent::ConnectAccountFinished { error } => {
            state.connect_form.pending = false;
            match error {
                Some(error) => {
                    state.connect_form.error = Some(error.clone());
                    state.status_note = Some("Account connection failed.".into());
                    if state.dialog != Some(DialogKind::ConnectAccount) {
                        push_backend_toast(state, ToastKind::Error, error);
                    }
                }
                None => {
                    state.connect_form = Default::default();
                    if state.dialog == Some(DialogKind::ConnectAccount) {
                        state.dialog = None;
                    }
                    state.status_note = Some("Account connected. Syncing mail…".into());
                }
            }
        }
        BackendEvent::SyncStarted => {
            state.syncing = true;
            state.status_note = Some("Syncing mail…".into());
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
        BackendEvent::OutboxUpdated(outbox) => {
            if state.outbox != outbox {
                state.outbox = outbox;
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
        BackendEvent::RemoteImageLoaded { src, result } => {
            state.receive_remote_image(&src, result);
        }
        BackendEvent::Notice { kind, message } => {
            state.status_note = Some(message.clone());
            push_backend_toast(state, kind, message);
        }
    }
    true
}

fn apply_snapshot(state: &mut AppState, snapshot: StateSnapshot) {
    state.accounts = snapshot.accounts;
    state.messages = snapshot.messages;
    state.drafts = snapshot.drafts;
    state.outbox = snapshot.outbox;
    state.rules = snapshot.rules;
    state.commitments = snapshot.commitments;
    state.projects = snapshot.projects;
    state.decisions = snapshot.decisions;
    state.calendar_events = snapshot.calendar_events;
    state.contacts = snapshot.contacts;
    state.recent_recipients = snapshot.recent_recipients;
    state.proposals = snapshot.proposals;
    state.saved_views = snapshot.saved_views;
    state.mcp = snapshot.mcp;
    state.compose_prefs = snapshot.compose_prefs;
    state.privacy_words = snapshot.privacy_words;
    state.last_sync = snapshot.last_sync;
}

fn push_backend_toast(state: &mut AppState, kind: ToastKind, message: String) {
    let id = NEXT_NOTICE_ID.fetch_add(1, Ordering::Relaxed);
    state.toasts.push(AppToast {
        id,
        message,
        kind,
        undo_action: None,
    });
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
}
