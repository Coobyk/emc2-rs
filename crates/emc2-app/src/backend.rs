use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::{Display, Formatter};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use emc2_core::forward::{ForwardAttachmentSource, forward_content_with};
use emc2_core::{
    Account, AccountCredentials, AgentGrant, AgentProposal, AgentProposalReceipt,
    AgentProposalStatus, CalendarEvent, CalendarEventSource, Commitment, ComposePreferences, Draft,
    DraftAttachment, DraftContent, Mail, MailContentNode, MailDirection, MailHandled,
    MailHandledBy, McpSettings, OutboxRecord, OutboxState, OutboxStatus, PrivacyWords, Project,
    ProjectDecision, ProviderSearchResult, ProviderSearchSource, RecentRecipient, Rule,
    SavedContact, SavedView, SendPayload, StoredAccount, SyncFailure, SyncFailureKind,
    SyncFailurePhase, SyncStatus, apply_sort_decision, correspondents, embedded_attachment,
    image_source, inbox_autopilot_action, jev_provider_metadata, jev_provider_of,
    parse_mail_content, sort_mail_local,
};
use emc2_mail::agent::approve_agent_proposal;
use emc2_mail::ai_sort::JevSortClient;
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
use futures_util::{Stream, StreamExt};
use rune::Waker;
use sha2::{Digest, Sha256};
use tokio::sync::{Semaphore, mpsc as tokio_mpsc, watch};
use tokio::task::AbortHandle;

use crate::imap_watch::{GmailWatchManager, ImapWatchManager};
use crate::state::{
    AgentGrantSummary, AiSortStatus, AppState, BackendCommand, BackupPreviewState, BulkMailAction,
    OAuthClientInput, ToastKind,
};

const KIND_DRAFT: &str = "draft";
const KIND_OUTBOX: &str = "outbox";
const KIND_COMMITMENT: &str = "commitment";
const KIND_PROJECT: &str = "project";
const KIND_PROPOSAL: &str = "proposal";
const KIND_COMPOSE: &str = "compose";
const DAY_MS: i64 = 86_400_000;

fn valid_forward_metadata(file: &emc2_core::MailAttachment) -> bool {
    let valid_filename = !file.filename.is_empty()
        && file.filename.chars().count() <= 255
        && file.filename != "."
        && file.filename != ".."
        && !file
            .filename
            .chars()
            .any(|ch| ch.is_control() || ch == '\u{7f}' || matches!(ch, '/' | '\\' | ':'));
    let valid_type_part = |value: &str| {
        !value.is_empty()
            && value.bytes().all(|byte| {
                byte.is_ascii_alphanumeric()
                    || matches!(
                        byte,
                        b'_' | b'!' | b'#' | b'$' | b'&' | b'^' | b'.' | b'+' | b'-'
                    )
            })
    };
    let valid_content_type = file.content_type.len() <= 127
        && file
            .content_type
            .split_once('/')
            .is_some_and(|(kind, subtype)| valid_type_part(kind) && valid_type_part(subtype));
    valid_filename && valid_content_type
}

type OnlineCheck = Arc<dyn Fn() -> bool + Send + Sync>;

const OUTBOX_TICK_INTERVAL: Duration = Duration::from_millis(250);
const OUTBOX_TICK_GAP_TOLERANCE_MS: i128 = 2_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct OutboxTickAnomaly {
    backwards_wall: bool,
    producer_stall: bool,
    wall_monotonic_divergence: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct OutboxHeartbeatAnomalies {
    wall_regressions: u64,
    producer_stalls: u64,
    wall_monotonic_divergences: u64,
}

impl OutboxHeartbeatAnomalies {
    fn record(&mut self, anomaly: OutboxTickAnomaly) {
        if anomaly.backwards_wall {
            self.wall_regressions = self.wall_regressions.saturating_add(1);
        }
        if anomaly.producer_stall {
            self.producer_stalls = self.producer_stalls.saturating_add(1);
        }
        if anomaly.wall_monotonic_divergence {
            self.wall_monotonic_divergences = self.wall_monotonic_divergences.saturating_add(1);
        }
    }

    fn increased_since(self, previous: Self) -> bool {
        self.wall_regressions > previous.wall_regressions
            || self.producer_stalls > previous.producer_stalls
            || self.wall_monotonic_divergences > previous.wall_monotonic_divergences
    }

    fn any(self) -> bool {
        self.increased_since(Self::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OutboxHeartbeat {
    sequence: u64,
    wall_ms: i64,
    cumulative_monotonic_ms: u128,
    cumulative_anomalies: OutboxHeartbeatAnomalies,
}

#[derive(Clone, Copy, Debug)]
struct OutboxHeartbeatProducer {
    previous_wall_ms: i64,
    previous_cumulative_monotonic_ms: u128,
    sequence: u64,
    cumulative_anomalies: OutboxHeartbeatAnomalies,
}

impl OutboxHeartbeatProducer {
    fn new(wall_ms: i64) -> Self {
        Self {
            previous_wall_ms: wall_ms,
            previous_cumulative_monotonic_ms: 0,
            sequence: 0,
            cumulative_anomalies: OutboxHeartbeatAnomalies::default(),
        }
    }

    fn tick(&mut self, wall_ms: i64, cumulative_monotonic_ms: u128) -> OutboxHeartbeat {
        let wall_elapsed_ms = wall_ms.saturating_sub(self.previous_wall_ms);
        let monotonic_elapsed_ms = cumulative_monotonic_ms
            .checked_sub(self.previous_cumulative_monotonic_ms)
            .unwrap_or(u128::MAX);
        self.cumulative_anomalies
            .record(classify_outbox_tick(wall_elapsed_ms, monotonic_elapsed_ms));
        self.sequence = self.sequence.saturating_add(1);
        self.previous_wall_ms = wall_ms;
        self.previous_cumulative_monotonic_ms = cumulative_monotonic_ms;
        OutboxHeartbeat {
            sequence: self.sequence,
            wall_ms,
            cumulative_monotonic_ms,
            cumulative_anomalies: self.cumulative_anomalies,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct OutboxHeartbeatMonitor {
    last: Option<OutboxHeartbeat>,
}

impl OutboxHeartbeatMonitor {
    fn observe(&mut self, heartbeat: OutboxHeartbeat) -> bool {
        if heartbeat.sequence == 0 {
            return false;
        }
        let Some(previous) = self.last else {
            self.last = Some(heartbeat);
            return heartbeat.cumulative_anomalies.any();
        };
        if heartbeat.sequence <= previous.sequence {
            return false;
        }
        let requires_review = heartbeat.wall_ms < previous.wall_ms
            || heartbeat.cumulative_monotonic_ms < previous.cumulative_monotonic_ms
            || heartbeat
                .cumulative_anomalies
                .increased_since(previous.cumulative_anomalies);
        self.last = Some(heartbeat);
        requires_review
    }
}

fn classify_outbox_tick(wall_elapsed_ms: i64, monotonic_elapsed_ms: u128) -> OutboxTickAnomaly {
    let monotonic_elapsed_ms = i128::try_from(monotonic_elapsed_ms).unwrap_or(i128::MAX);
    let wall_monotonic_divergence = (wall_elapsed_ms as i128)
        .checked_sub(monotonic_elapsed_ms)
        .is_none_or(|difference| difference.unsigned_abs() > OUTBOX_TICK_GAP_TOLERANCE_MS as u128);
    OutboxTickAnomaly {
        backwards_wall: wall_elapsed_ms < 0,
        producer_stall: monotonic_elapsed_ms > OUTBOX_TICK_GAP_TOLERANCE_MS,
        wall_monotonic_divergence,
    }
}

fn spawn_outbox_heartbeat() -> watch::Receiver<OutboxHeartbeat> {
    let (sender, receiver) = watch::channel(OutboxHeartbeat {
        sequence: 0,
        wall_ms: 0,
        cumulative_monotonic_ms: 0,
        cumulative_anomalies: OutboxHeartbeatAnomalies::default(),
    });
    thread::Builder::new()
        .name("emc2-outbox-heartbeat".into())
        .spawn(move || {
            let started_monotonic = Instant::now();
            let mut producer = OutboxHeartbeatProducer::new(now_ms());
            loop {
                thread::sleep(OUTBOX_TICK_INTERVAL);
                let wall = now_ms();
                let cumulative_monotonic_ms =
                    Instant::now().duration_since(started_monotonic).as_millis();
                if sender
                    .send(producer.tick(wall, cumulative_monotonic_ms))
                    .is_err()
                {
                    break;
                }
            }
        })
        .expect("spawn emc2 outbox heartbeat");
    receiver
}

fn default_online_check() -> OnlineCheck {
    Arc::new(os_connectivity_online)
}

fn os_connectivity_online() -> bool {
    use std::net::{Ipv4Addr, UdpSocket};

    UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| socket.connect((Ipv4Addr::new(192, 0, 2, 1), 80)))
        .is_ok()
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferTimesAction {
    SaveSettings,
    Check,
    PrepareDraft,
    Book,
}

#[derive(Clone, Debug, PartialEq)]
pub enum OfferTimesOutcome {
    Settings,
    Check(emc2_core::CalendarOffer),
    Draft(Draft),
    Booking(CalendarEvent),
}

#[derive(Clone, Debug, PartialEq)]
pub enum BackendEvent {
    ScopedActionFinished {
        scope: crate::state::ActionScope,
        ok: bool,
    },
    ConnectAccountFinished {
        error: Option<String>,
    },
    GmailOAuthCancelled,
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
    SentSyncFinished {
        accounts: usize,
        failed: bool,
        refresh_failed: bool,
        notice: bool,
    },
    NewMailArrived(Vec<Mail>),
    LogoLoaded {
        domain: String,
        result: Result<Arc<[u8]>, String>,
    },
    LogoSyncFinished(emc2_mail::LogoSummary),
    NotificationSoundFinished {
        imported: bool,
        reset: bool,
        result: Result<bool, String>,
    },
    MailSaveFinished {
        mail_id: String,
        account_id: String,
        result: Result<(), String>,
        provider_attempted: bool,
        fingerprint: Option<String>,
    },
    OpenedMailReadFinished {
        mail_id: String,
        account_id: String,
        remote_id: String,
        result: Result<(), String>,
        refresh_failed: bool,
    },
    ConversationExpansionFinished {
        mail_id: String,
        account_id: String,
        result: Result<(), String>,
    },
    DraftSaveFinished {
        client_draft_id: String,
        result: Result<Draft, String>,
    },
    ForwardFinished {
        mail_id: String,
        account_id: String,
        request_id: u64,
        result: Result<Draft, String>,
    },
    OutboxEnqueueFinished {
        client_outbox_id: String,
        result: Result<OutboxStatus, String>,
    },
    OutboxCancelFinished {
        requested_outbox_id: String,
        outbox_id: String,
        result: Result<Draft, String>,
    },
    OutboxUpdated(Vec<OutboxStatus>),
    EventInvitationFinished(Result<Draft, String>),
    InvitationReplyFinished(Result<Draft, String>),
    CalendarMessageApplied(Result<CalendarEvent, String>),
    McpStatus {
        endpoint: Option<String>,
        error: Option<String>,
    },
    AiSortStatusUpdated(AiSortStatus),
    BackupExportFinished(Result<String, String>),
    BackupPreviewFinished(Result<BackupPreviewState, String>),
    BackupImportFinished(Result<String, String>),
    ContactImportFinished {
        result: Result<emc2_core::ContactImportPreview, String>,
        refreshed: Option<emc2_core::ContactImportPreview>,
    },
    SecretReadyForClipboard {
        label: String,
        secret: String,
    },
    AgentGrantNotice(Result<String, String>),
    OpenCodeSetupFinished {
        grant_id: String,
        result: emc2_core::OpenCodeSetupResult,
    },
    UpdateCheckFinished(emc2_core::updates::UpdateCheckStatus),
    ProviderSearchFinished {
        key: String,
        run_id: u64,
        cancelled: bool,
        result: Result<ProviderSearchResult, String>,
    },
    OfferTimesFinished {
        action: OfferTimesAction,
        result: Result<OfferTimesOutcome, String>,
    },
    Notice {
        kind: ToastKind,
        message: String,
    },
    RemoteImageLoaded {
        src: String,
        result: Result<Arc<[u8]>, String>,
    },
    AttachmentDownloadFinished {
        key: String,
        cancelled: bool,
        error: Option<String>,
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

struct GmailOAuthFlowState {
    active: AtomicBool,
    cancelled: AtomicBool,
}

impl GmailOAuthFlowState {
    fn new() -> Self {
        Self {
            active: AtomicBool::new(true),
            cancelled: AtomicBool::new(false),
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

struct GmailOAuthFlow {
    state: Arc<GmailOAuthFlowState>,
    abort: AbortHandle,
}

struct GmailOAuthFlowActiveReset(Arc<GmailOAuthFlowState>);

impl Drop for GmailOAuthFlowActiveReset {
    fn drop(&mut self) {
        self.0.active.store(false, Ordering::SeqCst);
    }
}

#[derive(Debug)]
enum GmailOAuthCompletion {
    Cancelled,
    Connected { account_id: String },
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

    fn sync_sent<'a>(
        &'a self,
        account: &'a StoredAccount,
        bound: usize,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<emc2_mail::SentImport>> {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport.sync_sent(account, bound).await
        })
    }

    fn validate_account<'a>(
        &'a self,
        account: &'a StoredAccount,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<()>> {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport.validate_account(account).await
        })
    }

    fn fetch_thread<'a>(
        &'a self,
        account: &'a StoredAccount,
        thread_id: &'a str,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<Vec<emc2_core::Mail>>> {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport.fetch_thread(account, thread_id).await
        })
    }

    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a emc2_core::Mail,
    ) -> emc2_mail::provider::BoxFuture<
        'a,
        emc2_mail::MailResult<emc2_mail::provider::RemoteMoveIdentity>,
    > {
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

    fn retrieve_attachment<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a emc2_core::Mail,
        file: &'a emc2_core::MailAttachment,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<Vec<u8>>> {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport.retrieve_attachment(account, mail, file).await
        })
    }

    fn retrieve_attachment_stream<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a emc2_core::Mail,
        file: &'a emc2_core::MailAttachment,
        cancel: Arc<AtomicBool>,
    ) -> emc2_mail::provider::BoxFuture<
        'a,
        emc2_mail::MailResult<emc2_mail::provider::AttachmentByteStream>,
    > {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport
                .retrieve_attachment_stream(account, mail, file, cancel)
                .await
        })
    }

    fn search_provider<'a>(
        &'a self,
        account: &'a StoredAccount,
        plan: emc2_core::ProviderSearchPlan,
        limit: usize,
        known: emc2_mail::provider::ProviderSearchKnown,
        cancel: Arc<AtomicBool>,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<emc2_mail::provider::ProviderSearchFetch>>
    {
        Box::pin(async move {
            let transport = self.for_account(account);
            transport
                .search_provider(account, plan, limit, known, cancel)
                .await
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
    pub labels: Vec<emc2_core::GmailLabel>,
    pub drafts: Vec<Draft>,
    pub outbox: Vec<OutboxStatus>,
    pub draft_id_aliases: BTreeMap<(String, String), String>,
    pub outbox_id_aliases: BTreeMap<String, String>,
    pub rules: Vec<Rule>,
    pub commitments: Vec<Commitment>,
    pub projects: Vec<Project>,
    pub decisions: Vec<ProjectDecision>,
    pub sent_coverage: Vec<emc2_core::SentCoverage>,
    pub calendar_events: Vec<CalendarEvent>,
    pub availability_settings: Option<emc2_core::AvailabilitySettings>,
    pub calendar_offers: Vec<emc2_core::CalendarOffer>,
    pub google_calendars: Vec<emc2_core::GoogleCalendarConnection>,
    pub google_calendar_windows: Vec<emc2_core::GoogleCalendarWindow>,
    pub calendar_operations: Vec<emc2_core::CalendarOperation>,
    pub contacts: Vec<SavedContact>,
    pub recent_recipients: Vec<RecentRecipient>,
    pub proposals: Vec<AgentProposal>,
    pub saved_views: Vec<SavedView>,
    pub mcp: McpSettings,
    pub compose_prefs: ComposePreferences,
    pub inbox_autopilot: emc2_core::InboxAutopilotSettings,
    pub privacy_words: PrivacyWords,
    pub ai_sort: AiSortStatus,
    pub google_configured: bool,
    pub google_client_id: Option<String>,
    pub agent_grants: Vec<AgentGrantSummary>,
    pub key_source_label: String,
    pub profile_mode_label: String,
    pub legacy_import_summary: Option<String>,
    pub last_sync: Option<i64>,
}

/// Serialize every provider mutation and sync through the transport object
/// shared by the backend and MCP server. Provider success/failure ordering is
/// therefore stable even when MCP work is outside the worker command queue.
struct SerializingTransport {
    inner: Arc<dyn MailTransport>,
    store: Arc<MailStore>,
    gate: Arc<tokio::sync::Mutex<()>>,
}

impl SerializingTransport {
    fn new(inner: Arc<dyn MailTransport>, store: Arc<MailStore>) -> Self {
        Self {
            inner,
            store,
            gate: Arc::new(tokio::sync::Mutex::new(())),
        }
    }
}

struct GatedAttachmentStream {
    inner: emc2_mail::provider::AttachmentByteStream,
    _permit: tokio::sync::OwnedMutexGuard<()>,
}

impl Stream for GatedAttachmentStream {
    type Item = MailResult<Vec<u8>>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.inner.as_mut().poll_next(cx)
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

    fn sync_sent<'a>(
        &'a self,
        account: &'a StoredAccount,
        bound: usize,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<emc2_mail::SentImport>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.sync_sent(account, bound).await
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

    fn sync_labels<'a>(
        &'a self,
        account: &'a StoredAccount,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<Vec<emc2_core::GmailLabel>>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.sync_labels(account).await
        })
    }

    fn update_labels_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        label_ids: &'a [String],
        custom_ids: &'a [String],
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<Vec<String>>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner
                .update_labels_remote(account, mail, label_ids, custom_ids)
                .await
        })
    }

    fn fetch_thread<'a>(
        &'a self,
        account: &'a StoredAccount,
        thread_id: &'a str,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.fetch_thread(account, thread_id).await
        })
    }

    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<emc2_mail::provider::RemoteMoveIdentity>>
    {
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

    fn set_unread_remote_batch<'a>(
        &'a self,
        account: &'a StoredAccount,
        mails: &'a [Mail],
        unread: bool,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::provider::UnreadBatchResult> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner
                .set_unread_remote_batch(account, mails, unread)
                .await
        })
    }

    fn restore_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<emc2_mail::provider::RemoteMoveIdentity>>
    {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.restore_remote(account, mail).await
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

    fn retrieve_attachment<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        file: &'a emc2_core::MailAttachment,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<Vec<u8>>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner.retrieve_attachment(account, mail, file).await
        })
    }

    fn retrieve_attachment_stream<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        file: &'a emc2_core::MailAttachment,
        cancel: Arc<AtomicBool>,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<emc2_mail::provider::AttachmentByteStream>>
    {
        Box::pin(async move {
            let permit = Arc::clone(&self.gate).lock_owned().await;
            let inner = self
                .inner
                .retrieve_attachment_stream(account, mail, file, cancel)
                .await?;
            Ok(Box::pin(GatedAttachmentStream {
                inner,
                _permit: permit,
            }) as emc2_mail::provider::AttachmentByteStream)
        })
    }

    fn search_provider<'a>(
        &'a self,
        account: &'a StoredAccount,
        plan: emc2_core::ProviderSearchPlan,
        limit: usize,
        known: emc2_mail::provider::ProviderSearchKnown,
        cancel: Arc<AtomicBool>,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<emc2_mail::provider::ProviderSearchFetch>>
    {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            self.inner
                .search_provider(account, plan, limit, known, cancel)
                .await
        })
    }

    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> emc2_mail::provider::BoxFuture<'a, MailResult<emc2_mail::SendResult>> {
        Box::pin(async move {
            let _permit = self.gate.lock().await;
            let (materialized, hold) =
                materialize_draft_attachments(self.store.as_ref(), &account.account.id, draft)
                    .map_err(|error| MailError::rejected(error.to_string()))?;
            match self.inner.send_message(account, &materialized).await {
                Ok(mut send) => {
                    let mut warnings = Vec::new();
                    if let Some(warning) = send.sent_copy_warning.take() {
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
                    send.sent_copy_warning = (!warnings.is_empty()).then(|| warnings.join(" "));
                    Ok(send)
                }
                Err(error) if error.rejected_before_acceptance() => {
                    if let Some(hold_id) = &hold {
                        let _ = self.store.release_attachment_hold(Some(hold_id));
                    }
                    let _ = self.store.cleanup_uploads(now_ms());
                    Err(error)
                }
                Err(error) => Err(error),
            }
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
            default_online_check(),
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
            default_online_check(),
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
        Self::with_shared_store_parts(
            store,
            profile_dir,
            transport,
            None,
            gmail_oauth,
            default_online_check(),
        )
    }

    fn with_shared_store_parts(
        store: Arc<MailStore>,
        profile_dir: PathBuf,
        transport: Arc<dyn MailTransport>,
        key_source: Option<KeySource>,
        gmail_oauth: Arc<dyn GmailOAuthConnector>,
        online_check: OnlineCheck,
    ) -> Self {
        let transport: Arc<dyn MailTransport> =
            Arc::new(SerializingTransport::new(transport, Arc::clone(&store)));
        let (commands, mut command_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();
        let mut outbox_heartbeats = spawn_outbox_heartbeat();
        let (events, event_rx) = mpsc::channel::<BackendEvent>();
        let waker = Arc::new(Mutex::new(None::<Waker>));
        let sink = EventSink {
            events,
            waker: Arc::clone(&waker),
        };
        let worker_store = Arc::clone(&store);
        let snapshots = Arc::new(Mutex::new(None));
        let worker_snapshots = Arc::clone(&snapshots);
        let worker_profile_dir = profile_dir.clone();
        let worker_commands = commands.clone();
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
                        last_command_failed: false,
                        store: worker_store,
                        service,
                        sink,
                        snapshots: worker_snapshots,
                        mcp: None,
                        remote_image_permits: Arc::new(Semaphore::new(6)),
                        profile_dir: worker_profile_dir,
                        logo_scan_active: Arc::new(AtomicBool::new(false)),
                        gmail_oauth,
                        gmail_oauth_flow: None,
                        legacy_draft_aliases: BTreeMap::new(),
                        legacy_outbox_aliases: BTreeMap::new(),
                        online_check,
                        online: false,
                        outbox_heartbeat_monitor: OutboxHeartbeatMonitor::default(),
                        key_source,
                        commands: worker_commands,
                        attachment_downloads: BTreeMap::new(),
                        conversation_expansions: BTreeSet::new(),
                        provider_search_cancel: None,
                        imap_watch: ImapWatchManager::new(),
                        gmail_watch: GmailWatchManager::new(),
                        maintenance_next_attempt: std::time::Instant::now(),
                        maintenance_failures: 0,
                        last_mail_work_completed: std::time::Instant::now(),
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
                    worker.reconcile_imap_watches();
                    let mut maintenance_probe = tokio::time::interval(Duration::from_secs(5 * 60));
                    maintenance_probe
                        .set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    // The desktop original keeps a main-process timer syncing
                    // every account every five minutes, independent of window
                    // visibility; the event-driven watches only layer on top.
                    let mut periodic_sync = tokio::time::interval_at(
                        tokio::time::Instant::now() + Duration::from_secs(5 * 60),
                        Duration::from_secs(5 * 60),
                    );
                    periodic_sync.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    loop {
                        tokio::select! {
                            command = command_rx.recv() => {
                                let Some(command) = command else { break };
                                worker.handle_command(command).await;
                                worker.last_mail_work_completed = std::time::Instant::now();
                            }
                            heartbeat = outbox_heartbeats.changed() => {
                                if heartbeat.is_err() {
                                    break;
                                }
                                let heartbeat = *outbox_heartbeats.borrow();
                                worker.process_outbox_tick(heartbeat).await;
                            }
                            _ = maintenance_probe.tick() => {
                                worker.probe_storage_maintenance(command_rx.len());
                            }
                            _ = periodic_sync.tick() => {
                                worker.reconcile_imap_watches();
                                worker.sync_all().await;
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
        state.availability_settings = self.store.availability_settings()?;
        state.calendar_offers = self.store.list_calendar_offers()?;
        state.apply_offer_settings_to_form();
        state.contacts = self.store.list_contacts()?;
        state.recent_recipients = self.store.list_recent_recipients(None)?;
        state.saved_views = self.store.list_views()?;
        state.mcp = self.store.get_mcp_settings()?;
        state.compose_prefs = self.store.get_compose_preferences()?;
        state.inbox_autopilot = self.store.get_inbox_autopilot_settings()?;
        state.privacy_words = self.store.get_privacy_words()?;
        state.ai_sort = ai_sort_status_from_store(&self.store);
        let connection_config = self.store.get_config()?;
        state.google_configured = connection_config
            .get(GOOGLE_CLIENT_SECRET_KEY)
            .is_some_and(|value| !value.trim().is_empty());
        state.google_client_id = connection_config.get(GOOGLE_CLIENT_ID_KEY).cloned();
        state.agent_grants = agent_grant_summaries(&self.store);
        state.key_source_label = key_source_label(self.key_source).into();
        state.profile_mode_label = "Encrypted profile".into();
        state.legacy_import_summary = inspect_legacy_import_summary();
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

fn clean_connection_credential(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 2000 || value.contains('\r') || value.contains('\n') {
        return Err("Use a single-line credential".into());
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

fn save_google_calendar_access(
    store: &MailStore,
    account_id: &str,
    scope: Option<&str>,
    requested: bool,
) -> Result<(), String> {
    let old: Option<emc2_core::GoogleCalendarConnection> = store
        .get_record("googleCalendar", account_id)
        .map_err(|error| format!("Unable to read Google Calendar access: {error}"))?;
    let access = emc2_core::google_calendar_access(scope);
    if old.is_none() && !requested && !access {
        return Ok(());
    }
    let connection = emc2_core::GoogleCalendarConnection {
        account_id: account_id.into(),
        access,
        free_busy_access: emc2_core::google_freebusy_access(scope),
        generation: uuid::Uuid::new_v4().to_string(),
        calendars: old
            .as_ref()
            .map(|value| value.calendars.clone())
            .unwrap_or_default(),
        selected_ids: old.as_ref().and_then(|value| value.selected_ids.clone()),
        error: (!access).then_some(emc2_core::GoogleCalendarError::NeedsConsent),
    };
    store
        .put_record("googleCalendar", account_id, &connection)
        .map_err(|error| format!("Unable to save Google Calendar access: {error}"))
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
    reconsent_account_id: Option<String>,
    existing_refresh_token: Option<String>,
    calendar: bool,
    flow_state: Arc<GmailOAuthFlowState>,
) -> Result<GmailOAuthCompletion, String> {
    let browser_sink = sink.clone();
    let outcome = match connector
        .connect(
            GmailOAuthRequest {
                config: oauth_config,
                login_hint: email_hint.clone(),
                existing_refresh_token,
                calendar,
            },
            Box::new(move |url| {
                browser_sink.emit(BackendEvent::GmailOAuthStarted { url });
            }),
        )
        .await
    {
        Ok(outcome) => outcome,
        Err(error) => {
            if flow_state.is_cancelled() {
                return Ok(GmailOAuthCompletion::Cancelled);
            }
            return Err(format!("Google sign-in did not complete. {error}"));
        }
    };
    if flow_state.is_cancelled() {
        return Ok(GmailOAuthCompletion::Cancelled);
    }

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
    if let Some(target_id) = reconsent_account_id.as_deref() {
        let target_exists = accounts.iter().any(|account| {
            account.account.id == target_id
                && account.account.provider == emc2_core::Provider::Gmail
                && account.account.email.eq_ignore_ascii_case(&outcome.email)
        });
        if !target_exists {
            return Err(
                "The Gmail account was removed before Google sign-in completed. Connect it again to finish.".into(),
            );
        }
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

    if flow_state.is_cancelled() {
        return Ok(GmailOAuthCompletion::Cancelled);
    }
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
            username: None,
            imap_host: None,
            smtp_host: None,
            imap_port: None,
            smtp_port: None,
        },
    };
    if flow_state.is_cancelled() {
        return Ok(GmailOAuthCompletion::Cancelled);
    }
    let oauth_scope = outcome.scope.clone();
    let validation = service.transport().validate_account(&account).await;
    if flow_state.is_cancelled() {
        return Ok(GmailOAuthCompletion::Cancelled);
    }
    if let Err(error) = validation {
        return Err(format!("Could not validate the Gmail connection. {error}"));
    }
    store
        .save_account(&account)
        .map_err(|error| format!("The account could not be saved locally: {error}"))?;
    save_google_calendar_access(&store, &id, oauth_scope.as_deref(), calendar)?;
    publish_state_snapshot(&store, &snapshots);
    Ok(GmailOAuthCompletion::Connected { account_id: id })
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct AiSortConfig {
    enabled: bool,
    provider: String,
    endpoint: String,
    model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    api_key: Option<String>,
}

impl Default for AiSortConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "local".into(),
            endpoint: String::new(),
            model: String::new(),
            api_key: None,
        }
    }
}

fn ai_sort_config_from_values(values: &BTreeMap<String, String>) -> AiSortConfig {
    values
        .get("ai_sort_config")
        .and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_default()
}

fn ai_sort_config(store: &MailStore) -> AiSortConfig {
    store
        .get_config()
        .ok()
        .map(|values| ai_sort_config_from_values(&values))
        .unwrap_or_default()
}

fn encode_ai_sort_config(config: &AiSortConfig) -> Result<String, BackendError> {
    serde_json::to_string(config)
        .map_err(|error| BackendError(format!("AI sorting settings could not be encoded: {error}")))
}

fn save_ai_sort_config(store: &MailStore, config: &AiSortConfig) -> Result<(), BackendError> {
    let mut values = store.get_config()?;
    values.insert("ai_sort_config".into(), encode_ai_sort_config(config)?);
    store.save_config(&values).map_err(BackendError::from)
}

fn connection_ai_config(
    values: &BTreeMap<String, String>,
    provider: &str,
    api_key: Option<String>,
) -> Result<AiSortConfig, BackendError> {
    let mut config = ai_sort_config_from_values(values);
    let previous_provider = config.provider.clone();
    let provider = jev_provider_of(Some(provider));
    let provider_id = provider.id().to_string();
    if let Some(api_key) = api_key.filter(|key| !key.trim().is_empty()) {
        config.api_key = Some(clean_connection_credential(&api_key).map_err(BackendError)?);
    } else if provider_id != previous_provider && config.api_key.is_some() {
        // A stored vendor key must never be redirected to another provider.
        config.api_key = None;
    }
    let metadata = jev_provider_metadata(provider);
    config.provider = provider_id;
    config.endpoint = metadata.endpoint.into();
    config.model = metadata.model.into();
    config.enabled = config.api_key.as_deref().is_some_and(|key| !key.is_empty());
    Ok(config)
}

fn ai_sort_status(config: &AiSortConfig, testing: bool) -> AiSortStatus {
    AiSortStatus {
        enabled: config.enabled,
        provider: config.provider.clone(),
        key_present: config.api_key.as_deref().is_some_and(|key| !key.is_empty()),
        endpoint: config.endpoint.clone(),
        model: config.model.clone(),
        testing,
        last_error: None,
        last_test_ok: None,
    }
}

fn ai_sort_status_from_store(store: &MailStore) -> AiSortStatus {
    ai_sort_status(&ai_sort_config(store), false)
}

const MCP_PORT: u16 = 32145;

fn agent_grant_summaries(store: &MailStore) -> Vec<AgentGrantSummary> {
    store
        .list_agent_grants()
        .unwrap_or_default()
        .into_iter()
        .map(|grant| AgentGrantSummary {
            id: grant.id,
            name: grant.name,
            account_ids: grant.account_ids,
            tools: grant
                .tools
                .into_iter()
                .filter_map(|tool| {
                    serde_json::to_value(tool)
                        .ok()?
                        .as_str()
                        .map(str::to_string)
                })
                .collect(),
            created_at: chrono::DateTime::from_timestamp_millis(grant.created_at)
                .map(|time| time.to_rfc3339())
                .unwrap_or_default(),
        })
        .collect()
}

fn random_secret_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn parse_agent_tools(tools: Vec<String>) -> Result<Vec<emc2_core::AgentTool>, BackendError> {
    tools
        .into_iter()
        .map(|tool| {
            serde_json::from_value(serde_json::Value::String(tool.clone()))
                .map_err(|_| BackendError(format!("Unknown agent tool `{tool}`.")))
        })
        .collect()
}

fn backup_preview_state(preview: emc2_store::BackupPreview) -> BackupPreviewState {
    BackupPreviewState {
        token: preview.token,
        digest: preview.digest,
        expires_at: preview.expires_at,
        created_at: preview.report.manifest.created_at,
        app_version: preview.report.manifest.app_version,
        added: preview.report.added,
        skipped: preview.report.skipped,
        missing_accounts: preview.report.missing_accounts,
    }
}

fn read_backup_file(path: &std::path::Path) -> Result<String, BackendError> {
    let metadata = std::fs::metadata(path)?;
    if metadata.len() > emc2_store::backup::BACKUP_MAX_BYTES as u64 {
        return Err(BackendError(
            "Backup file exceeds the 128 MiB limit.".into(),
        ));
    }
    std::fs::read_to_string(path).map_err(BackendError::from)
}

fn write_backup_file(path: &std::path::Path, contents: &str) -> Result<(), BackendError> {
    use std::io::Write;
    // The desktop original writes a uniquely named sibling temporary file,
    // fsyncs it and renames it over the target, so an interrupted export never
    // leaves a partial backup and an existing backup is replaced atomically.
    let temporary = path.with_file_name(format!(
        "{}.{}.tmp",
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "workspace.emc2-backup".into()),
        uuid::Uuid::new_v4().simple()
    ));
    let result = (|| -> Result<(), BackendError> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

async fn check_updates() -> emc2_core::updates::UpdateCheckStatus {
    use emc2_core::updates::{AppVersion, TargetPlatform, evaluate_github_release};
    let Some(platform) = TargetPlatform::current() else {
        return emc2_core::updates::UpdateCheckStatus::UnsupportedPlatform;
    };
    let current = AppVersion {
        major: 0,
        minor: 3,
        patch: 0,
    };
    let client = match reqwest::Client::builder()
        .user_agent(concat!("emc2/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(15))
        .build()
    {
        Ok(client) => client,
        Err(error) => return emc2_core::updates::UpdateCheckStatus::Failed(error.to_string()),
    };
    let release = match client
        .get("https://api.github.com/repos/Coobyk/emc2-rs/releases/latest")
        .send()
        .await
        .and_then(|response| response.error_for_status())
    {
        Ok(response) => match response.text().await {
            Ok(text) => text,
            Err(error) => return emc2_core::updates::UpdateCheckStatus::Failed(error.to_string()),
        },
        Err(error) => return emc2_core::updates::UpdateCheckStatus::Failed(error.to_string()),
    };
    let sums = match client
        .get("https://github.com/Coobyk/emc2-rs/releases/latest/download/SHA256SUMS.txt")
        .send()
        .await
        .and_then(|response| response.error_for_status())
    {
        Ok(response) => response.text().await.unwrap_or_default(),
        Err(_) => String::new(),
    };
    match evaluate_github_release(current, platform, &release, &sums) {
        Ok(status) => status,
        Err(error) => emc2_core::updates::UpdateCheckStatus::Failed(error),
    }
}

fn key_source_label(key_source: Option<KeySource>) -> &'static str {
    match key_source {
        Some(KeySource::Explicit) => "Explicit data key source",
        Some(KeySource::Keyring) => "OS credential store",
        Some(KeySource::LocalFile) => "Protected local key file",
        Some(KeySource::Protected) => "Protected profile key",
        Some(KeySource::LinuxLocalFallback) => "Linux local key fallback",
        None => "Protected profile key",
    }
}

fn inspect_legacy_import_summary() -> Option<String> {
    static LEGACY_IMPORT_SUMMARY: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    LEGACY_IMPORT_SUMMARY
        .get_or_init(inspect_legacy_import_summary_uncached)
        .clone()
}

fn inspect_legacy_import_summary_uncached() -> Option<String> {
    use emc2_store::{ElectronImportPlatform, ElectronImportVerdict};
    let platform = if cfg!(target_os = "windows") {
        ElectronImportPlatform::Windows
    } else if cfg!(target_os = "macos") {
        ElectronImportPlatform::MacOS
    } else {
        ElectronImportPlatform::Linux
    };
    let legacy = dirs::data_local_dir()?.join(emc2_store::LEGACY_APP_NAME);
    let plan = emc2_store::inspect_electron_user_data_root(&legacy, platform);
    match plan.verdict {
        ElectronImportVerdict::NoImportableData => None,
        ElectronImportVerdict::ReadyWhenMasterSecretSupplied => Some(
            "Legacy Electron data is present; import can be planned after its master secret is supplied."
                .into(),
        ),
        ElectronImportVerdict::RequiresWeakeningPolicy => Some(
            "Legacy Electron data is present; import requires an explicit Linux local-key weakening policy."
                .into(),
        ),
        ElectronImportVerdict::Blocked => Some(
            "Legacy Electron data is present, but its artifacts are incomplete or unsupported; nothing was imported."
                .into(),
        ),
    }
}

fn capture_state_snapshot(
    store: &Arc<MailStore>,
    key_source: Option<KeySource>,
) -> Option<StateSnapshot> {
    let workspace = store.workspace().ok()?;
    let mut calendar_events = store.list_calendar_events().ok()?;
    let google_calendar_windows: Vec<emc2_core::GoogleCalendarWindow> =
        store.list_records("googleCalendarWindow").ok()?;
    let calendar_operations: Vec<emc2_core::CalendarOperation> =
        store.list_records("calendarOperation").ok()?;
    for window in &google_calendar_windows {
        calendar_events.extend(window.events.iter().cloned());
    }
    calendar_events.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.cmp(&b.id)));
    Some(StateSnapshot {
        accounts: store
            .list_accounts()
            .ok()?
            .into_iter()
            .map(|stored| stored.account)
            .collect(),
        messages: store.list_mails().ok()?,
        labels: store.list_labels().ok()?,
        drafts: store.list_records(KIND_DRAFT).ok()?,
        outbox: store.outbox_statuses().ok()?,
        draft_id_aliases: BTreeMap::new(),
        outbox_id_aliases: BTreeMap::new(),
        rules: store.list_rules().ok()?,
        commitments: workspace.commitments,
        projects: workspace.projects,
        decisions: workspace.decisions,
        sent_coverage: workspace.coverage,
        calendar_events,
        availability_settings: store.availability_settings().ok()?,
        calendar_offers: store.list_calendar_offers().ok()?,
        google_calendars: store.list_records("googleCalendar").ok()?,
        google_calendar_windows,
        calendar_operations,
        contacts: store.list_contacts().ok()?,
        recent_recipients: store.list_recent_recipients(None).ok()?,
        proposals: workspace.proposals,
        saved_views: store.list_views().ok()?,
        mcp: store.get_mcp_settings().ok()?,
        compose_prefs: store.get_compose_preferences().ok()?,
        inbox_autopilot: store.get_inbox_autopilot_settings().ok()?,
        privacy_words: store.get_privacy_words().ok()?,
        ai_sort: ai_sort_status_from_store(store),
        google_configured: store
            .get_config()
            .ok()?
            .get(GOOGLE_CLIENT_SECRET_KEY)
            .is_some_and(|value| !value.trim().is_empty()),
        google_client_id: store.get_config().ok()?.get(GOOGLE_CLIENT_ID_KEY).cloned(),
        agent_grants: agent_grant_summaries(store),
        key_source_label: key_source_label(key_source).into(),
        profile_mode_label: "Encrypted profile".into(),
        legacy_import_summary: inspect_legacy_import_summary(),
        last_sync: store.get_last_sync().ok()?,
    })
}

fn publish_state_snapshot(store: &Arc<MailStore>, snapshots: &Arc<Mutex<Option<StateSnapshot>>>) {
    if let Some(mut snapshot) = capture_state_snapshot(store, None)
        && let Ok(mut slot) = snapshots.lock()
    {
        // OAuth completion publishes outside the worker and does not own the
        // legacy-alias maps. Preserve the worker-published maps rather than
        // replacing them with empty maps before the next command snapshot.
        if let Some(existing) = slot.as_ref() {
            snapshot.draft_id_aliases = existing.draft_id_aliases.clone();
            snapshot.outbox_id_aliases = existing.outbox_id_aliases.clone();
        }
        *slot = Some(snapshot);
    }
}

struct BackendWorker {
    last_command_failed: bool,
    store: Arc<MailStore>,
    service: Arc<MailService>,
    sink: EventSink,
    snapshots: Arc<Mutex<Option<StateSnapshot>>>,
    mcp: Option<emc2_mail::McpServerHandle>,
    remote_image_permits: Arc<Semaphore>,
    profile_dir: PathBuf,
    logo_scan_active: Arc<AtomicBool>,
    gmail_oauth: Arc<dyn GmailOAuthConnector>,
    gmail_oauth_flow: Option<GmailOAuthFlow>,
    legacy_draft_aliases: BTreeMap<(String, String), String>,
    legacy_outbox_aliases: BTreeMap<String, String>,
    online_check: OnlineCheck,
    online: bool,
    outbox_heartbeat_monitor: OutboxHeartbeatMonitor,
    key_source: Option<KeySource>,
    commands: tokio_mpsc::UnboundedSender<BackendCommand>,
    attachment_downloads: BTreeMap<String, watch::Sender<bool>>,
    conversation_expansions: BTreeSet<String>,
    provider_search_cancel: Option<(u64, Arc<AtomicBool>)>,
    imap_watch: ImapWatchManager,
    gmail_watch: GmailWatchManager,
    maintenance_next_attempt: std::time::Instant,
    maintenance_failures: u32,
    last_mail_work_completed: std::time::Instant,
}

fn storage_needs_vacuum(stats: &emc2_store::StorageStats) -> bool {
    stats.free_bytes() >= 16 * 1024 * 1024 && stats.free_pages * 5 >= stats.page_count
}

#[cfg(test)]
mod maintenance_tests {
    use super::storage_needs_vacuum;
    use emc2_store::StorageStats;

    fn stats(page_count: u64, free_pages: u64, page_size: u64) -> StorageStats {
        StorageStats {
            page_count,
            free_pages,
            page_size,
        }
    }

    #[test]
    fn vacuum_threshold_matches_electron_freelist_rule() {
        // Needs both 16 MiB free and a 20% freelist share.
        assert!(storage_needs_vacuum(&stats(5 * 4096, 4096, 4096)));
        assert!(
            !storage_needs_vacuum(&stats(100 * 4096, 4096, 4096)),
            "below the 20 percent share"
        );
        assert!(
            !storage_needs_vacuum(&stats(5 * 4096, 1024, 4096)),
            "below the 16 MiB free threshold"
        );
    }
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

    fn emit_mail_save_completion(
        &self,
        mail_id: String,
        account_id: String,
        result: &Result<(), BackendError>,
        provider_attempted: bool,
    ) {
        // The post-write row hash is the server-issued undo receipt fingerprint:
        // any later write to the row invalidates undo exactly like the Electron
        // random record version.
        let fingerprint = if result.is_ok() {
            self.store
                .get_mail(&mail_id)
                .ok()
                .flatten()
                .and_then(|mail| serde_json::to_vec(&mail).ok())
                .map(|bytes| emc2_core::sha256_hex(&bytes))
        } else {
            None
        };
        self.sink.emit(BackendEvent::MailSaveFinished {
            mail_id,
            account_id,
            result: result
                .as_ref()
                .map(|_| ())
                .map_err(|error| error.to_string()),
            provider_attempted,
            fingerprint,
        });
    }

    async fn mark_opened_mail_read_with_event(&self, mail: Mail) -> Result<(), BackendError> {
        let mail_id = mail.id.clone();
        let account_id = mail.account_id.clone();
        let remote_id = mail.remote_id.clone();
        let result = self.mark_opened_mail_read(&mail).await;
        let refresh_failed = result.as_ref().copied().unwrap_or(false);
        self.sink.emit(BackendEvent::OpenedMailReadFinished {
            mail_id,
            account_id,
            remote_id,
            result: result
                .as_ref()
                .map(|_| ())
                .map_err(|error| error.to_string()),
            refresh_failed,
        });
        result.map(|_| ())
    }

    async fn mark_opened_mail_read(&self, requested: &Mail) -> Result<bool, BackendError> {
        let before = self
            .store
            .get_mail(&requested.id)?
            .ok_or_else(|| BackendError("Message not found.".into()))?;
        if before.account_id != requested.account_id {
            return Err(BackendError("Message account changed.".into()));
        }
        if !before.unread {
            return Ok(false);
        }
        let account = self
            .store
            .get_account(&before.account_id)?
            .ok_or_else(|| BackendError("Account not found.".into()))?;
        self.service
            .transport()
            .set_unread_remote(&account, &before, false)
            .await?;
        let mut updated = self.store.get_mail(&requested.id)?.ok_or_else(|| {
            BackendError("Message changed or disappeared after the provider update.".into())
        })?;
        updated.unread = false;
        if let Some(labels) = updated.label_ids.as_mut() {
            labels.retain(|label| label != "UNREAD");
        }
        self.store.save_mail(&updated)?;
        Ok(!self.publish_snapshot())
    }

    async fn save_mail_with_event(&self, mail: Mail) -> Result<(), BackendError> {
        let mail_id = mail.id.clone();
        let account_id = mail.account_id.clone();
        let mut provider_attempted = false;
        let result = self
            .save_mail_provider_backed_with_flag(mail, &mut provider_attempted)
            .await;
        self.emit_mail_save_completion(mail_id, account_id, &result, provider_attempted);
        result
    }

    async fn save_bulk_mail_with_event(
        &self,
        mail: Mail,
        action: BulkMailAction,
    ) -> Result<(), BackendError> {
        let mail_id = mail.id.clone();
        let account_id = mail.account_id.clone();
        let mut provider_attempted = false;
        let result = self
            .save_bulk_mail_action(mail, action, &mut provider_attempted)
            .await;
        self.emit_mail_save_completion(mail_id, account_id, &result, provider_attempted);
        result
    }

    async fn save_bulk_mail_action(
        &self,
        requested: Mail,
        action: BulkMailAction,
        provider_attempted: &mut bool,
    ) -> Result<(), BackendError> {
        let before = self
            .store
            .get_mail(&requested.id)?
            .ok_or_else(|| BackendError("Message not found.".into()))?;
        if before.account_id != requested.account_id {
            return Err(BackendError("Message account changed.".into()));
        }
        if before.archived && action == BulkMailAction::Snooze {
            return Err(BackendError(
                "Archived mail cannot be snoozed. Move it to Inbox first.".into(),
            ));
        }
        if before.direction == Some(MailDirection::Sent)
            && !matches!(
                action,
                BulkMailAction::Pin | BulkMailAction::Unpin | BulkMailAction::Trash
            )
        {
            return Err(BackendError(
                "This action is unavailable for Sent mail.".into(),
            ));
        }

        match action {
            BulkMailAction::Pin | BulkMailAction::Unpin => {
                let mut updated = before;
                updated.pinned = (action == BulkMailAction::Pin).then_some(true);
                self.store.save_mail(&updated)?;
                Ok(())
            }
            BulkMailAction::Snooze => {
                let until = requested.snoozed_until.ok_or_else(|| {
                    BackendError("Choose a snooze time within the next year.".into())
                })?;
                let now = now_ms();
                if until < now || until > now + 366 * DAY_MS {
                    return Err(BackendError(
                        "Choose a snooze time within the next year.".into(),
                    ));
                }
                let mut updated = before;
                updated.snoozed_until = Some(until);
                self.store.save_mail(&updated)?;
                Ok(())
            }
            BulkMailAction::Archive | BulkMailAction::Inbox => {
                let account = self
                    .store
                    .get_account(&before.account_id)?
                    .ok_or_else(|| BackendError("Account not found.".into()))?;
                *provider_attempted = true;
                let identity = if action == BulkMailAction::Archive {
                    self.service
                        .transport()
                        .archive_remote(&account, &before)
                        .await?
                } else {
                    self.service
                        .transport()
                        .restore_remote(&account, &before)
                        .await?
                };
                let mut updated = self.store.get_mail(&requested.id)?.ok_or_else(|| {
                    BackendError("Message changed or disappeared after the provider update.".into())
                })?;
                if action == BulkMailAction::Archive {
                    updated.archived = true;
                    if let Some(labels) = updated.label_ids.as_mut() {
                        labels.retain(|label| label != "INBOX");
                    }
                    if let Some(remote_id) = identity.remote_id {
                        updated.remote_id = remote_id;
                    }
                    if let Some(mailbox) = identity.mailbox {
                        updated.mailbox = Some(mailbox);
                    }
                } else {
                    updated.archived = false;
                    updated.mailbox = None;
                    let mut labels = updated.label_ids.unwrap_or_default();
                    if !labels.iter().any(|label| label == "INBOX") {
                        labels.push("INBOX".into());
                        labels.sort();
                    }
                    updated.label_ids = Some(labels);
                }
                self.store.save_mail(&updated)?;
                Ok(())
            }
            BulkMailAction::Trash => {
                let account = self
                    .store
                    .get_account(&before.account_id)?
                    .ok_or_else(|| BackendError("Account not found.".into()))?;
                *provider_attempted = true;
                self.service
                    .transport()
                    .trash_remote(&account, &before)
                    .await?;
                self.store.delete_mail(&before.id)?;
                Ok(())
            }
            BulkMailAction::Read | BulkMailAction::Unread => Err(BackendError(
                "Batch read state must use the read batch path.".into(),
            )),
        }
    }

    fn commit_read_batch_local(&self, before: &Mail, unread: bool) -> Result<(), BackendError> {
        let mut updated = self.store.get_mail(&before.id)?.ok_or_else(|| {
            BackendError("Message changed or disappeared after the provider update.".into())
        })?;
        if updated.account_id != before.account_id || updated.remote_id != before.remote_id {
            return Err(BackendError(
                "Cached message identity changed after the provider update.".into(),
            ));
        }
        updated.unread = unread;
        let mut labels = updated.label_ids.unwrap_or_default();
        labels.retain(|label| label != "UNREAD");
        if unread {
            labels.push("UNREAD".into());
            labels.sort();
            labels.dedup();
        }
        updated.label_ids = Some(labels);
        self.store.save_mail(&updated)?;
        Ok(())
    }

    async fn finish_read_batch_candidate(&self, before: &Mail, unread: bool, fallback: bool) {
        let mut provider_attempted = false;
        let result = if fallback {
            let mut requested = before.clone();
            requested.unread = unread;
            self.save_mail_provider_backed_with_flag(requested, &mut provider_attempted)
                .await
        } else {
            self.commit_read_batch_local(before, unread)
        };
        let outcome_unknown = if fallback {
            provider_attempted
        } else {
            // A local commit error after a successful provider batch cannot
            // prove whether that row's remote flags changed.
            result.is_err()
        };
        self.emit_mail_save_completion(
            before.id.clone(),
            before.account_id.clone(),
            &result,
            outcome_unknown,
        );
    }

    async fn save_read_batch_with_events(&self, requested: Vec<Mail>) -> Result<(), BackendError> {
        let Some(first) = requested.first() else {
            return Err(BackendError("Choose at least one message.".into()));
        };
        let unread = first.unread;
        let mut seen_ids = HashSet::new();
        let batch_error = if requested.len() > 200 {
            Some("Choose at most 200 messages.")
        } else if requested.iter().any(|mail| mail.unread != unread) {
            Some("Batch read state must be identical for every message.")
        } else if requested
            .iter()
            .any(|mail| !seen_ids.insert(mail.id.as_str()))
        {
            Some("Choose each message once.")
        } else {
            None
        };
        if let Some(error) = batch_error {
            // The Electron batch endpoint failure boundary is the request as a
            // whole: its client cannot know whether any item was applied, so
            // every submitted row is reviewable as unknown rather than failed.
            for mail in &requested {
                let result = Err(BackendError(error.into()));
                self.emit_mail_save_completion(
                    mail.id.clone(),
                    mail.account_id.clone(),
                    &result,
                    true,
                );
            }
            return Err(BackendError(error.into()));
        }
        let mut groups: Vec<(String, Vec<Mail>)> = Vec::new();
        for mail in requested {
            match self.store.get_mail(&mail.id) {
                Ok(Some(before)) if before.account_id == mail.account_id => {
                    if before.direction == Some(MailDirection::Sent) {
                        let result = Err(BackendError(
                            "This action is unavailable for Sent mail.".into(),
                        ));
                        self.emit_mail_save_completion(
                            before.id.clone(),
                            before.account_id.clone(),
                            &result,
                            false,
                        );
                    } else if before.unread == unread {
                        self.emit_mail_save_completion(
                            before.id.clone(),
                            before.account_id.clone(),
                            &Ok(()),
                            false,
                        );
                    } else {
                        if let Some((_, group)) = groups
                            .iter_mut()
                            .find(|(account_id, _)| account_id == &before.account_id)
                        {
                            group.push(before);
                        } else {
                            groups.push((before.account_id.clone(), vec![before]));
                        }
                    }
                }
                Ok(Some(_)) => {
                    let result = Err(BackendError("Message account changed.".into()));
                    self.emit_mail_save_completion(mail.id, mail.account_id, &result, false);
                }
                Ok(None) => {
                    let result = Err(BackendError("Message not found.".into()));
                    self.emit_mail_save_completion(mail.id, mail.account_id, &result, false);
                }
                Err(error) => {
                    let result = Err(BackendError::from(error));
                    self.emit_mail_save_completion(mail.id, mail.account_id, &result, false);
                }
            }
        }
        for (account_id, pending) in groups {
            let account = match self.store.get_account(&account_id) {
                Ok(Some(account)) => account,
                Ok(None) => {
                    for before in &pending {
                        let result = Err(BackendError("Account not found.".into()));
                        self.emit_mail_save_completion(
                            before.id.clone(),
                            before.account_id.clone(),
                            &result,
                            false,
                        );
                    }
                    continue;
                }
                Err(error) => {
                    let error_text = error.to_string();
                    for before in &pending {
                        let result = Err(BackendError(error_text.clone()));
                        self.emit_mail_save_completion(
                            before.id.clone(),
                            before.account_id.clone(),
                            &result,
                            false,
                        );
                    }
                    continue;
                }
            };
            match self
                .service
                .transport()
                .set_unread_remote_batch(&account, &pending, unread)
                .await
            {
                Ok(outcome) => {
                    let untouched: HashSet<&str> = outcome
                        .untouched_mail_ids
                        .iter()
                        .map(String::as_str)
                        .collect();
                    for before in &pending {
                        self.finish_read_batch_candidate(
                            before,
                            unread,
                            untouched.contains(before.id.as_str()),
                        )
                        .await;
                    }
                }
                Err(failure) => {
                    let untouched: HashSet<&str> = failure
                        .untouched_mail_ids
                        .iter()
                        .map(String::as_str)
                        .collect();
                    let error_text = failure.error.to_string();
                    for before in &pending {
                        if untouched.contains(before.id.as_str()) {
                            self.finish_read_batch_candidate(before, unread, true).await;
                        } else {
                            // The batch request may have partially committed. These rows are
                            // deliberately not retried through the single-message path.
                            let result = Err(BackendError(error_text.clone()));
                            self.emit_mail_save_completion(
                                before.id.clone(),
                                before.account_id.clone(),
                                &result,
                                true,
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }

    async fn handle_command(&mut self, command: BackendCommand) {
        let result = match command {
            BackendCommand::FinishActionScope(scope) => {
                // The marker is queued immediately after its scoped command and
                // the worker is strictly sequential, so the last command outcome
                // always belongs to this scope.
                let ok = !self.last_command_failed;
                self.last_command_failed = false;
                self.sink
                    .emit(BackendEvent::ScopedActionFinished { scope, ok });
                return;
            }
            // Mail mutations report through their completion events. The UI
            // decides between the exact individual-action error copy and the
            // silent bulk outcome review, so these must not also produce a
            // generic backend error notice.
            BackendCommand::SaveMail(mail) => {
                let _ = self.save_mail_with_event(mail).await;
                Ok(())
            }
            BackendCommand::SaveMailBulkAction { mail, action } => {
                let _ = self.save_bulk_mail_with_event(mail, action).await;
                Ok(())
            }
            BackendCommand::SaveMailReadBatch(mails) => {
                let _ = self.save_read_batch_with_events(mails).await;
                Ok(())
            }
            BackendCommand::MarkOpenedMailRead(mail) => {
                let _ = self.mark_opened_mail_read_with_event(mail).await;
                Ok(())
            }
            BackendCommand::ExpandConversation {
                mail_id,
                account_id,
            } => self.start_conversation_expansion(mail_id, account_id),
            BackendCommand::ConversationExpansionTaskSettled { mail_id } => {
                self.conversation_expansions.remove(&mail_id);
                return;
            }
            BackendCommand::PrepareForward {
                mail_id,
                account_id,
                request_id,
            } => {
                self.prepare_forward(&mail_id, &account_id, request_id);
                Ok(())
            }
            BackendCommand::RetrieveAttachment {
                mail_id,
                attachment_id,
            } => self.start_attachment_download(mail_id, attachment_id, None),
            BackendCommand::DownloadAttachment {
                mail_id,
                attachment_id,
                path,
            } => self.start_attachment_download(mail_id, attachment_id, Some(path)),
            BackendCommand::CancelAttachmentDownload {
                mail_id,
                attachment_id,
            } => {
                let key = format!("{mail_id}:{attachment_id}");
                if let Some(cancel) = self.attachment_downloads.get(&key) {
                    let _ = cancel.send(true);
                }
                Ok(())
            }
            BackendCommand::CancelAllAttachmentDownloads => {
                for cancel in self.attachment_downloads.values() {
                    let _ = cancel.send(true);
                }
                Ok(())
            }
            BackendCommand::SearchProvider {
                account_id,
                query,
                run_id,
            } => self.start_provider_search(account_id, query, run_id),
            BackendCommand::CancelProviderSearch => {
                if let Some((_, cancel)) = &self.provider_search_cancel {
                    cancel.store(true, Ordering::Relaxed);
                }
                Ok(())
            }
            BackendCommand::ProviderSearchTaskSettled { run_id } => {
                if self
                    .provider_search_cancel
                    .as_ref()
                    .is_some_and(|(id, _)| *id == run_id)
                {
                    self.provider_search_cancel = None;
                }
                return;
            }
            BackendCommand::AttachmentDownloadTaskSettled { key } => {
                self.attachment_downloads.remove(&key);
                return;
            }
            BackendCommand::SaveAttachment {
                mail_id,
                attachment_id,
                path,
            } => self.save_attachment(&mail_id, &attachment_id, &path),
            BackendCommand::DeleteMail(id) => self.trash_mail_provider_backed(&id).await,
            BackendCommand::SaveRule(rule) => {
                self.store.save_rule(&rule).map_err(BackendError::from)
            }
            BackendCommand::DeleteRule(id) => self
                .store
                .delete_rule(&id)
                .map(|_| ())
                .map_err(BackendError::from),
            BackendCommand::SaveDraft(draft) => {
                let client_draft_id = draft.id.clone();
                let result = self.save_draft(draft);
                self.emit_draft_save_finished(client_draft_id, result);
                Ok(())
            }
            BackendCommand::DeleteDraft(id) => self.delete_draft(&id),
            BackendCommand::SaveDraftChecked {
                account_id,
                draft_id,
                content,
                expected_revision,
            } => {
                let client_draft_id = draft_id.clone();
                let result =
                    self.save_draft_checked(&account_id, &draft_id, content, expected_revision);
                self.emit_draft_save_finished(client_draft_id, result);
                Ok(())
            }
            BackendCommand::DeleteDraftChecked {
                account_id,
                draft_id,
                expected_revision,
                confirm_unknown,
            } => self.delete_draft_checked(
                &account_id,
                &draft_id,
                expected_revision,
                confirm_unknown,
            ),
            BackendCommand::SendMail {
                outbox_id,
                account_id,
                content,
                source_draft_id,
                source_revision,
                schedule_at,
                ..
            } => {
                let client_outbox_id = outbox_id.clone();
                let result = self.enqueue_outbox(
                    &outbox_id,
                    account_id,
                    content,
                    source_draft_id,
                    source_revision,
                    schedule_at,
                );
                self.emit_outbox_enqueue_finished(client_outbox_id, result);
                Ok(())
            }
            BackendCommand::CancelOutbox(id) => {
                let result = self.cancel_outbox(&id);
                self.emit_outbox_cancel_finished(id, result);
                Ok(())
            }
            BackendCommand::RescheduleOutbox { id, schedule_at } => {
                self.reschedule_outbox(&id, schedule_at)
            }
            BackendCommand::DiscardOutbox {
                id,
                confirm_unknown,
            } => self.discard_outbox(&id, confirm_unknown),
            BackendCommand::SendOutboxNow(id) => self.send_outbox_now(&id).await,
            BackendCommand::ConnectAccount {
                provider,
                email,
                name,
                password,
                username,
                imap_host,
                imap_port,
                smtp_host,
                smtp_port,
                oauth,
            } => {
                self.connect_account(
                    provider, email, name, password, username, imap_host, imap_port, smtp_host,
                    smtp_port, oauth,
                )
                .await;
                self.reconcile_imap_watches();
                return;
            }
            BackendCommand::ConnectGoogleCalendar(account_id) => {
                let account = self.store.get_account(&account_id).ok().flatten();
                if account
                    .as_ref()
                    .is_none_or(|account| account.account.provider != emc2_core::Provider::Gmail)
                {
                    self.sink.emit(BackendEvent::ConnectAccountFinished {
                        error: Some("Choose a connected Gmail account.".into()),
                    });
                } else if let Some(account) = account {
                    self.start_gmail_oauth(Some(account.account.email), None, None, true);
                }
                Ok(())
            }
            BackendCommand::SyncGoogleCalendar {
                account_id,
                from,
                to,
            } => {
                self.sync_google_calendar(&account_id, &from, &to).await;
                return;
            }
            BackendCommand::UpdateGoogleCalendarSelection {
                account_id,
                selected_ids,
            } => self
                .update_google_calendar_selection(&account_id, selected_ids)
                .map_err(BackendError::from),
            BackendCommand::GoogleInvitationRsvp {
                mail_id,
                fingerprint,
                response,
                request_id,
                reconcile,
            } => {
                self.google_invitation_rsvp(
                    &mail_id,
                    &fingerprint,
                    response,
                    &request_id,
                    reconcile,
                )
                .await;
                return;
            }
            BackendCommand::GoogleEventRsvp {
                account_id,
                event_id,
                response,
                request_id,
                reconcile,
            } => {
                self.google_event_rsvp(&account_id, &event_id, response, &request_id, reconcile)
                    .await;
                return;
            }
            BackendCommand::CreateGoogleMeeting {
                event_id,
                revision,
                reconcile,
            } => {
                self.create_google_meeting(&event_id, revision, reconcile)
                    .await;
                return;
            }
            BackendCommand::CancelGmailOAuth => {
                self.cancel_gmail_oauth();
                Ok(())
            }
            BackendCommand::RemoveAccount(id) => {
                let result = self.remove_account(&id);
                self.reconcile_imap_watches();
                result
            }
            BackendCommand::SyncAccount(id) => {
                self.sync_accounts(vec![id]).await;
                return;
            }
            BackendCommand::SyncSent {
                account_ids,
                notice,
            } => {
                self.sync_sent_accounts(account_ids, notice).await;
                return;
            }
            BackendCommand::RenameAccount { account_id, name } => {
                self.rename_account(&account_id, name)
            }
            BackendCommand::SaveCommitment(commitment) => self.save_commitment(&commitment),
            BackendCommand::SaveProject(project) => self.save_project(&project),
            BackendCommand::SaveAvailabilitySettings(settings) => {
                let result = self
                    .store
                    .save_availability_settings(&settings)
                    .map(|_| OfferTimesOutcome::Settings)
                    .map_err(|error| error.to_string());
                self.sink.emit(BackendEvent::OfferTimesFinished {
                    action: OfferTimesAction::SaveSettings,
                    result,
                });
                Ok(())
            }
            BackendCommand::CheckOfferTimes(input) => {
                let existing = self
                    .store
                    .list_calendar_offers()
                    .ok()
                    .is_some_and(|offers| offers.iter().any(|offer| offer.id == input.id));
                let result = if existing {
                    self.store
                        .check_calendar_offer_with_google_busy(&input, &[])
                        .map(OfferTimesOutcome::Check)
                        .map_err(|error| error.to_string())
                } else {
                    match self.offer_check_window(&input) {
                        Ok((from, to, buffer)) => {
                            match self
                                .offer_google_busy(&input.google, &from, &to, buffer)
                                .await
                            {
                                Ok(busy) => self
                                    .store
                                    .check_calendar_offer_with_google_busy(&input, &busy)
                                    .map(OfferTimesOutcome::Check)
                                    .map_err(|error| error.to_string()),
                                Err(error) => Err(error),
                            }
                        }
                        Err(error) => Err(error),
                    }
                };
                self.sink.emit(BackendEvent::OfferTimesFinished {
                    action: OfferTimesAction::Check,
                    result,
                });
                Ok(())
            }
            BackendCommand::PrepareOfferDraft {
                offer_id,
                source_mail_id,
                fingerprint,
                selected,
            } => {
                let result = self
                    .store
                    .prepare_offer_draft(&offer_id, &source_mail_id, &fingerprint, &selected)
                    .map(OfferTimesOutcome::Draft)
                    .map_err(|error| error.to_string());
                self.sink.emit(BackendEvent::OfferTimesFinished {
                    action: OfferTimesAction::PrepareDraft,
                    result,
                });
                Ok(())
            }
            BackendCommand::BookOffer {
                offer_id,
                source_mail_id,
                fingerprint,
                slot,
            } => {
                let offer: Option<emc2_core::CalendarOffer> = self
                    .store
                    .list_calendar_offers()
                    .ok()
                    .and_then(|offers| offers.into_iter().find(|offer| offer.id == offer_id));
                let result = match offer {
                    Some(offer) => match self
                        .offer_google_busy(
                            &offer.google,
                            &offer.from,
                            &offer.to,
                            offer.settings.buffer_minutes,
                        )
                        .await
                    {
                        Ok(busy) => self
                            .store
                            .book_calendar_offer_with_google_busy(
                                &offer_id,
                                &source_mail_id,
                                &fingerprint,
                                slot,
                                &busy,
                            )
                            .map(OfferTimesOutcome::Booking)
                            .map_err(|error| error.to_string()),
                        Err(error) => Err(error),
                    },
                    None => Err("Saved offer unavailable.".into()),
                };
                self.sink.emit(BackendEvent::OfferTimesFinished {
                    action: OfferTimesAction::Book,
                    result,
                });
                Ok(())
            }
            BackendCommand::SaveCalendarEvent(event) => self.save_calendar_event(&event),
            BackendCommand::DeleteCalendarEvent { event_id, revision } => self
                .store
                .delete_calendar_event(&event_id, revision)
                .map_err(BackendError::from),
            BackendCommand::PrepareEventInvitation {
                event_id,
                revision,
                method,
            } => {
                let result = self
                    .store
                    .prepare_event_invitation(&event_id, revision, method)
                    .map_err(|error| error.to_string());
                self.sink
                    .emit(BackendEvent::EventInvitationFinished(result));
                Ok(())
            }
            BackendCommand::PrepareInvitationReply {
                mail_id,
                fingerprint,
                response,
                review_token,
            } => {
                let result = self
                    .store
                    .prepare_invitation_reply(
                        &mail_id,
                        &fingerprint,
                        response,
                        review_token.as_deref(),
                    )
                    .map_err(|error| error.to_string());
                self.sink
                    .emit(BackendEvent::InvitationReplyFinished(result));
                Ok(())
            }
            BackendCommand::ApplyCalendarMessage {
                mail_id,
                fingerprint,
                review_token,
            } => {
                let result = self
                    .store
                    .apply_calendar_message(&mail_id, &fingerprint, review_token.as_deref())
                    .map_err(|error| error.to_string());
                self.sink.emit(BackendEvent::CalendarMessageApplied(result));
                Ok(())
            }
            BackendCommand::ApplyContactImport {
                content,
                format,
                account_id,
                update_names,
                revision,
            } => {
                let outcome = self.store.apply_contact_import(
                    &content,
                    format,
                    &account_id,
                    update_names,
                    &revision,
                );
                let (result, refreshed) = match outcome {
                    Ok(preview) => (Ok(preview), None),
                    Err(error) => {
                        let message = error.to_string();
                        let refreshed = if message.contains("Contacts changed since") {
                            self.store.list_contacts().ok().and_then(|existing| {
                                emc2_core::preview_contact_import(
                                    &content,
                                    format,
                                    &account_id,
                                    &existing,
                                    false,
                                )
                                .ok()
                            })
                        } else {
                            None
                        };
                        (Err(message), refreshed)
                    }
                };
                self.sink
                    .emit(BackendEvent::ContactImportFinished { result, refreshed });
                Ok(())
            }
            BackendCommand::CreateContact {
                account_id,
                name,
                email,
            } => self
                .store
                .create_contact(&account_id, name, email)
                .map(|_| ())
                .map_err(BackendError::from),
            BackendCommand::SaveContact(contact) => self
                .store
                .save_contact(&contact)
                .map(|_| ())
                .map_err(BackendError::from),
            BackendCommand::DeleteContact(id) => self
                .store
                .delete_contact(&id)
                .map(|_| ())
                .map_err(BackendError::from),
            BackendCommand::DeleteRecentRecipient(id) => self
                .store
                .delete_recent_recipient(&id)
                .map(|_| ())
                .map_err(BackendError::from),
            BackendCommand::SaveComposePreferences(preferences) => self
                .store
                .save_compose_preferences(&preferences)
                .map_err(BackendError::from),
            BackendCommand::SaveConnectionSettings {
                client_id,
                client_secret,
                provider,
                api_key,
            } => self.save_connection_settings(client_id, client_secret, provider, api_key),
            BackendCommand::SaveInboxAutopilotSettings(settings) => {
                if settings.validate().is_err() {
                    Err(BackendError(
                        "Choose at least one low-value Inbox category, without duplicates.".into(),
                    ))
                } else {
                    self.store
                        .save_inbox_autopilot_settings(&settings)
                        .map_err(BackendError::from)
                }
            }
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
            BackendCommand::SaveAiSortSettings {
                enabled,
                provider,
                api_key,
            } => self.save_ai_sort_settings(enabled, provider, api_key),
            BackendCommand::ClearAiSortKey => self.clear_ai_sort_key(),
            BackendCommand::TestAiSortSettings { provider, api_key } => {
                self.test_ai_sort_settings(provider, api_key).await;
                return;
            }
            BackendCommand::ExportBackup { passphrase, path } => {
                self.export_backup(&passphrase, &path)
            }
            BackendCommand::PreviewBackup { passphrase, path } => {
                self.preview_backup(&passphrase, &path)
            }
            BackendCommand::ImportBackup {
                passphrase,
                path,
                token,
                expected_sha256,
            } => self.import_backup(&passphrase, &path, &token, &expected_sha256),
            BackendCommand::RegenerateMcpToken => {
                self.regenerate_mcp_token().await;
                return;
            }
            BackendCommand::CopyMcpToken => self.copy_mcp_token(),
            BackendCommand::CopyOpenCodeConfig { id } => self.copy_open_code_config(&id),
            BackendCommand::SetupOpenCode {
                id,
                replace_confirmed,
            } => match self.setup_open_code(&id, replace_confirmed) {
                Err(error) => Err(error),
                Ok(result) => {
                    if result == emc2_core::OpenCodeSetupResult::Saved {
                        let mut settings =
                            self.store
                                .get_mcp_settings()
                                .unwrap_or(emc2_core::McpSettings {
                                    enabled: false,
                                    allow_sending: false,
                                    token: None,
                                    endpoint: None,
                                });
                        if !settings.enabled {
                            settings.enabled = true;
                            self.update_mcp(settings).await;
                        }
                    }
                    Ok(())
                }
            },
            BackendCommand::CreateAgentGrant {
                name,
                account_ids,
                tools,
            } => self.create_agent_grant(name, account_ids, tools),
            BackendCommand::UpdateAgentGrant {
                id,
                name,
                account_ids,
                tools,
            } => self.update_agent_grant(&id, name, account_ids, tools),
            BackendCommand::DeleteAgentGrant { id } => self.delete_agent_grant(&id),
            BackendCommand::RotateAgentGrantToken { id } => self.rotate_agent_grant_token(&id),
            BackendCommand::CreateSavedView { name, definition } => self
                .store
                .create_view(name, definition)
                .map(|_| ())
                .map_err(BackendError::from),
            BackendCommand::RenameSavedView { id, name, revision } => {
                match self.store.list_views().map_err(BackendError::from) {
                    Err(error) => Err(error),
                    Ok(views) => match views.into_iter().find(|view| view.id == id) {
                        Some(mut view) => {
                            view.name = name;
                            self.store
                                .save_view(&view, revision)
                                .map(|_| ())
                                .map_err(BackendError::from)
                        }
                        None => Err(BackendError(
                            "This saved view no longer exists. Reopen Commands to refresh.".into(),
                        )),
                    },
                }
            }
            BackendCommand::DeleteSavedView { id, revision } => self
                .store
                .delete_view(&id, revision)
                .map_err(BackendError::from),
            BackendCommand::CheckForUpdates => {
                self.sink.emit(BackendEvent::UpdateCheckFinished(
                    emc2_core::updates::UpdateCheckStatus::Checking,
                ));
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    sink.emit(BackendEvent::UpdateCheckFinished(check_updates().await));
                });
                return;
            }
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
            BackendCommand::LoadAttachmentPreview {
                mail_id,
                attachment_id,
                key,
            } => {
                self.load_attachment_preview(mail_id, attachment_id, key);
                return;
            }
            BackendCommand::ImportNotificationSound { path } => {
                self.import_notification_sound(&path)
            }
            BackendCommand::RemoveNotificationSound => self.remove_notification_sound(false),
            BackendCommand::ResetNotificationSound => self.remove_notification_sound(true),
            BackendCommand::LoadLogo { domain } => {
                self.load_logo(domain);
                return;
            }
            BackendCommand::SyncLogos => {
                self.sync_logos();
                return;
            }
        };
        self.last_command_failed = result.is_err();
        if let Err(error) = result {
            self.sink.error(error);
        }
        // Canonical snapshots are the correction mechanism for optimistic UI
        // state, including after a provider action is refused or fails.
        self.publish_snapshot();
    }

    fn offer_check_window(
        &self,
        input: &emc2_core::OfferCheckInput,
    ) -> Result<(String, String, u32), String> {
        let settings = self
            .store
            .availability_settings()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "Save your availability settings first.".to_string())?;
        let first = chrono::NaiveDate::parse_from_str(&input.first_day, "%Y-%m-%d")
            .map_err(|_| "Choose valid calendar dates.".to_string())?;
        let last = chrono::NaiveDate::parse_from_str(&input.last_day, "%Y-%m-%d")
            .map_err(|_| "Choose valid calendar dates.".to_string())?;
        let end_day = last
            .checked_add_signed(chrono::Duration::days(1))
            .ok_or_else(|| "Choose valid calendar dates.".to_string())?
            .format("%Y-%m-%d")
            .to_string();
        let format = |ms| {
            chrono::DateTime::from_timestamp_millis(ms)
                .ok_or_else(|| "Choose valid calendar dates.".to_string())
                .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        };
        let days = (last - first).num_days() + 1;
        if !(1..=31).contains(&days) {
            return Err("Choose at most 31 local dates.".into());
        }
        emc2_core::validate_availability_settings(&settings)?;
        Ok((
            format(emc2_core::zoned_day_start_ms(
                &input.first_day,
                &settings.time_zone,
            )?)?,
            format(emc2_core::zoned_day_start_ms(
                &end_day,
                &settings.time_zone,
            )?)?,
            settings.buffer_minutes,
        ))
    }

    async fn offer_google_busy(
        &self,
        selections: &[emc2_core::BusySelection],
        from: &str,
        to: &str,
        buffer_minutes: u32,
    ) -> Result<Vec<emc2_core::BusyPeriod>, String> {
        if selections.is_empty() {
            return Ok(vec![]);
        }
        let total = selections
            .iter()
            .map(|item| item.calendar_ids.len())
            .sum::<usize>();
        if selections.len() > 10
            || total > 50
            || selections.iter().any(|item| {
                item.calendar_ids.is_empty()
                    || item.calendar_ids.len() > 20
                    || item
                        .calendar_ids
                        .iter()
                        .collect::<std::collections::HashSet<_>>()
                        .len()
                        != item.calendar_ids.len()
            })
            || selections
                .iter()
                .map(|item| &item.account_id)
                .collect::<std::collections::HashSet<_>>()
                .len()
                != selections.len()
        {
            return Err(
                "Invalid availability request. Check settings, dates and busy-data limits.".into(),
            );
        }
        let config = self.store.get_config().map_err(|error| error.to_string())?;
        let oauth = GoogleOAuthConfig::from_config(&config)
            .or_else(GoogleOAuthConfig::from_env)
            .ok_or_else(|| "Google connection is not configured.".to_string())?;
        let client = emc2_mail::google_calendar::GoogleCalendarClient::new(oauth);
        let accounts = self
            .store
            .list_accounts()
            .map_err(|error| error.to_string())?;
        let connections: Vec<emc2_core::GoogleCalendarConnection> = self
            .store
            .list_records("googleCalendar")
            .map_err(|error| error.to_string())?;
        let mut periods = Vec::new();
        for selection in selections {
            let account = accounts
                .iter()
                .find(|account| account.account.id == selection.account_id)
                .cloned()
                .ok_or_else(|| {
                    "An included Google calendar needs consent or is unavailable. No free times were confirmed. Reconnect explicitly in Calendar, or choose local-only mode.".to_string()
                })?;
            if account.account.provider != emc2_core::Provider::Gmail {
                return Err("An included Google calendar needs consent or is unavailable. No free times were confirmed. Reconnect explicitly in Calendar, or choose local-only mode.".into());
            }
            let connection = connections
                .iter()
                .find(|connection| connection.account_id == selection.account_id)
                .cloned()
                .ok_or_else(|| {
                    "An included Google calendar needs consent or is unavailable. No free times were confirmed. Reconnect explicitly in Calendar, or choose local-only mode.".to_string()
                })?;
            let before = (
                account.credentials.refresh_token.clone(),
                connection.generation.clone(),
            );
            let mut values = client
                .free_busy(
                    &account,
                    &connection,
                    &selection.calendar_ids,
                    from,
                    to,
                    buffer_minutes,
                )
                .await
                .map_err(|error| error.to_string())?;
            let after_account = self
                .store
                .get_account(&selection.account_id)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| {
                    "Google account identity changed. No free times were confirmed.".to_string()
                })?;
            let after_connections: Vec<emc2_core::GoogleCalendarConnection> = self
                .store
                .list_records("googleCalendar")
                .map_err(|error| error.to_string())?;
            let unchanged = after_account.account.email == account.account.email
                && after_account.credentials.refresh_token == before.0
                && after_connections
                    .iter()
                    .find(|item| item.account_id == selection.account_id)
                    .is_some_and(|item| item.generation == before.1);
            if !unchanged {
                return Err(
                    "Google account identity changed. No free times were confirmed.".into(),
                );
            }
            periods.append(&mut values);
        }
        Ok(periods)
    }

    fn start_conversation_expansion(
        &mut self,
        mail_id: String,
        account_id: String,
    ) -> Result<(), BackendError> {
        if self.conversation_expansions.contains(&mail_id) {
            return Ok(());
        }
        let source = match self.store.get_mail(&mail_id) {
            Ok(Some(mail)) if mail.account_id == account_id => mail,
            _ => {
                self.sink.emit(BackendEvent::ConversationExpansionFinished {
                    mail_id,
                    account_id,
                    result: Err(CONVERSATION_REFRESH_ERROR.into()),
                });
                return Ok(());
            }
        };
        let valid = source
            .thread_id
            .as_deref()
            .is_some_and(|thread| !thread.is_empty())
            && self
                .store
                .get_account(&account_id)
                .ok()
                .flatten()
                .is_some_and(|account| account.account.provider == emc2_core::Provider::Gmail);
        if !valid {
            self.sink.emit(BackendEvent::ConversationExpansionFinished {
                mail_id,
                account_id,
                result: Err(CONVERSATION_REFRESH_ERROR.into()),
            });
            return Ok(());
        }
        self.conversation_expansions.insert(mail_id.clone());
        let store = Arc::clone(&self.store);
        let service = Arc::clone(&self.service);
        let snapshots = Arc::clone(&self.snapshots);
        let sink = self.sink.clone();
        let commands = self.commands.clone();
        let event_mail_id = mail_id.clone();
        let event_account_id = account_id.clone();
        tokio::spawn(async move {
            let result =
                BackendWorker::expand_conversation(store.clone(), service, mail_id.clone())
                    .await
                    .map_err(|_| CONVERSATION_REFRESH_ERROR.to_string());
            publish_state_snapshot(&store, &snapshots);
            let _ = commands.send(BackendCommand::ConversationExpansionTaskSettled {
                mail_id: mail_id.clone(),
            });
            sink.emit(BackendEvent::ConversationExpansionFinished {
                mail_id: event_mail_id,
                account_id: event_account_id,
                result,
            });
        });
        Ok(())
    }

    async fn expand_conversation(
        store: Arc<MailStore>,
        service: Arc<MailService>,
        mail_id: String,
    ) -> Result<(), BackendError> {
        let source = store
            .get_mail(&mail_id)
            .map_err(BackendError::from)?
            .ok_or_else(|| BackendError("Message not found.".into()))?;
        let account = store
            .get_account(&source.account_id)
            .map_err(BackendError::from)?
            .ok_or_else(|| BackendError("Account not found.".into()))?;
        if account.account.provider != emc2_core::Provider::Gmail {
            return Err(BackendError(
                "Remote conversation expansion requires Gmail.".into(),
            ));
        }
        let thread_id = source
            .thread_id
            .clone()
            .filter(|thread| !thread.is_empty())
            .ok_or_else(|| BackendError("Conversation identity is unavailable.".into()))?;
        let unchanged_before = store
            .get_account(&account.account.id)
            .map_err(BackendError::from)?
            .is_some_and(|current| same_account_identity(&current, &account));
        if !unchanged_before {
            return Err(BackendError(
                "Account changed during conversation expansion.".into(),
            ));
        }
        let messages = service
            .transport()
            .fetch_thread(&account, &thread_id)
            .await
            .map_err(BackendError::new)?;
        let unchanged = store
            .list_accounts()
            .map_err(BackendError::from)?
            .into_iter()
            .any(|current| same_account_identity(&current, &account));
        if !unchanged {
            return Err(BackendError(
                "Account changed during conversation expansion.".into(),
            ));
        }
        for mut incoming in messages {
            let existing = store.get_mail(&incoming.id).map_err(BackendError::from)?;
            incoming.archived = existing
                .as_ref()
                .map(|mail| mail.archived)
                .unwrap_or_else(|| {
                    !incoming
                        .label_ids
                        .as_deref()
                        .unwrap_or(&[])
                        .iter()
                        .any(|label| label == "INBOX")
                });
            store
                .upsert_synced_mail(&incoming)
                .map_err(BackendError::new)?;
        }
        Ok(())
    }

    fn start_provider_search(
        &mut self,
        account_id: String,
        query: String,
        run_id: u64,
    ) -> Result<(), BackendError> {
        let plan = emc2_core::provider_search_plan(&query).map_err(BackendError::new)?;
        let account = self
            .store
            .list_accounts()
            .map_err(BackendError::from)?
            .into_iter()
            .find(|account| account.account.id == account_id)
            .ok_or_else(|| BackendError::new("Choose an account to search older mail."))?;
        if let Some((_, cancel)) = self.provider_search_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.provider_search_cancel = Some((run_id, Arc::clone(&cancel)));
        let key = format!(
            "{account_id}
{query}"
        );
        let store = Arc::clone(&self.store);
        let service = Arc::clone(&self.service);
        let snapshots = Arc::clone(&self.snapshots);
        let sink = self.sink.clone();
        let commands = self.commands.clone();
        tokio::spawn(async move {
            let key_for_task = key.clone();
            let cancel_for_task = Arc::clone(&cancel);
            let result = BackendWorker::run_provider_search(
                store.clone(),
                service,
                account,
                plan,
                cancel_for_task,
            )
            .await;
            let cancelled = cancel.load(Ordering::Relaxed)
                || result
                    .as_ref()
                    .err()
                    .is_some_and(|error| error.to_string() == "cancelled");
            publish_state_snapshot(&store, &snapshots);
            let _ = commands.send(BackendCommand::ProviderSearchTaskSettled { run_id });
            sink.emit(BackendEvent::ProviderSearchFinished {
                key: key_for_task,
                run_id,
                cancelled,
                result: result.map_err(|error| error.to_string()),
            });
        });
        Ok(())
    }

    async fn run_provider_search(
        store: Arc<MailStore>,
        service: Arc<MailService>,
        account: StoredAccount,
        plan: emc2_core::ProviderSearchPlan,
        cancel: Arc<AtomicBool>,
    ) -> Result<ProviderSearchResult, BackendError> {
        let cached = store.list_mails().map_err(BackendError::from)?;
        let ids: HashSet<String> = cached
            .iter()
            .filter(|mail| mail.account_id == account.account.id)
            .map(|mail| mail.id.clone())
            .collect();
        let message_ids: HashSet<String> = cached
            .iter()
            .filter(|mail| mail.account_id == account.account.id)
            .filter_map(|mail| mail.message_id.clone())
            .collect();
        let known: emc2_mail::provider::ProviderSearchKnown = Arc::new(move |id, message_id| {
            ids.contains(id) || message_id.is_some_and(|value| message_ids.contains(value))
        });
        let fetched = service
            .transport()
            .search_provider(
                &account,
                plan,
                emc2_core::PROVIDER_SEARCH_LIMIT,
                known,
                Arc::clone(&cancel),
            )
            .await
            .map_err(BackendError::new)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(BackendError::new("cancelled"));
        }
        let unchanged = store
            .list_accounts()
            .map_err(BackendError::from)?
            .into_iter()
            .any(|current| current == account);
        if !unchanged {
            return Err(BackendError::new(
                "Account changed during search. Nothing was imported.",
            ));
        }
        let rules = store.list_rules().map_err(BackendError::from)?;
        let mut imported = 0usize;
        for mut mail in fetched.messages {
            if store
                .get_mail(&mail.id)
                .map_err(BackendError::from)?
                .is_some()
            {
                continue;
            }
            mail.archived = !mail
                .label_ids
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|label| label == "INBOX");
            mail.snoozed_until = None;
            let decision = sort_mail_local(&mail, &rules);
            apply_sort_decision(&mut mail, &decision);
            store.upsert_synced_mail(&mail).map_err(BackendError::new)?;
            imported += 1;
        }
        Ok(ProviderSearchResult {
            account_id: account.account.id.clone(),
            source: if account.account.provider == emc2_core::Provider::Gmail {
                ProviderSearchSource::Gmail
            } else {
                ProviderSearchSource::Imap
            },
            limit: emc2_core::PROVIDER_SEARCH_LIMIT,
            examined: fetched.examined,
            imported,
            complete: fetched.complete,
            mailboxes: fetched.mailboxes,
            narrowed: fetched.narrowed,
        })
    }

    fn start_attachment_download(
        &mut self,
        mail_id: String,
        attachment_id: String,
        save_path: Option<PathBuf>,
    ) -> Result<(), BackendError> {
        let key = format!("{mail_id}:{attachment_id}");
        if self.attachment_downloads.contains_key(&key) {
            return Ok(());
        }
        let (cancel, cancelled) = watch::channel(false);
        self.attachment_downloads.insert(key.clone(), cancel);
        let store = Arc::clone(&self.store);
        let service = Arc::clone(&self.service);
        let snapshots = Arc::clone(&self.snapshots);
        let sink = self.sink.clone();
        let commands = self.commands.clone();
        tokio::spawn(async move {
            let task_store = Arc::clone(&store);
            let task_service = Arc::clone(&service);
            let task_mail_id = mail_id.clone();
            let task_attachment_id = attachment_id.clone();
            let provider_cancel = Arc::new(AtomicBool::new(false));
            let watcher_cancel = Arc::clone(&provider_cancel);
            let watcher_done = Arc::new(AtomicBool::new(false));
            let watcher_finished = Arc::clone(&watcher_done);
            thread::spawn(move || {
                while !watcher_finished.load(Ordering::SeqCst) {
                    if *cancelled.borrow() {
                        watcher_cancel.store(true, Ordering::SeqCst);
                        break;
                    }
                    thread::sleep(Duration::from_millis(1));
                }
            });
            let result = BackendWorker::retrieve_attachment(
                &task_store,
                &task_service,
                &task_mail_id,
                &task_attachment_id,
                save_path.as_deref(),
                provider_cancel.clone(),
            )
            .await;
            watcher_done.store(true, Ordering::SeqCst);
            let was_cancelled = provider_cancel.load(Ordering::SeqCst);
            let error = result.err().map(|error| error.to_string());
            publish_state_snapshot(&store, &snapshots);
            let _ =
                commands.send(BackendCommand::AttachmentDownloadTaskSettled { key: key.clone() });
            sink.emit(BackendEvent::AttachmentDownloadFinished {
                key,
                cancelled: was_cancelled,
                error,
            });
        });
        Ok(())
    }

    async fn retrieve_attachment(
        store: &Arc<MailStore>,
        service: &Arc<MailService>,
        mail_id: &str,
        attachment_id: &str,
        save_path: Option<&std::path::Path>,
        cancel: Arc<AtomicBool>,
    ) -> Result<(), BackendError> {
        const ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
        let before = store
            .get_mail(mail_id)?
            .ok_or_else(|| BackendError("This email is unavailable.".into()))?;
        let file = before
            .attachments
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .find(|file| file.id == attachment_id)
            .cloned()
            .ok_or_else(|| {
                BackendError(
                    "Attachment metadata unavailable. The message may not have been parsed.".into(),
                )
            })?;
        if file.unavailable != Some(true) {
            return Ok(());
        }
        let account = store
            .get_account(&before.account_id)?
            .ok_or_else(|| BackendError("Account not found.".into()))?;
        if cancel.load(Ordering::SeqCst) {
            return Err(BackendError(MailError::Cancelled.to_string()));
        }
        let mut stream = service
            .transport()
            .retrieve_attachment_stream(&account, &before, &file, cancel.clone())
            .await
            .map_err(|error| BackendError(error.to_string()))?;
        let upload_id = store.begin_upload(
            &account.account.id,
            &file.filename,
            &file.content_type,
            ATTACHMENT_BYTES,
        )?;
        let write_result = async {
            let mut size = 0u64;
            let mut seq = 0u64;
            let mut digest = file.source_index.map(|index| {
                let mut digest = Sha256::new();
                digest.update(
                    format!("{}:{}:{index}:", account.account.id, before.remote_id).as_bytes(),
                );
                digest
            });
            loop {
                if cancel.load(Ordering::SeqCst) {
                    return Err(BackendError(MailError::Cancelled.to_string()));
                }
                let next = tokio::select! {
                    next = stream.next() => next,
                    _ = async {
                        loop {
                            if cancel.load(Ordering::SeqCst) {
                                break;
                            }
                            tokio::time::sleep(Duration::from_millis(1)).await;
                        }
                    } => {
                        return Err(BackendError(MailError::Cancelled.to_string()));
                    }
                };
                let Some(chunk) = next else { break };
                let chunk = chunk.map_err(|error| BackendError(error.to_string()))?;
                size += chunk.len() as u64;
                if size > ATTACHMENT_BYTES {
                    return Err(BackendError(
                        "Download supports attachments up to 25 MiB.".into(),
                    ));
                }
                if let Some(digest) = &mut digest {
                    digest.update(&chunk);
                }
                for piece in chunk.chunks(emc2_store::ATTACHMENT_CHUNK_BYTES) {
                    store.append_upload(&upload_id, seq, piece)?;
                    seq += 1;
                }
            }
            if cancel.load(Ordering::SeqCst) {
                return Err(BackendError(MailError::Cancelled.to_string()));
            }
            if file.size_is_estimate != Some(true) && size != file.size {
                return Err(BackendError("Attachment size changed.".into()));
            }
            if let Some(digest) = digest
                && format!("{:x}", digest.finalize()) != file.id
            {
                return Err(BackendError("Attachment identity changed.".into()));
            }
            store.finish_upload(&upload_id, size)?;
            Ok::<(), BackendError>(())
        }
        .await;
        if let Err(error) = write_result {
            let _ = store.erase_upload(&upload_id);
            return Err(error);
        }
        let finish = || -> Result<(), BackendError> {
            let current = store
                .get_mail(mail_id)?
                .ok_or_else(|| BackendError("This email is unavailable.".into()))?;
            let current_file = current
                .attachments
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .find(|candidate| candidate.id == attachment_id);
            let current_account = store.get_account(&account.account.id)?;
            if current.account_id != before.account_id
                || current.remote_id != before.remote_id
                || current.message_id != before.message_id
                || current.mailbox != before.mailbox
                || current_file != Some(&file)
                || current_account.as_ref() != Some(&account)
            {
                return Err(BackendError(
                    "Account or attachment identity changed. Download was not cached.".into(),
                ));
            }
            store.rebind_downloaded_attachment(mail_id, attachment_id, &upload_id)?;
            Ok(())
        };
        if let Err(error) = finish() {
            let _ = store.erase_upload(&upload_id);
            return Err(error);
        }
        if let Some(path) = save_path {
            Self::save_attachment_bytes(store, mail_id, attachment_id, path)?;
        }
        Ok(())
    }

    fn stored_attachment_bytes_for(
        store: &Arc<MailStore>,
        mail_id: &str,
        file: &emc2_core::MailAttachment,
    ) -> Result<Vec<u8>, BackendError> {
        let bytes = if let Some(upload_id) = &file.upload_id {
            store.upload_bytes(upload_id)?
        } else {
            store
                .get_attachment_bytes(mail_id, &file.id)?
                .ok_or_else(|| BackendError("Attachment bytes are unavailable.".into()))?
        };
        if bytes.len() as u64 != file.size && file.size_is_estimate != Some(true) {
            return Err(BackendError("Attachment bytes are incomplete.".into()));
        }
        Ok(bytes)
    }

    fn stored_attachment_bytes(
        &self,
        mail_id: &str,
        file: &emc2_core::MailAttachment,
    ) -> Result<Vec<u8>, BackendError> {
        Self::stored_attachment_bytes_for(&self.store, mail_id, file)
    }

    fn load_attachment_preview(&self, mail_id: String, attachment_id: String, key: String) {
        let result = (|| {
            let mail = self
                .store
                .get_mail(&mail_id)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "This email is unavailable.".to_string())?;
            let file = mail
                .attachments
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .find(|file| file.id == attachment_id)
                .ok_or_else(|| "Attachment not found.".to_string())?;
            let image_type = matches!(
                file.content_type.to_ascii_lowercase().as_str(),
                "image/png"
                    | "image/jpeg"
                    | "image/gif"
                    | "image/webp"
                    | "image/bmp"
                    | "image/avif"
            );
            if !image_type || file.size > 524_288 || file.unavailable == Some(true) {
                return Err("Image preview is unavailable. Download the file to open it.".into());
            }
            self.stored_attachment_bytes(&mail_id, file)
                .map(Arc::<[u8]>::from)
                .map_err(|error| error.to_string())
        })();
        self.sink
            .emit(BackendEvent::RemoteImageLoaded { src: key, result });
    }

    fn save_attachment_bytes(
        store: &Arc<MailStore>,
        mail_id: &str,
        attachment_id: &str,
        path: &std::path::Path,
    ) -> Result<(), BackendError> {
        let mail = store
            .get_mail(mail_id)?
            .ok_or_else(|| BackendError("This email is unavailable.".into()))?;
        let file = mail
            .attachments
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .find(|file| file.id == attachment_id)
            .ok_or_else(|| BackendError("Attachment not found.".into()))?;
        if file.unavailable == Some(true) {
            return Err(BackendError(
                "Attachment must be retrieved before download.".into(),
            ));
        }
        let bytes = Self::stored_attachment_bytes_for(store, mail_id, file)?;
        crate::downloads::write_unique(path, &bytes)?;
        Ok(())
    }

    fn save_attachment(
        &self,
        mail_id: &str,
        attachment_id: &str,
        path: &std::path::Path,
    ) -> Result<(), BackendError> {
        Self::save_attachment_bytes(&self.store, mail_id, attachment_id, path)
    }

    async fn save_mail_provider_backed_with_flag(
        &self,
        requested: Mail,
        provider_attempted: &mut bool,
    ) -> Result<(), BackendError> {
        let Some(before) = self.store.get_mail(&requested.id)? else {
            // A command for unknown local mail cannot be a provider mutation.
            // Keep it cache-local rather than inventing provider state.
            return self.store.save_mail(&requested).map_err(BackendError::from);
        };
        if before.account_id != requested.account_id {
            return Err(BackendError("Message account changed.".into()));
        }
        let unread_changed = before.unread != requested.unread;
        let archive_changed = before.archived != requested.archived;
        let restore_inbox = before.archived && !requested.archived;
        let labels_changed = before.label_ids != requested.label_ids;
        if labels_changed && (unread_changed || archive_changed) {
            return Err(BackendError(
                "Change labels separately from read or archive actions.".into(),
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
        let mut provider_label_ids = None;
        if labels_changed {
            if account.account.provider != emc2_core::Provider::Gmail {
                return Err(BackendError(
                    "Labels are only supported for Gmail accounts.".into(),
                ));
            }
            let custom_ids: Vec<String> = self
                .store
                .list_labels()?
                .into_iter()
                .filter(|label| {
                    label.account_id == account.account.id
                        && label.label_type == emc2_core::GmailLabelType::User
                })
                .map(|label| label.id)
                .collect();
            let requested_ids: Vec<String> = requested.label_ids.clone().unwrap_or_default();
            if requested_ids
                .iter()
                .any(|label_id| !custom_ids.contains(label_id))
            {
                return Err(BackendError(
                    "Choose custom labels from this Gmail account. Sync if a label is missing."
                        .into(),
                ));
            }
            let mut deduped = requested_ids;
            deduped.sort();
            deduped.dedup();
            *provider_attempted = true;
            provider_label_ids = Some(
                self.service
                    .transport()
                    .update_labels_remote(&account, &before, &deduped, &custom_ids)
                    .await?,
            );
        }
        // The worker queue serializes UI commands, and SerializingTransport
        // extends the same ordering to MCP users of this MailService.
        if unread_changed {
            *provider_attempted = true;
            self.service
                .transport()
                .set_unread_remote(&account, &before, requested.unread)
                .await?;
        }
        let move_identity = if archive_changed {
            *provider_attempted = true;
            if restore_inbox {
                Some(
                    self.service
                        .transport()
                        .restore_remote(&account, &before)
                        .await?,
                )
            } else {
                Some(
                    self.service
                        .transport()
                        .archive_remote(&account, &before)
                        .await?,
                )
            }
        } else {
            None
        };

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
            updated.archived = !restore_inbox;
            if restore_inbox {
                updated.mailbox = None;
                let mut labels = updated.label_ids.unwrap_or_default();
                if !labels.iter().any(|label| label == "INBOX") {
                    labels.push("INBOX".into());
                    labels.sort();
                }
                updated.label_ids = Some(labels);
            } else if let Some(labels) = updated.label_ids.as_mut() {
                labels.retain(|label| label != "INBOX");
            }
        }
        if let Some(identity) = move_identity {
            if let Some(remote_id) = identity.remote_id {
                updated.remote_id = remote_id;
            }
            if restore_inbox {
                updated.mailbox = None;
                if let Some(labels) = updated.label_ids.as_mut()
                    && !labels.iter().any(|label| label == "INBOX")
                {
                    labels.push("INBOX".into());
                }
            } else if let Some(mailbox) = identity.mailbox {
                updated.mailbox = Some(mailbox);
            }
        }
        if let Some(label_ids) = provider_label_ids {
            updated.unread = label_ids.iter().any(|label| label == "UNREAD");
            updated.archived = !label_ids.iter().any(|label| label == "INBOX");
            updated.label_ids = Some(label_ids);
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

    fn save_connection_settings(
        &self,
        client_id: Option<String>,
        client_secret: Option<String>,
        provider: String,
        api_key: Option<String>,
    ) -> Result<(), BackendError> {
        let mut values = self.store.get_config()?;
        if let Some(client_id) = client_id {
            let client_id =
                clean_google_oauth_input(&client_id, "client ID").map_err(BackendError)?;
            values.insert(GOOGLE_CLIENT_ID_KEY.into(), client_id);
        }
        if let Some(client_secret) = client_secret {
            let client_secret =
                clean_google_oauth_input(&client_secret, "client secret").map_err(BackendError)?;
            values.insert(GOOGLE_CLIENT_SECRET_KEY.into(), client_secret);
        }

        let ai_config = connection_ai_config(&values, &provider, api_key)?;
        values.insert("ai_sort_config".into(), encode_ai_sort_config(&ai_config)?);

        self.store.save_config(&values)?;
        self.sink
            .emit(BackendEvent::AiSortStatusUpdated(ai_sort_status(
                &ai_config, false,
            )));
        Ok(())
    }

    fn load_logo(&self, domain: String) {
        if emc2_mail::logo_domain_for_address(&domain).as_deref() != Some(domain.as_str()) {
            self.sink.emit(BackendEvent::LogoLoaded {
                domain,
                result: Err("This sender domain cannot have a company logo.".into()),
            });
            return;
        }
        let sink = self.sink.clone();
        let permits = self.remote_image_permits.clone();
        let profile_dir = self.profile_dir.clone();
        tokio::spawn(async move {
            let result = match permits.acquire_owned().await {
                Ok(_permit) => match emc2_mail::resolve_logo(&profile_dir, &domain).await {
                    (emc2_mail::LogoStatus::Found, Some(image)) => {
                        Ok(Arc::<[u8]>::from(image.bytes))
                    }
                    (emc2_mail::LogoStatus::Missing, _) => {
                        Err("No company logo is available.".into())
                    }
                    _ => Err("Company logo could not be loaded.".into()),
                },
                Err(_) => Err("Company logo loader stopped.".into()),
            };
            sink.emit(BackendEvent::LogoLoaded { domain, result });
        });
    }

    fn sync_logos(&self) {
        let domains = self.store.list_mails().map_or_else(
            |_| Vec::new(),
            |mails| mails.into_iter().map(|mail| mail.address).collect(),
        );
        let sink = self.sink.clone();
        let profile_dir = self.profile_dir.clone();
        if self.logo_scan_active.swap(true, Ordering::SeqCst) {
            sink.notice(ToastKind::Warning, "A logo scan is already running.");
            return;
        }
        let active = self.logo_scan_active.clone();
        tokio::spawn(async move {
            let summary = emc2_mail::sync_logos(&profile_dir, &domains).await;
            active.store(false, Ordering::SeqCst);
            sink.emit(BackendEvent::LogoSyncFinished(summary));
        });
    }

    fn forward_attachment_source(
        &self,
        mail: &Mail,
        file: &emc2_core::MailAttachment,
    ) -> Option<ForwardAttachmentSource> {
        if file.unavailable.unwrap_or(false) || !valid_forward_metadata(file) {
            return None;
        }
        if let Some(upload_id) = &file.upload_id
            && let Ok(Some(upload)) = self.store.get_upload(upload_id)
            && upload.complete
            && upload.account_id == mail.account_id
            && upload.filename == file.filename
            && upload.content_type == file.content_type
            && upload.size == file.size
        {
            return Some(ForwardAttachmentSource::Stored {
                id: upload_id.clone(),
                filename: file.filename.clone(),
                content_type: file.content_type.clone(),
                size: file.size,
            });
        }
        let bytes = self
            .store
            .get_attachment_bytes_for_account(&mail.id, &file.id, &mail.account_id)
            .ok()
            .flatten()?;
        Some(ForwardAttachmentSource::Inline {
            filename: file.filename.clone(),
            content_type: file.content_type.clone(),
            content_base64: base64_encode(&bytes),
            size: bytes.len() as u64,
        })
    }

    fn prepare_forward(&mut self, mail_id: &str, account_id: &str, request_id: u64) {
        let result = (|| -> Result<Draft, BackendError> {
            let mail = self
                .store
                .get_mail(mail_id)?
                .ok_or_else(|| BackendError("Message not found.".into()))?;
            let content =
                forward_content_with(&mail, |file| self.forward_attachment_source(&mail, file))
                    .map_err(BackendError::new)?;
            self.store
                .create_draft(&mail.account_id, content)
                .map_err(BackendError::from)
        })();
        self.sink.emit(BackendEvent::ForwardFinished {
            mail_id: mail_id.into(),
            account_id: account_id.into(),
            request_id,
            result: result.map_err(|error| error.to_string()),
        });
    }

    fn canonical_draft_id(&self, account_id: &str, id: &str) -> String {
        self.legacy_draft_aliases
            .get(&(account_id.to_string(), id.to_string()))
            .cloned()
            .unwrap_or_else(|| id.to_string())
    }

    fn save_draft(&mut self, draft: Draft) -> Result<Draft, BackendError> {
        let content = draft.content();
        let canonical_id = self.canonical_draft_id(&draft.account_id, &draft.id);
        if let Some(current) = self.store.get_draft(&draft.account_id, &canonical_id)? {
            if current.revision == draft.revision && current.content() == content {
                return Ok(current);
            }
            let expected_revision = if draft.revision == 0 {
                return Err(BackendError("Draft revision is invalid.".into()));
            } else if canonical_id != draft.id && draft.revision == 1 && current.revision == 1 {
                // A canonical snapshot can replace the client-local id before the
                // composer learns the canonical id. That first reconciled edit is
                // still revision one locally, but it is an update of canonical
                // revision one rather than another create. Newer canonical
                // revisions deliberately fall through to the checked store write
                // and conflict instead of being overwritten.
                1
            } else {
                draft.revision - 1
            };
            return self
                .store
                .save_draft(&draft.account_id, &canonical_id, content, expected_revision)
                .map_err(BackendError::from);
        }
        if draft.revision != 1 {
            return Err(BackendError(
                "Draft not found. Refresh before saving.".into(),
            ));
        }
        let created = self.store.create_draft(&draft.account_id, content)?;
        if created.id != draft.id {
            self.legacy_draft_aliases.insert(
                (draft.account_id.clone(), draft.id.clone()),
                created.id.clone(),
            );
        }
        Ok(created)
    }

    fn save_draft_checked(
        &self,
        account_id: &str,
        draft_id: &str,
        content: DraftContent,
        expected_revision: u32,
    ) -> Result<Draft, BackendError> {
        let canonical_id = self.canonical_draft_id(account_id, draft_id);
        self.store
            .save_draft(account_id, &canonical_id, content, expected_revision)
            .map_err(BackendError::from)
    }

    fn emit_draft_save_finished(
        &self,
        client_draft_id: String,
        result: Result<Draft, BackendError>,
    ) {
        self.sink.emit(BackendEvent::DraftSaveFinished {
            client_draft_id,
            result: result.map_err(|error| error.to_string()),
        });
    }

    fn delete_draft(&mut self, id: &str) -> Result<(), BackendError> {
        let canonical_id = self
            .legacy_draft_aliases
            .iter()
            .find_map(|((_account, client), canonical)| {
                if client.as_str() == id || canonical.as_str() == id {
                    Some(canonical.clone())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| id.to_string());
        let current: Draft = self
            .store
            .get_record(KIND_DRAFT, &canonical_id)?
            .ok_or_else(|| BackendError("Draft not found.".into()))?;
        self.store
            .delete_draft(&current.account_id, &canonical_id, current.revision, false)?;
        self.legacy_draft_aliases
            .retain(|_, canonical| canonical.as_str() != canonical_id.as_str());
        Ok(())
    }

    fn delete_draft_checked(
        &mut self,
        account_id: &str,
        draft_id: &str,
        expected_revision: u32,
        confirm_unknown: bool,
    ) -> Result<(), BackendError> {
        let canonical_id = self.canonical_draft_id(account_id, draft_id);
        self.store.delete_draft(
            account_id,
            &canonical_id,
            expected_revision,
            confirm_unknown,
        )?;
        self.legacy_draft_aliases
            .retain(|_, canonical| canonical.as_str() != canonical_id.as_str());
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
        username: Option<String>,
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
                false,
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
                username: Some(
                    username
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .unwrap_or(email_trimmed)
                        .to_string(),
                ),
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
        calendar: bool,
    ) {
        let finish = |error: Option<String>| {
            self.sink
                .emit(BackendEvent::ConnectAccountFinished { error });
        };
        if self
            .gmail_oauth_flow
            .as_ref()
            .is_some_and(|flow| flow.state.active.load(Ordering::SeqCst))
        {
            finish(Some(
                "A Google sign-in is already in progress. Finish or cancel it before starting another.".into(),
            ));
            return;
        }
        let saved_config = match self.store.get_config() {
            Ok(config) => config,
            Err(error) => {
                finish(Some(format!(
                    "Unable to read encrypted connection settings: {error}"
                )));
                return;
            }
        };
        let (oauth_config, config_to_save) = match merge_google_oauth_config(saved_config, oauth) {
            Ok(result) => result,
            Err(error) => {
                finish(Some(error));
                return;
            }
        };
        let reconsent_target = email_hint.as_deref().and_then(|hint| {
            self.store
                .list_accounts()
                .ok()?
                .into_iter()
                .find(|account| {
                    account.account.provider == emc2_core::Provider::Gmail
                        && account.account.email.eq_ignore_ascii_case(hint)
                })
        });
        let reconsent_account_id = reconsent_target
            .as_ref()
            .map(|account| account.account.id.clone());
        let existing_refresh_token =
            reconsent_target.and_then(|account| account.credentials.refresh_token);
        let store = Arc::clone(&self.store);
        let service = Arc::clone(&self.service);
        let sink = self.sink.clone();
        let snapshots = Arc::clone(&self.snapshots);
        let connector = Arc::clone(&self.gmail_oauth);
        let flow_state = Arc::new(GmailOAuthFlowState::new());
        let completion_state = Arc::clone(&flow_state);
        let status_state = Arc::clone(&flow_state);
        let reset_state = Arc::clone(&flow_state);
        let task = tokio::spawn(async move {
            let _reset_active = GmailOAuthFlowActiveReset(reset_state);
            let result = complete_gmail_oauth(
                Arc::clone(&store),
                Arc::clone(&service),
                sink.clone(),
                Arc::clone(&snapshots),
                connector,
                email_hint,
                name,
                oauth_config,
                config_to_save,
                reconsent_account_id,
                existing_refresh_token,
                calendar,
                completion_state,
            )
            .await;
            match result {
                Ok(GmailOAuthCompletion::Cancelled) => {
                    status_state.active.store(false, Ordering::SeqCst);
                }
                Err(error) => {
                    status_state.active.store(false, Ordering::SeqCst);
                    sink.emit(BackendEvent::ConnectAccountFinished { error: Some(error) });
                }
                Ok(GmailOAuthCompletion::Connected { account_id }) => {
                    status_state.active.store(false, Ordering::SeqCst);
                    sink.emit(BackendEvent::ConnectAccountFinished { error: None });

                    sink.emit(BackendEvent::SyncStarted);
                    let result = service.sync_account(&account_id).await;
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
                }
            }
        });
        self.gmail_oauth_flow = Some(GmailOAuthFlow {
            state: flow_state,
            abort: task.abort_handle(),
        });
    }

    fn cancel_gmail_oauth(&mut self) {
        let Some(flow) = self.gmail_oauth_flow.take() else {
            return;
        };
        if !flow.state.active.swap(false, Ordering::SeqCst) {
            return;
        }
        flow.state.cancelled.store(true, Ordering::SeqCst);
        flow.abort.abort();
        self.sink.emit(BackendEvent::GmailOAuthCancelled);
    }

    fn canonical_outbox_id(&self, id: &str) -> String {
        self.legacy_outbox_aliases
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_string())
    }

    fn cancel_outbox(&self, id: &str) -> Result<Draft, BackendError> {
        let canonical_id = self.canonical_outbox_id(id);
        let restored = self.store.cancel_outbox_to_draft(&canonical_id)?;
        self.emit_outbox();
        Ok(restored)
    }

    fn emit_outbox_cancel_finished(
        &self,
        requested_outbox_id: String,
        result: Result<Draft, BackendError>,
    ) {
        self.sink.emit(BackendEvent::OutboxCancelFinished {
            outbox_id: self.canonical_outbox_id(&requested_outbox_id),
            requested_outbox_id,
            result: result.map_err(|error| error.to_string()),
        });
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

    fn google_invitation_source(
        &self,
        mail_id: &str,
        fingerprint: &str,
    ) -> Result<(StoredAccount, Mail, emc2_core::Invitation), BackendError> {
        let mail = self
            .store
            .get_mail(mail_id)?
            .ok_or_else(|| BackendError("Receiving account or source email unavailable.".into()))?;
        let account = self
            .store
            .get_account(&mail.account_id)?
            .ok_or_else(|| BackendError("Receiving account or source email unavailable.".into()))?;
        if mail.direction == Some(MailDirection::Sent) {
            return Err(BackendError(
                "Receiving account or source email unavailable.".into(),
            ));
        }
        if emc2_core::invitation_fingerprint(&mail) != fingerprint {
            return Err(BackendError(
                "Source email changed. Reopen it before responding.".into(),
            ));
        }
        let Some(emc2_core::MailInvitation::Ok { invitation: value }) = mail.invitation.clone()
        else {
            return Err(BackendError(
                "This calendar message is unsupported. No response was prepared.".into(),
            ));
        };
        let invitation: emc2_core::Invitation = serde_json::from_value(value)
            .map_err(|_| BackendError("This calendar message is unsupported.".into()))?;
        if invitation.organizer.to_lowercase() != mail.address.to_lowercase()
            || !invitation
                .attendees
                .iter()
                .any(|person| person.email.eq_ignore_ascii_case(&account.account.email))
        {
            return Err(BackendError(
                "This account is not an identified attendee or the organizer does not match the sender."
                    .into(),
            ));
        }
        Ok((account, mail, invitation))
    }

    fn google_source_current(
        &self,
        account: &StoredAccount,
        connection: &emc2_core::GoogleCalendarConnection,
        source: Option<(&str, &str)>,
    ) -> bool {
        let account_current = self
            .store
            .get_account(&account.account.id)
            .ok()
            .flatten()
            .is_some_and(|current| {
                current
                    .account
                    .email
                    .eq_ignore_ascii_case(&account.account.email)
                    && current.credentials.refresh_token == account.credentials.refresh_token
            });
        let generation_current = self
            .store
            .get_record::<emc2_core::GoogleCalendarConnection>(
                "googleCalendar",
                &account.account.id,
            )
            .ok()
            .flatten()
            .is_some_and(|current| current.generation == connection.generation);
        let source_current = source.is_none_or(|(mail_id, fingerprint)| {
            self.store
                .get_mail(mail_id)
                .ok()
                .flatten()
                .is_some_and(|mail| emc2_core::invitation_fingerprint(&mail) == fingerprint)
        });
        account_current && generation_current && source_current
    }

    fn unique_google_invitation_match(
        &self,
        account: &StoredAccount,
        invitation: &emc2_core::Invitation,
    ) -> Result<Option<CalendarEvent>, BackendError> {
        let windows: Vec<emc2_core::GoogleCalendarWindow> =
            self.store.list_records("googleCalendarWindow")?;
        let mut matches = std::collections::BTreeMap::new();
        for window in windows
            .iter()
            .filter(|window| window.account_id == account.account.id && !window.stale)
        {
            for event in &window.events {
                if event.uid.as_deref() == Some(invitation.uid.as_str())
                    && event.organizer.as_deref().is_some_and(|organizer| {
                        organizer.eq_ignore_ascii_case(&invitation.organizer)
                    })
                    && event.sequence.unwrap_or(0) == invitation.sequence
                    && event.attendees.iter().any(|person| {
                        person.self_person == Some(true)
                            && person.email.eq_ignore_ascii_case(&account.account.email)
                    })
                {
                    matches.insert(event.id.clone(), event.clone());
                }
            }
        }
        Ok((matches.len() == 1).then(|| matches.into_values().next().expect("one match")))
    }

    fn cache_written_google_event(
        &self,
        session: &emc2_store::StoreSession<'_, '_>,
        event: &CalendarEvent,
    ) -> Result<(), StoreError> {
        let parse = |value: &str, all_day: bool| {
            if all_day {
                chrono::DateTime::parse_from_rfc3339(&format!("{value}T00:00:00Z"))
                    .ok()
                    .map(|value| value.timestamp_millis())
            } else {
                chrono::DateTime::parse_from_rfc3339(value)
                    .ok()
                    .map(|value| value.timestamp_millis())
            }
        };
        let Some(start) = parse(&event.start, event.all_day) else {
            return Ok(());
        };
        let Some(end) = parse(&event.end, event.all_day) else {
            return Ok(());
        };
        for window_id in session.list_record_ids("googleCalendarWindow")? {
            let Some(window) = session.get_record::<emc2_core::GoogleCalendarWindow>(
                "googleCalendarWindow",
                &window_id,
            )?
            else {
                continue;
            };
            if window.account_id != event.account_id.as_deref().unwrap_or_default() {
                continue;
            }
            let Some(window_start) = chrono::DateTime::parse_from_rfc3339(&window.from)
                .ok()
                .map(|value| value.timestamp_millis())
            else {
                continue;
            };
            let Some(window_end) = chrono::DateTime::parse_from_rfc3339(&window.to)
                .ok()
                .map(|value| value.timestamp_millis())
            else {
                continue;
            };
            let mut events: Vec<_> = window
                .events
                .into_iter()
                .filter(|existing| existing.id != event.id)
                .collect();
            if start < window_end && end > window_start {
                events.push(event.clone());
            }
            session.put_record(
                "googleCalendarWindow",
                &window_id,
                &emc2_core::GoogleCalendarWindow { events, ..window },
            )?;
        }
        Ok(())
    }

    async fn google_invitation_rsvp(
        &mut self,
        mail_id: &str,
        fingerprint: &str,
        response: emc2_core::InvitationResponse,
        request_id: &str,
        reconcile: bool,
    ) {
        let result = self
            .google_invitation_rsvp_inner(mail_id, fingerprint, response, request_id, reconcile)
            .await;
        match result {
            Ok(state) => self.sink.notice(
                if state == "complete" {
                    ToastKind::Success
                } else {
                    ToastKind::Warning
                },
                if state == "complete" {
                    "Google accepted the calendar change and attendee notification request."
                } else {
                    "Google outcome unknown. Do not resend. Check the submitted action to reconcile."
                },
            ),
            Err(error) => self.sink.error(error),
        }
        self.publish_snapshot();
    }

    async fn create_google_meeting(&mut self, event_id: &str, revision: u32, reconcile: bool) {
        match self
            .create_google_meeting_inner(event_id, revision, reconcile)
            .await
        {
            Ok(state) => self.sink.notice(
                if state == "complete" {
                    ToastKind::Success
                } else {
                    ToastKind::Warning
                },
                if state == "complete" {
                    "Google accepted the calendar change and attendee notification request."
                } else {
                    "Google outcome unknown. Do not resend. Check the submitted action to reconcile."
                },
            ),
            Err(error) => self.sink.error(error),
        }
        self.publish_snapshot();
    }

    async fn create_google_meeting_inner(
        &mut self,
        event_id: &str,
        expected_revision: u32,
        reconcile: bool,
    ) -> Result<String, BackendError> {
        let event = self
            .store
            .get_record::<CalendarEvent>("calendarEvent", event_id)?
            .filter(|event| {
                event.source == CalendarEventSource::Local
                    && event.cancelled != Some(true)
                    && event.revision == expected_revision
            })
            .ok_or_else(|| {
                BackendError("Event or selected account changed. Refresh before sending.".into())
            })?;
        let account_id = event.account_id.clone().ok_or_else(|| {
            BackendError("Choose a connected Gmail account on this event first.".into())
        })?;
        let account = self
            .store
            .get_account(&account_id)?
            .ok_or_else(|| BackendError("Choose a Gmail account.".into()))?;
        let connection = self.google_calendar_connection(&account)?;
        let operation_id = emc2_core::sha256_hex(
            serde_json::to_string(&serde_json::json!(["google-insert", account_id, event_id]))
                .unwrap_or_default()
                .as_bytes(),
        );
        let remote_id = format!(
            "emc2{}",
            emc2_core::sha256_hex(
                serde_json::to_string(&serde_json::json!([account_id, event_id]))
                    .unwrap_or_default()
                    .as_bytes()
            )
        );
        let operations: Vec<emc2_core::CalendarOperation> =
            self.store.list_records("calendarOperation")?;
        let saved = self
            .store
            .get_record::<emc2_core::CalendarOperation>("calendarOperation", &operation_id)?
            .or_else(|| {
                operations
                    .iter()
                    .find(|operation| {
                        operation.kind == "google-insert" && operation.event_id == event_id
                    })
                    .cloned()
            });
        if let Some(saved) = &saved
            && (saved.id != operation_id
                || saved.account_id != account_id
                || saved.kind != "google-insert")
        {
            return Err(BackendError(
                "The submitted operation belongs to another account.".into(),
            ));
        }
        let input = serde_json::to_string(&serde_json::json!([
            event.title,
            event.start,
            event.end,
            event.all_day,
            event.location,
            event.description,
            event
                .attendees
                .iter()
                .map(|person| person.email.clone())
                .collect::<Vec<_>>()
        ]))
        .unwrap_or_default();
        let Some(config) = self
            .store
            .get_config()
            .ok()
            .and_then(|config| GoogleOAuthConfig::from_config(&config))
            .or_else(GoogleOAuthConfig::from_env)
        else {
            return Err(BackendError(
                "Save your Google client ID and secret first.".into(),
            ));
        };
        let client = emc2_mail::google_calendar::GoogleCalendarClient::new(config);
        let writer = client.writer(&account).await.map_err(BackendError::from)?;
        let identity = writer.gmail_identity().await.map_err(BackendError::from)?;
        if !identity.eq_ignore_ascii_case(&account.account.email)
            || !self.google_source_current(&account, &connection, None)
        {
            return Err(BackendError(
                "Google identity changed. Reconnect the selected account.".into(),
            ));
        }
        if event
            .organizer
            .as_deref()
            .is_some_and(|organizer| !organizer.eq_ignore_ascii_case(&identity))
        {
            return Err(BackendError(
                "Only the organizer can create this Google meeting.".into(),
            ));
        }

        if reconcile {
            let Some(saved_operation) = saved else {
                return Err(BackendError("No submitted operation to reconcile.".into()));
            };
            if saved_operation.state == "complete" {
                return Ok("complete".into());
            }
            let Some(saved_remote) = saved_operation.remote_id.clone() else {
                return Err(BackendError("No submitted operation to reconcile.".into()));
            };
            let remote = writer
                .read_event("primary", &saved_remote)
                .await
                .map_err(BackendError::from)?;
            if !self.google_source_current(&account, &connection, None)
                || remote.id.as_deref() != Some(saved_remote.as_str())
                || remote
                    .extended_properties
                    .as_ref()
                    .and_then(|value| value.private.as_ref())
                    .and_then(|private| private.get("emc2Operation"))
                    != Some(&operation_id)
            {
                return Ok(saved_operation.state);
            }
            let result = emc2_mail::google_calendar::google_event(
                &remote,
                &account.account.id,
                &emc2_core::GoogleCalendarInfo {
                    id: "primary".into(),
                    name: "Google Calendar".into(),
                    selected: true,
                },
            )
            .ok_or_else(|| {
                BackendError(
                    "Google returned an unsupported event. Keep the operation for review.".into(),
                )
            })?;
            let next = emc2_core::CalendarOperation {
                state: "complete".into(),
                result: Some(result.clone()),
                ..saved_operation
            };
            self.store.with_transaction(|session| {
                session.put_record("calendarOperation", &operation_id, &next)?;
                self.cache_written_google_event(session, &result)?;
                Ok(())
            })?;
            return Ok("complete".into());
        }

        if let Some(saved_operation) = &saved {
            if saved_operation.input.as_deref() != Some(input.as_str()) {
                return Err(BackendError(
                    "A different version was already submitted. Review the Google event before making changes.".into(),
                ));
            }
            return Ok(saved_operation.state.clone());
        }
        let attendees: Vec<_> = event
            .attendees
            .iter()
            .filter(|person| !person.email.eq_ignore_ascii_case(&identity))
            .collect();
        if attendees.is_empty() {
            return Err(BackendError(
                "Add an attendee before notifying people.".into(),
            ));
        }
        let operation = emc2_core::CalendarOperation {
            id: operation_id.clone(),
            account_id: account.account.id.clone(),
            event_id: event.id.clone(),
            revision: expected_revision,
            kind: "google-insert".into(),
            draft_id: None,
            state: "unknown".into(),
            remote_id: Some(remote_id.clone()),
            input: Some(input),
            request_id: None,
            response: None,
            result: None,
            source_mail_id: None,
            source_fingerprint: None,
        };
        self.store
            .put_record("calendarOperation", &operation_id, &operation)?;
        if !self.google_source_current(&account, &connection, None)
            || self
                .store
                .get_record::<CalendarEvent>("calendarEvent", event_id)?
                .is_none_or(|current| current.revision != expected_revision)
        {
            return Ok("unknown".into());
        }
        let mut body = serde_json::Map::new();
        body.insert("id".into(), remote_id.clone().into());
        body.insert("summary".into(), event.title.clone().into());
        if let Some(value) = event.description.clone() {
            body.insert("description".into(), value.into());
        }
        if let Some(value) = event.location.clone() {
            body.insert("location".into(), value.into());
        }
        let time_key = if event.all_day { "date" } else { "dateTime" };
        body.insert("start".into(), serde_json::json!({ time_key: event.start }));
        body.insert("end".into(), serde_json::json!({ time_key: event.end }));
        body.insert(
            "attendees".into(),
            serde_json::json!(
                attendees
                    .iter()
                    .map(|person| serde_json::json!({"email": person.email}))
                    .collect::<Vec<_>>()
            ),
        );
        body.insert(
            "conferenceData".into(),
            serde_json::json!({"createRequest":{"requestId": emc2_core::sha256_hex(serde_json::to_string(&serde_json::json!(["conference",account_id,event_id])).unwrap_or_default().as_bytes()),"conferenceSolutionKey":{"type":"hangoutsMeet"}}}),
        );
        body.insert(
            "extendedProperties".into(),
            serde_json::json!({"private":{"emc2Operation":operation_id}}),
        );
        let updated = match writer.insert_event(serde_json::Value::Object(body)).await {
            Ok(updated) => updated,
            Err(_) => return Ok("unknown".into()),
        };
        if !self.google_source_current(&account, &connection, None) {
            return Ok("unknown".into());
        }
        let result = emc2_mail::google_calendar::google_event(
            &updated,
            &account.account.id,
            &emc2_core::GoogleCalendarInfo {
                id: "primary".into(),
                name: "Google Calendar".into(),
                selected: true,
            },
        )
        .ok_or_else(|| {
            BackendError(
                "Google returned an unsupported event. Keep the operation for review.".into(),
            )
        })?;
        let next = emc2_core::CalendarOperation {
            state: "complete".into(),
            result: Some(result.clone()),
            ..operation
        };
        self.store.with_transaction(|session| {
            session.put_record("calendarOperation", &operation_id, &next)?;
            self.cache_written_google_event(session, &result)?;
            Ok(())
        })?;
        Ok("complete".into())
    }

    async fn google_event_rsvp(
        &mut self,
        account_id: &str,
        event_id: &str,
        response: emc2_core::CalendarResponse,
        request_id: &str,
        reconcile: bool,
    ) {
        let result = self
            .google_event_rsvp_inner(account_id, event_id, response, request_id, reconcile)
            .await;
        match result {
            Ok(state) => self.sink.notice(
                if state == "complete" {
                    ToastKind::Success
                } else {
                    ToastKind::Warning
                },
                if state == "complete" {
                    "Google accepted the calendar change and attendee notification request."
                } else {
                    "Google outcome unknown. Do not resend. Check the submitted action to reconcile."
                },
            ),
            Err(error) => self.sink.error(error),
        }
        self.publish_snapshot();
    }

    async fn google_event_rsvp_inner(
        &mut self,
        account_id: &str,
        event_id: &str,
        response: emc2_core::CalendarResponse,
        request_id: &str,
        reconcile: bool,
    ) -> Result<String, BackendError> {
        uuid::Uuid::parse_str(request_id)
            .map_err(|_| BackendError("Calendar request identity is invalid.".into()))?;
        if response == emc2_core::CalendarResponse::NeedsAction {
            return Err(BackendError("Choose Accept, Maybe or Decline.".into()));
        }
        let account = self
            .store
            .get_account(account_id)?
            .ok_or_else(|| BackendError("Choose a Gmail account.".into()))?;
        let connection = self.google_calendar_connection(&account)?;
        let cached = self
            .unique_cached_google_event(account_id, event_id)?
            .ok_or_else(|| BackendError("Sync this account before responding.".into()))?;
        self.google_rsvp_write_inner(
            account, connection, cached, response, request_id, reconcile, None,
        )
        .await
    }

    async fn google_invitation_rsvp_inner(
        &mut self,
        mail_id: &str,
        fingerprint: &str,
        response: emc2_core::InvitationResponse,
        request_id: &str,
        reconcile: bool,
    ) -> Result<String, BackendError> {
        let request = emc2_core::RsvpRequest {
            fingerprint: fingerprint.into(),
            response,
            request_id: request_id.into(),
            reconcile,
        };
        emc2_core::validate_rsvp_request(&request).map_err(BackendError)?;
        uuid::Uuid::parse_str(request_id)
            .map_err(|_| BackendError("Calendar request identity is invalid.".into()))?;
        let (account, _mail, invitation) = self.google_invitation_source(mail_id, fingerprint)?;
        if invitation.method != emc2_core::InvitationMethod::Request {
            return Err(BackendError("Only invitation requests accept RSVP.".into()));
        }
        let connection = self.google_calendar_connection(&account)?;
        let cached = self
            .unique_google_invitation_match(&account, &invitation)?
            .ok_or_else(|| {
                BackendError(
                    "No unique Google event matches. Prepare a local reply draft instead.".into(),
                )
            })?;
        self.google_rsvp_write_inner(
            account,
            connection,
            cached,
            emc2_core::invitation_local_response(response),
            request_id,
            reconcile,
            Some((mail_id, fingerprint)),
        )
        .await
    }

    fn google_calendar_connection(
        &self,
        account: &StoredAccount,
    ) -> Result<emc2_core::GoogleCalendarConnection, BackendError> {
        if account.account.provider != emc2_core::Provider::Gmail {
            return Err(BackendError(
                "Connect Google Calendar for this Gmail account first.".into(),
            ));
        }
        self.store
            .get_record::<emc2_core::GoogleCalendarConnection>(
                "googleCalendar",
                &account.account.id,
            )?
            .filter(|connection| connection.access)
            .ok_or_else(|| {
                BackendError("Connect Google Calendar for this Gmail account first.".into())
            })
    }

    fn unique_cached_google_event(
        &self,
        account_id: &str,
        event_id: &str,
    ) -> Result<Option<CalendarEvent>, BackendError> {
        let windows: Vec<emc2_core::GoogleCalendarWindow> =
            self.store.list_records("googleCalendarWindow")?;
        let mut matches = std::collections::BTreeMap::new();
        for window in windows
            .iter()
            .filter(|window| window.account_id == account_id && !window.stale)
        {
            for event in &window.events {
                if event.id == event_id {
                    matches.insert(event.id.clone(), event.clone());
                }
            }
        }
        Ok((matches.len() == 1).then(|| matches.into_values().next().expect("one match")))
    }

    #[allow(clippy::too_many_arguments)]
    async fn google_rsvp_write_inner(
        &mut self,
        account: StoredAccount,
        connection: emc2_core::GoogleCalendarConnection,
        cached: CalendarEvent,
        answer: emc2_core::CalendarResponse,
        request_id: &str,
        reconcile: bool,
        source: Option<(&str, &str)>,
    ) -> Result<String, BackendError> {
        let (Some(calendar_id), Some(remote_id), Some(uid)) = (
            cached.calendar_id.clone(),
            cached.remote_id.clone(),
            cached.uid.clone(),
        ) else {
            return Err(BackendError(
                "No unique cached Google event is available. Prepare a local reply draft instead."
                    .into(),
            ));
        };
        let answer_text = match answer {
            emc2_core::CalendarResponse::Accepted => "accepted",
            emc2_core::CalendarResponse::Tentative => "tentative",
            emc2_core::CalendarResponse::Declined => "declined",
            emc2_core::CalendarResponse::NeedsAction => "needsAction",
        };
        let operation_id = emc2_core::sha256_hex(
            serde_json::to_string(&serde_json::json!([
                "google-rsvp",
                account.account.id,
                request_id
            ]))
            .unwrap_or_default()
            .as_bytes(),
        );
        let mut input_value = serde_json::json!([calendar_id, remote_id, uid, answer_text]);
        if let Some((mail_id, fingerprint)) = source {
            input_value
                .as_array_mut()
                .expect("input array")
                .extend([serde_json::json!(mail_id), serde_json::json!(fingerprint)]);
        }
        let input = serde_json::to_string(&input_value).unwrap_or_default();
        let saved = self
            .store
            .get_record::<emc2_core::CalendarOperation>("calendarOperation", &operation_id)?;
        if let Some(saved_operation) = &saved {
            if saved_operation.input.as_deref() != Some(input.as_str()) {
                return Err(BackendError(
                    "This RSVP request was used for different details.".into(),
                ));
            }
            if saved_operation.state == "complete" {
                return Ok("complete".into());
            }
            if !reconcile {
                return Ok(saved_operation.state.clone());
            }
        } else {
            let operations: Vec<emc2_core::CalendarOperation> =
                self.store.list_records("calendarOperation")?;
            if operations.iter().any(|operation| {
                operation.account_id == account.account.id
                    && operation.event_id == cached.id
                    && operation.state == "unknown"
            }) {
                return Err(BackendError(
                    "The previous response has an unknown outcome. Reconcile it before another response."
                        .into(),
                ));
            }
        }

        let Some(config) = self
            .store
            .get_config()
            .ok()
            .and_then(|config| GoogleOAuthConfig::from_config(&config))
            .or_else(GoogleOAuthConfig::from_env)
        else {
            return Err(BackendError(
                "Save your Google client ID and secret first.".into(),
            ));
        };
        let client = emc2_mail::google_calendar::GoogleCalendarClient::new(config);
        let writer = client.writer(&account).await.map_err(BackendError::from)?;
        let identity = writer.gmail_identity().await.map_err(BackendError::from)?;
        if !identity.eq_ignore_ascii_case(&account.account.email)
            || !self.google_source_current(&account, &connection, source)
        {
            return Err(BackendError(
                "Google identity changed. Reconnect the selected account.".into(),
            ));
        }
        let remote = writer
            .read_event(&calendar_id, &remote_id)
            .await
            .map_err(BackendError::from)?;
        if !self.google_source_current(&account, &connection, source) {
            return Err(BackendError(
                "Source email changed. Reopen it before responding.".into(),
            ));
        }
        let attendees = remote.attendees.clone().unwrap_or_default();
        let own_positions: Vec<_> = attendees
            .iter()
            .enumerate()
            .filter(|(_, person)| {
                person.self_person == Some(true)
                    && person
                        .email
                        .as_deref()
                        .is_some_and(|email| email.eq_ignore_ascii_case(&identity))
            })
            .map(|(index, _)| index)
            .collect();
        if remote.id.as_deref() != Some(remote_id.as_str())
            || remote.i_cal_uid.as_deref() != Some(uid.as_str())
            || cached
                .sequence
                .is_some_and(|sequence| remote.sequence.unwrap_or(0) != sequence)
            || remote
                .organizer
                .as_ref()
                .and_then(|person| person.email.as_deref())
                .map(str::to_lowercase)
                != cached.organizer.as_deref().map(str::to_lowercase)
            || remote.status.as_deref() == Some("cancelled")
            || remote.recurring_event_id.is_some()
            || remote
                .recurrence
                .as_ref()
                .is_some_and(|value| !value.is_empty())
            || remote.attendees_omitted == Some(true)
            || remote.etag.is_none()
            || attendees.len() > 50
            || own_positions.len() != 1
        {
            return Err(BackendError(
                "Google event identity or attendee list changed. Sync and review before responding."
                    .into(),
            ));
        }
        let own = own_positions[0];

        if reconcile {
            let Some(saved_operation) = saved else {
                return Err(BackendError("No submitted response to reconcile.".into()));
            };
            if attendees[own].response_status.as_deref() != Some(answer_text) {
                return Ok(saved_operation.state);
            }
            let result = emc2_mail::google_calendar::google_event(
                &remote,
                &account.account.id,
                &emc2_core::GoogleCalendarInfo {
                    id: calendar_id.clone(),
                    name: "Google Calendar".into(),
                    selected: true,
                },
            )
            .ok_or_else(|| {
                BackendError(
                    "Google returned an unsupported event. Keep the operation for review.".into(),
                )
            })?;
            let next = emc2_core::CalendarOperation {
                state: "complete".into(),
                result: Some(result.clone()),
                ..saved_operation
            };
            self.store.with_transaction(|session| {
                session.put_record("calendarOperation", &operation_id, &next)?;
                self.cache_written_google_event(session, &result)?;
                Ok(())
            })?;
            return Ok("complete".into());
        }

        let operation = emc2_core::CalendarOperation {
            id: operation_id.clone(),
            account_id: account.account.id.clone(),
            event_id: cached.id.clone(),
            revision: cached.revision,
            kind: "google-rsvp".into(),
            draft_id: None,
            state: "unknown".into(),
            remote_id: Some(remote_id.clone()),
            input: Some(input),
            request_id: Some(request_id.into()),
            response: Some(answer),
            result: None,
            source_mail_id: source.map(|(mail_id, _)| mail_id.into()),
            source_fingerprint: source.map(|(_, fingerprint)| fingerprint.into()),
        };
        if saved.is_none() {
            self.store
                .put_record("calendarOperation", &operation_id, &operation)?;
        }
        if !self.google_source_current(&account, &connection, source) {
            return Ok("unknown".into());
        }
        let mut updated_attendees = attendees;
        updated_attendees[own].response_status = Some(answer_text.into());
        let updated = match writer
            .patch_rsvp(
                &calendar_id,
                &remote_id,
                remote.etag.as_deref().expect("etag validated"),
                &updated_attendees,
            )
            .await
        {
            Ok(updated) => updated,
            Err(_) => return Ok("unknown".into()),
        };
        if !self.google_source_current(&account, &connection, source) {
            return Ok("unknown".into());
        }
        let result = emc2_mail::google_calendar::google_event(
            &updated,
            &account.account.id,
            &emc2_core::GoogleCalendarInfo {
                id: calendar_id,
                name: "Google Calendar".into(),
                selected: true,
            },
        )
        .ok_or_else(|| {
            BackendError(
                "Google returned an unsupported event. Keep the operation for review.".into(),
            )
        })?;
        let next = emc2_core::CalendarOperation {
            state: "complete".into(),
            result: Some(result.clone()),
            ..operation
        };
        self.store.with_transaction(|session| {
            session.put_record("calendarOperation", &operation_id, &next)?;
            self.cache_written_google_event(session, &result)?;
            Ok(())
        })?;
        Ok("complete".into())
    }

    fn update_google_calendar_selection(
        &mut self,
        account_id: &str,
        selected_ids: Vec<String>,
    ) -> MailResult<()> {
        let account = self
            .store
            .get_account(account_id)?
            .ok_or_else(|| MailError::rejected("Choose a Gmail account."))?;
        if account.account.provider != emc2_core::Provider::Gmail {
            return Err(MailError::rejected("Choose a Gmail account."));
        }
        let mut connection = self
            .store
            .get_record::<emc2_core::GoogleCalendarConnection>("googleCalendar", account_id)?
            .filter(|connection| connection.access)
            .ok_or_else(|| MailError::rejected("Connect Google Calendar first."))?;
        if selected_ids.len() > 20
            || selected_ids
                .iter()
                .any(|id| id.trim().is_empty() || id.chars().count() > 1024)
        {
            return Err(MailError::rejected("Choose up to 20 calendars."));
        }
        if selected_ids.iter().any(|selected| {
            !connection
                .calendars
                .iter()
                .any(|calendar| calendar.id == *selected)
        }) {
            return Err(MailError::rejected("Choose calendars from this account."));
        }
        let mut unique = Vec::new();
        for id in selected_ids {
            if !unique.contains(&id) {
                unique.push(id);
            }
        }
        connection.selected_ids = Some(unique);
        connection.generation = uuid::Uuid::new_v4().to_string();
        self.store.with_transaction(|session| {
            session.put_record("googleCalendar", account_id, &connection)?;
            for window_id in session.list_record_ids("googleCalendarWindow")? {
                if let Some(window) = session.get_record::<emc2_core::GoogleCalendarWindow>(
                    "googleCalendarWindow",
                    &window_id,
                )? && window.account_id == account_id
                {
                    session.delete_record("googleCalendarWindow", &window_id)?;
                }
            }
            Ok(())
        })?;
        self.sink.notice(
            ToastKind::Success,
            "Google calendar selection saved. Sync the month again.",
        );
        Ok(())
    }

    async fn sync_google_calendar(&mut self, account_id: &str, from: &str, to: &str) {
        let finish = |result: Result<usize, String>| match result {
            Ok(count) => self.sink.notice(
                ToastKind::Success,
                format!("Google Calendar synced. {count} events cached."),
            ),
            Err(error) => self.sink.notice(ToastKind::Error, error),
        };
        let Some(account) = self.store.get_account(account_id).ok().flatten() else {
            finish(Err("Choose a connected Gmail account.".into()));
            return;
        };
        if account.account.provider != emc2_core::Provider::Gmail {
            finish(Err("Choose a connected Gmail account.".into()));
            return;
        }
        let connection: Option<emc2_core::GoogleCalendarConnection> = self
            .store
            .get_record("googleCalendar", account_id)
            .ok()
            .flatten();
        let Some(connection) = connection else {
            finish(Err(
                "Connect Google Calendar and grant calendar access first.".into(),
            ));
            return;
        };
        let config = self
            .store
            .get_config()
            .ok()
            .and_then(|config| GoogleOAuthConfig::from_config(&config))
            .or_else(GoogleOAuthConfig::from_env);
        let Some(config) = config else {
            finish(Err(
                "Save your Google client ID and secret in Settings, Google and connections.".into(),
            ));
            return;
        };
        let client = emc2_mail::GoogleCalendarClient::new(config);
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            client.sync(&account, &connection, from, to),
        )
        .await
        .map_err(|_| MailError::Transport("Google Calendar sync timed out.".into()))
        .and_then(|result| result);
        match result {
            Ok(outcome) => {
                let count = outcome.events.len();
                let save = self.store.with_transaction(|session| {
                    let current_token = session
                        .get_record::<StoredAccount>("account", account_id)?
                        .and_then(|current| current.credentials.refresh_token);
                    let current_generation = session
                        .get_record::<emc2_core::GoogleCalendarConnection>(
                            "googleCalendar",
                            account_id,
                        )?
                        .map(|current| current.generation);
                    if current_token != account.credentials.refresh_token
                        || current_generation.as_deref() != Some(connection.generation.as_str())
                    {
                        return Err(StoreError::Conflict(
                            "Google Calendar changed while syncing. Refresh before relying on cached events."
                                .into(),
                        ));
                    }
                    let window = emc2_core::GoogleCalendarWindow {
                        account_id: account_id.into(),
                        from: from.into(),
                        to: to.into(),
                        events: outcome.events,
                        synced_at: outcome.synced_at,
                        stale: false,
                        error: None,
                    };
                    let window_id = emc2_core::google_calendar_window_id(account_id, from, to);
                    session.put_record("googleCalendarWindow", &window_id, &window)?;
                    session.put_record(
                        "googleCalendar",
                        account_id,
                        &emc2_core::GoogleCalendarConnection {
                            calendars: outcome.calendars,
                            selected_ids: Some(outcome.selected_ids),
                            error: None,
                            ..connection.clone()
                        },
                    )?;
                    let mut windows = Vec::new();
                    for id in session.list_record_ids("googleCalendarWindow")? {
                        if let Some(value) = session.get_record::<emc2_core::GoogleCalendarWindow>(
                            "googleCalendarWindow",
                            &id,
                        )? && value.account_id == account_id
                        {
                            windows.push((id, value.synced_at));
                        }
                    }
                    windows.sort_by_key(|(_, synced_at)| std::cmp::Reverse(*synced_at));
                    for (id, _) in windows.into_iter().skip(6) {
                        session.delete_record("googleCalendarWindow", &id)?;
                    }
                    Ok(())
                });
                finish(save.map(|_| count).map_err(|error| error.to_string()));
            }
            Err(error) => {
                let failure = emc2_mail::classify_calendar_error(&error);
                let _ = self.store.with_transaction(|session| {
                    session.put_record(
                        "googleCalendar",
                        account_id,
                        &emc2_core::GoogleCalendarConnection {
                            access: if failure == emc2_core::GoogleCalendarError::NeedsConsent {
                                false
                            } else {
                                connection.access
                            },
                            error: Some(failure),
                            ..connection.clone()
                        },
                    )?;
                    let window_id = emc2_core::google_calendar_window_id(account_id, from, to);
                    if let Some(window) = session.get_record::<emc2_core::GoogleCalendarWindow>(
                        "googleCalendarWindow",
                        &window_id,
                    )? {
                        session.put_record(
                            "googleCalendarWindow",
                            &window_id,
                            &emc2_core::GoogleCalendarWindow {
                                stale: true,
                                error: Some(failure),
                                ..window
                            },
                        )?;
                    }
                    Ok(())
                });
                finish(Err(format!("Google Calendar sync failed. {error}")));
            }
        }
    }

    /// Automatic storage maintenance probe, mirroring the Electron
    /// `StorageMaintenance` scheduling: every five minutes, only while the
    /// backend has been idle for a minute, inventory cleanup is due every 24
    /// hours and VACUUM only when the freelist justifies it. Success cools
    /// down for six hours; failures back off from thirty minutes, doubling
    /// capped at the cooldown.
    fn probe_storage_maintenance(&mut self, queued_commands: usize) {
        let now = std::time::Instant::now();
        if now < self.maintenance_next_attempt {
            return;
        }
        if queued_commands > 0
            || !self.attachment_downloads.is_empty()
            || !self.conversation_expansions.is_empty()
            || self.provider_search_cancel.is_some()
        {
            return;
        }
        if now.duration_since(self.last_mail_work_completed) < Duration::from_secs(60) {
            return;
        }
        let stats = match self.store.storage_stats() {
            Ok(stats) => stats,
            Err(_) => return,
        };
        let now_ms = chrono::Utc::now().timestamp_millis();
        let last_inventory_at = self
            .store
            .get_record::<emc2_store::MaintenanceState>("maintenance", "state")
            .ok()
            .flatten()
            .map(|state| state.last_inventory_at);
        let cleanup_orphans = match last_inventory_at {
            None => true,
            Some(at) => now_ms < at || now_ms - at >= 24 * 60 * 60 * 1000,
        };
        let needs_vacuum = storage_needs_vacuum(&stats);
        if !cleanup_orphans && !needs_vacuum {
            return;
        }
        match self.store.compact_store(needs_vacuum) {
            Ok(_) => {
                self.maintenance_failures = 0;
                self.maintenance_next_attempt = now + Duration::from_secs(6 * 60 * 60);
            }
            Err(error) => {
                let backoff =
                    Duration::from_secs(30 * 60 * 2u64.pow(self.maintenance_failures.min(4)))
                        .min(Duration::from_secs(6 * 60 * 60));
                self.maintenance_next_attempt = now + backoff;
                self.maintenance_failures = self.maintenance_failures.saturating_add(1).min(4);
                eprintln!("automatic storage maintenance failed: {error}");
            }
        }
    }

    fn reconcile_imap_watches(&mut self) {
        let accounts = self.store.list_accounts().unwrap_or_default();
        self.imap_watch.reconcile(&accounts, &self.commands);
        self.gmail_watch
            .reconcile(&accounts, &self.commands, &self.store);
    }

    fn remove_account(&mut self, id: &str) -> Result<(), BackendError> {
        self.cancel_gmail_oauth();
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
            session.delete_record("googleCalendar", id)?;
            for window_id in session.list_record_ids("googleCalendarWindow")? {
                if let Some(window) = session.get_record::<emc2_core::GoogleCalendarWindow>(
                    "googleCalendarWindow",
                    &window_id,
                )? && window.account_id == id
                {
                    session.delete_record("googleCalendarWindow", &window_id)?;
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
        &mut self,
        client_outbox_id: &str,
        account_id: String,
        content: DraftContent,
        source_draft_id: String,
        source_revision: u32,
        schedule_at: Option<i64>,
    ) -> Result<OutboxStatus, BackendError> {
        let source_draft_id = self.canonical_draft_id(&account_id, &source_draft_id);
        let payload = SendPayload {
            account_id,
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
        let status =
            self.store
                .enqueue_outbox(payload, &source_draft_id, source_revision, schedule_at)?;
        if status.id != client_outbox_id {
            self.legacy_outbox_aliases
                .insert(client_outbox_id.to_string(), status.id.clone());
        }
        self.emit_outbox();
        Ok(status)
    }

    fn emit_outbox_enqueue_finished(
        &self,
        client_outbox_id: String,
        result: Result<OutboxStatus, BackendError>,
    ) {
        self.sink.emit(BackendEvent::OutboxEnqueueFinished {
            client_outbox_id,
            result: result.map_err(|error| error.to_string()),
        });
    }

    fn reschedule_outbox(&self, id: &str, schedule_at: i64) -> Result<(), BackendError> {
        let canonical_id = self.canonical_outbox_id(id);
        self.store.reschedule_outbox(&canonical_id, schedule_at)?;
        self.emit_outbox();
        Ok(())
    }

    fn discard_outbox(&self, id: &str, confirm_unknown: bool) -> Result<(), BackendError> {
        let canonical_id = self.canonical_outbox_id(id);
        self.store.discard_outbox(&canonical_id, confirm_unknown)?;
        self.emit_outbox();
        Ok(())
    }

    async fn send_outbox_now(&self, id: &str) -> Result<(), BackendError> {
        let canonical_id = self.canonical_outbox_id(id);
        let result = self.service.send_outbox_item(&canonical_id).await;
        self.emit_outbox();
        result.map(|_| ())?;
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

    async fn sync_sent_accounts(&mut self, account_ids: Vec<String>, notice: bool) {
        let accounts = account_ids.len();
        let mut failed = false;
        for account_id in account_ids {
            let Some(account) = self.store.get_account(&account_id).unwrap_or(None) else {
                failed = true;
                continue;
            };
            match import_sent_account(&self.store, self.service.transport().as_ref(), &account, 50)
                .await
            {
                Ok(Some(coverage)) => {
                    failed |= coverage.error.is_some();
                }
                Ok(None) | Err(_) => failed = true,
            }
        }
        let refresh_failed = !self.publish_snapshot();
        self.sink.emit(BackendEvent::SentSyncFinished {
            accounts,
            failed,
            refresh_failed,
            notice,
        });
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
        let mut arrived = Vec::new();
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
                    Ok(Ok((count, mut fresh))) => {
                        message_count += count;
                        arrived.append(&mut fresh);
                    }
                    Ok(Err(sync_error)) => errors.push(sync_error.to_string()),
                    Err(join_error) => errors.push(format!("Sync task failed: {join_error}")),
                }
            }
            self.publish_snapshot();
        }
        let last_sync = self.store.get_last_sync().unwrap_or(None);
        self.publish_snapshot();
        if !arrived.is_empty() {
            self.sink.emit(BackendEvent::NewMailArrived(arrived));
        }
        self.sink.emit(BackendEvent::SyncFinished {
            accounts: account_count,
            messages: message_count,
            last_sync,
            error: (!errors.is_empty()).then(|| errors.join("; ")),
        });
    }

    fn publish_snapshot(&self) -> bool {
        if let Some(mut snapshot) = capture_state_snapshot(&self.store, self.key_source)
            && let Ok(mut slot) = self.snapshots.lock()
        {
            snapshot.draft_id_aliases = self.legacy_draft_aliases.clone();
            snapshot.outbox_id_aliases = self.legacy_outbox_aliases.clone();
            *slot = Some(snapshot);
            return true;
        }
        false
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
            match start_mcp_server_shared(
                Arc::clone(&self.store),
                Arc::clone(&self.service),
                MCP_PORT,
            )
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
            settings.endpoint = Some(format!("{}/mcp", handle.endpoint()));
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

    fn save_ai_sort_settings(
        &mut self,
        enabled: bool,
        provider: String,
        api_key: Option<String>,
    ) -> Result<(), BackendError> {
        let mut config = ai_sort_config(&self.store);
        config.enabled = enabled;
        config.provider = provider;
        if let Some(api_key) = api_key.filter(|key| !key.is_empty()) {
            config.api_key = Some(api_key);
        }
        if config.provider == "local" {
            config.endpoint = String::new();
            config.model = String::new();
        } else {
            let provider = jev_provider_of(Some(config.provider.as_str()));
            let metadata = jev_provider_metadata(provider);
            config.provider = provider.id().into();
            config.endpoint = metadata.endpoint.into();
            config.model = metadata.model.into();
        }
        save_ai_sort_config(&self.store, &config)?;
        self.sink
            .emit(BackendEvent::AiSortStatusUpdated(ai_sort_status(
                &config, false,
            )));
        Ok(())
    }

    fn clear_ai_sort_key(&mut self) -> Result<(), BackendError> {
        let mut config = ai_sort_config(&self.store);
        config.api_key = None;
        save_ai_sort_config(&self.store, &config)?;
        self.sink
            .emit(BackendEvent::AiSortStatusUpdated(ai_sort_status(
                &config, false,
            )));
        Ok(())
    }

    async fn test_ai_sort_settings(&mut self, provider: String, api_key: Option<String>) {
        let mut config = ai_sort_config(&self.store);
        if provider == "local" {
            config.endpoint = String::new();
            config.model = String::new();
        } else {
            let provider_id = jev_provider_of(Some(provider.as_str()));
            let metadata = jev_provider_metadata(provider_id);
            config.endpoint = metadata.endpoint.into();
            config.model = metadata.model.into();
        }
        if let Some(api_key) = api_key.filter(|key| !key.is_empty()) {
            config.api_key = Some(api_key);
        }
        let mut status = ai_sort_status(&config, true);
        self.sink
            .emit(BackendEvent::AiSortStatusUpdated(status.clone()));
        let outcome = if config.endpoint.trim().is_empty() {
            Err("AI sorting endpoint is not configured.".to_string())
        } else {
            match JevSortClient::new(config.endpoint.clone(), config.api_key.clone()) {
                Ok(client) => {
                    let mail = emc2_core::SyntheticDataset::demo()
                        .messages
                        .into_iter()
                        .next()
                        .expect("synthetic fixture mail");
                    client
                        .classify_remote(&mail)
                        .await
                        .map(|_| "Connection and typed response succeeded.".to_string())
                        .map_err(|error| error.to_string())
                }
                Err(error) => Err(error.to_string()),
            }
        };
        status.testing = false;
        match outcome {
            Ok(message) => status.last_test_ok = Some(message),
            Err(error) => status.last_error = Some(error),
        }
        self.sink.emit(BackendEvent::AiSortStatusUpdated(status));
    }

    fn import_notification_sound(&mut self, path: &std::path::Path) -> Result<(), BackendError> {
        let result = crate::notifications::import_notification_sound(&self.profile_dir, path)
            .map(|_| true)
            .map_err(|_| {
                "Could not use this audio file. Choose a readable WAV, MP3 or Ogg file up to 2 MB."
                    .to_string()
            });
        self.sink.emit(BackendEvent::NotificationSoundFinished {
            imported: true,
            reset: false,
            result,
        });
        Ok(())
    }

    fn remove_notification_sound(&mut self, reset: bool) -> Result<(), BackendError> {
        let result = crate::notifications::remove_notification_sound(&self.profile_dir)
            .map(|_| false)
            .map_err(|_| {
                "Could not use this audio file. Choose a readable WAV, MP3 or Ogg file up to 2 MB."
                    .to_string()
            });
        self.sink.emit(BackendEvent::NotificationSoundFinished {
            imported: false,
            reset,
            result,
        });
        Ok(())
    }

    fn export_backup(
        &mut self,
        passphrase: &str,
        path: &std::path::Path,
    ) -> Result<(), BackendError> {
        let event = (|| {
            let backup = self.store.export_backup(passphrase)?;
            write_backup_file(path, &backup.file)?;
            Ok::<String, BackendError>(backup.sha256)
        })();
        let result = event.map_err(|error| error.to_string());
        if let Err(error) = &result {
            self.sink
                .emit(BackendEvent::BackupExportFinished(Err(error.clone())));
            return Err(BackendError(error.clone()));
        }
        self.sink.emit(BackendEvent::BackupExportFinished(result));
        Ok(())
    }

    fn preview_backup(
        &mut self,
        passphrase: &str,
        path: &std::path::Path,
    ) -> Result<(), BackendError> {
        let result = (|| {
            let file = read_backup_file(path)?;
            self.store
                .preview_backup(&file, passphrase)
                .map(backup_preview_state)
                .map_err(BackendError::from)
        })();
        match result {
            Ok(preview) => {
                self.sink
                    .emit(BackendEvent::BackupPreviewFinished(Ok(preview)));
                Ok(())
            }
            Err(error) => {
                let error = error.to_string();
                self.sink
                    .emit(BackendEvent::BackupPreviewFinished(Err(error.clone())));
                Err(BackendError(error))
            }
        }
    }

    fn import_backup(
        &mut self,
        passphrase: &str,
        path: &std::path::Path,
        token: &str,
        expected_sha256: &str,
    ) -> Result<(), BackendError> {
        let result = (|| {
            let file = read_backup_file(path)?;
            if !emc2_store::backup_sha256(&file).eq_ignore_ascii_case(expected_sha256) {
                return Err(BackendError(
                    "Backup checksum changed after preview; nothing was imported.".into(),
                ));
            }
            self.store
                .import_preview_backup(&file, passphrase, token)
                .map_err(BackendError::from)
        })();
        match result {
            Ok(report) => {
                let message = format!(
                    "Backup import complete: {} missing-account reference(s).",
                    report.missing_accounts
                );
                self.sink
                    .emit(BackendEvent::BackupImportFinished(Ok(message)));
                Ok(())
            }
            Err(error) => {
                let error = error.to_string();
                self.sink
                    .emit(BackendEvent::BackupImportFinished(Err(error.clone())));
                Err(BackendError(error))
            }
        }
    }

    async fn regenerate_mcp_token(&mut self) {
        let mut settings = self
            .store
            .get_mcp_settings()
            .unwrap_or(emc2_core::McpSettings {
                enabled: false,
                allow_sending: false,
                token: None,
                endpoint: None,
            });
        let token = random_secret_token();
        settings.token = Some(token.clone());
        if let Err(error) = self.store.save_mcp_settings(&settings) {
            self.sink.error(error);
            return;
        }
        if settings.enabled {
            self.start_mcp(settings).await;
        } else {
            self.publish_snapshot();
        }
        self.sink.emit(BackendEvent::SecretReadyForClipboard {
            label: "MCP bearer token".into(),
            secret: token,
        });
    }

    fn copy_mcp_token(&mut self) -> Result<(), BackendError> {
        let settings = self.store.get_mcp_settings()?;
        let Some(token) = settings.token.filter(|token| !token.is_empty()) else {
            return Err(BackendError("No MCP bearer token exists yet.".into()));
        };
        self.sink.emit(BackendEvent::SecretReadyForClipboard {
            label: "MCP bearer token".into(),
            secret: token,
        });
        Ok(())
    }

    fn setup_open_code(
        &mut self,
        id: &str,
        replace_confirmed: bool,
    ) -> Result<emc2_core::OpenCodeSetupResult, BackendError> {
        let grant = self
            .store
            .list_agent_grants()?
            .into_iter()
            .find(|grant| grant.id == id)
            .ok_or_else(|| BackendError("Agent grant not found.".into()))?;
        let result = emc2_core::setup_open_code_config(&grant.token, replace_confirmed);
        self.sink.emit(BackendEvent::OpenCodeSetupFinished {
            grant_id: id.into(),
            result,
        });
        Ok(result)
    }

    fn copy_open_code_config(&mut self, id: &str) -> Result<(), BackendError> {
        let grant = self
            .store
            .list_agent_grants()?
            .into_iter()
            .find(|grant| grant.id == id)
            .ok_or_else(|| BackendError("Agent grant not found.".into()))?;
        let config = emc2_core::open_code_config(&grant.token, emc2_core::OPENCODE_ENDPOINT)
            .ok_or_else(|| BackendError("Agent grant credential is invalid.".into()))?;
        self.sink.emit(BackendEvent::SecretReadyForClipboard {
            label: format!("{} OpenCode config", grant.name),
            secret: config,
        });
        Ok(())
    }

    fn create_agent_grant(
        &mut self,
        name: String,
        account_ids: Vec<String>,
        tools: Vec<String>,
    ) -> Result<(), BackendError> {
        let token = random_secret_token();
        let grant = emc2_core::AgentGrant {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.trim().to_string(),
            account_ids,
            tools: parse_agent_tools(tools)?,
            token: token.clone(),
            created_at: now_ms(),
        };
        if grant.name.is_empty() {
            return Err(BackendError("Agent grant needs a name.".into()));
        }
        self.store.save_agent_grant(&grant)?;
        self.sink.emit(BackendEvent::AgentGrantNotice(Ok(format!(
            "Agent grant `{}` created.",
            grant.name
        ))));
        self.sink.emit(BackendEvent::SecretReadyForClipboard {
            label: format!("{} agent token", grant.name),
            secret: token,
        });
        Ok(())
    }

    fn update_agent_grant(
        &mut self,
        id: &str,
        name: String,
        account_ids: Vec<String>,
        tools: Vec<String>,
    ) -> Result<(), BackendError> {
        let mut grant = self
            .store
            .list_agent_grants()?
            .into_iter()
            .find(|grant| grant.id == id)
            .ok_or_else(|| BackendError("Agent grant not found.".into()))?;
        grant.name = name.trim().to_string();
        if grant.name.is_empty() {
            return Err(BackendError("Agent grant needs a name.".into()));
        }
        grant.account_ids = account_ids;
        grant.tools = parse_agent_tools(tools)?;
        self.store.save_agent_grant(&grant)?;
        self.sink.emit(BackendEvent::AgentGrantNotice(Ok(format!(
            "Agent grant `{}` updated.",
            grant.name
        ))));
        Ok(())
    }

    fn delete_agent_grant(&mut self, id: &str) -> Result<(), BackendError> {
        self.store.delete_agent_grant(id)?;
        self.sink.emit(BackendEvent::AgentGrantNotice(Ok(
            "Agent grant deleted.".into()
        )));
        Ok(())
    }

    fn rotate_agent_grant_token(&mut self, id: &str) -> Result<(), BackendError> {
        let mut grant = self
            .store
            .list_agent_grants()?
            .into_iter()
            .find(|grant| grant.id == id)
            .ok_or_else(|| BackendError("Agent grant not found.".into()))?;
        let token = random_secret_token();
        grant.token = token.clone();
        self.store.save_agent_grant(&grant)?;
        self.sink.emit(BackendEvent::AgentGrantNotice(Ok(format!(
            "Agent grant `{}` token rotated.",
            grant.name
        ))));
        self.sink.emit(BackendEvent::SecretReadyForClipboard {
            label: format!("{} agent token", grant.name),
            secret: token,
        });
        Ok(())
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

    async fn process_outbox_tick(&mut self, heartbeat: OutboxHeartbeat) {
        let now = now_ms();
        if self.outbox_heartbeat_monitor.observe(heartbeat) {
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
        self.online = (self.online_check)();
        let due = match self.store.list_outbox() {
            Ok(entries) => entries
                .into_iter()
                .filter(|entry| {
                    entry.status.state == OutboxState::Pending
                        && !entry.status.review
                        && entry.status.due_at <= now
                })
                .collect::<Vec<_>>(),
            Err(error) => {
                self.sink.error(error);
                Vec::new()
            }
        };
        for entry in due {
            let id = entry.status.id.clone();
            let latest = match self.store.get_outbox(&id) {
                Ok(Some(latest)) => latest,
                Ok(None) => continue,
                Err(error) => {
                    self.sink.error(error);
                    continue;
                }
            };
            if latest.status.state != OutboxState::Pending
                || latest.status.review
                || latest.status.due_at > now
            {
                continue;
            }
            if latest.status.scheduled_for.is_some() && !self.online {
                match self.hold_outbox_for_review(&id) {
                    Ok(true) => {
                        self.sink.notice(
                            ToastKind::Warning,
                            "Scheduled mail was held because connectivity is unavailable.",
                        );
                        self.emit_outbox();
                    }
                    Ok(false) => {}
                    Err(error) => self.sink.error(error),
                }
                continue;
            }
            if let Err(error) = self.service.send_outbox_item(&id).await {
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

    fn hold_outbox_for_review(&self, id: &str) -> Result<bool, BackendError> {
        self.store
            .with_transaction(|session| {
                let Some(mut entry) = session.get_record::<OutboxRecord>(KIND_OUTBOX, id)? else {
                    return Ok(false);
                };
                if entry.status.state != OutboxState::Pending || entry.status.review {
                    return Ok(false);
                }
                entry.status.review = true;
                entry.status.updated_at = now_ms();
                session.put_record(KIND_OUTBOX, id, &entry)?;
                Ok(true)
            })
            .map_err(BackendError::from)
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
const CONVERSATION_REFRESH_ERROR: &str =
    "Conversation refresh could not be completed. Cached messages remain available.";

fn same_account_identity(left: &StoredAccount, right: &StoredAccount) -> bool {
    left.account.id == right.account.id
        && left.account.provider == right.account.provider
        && left.account.email == right.account.email
        && left.credentials == right.credentials
}

fn account_identity_current(store: &MailStore, account: &StoredAccount) -> bool {
    store
        .get_account(&account.account.id)
        .ok()
        .flatten()
        .is_some_and(|current| same_account_identity(&current, account))
}

fn merge_sent_import(mut incoming: Mail, existing: Option<Mail>) -> Mail {
    if let Some(existing) = existing {
        incoming.category = existing.category;
        incoming.relevance = if existing.relevance == 0 {
            1
        } else {
            existing.relevance
        };
        incoming.reason = if existing.reason.is_empty() {
            "Sent evidence".into()
        } else {
            existing.reason
        };
        incoming.unread = existing.unread;
        if existing.label_ids.is_some() {
            incoming.label_ids = existing.label_ids;
        }
        incoming.archived = existing.archived;
        incoming.snoozed_until = existing.snoozed_until.filter(|until| *until != 0);
        incoming.pinned = (existing.pinned == Some(true)).then_some(true);
        incoming.direction = Some(existing.direction.unwrap_or(MailDirection::Received));
        incoming
    } else {
        incoming.category = emc2_core::Category::Other;
        incoming.relevance = 1;
        incoming.reason = "Sent evidence".into();
        incoming.unread = incoming
            .label_ids
            .as_ref()
            .is_some_and(|labels| labels.iter().any(|label| label == "UNREAD"))
            || incoming.unread;
        incoming.archived = !incoming
            .label_ids
            .as_ref()
            .is_some_and(|labels| labels.iter().any(|label| label == "INBOX"));
        incoming.snoozed_until = None;
        incoming.pinned = None;
        incoming.direction = Some(
            if incoming
                .label_ids
                .as_ref()
                .is_some_and(|labels| labels.iter().any(|label| label == "INBOX"))
            {
                MailDirection::Received
            } else {
                MailDirection::Sent
            },
        );
        incoming
    }
}

async fn import_sent_account(
    store: &Arc<MailStore>,
    transport: &dyn MailTransport,
    account: &StoredAccount,
    bound: usize,
) -> Result<Option<emc2_core::SentCoverage>, BackendError> {
    if !account_identity_current(store, account) {
        return Ok(None);
    }
    let imported = transport.sync_sent(account, bound).await;
    if !account_identity_current(store, account) {
        return Ok(None);
    }
    let failure_coverage = || emc2_core::SentCoverage {
        account_id: account.account.id.clone(),
        count: 0,
        bound: u32::try_from(bound).unwrap_or(u32::MAX),
        observed_at: now_ms(),
        truncated: true,
        earliest: None,
        error: Some(
            "Sent import failed. Existing evidence is retained; coverage is unknown.".into(),
        ),
    };
    let coverage = match imported {
        Ok(imported) => {
            let count = imported.messages.len();
            let earliest = imported.messages.iter().map(|mail| mail.date).min();
            let merged = (|| {
                for incoming in imported.messages {
                    let existing = store.get_mail(&incoming.id)?;
                    // The Electron merge intentionally does not carry `handled` or
                    // provider upload bindings through a bounded Sent import; its
                    // explicit field list is the canonical merge contract.
                    store.save_mail(&merge_sent_import(incoming, existing))?;
                }
                Ok::<_, BackendError>(())
            })();
            if merged.is_err() {
                failure_coverage()
            } else {
                emc2_core::SentCoverage {
                    account_id: account.account.id.clone(),
                    count: u32::try_from(count).unwrap_or(u32::MAX),
                    bound: u32::try_from(bound).unwrap_or(u32::MAX),
                    observed_at: now_ms(),
                    truncated: imported.truncated,
                    earliest,
                    error: None,
                }
            }
        }
        Err(_) => failure_coverage(),
    };
    store.save_coverage(&coverage)?;
    Ok(Some(coverage))
}

async fn sync_and_record_account(
    store: Arc<MailStore>,
    transport: Arc<dyn MailTransport>,
    account: StoredAccount,
) -> Result<(usize, Vec<Mail>), MailError> {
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
) -> Result<(usize, Vec<Mail>), MailError> {
    let had_synced = account.has_synced == Some(true);
    let labels = transport.sync_labels(account).await?;
    store.replace_account_labels(&account.account.id, &labels)?;
    let mut fetched = transport.sync_inbox(account, SYNC_FETCH_LIMIT).await?;
    let rules = store.list_rules()?;
    let ai_config = ai_sort_config(store);
    let ai_client = if ai_config.enabled
        && ai_config
            .api_key
            .as_deref()
            .is_some_and(|key| !key.is_empty())
    {
        JevSortClient::new(ai_config.endpoint.clone(), ai_config.api_key.clone()).ok()
    } else {
        None
    };
    let mut present_remote_ids = HashSet::new();
    let mut fresh_ids = HashSet::new();
    let fetched_count = fetched.len();
    for mail in &mut fetched {
        present_remote_ids.insert(mail.remote_id.clone());
        let exists = store.get_mail(&mail.id)?.is_some();
        if !exists {
            fresh_ids.insert(mail.id.clone());
            let decision = if let Some(client) = &ai_client {
                client.classify_with_fallback(mail, &rules).await.0
            } else {
                sort_mail_local(mail, &rules)
            };
            apply_sort_decision(mail, &decision);
        }
        store.upsert_synced_mail(mail)?;
    }
    if fetched_count < SYNC_FETCH_LIMIT {
        store.archive_missing_received_mail(&account.account.id, &present_remote_ids)?;
    }

    // Autopilot runs only after optional AI classification has replaced the
    // first-pass local sort, and never during the first import. It is local
    // and reversible; provider flags stay unchanged.
    if had_synced && !fresh_ids.is_empty() {
        let settings = store.get_inbox_autopilot_settings()?;
        if settings.enabled && settings.validate().is_ok() {
            let cached = store.list_mails()?;
            let known = correspondents(&cached);
            let autopilot_ids = fresh_ids.clone();
            for id in autopilot_ids {
                let Some(mut current) = store.get_mail(&id)? else {
                    continue;
                };
                if current.account_id != account.account.id {
                    continue;
                }
                let current_rules = store.list_rules()?;
                let Some((_, reason)) =
                    inbox_autopilot_action(&current, &current_rules, &known, &settings)
                else {
                    continue;
                };
                current.handled = Some(MailHandled {
                    at: now_ms(),
                    by: MailHandledBy::Autopilot,
                    agent_id: None,
                    agent_name: None,
                    reason: Some(reason),
                });
                store.save_mail(&current)?;
            }
        }
    }
    let arrived = if had_synced {
        fresh_ids
            .into_iter()
            .filter_map(|id| store.get_mail(&id).ok().flatten())
            .filter(|mail| mail.account_id == account.account.id && mail.unread && !mail.archived)
            .collect()
    } else {
        Vec::new()
    };
    store.set_last_sync(now_ms())?;
    Ok((fetched_count, arrived))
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
        MailError::Cancelled => (SyncFailureKind::Transient, SyncFailurePhase::Connect),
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
    use emc2_mail::{GmailOAuthOutcome, MockCall, MockTransport};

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

    fn values_with_ai_config(config: &AiSortConfig) -> BTreeMap<String, String> {
        let mut values = BTreeMap::new();
        values.insert(
            "ai_sort_config".into(),
            serde_json::to_string(config).expect("encode test config"),
        );
        values
    }

    #[test]
    fn connection_ai_settings_preserve_key_for_same_provider() {
        let mut config = AiSortConfig {
            provider: "typesafe".into(),
            api_key: Some("saved-key".into()),
            ..AiSortConfig::default()
        };
        let values = values_with_ai_config(&config);
        let saved = connection_ai_config(&values, "typesafe", None).expect("connection config");
        assert_eq!(saved.provider, "typesafe");
        assert_eq!(saved.api_key.as_deref(), Some("saved-key"));
        assert!(saved.enabled);
        assert_eq!(saved.endpoint, "https://api.typesafe.ai/v1/systemone");
        assert_eq!(saved.model, "jev-latest");

        config.provider = "typesafe".into();
        let values = values_with_ai_config(&config);
        let replaced = connection_ai_config(&values, "typesafe", Some(" replacement ".into()))
            .expect("replacement config");
        assert_eq!(replaced.api_key.as_deref(), Some("replacement"));
    }

    #[test]
    fn connection_ai_settings_clear_key_when_provider_changes_without_replacement() {
        let config = AiSortConfig {
            provider: "typesafe".into(),
            api_key: Some("saved-key".into()),
            ..AiSortConfig::default()
        };
        let values = values_with_ai_config(&config);
        let changed = connection_ai_config(&values, "openrouter", None).expect("changed config");
        assert_eq!(changed.provider, "openrouter");
        assert_eq!(changed.api_key, None);
        assert!(!changed.enabled);
        assert_eq!(
            changed.endpoint,
            "https://openrouter.ai/api/alpha/decisions"
        );
        assert_eq!(changed.model, "typesafe/jev-1.13");

        let replaced = connection_ai_config(&values, "vercel", Some("vercel-key".into()))
            .expect("replacement provider config");
        assert_eq!(replaced.provider, "vercel");
        assert_eq!(replaced.api_key.as_deref(), Some("vercel-key"));
        assert!(replaced.enabled);
        assert_eq!(
            replaced.endpoint,
            "https://ai-gateway.vercel.sh/typesafe/v1/systemone"
        );
        assert_eq!(replaced.model, "typesafe-ai/jev");
    }

    #[test]
    fn connection_ai_settings_reject_multiline_keys() {
        let values = BTreeMap::new();
        let error = connection_ai_config(&values, "typesafe", Some("one\ntwo".into()))
            .expect_err("multiline key rejected");
        assert!(error.0.contains("single-line credential"));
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
                username: Some("bridge-user".into()),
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
                | BackendEvent::ScopedActionFinished { .. }
                | BackendEvent::MailSaveFinished { .. }
                | BackendEvent::DraftSaveFinished { .. }
                | BackendEvent::ForwardFinished { .. }
                | BackendEvent::OutboxEnqueueFinished { .. }
                | BackendEvent::OutboxCancelFinished { .. }
                | BackendEvent::Notice { .. }
                | BackendEvent::OutboxUpdated(_)
                | BackendEvent::GmailOAuthCancelled
                | BackendEvent::McpStatus { .. }
                | BackendEvent::RemoteImageLoaded { .. }
                | BackendEvent::AiSortStatusUpdated(_)
                | BackendEvent::BackupExportFinished(_)
                | BackendEvent::BackupPreviewFinished(_)
                | BackendEvent::BackupImportFinished(_)
                | BackendEvent::SecretReadyForClipboard { .. }
                | BackendEvent::AgentGrantNotice(_)
                | BackendEvent::OpenCodeSetupFinished { .. }
                | BackendEvent::UpdateCheckFinished(_)
                | BackendEvent::NewMailArrived(_)
                | BackendEvent::LogoLoaded { .. }
                | BackendEvent::LogoSyncFinished(_)
                | BackendEvent::NotificationSoundFinished { .. }
                | BackendEvent::InvitationReplyFinished(_)
                | BackendEvent::CalendarMessageApplied(_)
                | BackendEvent::AttachmentDownloadFinished { .. }
                | BackendEvent::ContactImportFinished { .. }
                | BackendEvent::EventInvitationFinished(_)
                | BackendEvent::ProviderSearchFinished { .. }
                | BackendEvent::ConversationExpansionFinished { .. }
                | BackendEvent::OfferTimesFinished { .. }
                | BackendEvent::SentSyncFinished { .. }
                | BackendEvent::OpenedMailReadFinished { .. } => {}
            }
        }
        assert!(saw_connect);
        assert!(saw_started);
        assert!(saw_finished);
        let connected = store
            .list_accounts()
            .expect("list accounts")
            .into_iter()
            .find(|account| account.account.email == "bridge.test@example.org")
            .expect("connected account persisted");
        assert_eq!(
            connected.credentials.username.as_deref(),
            Some("bridge-user")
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
                source_draft_id: draft.id.clone(),
                source_revision: draft.revision,
                schedule_at: None,
            })
            .expect("send command accepted");
        let queue_deadline = std::time::Instant::now() + Duration::from_secs(4);
        let outbox_id = loop {
            if let Some(entry) = store
                .list_outbox()
                .expect("read outbox")
                .into_iter()
                .find(|entry| entry.status.source_draft_id == draft.id)
            {
                break entry.status.id;
            }
            assert!(
                std::time::Instant::now() < queue_deadline,
                "outbox entry was not queued"
            );
            thread::sleep(Duration::from_millis(25));
        };
        bridge
            .send(BackendCommand::SendOutboxNow(outbox_id.clone()))
            .expect("send-now command accepted");
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        loop {
            let state = store
                .get_outbox(&outbox_id)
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
                .get_outbox(&outbox_id)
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
                username: None,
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
                | BackendEvent::ScopedActionFinished { .. }
                | BackendEvent::GmailOAuthStarted { .. }
                | BackendEvent::MailSaveFinished { .. }
                | BackendEvent::DraftSaveFinished { .. }
                | BackendEvent::ForwardFinished { .. }
                | BackendEvent::OutboxEnqueueFinished { .. }
                | BackendEvent::OutboxCancelFinished { .. }
                | BackendEvent::Notice { .. }
                | BackendEvent::OutboxUpdated(_)
                | BackendEvent::GmailOAuthCancelled
                | BackendEvent::McpStatus { .. }
                | BackendEvent::RemoteImageLoaded { .. }
                | BackendEvent::AiSortStatusUpdated(_)
                | BackendEvent::BackupExportFinished(_)
                | BackendEvent::BackupPreviewFinished(_)
                | BackendEvent::BackupImportFinished(_)
                | BackendEvent::SecretReadyForClipboard { .. }
                | BackendEvent::AgentGrantNotice(_)
                | BackendEvent::OpenCodeSetupFinished { .. }
                | BackendEvent::UpdateCheckFinished(_)
                | BackendEvent::NewMailArrived(_)
                | BackendEvent::LogoLoaded { .. }
                | BackendEvent::LogoSyncFinished(_)
                | BackendEvent::NotificationSoundFinished { .. }
                | BackendEvent::InvitationReplyFinished(_)
                | BackendEvent::CalendarMessageApplied(_)
                | BackendEvent::AttachmentDownloadFinished { .. }
                | BackendEvent::ContactImportFinished { .. }
                | BackendEvent::EventInvitationFinished(_)
                | BackendEvent::ProviderSearchFinished { .. }
                | BackendEvent::ConversationExpansionFinished { .. }
                | BackendEvent::OfferTimesFinished { .. }
                | BackendEvent::SentSyncFinished { .. }
                | BackendEvent::OpenedMailReadFinished { .. } => {}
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
        scope: Option<String>,
        error: Option<String>,
        authorization_urls: Mutex<Vec<String>>,
        calendar_requests: Mutex<Vec<bool>>,
    }

    impl FakeGmailOAuth {
        fn success(email: &str, refresh_token: &str) -> Self {
            Self {
                email: email.into(),
                refresh_token: Some(refresh_token.into()),
                scope: None,
                error: None,
                authorization_urls: Mutex::new(Vec::new()),
                calendar_requests: Mutex::new(Vec::new()),
            }
        }

        fn cancelled() -> Self {
            Self {
                email: "unused@example.com".into(),
                refresh_token: None,
                scope: None,
                error: Some("Google sign-in was cancelled.".into()),
                authorization_urls: Mutex::new(Vec::new()),
                calendar_requests: Mutex::new(Vec::new()),
            }
        }
    }

    impl GmailOAuthConnector for FakeGmailOAuth {
        fn connect<'a>(
            &'a self,
            request: GmailOAuthRequest,
            on_authorization_url: Box<dyn FnOnce(String) + Send>,
        ) -> emc2_mail::provider::BoxFuture<'a, MailResult<GmailOAuthOutcome>> {
            Box::pin(async move {
                self.calendar_requests
                    .lock()
                    .expect("calendar request lock")
                    .push(request.calendar);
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
                        scope: self.scope.clone(),
                        refresh_token: self.refresh_token.clone(),
                    })
                }
            })
        }
    }

    struct PendingGmailOAuth {
        started: Arc<AtomicBool>,
        dropped: Arc<AtomicBool>,
    }

    impl PendingGmailOAuth {
        fn new() -> Self {
            Self {
                started: Arc::new(AtomicBool::new(false)),
                dropped: Arc::new(AtomicBool::new(false)),
            }
        }
    }

    struct GmailOAuthDropObserver(Arc<AtomicBool>);

    impl Drop for GmailOAuthDropObserver {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    impl GmailOAuthConnector for PendingGmailOAuth {
        fn connect<'a>(
            &'a self,
            _request: GmailOAuthRequest,
            on_authorization_url: Box<dyn FnOnce(String) + Send>,
        ) -> emc2_mail::provider::BoxFuture<'a, MailResult<GmailOAuthOutcome>> {
            Box::pin(async move {
                on_authorization_url(
                    "https://accounts.google.com/o/oauth2/v2/auth?synthetic=1".into(),
                );
                self.started.store(true, Ordering::SeqCst);
                let _drop_observer = GmailOAuthDropObserver(Arc::clone(&self.dropped));
                std::future::pending::<MailResult<GmailOAuthOutcome>>().await
            })
        }
    }

    struct ReusedGrantGmailOAuth;

    impl GmailOAuthConnector for ReusedGrantGmailOAuth {
        fn connect<'a>(
            &'a self,
            request: GmailOAuthRequest,
            on_authorization_url: Box<dyn FnOnce(String) + Send>,
        ) -> emc2_mail::provider::BoxFuture<'a, MailResult<GmailOAuthOutcome>> {
            Box::pin(async move {
                on_authorization_url(
                    "https://accounts.google.com/o/oauth2/v2/auth?synthetic=1".into(),
                );
                Ok(GmailOAuthOutcome {
                    email: request
                        .login_hint
                        .unwrap_or_else(|| "owner@gmail.com".into()),
                    scope: None,
                    refresh_token: request.existing_refresh_token,
                })
            })
        }
    }

    fn empty_store(name: &str) -> (Arc<MailStore>, PathBuf) {
        let dir = test_profile(name);
        let (key, _) = resolve_data_key(&dir, None).expect("create test key");
        let store = Arc::new(MailStore::open_with_key(&dir, key).expect("open test store"));
        (store, dir)
    }

    fn synthetic_oauth_config() -> GoogleOAuthConfig {
        GoogleOAuthConfig {
            client_id: "synthetic-client.apps.googleusercontent.com".into(),
            client_secret: Some("synthetic-client-secret".into()),
        }
    }

    fn gmail_command_with_email(email: &str) -> BackendCommand {
        BackendCommand::ConnectAccount {
            provider: Provider::Gmail,
            email: email.into(),
            name: Some("Owner".into()),
            password: None,
            username: None,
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

    fn gmail_command() -> BackendCommand {
        gmail_command_with_email("owner@gmail.com")
    }

    fn completion_event_sink() -> (EventSink, mpsc::Receiver<BackendEvent>) {
        let (events, receiver) = mpsc::channel();
        (
            EventSink {
                events,
                waker: Arc::new(Mutex::new(None)),
            },
            receiver,
        )
    }

    fn completion_service(store: &Arc<MailStore>) -> Arc<MailService> {
        let transport: Arc<dyn MailTransport> = Arc::new(MockTransport::new());
        Arc::new(MailService::new_shared(Arc::clone(store), transport))
    }

    fn gmail_stored_account(id: &str, email: &str, refresh_token: &str) -> StoredAccount {
        StoredAccount {
            account: Account {
                id: id.into(),
                email: email.into(),
                name: Some("Owner".into()),
                provider: Provider::Gmail,
                error: None,
                sync_failure: None,
                sync_warning: None,
                sync_status: None,
            },
            has_synced: Some(true),
            credentials: AccountCredentials {
                refresh_token: Some(refresh_token.into()),
                ..AccountCredentials::default()
            },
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
                | BackendEvent::ScopedActionFinished { .. }
                | BackendEvent::MailSaveFinished { .. }
                | BackendEvent::DraftSaveFinished { .. }
                | BackendEvent::ForwardFinished { .. }
                | BackendEvent::OutboxEnqueueFinished { .. }
                | BackendEvent::OutboxCancelFinished { .. }
                | BackendEvent::OutboxUpdated(_)
                | BackendEvent::GmailOAuthCancelled
                | BackendEvent::McpStatus { .. }
                | BackendEvent::RemoteImageLoaded { .. }
                | BackendEvent::AiSortStatusUpdated(_)
                | BackendEvent::BackupExportFinished(_)
                | BackendEvent::BackupPreviewFinished(_)
                | BackendEvent::BackupImportFinished(_)
                | BackendEvent::SecretReadyForClipboard { .. }
                | BackendEvent::AgentGrantNotice(_)
                | BackendEvent::OpenCodeSetupFinished { .. }
                | BackendEvent::UpdateCheckFinished(_)
                | BackendEvent::NewMailArrived(_)
                | BackendEvent::LogoLoaded { .. }
                | BackendEvent::LogoSyncFinished(_)
                | BackendEvent::NotificationSoundFinished { .. }
                | BackendEvent::InvitationReplyFinished(_)
                | BackendEvent::CalendarMessageApplied(_)
                | BackendEvent::AttachmentDownloadFinished { .. }
                | BackendEvent::ContactImportFinished { .. }
                | BackendEvent::EventInvitationFinished(_)
                | BackendEvent::ProviderSearchFinished { .. }
                | BackendEvent::ConversationExpansionFinished { .. }
                | BackendEvent::OfferTimesFinished { .. }
                | BackendEvent::SentSyncFinished { .. }
                | BackendEvent::OpenedMailReadFinished { .. } => {}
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
                | BackendEvent::ScopedActionFinished { .. }
                | BackendEvent::GmailOAuthStarted { .. }
                | BackendEvent::MailSaveFinished { .. }
                | BackendEvent::DraftSaveFinished { .. }
                | BackendEvent::ForwardFinished { .. }
                | BackendEvent::OutboxEnqueueFinished { .. }
                | BackendEvent::OutboxCancelFinished { .. }
                | BackendEvent::Notice { .. }
                | BackendEvent::OutboxUpdated(_)
                | BackendEvent::GmailOAuthCancelled
                | BackendEvent::McpStatus { .. }
                | BackendEvent::RemoteImageLoaded { .. }
                | BackendEvent::AiSortStatusUpdated(_)
                | BackendEvent::BackupExportFinished(_)
                | BackendEvent::BackupPreviewFinished(_)
                | BackendEvent::BackupImportFinished(_)
                | BackendEvent::SecretReadyForClipboard { .. }
                | BackendEvent::AgentGrantNotice(_)
                | BackendEvent::OpenCodeSetupFinished { .. }
                | BackendEvent::UpdateCheckFinished(_)
                | BackendEvent::NewMailArrived(_)
                | BackendEvent::LogoLoaded { .. }
                | BackendEvent::LogoSyncFinished(_)
                | BackendEvent::NotificationSoundFinished { .. }
                | BackendEvent::InvitationReplyFinished(_)
                | BackendEvent::CalendarMessageApplied(_)
                | BackendEvent::AttachmentDownloadFinished { .. }
                | BackendEvent::ContactImportFinished { .. }
                | BackendEvent::EventInvitationFinished(_)
                | BackendEvent::ProviderSearchFinished { .. }
                | BackendEvent::ConversationExpansionFinished { .. }
                | BackendEvent::OfferTimesFinished { .. }
                | BackendEvent::SentSyncFinished { .. }
                | BackendEvent::OpenedMailReadFinished { .. } => {}
            }
        }

        let error = connect_error.expect("cancel error");
        assert!(error.contains("cancelled"), "{error}");
        assert!(!sync_started);
        assert!(store.list_accounts().expect("list accounts").is_empty());
    }

    #[test]
    fn cancel_gmail_oauth_aborts_pending_connector_without_success() {
        let (store, dir) = empty_store("gmail-oauth-explicit-cancel");
        let oauth = Arc::new(PendingGmailOAuth::new());
        let bridge = BackendBridge::with_shared_store_and_oauth(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
            oauth.clone(),
        );
        bridge
            .send(gmail_command())
            .expect("connect command accepted");
        wait_until(
            || oauth.started.load(Ordering::SeqCst),
            "pending OAuth connector did not start",
        );

        bridge
            .send(BackendCommand::CancelGmailOAuth)
            .expect("cancel command accepted");
        wait_until(
            || oauth.dropped.load(Ordering::SeqCst),
            "pending OAuth connector future was not dropped",
        );

        let mut saw_cancelled = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while !saw_cancelled {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "OAuth cancellation did not finish");
            let Some(event) = bridge.recv_event(remaining) else {
                break;
            };
            assert!(
                !matches!(&event, BackendEvent::ConnectAccountFinished { error: None }),
                "cancelled OAuth emitted a misleading success"
            );
            saw_cancelled = matches!(&event, BackendEvent::GmailOAuthCancelled);
        }
        assert!(saw_cancelled, "OAuth cancellation event missing");
        assert!(store.list_accounts().expect("list accounts").is_empty());
        thread::sleep(Duration::from_millis(75));
        for event in bridge.drain_events() {
            assert!(
                !matches!(event, BackendEvent::ConnectAccountFinished { error: None }),
                "cancelled OAuth emitted a misleading success"
            );
        }
    }

    #[test]
    fn connect_google_calendar_uses_targeted_calendar_oauth() {
        let (store, dir) = empty_store("google-calendar-targeted-oauth");
        store
            .save_account(&gmail_stored_account(
                "acct-gmail",
                "owner@gmail.com",
                "existing-refresh-token",
            ))
            .expect("save Gmail account");
        store
            .save_config(&BTreeMap::from([
                (
                    GOOGLE_CLIENT_ID_KEY.into(),
                    "synthetic-client.apps.googleusercontent.com".into(),
                ),
                (
                    GOOGLE_CLIENT_SECRET_KEY.into(),
                    "synthetic-client-secret".into(),
                ),
            ]))
            .expect("save OAuth config");
        let mut oauth = FakeGmailOAuth::success("owner@gmail.com", "synthetic-refresh-token");
        oauth.scope = Some(format!(
            "https://www.googleapis.com/auth/gmail.modify {} {}",
            emc2_core::GOOGLE_CALENDAR_EVENT_SCOPES.join(" "),
            emc2_core::GOOGLE_CALENDAR_FREEBUSY_SCOPE
        ));
        let oauth = Arc::new(oauth);
        let bridge = BackendBridge::with_shared_store_and_oauth(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
            oauth.clone(),
        );

        bridge
            .send(BackendCommand::ConnectGoogleCalendar("acct-gmail".into()))
            .expect("calendar connect command accepted");
        wait_until(
            || {
                store
                    .get_record::<emc2_core::GoogleCalendarConnection>(
                        "googleCalendar",
                        "acct-gmail",
                    )
                    .ok()
                    .flatten()
                    .is_some_and(|connection| connection.access)
            },
            "Google Calendar access was not saved",
        );
        assert_eq!(
            oauth
                .calendar_requests
                .lock()
                .expect("request lock")
                .as_slice(),
            &[true]
        );
    }

    #[test]
    fn removing_account_cancels_active_gmail_oauth() {
        let (store, dir) = synthetic_store("remove-account-cancels-oauth");
        let oauth = Arc::new(PendingGmailOAuth::new());
        let bridge = BackendBridge::with_shared_store_and_oauth(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
            oauth.clone(),
        );
        bridge
            .send(gmail_command_with_email("alex.morgan@example.com"))
            .expect("connect command accepted");
        wait_until(
            || oauth.started.load(Ordering::SeqCst),
            "pending OAuth connector did not start",
        );

        bridge
            .send(BackendCommand::RemoveAccount("acct-work".into()))
            .expect("remove command accepted");
        wait_until(
            || {
                store
                    .get_account("acct-work")
                    .expect("read account")
                    .is_none()
            },
            "account was not removed",
        );
        wait_until(
            || oauth.dropped.load(Ordering::SeqCst),
            "account removal did not drop the OAuth connector future",
        );
        thread::sleep(Duration::from_millis(75));
        assert!(
            store
                .list_accounts()
                .expect("list accounts")
                .iter()
                .all(|account| {
                    !(account.account.provider == Provider::Gmail
                        && account.account.email == "alex.morgan@example.com")
                }),
            "removed Gmail account was resurrected"
        );
        for event in bridge.drain_events() {
            assert!(
                !matches!(event, BackendEvent::ConnectAccountFinished { error: None }),
                "cancelled removal-time OAuth emitted a misleading success"
            );
        }
    }

    #[tokio::test]
    async fn cancelled_late_gmail_completion_does_not_save_or_emit_success() {
        let (store, _dir) = empty_store("gmail-oauth-late-cancel");
        let (sink, receiver) = completion_event_sink();
        let flow_state = Arc::new(GmailOAuthFlowState::new());
        flow_state.cancelled.store(true, Ordering::SeqCst);

        let result = complete_gmail_oauth(
            Arc::clone(&store),
            completion_service(&store),
            sink,
            Arc::new(Mutex::new(None)),
            Arc::new(FakeGmailOAuth::success(
                "owner@gmail.com",
                "synthetic-refresh-token",
            )),
            Some("owner@gmail.com".into()),
            Some("Owner".into()),
            synthetic_oauth_config(),
            None,
            None,
            None,
            false,
            flow_state,
        )
        .await;

        assert!(matches!(result, Ok(GmailOAuthCompletion::Cancelled)));
        assert!(store.list_accounts().expect("list accounts").is_empty());
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            events.push(event);
        }
        assert!(
            events.iter().all(|event| !matches!(
                event,
                BackendEvent::ConnectAccountFinished { error: None }
            )),
            "late-cancelled OAuth emitted a misleading success"
        );
    }

    #[tokio::test]
    async fn removed_reconsent_target_blocks_late_gmail_completion() {
        let (store, _dir) = empty_store("gmail-oauth-removed-reconsent-target");
        store
            .save_account(&gmail_stored_account(
                "acct-gmail",
                "owner@gmail.com",
                "existing-refresh-token",
            ))
            .expect("save re-consent target");
        assert!(store.delete_account("acct-gmail").expect("delete target"));
        let (sink, _receiver) = completion_event_sink();

        let result = complete_gmail_oauth(
            Arc::clone(&store),
            completion_service(&store),
            sink,
            Arc::new(Mutex::new(None)),
            Arc::new(ReusedGrantGmailOAuth),
            Some("owner@gmail.com".into()),
            Some("Owner".into()),
            synthetic_oauth_config(),
            None,
            Some("acct-gmail".into()),
            Some("existing-refresh-token".into()),
            false,
            Arc::new(GmailOAuthFlowState::new()),
        )
        .await;

        let error = result.expect_err("removed target must not be resurrected");
        assert!(
            error.contains("removed before Google sign-in completed"),
            "{error}"
        );
        assert!(store.list_accounts().expect("list accounts").is_empty());
    }

    #[tokio::test]
    async fn calendar_gmail_completion_records_exact_calendar_access() {
        let (store, _dir) = empty_store("gmail-calendar-oauth-access");
        let (sink, _receiver) = completion_event_sink();
        let mut oauth = FakeGmailOAuth::success("owner@gmail.com", "synthetic-refresh-token");
        let scope = format!(
            "https://www.googleapis.com/auth/gmail.modify {} {}",
            emc2_core::GOOGLE_CALENDAR_EVENT_SCOPES.join(" "),
            emc2_core::GOOGLE_CALENDAR_FREEBUSY_SCOPE
        );
        oauth.scope = Some(scope);

        let result = complete_gmail_oauth(
            Arc::clone(&store),
            completion_service(&store),
            sink,
            Arc::new(Mutex::new(None)),
            Arc::new(oauth),
            Some("owner@gmail.com".into()),
            Some("Owner".into()),
            synthetic_oauth_config(),
            None,
            None,
            None,
            true,
            Arc::new(GmailOAuthFlowState::new()),
        )
        .await;

        assert!(matches!(result, Ok(GmailOAuthCompletion::Connected { .. })));
        let connection: emc2_core::GoogleCalendarConnection = store
            .get_record("googleCalendar", "acct-local-1")
            .expect("read calendar connection")
            .expect("calendar connection saved");
        assert!(connection.access);
        assert!(connection.free_busy_access);
        assert_eq!(connection.error, None);
        assert!(connection.calendars.is_empty());
    }

    #[tokio::test]
    async fn ordinary_gmail_reconnect_marks_calendar_access_needs_consent() {
        let (store, _dir) = empty_store("gmail-reconnect-calendar-scope-loss");
        store
            .put_record(
                "googleCalendar",
                "acct-local-1",
                &emc2_core::GoogleCalendarConnection {
                    account_id: "acct-local-1".into(),
                    access: true,
                    free_busy_access: true,
                    generation: "old-generation".into(),
                    calendars: vec![emc2_core::GoogleCalendarInfo {
                        id: "primary".into(),
                        name: "Private calendar".into(),
                        selected: true,
                    }],
                    selected_ids: Some(vec!["primary".into()]),
                    error: None,
                },
            )
            .expect("save old calendar access");
        let (sink, _receiver) = completion_event_sink();

        let result = complete_gmail_oauth(
            Arc::clone(&store),
            completion_service(&store),
            sink,
            Arc::new(Mutex::new(None)),
            Arc::new(FakeGmailOAuth::success(
                "owner@gmail.com",
                "synthetic-refresh-token",
            )),
            Some("owner@gmail.com".into()),
            Some("Owner".into()),
            synthetic_oauth_config(),
            None,
            None,
            None,
            false,
            Arc::new(GmailOAuthFlowState::new()),
        )
        .await;

        assert!(matches!(result, Ok(GmailOAuthCompletion::Connected { .. })));
        let connection: emc2_core::GoogleCalendarConnection = store
            .get_record("googleCalendar", "acct-local-1")
            .expect("read calendar connection")
            .expect("calendar connection retained");
        assert!(!connection.access);
        assert!(!connection.free_busy_access);
        assert_eq!(
            connection.error,
            Some(emc2_core::GoogleCalendarError::NeedsConsent)
        );
        assert_eq!(connection.calendars.len(), 1);
        assert_eq!(connection.selected_ids, Some(vec!["primary".into()]));
        assert_ne!(connection.generation, "old-generation");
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
                username: None,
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
                | BackendEvent::ScopedActionFinished { .. }
                | BackendEvent::GmailOAuthStarted { .. }
                | BackendEvent::MailSaveFinished { .. }
                | BackendEvent::DraftSaveFinished { .. }
                | BackendEvent::ForwardFinished { .. }
                | BackendEvent::OutboxEnqueueFinished { .. }
                | BackendEvent::OutboxCancelFinished { .. }
                | BackendEvent::Notice { .. }
                | BackendEvent::OutboxUpdated(_)
                | BackendEvent::GmailOAuthCancelled
                | BackendEvent::McpStatus { .. }
                | BackendEvent::RemoteImageLoaded { .. }
                | BackendEvent::AiSortStatusUpdated(_)
                | BackendEvent::BackupExportFinished(_)
                | BackendEvent::BackupPreviewFinished(_)
                | BackendEvent::BackupImportFinished(_)
                | BackendEvent::SecretReadyForClipboard { .. }
                | BackendEvent::AgentGrantNotice(_)
                | BackendEvent::OpenCodeSetupFinished { .. }
                | BackendEvent::UpdateCheckFinished(_)
                | BackendEvent::NewMailArrived(_)
                | BackendEvent::LogoLoaded { .. }
                | BackendEvent::LogoSyncFinished(_)
                | BackendEvent::NotificationSoundFinished { .. }
                | BackendEvent::InvitationReplyFinished(_)
                | BackendEvent::CalendarMessageApplied(_)
                | BackendEvent::AttachmentDownloadFinished { .. }
                | BackendEvent::ContactImportFinished { .. }
                | BackendEvent::EventInvitationFinished(_)
                | BackendEvent::ProviderSearchFinished { .. }
                | BackendEvent::ConversationExpansionFinished { .. }
                | BackendEvent::OfferTimesFinished { .. }
                | BackendEvent::SentSyncFinished { .. }
                | BackendEvent::OpenedMailReadFinished { .. } => {}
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

    fn backend_draft_content(subject: &str) -> DraftContent {
        DraftContent {
            html: None,
            invitation: None,
            cc: Some(vec!["cc@example.test".into()]),
            bcc: Some(vec!["hidden@example.test".into()]),
            attachments: None,
            to: vec!["person@example.test".into()],
            subject: subject.into(),
            body: "Synthetic body".into(),
            in_reply_to: None,
            thread_id: None,
            references: None,
            send_unknown: None,
        }
    }

    fn first_account_id(store: &MailStore) -> String {
        store
            .list_accounts()
            .expect("accounts")
            .first()
            .expect("account")
            .account
            .id
            .clone()
    }

    fn wait_until(mut check: impl FnMut() -> bool, message: &str) {
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while !check() {
            assert!(std::time::Instant::now() < deadline, "{message}");
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn expect_backend_error(bridge: &BackendBridge, needle: &str) {
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(
                !remaining.is_zero(),
                "backend error was not reported: {needle}"
            );
            let Some(event) = bridge.recv_event(remaining) else {
                continue;
            };
            let message = match event {
                BackendEvent::Notice {
                    kind: ToastKind::Error,
                    message,
                } => Some(message),
                BackendEvent::DraftSaveFinished {
                    result: Err(message),
                    ..
                }
                | BackendEvent::OutboxEnqueueFinished {
                    result: Err(message),
                    ..
                }
                | BackendEvent::OutboxCancelFinished {
                    result: Err(message),
                    ..
                } => Some(message),
                _ => None,
            };
            if message.is_some_and(|message| message.contains(needle)) {
                return;
            }
        }
    }

    fn send_command(account_id: &str, draft: &Draft, schedule_at: Option<i64>) -> BackendCommand {
        BackendCommand::SendMail {
            outbox_id: format!("client-outbox-{}", uuid::Uuid::new_v4()),
            account_id: account_id.into(),
            content: draft.content(),
            source_draft_id: draft.id.clone(),
            source_revision: draft.revision,
            schedule_at,
        }
    }

    #[test]
    fn checked_draft_save_enforces_revision_and_content_validation() {
        let (store, dir) = synthetic_store("checked-draft-save");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let account_id = first_account_id(&store);
        let draft = store
            .create_draft(&account_id, backend_draft_content("Checked draft"))
            .expect("create draft");
        let mut updated = draft.content();
        updated.subject = "Checked draft updated".into();

        bridge
            .send(BackendCommand::SaveDraftChecked {
                account_id: account_id.clone(),
                draft_id: draft.id.clone(),
                content: updated.clone(),
                expected_revision: draft.revision + 9,
            })
            .expect("stale save command accepted");
        expect_backend_error(&bridge, "changed before the write");
        assert_eq!(
            store
                .get_draft(&account_id, &draft.id)
                .expect("read draft")
                .expect("draft exists")
                .revision,
            draft.revision
        );

        bridge
            .send(BackendCommand::SaveDraftChecked {
                account_id: account_id.clone(),
                draft_id: draft.id.clone(),
                content: updated,
                expected_revision: draft.revision,
            })
            .expect("valid save command accepted");
        wait_until(
            || {
                store
                    .get_draft(&account_id, &draft.id)
                    .expect("read draft")
                    .is_some_and(|saved| saved.revision == draft.revision + 1)
            },
            "checked draft save was not committed",
        );

        let saved = store
            .get_draft(&account_id, &draft.id)
            .expect("read draft")
            .expect("draft exists");
        let mut invalid = saved.content();
        invalid.subject = "x".repeat(999);
        bridge
            .send(BackendCommand::SaveDraftChecked {
                account_id: account_id.clone(),
                draft_id: draft.id.clone(),
                content: invalid,
                expected_revision: saved.revision,
            })
            .expect("invalid save command accepted");
        expect_backend_error(&bridge, "Invalid draft request");
        assert_eq!(
            store
                .get_draft(&account_id, &draft.id)
                .expect("read draft")
                .expect("draft exists")
                .subject,
            "Checked draft updated"
        );
    }

    #[test]
    fn checked_draft_delete_requires_unknown_confirmation() {
        let (store, dir) = synthetic_store("checked-draft-delete");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let account_id = first_account_id(&store);
        let mut content = backend_draft_content("Unknown send");
        content.send_unknown = Some(true);
        let draft = store
            .create_draft(&account_id, content)
            .expect("create draft");

        bridge
            .send(BackendCommand::DeleteDraftChecked {
                account_id: account_id.clone(),
                draft_id: draft.id.clone(),
                expected_revision: draft.revision,
                confirm_unknown: false,
            })
            .expect("unconfirmed delete command accepted");
        expect_backend_error(&bridge, "Confirm discarding");
        assert!(
            store
                .get_draft(&account_id, &draft.id)
                .expect("read draft")
                .is_some()
        );

        bridge
            .send(BackendCommand::DeleteDraftChecked {
                account_id: account_id.clone(),
                draft_id: draft.id.clone(),
                expected_revision: draft.revision,
                confirm_unknown: true,
            })
            .expect("confirmed delete command accepted");
        wait_until(
            || {
                store
                    .get_draft(&account_id, &draft.id)
                    .expect("read draft")
                    .is_none()
            },
            "confirmed draft delete was not committed",
        );
    }

    #[test]
    fn send_mail_binds_saved_source_revision_and_reuses_idempotent_entry() {
        let (store, dir) = synthetic_store("outbox-idempotent");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let account_id = first_account_id(&store);
        let draft = store
            .create_draft(&account_id, backend_draft_content("Idempotent send"))
            .expect("create draft");
        let command = send_command(&account_id, &draft, None);
        bridge
            .send(command.clone())
            .expect("queue command accepted");
        wait_until(
            || store.list_outbox().expect("read outbox").len() == 1,
            "outbox entry was not queued",
        );
        let queued = store.list_outbox().expect("read outbox")[0].status.clone();
        assert_eq!(queued.source_draft_id, draft.id);
        assert_eq!(queued.source_revision, draft.revision);
        assert_eq!(queued.account_id, account_id);

        bridge
            .send(command)
            .expect("duplicate queue command accepted");
        let mut stale = send_command(&account_id, &draft, None);
        if let BackendCommand::SendMail {
            source_revision, ..
        } = &mut stale
        {
            *source_revision += 1;
        }
        bridge.send(stale).expect("stale queue command accepted");
        expect_backend_error(&bridge, "changed before the write");
        let entries = store.list_outbox().expect("read outbox");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].status.id, queued.id);
    }

    #[test]
    fn send_outbox_now_uses_service_and_records_bcc_recipients() {
        let (store, dir) = synthetic_store("send-now-recipients");
        let transport = Arc::new(MockTransport::new());
        transport.push_send_result(Ok(emc2_mail::SendResult {
            message_id: Some("synthetic-message".into()),
            sent_copy_warning: Some("Sent copy failed. Do not resend.".into()),
        }));
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        let account_id = first_account_id(&store);
        let draft = store
            .create_draft(&account_id, backend_draft_content("Recipient memory"))
            .expect("create draft");
        bridge
            .send(send_command(&account_id, &draft, None))
            .expect("queue command accepted");
        wait_until(
            || store.list_outbox().expect("read outbox").len() == 1,
            "outbox entry was not queued",
        );
        let outbox_id = store.list_outbox().expect("read outbox")[0]
            .status
            .id
            .clone();
        bridge
            .send(BackendCommand::SendOutboxNow(outbox_id.clone()))
            .expect("send-now command accepted");
        wait_until(
            || {
                store
                    .get_outbox(&outbox_id)
                    .expect("read outbox")
                    .is_some_and(|entry| entry.status.state == OutboxState::Sent)
            },
            "outbox entry was not sent",
        );
        let entry = store
            .get_outbox(&outbox_id)
            .expect("read outbox")
            .expect("outbox exists");
        assert_eq!(
            entry.status.warning.as_deref(),
            Some("Sent copy failed. Do not resend.")
        );
        assert!(
            store
                .get_draft(&account_id, &draft.id)
                .expect("read draft")
                .is_none(),
            "sent source draft is removed"
        );
        wait_until(
            || {
                let recipients = store
                    .list_recent_recipients(Some(&account_id))
                    .expect("recent recipients");
                [
                    "person@example.test",
                    "cc@example.test",
                    "hidden@example.test",
                ]
                .into_iter()
                .all(|expected| {
                    recipients
                        .iter()
                        .any(|recipient| recipient.email == expected)
                })
            },
            "recent recipients did not include all message recipients",
        );
        assert_eq!(
            transport
                .calls()
                .iter()
                .filter(|call| matches!(call, emc2_mail::MockCall::Send { .. }))
                .count(),
            1
        );
    }

    #[test]
    fn reschedule_and_discard_outbox_commands_use_store_state_machine() {
        let (store, dir) = synthetic_store("outbox-reschedule-discard");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let account_id = first_account_id(&store);
        let draft = store
            .create_draft(&account_id, backend_draft_content("Scheduled review"))
            .expect("create draft");
        let schedule_at = now_ms() + 60_000;
        bridge
            .send(send_command(&account_id, &draft, Some(schedule_at)))
            .expect("schedule command accepted");
        wait_until(
            || store.list_outbox().expect("read outbox").len() == 1,
            "scheduled entry was not queued",
        );
        let outbox_id = store.list_outbox().expect("read outbox")[0]
            .status
            .id
            .clone();
        assert_eq!(store.recover_pending_on_restart().expect("hold"), 1);
        let rescheduled_at = schedule_at + 60_000;
        bridge
            .send(BackendCommand::RescheduleOutbox {
                id: outbox_id.clone(),
                schedule_at: rescheduled_at,
            })
            .expect("reschedule command accepted");
        wait_until(
            || {
                store
                    .get_outbox(&outbox_id)
                    .expect("read outbox")
                    .is_some_and(|entry| {
                        !entry.status.review
                            && entry.status.due_at == rescheduled_at
                            && entry.status.scheduled_for == Some(rescheduled_at)
                    })
            },
            "reschedule was not committed",
        );
        let entry = store
            .get_outbox(&outbox_id)
            .expect("read outbox")
            .expect("outbox exists");
        assert_eq!(entry.draft.subject, "Scheduled review");
        assert_eq!(entry.payload.subject, "Scheduled review");

        bridge
            .send(BackendCommand::DiscardOutbox {
                id: outbox_id.clone(),
                confirm_unknown: false,
            })
            .expect("discard command accepted");
        wait_until(
            || store.get_outbox(&outbox_id).expect("read outbox").is_none(),
            "discard was not committed",
        );
        assert!(
            store
                .get_draft(&account_id, &draft.id)
                .expect("read draft")
                .is_none(),
            "discard removes the unsent source draft"
        );
    }

    #[test]
    fn discard_outbox_unknown_requires_explicit_confirmation() {
        let (store, dir) = synthetic_store("outbox-discard-unknown");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let account_id = first_account_id(&store);
        let draft = store
            .create_draft(&account_id, backend_draft_content("Unknown discard"))
            .expect("create draft");
        let schedule_at = now_ms() + 60_000;
        bridge
            .send(send_command(&account_id, &draft, Some(schedule_at)))
            .expect("queue command accepted");
        wait_until(
            || store.list_outbox().expect("read outbox").len() == 1,
            "outbox entry was not queued",
        );
        let outbox_id = store.list_outbox().expect("read outbox")[0]
            .status
            .id
            .clone();
        store
            .mark_outbox_submitting(&outbox_id)
            .expect("mark submitting");
        store
            .mark_outbox_unknown(&outbox_id, Some("synthetic uncertain send".into()))
            .expect("mark unknown");

        bridge
            .send(BackendCommand::DiscardOutbox {
                id: outbox_id.clone(),
                confirm_unknown: false,
            })
            .expect("unconfirmed discard command accepted");
        expect_backend_error(&bridge, "Confirm discarding");
        assert!(store.get_outbox(&outbox_id).expect("read outbox").is_some());

        bridge
            .send(BackendCommand::DiscardOutbox {
                id: outbox_id.clone(),
                confirm_unknown: true,
            })
            .expect("confirmed discard command accepted");
        wait_until(
            || store.get_outbox(&outbox_id).expect("read outbox").is_none(),
            "confirmed unknown discard was not committed",
        );
    }

    fn normal_heartbeat(
        sequence: u64,
        wall_ms: i64,
        cumulative_monotonic_ms: u128,
    ) -> OutboxHeartbeat {
        heartbeat_with_anomalies(
            sequence,
            wall_ms,
            cumulative_monotonic_ms,
            OutboxHeartbeatAnomalies::default(),
        )
    }

    fn heartbeat_with_anomalies(
        sequence: u64,
        wall_ms: i64,
        cumulative_monotonic_ms: u128,
        cumulative_anomalies: OutboxHeartbeatAnomalies,
    ) -> OutboxHeartbeat {
        OutboxHeartbeat {
            sequence,
            wall_ms,
            cumulative_monotonic_ms,
            cumulative_anomalies,
        }
    }

    fn assert_coalesced_anomaly_requires_review(
        cumulative_anomalies: OutboxHeartbeatAnomalies,
        wall_ms: i64,
        cumulative_monotonic_ms: u128,
    ) {
        let mut monitor = OutboxHeartbeatMonitor::default();
        assert!(!monitor.observe(normal_heartbeat(1, 10_250, 250)));
        assert!(monitor.observe(heartbeat_with_anomalies(
            6,
            wall_ms,
            cumulative_monotonic_ms,
            cumulative_anomalies,
        )));
        assert!(!monitor.observe(heartbeat_with_anomalies(
            7,
            wall_ms + 250,
            cumulative_monotonic_ms + 250,
            cumulative_anomalies,
        )));
    }

    #[test]
    fn outbox_tick_classification_covers_clock_and_cadence_anomalies() {
        assert_eq!(classify_outbox_tick(250, 250), OutboxTickAnomaly::default());
        assert_eq!(
            classify_outbox_tick(2_000, 2_000),
            OutboxTickAnomaly::default()
        );

        let stalled = classify_outbox_tick(2_001, 2_001);
        assert!(stalled.producer_stall);
        assert!(!stalled.wall_monotonic_divergence);

        let backwards = classify_outbox_tick(-1, 250);
        assert!(backwards.backwards_wall);
        assert!(!backwards.producer_stall);

        let wall_jump = classify_outbox_tick(2_300, 250);
        assert!(wall_jump.wall_monotonic_divergence);
        assert!(!wall_jump.producer_stall);

        let monotonic_stall = classify_outbox_tick(250, 2_300);
        assert!(monotonic_stall.producer_stall);
        assert!(monotonic_stall.wall_monotonic_divergence);
    }

    #[test]
    fn producer_anomaly_counts_remain_cumulative_across_normal_ticks() {
        let mut anomalies = OutboxHeartbeatAnomalies::default();
        anomalies.record(classify_outbox_tick(-1, 250));
        assert_eq!(anomalies.wall_regressions, 1);
        anomalies.record(classify_outbox_tick(250, 250));
        assert_eq!(anomalies.wall_regressions, 1);
        assert!(anomalies.increased_since(OutboxHeartbeatAnomalies::default()));

        anomalies.record(classify_outbox_tick(2_001, 2_001));
        assert_eq!(anomalies.producer_stalls, 1);
        anomalies.record(classify_outbox_tick(2_300, 250));
        assert_eq!(anomalies.wall_monotonic_divergences, 1);
    }

    #[test]
    fn producer_ticks_carry_sequence_absolute_time_and_cumulative_anomalies() {
        let mut producer = OutboxHeartbeatProducer::new(10_000);
        let first = producer.tick(10_250, 250);
        assert_eq!(first.sequence, 1);
        assert_eq!(first.wall_ms, 10_250);
        assert_eq!(first.cumulative_monotonic_ms, 250);
        assert_eq!(
            first.cumulative_anomalies,
            OutboxHeartbeatAnomalies::default()
        );

        let stalled = producer.tick(12_500, 2_500);
        assert_eq!(stalled.sequence, 2);
        assert_eq!(stalled.cumulative_anomalies.producer_stalls, 1);
        assert_eq!(stalled.cumulative_anomalies.wall_monotonic_divergences, 0);

        let normal = producer.tick(12_750, 2_750);
        assert_eq!(normal.sequence, 3);
        assert_eq!(normal.cumulative_anomalies.producer_stalls, 1);
        assert!(
            normal
                .cumulative_anomalies
                .increased_since(first.cumulative_anomalies)
        );

        let backwards = producer.tick(11_000, 3_000);
        assert_eq!(backwards.cumulative_anomalies.wall_regressions, 1);
    }

    #[test]
    fn normal_heartbeat_cadence_does_not_require_review() {
        let mut monitor = OutboxHeartbeatMonitor::default();
        for sequence in 1..=8u64 {
            assert!(!monitor.observe(normal_heartbeat(
                sequence,
                10_000 + (sequence as i64 * 250),
                sequence as u128 * 250,
            )));
        }
    }

    #[test]
    fn consumer_starvation_with_continuing_heartbeats_does_not_require_review() {
        let mut producer = OutboxHeartbeatProducer::new(10_000);
        let mut monitor = OutboxHeartbeatMonitor::default();
        let first = producer.tick(10_250, 250);
        assert!(!monitor.observe(first));

        let mut latest = first;
        for sequence in 2..=40u64 {
            latest = producer.tick(10_000 + (sequence as i64 * 250), sequence as u128 * 250);
        }
        assert_eq!(latest.sequence, 40);
        assert!(!monitor.observe(latest));

        for sequence in 41..=80u64 {
            latest = producer.tick(10_000 + (sequence as i64 * 250), sequence as u128 * 250);
        }
        assert_eq!(latest.sequence, 80);
        assert!(!monitor.observe(latest));
    }

    #[test]
    fn overwritten_suspend_tick_still_requires_review() {
        let mut producer = OutboxHeartbeatProducer::new(10_000);
        let mut monitor = OutboxHeartbeatMonitor::default();
        assert!(!monitor.observe(producer.tick(10_250, 250)));
        let overwritten_suspend = producer.tick(15_000, 5_250);
        assert_eq!(overwritten_suspend.cumulative_anomalies.producer_stalls, 1);
        let latest = producer.tick(15_250, 5_500);
        assert_eq!(latest.cumulative_anomalies.producer_stalls, 1);
        assert!(monitor.observe(latest));
    }

    #[test]
    fn coalesced_producer_anomalies_survive_missed_heartbeat_sequences() {
        let mut first_observation = OutboxHeartbeatMonitor::default();
        assert!(first_observation.observe(heartbeat_with_anomalies(
            9,
            20_000,
            10_000,
            OutboxHeartbeatAnomalies {
                producer_stalls: 1,
                ..OutboxHeartbeatAnomalies::default()
            },
        )));

        assert_coalesced_anomaly_requires_review(
            OutboxHeartbeatAnomalies {
                wall_regressions: 1,
                ..OutboxHeartbeatAnomalies::default()
            },
            11_000,
            1_500,
        );
        assert_coalesced_anomaly_requires_review(
            OutboxHeartbeatAnomalies {
                producer_stalls: 1,
                ..OutboxHeartbeatAnomalies::default()
            },
            15_250,
            5_500,
        );
        assert_coalesced_anomaly_requires_review(
            OutboxHeartbeatAnomalies {
                wall_monotonic_divergences: 1,
                ..OutboxHeartbeatAnomalies::default()
            },
            18_000,
            1_500,
        );
    }

    #[test]
    fn offline_due_schedule_is_held_and_reconnect_does_not_rearm_it() {
        let (store, dir) = synthetic_store("outbox-offline-hold");
        let transport = Arc::new(MockTransport::new());
        let online = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let check_online = Arc::clone(&online);
        let online_check: OnlineCheck =
            Arc::new(move || check_online.load(std::sync::atomic::Ordering::SeqCst));
        let bridge = BackendBridge::with_shared_store_parts(
            Arc::clone(&store),
            dir,
            transport.clone(),
            None,
            Arc::new(LoopbackGmailOAuth::new()),
            online_check,
        );
        let account_id = first_account_id(&store);
        let draft = store
            .create_draft(&account_id, backend_draft_content("Offline schedule"))
            .expect("create draft");
        let schedule_at = now_ms() + 600;
        bridge
            .send(send_command(&account_id, &draft, Some(schedule_at)))
            .expect("schedule command accepted");
        wait_until(
            || store.list_outbox().expect("read outbox").len() == 1,
            "scheduled entry was not queued",
        );
        let outbox_id = store.list_outbox().expect("read outbox")[0]
            .status
            .id
            .clone();
        wait_until(
            || {
                store
                    .get_outbox(&outbox_id)
                    .expect("read outbox")
                    .is_some_and(|entry| entry.status.review)
            },
            "offline schedule was not held",
        );
        assert!(
            transport
                .calls()
                .iter()
                .all(|call| !matches!(call, emc2_mail::MockCall::Send { .. })),
            "offline schedule reached the provider"
        );

        online.store(true, std::sync::atomic::Ordering::SeqCst);
        thread::sleep(Duration::from_millis(600));
        assert!(
            transport
                .calls()
                .iter()
                .all(|call| !matches!(call, emc2_mail::MockCall::Send { .. })),
            "reconnect rearmed a held schedule"
        );
        let rescheduled_at = now_ms() + 500;
        bridge
            .send(BackendCommand::RescheduleOutbox {
                id: outbox_id.clone(),
                schedule_at: rescheduled_at,
            })
            .expect("reschedule command accepted");
        wait_until(
            || {
                store
                    .get_outbox(&outbox_id)
                    .expect("read outbox")
                    .is_some_and(|entry| entry.status.state == OutboxState::Sent)
            },
            "explicitly rescheduled mail was not sent",
        );
        assert_eq!(
            transport
                .calls()
                .iter()
                .filter(|call| matches!(call, emc2_mail::MockCall::Send { .. }))
                .count(),
            1
        );
    }

    #[test]
    fn legacy_save_maps_client_draft_id_to_canonical_source_binding() {
        let (store, dir) = synthetic_store("legacy-draft-alias");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let account_id = first_account_id(&store);
        let content = backend_draft_content("Legacy client draft");
        let client_draft = Draft {
            calendar_context: None,
            id: "local-draft-under-test".into(),
            account_id: account_id.clone(),
            revision: 1,
            updated_at: now_ms(),
            send_unknown: false,
            html: content.html.clone(),
            invitation: content.invitation.clone(),
            cc: content.cc.clone(),
            bcc: content.bcc.clone(),
            attachments: content.attachments.clone(),
            to: content.to.clone(),
            subject: content.subject.clone(),
            body: content.body.clone(),
            in_reply_to: content.in_reply_to.clone(),
            thread_id: content.thread_id.clone(),
            references: content.references.clone(),
        };
        bridge
            .send(BackendCommand::SaveDraft(client_draft.clone()))
            .expect("legacy save command accepted");
        bridge
            .send(BackendCommand::SendMail {
                outbox_id: "legacy-client-outbox".into(),
                account_id: account_id.clone(),
                content: client_draft.content(),
                source_draft_id: client_draft.id.clone(),
                source_revision: client_draft.revision,
                schedule_at: None,
            })
            .expect("queue command accepted after ordered save");
        wait_until(
            || {
                store
                    .list_records::<Draft>(KIND_DRAFT)
                    .expect("list drafts")
                    .iter()
                    .any(|draft| draft.subject == "Legacy client draft")
            },
            "legacy draft was not created",
        );
        let canonical = store
            .list_records::<Draft>(KIND_DRAFT)
            .expect("list drafts")
            .into_iter()
            .find(|draft| draft.subject == "Legacy client draft")
            .expect("canonical draft");
        assert_ne!(canonical.id, client_draft.id);

        wait_until(
            || store.list_outbox().expect("read outbox").len() == 1,
            "outbox entry was not queued",
        );
        let entries = store.list_outbox().expect("read outbox");
        assert_eq!(entries[0].status.source_draft_id, canonical.id);
        assert_eq!(entries[0].status.source_revision, canonical.revision);

        bridge
            .send(BackendCommand::CancelOutbox("legacy-client-outbox".into()))
            .expect("legacy cancel command accepted");
        wait_until(
            || store.list_outbox().expect("read outbox").is_empty(),
            "legacy client outbox id did not cancel the canonical entry",
        );
        assert!(
            store
                .get_draft(&account_id, &canonical.id)
                .expect("read draft")
                .is_some(),
            "cancel restores the canonical source draft"
        );
    }

    #[test]
    fn legacy_save_after_canonical_reconciliation_updates_then_conflicts() {
        let (store, dir) = synthetic_store("legacy-reconciled-save");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let account_id = first_account_id(&store);
        let mut local = Draft {
            calendar_context: None,
            id: "local-reconciled-draft".into(),
            account_id: account_id.clone(),
            revision: 1,
            updated_at: now_ms(),
            send_unknown: false,
            html: None,
            invitation: None,
            cc: None,
            bcc: None,
            attachments: None,
            to: vec!["person@example.test".into()],
            subject: "Reconciled save".into(),
            body: "initial".into(),
            in_reply_to: None,
            thread_id: None,
            references: None,
        };
        bridge
            .send(BackendCommand::SaveDraft(local.clone()))
            .expect("initial save accepted");
        wait_until(
            || {
                store
                    .list_records::<Draft>(KIND_DRAFT)
                    .expect("list drafts")
                    .iter()
                    .any(|draft| draft.subject == "Reconciled save")
            },
            "canonical draft was not created",
        );
        local.body = "first reconciled edit".into();
        bridge
            .send(BackendCommand::SaveDraft(local.clone()))
            .expect("reconciled edit accepted");
        wait_until(
            || {
                store
                    .list_records::<Draft>(KIND_DRAFT)
                    .expect("list drafts")
                    .iter()
                    .any(|draft| draft.revision == 2 && draft.body == "first reconciled edit")
            },
            "first post-snapshot edit was not committed",
        );
        local.body = "conflicting stale overwrite".into();
        bridge
            .send(BackendCommand::SaveDraft(local))
            .expect("stale overwrite command accepted");
        expect_backend_error(&bridge, "changed before the write could be committed");
        assert!(
            !store
                .list_records::<Draft>(KIND_DRAFT)
                .expect("list drafts")
                .iter()
                .any(|draft| draft.body == "conflicting stale overwrite"),
            "stale client-local revision overwrote a newer canonical draft"
        );
    }

    #[test]
    fn cancel_submitting_send_is_refused_without_restoring_source() {
        let (store, dir) = synthetic_store("cancel-submitting-refusal");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let account_id = first_account_id(&store);
        let draft = store
            .create_draft(&account_id, backend_draft_content("Submitting refusal"))
            .expect("create draft");
        bridge
            .send(send_command(&account_id, &draft, None))
            .expect("send command accepted");
        wait_until(
            || store.list_outbox().expect("read outbox").len() == 1,
            "outbox entry was not queued",
        );
        let outbox_id = store.list_outbox().expect("read outbox")[0]
            .status
            .id
            .clone();
        store
            .mark_outbox_submitting(&outbox_id)
            .expect("mark submitting");
        bridge
            .send(BackendCommand::CancelOutbox(outbox_id.clone()))
            .expect("cancel command accepted");
        expect_backend_error(&bridge, "This send cannot be undone");
        let entry = store
            .get_outbox(&outbox_id)
            .expect("read outbox")
            .expect("submitting entry remains");
        assert_eq!(entry.status.state, OutboxState::Submitting);
        assert!(
            store
                .get_draft(&account_id, &draft.id)
                .expect("read source")
                .is_some(),
            "refused cancellation must not mutate the source draft"
        );
    }

    #[test]
    fn snapshot_retains_stale_google_window_events() {
        let (store, _dir) = synthetic_store("stale-google-window-events");
        let mut event = store.list_calendar_events().expect("events")[0].clone();
        event.id = "stale-google-event".into();
        event.source = emc2_core::CalendarEventSource::Google;
        let window = emc2_core::GoogleCalendarWindow {
            account_id: "acct-work".into(),
            from: "2026-01-01".into(),
            to: "2026-02-01".into(),
            events: vec![event],
            synced_at: now_ms(),
            stale: true,
            error: None,
        };
        store
            .put_record(
                "googleCalendarWindow",
                &emc2_core::google_calendar_window_id("acct-work", "2026-01-01", "2026-02-01"),
                &window,
            )
            .expect("save window");
        let snapshot = capture_state_snapshot(&store, None).expect("snapshot");
        assert!(
            snapshot
                .calendar_events
                .iter()
                .any(|event| event.id == "stale-google-event"),
            "stale cached Google events should remain visible with their stale warning"
        );
    }

    #[test]
    fn gmail_label_update_commits_provider_labels() {
        let (store, dir) = synthetic_store("gmail-label-update");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| mail.id == "work-002")
            .expect("gmail mail");
        mail.label_ids = Some(vec!["label-clients".into()]);
        bridge
            .send(BackendCommand::SaveMail(mail.clone()))
            .expect("save command accepted");
        wait_until(
            || {
                store
                    .get_mail(&mail.id)
                    .expect("read mail")
                    .expect("mail exists")
                    .label_ids
                    .as_deref()
                    .is_some_and(|labels| {
                        labels.contains(&"label-clients".to_string())
                            && labels.contains(&"INBOX".to_string())
                    })
            },
            "label update did not commit",
        );
    }

    #[test]
    fn attachment_retrieval_rebinds_encrypted_upload_bytes() {
        let (store, dir) = synthetic_store("attachment-retrieval");
        let transport = Arc::new(MockTransport::new());
        let bytes = b"synthetic retrieved attachment".to_vec();
        transport.set_attachment_bytes(bytes.clone());
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport);
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .next()
            .expect("mail exists");
        mail.attachments = Some(vec![emc2_core::MailAttachment {
            id: "attachment-1".into(),
            filename: "report.pdf".into(),
            content_type: "application/pdf".into(),
            size: bytes.len() as u64,
            unavailable: Some(true),
            content_id: None,
            upload_id: None,
            source_index: None,
            remote_part: Some("remote-part".into()),
            size_is_estimate: None,
            content: None,
        }]);
        store.save_mail(&mail).expect("save mail");
        bridge
            .send(BackendCommand::RetrieveAttachment {
                mail_id: mail.id.clone(),
                attachment_id: "attachment-1".into(),
            })
            .expect("retrieve command accepted");
        wait_until(
            || {
                store
                    .get_mail(&mail.id)
                    .expect("read mail")
                    .expect("mail exists")
                    .attachments
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .any(|file| file.id == "attachment-1" && file.upload_id.is_some())
            },
            "attachment retrieval did not commit",
        );
        let current = store.get_mail(&mail.id).unwrap().unwrap();
        let file = current
            .attachments
            .as_deref()
            .unwrap()
            .iter()
            .find(|file| file.id == "attachment-1")
            .unwrap();
        assert_eq!(file.unavailable, Some(false));
        assert_eq!(file.size_is_estimate, Some(false));
        assert_eq!(
            store
                .upload_bytes(file.upload_id.as_deref().unwrap())
                .expect("upload bytes"),
            bytes
        );
    }

    fn attachment_test_mail(
        store: &Arc<MailStore>,
        bytes: usize,
        source_index: Option<u32>,
    ) -> Mail {
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .next()
            .expect("mail exists");
        mail.attachments = Some(vec![emc2_core::MailAttachment {
            id: "attachment-1".into(),
            filename: "report.pdf".into(),
            content_type: "application/pdf".into(),
            size: bytes as u64,
            unavailable: Some(true),
            content_id: None,
            upload_id: None,
            source_index,
            remote_part: Some("remote-part".into()),
            size_is_estimate: None,
            content: None,
        }]);
        store.save_mail(&mail).expect("save mail");
        mail
    }

    fn wait_for_download_finish(bridge: &BackendBridge, key: &str) -> (bool, Option<String>) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "attachment download did not finish");
            if let Some(BackendEvent::AttachmentDownloadFinished {
                key: finished,
                cancelled,
                error,
            }) = bridge.recv_event(remaining.min(Duration::from_millis(100)))
                && finished == key
            {
                return (cancelled, error);
            }
        }
    }

    #[test]
    fn cancelled_attachment_stream_erases_partial_upload_without_rebinding() {
        let (store, dir) = synthetic_store("attachment-cancel-stream");
        let transport = Arc::new(MockTransport::new());
        let bytes = b"synthetic streamed attachment bytes".repeat(64);
        transport.set_attachment_bytes(bytes.clone());
        transport.set_attachment_cancel_gate(true);
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport);
        let mail = attachment_test_mail(&store, bytes.len(), None);
        bridge
            .send(BackendCommand::RetrieveAttachment {
                mail_id: mail.id.clone(),
                attachment_id: "attachment-1".into(),
            })
            .expect("retrieve command accepted");
        bridge
            .send(BackendCommand::CancelAttachmentDownload {
                mail_id: mail.id.clone(),
                attachment_id: "attachment-1".into(),
            })
            .expect("cancel command accepted");
        let (cancelled, error) =
            wait_for_download_finish(&bridge, &format!("{}:attachment-1", mail.id));
        assert!(cancelled, "download was not reported as cancelled");
        assert!(error.is_none_or(|error| error.contains("cancelled")));
        let current = store.get_mail(&mail.id).unwrap().unwrap();
        let file = &current.attachments.as_deref().unwrap()[0];
        assert_eq!(file.unavailable, Some(true));
        assert_eq!(file.upload_id, None);
        let uploads: Vec<emc2_store::StoredUpload> = store.list_records("upload").expect("uploads");
        assert!(uploads.is_empty(), "partial upload survived cancellation");
    }

    #[test]
    fn attachment_source_hash_mismatch_erases_streamed_upload_without_rebinding() {
        let (store, dir) = synthetic_store("attachment-hash-stream");
        let transport = Arc::new(MockTransport::new());
        let bytes = b"synthetic hashed attachment".to_vec();
        transport.set_attachment_bytes(bytes.clone());
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport);
        let mail = attachment_test_mail(&store, bytes.len(), Some(0));
        bridge
            .send(BackendCommand::RetrieveAttachment {
                mail_id: mail.id.clone(),
                attachment_id: "attachment-1".into(),
            })
            .expect("retrieve command accepted");
        let (cancelled, error) =
            wait_for_download_finish(&bridge, &format!("{}:attachment-1", mail.id));
        assert!(!cancelled);
        assert!(
            error
                .as_ref()
                .is_some_and(|error| error.contains("identity changed")),
            "unexpected error: {error:?}"
        );
        let current = store.get_mail(&mail.id).unwrap().unwrap();
        let file = &current.attachments.as_deref().unwrap()[0];
        assert_eq!(file.unavailable, Some(true));
        assert_eq!(file.upload_id, None);
        let uploads: Vec<emc2_store::StoredUpload> = store.list_records("upload").expect("uploads");
        assert!(uploads.is_empty(), "rejected upload survived validation");
    }

    #[test]
    fn download_attachment_retrieves_and_writes_selected_path() {
        let (store, dir) = synthetic_store("attachment-download-path");
        let output = dir.join("report-copy.pdf");
        let transport = Arc::new(MockTransport::new());
        let bytes = b"synthetic one step attachment".to_vec();
        transport.set_attachment_bytes(bytes.clone());
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport);
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .next()
            .expect("mail exists");
        mail.attachments = Some(vec![emc2_core::MailAttachment {
            id: "attachment-1".into(),
            filename: "report.pdf".into(),
            content_type: "application/pdf".into(),
            size: bytes.len() as u64,
            unavailable: Some(true),
            content_id: None,
            upload_id: None,
            source_index: None,
            remote_part: Some("remote-part".into()),
            size_is_estimate: None,
            content: None,
        }]);
        store.save_mail(&mail).expect("save mail");
        bridge
            .send(BackendCommand::DownloadAttachment {
                mail_id: mail.id.clone(),
                attachment_id: "attachment-1".into(),
                path: output.clone(),
            })
            .expect("download command accepted");
        wait_until(
            || output.is_file(),
            "one-step attachment download did not write the selected path",
        );
        assert_eq!(std::fs::read(output).expect("downloaded bytes"), bytes);
        let current = store.get_mail(&mail.id).unwrap().unwrap();
        assert_eq!(
            current
                .attachments
                .as_deref()
                .unwrap()
                .iter()
                .find(|file| file.id == "attachment-1")
                .unwrap()
                .unavailable,
            Some(false)
        );
    }

    #[tokio::test]
    async fn conversation_expansion_imports_thread_and_preserves_local_state() {
        let (store, _dir) = synthetic_store("conversation-expansion");
        let transport = Arc::new(MockTransport::new());
        let service = Arc::new(MailService::new_shared(
            Arc::clone(&store),
            transport.clone(),
        ));
        let mut source = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| {
                mail.account_id == "acct-work" && mail.thread_id.as_deref() == Some("thread-atlas")
            })
            .expect("Gmail thread source");
        source.archived = true;
        source.pinned = Some(true);
        source.snoozed_until = Some(now_ms() + 60_000);
        source.handled = Some(MailHandled {
            at: now_ms(),
            by: MailHandledBy::You,
            agent_id: None,
            agent_name: None,
            reason: None,
        });
        store.save_mail(&source).expect("save source state");

        let mut replacement = source.clone();
        replacement.unread = false;
        replacement.body = "Provider replacement body".into();
        replacement.label_ids = Some(vec!["INBOX".into()]);
        replacement.direction = Some(MailDirection::Received);
        let mut older = source.clone();
        older.id = "acct-work:thread-older".into();
        older.remote_id = "thread-older".into();
        older.date -= 3_600_000;
        older.direction = Some(MailDirection::Sent);
        older.label_ids = Some(vec!["SENT".into()]);
        older.archived = false;
        older.pinned = None;
        older.snoozed_until = None;
        older.handled = None;
        transport.set_thread_messages(vec![replacement, older]);

        BackendWorker::expand_conversation(Arc::clone(&store), service, source.id.clone())
            .await
            .expect("conversation expansion");
        let current = store
            .get_mail(&source.id)
            .expect("read source")
            .expect("source");
        assert_eq!(current.body, "Provider replacement body");
        assert!(current.archived, "local archive placement is preserved");
        assert_eq!(current.pinned, Some(true));
        assert!(current.snoozed_until.is_some());
        assert!(current.handled.is_some());
        let imported = store
            .get_mail("acct-work:thread-older")
            .expect("read imported")
            .expect("imported thread mail");
        assert_eq!(imported.direction, Some(MailDirection::Sent));
        assert!(
            imported.archived,
            "sent-only mail is archived outside the inbox"
        );
        assert_eq!(imported.thread_id.as_deref(), Some("thread-atlas"));
        assert!(
            transport.calls().iter().any(|call| matches!(
                call,
                MockCall::Thread { account_id, thread_id }
                    if account_id == "acct-work" && thread_id == "thread-atlas"
            )),
            "provider thread read was not recorded"
        );
    }

    #[test]
    fn sent_import_merge_matches_existing_and_new_evidence_rules() {
        let existing = Mail {
            category: emc2_core::Category::Important,
            relevance: 2,
            reason: "Local reason".into(),
            unread: true,
            label_ids: Some(vec!["INBOX".into()]),
            archived: false,
            snoozed_until: Some(42),
            pinned: Some(true),
            direction: Some(MailDirection::Received),
            handled: Some(MailHandled {
                at: 1,
                by: MailHandledBy::You,
                agent_id: None,
                agent_name: None,
                reason: None,
            }),
            ..Mail::new(
                "acct-work:sent-1",
                "acct-work",
                "sent-1",
                "Me",
                "me@example.org",
                "them@example.org",
                "Existing",
                "preview",
                "body",
                100,
            )
        };
        let incoming = Mail::new(
            "acct-work:sent-1",
            "acct-work",
            "sent-1",
            "Me",
            "me@example.org",
            "them@example.org",
            "Imported",
            "new preview",
            "new body",
            200,
        );
        let merged = merge_sent_import(incoming, Some(existing));
        assert_eq!(merged.category, emc2_core::Category::Important);
        assert_eq!(merged.relevance, 2);
        assert_eq!(merged.reason, "Local reason");
        assert!(merged.unread);
        assert_eq!(merged.label_ids, Some(vec!["INBOX".into()]));
        assert!(!merged.archived);
        assert_eq!(merged.snoozed_until, Some(42));
        assert_eq!(merged.pinned, Some(true));
        assert_eq!(merged.direction, Some(MailDirection::Received));
        assert_eq!(
            merged.handled, None,
            "Sent import omits handled state like Electron"
        );
        assert_eq!(merged.subject, "Imported");

        let mut sparse_existing = Mail::new(
            "acct-work:sent-1",
            "acct-work",
            "sent-1",
            "Me",
            "me@example.org",
            "them@example.org",
            "Sparse",
            "preview",
            "body",
            100,
        );
        sparse_existing.direction = None;
        sparse_existing.label_ids = None;
        let mut labelled_incoming = Mail::new(
            "acct-work:sent-1",
            "acct-work",
            "sent-1",
            "Me",
            "me@example.org",
            "them@example.org",
            "Imported",
            "new preview",
            "new body",
            200,
        );
        labelled_incoming.direction = Some(MailDirection::Sent);
        labelled_incoming.label_ids = Some(vec!["SENT".into()]);
        let merged = merge_sent_import(labelled_incoming, Some(sparse_existing));
        assert_eq!(merged.label_ids, Some(vec!["SENT".into()]));
        assert_eq!(merged.direction, Some(MailDirection::Received));

        let mut fresh = Mail::new(
            "acct-work:sent-2",
            "acct-work",
            "sent-2",
            "Me",
            "me@example.org",
            "them@example.org",
            "Fresh",
            "preview",
            "body",
            300,
        );
        fresh.direction = Some(MailDirection::Sent);
        fresh.unread = true;
        let merged = merge_sent_import(fresh, None);
        assert_eq!(merged.category, emc2_core::Category::Other);
        assert_eq!(merged.relevance, 1);
        assert_eq!(merged.reason, "Sent evidence");
        assert!(merged.unread);
        assert!(merged.archived);
        assert_eq!(merged.direction, Some(MailDirection::Sent));
        assert_eq!(merged.pinned, None);
    }

    #[test]
    fn backend_opened_read_waits_for_provider_and_preserves_absent_labels() {
        let (store, dir) = synthetic_store("opened-read");
        let transport = Arc::new(MockTransport::new());
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| mail.unread && mail.direction != Some(MailDirection::Sent))
            .expect("unread fixture");
        mail.label_ids = None;
        store.save_mail(&mail).expect("save read fixture");
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        bridge
            .send(BackendCommand::MarkOpenedMailRead(mail.clone()))
            .expect("opened read command");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let finished = loop {
            assert!(
                std::time::Instant::now() < deadline,
                "opened read timed out"
            );
            if let Some(event) = bridge.recv_event(Duration::from_secs(1))
                && let BackendEvent::OpenedMailReadFinished { result, .. } = event
            {
                break result;
            }
        };
        assert_eq!(finished, Ok(()));
        assert!(transport.calls().iter().any(|call| matches!(
            call,
            MockCall::Unread { mail_id, unread: false } if mail_id == &mail.id
        )));
        let stored = store
            .get_mail(&mail.id)
            .expect("read mail")
            .expect("mail stored");
        assert!(!stored.unread);
        assert_eq!(
            stored.label_ids, None,
            "absent labels stay absent like Electron"
        );
    }

    #[test]
    fn backend_sent_sync_imports_mail_and_records_coverage() {
        let (store, dir) = synthetic_store("sent-sync");
        let transport = Arc::new(MockTransport::new());
        let mut sent = Mail::new(
            "acct-work:remote-sent",
            "acct-work",
            "remote-sent",
            "Me",
            "me@example.org",
            "them@example.org",
            "Sent evidence",
            "preview",
            "body",
            1_700_000_000_000,
        );
        sent.direction = Some(MailDirection::Sent);
        sent.unread = true;
        transport.set_sent_messages(vec![sent]);
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        bridge
            .send(BackendCommand::SyncSent {
                account_ids: vec!["acct-work".into()],
                notice: true,
            })
            .expect("sent sync command");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let finished = loop {
            assert!(std::time::Instant::now() < deadline, "sent sync timed out");
            if let Some(event) = bridge.recv_event(Duration::from_secs(1))
                && let BackendEvent::SentSyncFinished {
                    accounts,
                    failed,
                    refresh_failed,
                    notice,
                } = event
            {
                break (accounts, failed, refresh_failed, notice);
            }
        };
        assert_eq!(finished, (1, false, false, true));
        assert!(transport.calls().iter().any(|call| matches!(
            call,
            MockCall::Sent { account_id, bound } if account_id == "acct-work" && *bound == 50
        )));
        let stored = store
            .get_mail("acct-work:remote-sent")
            .expect("read sent")
            .expect("sent stored");
        assert_eq!(stored.category, emc2_core::Category::Other);
        assert_eq!(stored.relevance, 1);
        assert_eq!(stored.reason, "Sent evidence");
        assert_eq!(stored.direction, Some(MailDirection::Sent));
        assert!(stored.archived);
        assert!(stored.unread);
        let coverage = store
            .list_coverage()
            .expect("coverage")
            .into_iter()
            .find(|coverage| coverage.account_id == "acct-work")
            .expect("acct coverage");
        assert_eq!(coverage.count, 1);
        assert_eq!(coverage.bound, 50);
        assert_eq!(coverage.earliest, Some(1_700_000_000_000));
        assert!(!coverage.truncated);
        assert_eq!(coverage.error, None);
    }

    #[test]
    fn backend_sent_sync_failure_retains_evidence_and_marks_unknown_coverage() {
        let (store, dir) = synthetic_store("sent-sync-failure");
        let transport = Arc::new(MockTransport::new());
        transport.set_sent_error(Some("synthetic failure".into()));
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport);
        bridge
            .send(BackendCommand::SyncSent {
                account_ids: vec!["acct-work".into()],
                notice: false,
            })
            .expect("sent sync command");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            assert!(std::time::Instant::now() < deadline, "sent sync timed out");
            if let Some(event) = bridge.recv_event(Duration::from_secs(1))
                && let BackendEvent::SentSyncFinished { failed, .. } = event
            {
                assert!(failed);
                break;
            }
        }
        let coverage = store
            .list_coverage()
            .expect("coverage")
            .into_iter()
            .find(|coverage| coverage.account_id == "acct-work")
            .expect("acct coverage");
        assert_eq!(coverage.count, 0);
        assert!(coverage.truncated);
        assert_eq!(
            coverage.error.as_deref(),
            Some("Sent import failed. Existing evidence is retained; coverage is unknown.")
        );
    }

    #[test]
    fn provider_restore_inbox_commits_local_state() {
        let (store, dir) = synthetic_store("restore-inbox");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| mail.archived)
            .expect("archived mail");
        mail.archived = false;
        bridge
            .send(BackendCommand::SaveMail(mail.clone()))
            .expect("save command accepted");
        wait_until(
            || {
                !store
                    .get_mail(&mail.id)
                    .expect("read mail")
                    .expect("mail exists")
                    .archived
            },
            "inbox restoration did not commit",
        );
        let current = store.get_mail(&mail.id).unwrap().unwrap();
        assert!(current.mailbox.is_none());
        assert!(
            current
                .label_ids
                .as_deref()
                .is_none_or(|labels| labels.contains(&"INBOX".to_string()))
        );
    }

    #[test]
    fn forward_preparation_persists_plain_text_draft_with_cached_attachments() {
        let (store, dir) = synthetic_store("forward-preparation");
        let bridge = BackendBridge::with_shared_store(
            Arc::clone(&store),
            dir,
            Arc::new(MockTransport::new()),
        );
        let mut mail = store
            .get_mail("work-001")
            .expect("read source")
            .expect("source exists");
        mail.cc = Some("Copied Person <copy@example.test>".into());
        mail.html = Some(Some(
            "<img src=\"https://example.test/private\"><script>alert(1)</script>".into(),
        ));
        let stored_upload = store
            .store_upload_bytes(
                &mail.account_id,
                "stored.bin",
                "application/octet-stream",
                vec![b"store".to_vec()],
                1024,
            )
            .expect("stored upload");
        let DraftAttachment::Stored {
            id: stored_upload_id,
            size: stored_upload_size,
            ..
        } = stored_upload
        else {
            panic!("stored upload reference");
        };
        mail.attachments = Some(vec![
            emc2_core::MailAttachment {
                id: "cached".into(),
                filename: "local.txt".into(),
                content_type: "text/plain".into(),
                size: 5,
                unavailable: None,
                content_id: None,
                upload_id: None,
                source_index: None,
                remote_part: None,
                size_is_estimate: None,
                content: Some(b"hello".to_vec()),
            },
            emc2_core::MailAttachment {
                id: "missing".into(),
                filename: "missing.txt".into(),
                content_type: "text/plain".into(),
                size: 5,
                unavailable: Some(true),
                content_id: None,
                upload_id: None,
                source_index: None,
                remote_part: None,
                size_is_estimate: None,
                content: None,
            },
            emc2_core::MailAttachment {
                id: "stored".into(),
                filename: "stored.bin".into(),
                content_type: "application/octet-stream".into(),
                size: stored_upload_size,
                unavailable: Some(false),
                content_id: None,
                upload_id: Some(stored_upload_id.clone()),
                source_index: None,
                remote_part: None,
                size_is_estimate: None,
                content: None,
            },
        ]);
        store.save_mail(&mail).expect("save source");

        bridge
            .send(BackendCommand::PrepareForward {
                mail_id: mail.id.clone(),
                account_id: mail.account_id.clone(),
                request_id: 77,
            })
            .expect("forward command accepted");
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        let draft = loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "forward completion was not reported");
            let Some(event) = bridge.recv_event(remaining) else {
                continue;
            };
            if let BackendEvent::ForwardFinished {
                mail_id,
                account_id,
                request_id,
                result,
            } = event
            {
                assert_eq!(mail_id, mail.id);
                assert_eq!(account_id, mail.account_id);
                assert_eq!(request_id, 77);
                break result.expect("forward draft prepared");
            }
        };
        assert_eq!(draft.subject, "Fwd: Atlas launch checklist");
        assert!(draft.to.is_empty());
        assert!(draft.in_reply_to.is_none());
        assert!(draft.thread_id.is_none());
        assert!(draft.references.is_none());
        assert!(
            draft
                .body
                .contains("---------- Forwarded message ----------")
        );
        assert!(
            draft
                .body
                .contains("From: Maya Chen <maya.chen@example.org>")
        );
        assert!(draft.body.contains("Subject: Atlas launch checklist"));
        assert!(draft.body.contains("Cc: Copied Person <copy@example.test>"));
        assert!(
            draft
                .body
                .contains("The remaining risk is the email migration window.")
        );
        assert!(!draft.body.contains("https://example.test/private"));
        assert!(
            draft
                .body
                .contains("Attachments not included:\n- missing.txt")
        );
        assert!(
            draft.attachments.as_deref().is_some_and(|attachments| {
                attachments.iter().any(|attachment| {
                    matches!(
                        attachment,
                        DraftAttachment::Inline { filename, content_type, content }
                            if filename == "local.txt" && content_type == "text/plain" && content == "aGVsbG8="
                    )
                })
            })
        );
        assert!(
            draft.attachments.as_deref().is_some_and(|attachments| {
                attachments.iter().any(|attachment| {
                    matches!(
                        attachment,
                        DraftAttachment::Stored { filename, id, size, .. }
                            if filename == "stored.bin" && id == &stored_upload_id && *size == stored_upload_size
                    )
                })
            })
        );
        let persisted = store
            .get_draft(&mail.account_id, &draft.id)
            .expect("read persisted draft")
            .expect("forward draft persisted");
        assert_eq!(persisted, draft);
    }

    fn seed_read_batch_pair(store: &MailStore, prefix: &str) -> Vec<Mail> {
        let template = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| !mail.archived)
            .expect("inbox mail");
        let mut output = Vec::new();
        for index in 1..=2 {
            let mut mail = template.clone();
            mail.id = format!("{prefix}-{index}");
            mail.remote_id = format!("{prefix}-remote-{index}");
            mail.message_id = Some(format!("<{prefix}-{index}@example.org>"));
            mail.thread_id = Some(format!("{prefix}-thread-{index}"));
            mail.unread = true;
            mail.archived = false;
            mail.direction = None;
            store.save_mail(&mail).expect("save batch mail");
            output.push(mail);
        }
        output
    }

    #[test]
    fn read_batch_uses_one_provider_call_and_commits_each_message() {
        let (store, dir) = synthetic_store("read-batch-success");
        let transport = Arc::new(MockTransport::new());
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        let mails = seed_read_batch_pair(&store, "batch-success");
        let requested: Vec<Mail> = mails
            .iter()
            .cloned()
            .map(|mut mail| {
                mail.unread = false;
                mail
            })
            .collect();
        bridge
            .send(BackendCommand::SaveMailReadBatch(requested))
            .expect("batch command accepted");
        wait_until(
            || {
                mails.iter().all(|mail| {
                    store
                        .get_mail(&mail.id)
                        .expect("read mail")
                        .is_some_and(|current| !current.unread)
                })
            },
            "read batch did not commit",
        );
        let calls = transport.calls();
        assert_eq!(
            calls
                .iter()
                .filter(|call| matches!(call, emc2_mail::MockCall::UnreadBatch { .. }))
                .count(),
            1,
            "expected exactly one provider batch call: {calls:?}"
        );
        assert!(
            !calls
                .iter()
                .any(|call| matches!(call, emc2_mail::MockCall::Unread { .. })),
            "successful batch rows used the single-message path: {calls:?}"
        );
    }

    #[test]
    fn read_batch_sent_rows_fail_before_any_provider_attempt() {
        let (store, dir) = synthetic_store("read-batch-sent");
        let transport = Arc::new(MockTransport::new());
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        let mut mail = seed_read_batch_pair(store.as_ref(), "batch-sent")
            .into_iter()
            .next()
            .expect("seeded mail");
        mail.direction = Some(MailDirection::Sent);
        store.save_mail(&mail).expect("save sent mail");
        let mut requested = mail.clone();
        requested.unread = false;
        bridge
            .send(BackendCommand::SaveMailReadBatch(vec![requested]))
            .expect("batch command accepted");
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "sent row outcome was not reported");
            let Some(BackendEvent::MailSaveFinished {
                mail_id,
                result,
                provider_attempted,
                ..
            }) = bridge.recv_event(remaining)
            else {
                continue;
            };
            if mail_id != mail.id {
                continue;
            }
            assert_eq!(
                result.unwrap_err(),
                "This action is unavailable for Sent mail."
            );
            assert!(!provider_attempted);
            break;
        }
        assert!(transport.calls().is_empty());
        assert!(
            store
                .get_mail(&mail.id)
                .expect("read mail")
                .is_some_and(|current| current.unread)
        );
    }

    #[test]
    fn read_batch_untouched_rows_fall_back_without_touching_batch_successes() {
        let (store, dir) = synthetic_store("read-batch-untouched");
        let transport = Arc::new(MockTransport::new());
        let mails = seed_read_batch_pair(&store, "batch-untouched");
        transport.set_unread_batch_untouched(vec![mails[0].id.clone()]);
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        let requested: Vec<Mail> = mails
            .iter()
            .cloned()
            .map(|mut mail| {
                mail.unread = false;
                mail
            })
            .collect();
        bridge
            .send(BackendCommand::SaveMailReadBatch(requested))
            .expect("batch command accepted");
        wait_until(
            || {
                mails.iter().all(|mail| {
                    store
                        .get_mail(&mail.id)
                        .expect("read mail")
                        .is_some_and(|current| !current.unread)
                })
            },
            "untouched fallback did not finish",
        );
        let calls = transport.calls();
        assert_eq!(
            calls
                .iter()
                .filter(|call| matches!(call, emc2_mail::MockCall::UnreadBatch { .. }))
                .count(),
            1
        );
        assert_eq!(
            calls
                .iter()
                .filter(|call| matches!(
                    call,
                    emc2_mail::MockCall::Unread { mail_id, unread: false }
                        if *mail_id == mails[0].id
                ))
                .count(),
            1,
            "only the untouched row used the single-message path: {calls:?}"
        );
    }

    #[test]
    fn read_batch_unknown_rows_are_not_retried_after_a_partial_batch_failure() {
        let (store, dir) = synthetic_store("read-batch-unknown");
        let transport = Arc::new(MockTransport::new());
        let mails = seed_read_batch_pair(&store, "batch-unknown");
        transport.set_unread_batch_failure(
            "connection dropped after batch submission",
            vec![mails[0].id.clone()],
            vec![mails[1].id.clone()],
        );
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        let requested: Vec<Mail> = mails
            .iter()
            .cloned()
            .map(|mut mail| {
                mail.unread = false;
                mail
            })
            .collect();
        bridge
            .send(BackendCommand::SaveMailReadBatch(requested))
            .expect("batch command accepted");
        wait_until(
            || {
                store
                    .get_mail(&mails[0].id)
                    .expect("read mail")
                    .is_some_and(|current| !current.unread)
            },
            "untouched fallback did not finish",
        );
        assert!(
            store
                .get_mail(&mails[1].id)
                .expect("read mail")
                .is_some_and(|current| current.unread),
            "unknown row must not be guessed or retried locally"
        );
        let calls = transport.calls();
        assert!(
            !calls.iter().any(|call| matches!(
                call,
                emc2_mail::MockCall::Unread { mail_id, .. } if *mail_id == mails[1].id
            )),
            "unknown row was retried through the single-message path: {calls:?}"
        );
        let events = bridge.drain_events();
        assert!(
            events.iter().any(|event| matches!(
                event,
                BackendEvent::MailSaveFinished {
                    mail_id,
                    result: Err(_),
                    provider_attempted: true,
                    ..
                } if *mail_id == mails[1].id
            )),
            "post-submission batch failure must be reported as provider-attempted: {events:?}"
        );
    }

    #[test]
    fn invalid_read_batch_marks_every_submitted_row_unknown() {
        let (store, dir) = synthetic_store("read-batch-invalid");
        let transport = Arc::new(MockTransport::new());
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        let mails = seed_read_batch_pair(&store, "batch-invalid");
        let requested = vec![mails[0].clone(), mails[0].clone()];
        bridge
            .send(BackendCommand::SaveMailReadBatch(requested))
            .expect("batch command accepted");
        let mut events = Vec::new();
        for _ in 0..30 {
            if let Some(event) = bridge.recv_event(Duration::from_millis(100)) {
                events.push(event);
            }
            if events
                .iter()
                .filter(|event| matches!(event, BackendEvent::MailSaveFinished { .. }))
                .count()
                >= 2
            {
                break;
            }
        }
        let outcomes: Vec<&BackendEvent> = events
            .iter()
            .filter(|event| matches!(event, BackendEvent::MailSaveFinished { .. }))
            .collect();
        assert_eq!(outcomes.len(), 2, "expected per-row outcomes: {events:?}");
        assert!(
            outcomes.iter().all(|event| matches!(
                event,
                BackendEvent::MailSaveFinished {
                    result: Err(_),
                    provider_attempted: true,
                    ..
                }
            )),
            "whole-batch request failure is unknown for every row: {events:?}"
        );
        assert!(
            transport.calls().is_empty(),
            "invalid batch must not reach the provider"
        );
    }

    #[test]
    fn bulk_archive_action_repeats_provider_for_an_already_archived_row() {
        let (store, dir) = synthetic_store("bulk-archive-repeat");
        let transport = Arc::new(MockTransport::new());
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| !mail.archived)
            .expect("inbox mail");
        mail.archived = true;
        store.save_mail(&mail).expect("archive seed mail");
        bridge
            .send(BackendCommand::SaveMailBulkAction {
                mail: mail.clone(),
                action: BulkMailAction::Archive,
            })
            .expect("bulk action accepted");
        wait_until(
            || {
                transport
                    .calls()
                    .iter()
                    .any(|call| matches!(call, emc2_mail::MockCall::Archive { mail_id } if *mail_id == mail.id))
            },
            "archive action did not reach the provider",
        );
        assert!(
            store
                .get_mail(&mail.id)
                .expect("read mail")
                .is_some_and(|current| current.archived)
        );
    }

    #[test]
    fn bulk_trash_action_uses_trash_provider_and_removes_local_cache() {
        let (store, dir) = synthetic_store("bulk-trash-action");
        let transport = Arc::new(MockTransport::new());
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        let mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| !mail.archived)
            .expect("inbox mail");
        bridge
            .send(BackendCommand::SaveMailBulkAction {
                mail: mail.clone(),
                action: BulkMailAction::Trash,
            })
            .expect("bulk action accepted");
        wait_until(
            || store.get_mail(&mail.id).expect("read mail").is_none(),
            "trash action did not remove the cached row",
        );
        let calls = transport.calls();
        assert_eq!(
            calls
                .iter()
                .filter(|call| matches!(call, emc2_mail::MockCall::Trash { mail_id } if *mail_id == mail.id))
                .count(),
            1,
            "expected exactly one trash provider call: {calls:?}"
        );
        assert!(
            !calls
                .iter()
                .any(|call| matches!(call, emc2_mail::MockCall::Archive { .. })),
            "trash must not be degraded to archive: {calls:?}"
        );
    }

    #[test]
    fn bulk_pin_and_snooze_actions_are_local_only() {
        let (store, dir) = synthetic_store("bulk-local-actions");
        let transport = Arc::new(MockTransport::new());
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport.clone());
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| !mail.archived)
            .expect("inbox mail");
        mail.pinned = Some(true);
        bridge
            .send(BackendCommand::SaveMailBulkAction {
                mail: mail.clone(),
                action: BulkMailAction::Pin,
            })
            .expect("pin action accepted");
        wait_until(
            || {
                store
                    .get_mail(&mail.id)
                    .expect("read mail")
                    .is_some_and(|current| current.pinned == Some(true))
            },
            "pin did not commit locally",
        );
        mail.pinned = None;
        bridge
            .send(BackendCommand::SaveMailBulkAction {
                mail: mail.clone(),
                action: BulkMailAction::Unpin,
            })
            .expect("unpin action accepted");
        wait_until(
            || {
                store
                    .get_mail(&mail.id)
                    .expect("read mail")
                    .is_some_and(|current| current.pinned.is_none())
            },
            "unpin did not clear the local pin",
        );
        assert!(
            transport.calls().is_empty(),
            "pin/unpin are local actions: {:?}",
            transport.calls()
        );
    }

    #[test]
    fn provider_archive_identity_updates_confirmed_mailbox_binding() {
        let (store, dir) = synthetic_store("archive-identity");
        let transport = Arc::new(MockTransport::new());
        transport.set_move_identity(emc2_mail::provider::RemoteMoveIdentity {
            remote_id: None,
            mailbox: Some(emc2_core::MailMailbox {
                path: "Archive".into(),
                uid_validity: "77".into(),
                uid: 99,
            }),
        });
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport);
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| !mail.archived)
            .expect("inbox mail");
        mail.snoozed_until = Some(now_ms() + 60_000);
        store.save_mail(&mail).expect("save snooze");
        mail.archived = true;
        bridge
            .send(BackendCommand::SaveMail(mail.clone()))
            .expect("save command accepted");
        wait_until(
            || {
                store
                    .get_mail(&mail.id)
                    .expect("read mail")
                    .expect("mail exists")
                    .mailbox
                    .as_ref()
                    .is_some_and(|mailbox| mailbox.path == "Archive" && mailbox.uid == 99)
            },
            "confirmed archive identity did not commit",
        );
        assert_eq!(
            store
                .get_mail(&mail.id)
                .expect("read mail")
                .expect("mail exists")
                .snoozed_until,
            mail.snoozed_until,
            "provider archive preserves the independent local snooze state"
        );
        assert!(
            bridge.drain_events().iter().any(|event| matches!(
                event,
                BackendEvent::MailSaveFinished {
                    mail_id,
                    account_id,
                    result: Ok(()),
                    ..
                } if *mail_id == mail.id && *account_id == mail.account_id
            )),
            "provider completion emits the exact mail mutation acknowledgement"
        );
    }

    #[test]
    fn provider_restore_identity_updates_remote_id_and_clears_binding() {
        let (store, dir) = synthetic_store("restore-identity");
        let transport = Arc::new(MockTransport::new());
        transport.set_move_identity(emc2_mail::provider::RemoteMoveIdentity {
            remote_id: Some("88:123".into()),
            mailbox: None,
        });
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport);
        let mut mail = store
            .list_mails()
            .expect("mail")
            .into_iter()
            .find(|mail| mail.archived)
            .expect("archived mail");
        mail.mailbox = Some(emc2_core::MailMailbox {
            path: "Archive".into(),
            uid_validity: "77".into(),
            uid: 99,
        });
        mail.archived = false;
        bridge
            .send(BackendCommand::SaveMail(mail.clone()))
            .expect("save command accepted");
        wait_until(
            || {
                store
                    .get_mail(&mail.id)
                    .expect("read mail")
                    .expect("mail exists")
                    .remote_id
                    == "88:123"
            },
            "confirmed restore identity did not commit",
        );
        let current = store.get_mail(&mail.id).unwrap().unwrap();
        assert!(current.mailbox.is_none());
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
            if let Some(BackendEvent::MailSaveFinished { result, .. }) =
                bridge.recv_event(remaining)
                && let Err(message) = result
            {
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
    #[tokio::test]
    async fn autopilot_skips_first_import_and_handles_only_fresh_low_value_mail() {
        let (store, _dir) = empty_store("inbox-autopilot-sync");
        let account = gmail_stored_account("acct-autopilot", "owner@gmail.com", "refresh");
        store.save_account(&account).expect("save account");
        store
            .save_inbox_autopilot_settings(&emc2_core::InboxAutopilotSettings {
                enabled: true,
                tabs: vec![emc2_core::InboxTab::Newsletters],
            })
            .expect("save autopilot settings");

        let mut first_import = account.clone();
        first_import.has_synced = Some(false);
        let empty_transport = MockTransport::new();
        let (_, first_arrived) = sync_account_snapshot(&store, &empty_transport, &first_import)
            .await
            .expect("first sync");
        assert!(first_arrived.is_empty(), "first import never notifies");
        assert!(store.list_mails().expect("mails").is_empty());

        let mut low = Mail::new(
            "fresh-low",
            account.account.id.clone(),
            "remote-fresh-low",
            "Digest",
            "news@substack.com",
            "owner@gmail.com",
            "Weekly digest",
            "weekly digest unsubscribe",
            "weekly digest unsubscribe",
            1,
        );
        low.category = emc2_core::Category::Other;
        low.relevance = 1;
        low.reason = "Newsletter or promotion".into();
        low.unread = true;
        let incoming_transport = MockTransport::with_inbox(vec![low]);
        let (_, arrived) = sync_account_snapshot(&store, &incoming_transport, &account)
            .await
            .expect("second sync");
        assert_eq!(arrived.len(), 1);
        assert_eq!(arrived[0].id, "fresh-low");

        let stored = store
            .get_mail("fresh-low")
            .expect("read mail")
            .expect("fresh mail stored");
        let handled = stored.handled.as_ref().expect("autopilot handled mail");
        assert_eq!(handled.by, MailHandledBy::Autopilot);
        assert_eq!(
            handled.reason.as_deref(),
            Some("Inbox autopilot: Newsletters mail")
        );
        assert!(stored.unread, "autopilot never changes provider read state");
        assert!(!stored.archived, "autopilot never archives provider mail");

        sync_account_snapshot(&store, &incoming_transport, &account)
            .await
            .expect("repeat sync");
        let repeat = store
            .get_mail("fresh-low")
            .expect("read mail")
            .expect("fresh mail stored");
        assert_eq!(repeat.handled, stored.handled);
    }
    fn invitation_source_mail(method: emc2_core::InvitationMethod) -> Mail {
        let invitation = emc2_core::Invitation {
            uid: "invite-1".into(),
            sequence: 2,
            method,
            organizer: "organizer@example.com".into(),
            attendees: vec![emc2_core::InvitationAttendee {
                email: "owner@gmail.com".into(),
                response: emc2_core::InvitationResponse::NeedsAction,
            }],
            title: "Planning".into(),
            start: "2026-12-10T10:00:00Z".into(),
            end: "2026-12-10T11:00:00Z".into(),
            all_day: false,
            location: None,
            notes: None,
            meet_link: None,
        };
        let mut mail = Mail::new(
            "mail-invite",
            "acct-invite",
            "remote-invite",
            "Organizer",
            "organizer@example.com",
            "owner@gmail.com",
            "Invitation: Planning",
            "Planning",
            "Invitation body",
            1_000,
        );
        mail.message_id = Some("<invite@example.com>".into());
        mail.thread_id = Some("thread-invite".into());
        mail.invitation = Some(emc2_core::MailInvitation::Ok {
            invitation: serde_json::to_value(invitation).expect("serialize invitation"),
        });
        mail
    }

    #[test]
    fn invitation_reply_creates_idempotent_local_draft_and_event() {
        let (store, _dir) = empty_store("invitation-reply");
        store
            .save_account(&gmail_stored_account(
                "acct-invite",
                "owner@gmail.com",
                "token",
            ))
            .expect("save account");
        let mail = invitation_source_mail(emc2_core::InvitationMethod::Request);
        store.save_mail(&mail).expect("save invitation mail");
        let fingerprint = emc2_core::invitation_fingerprint(&mail);

        let draft = store
            .prepare_invitation_reply(
                &mail.id,
                &fingerprint,
                emc2_core::InvitationResponse::Accepted,
                None,
            )
            .expect("prepare reply");
        assert_eq!(draft.subject, "ACCEPTED: Planning");
        assert_eq!(draft.to, vec!["organizer@example.com"]);
        assert_eq!(
            draft.body,
            "owner@gmail.com: ACCEPTED\nPlanning\n2026-12-10T10:00:00Z to 2026-12-10T11:00:00Z"
        );
        assert!(draft.calendar_context.is_some());
        let repeated = store
            .prepare_invitation_reply(
                &mail.id,
                &fingerprint,
                emc2_core::InvitationResponse::Accepted,
                None,
            )
            .expect("repeat reply preparation");
        assert_eq!(repeated.id, draft.id);
        let events = store.list_calendar_events().expect("calendar events");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].uid.as_deref(), Some("invite-1"));
        assert_eq!(
            events[0].my_response,
            Some(emc2_core::CalendarResponse::Accepted)
        );
    }

    #[test]
    fn invitation_cancel_requires_review_then_updates_event() {
        let (store, _dir) = empty_store("invitation-cancel");
        store
            .save_account(&gmail_stored_account(
                "acct-invite",
                "owner@gmail.com",
                "token",
            ))
            .expect("save account");
        let mail = invitation_source_mail(emc2_core::InvitationMethod::Request);
        store.save_mail(&mail).expect("save invitation mail");
        let fingerprint = emc2_core::invitation_fingerprint(&mail);
        store
            .prepare_invitation_reply(
                &mail.id,
                &fingerprint,
                emc2_core::InvitationResponse::Accepted,
                None,
            )
            .expect("prepare reply");
        let mut cancel = invitation_source_mail(emc2_core::InvitationMethod::Cancel);
        cancel.id = "mail-cancel".into();
        cancel.remote_id = "remote-cancel".into();
        store.save_mail(&cancel).expect("save cancellation");
        let cancel_fingerprint = emc2_core::invitation_fingerprint(&cancel);
        assert!(
            store
                .apply_calendar_message(&cancel.id, &cancel_fingerprint, None)
                .is_err()
        );
        let current = store.list_calendar_events().expect("calendar events")[0].clone();
        let token = emc2_core::invitation_review_token(&cancel_fingerprint, Some(&current));
        let updated = store
            .apply_calendar_message(&cancel.id, &cancel_fingerprint, Some(&token))
            .expect("apply cancellation");
        assert_eq!(updated.cancelled, Some(true));
        assert_eq!(updated.sequence, Some(2));
    }

    #[test]
    fn event_invitation_preparation_is_idempotent_and_advances_cancellation_sequence() {
        let (store, _dir) = empty_store("event-invitation");
        store
            .save_account(&gmail_stored_account(
                "acct-organizer",
                "owner@gmail.com",
                "token",
            ))
            .expect("save account");
        let event = CalendarEvent {
            id: "event-local".into(),
            source: emc2_core::CalendarEventSource::Local,
            title: "Planning".into(),
            start: "2026-12-10T10:00:00.000Z".into(),
            end: "2026-12-10T11:00:00.000Z".into(),
            all_day: false,
            account_id: Some("acct-organizer".into()),
            location: Some("Room 1".into()),
            description: Some("Agenda".into()),
            meet_link: None,
            attendees: vec![
                emc2_core::CalendarPerson {
                    email: "owner@gmail.com".into(),
                    name: None,
                    response: Some(emc2_core::CalendarResponse::Accepted),
                    self_person: Some(true),
                    organizer: Some(true),
                },
                emc2_core::CalendarPerson {
                    email: "one@example.com".into(),
                    name: None,
                    response: None,
                    self_person: None,
                    organizer: None,
                },
                emc2_core::CalendarPerson {
                    email: "two@example.com".into(),
                    name: None,
                    response: None,
                    self_person: None,
                    organizer: None,
                },
            ],
            source_mail_id: None,
            remote_id: None,
            calendar_id: None,
            calendar_name: None,
            color: None,
            html_link: None,
            my_response: None,
            uid: None,
            sequence: None,
            organizer: None,
            cancelled: None,
            revision: 0,
            updated_at: 0,
            work_session: None,
        };
        let saved = store.save_calendar_event(&event, None).expect("save event");
        let draft = store
            .prepare_event_invitation(
                &saved.id,
                saved.revision,
                emc2_core::InvitationMethod::Request,
            )
            .expect("prepare request");
        assert_eq!(draft.subject, "Invitation: Planning");
        assert_eq!(draft.to, vec!["one@example.com"]);
        assert_eq!(
            draft.cc.as_deref(),
            Some(&["two@example.com".to_string()][..])
        );
        assert_eq!(
            draft.body,
            "Planning\n2026-12-10T10:00:00.000Z to 2026-12-10T11:00:00.000Z\nRoom 1\n\nAgenda"
        );
        assert_eq!(
            draft
                .calendar_context
                .as_ref()
                .map(|context| context.revision),
            Some(saved.revision)
        );
        let repeated = store
            .prepare_event_invitation(
                &saved.id,
                saved.revision,
                emc2_core::InvitationMethod::Request,
            )
            .expect("repeat preparation");
        assert_eq!(repeated.id, draft.id);
        let updated = store
            .get_calendar_event(&saved.id)
            .expect("read event")
            .expect("event exists");
        assert_eq!(updated.revision, saved.revision);
        assert_eq!(updated.uid.as_deref(), Some("event-local@emc2.invalid"));
        assert_eq!(updated.organizer.as_deref(), Some("owner@gmail.com"));
        assert_eq!(updated.sequence, Some(0));
        let cancel = store
            .prepare_event_invitation(
                &saved.id,
                saved.revision,
                emc2_core::InvitationMethod::Cancel,
            )
            .expect("prepare cancellation");
        assert_eq!(cancel.subject, "Cancelled: Planning");
        let invitation: emc2_core::Invitation =
            serde_json::from_value(cancel.invitation.clone().expect("typed invitation"))
                .expect("valid invitation");
        assert_eq!(invitation.method, emc2_core::InvitationMethod::Cancel);
        assert_eq!(invitation.sequence, 1);
    }

    #[test]
    fn provider_search_imports_uncached_mail_and_reports_coverage() {
        let dir = test_profile("provider-search");
        let (key, _) = resolve_data_key(&dir, None).expect("create test key");
        let store = Arc::new(MailStore::open_with_key(&dir, key).expect("open test store"));
        let dataset = SyntheticDataset::demo();
        store
            .seed_dataset(&dataset)
            .expect("seed synthetic dataset");
        let transport = Arc::new(MockTransport::new());
        let mut found = Mail::new(
            "acct-work:provider-search-1",
            "acct-work",
            "provider-search-1",
            "Sender",
            "sender@example.com",
            "owner@example.com",
            "Invoice",
            "Invoice preview",
            "Invoice body",
            1_700_000_000_000,
        );
        found.message_id = Some("provider-search-1@example.com".into());
        transport.set_provider_search_fetch(emc2_mail::provider::ProviderSearchFetch {
            messages: vec![found],
            examined: 3,
            complete: true,
            narrowed: vec!["is:pinned"],
            mailboxes: vec![emc2_core::ProviderSearchMailbox::Archive],
        });
        let bridge = BackendBridge::with_shared_store(Arc::clone(&store), dir, transport);
        bridge
            .send(BackendCommand::SearchProvider {
                account_id: "acct-work".into(),
                query: "invoice is:pinned".into(),
                run_id: 77,
            })
            .expect("provider search command accepted");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "provider search did not finish");
            let Some(event) = bridge.recv_event(remaining) else {
                continue;
            };
            if let BackendEvent::ProviderSearchFinished {
                key,
                run_id,
                cancelled,
                result,
            } = event
            {
                assert_eq!(
                    key,
                    "acct-work
invoice is:pinned"
                );
                assert_eq!(run_id, 77);
                assert!(!cancelled);
                let result = result.expect("provider search succeeds");
                assert_eq!(result.examined, 3);
                assert_eq!(result.imported, 1);
                assert!(result.complete);
                assert_eq!(
                    result.mailboxes,
                    vec![emc2_core::ProviderSearchMailbox::Archive]
                );
                assert_eq!(result.narrowed, vec!["is:pinned"]);
                break;
            }
        }
        let imported = store
            .get_mail("acct-work:provider-search-1")
            .expect("read imported mail")
            .expect("provider result imported");
        assert!(imported.archived);
        assert_eq!(imported.snoozed_until, None);
    }
}
