use std::sync::{Mutex, OnceLock};

use emc2_core::{Mail, NotificationPreferences, NotificationSound};

use crate::state::AppState;

fn click_queue() -> &'static Mutex<Vec<String>> {
    static QUEUE: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn register_notifications() {
    let identity = rune_notify::Identity::new("com.emc2.mail", "Emc²").activation("emc2");
    let _ = rune_notify::register(&identity);
    rune_notify::on_click(|click| {
        if let Some(id) = click.get("mail") {
            click_queue()
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(id.to_string());
        }
    });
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
) -> bool {
    if !preferences.desktop {
        return false;
    }
    let body = emc2_core::mail_notice(mail.into(), preferences, privacy);
    let notification = rune_notify::Notification::new(format!("mail-{}", mail.id), "Emc²")
        .body(body)
        .info("mail", mail.id.clone())
        .sound(preferences.sound != NotificationSound::Off);
    rune_notify::post(&notification)
}

pub fn notify_new_mail(state: &mut AppState, mail: &Mail) {
    let privacy = state.privacy_mode;
    if state.notifications.new_mail {
        state.push_mail_toast(mail, privacy);
    }
    if state.notifications.desktop {
        let _ = post_desktop_mail(&state.notifications, mail, privacy);
    }
}

pub fn post_missed_schedule(preferences: &NotificationPreferences, count: usize) -> bool {
    if !preferences.desktop || count == 0 {
        return false;
    }
    let notification = rune_notify::Notification::new("missed-scheduled-sends", "Emc²")
        .body(emc2_core::missed_schedule_notice(count))
        .sound(preferences.sound != NotificationSound::Off);
    rune_notify::post(&notification)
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
    notify_new_mail(state, &mail);
}

#[cfg(test)]
mod tests {
    use super::track_newly_missed_schedules;
    use emc2_core::{OutboxState, OutboxStatus};
    use std::collections::BTreeSet;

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
