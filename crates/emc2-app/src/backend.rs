use std::collections::BTreeSet;
use std::fmt::{Display, Formatter};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use emc2_core::{
    Account, AccountCredentials, AgentProposal, AgentProposalReceipt, AgentProposalStatus,
    CalendarEvent, Commitment, ComposePreferences, Draft, DraftContent, Mail, MailContentNode,
    McpSettings, OutboxRecord, OutboxState, OutboxStatus, PrivacyWords, Project, ProjectDecision,
    RecentRecipient, Rule, SavedContact, SavedView, SendPayload, StoredAccount,
    embedded_attachment, image_source, parse_mail_content,
};
use emc2_mail::{MailError, MailService, MailTransport, start_mcp_server};
use emc2_store::{MailStore, StoreError, encode_key_for_environment, resolve_data_key};
use rune::Waker;
use tokio::sync::{Semaphore, mpsc as tokio_mpsc};

use crate::state::{AppState, BackendCommand, ToastKind};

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
/// transport; every other provider uses the IMAP/SMTP implementation.
struct ProviderDispatch;

impl MailTransport for ProviderDispatch {
    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<Vec<emc2_core::Mail>>> {
        Box::pin(async move {
            let transport = emc2_mail::LiveTransport::for_account(account);
            transport.sync_inbox(account, limit).await
        })
    }

    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a emc2_core::Mail,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<()>> {
        Box::pin(async move {
            let transport = emc2_mail::LiveTransport::for_account(account);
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
            let transport = emc2_mail::LiveTransport::for_account(account);
            transport.set_unread_remote(account, mail, unread).await
        })
    }

    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a emc2_core::Mail,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<()>> {
        Box::pin(async move {
            let transport = emc2_mail::LiveTransport::for_account(account);
            transport.trash_remote(account, mail).await
        })
    }

    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> emc2_mail::provider::BoxFuture<'a, emc2_mail::MailResult<emc2_mail::SendResult>> {
        Box::pin(async move {
            let transport = emc2_mail::LiveTransport::for_account(account);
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

/// Owns the desktop side of the asynchronous backend. Commands are cheap to
/// submit from Rune handlers; SQLite, network sync, sending and MCP work all
/// run on a dedicated Tokio runtime thread.
pub struct BackendBridge {
    commands: tokio_mpsc::UnboundedSender<BackendCommand>,
    events: mpsc::Receiver<BackendEvent>,
    waker: Arc<Mutex<Option<Waker>>>,
    snapshots: Arc<Mutex<Option<StateSnapshot>>>,
    store: MailStore,
    profile_dir: PathBuf,
}

impl BackendBridge {
    pub fn connect(profile: &ProfileConfig) -> Result<Option<Self>, BackendError> {
        let ProfileConfig::IsolatedProfile(path) = profile else {
            return Ok(None);
        };
        let explicit_key = std::env::var("MAIL_DATA_KEY").ok();
        let (key, _) = resolve_data_key(path, explicit_key.as_deref())?;
        let store = MailStore::open_with_key(path, key)?;
        Ok(Some(Self::with_transport(
            store,
            path.clone(),
            Arc::new(ProviderDispatch),
        )))
    }

    pub fn with_transport(
        store: MailStore,
        profile_dir: PathBuf,
        transport: Arc<dyn MailTransport>,
    ) -> Self {
        let (commands, mut command_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();
        let (events, event_rx) = mpsc::channel::<BackendEvent>();
        let waker = Arc::new(Mutex::new(None::<Waker>));
        let sink = EventSink {
            events,
            waker: Arc::clone(&waker),
        };
        let worker_store = store.clone();
        let worker_profile = profile_dir.clone();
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
                    let service = Arc::new(MailService::new(worker_store.clone(), transport));
                    let mut worker = BackendWorker {
                        store: worker_store,
                        service,
                        profile_dir: worker_profile,
                        sink,
                        snapshots: worker_snapshots,
                        mcp: None,
                        remote_image_permits: Arc::new(Semaphore::new(6)),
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

    /// Read the initial profile once at startup, before the first frame. The
    /// frame loop itself never performs this file or database work.
    pub fn initial_state(&self) -> Result<AppState, BackendError> {
        let mut state = AppState::empty();
        state.demo_mode = false;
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

struct BackendWorker {
    store: MailStore,
    service: Arc<MailService>,
    profile_dir: PathBuf,
    sink: EventSink,
    snapshots: Arc<Mutex<Option<StateSnapshot>>>,
    mcp: Option<emc2_mail::McpServerHandle>,
    remote_image_permits: Arc<Semaphore>,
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
            BackendCommand::SaveMail(mail) => {
                self.store.save_mail(&mail).map_err(BackendError::from)
            }
            BackendCommand::DeleteMail(id) => self
                .store
                .delete_mail(&id)
                .map(|_| ())
                .map_err(BackendError::from),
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
            } => {
                self.connect_account(
                    provider, email, name, password, imap_host, imap_port, smtp_host, smtp_port,
                )
                .await;
                return;
            }
            BackendCommand::RemoveAccount(id) => self.remove_account(&id),
            BackendCommand::SaveCommitment(commitment) => self.save_commitment(&commitment),
            BackendCommand::SaveProject(project) => self.save_project(&project),
            BackendCommand::SaveCalendarEvent(event) => self.save_calendar_event(&event),
            BackendCommand::SaveContact(contact) => self
                .store
                .save_contact(&contact)
                .map(|_| ())
                .map_err(BackendError::from),
            BackendCommand::SyncAll => {
                self.sync_all().await;
                return;
            }
            BackendCommand::UpdateMcp(settings) => {
                self.update_mcp(settings).await;
                return;
            }
            BackendCommand::ApproveProposal(id) => self.update_proposal(&id, true),
            BackendCommand::RejectProposal(id) => self.update_proposal(&id, false),
            BackendCommand::ExportBackup => self.export_backup(),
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
    ) {
        let finish = |error: Option<String>| {
            self.sink
                .emit(BackendEvent::ConnectAccountFinished { error });
        };
        let accounts = match self.store.list_accounts() {
            Ok(accounts) => accounts,
            Err(error) => {
                finish(Some(format!("Unable to read connected accounts: {error}")));
                return;
            }
        };
        let existing_id = accounts
            .iter()
            .find(|account| {
                account.account.provider == provider
                    && account.account.email.eq_ignore_ascii_case(&email)
            })
            .map(|account| account.account.id.clone());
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
        let account = StoredAccount {
            account: Account {
                id: id.clone(),
                email: email.clone(),
                name,
                provider,
                error: None,
                sync_failure: None,
                sync_warning: None,
                sync_status: None,
            },
            has_synced: Some(false),
            credentials: AccountCredentials {
                refresh_token: None,
                password,
                imap_host,
                smtp_host,
                imap_port,
                smtp_port,
                username: Some(email),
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

    fn cancel_outbox(&self, id: &str) -> Result<(), BackendError> {
        self.store.cancel_outbox_to_draft(id)?;
        self.emit_outbox();
        Ok(())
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
        if !self.store.delete_account(id)? {
            return Err(BackendError("Account not found.".into()));
        }
        for entry in outbox.iter().filter(|entry| entry.status.account_id == id) {
            self.store.delete_record(KIND_OUTBOX, &entry.status.id)?;
        }
        for draft in self.store.list_records::<Draft>(KIND_DRAFT)? {
            if draft.account_id == id {
                self.store.delete_record(KIND_DRAFT, &draft.id)?;
            }
        }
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
        let mut synced = Vec::new();
        let mut error = None;
        for account_id in account_ids {
            match self.service.sync_account(&account_id).await {
                Ok(mail) => synced.extend(mail),
                Err(sync_error) => {
                    error = Some(sync_error.to_string());
                    break;
                }
            }
        }
        let last_sync = self.store.get_last_sync().unwrap_or(None);
        self.publish_snapshot();
        self.sink.emit(BackendEvent::SyncFinished {
            accounts: account_count,
            messages: synced.len(),
            last_sync,
            error,
        });
    }

    fn publish_snapshot(&self) {
        if let Some(snapshot) = self.capture_snapshot()
            && let Ok(mut slot) = self.snapshots.lock()
        {
            *slot = Some(snapshot);
        }
    }

    fn capture_snapshot(&self) -> Option<StateSnapshot> {
        let workspace = self.store.workspace().ok()?;
        Some(StateSnapshot {
            accounts: self
                .store
                .list_accounts()
                .ok()?
                .into_iter()
                .map(|stored| stored.account)
                .collect(),
            messages: self.store.list_mails().ok()?,
            drafts: self.store.list_records(KIND_DRAFT).ok()?,
            outbox: self.store.outbox_statuses().ok()?,
            rules: self.store.list_rules().ok()?,
            commitments: workspace.commitments,
            projects: workspace.projects,
            decisions: workspace.decisions,
            calendar_events: self.store.list_calendar_events().ok()?,
            contacts: self.store.list_contacts().ok()?,
            recent_recipients: self.store.list_recent_recipients(None).ok()?,
            proposals: workspace.proposals,
            saved_views: self.store.list_views().ok()?,
            mcp: self.store.get_mcp_settings().ok()?,
            compose_prefs: self.store.get_compose_preferences().ok()?,
            privacy_words: self.store.get_privacy_words().ok()?,
            last_sync: self.store.get_last_sync().ok()?,
        })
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
        if self.mcp.is_none() {
            match start_mcp_server(self.store.clone(), Arc::clone(&self.service), 0).await {
                Ok(handle) => {
                    settings.endpoint = Some(handle.endpoint());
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

    fn update_proposal(&self, id: &str, approve: bool) -> Result<(), BackendError> {
        let mut proposal: AgentProposal = self
            .store
            .get_record(KIND_PROPOSAL, id)?
            .ok_or_else(|| BackendError("Agent proposal not found.".into()))?;
        let now = now_ms();
        if approve {
            if proposal.status == AgentProposalStatus::Pending {
                proposal.status = AgentProposalStatus::Executing;
            }
        } else {
            proposal.status = AgentProposalStatus::Rejected;
            proposal.receipt = Some(AgentProposalReceipt {
                at: now,
                message: "Rejected by user".into(),
                draft_id: None,
            });
        }
        self.store.save_agent_proposal(&proposal)?;
        Ok(())
    }

    fn export_backup(&self) -> Result<(), BackendError> {
        let passphrase = encode_key_for_environment(self.store.data_key());
        let export = self.store.export_backup(&passphrase)?;
        let backup_dir = self.profile_dir.join("backups");
        std::fs::create_dir_all(&backup_dir)?;
        let filename = format!(
            "emc2-backup-{}-{}.emc2-backup",
            now_ms(),
            &export.sha256[..12]
        );
        let path = backup_dir.join(&filename);
        let temporary = backup_dir.join(format!("{filename}.tmp"));
        {
            use std::io::Write as _;
            let mut file = std::fs::File::create(&temporary)?;
            file.write_all(export.file.as_bytes())?;
            file.sync_all()?;
        }
        std::fs::rename(&temporary, &path)?;
        self.sink.notice(
            ToastKind::Success,
            format!("Encrypted backup exported as {filename}"),
        );
        Ok(())
    }

    async fn process_outbox_tick(&mut self) {
        match self.service.process_due_outbox(now_ms()).await {
            Ok(processed) if processed > 0 => self.emit_outbox(),
            Ok(_) => {}
            Err(error) => self.sink.error(error),
        }
    }

    fn emit_outbox(&self) {
        match self.store.outbox_statuses() {
            Ok(statuses) => self.sink.emit(BackendEvent::OutboxUpdated(statuses)),
            Err(error) => self.sink.error(error),
        }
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
    use emc2_mail::MockTransport;

    fn test_profile(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("emc2-backend-{name}-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn backend_executes_commands_persists_and_emits_events() {
        let dir = test_profile("commands");
        let (key, _) = resolve_data_key(&dir, None).expect("create test key");
        let store = MailStore::open_with_key(&dir, key).expect("open test store");
        let mut dataset = SyntheticDataset::demo();
        dataset.outbox.clear();
        store
            .seed_dataset(&dataset)
            .expect("seed synthetic dataset");
        let bridge = BackendBridge::with_transport(
            store.clone(),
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
                BackendEvent::Notice { .. }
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
        let store = MailStore::open_with_key(&dir, key).expect("open test store");
        let transport = Arc::new(MockTransport::new());
        transport.set_sync_error(Some("authentication failed".into()));
        let bridge = BackendBridge::with_transport(store.clone(), dir, transport);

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
}
