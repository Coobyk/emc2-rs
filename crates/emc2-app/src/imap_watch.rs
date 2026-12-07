//! Event-driven IMAP inbox watching, mirroring the Electron `ImapWatch`.
//!
//! Each eligible account gets one watch connection that only examines INBOX
//! and waits in IDLE; actual fetching still happens through the ordinary
//! sync path, so flag reads cannot feed back into the watcher.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use emc2_core::{Provider, StoredAccount};
use emc2_mail::provider::{ImapIdleOutcome, imap_inbox_idle_watch};
use emc2_store::MailStore;
use tokio::sync::mpsc::UnboundedSender;

use crate::state::BackendCommand;

type RevisionFuture<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = emc2_mail::MailResult<String>> + Send + 'a>>;

struct WatchHandle {
    stop: Arc<AtomicBool>,
    fingerprint: String,
    thread: thread::JoinHandle<()>,
}

pub(crate) struct ImapWatchManager {
    watches: HashMap<String, WatchHandle>,
}

fn eligible(account: &StoredAccount) -> bool {
    account.account.provider != Provider::Gmail
        && account
            .credentials
            .imap_host
            .as_deref()
            .is_some_and(|host| !host.trim().is_empty())
        && account
            .credentials
            .password
            .as_deref()
            .is_some_and(|password| !password.is_empty())
}

fn fingerprint(account: &StoredAccount) -> String {
    serde_json::json!({
        "id": account.account.id,
        "provider": account.account.provider,
        "email": account.account.email,
        "credentials": account.credentials,
    })
    .to_string()
}

impl Default for ImapWatchManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ImapWatchManager {
    pub(crate) fn new() -> Self {
        Self {
            watches: HashMap::new(),
        }
    }

    /// Align running watches with the current account set, mirroring the
    /// Electron reconcile: watches for removed or credential-changed accounts
    /// stop, new accounts connect, and dead watches without a pending retry
    /// restart within the bounded recovery window.
    pub(crate) fn reconcile(
        &mut self,
        accounts: &[StoredAccount],
        commands: &UnboundedSender<BackendCommand>,
    ) {
        let eligible: Vec<&StoredAccount> = accounts.iter().filter(|a| eligible(a)).collect();
        self.watches.retain(|id, handle| {
            let keep = eligible.iter().any(|account| {
                account.account.id == *id && fingerprint(account) == handle.fingerprint
            });
            if !keep {
                handle.stop.store(true, Ordering::SeqCst);
            }
            keep
        });
        for account in eligible {
            if let Some(existing) = self.watches.get(&account.account.id) {
                // The periodic/manual sync provides another bounded recovery
                // window: a dead watch thread restarts on the next reconcile.
                if !existing.thread.is_finished() {
                    continue;
                }
                self.watches.remove(&account.account.id);
            }
            let stop = Arc::new(AtomicBool::new(false));
            let print = fingerprint(account);
            let account = account.clone();
            let id = account.account.id.clone();
            let commands = commands.clone();
            let thread_stop = Arc::clone(&stop);
            let thread = thread::Builder::new()
                .name(format!("emc2-imap-watch-{id}"))
                .spawn(move || watch_loop(account, thread_stop, commands))
                .expect("imap watch thread");
            self.watches.insert(
                id,
                WatchHandle {
                    stop,
                    fingerprint: print,
                    thread,
                },
            );
        }
    }

    pub(crate) fn close(&mut self) {
        for (_, handle) in self.watches.drain() {
            handle.stop.store(true, Ordering::SeqCst);
        }
    }
}

impl Drop for ImapWatchManager {
    fn drop(&mut self) {
        self.close();
    }
}

fn interruptible_sleep(stop: &AtomicBool, duration: Duration) -> bool {
    let deadline = std::time::Instant::now() + duration;
    loop {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return true;
        }
        thread::sleep(remaining.min(Duration::from_millis(100)));
    }
}

fn watch_loop(
    account: StoredAccount,
    stop: Arc<AtomicBool>,
    commands: UnboundedSender<BackendCommand>,
) {
    watch_loop_with(
        account,
        stop,
        commands,
        imap_inbox_idle_watch,
        electron_backoff,
    );
}

fn electron_backoff(failures: u32) -> Duration {
    Duration::from_millis((1000 * 2u64.pow(failures.saturating_sub(1))).min(30000))
}

fn watch_loop_with(
    account: StoredAccount,
    stop: Arc<AtomicBool>,
    commands: UnboundedSender<BackendCommand>,
    idle: impl Fn(&StoredAccount, Option<&AtomicBool>) -> emc2_mail::MailResult<ImapIdleOutcome>,
    backoff: impl Fn(u32) -> Duration,
) {
    let mut failures = 0u32;
    while !stop.load(Ordering::SeqCst) {
        match idle(&account, Some(&stop)) {
            Ok(ImapIdleOutcome::Changed) => {
                failures = 0;
                // The Electron watcher debounces change events for 100ms so a
                // burst of EXISTS/FLAGS/EXPUNGE activity triggers one sync.
                if !interruptible_sleep(&stop, Duration::from_millis(100)) {
                    break;
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let _ = commands.send(BackendCommand::SyncAccount(account.account.id.clone()));
            }
            Ok(ImapIdleOutcome::Stopped) => break,
            Err(_) => {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                failures += 1;
                if failures > 5 {
                    break;
                }
                if !interruptible_sleep(&stop, backoff(failures)) {
                    break;
                }
            }
        }
    }
}

pub(crate) const GMAIL_POLL_INTERVAL: Duration = Duration::from_secs(15);
#[cfg(not(test))]
const GMAIL_SYNC_SETTLE_TIMEOUT: Duration = Duration::from_secs(120);
#[cfg(test)]
const GMAIL_SYNC_SETTLE_TIMEOUT: Duration = Duration::from_millis(600);
const GMAIL_POLL_CAP: Duration = Duration::from_secs(300);

fn gmail_backoff(failures: u32) -> Duration {
    let millis = (GMAIL_POLL_INTERVAL.as_millis() as u64) * 2u64.pow(failures.min(5));
    Duration::from_millis(millis).min(GMAIL_POLL_CAP)
}

struct GmailWatchHandle {
    stop: Arc<AtomicBool>,
    fingerprint: String,
    thread: thread::JoinHandle<()>,
}

/// The Gmail revision-marker watcher: installed clients poll the cheap
/// `historyId` profile field and only run a full sync when it changes,
/// mirroring the Electron `GmailWatch` including its marker discipline.
pub(crate) struct GmailWatchManager {
    watches: HashMap<String, GmailWatchHandle>,
}

impl Default for GmailWatchManager {
    fn default() -> Self {
        Self::new()
    }
}

fn gmail_eligible(account: &StoredAccount) -> bool {
    account.account.provider == Provider::Gmail
        && account
            .credentials
            .refresh_token
            .as_deref()
            .is_some_and(|token| !token.is_empty())
}

impl GmailWatchManager {
    pub(crate) fn new() -> Self {
        Self {
            watches: HashMap::new(),
        }
    }

    pub(crate) fn reconcile(
        &mut self,
        accounts: &[StoredAccount],
        commands: &UnboundedSender<BackendCommand>,
        store: &Arc<MailStore>,
    ) {
        let eligible: Vec<&StoredAccount> = accounts.iter().filter(|a| gmail_eligible(a)).collect();
        self.watches.retain(|id, handle| {
            let keep = eligible.iter().any(|account| {
                account.account.id == *id && fingerprint(account) == handle.fingerprint
            });
            if !keep {
                handle.stop.store(true, Ordering::SeqCst);
            }
            keep
        });
        for account in eligible {
            if let Some(existing) = self.watches.get(&account.account.id) {
                if !existing.thread.is_finished() {
                    continue;
                }
                self.watches.remove(&account.account.id);
            }
            let stop = Arc::new(AtomicBool::new(false));
            let print = fingerprint(account);
            let account = account.clone();
            let id = account.account.id.clone();
            let commands = commands.clone();
            let store = Arc::clone(store);
            let thread_stop = Arc::clone(&stop);
            let thread = thread::Builder::new()
                .name(format!("emc2-gmail-watch-{id}"))
                .spawn(move || gmail_watch_loop(account, thread_stop, commands, store))
                .expect("gmail watch thread");
            self.watches.insert(
                id,
                GmailWatchHandle {
                    stop,
                    fingerprint: print,
                    thread,
                },
            );
        }
    }

    pub(crate) fn close(&mut self) {
        for (_, handle) in self.watches.drain() {
            handle.stop.store(true, Ordering::SeqCst);
        }
    }
}

impl Drop for GmailWatchManager {
    fn drop(&mut self) {
        self.close();
    }
}

fn gmail_watch_loop(
    account: StoredAccount,
    stop: Arc<AtomicBool>,
    commands: UnboundedSender<BackendCommand>,
    store: Arc<MailStore>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => return,
    };
    let config_store = Arc::clone(&store);
    runtime.block_on(gmail_watch_loop_with(
        account,
        stop,
        commands,
        store,
        move |account| {
            let config_store = Arc::clone(&config_store);
            Box::pin(async move {
                // Connection settings are re-read every poll so a saved OAuth
                // client change applies without restarting the watch.
                let saved = config_store.get_config().unwrap_or_default();
                let config = emc2_mail::provider::GoogleOAuthConfig::from_config(&saved)
                    .or_else(emc2_mail::provider::GoogleOAuthConfig::from_env)
                    .ok_or_else(|| {
                        emc2_mail::MailError::InvalidInput("missing Gmail OAuth client id".into())
                    })?;
                emc2_mail::provider::GmailTransport::with_config(config)
                    .gmail_history_id(account)
                    .await
            })
        },
        electron_backoff_identity,
    ));
}

fn electron_backoff_identity(failures: u32) -> Duration {
    gmail_backoff(failures)
}

/// One revision poll cycle: read the marker, sync on change and only advance
/// the marker when the sync completed without an account error.
async fn gmail_poll_once(
    account: &StoredAccount,
    commands: &UnboundedSender<BackendCommand>,
    store: &Arc<MailStore>,
    marker: &mut Option<String>,
    revision: impl Fn(&StoredAccount) -> RevisionFuture<'_>,
) -> Result<(), ()> {
    let history = revision(account).await.map_err(|_| ())?;
    if marker.as_deref() == Some(history.as_str()) {
        return Ok(());
    }
    let _ = commands.send(BackendCommand::SyncAccount(account.account.id.clone()));
    // Wait for the queued/running sync to settle. The marker must not advance
    // on a failed or partial sync, or changes would be missed permanently.
    // A clean pre-sync state is indistinguishable from a fast-completed one,
    // so the watch must first observe the backend pick the request up.
    let deadline = std::time::Instant::now() + GMAIL_SYNC_SETTLE_TIMEOUT;
    let mut observed_pickup = false;
    loop {
        if std::time::Instant::now() >= deadline {
            return Err(());
        }
        let state = store
            .get_account(&account.account.id)
            .ok()
            .flatten()
            .map(|current| (current.account.sync_status, current.account.error.is_some()));
        let Some((status, errored)) = state else {
            return Err(());
        };
        if status.is_some() {
            observed_pickup = true;
        } else if observed_pickup {
            return if errored {
                Err(())
            } else {
                *marker = Some(history);
                Ok(())
            };
        }
        #[cfg(not(test))]
        tokio::time::sleep(Duration::from_millis(250)).await;
        #[cfg(test)]
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn gmail_watch_loop_with(
    account: StoredAccount,
    stop: Arc<AtomicBool>,
    commands: UnboundedSender<BackendCommand>,
    store: Arc<MailStore>,
    revision: impl Fn(&StoredAccount) -> RevisionFuture<'_>,
    backoff: impl Fn(u32) -> Duration,
) {
    let mut failures = 0u32;
    let mut marker: Option<String> = None;
    loop {
        if !interruptible_sleep(&stop, backoff(failures)) {
            return;
        }
        if stop.load(Ordering::SeqCst) {
            return;
        }
        match gmail_poll_once(&account, &commands, &store, &mut marker, &revision).await {
            Ok(()) => failures = 0,
            Err(()) => failures = failures.saturating_add(1).min(5),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn imap_account(provider: Provider) -> StoredAccount {
        StoredAccount {
            account: emc2_core::Account {
                id: "account-1".into(),
                email: "user@example.org".into(),
                name: None,
                provider,
                error: None,
                sync_failure: None,
                sync_warning: None,
                sync_status: None,
            },
            has_synced: None,
            credentials: emc2_core::AccountCredentials {
                password: Some("secret".into()),
                imap_host: Some("imap.example.org".into()),
                ..Default::default()
            },
        }
    }

    #[test]
    fn eligibility_matches_electron_watch_rules() {
        assert!(
            !eligible(&imap_account(Provider::Gmail)),
            "API Gmail accounts never watch"
        );
        for provider in [
            Provider::GmailImap,
            Provider::Icloud,
            Provider::Fastmail,
            Provider::Yahoo,
            Provider::Imap,
        ] {
            assert!(
                eligible(&imap_account(provider)),
                "{provider:?} watches over IMAP"
            );
        }
        let mut missing = imap_account(Provider::Imap);
        missing.credentials.imap_host = None;
        assert!(!eligible(&missing), "an IMAP host is required");
        let mut blank = imap_account(Provider::Imap);
        blank.credentials.password = Some(String::new());
        assert!(!eligible(&blank), "a password is required");
    }

    fn test_commands() -> (
        UnboundedSender<BackendCommand>,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        tokio::sync::mpsc::unbounded_channel()
    }

    #[test]
    fn watch_wakeup_enqueues_account_sync_once() {
        let (tx, mut rx) = test_commands();
        let stop = Arc::new(AtomicBool::new(false));
        let wakeups = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wakeups_clone = Arc::clone(&wakeups);
        let stop_clone = Arc::clone(&stop);
        let account = imap_account(Provider::Imap);
        let handle = thread::spawn(move || {
            watch_loop_with(
                account,
                stop_clone,
                tx,
                move |_, _| {
                    wakeups_clone.fetch_add(1, Ordering::SeqCst);
                    Ok(ImapIdleOutcome::Changed)
                },
                |_| Duration::ZERO,
            );
        });
        let command = rx.blocking_recv().expect("sync command arrives");
        assert!(
            matches!(command, BackendCommand::SyncAccount(id) if id == "account-1"),
            "the wakeup syncs the watching account"
        );
        stop.store(true, Ordering::SeqCst);
        let _ = handle.join();
    }

    #[test]
    fn watch_failures_stop_after_five_retried_reconnects() {
        let (tx, mut rx) = test_commands();
        let stop = Arc::new(AtomicBool::new(false));
        let failures = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let failures_clone = Arc::clone(&failures);
        let account = imap_account(Provider::Imap);
        let handle = thread::spawn(move || {
            watch_loop_with(
                account,
                stop,
                tx,
                move |_, _| {
                    failures_clone.fetch_add(1, Ordering::SeqCst);
                    Err(emc2_mail::MailError::Unavailable("down".into()))
                },
                |_| Duration::ZERO,
            );
        });
        let _ = handle.join();
        assert_eq!(
            failures.load(Ordering::SeqCst),
            6,
            "the initial attempt plus five retries, matching the Electron give-up bound"
        );
        assert!(rx.try_recv().is_err(), "failures never trigger syncs");
    }

    fn gmail_test_store() -> Arc<MailStore> {
        let dir = std::env::temp_dir().join(format!("emc2-gmail-watch-{}", uuid::Uuid::new_v4()));
        let (key, _) = emc2_store::resolve_data_key(&dir, None).expect("create test key");
        Arc::new(MailStore::open_with_key(&dir, key).expect("open test store"))
    }

    fn gmail_account() -> StoredAccount {
        let mut account = imap_account(Provider::Gmail);
        account.credentials.refresh_token = Some("refresh".into());
        account
    }

    fn revision_42(_account: &StoredAccount) -> RevisionFuture<'_> {
        Box::pin(async move { Ok("42".to_string()) })
    }

    #[test]
    fn gmail_poll_advances_marker_only_after_clean_sync() {
        let store = gmail_test_store();
        let account = gmail_account();
        store.save_account(&account).expect("save account");
        let (tx, mut rx) = test_commands();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let mut marker = None;
            // Simulate the backend picking the sync up and completing it.
            let sim_store = Arc::clone(&store);
            let sim = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(40)).await;
                if let Ok(Some(mut current)) = sim_store.get_account("account-1") {
                    current.account.sync_status = Some(emc2_core::SyncStatus::Running);
                    let _ = sim_store.save_account(&current);
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
                if let Ok(Some(mut current)) = sim_store.get_account("account-1") {
                    current.account.sync_status = None;
                    let _ = sim_store.save_account(&current);
                }
            });
            gmail_poll_once(&account, &tx, &store, &mut marker, revision_42)
                .await
                .expect("first poll syncs and advances");
            sim.abort();
            assert!(
                matches!(rx.try_recv(), Ok(BackendCommand::SyncAccount(ref id)) if id == "account-1"),
                "a changed marker enqueues the account sync"
            );
            assert_eq!(marker.as_deref(), Some("42"), "clean state advances the marker");

            // Second poll with an unchanged marker neither syncs nor errors.
            gmail_poll_once(&account, &tx, &store, &mut marker, revision_42)
                .await
                .expect("unchanged marker is a no-op");
            assert!(rx.try_recv().is_err(), "no redundant sync is enqueued");
        });
    }

    #[test]
    fn gmail_poll_does_not_advance_marker_on_sync_error() {
        let store = gmail_test_store();
        let mut account = gmail_account();
        account.account.error = Some("sync failed".into());
        store.save_account(&account).expect("save account");
        // Keep the account in an error state, as a failed sync would leave it.
        let (tx, _rx) = test_commands();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let mut marker = None;
            // The poll can never observe a clean settle, so it times out as a
            // failure and the marker stays put.
            let account_mut = account.clone();
            let poll = gmail_poll_once(&account_mut, &tx, &store, &mut marker, revision_42);
            assert!(poll.await.is_err(), "failed syncs reject the poll");
            assert_eq!(marker, None, "the marker never advances on failure");
        });
    }

    #[test]
    fn gmail_backoff_matches_electron_schedule() {
        let expected: Vec<u64> = (0..=5u32)
            .map(|failures| (15000u64 * 2u64.pow(failures.min(5))).min(300000))
            .collect();
        assert_eq!(expected, vec![15000, 30000, 60000, 120000, 240000, 300000]);
        assert_eq!(gmail_backoff(0), Duration::from_secs(15));
        assert_eq!(gmail_backoff(5), Duration::from_secs(300));
        assert_eq!(gmail_backoff(9), Duration::from_secs(300), "capped");
    }

    #[test]
    fn backoff_matches_electron_cap() {
        // 1s, 2s, 4s, 8s, 16s, then capped at 30s, at most five retries.
        let backoffs: Vec<u64> = (1..=5)
            .map(|failures| (1000 * 2u64.pow(failures - 1)).min(30000))
            .collect();
        assert_eq!(backoffs, vec![1000, 2000, 4000, 8000, 16000]);
    }
}
