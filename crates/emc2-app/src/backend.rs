use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::{Display, Formatter};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use emc2_core::{
    Account, AccountCredentials, AgentGrant, AgentProposal, AgentProposalReceipt,
    AgentProposalStatus, CalendarEvent, Commitment, ComposePreferences, Draft, DraftAttachment,
    DraftContent, Mail, MailContentNode, MailDirection, McpSettings, OutboxRecord, OutboxState,
    OutboxStatus, PrivacyWords, Project, ProjectDecision, RecentRecipient, Rule, SavedContact,
    SavedView, SendPayload, StoredAccount, SyncFailure, SyncFailureKind, SyncFailurePhase,
    SyncStatus, apply_sort_decision, embedded_attachment, image_source, parse_mail_content,
    sort_mail_local,
};
use emc2_mail::agent::approve_agent_proposal;
use emc2_mail::{
    GOOGLE_CLIENT_ID_KEY, GOOGLE_CLIENT_SECRET_KEY, GmailOAuthConnector, GmailOAuthRequest,
    GoogleOAuthConfig, LoopbackGmailOAuth, MailError, MailResult, MailService, MailTransport,
    start_mcp_server_shared, valid_account_email,
};
use emc2_store::{
    BackupPreview, BackupReport, DesktopPlatform, KeySource, KeyringSafeStorage, MailStore,
    SafeStorageAdapter, StoreError, proposal_content_digest, resolve_data_key,
    resolve_desktop_data_key,
};
use rune::Waker;
use tokio::sync::{Semaphore, mpsc as tokio_mpsc};

use crate::state::{AppState, BackendCommand, OAuthClientInput, ToastKind};

const KIND_DRAFT: &str = "draft";
const KIND_OUTBOX: &str = "outbox";
const KIND_COMMITMENT: &str = "commitment";
const KIND_PROJECT: &str = "project";
const KIND_PROPOSAL: &str = "proposal";
const KIND_ACCOUNT: &str = "account";
const KIND_COMPOSE: &str = "compose";
const DAY_MS: i64 = 86_400_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ProfileConfig {
    /// Synthetic in-memory data. This is the safe default because the desktop
    /// must never open a maintainer's saved mailbox unless explicitly asked.
    #[default]
    Demo,
    /// An explicitly selected encrypted mail profile.
    IsolatedProfile(PathBuf),
}

pub fn default_profile_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("emc2")
}

#[derive(Clone, Debug, PartialEq)]
pub enum BackendEvent {
    ConnectAccountFinished {
        error: Option<String>,
    },
    GmailOAuthStarted {
        url: String,
    },
    SyncStarted,
    SyncFinished {
        accounts: usize,
        messages: usize,
        last_sync: Option<i64>,
        error: Option<String>,
    },
    OutboxUpdated(Vec<OutboxStatus>),
    McpStatus {
        endpoint: Option<String>,
        error: Option<String>,
    },
    Notice {
        kind: ToastKind,
        message: String,
    },
    RemoteImageLoaded {
        src: String,
        result: Result<Arc<[u8]>, String>,
    },
}

#[derive(Debug)]
pub struct BackendError(String);

impl BackendError {
    fn new(error: impl Display) -> Self {
        Self(error.to_string())
    }
}

impl Display for BackendError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for BackendError {}

impl From<StoreError> for BackendError {
    fn from(error: StoreError) -> Self {
        Self::new(error)
    }
}

impl From<MailError> for BackendError {
    fn from(error: MailError) -> Self {
        Self::new(error)
    }
}

impl From<std::io::Error> for BackendError {
    fn from(error: std::io::Error) -> Self {
        Self::new(error)
    }
}

#[derive(Clone)]
struct EventSink {
    events: mpsc::Sender<BackendEvent>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl EventSink {
    fn emit(&self, event: BackendEvent) {
        if self.events.send(event).is_ok()
            && let Ok(waker) = self.waker.lock()
            && let Some(wake) = waker.as_ref()
        {
            wake();
        }
    }

    fn notice(&self, kind: ToastKind, message: impl Into<String>) {
        self.emit(BackendEvent::Notice {
            kind,
            message: message.into(),
        });
    }

    fn error(&self, error: impl Display) {
        self.notice(ToastKind::Error, error.to_string());
    }
}

/// A live transport chosen per account. Gmail accounts use the Gmail API
/// transport; every other provider uses the IMAP/SMTP implementation. Google
/// client configuration is read from encrypted connection settings for every
/// use so a secret entered during onboarding also authorizes later refreshes.
struct ProviderDispatch {
    store: Arc<MailStore>,
}

impl ProviderDispatch {
    fn new(store: Arc<MailStore>) -> Self {
        Self { store }
    }

    fn for_account(&self, account: &StoredAccount) -> emc2_mail::LiveTransport {
        let oauth = self
            .store
            .get_config()
            .ok()
            .and_then(|config| GoogleOAuthConfig::from_config(&config));
        emc2_mail::LiveTransport::for_account_with_config(account, oauth)
    }
}

impl MailTransport for ProviderDispatch {
    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<Vec<emc2_core::Mail>>> {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport.sync_inbox(account, limit).await
        })
    }

    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a emc2_core::Mail,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<()>> {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport.archive_remote(account, mail).await
        })
    }

    fn set_unread_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a emc2_core::Mail,
        unread: bool,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<()>> {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport.set_unread_remote(account, mail, unread).await
        })
    }

    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a emc2_core::Mail,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<()>> {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport.trash_remote(account, mail).await
        })
    }

    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<emc2_mail::SendResult>> {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport.send_message(account, draft).await
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct StateSnapshot {
    pub accounts: Vec<Account>,
    pub messages: Vec<Mail>,
    pub drafts: Vec<Draft>,
    pub outbox: Vec<OutboxStatus>,
    pub rules: Vec<Rule>,
    pub commitments: Vec<Commitment>,
    pub projects: Vec<Project>,
    pub decisions: Vec<ProjectDecision>,
    pub calendar_events: Vec<CalendarEvent>,
    pub contacts: Vec<SavedContact>,
    pub recent_recipients: Vec<RecentRecipient>,
    pub proposals: Vec<AgentProposal>,
    pub saved_views: Vec<SavedView>,
    pub mcp: McpSettings,
    pub compose_prefs: ComposePreferences,
    pub privacy_words: PrivacyWords,
    pub last_sync: Option<i64>,
}

/// Serialize every provider mutation and sync through the transport object
/// shared by the backend and MCP server. Provider success/failure ordering is
/// therefore stable even when MCP work is outside the worker command queue.
struct SerializingTransport {
    inner: Arc<dyn MailTransport>,
    gate: tokio::sync::Mutex<()>,
}

impl SerializingTransport {
    fn new(inner: Arc<dyn MailTransport>) -> Self {
        Self {
            inner,
            gate: tokio::sync::Mutex::new(()),
        }
    }
}

impl MailTransport for SerializingTransport {
    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.sync_inbox(account, limit).await
        })
    }

    fn validate_account<'a>(
        &'a self,
        account: &'a StoredAccount,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.validate_account(account).await
        })
    }

    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.archive_remote(account, mail).await
        })
    }

    fn set_unread_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.set_unread_remote(account, mail, unread).await
        })
    }

    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.trash_remote(account, mail).await
        })
    }

    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<emc2_mail::SendResult>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.send_message(account, draft).await
        })
    }
}

fn desktop_platform() -> DesktopPlatform {
    if cfg!(target_os = "linux") {
        DesktopPlatform::Linux
    } else if cfg!(target_os = "macos") {
        DesktopPlatform::MacOS
    } else if cfg!(target_os = "windows") {
        DesktopPlatform::Windows
    } else {
        DesktopPlatform::Other
    }
}

fn resolve_profile_key(
    path: &std::path::Path,
    safe_storage: &dyn SafeStorageAdapter,
) -> Result<(emc2_store::DataKey, KeySource), BackendError> {
    if let Ok(explicit) = std::env::var("MAIL_DATA_KEY") {
        let (key, source) = resolve_data_key(path, Some(&explicit))?;
        return Ok((key, source));
    }
    resolve_desktop_data_key(path, desktop_platform(), safe_storage).map_err(BackendError::from)
}

/// Owns the desktop side of the asynchronous backend. Commands are cheap to
/// submit from Rune handlers; SQLite, network sync, sending and MCP work all
/// run on a dedicated Tokio runtime thread.
pub struct BackendBridge {
    commands: tokio_mpsc::UnboundedSender<BackendCommand>,
    events: mpsc::Receiver<BackendEvent>,
    waker: Arc<Mutex<Option<Waker>>>,
    snapshots: Arc<Mutex<Option<StateSnapshot>>>,
    store: Arc<MailStore>,
    profile_dir: PathBuf,
    key_source: Option<KeySource>,
}

impl BackendBridge {
    pub fn connect(profile: &ProfileConfig) -> Result<Option<Self>, BackendError> {
        let ProfileConfig::IsolatedProfile(path) = profile else {
            return Ok(None);
        };
        let safe_storage = KeyringSafeStorage::new(path.clone());
        Self::connect_with_safe_storage(profile, &safe_storage)
    }

    /// Open a profile through an injected protected-key boundary. Production
    /// startup uses `connect`, which supplies the OS-backed adapter; tests use
    /// this entry point with fake adapters. Existing protected profiles are
    /// never emulated, replaced or weakened.
    pub fn connect_with_safe_storage(
        profile: &ProfileConfig,
        safe_storage: &dyn SafeStorageAdapter,
    ) -> Result<Option<Self>, BackendError> {
        let ProfileConfig::IsolatedProfile(path) = profile else {
            return Ok(None);
        };
        let (key, key_source) = resolve_profile_key(path, safe_storage)?;
        let store = Arc::new(MailStore::open_with_key(path, key)?);
        let transport = Arc::new(ProviderDispatch::new(Arc::clone(&store)));
        Ok(Some(Self::with_shared_store_parts(
            store,
            path.clone(),
            transport,
            Some(key_source),
            Arc::new(LoopbackGmailOAuth::new()),
        )))
    }

    pub fn with_transport(
        store: MailStore,
        profile_dir: PathBuf,
        transport: Arc<dyn MailTransport>,
    ) -> Self {
        Self::with_transport_and_key_source(store, profile_dir, transport, None)
    }

    fn with_transport_and_key_source(
        store: MailStore,
        profile_dir: PathBuf,
        transport: Arc<dyn MailTransport>,
        key_source: Option<KeySource>,
    ) -> Self {
        Self::with_shared_store_parts(
            Arc::new(store),
            profile_dir,
            transport,
            key_source,
            Arc::new(LoopbackGmailOAuth::new()),
        )
    }

    pub fn with_shared_store(
        store: Arc<MailStore>,
        profile_dir: PathBuf,
        transport: Arc<dyn MailTransport>,
    ) -> Self {
        Self::with_shared_store_and_oauth(
            store,
            profile_dir,
            transport,
            Arc::new(LoopbackGmailOAuth::new()),
        )
    }

    pub fn with_shared_store_and_oauth(
        store: Arc<MailStore>,
        profile_dir: PathBuf,
        transport: Arc<dyn MailTransport>,
        gmail_oauth: Arc<dyn GmailOAuthConnector>,
    ) -> Self {
        Self::with_shared_store_parts(store, profile_dir, transport, None, gmail_oauth)
    }

    fn with_shared_store_parts(
        store: Arc<MailStore>,
        profile_dir: PathBuf,
        transport: Arc<dyn MailTransport>,
        key_source: Option<KeySource>,
        gmail_oauth: Arc<dyn GmailOAuthConnector>,
    ) -> Self {
        let transport: Arc<dyn MailTransport> = Arc::new(SerializingTransport::new(transport));
        let (commands, mut command_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();
        let (events, event_rx) = mpsc::channel::<BackendEvent>();
        let waker = Arc::new(Mutex::new(None::<Waker>));
        let sink = EventSink {
            events,
            waker: Arc::clone(&waker),
        };
        let worker_store = Arc::clone(&store);
        let snapshots = Arc::new(Mutex::new(None));
        let worker_snapshots = Arc::clone(&snapshots);
        thread::Builder::new()
            .name("emc2-backend".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1)
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        sink.error(format!("Backend runtime unavailable: {error}"));
                        return;
                    }
                };
                runtime.block_on(async move {
                    let service = Arc::new(MailService::new_shared(
                        Arc::clone(&worker_store),
                        transport,
                    ));
                    let mut worker = BackendWorker {
                        store: worker_store,
                        service,
                        sink,
                        snapshots: worker_snapshots,
                        mcp: None,
                        remote_image_permits: Arc::new(Semaphore::new(6)),
                        previous_outbox_tick: now_ms(),
                        gmail_oauth,
                        gmail_oauth_active: Arc::new(AtomicBool::new(false)),
                    };
                    worker.recover_outbox_on_restart();
                    worker.restore_mcp().await;
                    let unsynced_accounts = worker.store.list_accounts().map_or_else(
                        |_| Vec::new(),
                        |accounts| {
                            accounts
                                .into_iter()
                                .filter(|account| account.has_synced != Some(true))
                                .map(|account| account.account.id)
                                .collect()
                        },
                    );
                    if !unsynced_accounts.is_empty() {
                        worker.sync_accounts(unsynced_accounts).await;
                    }
                    let mut outbox_tick = tokio::time::interval(Duration::from_millis(250));
                    loop {
                        tokio::select! {
                            command = command_rx.recv() => {
                                let Some(command) = command else { break };
                                worker.handle_command(command).await;
                            }
                            _ = outbox_tick.tick() => {
                                worker.process_outbox_tick().await;
                            }
                        }
                    }
                    worker.shutdown_mcp().await;
                });
            })
            .expect("spawn emc2 backend thread");
        Self {
            commands,
            events: event_rx,
            waker,
            snapshots,
            store,
            profile_dir,
            key_source,
        }
    }

    pub fn set_waker(&self, waker: Waker) {
        if let Ok(mut slot) = self.waker.lock() {
            *slot = Some(waker);
        }
    }

    pub fn send(&self, command: BackendCommand) -> Result<(), BackendError> {
        self.commands
            .send(command)
            .map_err(|_| BackendError("Backend is no longer running.".into()))
    }

    pub fn drain_events(&self) -> Vec<BackendEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            events.push(event);
        }
        events
    }

    pub fn recv_event(&self, timeout: Duration) -> Option<BackendEvent> {
        self.events.recv_timeout(timeout).ok()
    }

    pub(crate) fn take_snapshot(&self) -> Option<StateSnapshot> {
        self.snapshots.lock().ok().and_then(|mut slot| slot.take())
    }

    pub fn store(&self) -> &MailStore {
        &self.store
    }

    pub fn profile_dir(&self) -> &PathBuf {
        &self.profile_dir
    }

    pub fn uses_linux_local_key_fallback(&self) -> bool {
        self.key_source == Some(KeySource::LinuxLocalFallback)
    }

    /// Export a user-passphrase backup. This direct bridge method is the
    /// backend-owned contract until the UI command enum can carry a passphrase.
    pub fn export_backup_with_passphrase(
        &self,
        passphrase: &str,
    ) -> Result<emc2_store::BackupExport, BackendError> {
        self.store
            .export_backup(passphrase)
            .map_err(BackendError::from)
    }

    pub fn preview_backup_with_passphrase(
        &self,
        file: &str,
        passphrase: &str,
    ) -> Result<BackupPreview, BackendError> {
        self.store
            .preview_backup(file, passphrase)
            .map_err(BackendError::from)
    }

    pub fn import_preview_backup(
        &self,
        file: &str,
        passphrase: &str,
        token: &str,
    ) -> Result<BackupReport, BackendError> {
        self.store
            .import_preview_backup(file, passphrase, token)
            .map_err(BackendError::from)
    }

    /// Read the initial profile once at startup, before the first frame. The
    /// frame loop itself never performs this file or database work.
    pub fn initial_state(&self) -> Result<AppState, BackendError> {
        let mut state = AppState::empty();
        state.demo_mode = false;
        state.linux_local_key_fallback = self.uses_linux_local_key_fallback();
        state.accounts = self
            .store
            .list_accounts()?
            .into_iter()
            .map(|stored| stored.account)
            .collect();
        state.messages = self.store.list_mails()?;
        state.drafts = self.store.list_records(KIND_DRAFT)?;
        state.outbox = self.store.outbox_statuses()?;
        state.rules = self.store.list_rules()?;
        let workspace = self.store.workspace()?;
        state.commitments = workspace.commitments;
        state.projects = workspace.projects;
        state.decisions = workspace.decisions;
        state.proposals = workspace.proposals;
        state.calendar_events = self.store.list_calendar_events()?;
        state.contacts = self.store.list_contacts()?;
        state.recent_recipients = self.store.list_recent_recipients(None)?;
        state.saved_views = self.store.list_views()?;
        state.mcp = self.store.get_mcp_settings()?;
        state.compose_prefs = self.store.get_compose_preferences()?;
        state.privacy_words = self.store.get_privacy_words()?;
        state.last_sync = self.store.get_last_sync()?;
        if let Some(seconds) = state.compose_prefs.undo_send_seconds {
            state.undo_send_delay_secs = u64::from(seconds);
        }
        Ok(state)
    }
}

fn clean_google_oauth_input(value: &str, label: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 2000
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(format!("Enter a valid Google OAuth {label}."));
    }
    Ok(value.to_string())
}

fn merge_google_oauth_config(
    saved: BTreeMap<String, String>,
    input: Option<OAuthClientInput>,
) -> Result<(GoogleOAuthConfig, Option<BTreeMap<String, String>>), String> {
    let mut merged = saved;
    let mut dirty = false;
    if let Some(input) = input {
        if let Some(client_id) = input.client_id {
            let client_id = clean_google_oauth_input(&client_id, "client ID")?;
            dirty |= merged.get(GOOGLE_CLIENT_ID_KEY) != Some(&client_id);
            merged.insert(GOOGLE_CLIENT_ID_KEY.into(), client_id);
        }
        if let Some(client_secret) = input.client_secret {
            let client_secret = clean_google_oauth_input(&client_secret, "client secret")?;
            dirty |= merged.get(GOOGLE_CLIENT_SECRET_KEY) != Some(&client_secret);
            merged.insert(GOOGLE_CLIENT_SECRET_KEY.into(), client_secret);
        }
    }
    let config = GoogleOAuthConfig::from_config(&merged).ok_or_else(|| {
        "Google OAuth is not configured. Enter a Google Cloud Desktop app client ID and client secret.".to_string()
    })?;
    if config.client_secret.is_none() {
        return Err(
            "Google OAuth requires the Desktop app client secret. Enter it or save it in connection settings.".into(),
        );
    }
    config.validate().map_err(|error| error.to_string())?;
    Ok((config, dirty.then_some(merged)))
}

#[allow(clippy::too_many_arguments)]
async fn complete_gmail_oauth(
    store: Arc<MailStore>,
    service: Arc<MailService>,
    sink: EventSink,
    snapshots: Arc<Mutex<Option<StateSnapshot>>>,
    connector: Arc<dyn GmailOAuthConnector>,
    email_hint: Option<String>,
    name: Option<String>,
    oauth_config: GoogleOAuthConfig,
    config_to_save: Option<BTreeMap<String, String>>,
    existing_refresh_token: Option<String>,
) -> Result<(), String> {
    let browser_sink = sink.clone();
    let outcome = connector
        .connect(
            GmailOAuthRequest {
                config: oauth_config,
                login_hint: email_hint.clone(),
                existing_refresh_token,
            },
            Box::new(move |url| {
                browser_sink.emit(BackendEvent::GmailOAuthStarted { url });
            }),
        )
        .await
        .map_err(|error| format!("Google sign-in did not complete. {error}"))?;

    let accounts = store
        .list_accounts()
        .map_err(|error| format!("Unable to read connected accounts: {error}"))?;
    let existing = accounts
        .iter()
        .find(|account| {
            account.account.provider == emc2_core::Provider::Gmail
                && account.account.email.eq_ignore_ascii_case(&outcome.email)
        })
        .cloned();
    if email_hint
        .as_deref()
        .is_some_and(|hint| !hint.eq_ignore_ascii_case(&outcome.email))
    {
        return Err(
            "The selected Google account does not match the email hint entered in Emc².".into(),
        );
    }
    let refresh_token = outcome.refresh_token.or_else(|| {
        existing
            .as_ref()
            .and_then(|account| account.credentials.refresh_token.clone())
    });
    let Some(refresh_token) = refresh_token else {
        return Err(
            "Google did not return offline access and no existing Gmail grant is available. Remove the app's access in Google Account security settings, then connect again.".into(),
        );
    };

    if let Some(config) = config_to_save {
        store.save_config(&config).map_err(|error| {
            format!("The OAuth client configuration could not be saved: {error}")
        })?;
    }

    let existing_id = existing.as_ref().map(|account| account.account.id.clone());
    let id = match existing_id.or_else(|| {
        (1usize..)
            .map(|index| format!("acct-local-{index}"))
            .find(|candidate| {
                accounts
                    .iter()
                    .all(|account| account.account.id != *candidate)
            })
    }) {
        Some(id) => id,
        None => return Err("Unable to allocate an account id.".into()),
    };
    let account = StoredAccount {
        account: Account {
            id: id.clone(),
            email: outcome.email,
            name: name.or_else(|| {
                existing
                    .as_ref()
                    .and_then(|account| account.account.name.clone())
            }),
            provider: emc2_core::Provider::Gmail,
            error: existing
                .as_ref()
                .and_then(|account| account.account.error.clone()),
            sync_failure: existing
                .as_ref()
                .and_then(|account| account.account.sync_failure.clone()),
            sync_warning: existing
                .as_ref()
                .and_then(|account| account.account.sync_warning.clone()),
            sync_status: None,
        },
        has_synced: existing
            .as_ref()
            .and_then(|account| account.has_synced)
            .or(Some(false)),
        credentials: AccountCredentials {
            refresh_token: Some(refresh_token),
            password: None,
            imap_host: None,
            smtp_host: None,
            imap_port: None,
            smtp_port: None,
            username: None,
        },
    };
    if let Err(error) = service.transport().validate_account(&account).await {
        return Err(format!("Could not validate the Gmail connection. {error}"));
    }
    store
        .save_account(&account)
        .map_err(|error| format!("The account could not be saved locally: {error}"))?;
    publish_state_snapshot(&store, &snapshots);
    sink.emit(BackendEvent::ConnectAccountFinished { error: None });

    sink.emit(BackendEvent::SyncStarted);
    let result = service.sync_account(&id).await;
    publish_state_snapshot(&store, &snapshots);
    let last_sync = store.get_last_sync().unwrap_or(None);
    match result {
        Ok(messages) => sink.emit(BackendEvent::SyncFinished {
            accounts: 1,
            messages: messages.len(),
            last_sync,
            error: None,
        }),
        Err(error) => sink.emit(BackendEvent::SyncFinished {
            accounts: 1,
            messages: 0,
            last_sync,
            error: Some(error.to_string()),
        }),
    }
    Ok(())
}

fn capture_state_snapshot(store: &Arc<MailStore>) -> Option<StateSnapshot> {
    let workspace = store.workspace().ok()?;
    Some(StateSnapshot {
        accounts: store
            .list_accounts()
            .ok()?
            .into_iter()
            .map(|stored| stored.account)
            .collect(),
        messages: store.list_mails().ok()?,
        drafts: store.list_records(KIND_DRAFT).ok()?,
        outbox: store.outbox_statuses().ok()?,
        rules: store.list_rules().ok()?,
        commitments: workspace.commitments,
        projects: workspace.projects,
        decisions: workspace.decisions,
        calendar_events: store.list_calendar_events().ok()?,
        contacts: store.list_contacts().ok()?,
        recent_recipients: store.list_recent_recipients(None).ok()?,
        proposals: workspace.proposals,
        saved_views: store.list_views().ok()?,
        mcp: store.get_mcp_settings().ok()?,
        compose_prefs: store.get_compose_preferences().ok()?,
        privacy_words: store.get_privacy_words().ok()?,
        last_sync: store.get_last_sync().ok()?,
    })
}

fn publish_state_snapshot(store: &Arc<MailStore>, snapshots: &Arc<Mutex<Option<StateSnapshot>>>) {
    if let Some(snapshot) = capture_state_snapshot(store)
        && let Ok(mut slot) = snapshots.lock()
    {
        *slot = Some(snapshot);
    }
}

struct BackendWorker {
    store: Arc<MailStore>,
    service: Arc<MailService>,
    sink: EventSink,
    snapshots: Arc<Mutex<Option<StateSnapshot>>>,
    mcp: Option<emc2_mail::McpServerHandle>,
    remote_image_permits: Arc<Semaphore>,
    previous_outbox_tick: i64,
    gmail_oauth: Arc<dyn GmailOAuthConnector>,
    gmail_oauth_active: Arc<AtomicBool>,
}

impl BackendWorker {
    fn recover_outbox_on_restart(&self) {
        match self.store.recover_pending_on_restart() {
            Ok(0) => {}
            Ok(count) => {
                self.emit_outbox();
                self.sink.notice(
                    ToastKind::Warning,
                    format!("{count} queued message(s) held for review after restart"),
                );
            }
            Err(error) => self.sink.error(error),
        }
    }

    async fn handle_command(&mut self, command: BackendCommand) {
        let result = match command {
            BackendCommand::SaveMail(mail) => self.save_mail_provider_backed(mail).await,
            BackendCommand::DeleteMail(id) => self.trash_mail_provider_backed(&id).await,
            BackendCommand::SaveRule(rule) => {
                self.store.save_rule(&rule).map_err(BackendError::from)
            }
            BackendCommand::DeleteRule(id) => self
                .store
                .delete_rule(&id)
                .map(|_| ())
                .map_err(BackendError::from),
            BackendCommand::SaveDraft(draft) => self.save_draft(draft),
            BackendCommand::DeleteDraft(id) => self.delete_draft(&id),
            BackendCommand::SendMail {
                outbox_id,
                account_id,
                content,
                due_at,
            } => self.enqueue_outbox(outbox_id, account_id, content, due_at),
            BackendCommand::CancelOutbox(id) => self.cancel_outbox(&id),
            BackendCommand::ConnectAccount {
                provider,
                email,
                name,
                password,
                imap_host,
                imap_port,
                smtp_host,
                smtp_port,
                oauth,
            } => {
                self.connect_account(
                    provider, email, name, password, imap_host, imap_port, smtp_host, smtp_port,
                    oauth,
                )
                .await;
                return;
            }
            BackendCommand::RemoveAccount(id) => self.remove_account(&id),
            BackendCommand::SyncAccount(id) => {
                self.sync_accounts(vec![id]).await;
                return;
            }
            BackendCommand::RenameAccount { account_id, name } => {
                self.rename_account(&account_id, name)
            }
            BackendCommand::SaveCommitment(commitment) => self.save_commitment(&commitment),
            BackendCommand::SaveProject(project) => self.save_project(&project),
            BackendCommand::SaveCalendarEvent(event) => self.save_calendar_event(&event),
            BackendCommand::SaveContact(contact) => self
                .store
                .save_contact(&contact)
                .map(|_| ())
                .map_err(BackendError::from),
            BackendCommand::SaveComposePreferences(preferences) => self
                .store
                .save_compose_preferences(&preferences)
                .map_err(BackendError::from),
            BackendCommand::SavePrivacyWords(words) => self
                .store
                .save_privacy_words(&words)
                .map_err(BackendError::from),
            BackendCommand::SyncAll => {
                self.sync_all().await;
                return;
            }
            BackendCommand::UpdateMcp(settings) => {
                self.update_mcp(settings).await;
                return;
            }
            BackendCommand::ApproveProposal(id) => {
                self.approve_proposal(&id).await;
                return;
            }
            BackendCommand::RejectProposal(id) => self.reject_proposal(&id),
            BackendCommand::ExportBackup => Err(BackendError(
                "Backup export requires a user passphrase. The backup UI command does not carry one yet; no unprotected or database-key backup was written.".into(),
            )),
            BackendCommand::LoadRemoteImage { mail_id, src } => {
                self.load_remote_image(mail_id, src);
                return;
            }
            BackendCommand::LoadEmbeddedImage {
                mail_id,
                attachment_id,
                key,
            } => {
                self.load_embedded_image(mail_id, attachment_id, key);
                return;
            }
        };
        if let Err(error) = result {
            self.sink.error(error);
        }
        // Canonical snapshots are the correction mechanism for optimistic UI
        // state, including after a provider action is refused or fails.
        self.publish_snapshot();
    }

    async fn save_mail_provider_backed(&self, requested: Mail) -> Result<(), BackendError> {
        let Some(before) = self.store.get_mail(&requested.id)? else {
            // A command for unknown local mail cannot be a provider mutation.
            // Keep it cache-local rather than inventing provider state.
            return self.store.save_mail(&requested).map_err(BackendError::from);
        };
        if before.account_id != requested.account_id || before.remote_id != requested.remote_id {
            return Err(BackendError(
                "Cached message identity changed. Refresh before acting.".into(),
            ));
        }
        let unread_changed = before.unread != requested.unread;
        let archive_changed = before.archived != requested.archived;
        let restore_inbox = before.archived && !requested.archived;
        if restore_inbox {
            return Err(BackendError(
                "Inbox restoration requires a provider restore-inbox transport adapter; no local state was changed.".into(),
            ));
        }
        let labels_changed = before.label_ids != requested.label_ids;
        if labels_changed && !unread_changed && !archive_changed {
            return Err(BackendError(
                "Custom Gmail label mutation requires a provider label transport adapter; no local state was changed.".into(),
            ));
        }
        if let Some(until) = requested.snoozed_until {
            let now = now_ms();
            if requested.snoozed_until != before.snoozed_until
                && (until < now || until > now + 366 * DAY_MS)
            {
                return Err(BackendError(
                    "Choose a snooze time within the next year.".into(),
                ));
            }
        }
        if requested.handled != before.handled && requested.handled.is_some() {
            if requested.direction == Some(MailDirection::Sent) {
                return Err(BackendError("Sent mail cannot be marked handled.".into()));
            }
            if requested.archived {
                return Err(BackendError(
                    "Archived mail cannot be marked handled. Move it to Inbox first.".into(),
                ));
            }
        }

        let account = self
            .store
            .get_account(&before.account_id)?
            .ok_or_else(|| BackendError("Account not found.".into()))?;
        // The worker queue serializes UI commands, and SerializingTransport
        // extends the same ordering to MCP users of this MailService.
        if unread_changed {
            self.service
                .transport()
                .set_unread_remote(&account, &before, requested.unread)
                .await?;
        }
        if archive_changed {
            self.service
                .transport()
                .archive_remote(&account, &before)
                .await?;
        }

        // Provider work is complete. Re-read before writing so a concurrent
        // local pin/snooze/handled or sync update is not overwritten by the
        // optimistic snapshot carried in this command.
        let mut updated = self.store.get_mail(&requested.id)?.ok_or_else(|| {
            BackendError("Message changed or disappeared after the provider update.".into())
        })?;
        if unread_changed {
            updated.unread = requested.unread;
            let mut labels = updated.label_ids.unwrap_or_default();
            labels.retain(|label| label != "UNREAD");
            if requested.unread {
                labels.push("UNREAD".into());
                labels.sort();
                labels.dedup();
            }
            updated.label_ids = Some(labels);
        }
        if archive_changed {
            updated.archived = true;
            updated.snoozed_until = None;
            if let Some(labels) = updated.label_ids.as_mut() {
                labels.retain(|label| label != "INBOX");
            }
        }
        if before.pinned != requested.pinned {
            updated.pinned = requested.pinned;
        }
        if before.snoozed_until != requested.snoozed_until && !archive_changed {
            updated.snoozed_until = requested.snoozed_until;
        }
        if before.handled != requested.handled {
            updated.handled = requested.handled.clone();
        }
        if before.category != requested.category {
            updated.category = requested.category;
        }
        if before.relevance != requested.relevance {
            updated.relevance = requested.relevance;
        }
        if before.reason != requested.reason {
            updated.reason = requested.reason.clone();
        }
        self.store.save_mail(&updated)?;
        Ok(())
    }

    async fn trash_mail_provider_backed(&self, id: &str) -> Result<(), BackendError> {
        self.service.trash_mail(id).await?;
        Ok(())
    }

    fn load_remote_image(&self, mail_id: String, src: String) {
        let valid = self
            .store
            .get_mail(&mail_id)
            .ok()
            .flatten()
            .is_some_and(|mail| mail_image_sources(&mail).contains(&src));
        if !valid {
            self.sink.emit(BackendEvent::RemoteImageLoaded {
                src,
                result: Err("This email does not contain that image.".into()),
            });
            return;
        }
        let sink = self.sink.clone();
        let permits = self.remote_image_permits.clone();
        tokio::spawn(async move {
            let result = match permits.acquire_owned().await {
                Ok(_permit) => emc2_mail::fetch_remote_image(&src)
                    .await
                    .map(|image| Arc::<[u8]>::from(image.bytes))
                    .map_err(|error| error.to_string()),
                Err(_) => Err("Remote image loader stopped.".into()),
            };
            sink.emit(BackendEvent::RemoteImageLoaded { src, result });
        });
    }

    fn load_embedded_image(&self, mail_id: String, attachment_id: String, key: String) {
        let result = (|| {
            let mail = self
                .store
                .get_mail(&mail_id)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "This email is unavailable.".to_string())?;
            let attachments = mail.attachments.as_deref().unwrap_or(&[]);
            let referenced = mail
                .html
                .as_ref()
                .and_then(|html| html.as_deref())
                .and_then(|html| parse_mail_content(html, false))
                .is_some_and(|nodes| {
                    references_embedded_image(&nodes, attachments, &attachment_id)
                });
            if !referenced {
                return Err("This email does not contain that embedded image.".to_string());
            }
            self.store
                .get_attachment_bytes(&mail_id, &attachment_id)
                .map_err(|error| error.to_string())?
                .map(Arc::<[u8]>::from)
                .ok_or_else(|| "Embedded image bytes are unavailable.".to_string())
        })();
        self.sink
            .emit(BackendEvent::RemoteImageLoaded { src: key, result });
    }

    fn save_draft(&self, draft: Draft) -> Result<(), BackendError> {
        if self.store.get_account(&draft.account_id)?.is_none() {
            return Err(BackendError("Draft account not found.".into()));
        }
        self.ensure_draft_editable(&draft.id)?;
        self.store
            .put_record(KIND_DRAFT, &draft.id, &draft)
            .map_err(BackendError::from)
    }

    fn delete_draft(&self, id: &str) -> Result<(), BackendError> {
        self.ensure_draft_editable(id)?;
        self.store
            .delete_record(KIND_DRAFT, id)
            .map(|_| ())
            .map_err(BackendError::from)
    }

    fn ensure_draft_editable(&self, id: &str) -> Result<(), BackendError> {
        if self
            .store
            .list_outbox()?
            .iter()
            .any(|entry| entry.status.source_draft_id == id)
        {
            return Err(BackendError(
                "Review this draft in the Outbox before editing or deleting it.".into(),
            ));
        }
        Ok(())
    }

    fn save_commitment(&self, commitment: &Commitment) -> Result<(), BackendError> {
        let current: Option<Commitment> = self.store.get_record(KIND_COMMITMENT, &commitment.id)?;
        self.store
            .save_commitment(commitment, current.as_ref().map(|item| item.revision))?;
        Ok(())
    }

    fn save_project(&self, project: &Project) -> Result<(), BackendError> {
        let current: Option<Project> = self.store.get_record(KIND_PROJECT, &project.id)?;
        self.store
            .save_project(project, current.as_ref().map(|item| item.revision))?;
        Ok(())
    }

    fn save_calendar_event(&self, event: &CalendarEvent) -> Result<(), BackendError> {
        let current = self.store.get_calendar_event(&event.id)?;
        self.store
            .save_calendar_event(event, current.as_ref().map(|item| item.revision))?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn connect_account(
        &mut self,
        provider: emc2_core::Provider,
        email: String,
        name: Option<String>,
        password: Option<String>,
        imap_host: Option<String>,
        imap_port: Option<u16>,
        smtp_host: Option<String>,
        smtp_port: Option<u16>,
        oauth: Option<OAuthClientInput>,
    ) {
        let finish = |error: Option<String>| {
            self.sink
                .emit(BackendEvent::ConnectAccountFinished { error });
        };
        let email_trimmed = email.trim();
        if provider != emc2_core::Provider::Gmail && email_trimmed.is_empty() {
            finish(Some("Enter a valid email address.".into()));
            return;
        }
        if !email_trimmed.is_empty() && !valid_account_email(email_trimmed) {
            finish(Some("Enter a valid email address.".into()));
            return;
        }
        if provider == emc2_core::Provider::Gmail {
            self.start_gmail_oauth(
                (!email_trimmed.is_empty()).then(|| email_trimmed.to_string()),
                name,
                oauth,
            );
            return;
        }
        if provider != emc2_core::Provider::Gmail
            && password
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
        {
            finish(Some("Enter the provider-issued app password.".into()));
            return;
        }
        if provider == emc2_core::Provider::Imap
            && (imap_host
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
                || smtp_host
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty()))
        {
            finish(Some(
                "Custom IMAP requires both IMAP and SMTP hosts.".into(),
            ));
            return;
        }
        let accounts = match self.store.list_accounts() {
            Ok(accounts) => accounts,
            Err(error) => {
                finish(Some(format!("Unable to read connected accounts: {error}")));
                return;
            }
        };
        let existing = accounts
            .iter()
            .find(|account| {
                account.account.provider == provider
                    && account.account.email.eq_ignore_ascii_case(email_trimmed)
            })
            .cloned();
        let existing_id = existing.as_ref().map(|account| account.account.id.clone());
        let id = match existing_id.or_else(|| {
            (1usize..)
                .map(|index| format!("acct-local-{index}"))
                .find(|candidate| {
                    accounts
                        .iter()
                        .all(|account| account.account.id != *candidate)
                })
        }) {
            Some(id) => id,
            None => {
                finish(Some("Unable to allocate an account id.".into()));
                return;
            }
        };
        let preset = emc2_mail::ProviderPresets::for_provider(provider);
        let imap_host = imap_host.or_else(|| preset.as_ref().map(|preset| preset.imap_host.into()));
        let imap_port = imap_port.or_else(|| preset.as_ref().map(|preset| preset.imap_port));
        let smtp_host = smtp_host.or_else(|| preset.as_ref().map(|preset| preset.smtp_host.into()));
        let smtp_port = smtp_port.or_else(|| preset.as_ref().map(|preset| preset.smtp_port));
        let account = StoredAccount {
            account: Account {
                id: id.clone(),
                email: existing
                    .as_ref()
                    .map(|account| account.account.email.clone())
                    .unwrap_or_else(|| email_trimmed.to_string()),
                name: name.or_else(|| {
                    existing
                        .as_ref()
                        .and_then(|account| account.account.name.clone())
                }),
                provider,
                error: existing
                    .as_ref()
                    .and_then(|account| account.account.error.clone()),
                sync_failure: existing
                    .as_ref()
                    .and_then(|account| account.account.sync_failure.clone()),
                sync_warning: existing
                    .as_ref()
                    .and_then(|account| account.account.sync_warning.clone()),
                sync_status: None,
            },
            has_synced: existing
                .as_ref()
                .and_then(|account| account.has_synced)
                .or(Some(false)),
            credentials: AccountCredentials {
                refresh_token: None,
                password,
                imap_host,
                smtp_host,
                imap_port,
                smtp_port,
                username: Some(email_trimmed.to_string()),
            },
        };
        if let Err(error) = self.service.transport().validate_account(&account).await {
            let detail = error.to_string();
            let message = if provider == emc2_core::Provider::Icloud {
                format!(
                    "Could not connect to iCloud. Use an Apple app-specific password, not your Apple Account password. {detail}"
                )
            } else {
                format!("Could not connect to the mail provider. {detail}")
            };
            finish(Some(message));
            return;
        }
        if let Err(error) = self.store.save_account(&account) {
            finish(Some(format!(
                "The account could not be saved locally: {error}"
            )));
            return;
        }
        self.publish_snapshot();
        finish(None);
        self.sync_accounts(vec![id]).await;
    }

    fn start_gmail_oauth(
        &mut self,
        email_hint: Option<String>,
        name: Option<String>,
        oauth: Option<OAuthClientInput>,
    ) {
        let finish = |error: Option<String>| {
            self.sink
                .emit(BackendEvent::ConnectAccountFinished { error });
        };
        if self.gmail_oauth_active.swap(true, Ordering::SeqCst) {
            finish(Some(
                "A Google sign-in is already in progress. Finish or cancel it before starting another.".into(),
            ));
            return;
        }
        let saved_config = match self.store.get_config() {
            Ok(config) => config,
            Err(error) => {
                self.gmail_oauth_active.store(false, Ordering::SeqCst);
                finish(Some(format!(
                    "Unable to read encrypted connection settings: {error}"
                )));
                return;
            }
        };
        let (oauth_config, config_to_save) = match merge_google_oauth_config(saved_config, oauth) {
            Ok(result) => result,
            Err(error) => {
                self.gmail_oauth_active.store(false, Ordering::SeqCst);
                finish(Some(error));
                return;
            }
        };
        let existing_refresh_token = email_hint.as_deref().and_then(|hint| {
            self.store
                .list_accounts()
                .ok()?
                .into_iter()
                .find(|account| {
                    account.account.provider == emc2_core::Provider::Gmail
                        && account.account.email.eq_ignore_ascii_case(hint)
                })
                .and_then(|account| account.credentials.refresh_token)
        });
        let store = Arc::clone(&self.store);
        let service = Arc::clone(&self.service);
        let sink = self.sink.clone();
        let snapshots = Arc::clone(&self.snapshots);
        let connector = Arc::clone(&self.gmail_oauth);
        let active = Arc::clone(&self.gmail_oauth_active);
        tokio::spawn(async move {
            let result = complete_gmail_oauth(
                store,
                service,
                sink.clone(),
                snapshots,
                connector,
                email_hint,
                name,
                oauth_config,
                config_to_save,
                existing_refresh_token,
            )
            .await;
            active.store(false, Ordering::SeqCst);
            if let Err(error) = result {
                sink.emit(BackendEvent::ConnectAccountFinished { error: Some(error) });
            }
        });
    }

    fn cancel_outbox(&self, id: &str) -> Result<(), BackendError> {
        self.store.cancel_outbox_to_draft(id)?;
        self.emit_outbox();
        Ok(())
    }

    fn rename_account(&self, id: &str, name: Option<String>) -> Result<(), BackendError> {
        let mut stored = self
            .store
            .get_account(id)?
            .ok_or_else(|| BackendError("Account not found.".into()))?;
        let normalized = name
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if normalized.is_some_and(|value| value.chars().count() > 80) {
            return Err(BackendError(
                "Account names are limited to 80 characters.".into(),
            ));
        }
        if normalized.is_some_and(|value| value.chars().any(char::is_control)) {
            return Err(BackendError(
                "Account names cannot contain control characters.".into(),
            ));
        }
        stored.account.name = normalized.map(str::to_string);
        self.store.save_account(&stored).map_err(BackendError::from)
    }

    fn remove_account(&self, id: &str) -> Result<(), BackendError> {
        let outbox = self.store.list_outbox()?;
        if outbox.iter().any(|entry| {
            entry.status.account_id == id && entry.status.state == OutboxState::Submitting
        }) {
            return Err(BackendError(
                "Wait for this account's in-flight send to finish.".into(),
            ));
        }
        if self.store.get_account(id)?.is_none() {
            return Err(BackendError("Account not found.".into()));
        }
        // delete_account owns the mail/label/upload purge. The rest of the
        // original removal cascade is committed in one surrounding transaction
        // so partially orphaned account data is not left behind.
        if !self.store.delete_account(id)? {
            return Err(StoreError::NotFound("Account not found.".into()).into());
        }
        self.store.with_transaction(|session| {
            for entry in outbox.iter().filter(|entry| entry.status.account_id == id) {
                session.delete_record(KIND_OUTBOX, &entry.status.id)?;
            }
            for draft in session.list_records::<Draft>(KIND_DRAFT)? {
                if draft.account_id == id {
                    session.delete_record(KIND_DRAFT, &draft.id)?;
                }
            }
            for rule in session.list_records::<Rule>("rule")? {
                if rule.account_id.as_deref() == Some(id) {
                    session.delete_record("rule", &rule.id)?;
                }
            }
            for proposal in session.list_records::<AgentProposal>(KIND_PROPOSAL)? {
                if proposal.account_id == id {
                    session.delete_record(KIND_PROPOSAL, &proposal.id)?;
                }
            }
            for contact in session.list_records::<SavedContact>("contact")? {
                if contact.account_id == id {
                    session.delete_record("contact", &contact.id)?;
                }
            }
            for recipient in session.list_records::<RecentRecipient>("recipient")? {
                if recipient.account_id == id {
                    session.delete_record("recipient", &recipient.id)?;
                }
            }
            for event in session.list_records::<CalendarEvent>("calendarEvent")? {
                if event.account_id.as_deref() == Some(id) {
                    session.delete_record("calendarEvent", &event.id)?;
                }
            }
            session.delete_record("coverage", id)?;
            for mut grant in session.list_records::<AgentGrant>("agent")? {
                if grant.account_ids.iter().any(|account| account == id) {
                    grant.account_ids.retain(|account| account != id);
                    if grant.account_ids.is_empty() {
                        session.delete_record("agent", &grant.id)?;
                    } else {
                        session.put_record("agent", &grant.id, &grant)?;
                    }
                }
            }
            if let Some(mut compose) =
                session.get_record::<ComposePreferences>(KIND_COMPOSE, "preferences")?
                && compose.signatures.remove(id).is_some()
            {
                session.put_record(KIND_COMPOSE, "preferences", &compose)?;
            }
            Ok(())
        })?;
        let _ = self.store.cleanup_uploads(now_ms());
        self.emit_outbox();
        Ok(())
    }

    fn enqueue_outbox(
        &self,
        outbox_id: String,
        account_id: String,
        content: DraftContent,
        due_at: i64,
    ) -> Result<(), BackendError> {
        self.store
            .validate_attachment_refs(&account_id, content.attachments.as_deref().unwrap_or(&[]))?;
        let payload = SendPayload {
            account_id: account_id.clone(),
            html: content.html,
            invitation: content.invitation,
            cc: content.cc,
            bcc: content.bcc,
            attachments: content.attachments,
            to: content.to,
            subject: content.subject,
            body: content.body,
            in_reply_to: content.in_reply_to,
            thread_id: content.thread_id,
            references: content.references,
            send_unknown: content.send_unknown,
        };
        self.store.with_transaction(|session| {
            if session
                .get_record::<StoredAccount>(KIND_ACCOUNT, &account_id)?
                .is_none()
            {
                return Err(StoreError::NotFound("Outbox account not found.".into()));
            }
            let existing: Vec<OutboxRecord> = session.list_records(KIND_OUTBOX)?;
            if existing.iter().any(|entry| entry.status.id == outbox_id) {
                return Err(StoreError::Conflict("Outbox entry already exists.".into()));
            }
            if existing
                .iter()
                .filter(|entry| entry.status.account_id == account_id)
                .count()
                >= 100
            {
                return Err(StoreError::Conflict(
                    "Outbox limit reached. Review and dismiss old entries before sending.".into(),
                ));
            }
            let drafts: Vec<Draft> = session.list_records(KIND_DRAFT)?;
            let mut source_is_new = false;
            let mut source = drafts
                .into_iter()
                .filter(|draft| {
                    draft.account_id == account_id && draft.content() == payload_content(&payload)
                })
                .max_by(|left, right| {
                    left.updated_at
                        .cmp(&right.updated_at)
                        .then_with(|| left.id.cmp(&right.id))
                });
            if source.is_none() {
                source_is_new = true;
                let now = now_ms();
                source = Some(Draft {
                    calendar_context: None,
                    id: format!("{outbox_id}-draft"),
                    account_id: account_id.clone(),
                    revision: 1,
                    updated_at: now,
                    send_unknown: payload.send_unknown == Some(true),
                    html: payload.html.clone(),
                    invitation: payload.invitation.clone(),
                    cc: payload.cc.clone(),
                    bcc: payload.bcc.clone(),
                    attachments: payload.attachments.clone(),
                    to: payload.to.clone(),
                    subject: payload.subject.clone(),
                    body: payload.body.clone(),
                    in_reply_to: payload.in_reply_to.clone(),
                    thread_id: payload.thread_id.clone(),
                    references: payload.references.clone(),
                });
            }
            let source = source.expect("source draft present");
            if existing
                .iter()
                .any(|entry| entry.status.source_draft_id == source.id)
            {
                return Err(StoreError::Conflict(
                    "Review this draft's existing outbox entry first.".into(),
                ));
            }
            if source_is_new {
                session.put_record(KIND_DRAFT, &source.id, &source)?;
            }
            let now = now_ms();
            let undo_window = i64::from(
                session
                    .get_record::<ComposePreferences>(KIND_COMPOSE, "preferences")?
                    .and_then(|preferences| preferences.undo_send_seconds)
                    .unwrap_or(10),
            ) * 1000;
            let scheduled_for = (due_at > now + undo_window + 5_000).then_some(due_at);
            if let Some(at) = scheduled_for
                && (at <= now || at > now + 366 * DAY_MS)
            {
                return Err(StoreError::InvalidInput(
                    "Scheduled sends must be in the future and within one year.".into(),
                ));
            }
            let status = OutboxStatus {
                id: outbox_id.clone(),
                account_id,
                source_draft_id: source.id.clone(),
                source_revision: source.revision,
                state: OutboxState::Pending,
                created_at: now,
                updated_at: now,
                due_at,
                scheduled_for,
                review: false,
                warning: None,
            };
            let record = OutboxRecord {
                status,
                payload,
                draft: source,
            };
            session.put_record(KIND_OUTBOX, &outbox_id, &record)
        })?;
        self.emit_outbox();
        Ok(())
    }

    async fn sync_all(&mut self) {
        let account_ids = self.store.list_accounts().map_or_else(
            |_| Vec::new(),
            |accounts| {
                accounts
                    .into_iter()
                    .map(|account| account.account.id)
                    .collect()
            },
        );
        self.sync_accounts(account_ids).await;
    }

    async fn sync_accounts(&mut self, account_ids: Vec<String>) {
        self.sink.emit(BackendEvent::SyncStarted);
        let account_count = account_ids.len();
        let deduplicated: Vec<String> = account_ids
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut accounts = Vec::new();
        for account_id in deduplicated {
            let Some(mut account) = self.store.get_account(&account_id).unwrap_or(None) else {
                continue;
            };
            account.account.sync_status = Some(SyncStatus::Queued);
            let _ = self.store.save_account(&account);
            accounts.push(account);
        }
        self.publish_snapshot();

        // The original service keeps at most two provider listings active.
        // Joining each pair preserves deterministic completion reporting while
        // still allowing independent account I/O to overlap.
        let mut errors = Vec::new();
        let mut message_count = 0usize;
        for chunk in accounts.chunks(2) {
            let mut tasks = Vec::new();
            for account in chunk {
                let store = Arc::clone(&self.store);
                let transport = Arc::clone(self.service.transport());
                let account = account.clone();
                tasks.push(tokio::spawn(sync_and_record_account(
                    store, transport, account,
                )));
            }
            for task in tasks {
                match task.await {
                    Ok(Ok(count)) => message_count += count,
                    Ok(Err(sync_error)) => errors.push(sync_error.to_string()),
                    Err(join_error) => errors.push(format!("Sync task failed: {join_error}")),
                }
            }
            self.publish_snapshot();
        }
        let last_sync = self.store.get_last_sync().unwrap_or(None);
        self.publish_snapshot();
        self.sink.emit(BackendEvent::SyncFinished {
            accounts: account_count,
            messages: message_count,
            last_sync,
            error: (!errors.is_empty()).then(|| errors.join("; ")),
        });
    }

    fn publish_snapshot(&self) {
        publish_state_snapshot(&self.store, &self.snapshots);
    }

    async fn restore_mcp(&mut self) {
        let Ok(settings) = self.store.get_mcp_settings() else {
            return;
        };
        if settings.enabled {
            self.start_mcp(settings).await;
        }
    }

    async fn update_mcp(&mut self, mut settings: emc2_core::McpSettings) {
        if !settings.enabled {
            self.shutdown_mcp().await;
            settings.endpoint = None;
            if let Err(error) = self.store.save_mcp_settings(&settings) {
                self.sink.error(error);
                return;
            }
            self.sink.emit(BackendEvent::McpStatus {
                endpoint: None,
                error: None,
            });
            return;
        }
        self.start_mcp(settings).await;
    }

    async fn start_mcp(&mut self, mut settings: emc2_core::McpSettings) {
        if settings.enabled && settings.token.as_deref().is_none_or(str::is_empty) {
            settings.token = Some(format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            ));
        }
        if self.mcp.is_none() {
            match start_mcp_server_shared(Arc::clone(&self.store), Arc::clone(&self.service), 0)
                .await
            {
                Ok(handle) => {
                    settings.endpoint = Some(format!("{}/mcp", handle.endpoint()));
                    self.mcp = Some(handle);
                }
                Err(error) => {
                    self.sink.emit(BackendEvent::McpStatus {
                        endpoint: None,
                        error: Some(error.to_string()),
                    });
                    return;
                }
            }
        } else if let Some(handle) = &self.mcp {
            settings.endpoint = Some(handle.endpoint());
        }
        if let Err(error) = self.store.save_mcp_settings(&settings) {
            self.sink.error(error);
            return;
        }
        self.sink.emit(BackendEvent::McpStatus {
            endpoint: settings.endpoint,
            error: None,
        });
    }

    async fn shutdown_mcp(&mut self) {
        if let Some(handle) = self.mcp.take() {
            handle.shutdown().await;
        }
    }

    async fn approve_proposal(&self, id: &str) {
        let result = (async {
            let proposal: AgentProposal = self
                .store
                .get_record(KIND_PROPOSAL, id)?
                .ok_or_else(|| BackendError("Agent proposal not found.".into()))?;
            let expected = proposal_content_digest(&proposal);
            approve_agent_proposal(self.store.as_ref(), self.service.as_ref(), id, &expected)
                .await
                .map_err(BackendError::from)
        })
        .await;
        match result {
            Ok(_) => {
                self.sink
                    .notice(ToastKind::Success, "Agent action completed.");
                self.publish_snapshot();
            }
            Err(error) => {
                self.sink.error(error);
                self.publish_snapshot();
            }
        }
    }

    fn reject_proposal(&self, id: &str) -> Result<(), BackendError> {
        let mut proposal: AgentProposal = self
            .store
            .get_record(KIND_PROPOSAL, id)?
            .ok_or_else(|| BackendError("Agent proposal not found.".into()))?;
        if proposal.status != AgentProposalStatus::Pending {
            return Err(BackendError("Agent proposal is no longer pending.".into()));
        }
        proposal.status = AgentProposalStatus::Rejected;
        proposal.receipt = Some(AgentProposalReceipt {
            at: now_ms(),
            message: "Rejected by user".into(),
            draft_id: None,
        });
        self.store.save_agent_proposal(&proposal)?;
        Ok(())
    }

    async fn process_outbox_tick(&mut self) {
        let now = now_ms();
        if now < self.previous_outbox_tick || now - self.previous_outbox_tick > 2_000 {
            match self.hold_pending_outbox_for_review() {
                Ok(0) => {}
                Ok(count) => {
                    self.sink.notice(
                        ToastKind::Warning,
                        format!("{count} queued message(s) held after a clock or sleep gap"),
                    );
                    self.emit_outbox();
                }
                Err(error) => self.sink.error(error),
            }
        }
        self.previous_outbox_tick = now;
        let due = self.store.list_outbox().map_or_else(
            |_| Vec::new(),
            |entries| {
                entries
                    .into_iter()
                    .filter(|entry| {
                        entry.status.state == OutboxState::Pending
                            && !entry.status.review
                            && entry.status.due_at <= now
                    })
                    .collect::<Vec<_>>()
            },
        );
        for entry in due {
            if let Err(error) = self.dispatch_outbox_entry(&entry).await {
                self.sink.error(error);
            }
            self.emit_outbox();
        }
    }

    fn hold_pending_outbox_for_review(&self) -> Result<usize, BackendError> {
        self.store
            .with_transaction(|session| {
                let mut count = 0usize;
                for mut entry in session.list_records::<OutboxRecord>(KIND_OUTBOX)? {
                    if entry.status.state == OutboxState::Pending && !entry.status.review {
                        entry.status.review = true;
                        entry.status.updated_at = now_ms();
                        session.put_record(KIND_OUTBOX, &entry.status.id, &entry)?;
                        count += 1;
                    }
                }
                Ok(count)
            })
            .map_err(BackendError::from)
    }

    async fn dispatch_outbox_entry(&self, entry: &OutboxRecord) -> Result<(), BackendError> {
        // Persisting Submitting before provider work is the duplicate-send
        // guard. A later crash therefore becomes Unknown instead of retrying.
        self.store.mark_outbox_submitting(&entry.status.id)?;
        let account = self
            .store
            .get_account(&entry.status.account_id)?
            .ok_or_else(|| BackendError("Outbox account not found.".into()))?;
        let frozen = payload_content(&entry.payload);
        let (materialized, hold) = match materialize_draft_attachments(
            self.store.as_ref(),
            &entry.status.account_id,
            &frozen,
        ) {
            Ok(result) => result,
            Err(error) => {
                let warning = error.to_string();
                self.store
                    .mark_outbox_failed(&entry.status.id, Some(warning))?;
                return Ok(());
            }
        };
        let result = self
            .service
            .transport()
            .send_message(&account, &materialized)
            .await;
        match result {
            Ok(send) => {
                let mut warnings = Vec::new();
                if let Some(warning) = send.sent_copy_warning {
                    warnings.push(warning);
                }
                if let Some(hold_id) = &hold
                    && let Err(error) = self.store.release_attachment_hold(Some(hold_id))
                {
                    warnings.push(format!(
                        "Sent copy completed, but attachment hold cleanup failed: {error}"
                    ));
                }
                if let Err(error) = self.store.cleanup_uploads(now_ms()) {
                    warnings.push(format!("Attachment cleanup failed: {error}"));
                }
                for address in entry
                    .payload
                    .to
                    .iter()
                    .flat_map(|value| value.split(','))
                    .chain(
                        entry
                            .payload
                            .cc
                            .as_deref()
                            .unwrap_or(&[])
                            .iter()
                            .flat_map(|value| value.split(',')),
                    )
                    .map(str::trim)
                    .filter(|address| !address.is_empty())
                {
                    self.store
                        .record_recent_recipient(&entry.status.account_id, address)?;
                }
                self.store.mark_outbox_sent(
                    &entry.status.id,
                    (!warnings.is_empty()).then(|| warnings.join(" ")),
                )?;
            }
            Err(error) if error.rejected_before_acceptance() => {
                if let Some(hold_id) = &hold {
                    let _ = self.store.release_attachment_hold(Some(hold_id));
                }
                let _ = self.store.cleanup_uploads(now_ms());
                self.store
                    .mark_outbox_failed(&entry.status.id, Some(error.to_string()))?;
            }
            Err(error) => {
                // Ambiguous transport outcomes deliberately retain the
                // attachment hold. Automatic retry/recall would risk a duplicate.
                self.store
                    .mark_outbox_unknown(&entry.status.id, Some(error.to_string()))?;
            }
        }
        Ok(())
    }

    fn emit_outbox(&self) {
        match self.store.outbox_statuses() {
            Ok(statuses) => self.sink.emit(BackendEvent::OutboxUpdated(statuses)),
            Err(error) => self.sink.error(error),
        }
    }
}

const MIME_ENCODED_LIMIT: usize = 35 * 1024 * 1024;

fn materialize_draft_attachments(
    store: &MailStore,
    account_id: &str,
    content: &DraftContent,
) -> Result<(DraftContent, Option<String>), StoreError> {
    store.validate_attachment_refs(account_id, content.attachments.as_deref().unwrap_or(&[]))?;
    let hold = store.hold_attachments(account_id, content.attachments.as_deref().unwrap_or(&[]))?;
    let result = (|| {
        let mut materialized = content.clone();
        let mut encoded_total = materialized.body.len()
            + materialized.html.as_deref().unwrap_or("").len()
            + materialized.subject.len();
        let mut attachments = materialized.attachments.take().unwrap_or_default();
        for attachment in &mut attachments {
            if let DraftAttachment::Stored {
                filename,
                content_type,
                id,
                ..
            } = attachment
            {
                let bytes = store.upload_bytes(id)?;
                let content = base64_encode(&bytes);
                encoded_total += content.len() + filename.len() + content_type.len() + 128;
                if encoded_total > MIME_ENCODED_LIMIT {
                    return Err(StoreError::InvalidInput(
                        "The encoded message exceeds the 35 MiB provider envelope limit.".into(),
                    ));
                }
                *attachment = DraftAttachment::Inline {
                    filename: filename.clone(),
                    content_type: content_type.clone(),
                    content,
                };
            } else if let DraftAttachment::Inline { content, .. } = attachment {
                encoded_total += content.len();
                if encoded_total > MIME_ENCODED_LIMIT {
                    return Err(StoreError::InvalidInput(
                        "The encoded message exceeds the 35 MiB provider envelope limit.".into(),
                    ));
                }
            }
        }
        if !attachments.is_empty() {
            materialized.attachments = Some(attachments);
        }
        Ok(materialized)
    })();
    match result {
        Ok(materialized) => Ok((materialized, hold)),
        Err(error) => {
            if let Some(hold_id) = &hold {
                let _ = store.release_attachment_hold(Some(hold_id));
            }
            Err(error)
        }
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        output.push(ALPHABET[(first >> 2) as usize] as char);
        output.push(ALPHABET[(((first & 0x03) << 4) | (second >> 4)) as usize] as char);
        if chunk.len() > 1 {
            output.push(ALPHABET[(((second & 0x0f) << 2) | (third >> 6)) as usize] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(ALPHABET[(third & 0x3f) as usize] as char);
        } else {
            output.push('=');
        }
    }
    output
}

const SYNC_FETCH_LIMIT: usize = 500;

async fn sync_and_record_account(
    store: Arc<MailStore>,
    transport: Arc<dyn MailTransport>,
    account: StoredAccount,
) -> Result<usize, MailError> {
    if let Some(mut current) = store.get_account(&account.account.id).ok().flatten()
        && current.credentials == account.credentials
    {
        current.account.sync_status = Some(SyncStatus::Running);
        let _ = store.save_account(&current);
    }
    let result = sync_account_snapshot(&store, &*transport, &account).await;
    if let Some(mut current) = store.get_account(&account.account.id).ok().flatten()
        && current.credentials == account.credentials
    {
        current.account.sync_status = None;
        match &result {
            Ok(_) => {
                current.account.error = None;
                current.account.sync_failure = None;
                current.account.sync_warning = None;
                current.has_synced = Some(true);
            }
            Err(error) => {
                let failure = sync_failure_for(error);
                current.account.error = Some(match failure.kind {
                    SyncFailureKind::Auth => {
                        "Authentication failed. Replace the account credentials.".into()
                    }
                    SyncFailureKind::Access => "The provider denied access to this mailbox.".into(),
                    SyncFailureKind::Transient => {
                        "The mail provider connection failed. Retry when it is available.".into()
                    }
                    SyncFailureKind::Message => "Some mail could not be read completely.".into(),
                    SyncFailureKind::Unknown => "Mailbox sync failed.".into(),
                });
                current.account.sync_failure = Some(failure);
            }
        }
        let _ = store.save_account(&current);
    }
    result
}

async fn sync_account_snapshot(
    store: &Arc<MailStore>,
    transport: &dyn MailTransport,
    account: &StoredAccount,
) -> Result<usize, MailError> {
    let mut fetched = transport.sync_inbox(account, SYNC_FETCH_LIMIT).await?;
    let rules = store.list_rules()?;
    let mut present_remote_ids = HashSet::new();
    let fetched_count = fetched.len();
    for mail in &mut fetched {
        present_remote_ids.insert(mail.remote_id.clone());
        let exists = store.get_mail(&mail.id)?.is_some();
        if !exists {
            apply_sort_decision(mail, &sort_mail_local(mail, &rules));
        }
        store.upsert_synced_mail(mail)?;
    }
    if fetched_count < SYNC_FETCH_LIMIT {
        store.archive_missing_received_mail(&account.account.id, &present_remote_ids)?;
    }
    store.set_last_sync(now_ms())?;
    Ok(fetched_count)
}

fn sync_failure_for(error: &MailError) -> SyncFailure {
    let (kind, phase) = match error {
        MailError::Permission | MailError::McpDisabled => {
            (SyncFailureKind::Access, SyncFailurePhase::Auth)
        }
        MailError::InvalidInput(_) | MailError::Rejected(_) => {
            (SyncFailureKind::Access, SyncFailurePhase::Auth)
        }
        MailError::NotFound(_) | MailError::Parse | MailError::ParseLimit | MailError::Json(_) => {
            (SyncFailureKind::Message, SyncFailurePhase::Read)
        }
        MailError::Conflict(_) => (SyncFailureKind::Unknown, SyncFailurePhase::Sync),
        MailError::Transport(_)
        | MailError::Unavailable(_)
        | MailError::Http(_)
        | MailError::Io(_)
        | MailError::Join => (SyncFailureKind::Transient, SyncFailurePhase::Connect),
        MailError::Store(_) => (SyncFailureKind::Unknown, SyncFailurePhase::Sync),
    };
    SyncFailure {
        kind,
        phase,
        code: failure_code_name(kind).into(),
        status: None,
    }
}

fn failure_code_name(kind: SyncFailureKind) -> &'static str {
    match kind {
        SyncFailureKind::Auth => "AUTH",
        SyncFailureKind::Access => "ACCESS",
        SyncFailureKind::Transient => "TRANSIENT",
        SyncFailureKind::Message => "MESSAGE",
        SyncFailureKind::Unknown => "UNKNOWN",
    }
}

fn payload_content(payload: &SendPayload) -> DraftContent {
    DraftContent {
        html: payload.html.clone(),
        invitation: payload.invitation.clone(),
        cc: payload.cc.clone(),
        bcc: payload.bcc.clone(),
        attachments: payload.attachments.clone(),
        to: payload.to.clone(),
        subject: payload.subject.clone(),
        body: payload.body.clone(),
        in_reply_to: payload.in_reply_to.clone(),
        thread_id: payload.thread_id.clone(),
        references: payload.references.clone(),
        send_unknown: payload.send_unknown,
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn references_embedded_image(
    nodes: &[MailContentNode],
    attachments: &[emc2_core::MailAttachment],
    attachment_id: &str,
) -> bool {
    nodes.iter().any(|node| {
        let MailContentNode::Element {
            tag,
            attributes,
            children,
        } = node
        else {
            return false;
        };
        (tag == "img"
            && attributes
                .get("src")
                .and_then(|src| embedded_attachment(src, attachments))
                .is_some_and(|attachment| attachment.id == attachment_id))
            || references_embedded_image(children, attachments, attachment_id)
    })
}

fn mail_image_sources(mail: &Mail) -> BTreeSet<String> {
    let mut sources = BTreeSet::new();
    if let Some(html) = mail.html.as_ref().and_then(|html| html.as_deref())
        && let Some(nodes) = parse_mail_content(html, false)
    {
        collect_image_nodes(&nodes, &mut sources);
    }
    for image in mail.images.as_deref().unwrap_or(&[]) {
        if let Some(src) = image_source(&image.src) {
            sources.insert(src);
        }
    }
    sources
}

fn collect_image_nodes(nodes: &[MailContentNode], sources: &mut BTreeSet<String>) {
    for node in nodes {
        let MailContentNode::Element {
            tag,
            attributes,
            children,
        } = node
        else {
            continue;
        };
        if tag == "img"
            && let Some(src) = attributes.get("src").and_then(|src| image_source(src))
        {
            sources.insert(src);
        }
        collect_image_nodes(children, sources);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use emc2_core::{OutboxState, Provider, SyntheticDataset};
    use emc2_mail::{GmailOAuthOutcome, MockTransport};

    struct UnavailableSafeStorage;

    impl SafeStorageAdapter for UnavailableSafeStorage {
        fn encryption_available(&self) -> bool {
            false
        }

        fn encrypt_string(&self, _plaintext: &str) -> Result<Vec<u8>, StoreError> {
            Err(StoreError::Keyring("unavailable".into()))
        }

        fn decrypt_string(&self, _ciphertext: &[u8]) -> Result<String, StoreError> {
            Err(StoreError::Keyring("unavailable".into()))
        }
    }

    fn test_profile(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("emc2-backend-{name}-{}", uuid::Uuid::new_v4()))
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn injected_safe_storage_surfaces_linux_local_fallback_state() {
        let dir = test_profile("linux-local-fallback");
        let profile = ProfileConfig::IsolatedProfile(dir.clone());
        let bridge = BackendBridge::connect_with_safe_storage(&profile, &UnavailableSafeStorage)
            .expect("fallback profile opens")
            .expect("isolated profile connects");

        assert!(bridge.uses_linux_local_key_fallback());
        assert!(dir.join("key.local").exists());
        assert!(!dir.join("key.protected").exists());
        assert!(!dir.join("key").exists());
        let state = bridge.initial_state().expect("initial state");
        assert!(state.linux_local_key_fallback);
    }

    #[test]
    fn backend_executes_commands_persists_and_emits_events() {
        let dir = test_profile("commands");
        let (key, _) = resolve_data_key(&dir, None).expect("create test key");
        let store = Arc::new(MailStore::open_with_key(&dir, key).expect("open test store"));
        let mut dataset = SyntheticDataset::demo();
        dataset.outbox.clear();
        store
            .seed_dataset(&dataset)
            .expect("seed synthetic dataset");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir.clone(),
            Arc::new(MockTransport::new()),
        );

        bridge
            .send(BackendCommand::ConnectAccount {
                provider: Provider::Imap,
                email: "bridge.test@example.org".into(),
                name: Some("Bridge Test".into()),
                password: Some("synthetic-password".into()),
                imap_host: Some("imap.example.org".into()),
                imap_port: Some(993),
                smtp_host: Some("smtp.example.org".into()),
                smtp_port: Some(465),
                oauth: None,
            })
            .expect("connect command accepted");
        let mut saw_connect = false;
        let mut saw_started = false;
        let mut saw_finished = false;
        let sync_deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !(saw_connect && saw_started && saw_finished) {
            let remaining = sync_deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            let Some(event) = bridge.recv_event(remaining) else {
                break;
            };
            match event {
                BackendEvent::ConnectAccountFinished { error } => {
                    assert_eq!(error, None);
                    saw_connect = true;
                }
                BackendEvent::SyncStarted => saw_started = true,
                BackendEvent::SyncFinished {
                    accounts,
                    last_sync,
                    error,
                    ..
                } => {
                    saw_finished = true;
                    assert_eq!(accounts, 1);
                    assert!(last_sync.is_some());
                    assert_eq!(error, None);
                }
                BackendEvent::GmailOAuthStarted { .. }
                | BackendEvent::Notice { .. }
                | BackendEvent::OutboxUpdated(_)
                | BackendEvent::McpStatus { .. }
                | BackendEvent::RemoteImageLoaded { .. } => {}
            }
        }
        assert!(saw_connect);
        assert!(saw_started);
        assert!(saw_finished);
        assert!(
            store
                .list_accounts()
                .expect("list accounts")
                .iter()
                .any(|account| account.account.email == "bridge.test@example.org")
        );

        let draft = store
            .list_records::<Draft>(KIND_DRAFT)
            .expect("list drafts")
            .into_iter()
            .next()
            .expect("synthetic draft");
        bridge
            .send(BackendCommand::SendMail {
                outbox_id: "bridge-outbox-test".into(),
                account_id: draft.account_id.clone(),
                content: draft.content(),
                due_at: 0,
            })
            .expect("send command accepted");
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        loop {
            let state = store
                .get_outbox("bridge-outbox-test")
                .expect("read outbox")
                .map(|entry| entry.status.state);
            if state == Some(OutboxState::Sent) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "outbox was not sent");
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(
            store
                .get_outbox("bridge-outbox-test")
                .expect("read outbox")
                .expect("outbox exists")
                .status
                .state,
            OutboxState::Sent
        );
    }

    #[test]
    fn invalid_connect_is_not_saved_or_synced() {
        let dir = test_profile("invalid-connect");
        let (key, _) = resolve_data_key(&dir, None).expect("create test key");
        let store = Arc::new(MailStore::open_with_key(&dir, key).expect("open test store"));
        let transport = Arc::new(MockTransport::new());
        transport.set_sync_error(Some("authentication failed".into()));
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport);

        bridge
            .send(BackendCommand::ConnectAccount {
                provider: Provider::Icloud,
                email: "person@example.com".into(),
                name: None,
                password: Some("wrong-password".into()),
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                oauth: None,
            })
            .expect("connect command accepted");

        let mut connect_error = None;
        let mut sync_started = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while connect_error.is_none() {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "connect validation did not finish");
            let Some(event) = bridge.recv_event(remaining) else {
                break;
            };
            match event {
                BackendEvent::ConnectAccountFinished { error } => connect_error = error,
                BackendEvent::SyncStarted => sync_started = true,
                BackendEvent::SyncFinished { .. }
                | BackendEvent::GmailOAuthStarted { .. }
                | BackendEvent::Notice { .. }
                | BackendEvent::OutboxUpdated(_)
                | BackendEvent::McpStatus { .. }
                | BackendEvent::RemoteImageLoaded { .. } => {}
            }
        }

        let error = connect_error.expect("validation error event");
        assert!(error.contains("app-specific password"), "{error}");
        assert!(!sync_started);
        assert!(
            store.list_accounts().expect("list accounts").is_empty(),
            "invalid account must not be saved"
        );
    }

    struct FakeGmailOAuth {
        email: String,
        refresh_token: Option<String>,
        error: Option<String>,
        authorization_urls: Mutex<Vec<String>>,
    }

    impl FakeGmailOAuth {
        fn success(email: &str, refresh_token: &str) -> Self {
            Self {
                email: email.into(),
                refresh_token: Some(refresh_token.into()),
                error: None,
                authorization_urls: Mutex::new(Vec::new()),
            }
        }

        fn cancelled() -> Self {
            Self {
                email: "unused@example.com".into(),
                refresh_token: None,
                error: Some("Google sign-in was cancelled.".into()),
                authorization_urls: Mutex::new(Vec::new()),
            }
        }
    }

    impl GmailOAuthConnector for FakeGmailOAuth {
        fn connect<'a>(
            &'a self,
            _request: GmailOAuthRequest,
            on_authorization_url: Box<dyn FnOnce(String) + Send>,
        ) -> emc2_mail::provider::BoxFuture<'a, MailResult<GmailOAuthOutcome>> {
            Box::pin(async move {
                on_authorization_url(
                    "https://accounts.google.com/o/oauth2/v2/auth?synthetic=1".into(),
                );
                self.authorization_urls
                    .lock()
                    .expect("fake oauth lock")
                    .push("opened".into());
                if let Some(error) = &self.error {
                    Err(MailError::InvalidInput(error.clone()))
                } else {
                    Ok(GmailOAuthOutcome {
                        email: self.email.clone(),
                        refresh_token: self.refresh_token.clone(),
                    })
                }
            })
        }
    }

    fn empty_store(name: &str) -> (Arc<MailStore>, PathBuf) {
        let dir = test_profile(name);
        let (key, _) = resolve_data_key(&dir, None).expect("create test key");
        let store = Arc::new(MailStore::open_with_key(&dir, key).expect("open test store"));
        (store, dir)
    }

    fn gmail_command() -> BackendCommand {
        BackendCommand::ConnectAccount {
            provider: Provider::Gmail,
            email: "owner@gmail.com".into(),
            name: Some("Owner".into()),
            password: None,
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
            oauth: Some(OAuthClientInput {
                client_id: Some("synthetic-client.apps.googleusercontent.com".into()),
                client_secret: Some("synthetic-client-secret".into()),
            }),
        }
    }

    #[test]
    fn gmail_oauth_connect_saves_refresh_token_not_password() {
        let (store, dir) = empty_store("gmail-oauth-connect");
        let transport = Arc::new(MockTransport::new());
        let oauth = Arc::new(FakeGmailOAuth::success(
            "owner@gmail.com",
            "synthetic-refresh-token",
        ));
        let bridge = BackendBridge::with_shared_store_and_oauth(
            Arc::clone(&store),
            dir,
            transport.clone(),
            oauth.clone(),
        );
        bridge
            .send(gmail_command())
            .expect("connect command accepted");

        let mut connect_error = None;
        let mut saw_connect = false;
        let mut saw_sync_finished = false;
        let mut saw_oauth_url = false;
        let mut sync_calls = 0usize;
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while !(saw_connect && saw_sync_finished) {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "Gmail OAuth connect did not finish");
            let Some(event) = bridge.recv_event(remaining) else {
                break;
            };
            match event {
                BackendEvent::ConnectAccountFinished { error } => {
                    connect_error = error;
                    saw_connect = true;
                }
                BackendEvent::GmailOAuthStarted { .. } => saw_oauth_url = true,
                BackendEvent::SyncStarted => {
                    sync_calls = transport
                        .calls()
                        .iter()
                        .filter(|call| matches!(call, emc2_mail::MockCall::Sync { .. }))
                        .count();
                }
                BackendEvent::SyncFinished { error, .. } => {
                    assert_eq!(error, None);
                    saw_sync_finished = true;
                }
                BackendEvent::Notice { .. }
                | BackendEvent::OutboxUpdated(_)
                | BackendEvent::McpStatus { .. }
                | BackendEvent::RemoteImageLoaded { .. } => {}
            }
        }

        assert_eq!(connect_error, None);
        assert!(saw_oauth_url);
        assert!(saw_sync_finished);
        assert!(sync_calls > 0, "account was validated through transport");
        let account = store
            .list_accounts()
            .expect("list accounts")
            .into_iter()
            .find(|account| account.account.provider == Provider::Gmail)
            .expect("Gmail account saved");
        assert_eq!(account.account.email, "owner@gmail.com");
        assert_eq!(
            account.credentials.refresh_token.as_deref(),
            Some("synthetic-refresh-token")
        );
        assert_eq!(account.credentials.password, None);
        assert_eq!(account.credentials.username, None);
        let config = store.get_config().expect("read encrypted config");
        assert_eq!(
            config.get(GOOGLE_CLIENT_ID_KEY).map(String::as_str),
            Some("synthetic-client.apps.googleusercontent.com")
        );
        assert_eq!(
            config.get(GOOGLE_CLIENT_SECRET_KEY).map(String::as_str),
            Some("synthetic-client-secret")
        );
    }

    #[test]
    fn cancelled_gmail_oauth_is_not_saved_or_synced() {
        let (store, dir) = empty_store("gmail-oauth-cancelled");
        let transport = Arc::new(MockTransport::new());
        let oauth = Arc::new(FakeGmailOAuth::cancelled());
        let bridge =
            BackendBridge::with_shared_store_and_oauth(Arc::clone(&store), dir, transport, oauth);
        bridge
            .send(gmail_command())
            .expect("connect command accepted");

        let mut connect_error = None;
        let mut sync_started = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while connect_error.is_none() {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "cancelled Gmail OAuth did not finish");
            let Some(event) = bridge.recv_event(remaining) else {
                break;
            };
            match event {
                BackendEvent::ConnectAccountFinished { error } => connect_error = error,
                BackendEvent::SyncStarted => sync_started = true,
                BackendEvent::SyncFinished { .. }
                | BackendEvent::GmailOAuthStarted { .. }
                | BackendEvent::Notice { .. }
                | BackendEvent::OutboxUpdated(_)
                | BackendEvent::McpStatus { .. }
                | BackendEvent::RemoteImageLoaded { .. } => {}
            }
        }

        let error = connect_error.expect("cancel error");
        assert!(error.contains("cancelled"), "{error}");
        assert!(!sync_started);
        assert!(store.list_accounts().expect("list accounts").is_empty());
    }

    #[test]
    fn gmail_imap_app_password_connect_remains_password_based() {
        let (store, dir) = empty_store("gmail-imap-password");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        bridge
            .send(BackendCommand::ConnectAccount {
                provider: Provider::GmailImap,
                email: "owner@gmail.com".into(),
                name: None,
                password: Some("abcdefghijklmnop".into()),
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                oauth: None,
            })
            .expect("connect command accepted");

        let mut connect_error = None;
        let mut saw_connect = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while !saw_connect {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "Gmail IMAP connect did not finish");
            let Some(event) = bridge.recv_event(remaining) else {
                break;
            };
            match event {
                BackendEvent::ConnectAccountFinished { error } => {
                    connect_error = error;
                    saw_connect = true;
                }
                BackendEvent::SyncStarted
                | BackendEvent::SyncFinished { .. }
                | BackendEvent::GmailOAuthStarted { .. }
                | BackendEvent::Notice { .. }
                | BackendEvent::OutboxUpdated(_)
                | BackendEvent::McpStatus { .. }
                | BackendEvent::RemoteImageLoaded { .. } => {}
            }
        }

        assert_eq!(connect_error, None);
        let account = store
            .list_accounts()
            .expect("list accounts")
            .into_iter()
            .find(|account| account.account.provider == Provider::GmailImap)
            .expect("Gmail IMAP account saved");
        assert_eq!(
            account.credentials.password.as_deref(),
            Some("abcdefghijklmnop")
        );
        assert_eq!(account.credentials.refresh_token, None);
    }

    fn synthetic_store(name: &str) -> (Arc<MailStore>, PathBuf) {
        let dir = test_profile(name);
        let (key, _) = resolve_data_key(&dir, None).expect("create test key");
        let store = Arc::new(MailStore::open_with_key(&dir, key).expect("open test store"));
        let mut dataset = SyntheticDataset::demo();
        dataset.outbox.clear();
        store
            .seed_dataset(&dataset)
            .expect("seed synthetic dataset");
        for mut account in store.list_accounts().expect("accounts") {
            account.has_synced = Some(true);
            store.save_account(&account).expect("mark account synced");
        }
        (store, dir)
    }

    #[test]
    fn provider_archive_failure_does_not_commit_local_archive() {
        let (store, dir) = synthetic_store("archive-failure");
        let transport = Arc::new(MockTransport::new());
        transport.set_archive_error(Some("synthetic archive loss".into()));
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| !mail.archived)
            .expect("inbox mail");
        mail.archived = true;
        bridge
            .send(BackendCommand::SaveMail(mail.clone()))
            .expect("save command accepted");
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        let mut saw_error = false;
        while !saw_error {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "provider failure was not reported");
            if let Some(BackendEvent::Notice { message, .. }) = bridge.recv_event(remaining) {
                saw_error = message.contains("synthetic archive loss");
            }
        }
        assert!(
            !store
                .get_mail(&mail.id)
                .expect("read mail")
                .expect("mail exists")
                .archived,
            "provider failure must not commit local archive state"
        );
    }

    #[test]
    fn sync_reconciles_missing_mail_and_preserves_local_review_state() {
        let (store, dir) = synthetic_store("sync-reconcile");
        let account = store
            .list_accounts()
            .expect("accounts")
            .into_iter()
            .next()
            .expect("account");
        let mut kept = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| mail.account_id == account.account.id && !mail.archived)
            .expect("kept mail");
        kept.pinned = Some(true);
        kept.snoozed_until = Some(now_ms() + 60_000);
        store.save_mail(&kept).expect("save local state");
        let missing = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| {
                mail.account_id == account.account.id && mail.id != kept.id && !mail.archived
            })
            .expect("missing remote mail");
        let mut incoming = kept.clone();
        incoming.subject = "provider refresh".into();
        let transport = Arc::new(MockTransport::with_inbox(vec![incoming]));
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport);
        bridge.send(BackendCommand::SyncAll).expect("sync accepted");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "sync did not finish");
            match bridge.recv_event(remaining) {
                Some(BackendEvent::SyncFinished { error, .. }) => {
                    assert_eq!(error, None);
                    break;
                }
                Some(_) => {}
                None => break,
            }
        }
        let kept_after = store.get_mail(&kept.id).expect("read").expect("kept");
        assert_eq!(kept_after.pinned, Some(true));
        assert_eq!(kept_after.snoozed_until, kept.snoozed_until);
        assert!(
            store
                .get_mail(&missing.id)
                .expect("read")
                .expect("missing")
                .archived,
            "complete listings archive cached mail absent from the provider"
        );
    }

    #[test]
    fn stored_attachment_is_materialized_and_held_for_send_preparation() {
        let (store, _dir) = synthetic_store("attachment-materialize");
        let account_id = store
            .list_accounts()
            .expect("accounts")
            .first()
            .expect("account")
            .account
            .id
            .clone();
        let upload = store
            .store_upload_bytes(
                &account_id,
                "proof.txt",
                "text/plain",
                vec![b"synthetic bytes".to_vec()],
                1024,
            )
            .expect("store upload");
        let mut content = DraftContent {
            html: None,
            invitation: None,
            cc: None,
            bcc: None,
            attachments: Some(vec![upload]),
            to: vec!["person@example.org".into()],
            subject: "attachment".into(),
            body: "body".into(),
            in_reply_to: None,
            thread_id: None,
            references: None,
            send_unknown: None,
        };
        let (materialized, hold) =
            materialize_draft_attachments(store.as_ref(), &account_id, &content)
                .expect("materialize");
        assert!(hold.is_some());
        let Some(attachments) = &materialized.attachments else {
            panic!("attachments missing");
        };
        match &attachments[0] {
            DraftAttachment::Inline {
                content: encoded, ..
            } => {
                assert_eq!(encoded, "c3ludGhldGljIGJ5dGVz");
            }
            DraftAttachment::Stored { .. } => panic!("stored reference was not materialized"),
        }
        content.attachments = Some(vec![DraftAttachment::Stored {
            filename: "missing.txt".into(),
            content_type: "text/plain".into(),
            id: "missing-upload".into(),
            size: 1,
        }]);
        assert!(materialize_draft_attachments(store.as_ref(), &account_id, &content).is_err());
        store
            .release_attachment_hold(hold.as_deref())
            .expect("release test hold");
    }
}
