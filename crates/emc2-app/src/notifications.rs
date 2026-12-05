use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use emc2_core::{Mail, NotificationPreferences, NotificationSound};

use crate::state::AppState;

pub const MAX_NOTIFICATION_AUDIO_BYTES: u64 = 2 * 1024 * 1024;
const NOTIFICATION_AUDIO_LIMIT_ERROR: &str = "Choose a WAV, MP3 or Ogg audio file up to 2 MB.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationAudioKind {
    Wav,
    Mp3,
    Ogg,
}

impl NotificationAudioKind {
    fn extension(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Mp3 => "mp3",
            Self::Ogg => "ogg",
        }
    }
}

pub fn notification_audio_kind(bytes: &[u8]) -> Option<NotificationAudioKind> {
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        Some(NotificationAudioKind::Wav)
    } else if bytes.len() >= 4 && &bytes[..4] == b"OggS" {
        Some(NotificationAudioKind::Ogg)
    } else if bytes.len() >= 3 && &bytes[..3] == b"ID3"
        || bytes.len() >= 2 && bytes[0] == 0xff && (bytes[1] & 0xe0) == 0xe0
    {
        Some(NotificationAudioKind::Mp3)
    } else {
        None
    }
}

fn sound_path(profile_dir: &Path, kind: NotificationAudioKind) -> PathBuf {
    profile_dir.join(format!("notification-sound.{}", kind.extension()))
}

pub fn existing_notification_sound(profile_dir: &Path) -> Option<PathBuf> {
    [
        NotificationAudioKind::Wav,
        NotificationAudioKind::Mp3,
        NotificationAudioKind::Ogg,
    ]
    .into_iter()
    .map(|kind| sound_path(profile_dir, kind))
    .filter(|path| path.is_file())
    .max_by_key(|path| {
        std::fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
    })
}

fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    let result = std::fs::write(&temporary, bytes).map_err(|error| error.to_string());
    if result.is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600));
        }
    }
    let result =
        result.and_then(|_| std::fs::rename(&temporary, path).map_err(|error| error.to_string()));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

pub fn import_notification_sound(profile_dir: &Path, source: &Path) -> Result<PathBuf, String> {
    let metadata =
        std::fs::metadata(source).map_err(|_| NOTIFICATION_AUDIO_LIMIT_ERROR.to_string())?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_NOTIFICATION_AUDIO_BYTES {
        return Err(NOTIFICATION_AUDIO_LIMIT_ERROR.into());
    }
    let file =
        std::fs::File::open(source).map_err(|_| NOTIFICATION_AUDIO_LIMIT_ERROR.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_NOTIFICATION_AUDIO_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| NOTIFICATION_AUDIO_LIMIT_ERROR.to_string())?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_NOTIFICATION_AUDIO_BYTES {
        return Err(NOTIFICATION_AUDIO_LIMIT_ERROR.into());
    }
    let Some(kind) = notification_audio_kind(&bytes) else {
        return Err(NOTIFICATION_AUDIO_LIMIT_ERROR.into());
    };
    let target = sound_path(profile_dir, kind);
    write_private_atomic(&target, &bytes)
        .map_err(|_| "Could not store the notification audio file.".to_string())?;
    for other in [
        NotificationAudioKind::Wav,
        NotificationAudioKind::Mp3,
        NotificationAudioKind::Ogg,
    ] {
        if other != kind {
            let _ = std::fs::remove_file(sound_path(profile_dir, other));
        }
    }
    Ok(target)
}

pub fn remove_notification_sound(profile_dir: &Path) -> Result<(), String> {
    let mut failed = false;
    for kind in [
        NotificationAudioKind::Wav,
        NotificationAudioKind::Mp3,
        NotificationAudioKind::Ogg,
    ] {
        match std::fs::remove_file(sound_path(profile_dir, kind)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => failed = true,
        }
    }
    if failed {
        Err("Could not remove the notification audio file.".into())
    } else {
        Ok(())
    }
}

fn system_beep_wav() -> Vec<u8> {
    const SAMPLE_RATE: u32 = 44_100;
    const SAMPLES: usize = 5_292;
    const DATA_BYTES: u32 = (SAMPLES * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + DATA_BYTES as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + DATA_BYTES).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&DATA_BYTES.to_le_bytes());
    for index in 0..SAMPLES {
        let progress = index as f32 / (SAMPLES - 1) as f32;
        let attack = (progress / 0.08).min(1.0);
        let release = ((1.0 - progress) / 0.28).min(1.0);
        let envelope = attack.min(release);
        let phase = index as f32 * 880.0 * std::f32::consts::TAU / SAMPLE_RATE as f32;
        let sample = (phase.sin() * envelope * 0.24 * i16::MAX as f32) as i16;
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

fn system_beep_path() -> Option<PathBuf> {
    let path = std::env::temp_dir().join("emc2-system-notification.wav");
    let expected_len = 44 + 5_292 * 2;
    if std::fs::metadata(&path)
        .map(|metadata| metadata.len() as usize == expected_len)
        .unwrap_or(false)
    {
        return Some(path);
    }
    std::fs::write(&path, system_beep_wav()).ok().map(|_| path)
}

fn play_system_notification_sound(state: &mut AppState) {
    let Some(path) = system_beep_path() else {
        return;
    };
    if let Some(player) = state.notification_sound_player.take() {
        player.pause();
    }
    let player = rune::Player::audio(path);
    player.play();
    state.notification_sound_player = Some(player);
    state.notification_sound_started_at = Some(Instant::now());
}

fn play_custom_notification_sound(state: &mut AppState) {
    if state.notifications.sound != NotificationSound::Custom || !state.custom_notification_sound {
        return;
    }
    let Some(profile) = crate::active_profile_dir() else {
        return;
    };
    let Some(path) = existing_notification_sound(&profile) else {
        state.custom_notification_sound = false;
        return;
    };
    if let Some(player) = state.notification_sound_player.take() {
        player.pause();
    }
    let player = rune::Player::audio(path);
    player.play();
    state.notification_sound_player = Some(player);
    state.notification_sound_started_at = Some(Instant::now());
}

fn play_notification_sound(state: &mut AppState) {
    if state.notifications.sound == NotificationSound::Custom
        && (state.notifications.new_mail || state.notifications.desktop)
    {
        play_custom_notification_sound(state);
    } else if state.notifications.sound == NotificationSound::System
        && state.notifications.new_mail
        && !state.notifications.desktop
    {
        play_system_notification_sound(state);
    }
}

fn click_queue() -> &'static Mutex<Vec<String>> {
    static QUEUE: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

static APP_HANDLE: OnceLock<rune::AppHandle<AppState>> = OnceLock::new();

#[derive(Default)]
struct NotificationRegistry {
    ids: std::collections::VecDeque<String>,
}

impl NotificationRegistry {
    fn record(&mut self, id: String) {
        if self.ids.iter().any(|existing| existing == &id) {
            return;
        }
        self.ids.push_back(id);
        while self.ids.len() > 512 {
            self.ids.pop_front();
        }
    }

    fn drain(&mut self) -> Vec<String> {
        self.ids.drain(..).collect()
    }
}

fn notification_registry() -> &'static Mutex<NotificationRegistry> {
    static REGISTRY: OnceLock<Mutex<NotificationRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(NotificationRegistry::default()))
}

fn record_posted_notification(id: String) {
    notification_registry()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .record(id);
}

pub fn close_desktop_notifications() {
    let ids = notification_registry()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .drain();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    rune_notify::remove(&refs);
}

fn app_handle() -> Option<rune::AppHandle<AppState>> {
    APP_HANDLE.get().cloned()
}

pub fn install_app_handle(handle: rune::AppHandle<AppState>) {
    let _ = APP_HANDLE.set(handle);
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum WindowActivation {
    Open,
    Activate(String),
}

fn window_activation(token: Option<&str>) -> WindowActivation {
    token
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .map(WindowActivation::Activate)
        .unwrap_or(WindowActivation::Open)
}

fn show_notification_window(click: &rune_notify::Click) {
    let Some(handle) = app_handle() else {
        return;
    };
    match window_activation(click.activation_token()) {
        WindowActivation::Open => handle.open(),
        WindowActivation::Activate(token) => handle.activate(token),
    }
    handle.wake();
}

pub(crate) fn handle_notification_click(click: rune_notify::Click) {
    show_notification_window(&click);
    if let Some(id) = click.get("mail") {
        click_queue()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(id.to_string());
    }
}

pub fn register_notifications() {
    let identity = rune_notify::Identity::new("com.emc2.mail", "Emc²").activation("emc2");
    let _ = rune_notify::register(&identity);
    rune_notify::on_click(handle_notification_click);
}

pub fn drain_notification_clicks() -> Vec<String> {
    std::mem::take(
        &mut *click_queue()
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
    )
}

pub fn post_desktop_mail(
    preferences: &NotificationPreferences,
    mail: &Mail,
    privacy: bool,
    silent: bool,
) -> bool {
    if !preferences.desktop {
        return false;
    }
    let body = emc2_core::mail_notice(mail.into(), preferences, privacy);
    let id = format!("mail-{}", mail.id);
    let notification = rune_notify::Notification::new(id.clone(), "Emc²")
        .body(body)
        .info("mail", mail.id.clone())
        .sound(!silent && preferences.sound == NotificationSound::System);
    if rune_notify::post(&notification) {
        record_posted_notification(id);
    }
    true
}

pub fn notify_new_mail_batch(state: &mut AppState, mails: &[Mail]) {
    if mails.is_empty() {
        return;
    }
    play_notification_sound(state);
    let privacy = state.privacy_mode;
    for (index, mail) in mails.iter().enumerate() {
        if state.notifications.new_mail {
            state.push_mail_toast(mail, privacy);
        }
        if state.notifications.desktop {
            let _ = post_desktop_mail(&state.notifications, mail, privacy, index > 0);
        }
    }
}

pub fn play_missed_schedule_sound(state: &mut AppState) {
    if state.notifications.desktop {
        play_notification_sound(state);
    }
}

pub fn post_missed_schedule(preferences: &NotificationPreferences, count: usize) -> bool {
    if !preferences.desktop || count == 0 {
        return false;
    }
    let id = "missed-scheduled-sends".to_string();
    let notification = rune_notify::Notification::new(id.clone(), "Emc²")
        .body(emc2_core::missed_schedule_notice(count))
        .sound(preferences.sound == NotificationSound::System);
    if rune_notify::post(&notification) {
        record_posted_notification(id);
    }
    true
}

pub fn track_newly_missed_schedules(
    outbox: &[emc2_core::OutboxStatus],
    now_ms: i64,
    notified: &mut std::collections::BTreeSet<String>,
) -> usize {
    let active: std::collections::BTreeSet<String> = outbox
        .iter()
        .filter(|entry| emc2_core::missed_schedule(entry, now_ms))
        .map(|entry| format!("{}@{}", entry.id, entry.scheduled_for.unwrap_or(0)))
        .collect();
    notified.retain(|key| active.contains(key));
    let new_keys: Vec<String> = active
        .iter()
        .filter(|key| !notified.contains(*key))
        .cloned()
        .collect();
    let count = new_keys.len();
    notified.extend(new_keys);
    count
}

pub fn preview_notification(state: &mut AppState) {
    let mail = Mail::new(
        "notification-sample",
        "",
        "notification-sample",
        "Sample sender",
        "sample@example.com",
        "you@example.com",
        "Sample subject",
        "A short sample email preview.",
        "",
        0,
    );
    notify_new_mail_batch(state, std::slice::from_ref(&mail));
}

#[cfg(test)]
mod tests {
    use super::{
        NotificationRegistry, WindowActivation, notification_audio_kind,
        track_newly_missed_schedules, window_activation,
    };
    use emc2_core::{OutboxState, OutboxStatus};
    use std::collections::BTreeSet;

    #[test]
    fn system_beep_fallback_is_a_valid_small_wav() {
        let wav = super::system_beep_wav();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(
            u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize + 8,
            wav.len()
        );
        assert!(wav.len() < 16_000);
    }

    fn entry(id: &str, scheduled_for: i64, review: bool) -> OutboxStatus {
        OutboxStatus {
            id: id.into(),
            account_id: "acct".into(),
            source_draft_id: format!("draft-{id}"),
            source_revision: 1,
            state: OutboxState::Pending,
            created_at: 0,
            updated_at: 0,
            due_at: scheduled_for,
            scheduled_for: Some(scheduled_for),
            review,
            warning: None,
        }
    }

    #[test]
    fn notification_window_activation_uses_nonempty_token() {
        assert_eq!(window_activation(None), WindowActivation::Open);
        assert_eq!(window_activation(Some("")), WindowActivation::Open);
        assert_eq!(
            window_activation(Some("xdg-token")),
            WindowActivation::Activate("xdg-token".into())
        );
    }

    #[test]
    fn notification_registry_dedupes_bounds_and_drains() {
        let mut registry = NotificationRegistry::default();
        registry.record("one".into());
        registry.record("one".into());
        assert_eq!(registry.ids.len(), 1);
        for index in 0..600 {
            registry.record(index.to_string());
        }
        assert_eq!(registry.ids.len(), 512);
        assert_eq!(registry.drain().len(), 512);
        assert!(registry.ids.is_empty());
    }

    #[test]
    fn import_notification_sound_validates_and_replaces_atomically() {
        let root = std::env::temp_dir().join(format!(
            "emc2-notification-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).expect("create test dir");
        let source = root.join("source.bin");
        std::fs::write(&source, b"RIFFxxxxWAVEpayload").expect("write source");
        let imported = super::import_notification_sound(&root, &source).expect("import wav");
        assert_eq!(
            imported.file_name().and_then(|name| name.to_str()),
            Some("notification-sound.wav")
        );
        assert_eq!(
            std::fs::read(&imported).expect("read imported"),
            b"RIFFxxxxWAVEpayload"
        );
        std::fs::write(&source, b"plain text").expect("write invalid");
        assert!(super::import_notification_sound(&root, &source).is_err());
        super::remove_notification_sound(&root).expect("remove sound");
        assert!(super::existing_notification_sound(&root).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missed_schedule_tracking_groups_new_occurrences_and_allows_reschedule_renotice() {
        let mut notified = BTreeSet::new();
        let first = entry("one", 10, true);
        let future = entry("future", 100, true);
        assert_eq!(
            track_newly_missed_schedules(&[first.clone(), future], 10, &mut notified),
            1
        );
        assert_eq!(
            track_newly_missed_schedules(std::slice::from_ref(&first), 11, &mut notified),
            0
        );

        let mut rescheduled = first;
        rescheduled.scheduled_for = Some(20);
        rescheduled.due_at = 20;
        assert_eq!(
            track_newly_missed_schedules(&[rescheduled], 20, &mut notified),
            1
        );
    }

    #[test]
    fn notification_audio_magic_matches_original_contract() {
        assert_eq!(
            notification_audio_kind(b"RIFFxxxxWAVEpayload"),
            Some(super::NotificationAudioKind::Wav)
        );
        assert_eq!(
            notification_audio_kind(b"OggSpayload"),
            Some(super::NotificationAudioKind::Ogg)
        );
        assert_eq!(
            notification_audio_kind(b"ID3payload"),
            Some(super::NotificationAudioKind::Mp3)
        );
        assert_eq!(
            notification_audio_kind(&[0xff, 0xfb, 0x00]),
            Some(super::NotificationAudioKind::Mp3)
        );
        assert_eq!(notification_audio_kind(b"plain text"), None);
    }

    #[test]
    fn missed_schedule_tracking_ignores_unheld_or_future_entries() {
        let mut notified = BTreeSet::new();
        assert_eq!(
            track_newly_missed_schedules(
                &[entry("held", 10, true), entry("unheld", 10, false)],
                9,
                &mut notified
            ),
            0
        );
        assert_eq!(
            track_newly_missed_schedules(&[entry("unheld", 10, false)], 10, &mut notified),
            0
        );
    }
}
