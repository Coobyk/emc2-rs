use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use chrono::{Datelike, TimeZone, Utc};
use emc2_core::{
    Account, AgentProposal, AgentProposalStatus, CalendarEvent, Category, Commitment,
    CommitmentChange, CommitmentStatus, ComposePreferences, Draft, DraftContent, InboxTab, Mail,
    MailContentNode, MailDirection, MailHandled, MailHandledBy, MailMailbox, MailPrivacyInput,
    McpSettings, OutboxState, OutboxStatus, PrivacyAccount, PrivacyWords, Project, ProjectDecision,
    Provider, RecentRecipient, Rule, SavedContact, SavedView, SavedViewKind, SavedViewSort,
    SyntheticDataset, apply_privacy_words, collect_mail_private_names, compile_mail_search,
    embedded_attachment, image_source, inbox_tab, learned_owner_names, parse_mail_content,
    redact_private_text, scoped_message_names,
};
use rune::{Image, ImageCache, Key, Mods, TextEdit};

use crate::theme::ThemeConfig;

pub use emc2_core::ReadFilter;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorkView {
    #[default]
    Today,
    Projects,
    Calendar,
    AgentReview,
    Contacts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MailView {
    #[default]
    Inbox,
    Sent,
    Drafts,
    Scheduled,
    Snoozed,
    Handled,
    Archive,
    AllCached,
    Trash,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    #[default]
    Appearance,
    Accounts,
    Sorting,
    Compose,
    Privacy,
    Interaction,
    AiAgents,
    Mcp,
    Backup,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavRoute {
    Mail(MailView),
    Work(WorkView),
    Settings(SettingsSection),
}

impl Default for NavRoute {
    fn default() -> Self {
        Self::Mail(MailView::Inbox)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TodayFilter {
    #[default]
    Open,
    Waiting,
    Completed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MailSort {
    #[default]
    Newest,
    Oldest,
    Relevance,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReaderToolbarMode {
    #[default]
    CompactOneRow,
    ActionsOnly,
    TwoRows,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ComposeMode {
    #[default]
    New,
    Reply,
    ReplyAll,
    Forward,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComposeState {
    pub draft_id: Option<String>,
    pub account_id: String,
    pub mode: ComposeMode,
    pub in_reply_to: Option<String>,
    pub thread_id: Option<String>,
    pub to: TextEdit,
    pub cc: TextEdit,
    pub bcc: TextEdit,
    pub show_cc_bcc: bool,
    pub subject: TextEdit,
    pub body: TextEdit,
    pub minimized: bool,
    pub expanded: bool,
    pub inline_under_mail_id: Option<String>,
    pub save_status: String,
}

impl ComposeState {
    pub fn new(account_id: impl Into<String>, mode: ComposeMode) -> Self {
        Self {
            draft_id: None,
            account_id: account_id.into(),
            mode,
            in_reply_to: None,
            thread_id: None,
            to: TextEdit::new(""),
            cc: TextEdit::new(""),
            bcc: TextEdit::new(""),
            show_cc_bcc: false,
            subject: TextEdit::new(""),
            body: TextEdit::new(""),
            minimized: false,
            expanded: false,
            inline_under_mail_id: None,
            save_status: String::new(),
        }
    }

    pub fn from_draft(draft: &Draft) -> Self {
        let mut state = Self::new(draft.account_id.clone(), ComposeMode::New);
        state.draft_id = Some(draft.id.clone());
        state.in_reply_to = draft.in_reply_to.clone();
        state.thread_id = draft.thread_id.clone();
        state.to.replace_text(draft.to.join(", "));
        state.cc.replace_text(
            draft
                .cc
                .as_ref()
                .map(|items| items.join(", "))
                .unwrap_or_default(),
        );
        state.bcc.replace_text(
            draft
                .bcc
                .as_ref()
                .map(|items| items.join(", "))
                .unwrap_or_default(),
        );
        state.show_cc_bcc = draft.cc.as_ref().is_some_and(|items| !items.is_empty())
            || draft.bcc.as_ref().is_some_and(|items| !items.is_empty());
        state.subject.replace_text(draft.subject.clone());
        state.body.replace_text(draft.body.clone());
        state.save_status = "Saved".into();
        state
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConnectAccountForm {
    pub provider: Provider,
    pub email: TextEdit,
    pub name: TextEdit,
    pub password: TextEdit,
    pub imap_host: TextEdit,
    pub imap_port: TextEdit,
    pub smtp_host: TextEdit,
    pub smtp_port: TextEdit,
    pub error: Option<String>,
    pub pending: bool,
}

impl Default for ConnectAccountForm {
    fn default() -> Self {
        Self {
            provider: Provider::Gmail,
            email: TextEdit::new(""),
            name: TextEdit::new(""),
            password: TextEdit::new(""),
            imap_host: TextEdit::new(""),
            imap_port: TextEdit::new(""),
            smtp_host: TextEdit::new(""),
            smtp_port: TextEdit::new(""),
            error: None,
            pending: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TeachForm {
    pub mail_id: String,
    pub sender: String,
    pub subject: String,
    pub target_tab: InboxTab,
    pub category: Category,
    pub relevance: u8,
    pub instruction: TextEdit,
    pub account_scoped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogKind {
    CommandPalette,
    Snooze(String),
    Teach,
    ConnectAccount,
    Shortcuts,
    UnsubscribeReview(String),
    ReaderMoreMenu(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastKind {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UndoAction {
    Archive {
        mail_id: String,
        was_archived: bool,
    },
    Handled {
        mail_id: String,
        previous: Option<MailHandled>,
    },
    Snooze {
        mail_id: String,
        previous: Option<i64>,
    },
    UndoSend {
        outbox_id: String,
        draft: Box<Draft>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppToast {
    pub id: u64,
    pub message: String,
    pub kind: ToastKind,
    pub undo_action: Option<UndoAction>,
}

#[derive(Clone, Debug)]
pub enum RemoteImageLoad {
    Loading,
    Ready(Image),
    Failed,
}

#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum BackendCommand {
    SyncAll,
    SaveMail(Mail),
    DeleteMail(String),
    SaveRule(Rule),
    DeleteRule(String),
    SaveDraft(Draft),
    DeleteDraft(String),
    SendMail {
        outbox_id: String,
        account_id: String,
        content: DraftContent,
        due_at: i64,
    },
    CancelOutbox(String),
    ConnectAccount {
        provider: Provider,
        email: String,
        name: Option<String>,
        password: Option<String>,
        imap_host: Option<String>,
        imap_port: Option<u16>,
        smtp_host: Option<String>,
        smtp_port: Option<u16>,
    },
    RemoveAccount(String),
    SaveCommitment(Commitment),
    SaveProject(Project),
    SaveCalendarEvent(CalendarEvent),
    SaveContact(SavedContact),
    UpdateMcp(McpSettings),
    ApproveProposal(String),
    RejectProposal(String),
    ExportBackup,
    LoadRemoteImage {
        mail_id: String,
        src: String,
    },
    LoadEmbeddedImage {
        mail_id: String,
        attachment_id: String,
        key: String,
    },
}

#[derive(Clone)]
pub struct AppState {
    pub search_edit: TextEdit,
    pub command_palette_edit: TextEdit,
    pub settings_filter_edit: TextEdit,
    pub contacts_search_edit: TextEdit,
    pub compose: Option<ComposeState>,
    pub connect_form: ConnectAccountForm,
    pub teach_form: Option<TeachForm>,
    pub quick_track_edit: TextEdit,
    pub privacy_hidden_edit: TextEdit,
    pub privacy_visible_edit: TextEdit,
    pub signature_edit: TextEdit,
    pub template_name_edit: TextEdit,
    pub template_body_edit: TextEdit,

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

    pub theme: ThemeConfig,
    pub sidebar_open: bool,
    pub route: NavRoute,
    pub inbox_tab: InboxTab,
    pub account_filter: Option<String>,
    pub read_filter: ReadFilter,
    pub mail_sort: MailSort,
    pub cursor_mail_id: Option<String>,
    pub open_mail_id: Option<String>,
    pub selected_mail_ids: BTreeSet<String>,
    pub expanded_thread_ids: BTreeSet<String>,
    pub expanded_quote_ids: BTreeSet<String>,
    pub privacy_mode: bool,
    pub remote_images_default: bool,
    pub privacy_session_show_images: bool,
    pub single_click_open: bool,
    pub keyboard_shortcuts_enabled: bool,
    pub undo_send_delay_secs: u64,
    pub reader_toolbar_mode: ReaderToolbarMode,
    pub dialog: Option<DialogKind>,
    pub today_filter: TodayFilter,
    pub selected_commitment_id: Option<String>,
    pub selected_project_id: Option<String>,
    pub selected_calendar_day: String,
    pub calendar_month_year: (i32, u32),
    pub toasts: Vec<AppToast>,
    pub syncing: bool,
    pub last_sync: Option<i64>,
    pub status_note: Option<String>,
    pub demo_mode: bool,
    pub pending_commands: Vec<BackendCommand>,
    pub image_cache: Option<Arc<ImageCache>>,
    pub remote_images: BTreeMap<String, RemoteImageLoad>,

    /// When set, `now_ms` is deterministic. Demo and headless states set this;
    /// runtime states leave it empty and use UTC time.
    pub fixed_now_ms: Option<i64>,
    next_id: u64,
}

impl Default for AppState {
    fn default() -> Self {
        Self::empty()
    }
}

impl AppState {
    pub fn empty() -> Self {
        Self::new_shell(None, false)
    }

    pub fn demo() -> Self {
        let mut state = Self::from_dataset(SyntheticDataset::demo());
        state.demo_mode = true;
        state.fixed_now_ms = Some(emc2_core::DEMO_NOW);
        state.set_calendar_day_from_now(emc2_core::DEMO_NOW);
        state
    }

    pub fn from_dataset(dataset: SyntheticDataset) -> Self {
        let mut state = Self::empty();
        state.accounts = dataset.accounts;
        state.messages = dataset.messages;
        state.drafts = dataset.drafts;
        state.outbox = dataset
            .outbox
            .into_iter()
            .map(|record| record.status)
            .collect();
        state.rules = dataset.rules;
        state.commitments = dataset.workspace.commitments;
        state.projects = dataset.workspace.projects;
        state.decisions = dataset.workspace.decisions;
        state.proposals = dataset.workspace.proposals;
        state.calendar_events = dataset.calendar_events;
        state.contacts = dataset.contacts;
        state.recent_recipients = dataset.recent_recipients;
        state.saved_views = dataset.saved_views;
        if let Some(seconds) = state.compose_prefs.undo_send_seconds {
            state.undo_send_delay_secs = u64::from(seconds);
        }
        state
    }

    fn new_shell(fixed_now_ms: Option<i64>, demo_mode: bool) -> Self {
        let now = fixed_now_ms.unwrap_or_else(real_now_ms);
        let (selected_calendar_day, calendar_month_year) = calendar_day(now);
        Self {
            search_edit: TextEdit::new(""),
            command_palette_edit: TextEdit::new(""),
            settings_filter_edit: TextEdit::new(""),
            contacts_search_edit: TextEdit::new(""),
            compose: None,
            connect_form: ConnectAccountForm::default(),
            teach_form: None,
            quick_track_edit: TextEdit::new(""),
            privacy_hidden_edit: TextEdit::new(""),
            privacy_visible_edit: TextEdit::new(""),
            signature_edit: TextEdit::new(""),
            template_name_edit: TextEdit::new(""),
            template_body_edit: TextEdit::new(""),
            accounts: Vec::new(),
            messages: Vec::new(),
            drafts: Vec::new(),
            outbox: Vec::new(),
            rules: Vec::new(),
            commitments: Vec::new(),
            projects: Vec::new(),
            decisions: Vec::new(),
            calendar_events: Vec::new(),
            contacts: Vec::new(),
            recent_recipients: Vec::new(),
            proposals: Vec::new(),
            saved_views: Vec::new(),
            mcp: McpSettings {
                enabled: false,
                allow_sending: false,
                token: None,
                endpoint: None,
            },
            compose_prefs: ComposePreferences::default(),
            privacy_words: PrivacyWords::default(),
            theme: ThemeConfig::default(),
            sidebar_open: true,
            route: NavRoute::Mail(MailView::Inbox),
            inbox_tab: InboxTab::Primary,
            account_filter: None,
            read_filter: ReadFilter::All,
            mail_sort: MailSort::Newest,
            cursor_mail_id: None,
            open_mail_id: None,
            selected_mail_ids: BTreeSet::new(),
            expanded_thread_ids: BTreeSet::new(),
            expanded_quote_ids: BTreeSet::new(),
            privacy_mode: false,
            remote_images_default: true,
            privacy_session_show_images: false,
            single_click_open: false,
            keyboard_shortcuts_enabled: true,
            undo_send_delay_secs: 10,
            reader_toolbar_mode: ReaderToolbarMode::CompactOneRow,
            dialog: None,
            today_filter: TodayFilter::Open,
            selected_commitment_id: None,
            selected_project_id: None,
            selected_calendar_day,
            calendar_month_year,
            toasts: Vec::new(),
            syncing: false,
            last_sync: None,
            status_note: None,
            demo_mode,
            pending_commands: Vec::new(),
            image_cache: None,
            remote_images: BTreeMap::new(),
            fixed_now_ms,
            next_id: 1,
        }
    }

    fn set_calendar_day_from_now(&mut self, now: i64) {
        let (day, month) = calendar_day(now);
        self.selected_calendar_day = day;
        self.calendar_month_year = month;
    }

    pub fn now_ms(&self) -> i64 {
        self.fixed_now_ms.unwrap_or_else(real_now_ms)
    }

    pub fn effective_show_images(&self) -> bool {
        if self.privacy_mode {
            self.privacy_session_show_images
        } else {
            self.remote_images_default
        }
    }

    pub fn toggle_privacy_mode(&mut self) {
        self.privacy_mode = !self.privacy_mode;
        self.privacy_session_show_images = false;
    }

    pub fn toggle_remote_images(&mut self) {
        if self.privacy_mode {
            self.privacy_session_show_images = !self.privacy_session_show_images;
        } else {
            self.remote_images_default = !self.remote_images_default;
        }
        if self.effective_show_images() {
            self.request_open_remote_images();
        }
    }

    pub fn install_image_cache(&mut self, waker: rune::Waker) {
        self.image_cache = Some(Arc::new(ImageCache::new(waker)));
    }

    pub fn receive_remote_image(&mut self, src: &str, result: Result<Arc<[u8]>, String>) {
        let ready = result.ok().and_then(|bytes| {
            self.image_cache
                .as_ref()
                .map(|cache| cache.load_scaled(bytes, 620.0, 2.0))
        });
        self.remote_images.insert(
            src.to_string(),
            ready.map_or(RemoteImageLoad::Failed, RemoteImageLoad::Ready),
        );
    }

    pub fn remote_image(&self, src: &str) -> Option<&Image> {
        match self.remote_images.get(src) {
            Some(RemoteImageLoad::Ready(image)) => Some(image),
            _ => None,
        }
    }

    pub fn remote_image_loading(&self, src: &str) -> bool {
        matches!(self.remote_images.get(src), Some(RemoteImageLoad::Loading))
    }

    pub fn remote_image_failed(&self, src: &str) -> bool {
        matches!(self.remote_images.get(src), Some(RemoteImageLoad::Failed))
    }

    pub fn request_open_remote_images(&mut self) {
        if !self.effective_show_images() {
            return;
        }
        let Some(open_id) = self.open_mail_id.clone() else {
            return;
        };
        let candidates = {
            let conversation = self.conversation_for(&open_id);
            let mut candidates = Vec::new();
            for mail in &conversation {
                let mut remote = BTreeSet::new();
                let mut embedded = BTreeSet::new();
                if let Some(html) = mail.html.as_ref().and_then(|html| html.as_deref())
                    && let Some(nodes) = parse_mail_content(html, false)
                {
                    collect_remote_image_nodes(&nodes, &mut remote);
                    collect_embedded_image_nodes(
                        &nodes,
                        mail.attachments.as_deref().unwrap_or(&[]),
                        &mut embedded,
                    );
                }
                for image in mail.images.as_deref().unwrap_or(&[]) {
                    if let Some(src) = image_source(&image.src) {
                        remote.insert(src);
                    }
                }
                for src in remote {
                    let private = self.privacy_mode && self.display_text(&src, Some(mail)) != src;
                    candidates.push((mail.id.clone(), src, private, None));
                }
                for attachment_id in embedded {
                    let key = embedded_image_key(&attachment_id);
                    let private = self.privacy_mode && self.display_text(&key, Some(mail)) != key;
                    candidates.push((mail.id.clone(), key, private, Some(attachment_id)));
                }
            }
            candidates
        };
        let mut requests = Vec::new();
        for (mail_id, key, private, embedded_id) in candidates {
            if private || self.remote_images.contains_key(&key) {
                continue;
            }
            self.remote_images
                .insert(key.clone(), RemoteImageLoad::Loading);
            requests.push(if let Some(attachment_id) = embedded_id {
                BackendCommand::LoadEmbeddedImage {
                    mail_id,
                    attachment_id,
                    key,
                }
            } else {
                BackendCommand::LoadRemoteImage { mail_id, src: key }
            });
        }
        self.pending_commands.extend(requests);
    }

    pub fn private_names_for(&self, mail: Option<&Mail>) -> Vec<String> {
        let accounts: Vec<PrivacyAccount<'_>> = self
            .accounts
            .iter()
            .map(|account| PrivacyAccount {
                email: account.email.as_str(),
                name: account.name.as_deref(),
            })
            .collect();
        let inputs: Vec<MailPrivacyInput> = self.messages.iter().map(mail_privacy_input).collect();
        let owner_names =
            learned_owner_names(&accounts, &inputs, emc2_core::LEARNED_OWNER_NAMES_MAX, 2);
        let inherited = apply_privacy_words(&owner_names, Some(&self.privacy_words));
        if let Some(mail) = mail {
            scoped_message_names(
                &inherited,
                &accounts,
                &[mail_privacy_input(mail)],
                &self.privacy_words.visible,
            )
        } else {
            let all_names = collect_mail_private_names(&accounts, &inputs);
            apply_privacy_words(&all_names, Some(&self.privacy_words))
        }
    }

    pub fn display_text(&self, text: &str, mail: Option<&Mail>) -> String {
        if self.privacy_mode {
            redact_private_text(text, &self.private_names_for(mail))
        } else {
            text.to_string()
        }
    }

    pub fn visible_messages(&self) -> (Vec<&Mail>, bool) {
        let NavRoute::Mail(view) = self.route else {
            return (Vec::new(), false);
        };
        let now = self.now_ms();
        let mut result: Vec<&Mail> = self
            .messages
            .iter()
            .filter(|mail| self.mail_in_view(mail, view, now))
            .filter(|mail| {
                self.account_filter
                    .as_ref()
                    .is_none_or(|account| *account == mail.account_id)
            })
            .filter(|mail| match self.read_filter {
                ReadFilter::All => true,
                ReadFilter::Unread => mail.unread,
            })
            .collect();

        let query = self.search_edit.text.trim();
        let mut typo_fallback = false;
        if !query.is_empty() {
            let exact = compile_mail_search(query, &self.accounts, false);
            let exact_matches: Vec<&Mail> = result
                .iter()
                .copied()
                .filter(|mail| exact.matches(mail))
                .collect();
            if exact_matches.is_empty() && exact.typo_eligible() {
                let fuzzy = compile_mail_search(query, &self.accounts, true);
                result.retain(|mail| fuzzy.matches(mail));
                typo_fallback = true;
            } else {
                result = exact_matches;
            }
        }

        match self.mail_sort {
            MailSort::Newest => result.sort_by(|left, right| {
                right
                    .date
                    .cmp(&left.date)
                    .then_with(|| left.id.cmp(&right.id))
            }),
            MailSort::Oldest => result.sort_by(|left, right| {
                left.date
                    .cmp(&right.date)
                    .then_with(|| left.id.cmp(&right.id))
            }),
            MailSort::Relevance => result.sort_by(|left, right| {
                right
                    .relevance
                    .cmp(&left.relevance)
                    .then_with(|| right.date.cmp(&left.date))
                    .then_with(|| left.id.cmp(&right.id))
            }),
        }
        (result, typo_fallback)
    }

    pub fn inbox_tab_unread_count(&self, tab: InboxTab) -> usize {
        let now = self.now_ms();
        self.messages
            .iter()
            .filter(|mail| self.mail_in_view(mail, MailView::Inbox, now))
            .filter(|mail| mail.unread && inbox_tab(*mail, &self.rules) == tab)
            .filter(|mail| {
                self.account_filter
                    .as_ref()
                    .is_none_or(|account| *account == mail.account_id)
            })
            .count()
    }

    pub fn mail_view_count(&self, view: MailView) -> usize {
        let account_matches = |account_id: &str| {
            self.account_filter
                .as_ref()
                .is_none_or(|account| *account == account_id)
        };
        match view {
            MailView::Drafts => self
                .drafts
                .iter()
                .filter(|draft| account_matches(&draft.account_id))
                .count(),
            MailView::Scheduled => self
                .outbox
                .iter()
                .filter(|entry| {
                    account_matches(&entry.account_id)
                        && entry.state == OutboxState::Pending
                        && entry.scheduled_for.is_some()
                })
                .count(),
            _ => {
                let now = self.now_ms();
                self.messages
                    .iter()
                    .filter(|mail| self.mail_in_view(mail, view, now))
                    .filter(|mail| account_matches(&mail.account_id))
                    .count()
            }
        }
    }

    pub fn account_unread_count(&self, account_id: &str) -> usize {
        let now = self.now_ms();
        self.messages
            .iter()
            .filter(|mail| mail.account_id == account_id)
            .filter(|mail| self.mail_in_view(mail, MailView::Inbox, now))
            .filter(|mail| mail.unread)
            .count()
    }

    pub fn conversation_for(&self, mail_id: &str) -> Vec<&Mail> {
        let Some(target) = self.messages.iter().find(|mail| mail.id == mail_id) else {
            return Vec::new();
        };
        let key = conversation_key(target);
        let mut conversation: Vec<&Mail> = self
            .messages
            .iter()
            .filter(|mail| mail.account_id == target.account_id && conversation_key(mail) == key)
            .collect();
        conversation.sort_by(|left, right| {
            left.date
                .cmp(&right.date)
                .then_with(|| left.id.cmp(&right.id))
        });
        conversation
    }

    pub fn archive_mail(&mut self, id: &str) {
        let mut was_archived = false;
        let mut changed = false;
        if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == id) {
            was_archived = mail.archived;
            if !mail.archived {
                mail.archived = true;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        self.selected_mail_ids.remove(id);
        self.save_mail_command(id);
        self.push_toast(
            "Message archived",
            ToastKind::Success,
            Some(UndoAction::Archive {
                mail_id: id.to_string(),
                was_archived,
            }),
        );
    }

    pub fn mark_handled(&mut self, id: &str) {
        let now = self.now_ms();
        let mut previous = None;
        let mut changed = false;
        if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == id)
            && mail.handled.is_none()
        {
            previous = mail.handled.clone();
            mail.handled = Some(MailHandled {
                at: now,
                by: MailHandledBy::You,
                agent_id: None,
                agent_name: None,
                reason: Some("Marked handled locally".into()),
            });
            changed = true;
        }
        if !changed {
            return;
        }
        self.selected_mail_ids.remove(id);
        self.save_mail_command(id);
        self.push_toast(
            "Message marked handled",
            ToastKind::Success,
            Some(UndoAction::Handled {
                mail_id: id.to_string(),
                previous,
            }),
        );
    }

    pub fn toggle_unread(&mut self, id: &str) {
        let mut changed = false;
        if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == id) {
            mail.unread = !mail.unread;
            changed = true;
        }
        if changed {
            self.save_mail_command(id);
        }
    }

    pub fn toggle_pin(&mut self, id: &str) {
        let mut changed = false;
        if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == id) {
            mail.pinned = Some(!mail.pinned.unwrap_or(false));
            changed = true;
        }
        if changed {
            self.save_mail_command(id);
        }
    }

    pub fn snooze_mail(&mut self, id: &str, until_ms: i64) {
        let mut previous = None;
        let mut changed = false;
        if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == id) {
            previous = mail.snoozed_until;
            mail.snoozed_until = Some(until_ms);
            changed = true;
        }
        if !changed {
            return;
        }
        self.selected_mail_ids.remove(id);
        self.save_mail_command(id);
        self.push_toast(
            "Message snoozed",
            ToastKind::Success,
            Some(UndoAction::Snooze {
                mail_id: id.to_string(),
                previous,
            }),
        );
    }

    pub fn move_to_trash(&mut self, id: &str) {
        let mut changed = false;
        if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == id)
            && !is_trash(mail)
        {
            match &mut mail.mailbox {
                Some(mailbox) => mailbox.path = "Trash".into(),
                None => {
                    mail.mailbox = Some(MailMailbox {
                        path: "Trash".into(),
                        uid_validity: String::new(),
                        uid: 0,
                    });
                }
            }
            mail.archived = true;
            changed = true;
        }
        if changed {
            self.selected_mail_ids.remove(id);
            self.save_mail_command(id);
        }
    }

    pub fn bulk_archive(&mut self) {
        let ids: Vec<String> = self.selected_mail_ids.iter().cloned().collect();
        for id in &ids {
            let mut changed = false;
            if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == *id)
                && !mail.archived
            {
                mail.archived = true;
                changed = true;
            }
            if changed {
                self.save_mail_command(id);
            }
        }
        self.selected_mail_ids.clear();
    }

    pub fn bulk_mark_handled(&mut self) {
        let ids: Vec<String> = self.selected_mail_ids.iter().cloned().collect();
        let now = self.now_ms();
        for id in &ids {
            let mut changed = false;
            if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == *id)
                && mail.handled.is_none()
            {
                mail.handled = Some(MailHandled {
                    at: now,
                    by: MailHandledBy::You,
                    agent_id: None,
                    agent_name: None,
                    reason: Some("Marked handled locally".into()),
                });
                changed = true;
            }
            if changed {
                self.save_mail_command(id);
            }
        }
        self.selected_mail_ids.clear();
    }

    pub fn bulk_mark_read(&mut self, unread: bool) {
        let ids: Vec<String> = self.selected_mail_ids.iter().cloned().collect();
        for id in &ids {
            let mut changed = false;
            if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == *id)
                && mail.unread != unread
            {
                mail.unread = unread;
                changed = true;
            }
            if changed {
                self.save_mail_command(id);
            }
        }
        self.selected_mail_ids.clear();
    }

    pub fn bulk_toggle_pin(&mut self) {
        let ids: Vec<String> = self.selected_mail_ids.iter().cloned().collect();
        let all_pinned = ids.iter().all(|id| {
            self.messages
                .iter()
                .find(|mail| mail.id == *id)
                .is_some_and(|mail| mail.pinned.unwrap_or(false))
        });
        for id in &ids {
            let mut changed = false;
            if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == *id) {
                mail.pinned = Some(!all_pinned);
                changed = true;
            }
            if changed {
                self.save_mail_command(id);
            }
        }
    }

    pub fn toggle_select_all(&mut self) {
        let ids: Vec<String> = self
            .visible_messages()
            .0
            .into_iter()
            .take(200)
            .map(|mail| mail.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        if ids.iter().all(|id| self.selected_mail_ids.contains(id)) {
            for id in ids {
                self.selected_mail_ids.remove(&id);
            }
        } else {
            self.selected_mail_ids.extend(ids);
        }
    }

    pub fn open_mail(&mut self, id: &str) {
        let conversation = self.conversation_for(id);
        if conversation.is_empty() {
            return;
        }
        let conversation_ids: BTreeSet<String> =
            conversation.iter().map(|mail| mail.id.clone()).collect();
        let latest_id = conversation
            .last()
            .map(|mail| mail.id.clone())
            .unwrap_or_else(|| id.to_string());
        let mut marked_read = false;
        if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == id)
            && mail.unread
        {
            mail.unread = false;
            marked_read = true;
        }
        if marked_read {
            self.save_mail_command(id);
        }
        self.open_mail_id = Some(id.to_string());
        self.cursor_mail_id = Some(id.to_string());
        self.expanded_thread_ids
            .retain(|expanded| !conversation_ids.contains(expanded));
        self.expanded_thread_ids.insert(latest_id);
        self.request_open_remote_images();
    }

    pub fn close_reader(&mut self) {
        self.open_mail_id = None;
    }

    pub fn select_next_mail(&mut self) {
        let ids: Vec<String> = self
            .visible_messages()
            .0
            .into_iter()
            .map(|mail| mail.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        let next = self
            .cursor_mail_id
            .as_ref()
            .and_then(|cursor| ids.iter().position(|id| id == cursor))
            .map_or(ids[0].clone(), |index| {
                ids[(index + 1).min(ids.len() - 1)].clone()
            });
        self.cursor_mail_id = Some(next);
    }

    pub fn select_prev_mail(&mut self) {
        let ids: Vec<String> = self
            .visible_messages()
            .0
            .into_iter()
            .map(|mail| mail.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        let previous = self
            .cursor_mail_id
            .as_ref()
            .and_then(|cursor| ids.iter().position(|id| id == cursor))
            .map_or(ids[0].clone(), |index| ids[index.saturating_sub(1)].clone());
        self.cursor_mail_id = Some(previous);
    }

    pub fn undo_toast(&mut self, toast_id: u64) {
        let Some(index) = self.toasts.iter().position(|toast| toast.id == toast_id) else {
            return;
        };
        let toast = self.toasts.remove(index);
        let Some(action) = toast.undo_action else {
            return;
        };
        match action {
            UndoAction::Archive {
                mail_id,
                was_archived,
            } => {
                let mut changed = false;
                if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == mail_id) {
                    mail.archived = was_archived;
                    changed = true;
                }
                if changed {
                    self.save_mail_command(&mail_id);
                }
            }
            UndoAction::Handled { mail_id, previous } => {
                let mut changed = false;
                if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == mail_id) {
                    mail.handled = previous;
                    changed = true;
                }
                if changed {
                    self.save_mail_command(&mail_id);
                }
            }
            UndoAction::Snooze { mail_id, previous } => {
                let mut changed = false;
                if let Some(mail) = self.messages.iter_mut().find(|mail| mail.id == mail_id) {
                    mail.snoozed_until = previous;
                    changed = true;
                }
                if changed {
                    self.save_mail_command(&mail_id);
                }
            }
            UndoAction::UndoSend { outbox_id, draft } => {
                let draft = draft.as_ref().clone();
                self.outbox.retain(|entry| entry.id != outbox_id);
                self.pending_commands
                    .push(BackendCommand::CancelOutbox(outbox_id));
                if let Some(existing) = self
                    .drafts
                    .iter_mut()
                    .find(|existing| existing.id == draft.id)
                {
                    *existing = draft.clone();
                } else {
                    self.drafts.push(draft.clone());
                }
                self.pending_commands
                    .push(BackendCommand::SaveDraft(draft.clone()));
                self.compose = Some(ComposeState::from_draft(&draft));
            }
        }
    }

    pub fn open_new_compose(&mut self) {
        if self.compose.is_some() {
            self.save_current_draft();
        }
        let account_id = self
            .account_filter
            .clone()
            .filter(|account| self.accounts.iter().any(|item| item.id == *account))
            .or_else(|| self.accounts.first().map(|account| account.id.clone()))
            .unwrap_or_default();
        self.compose = Some(ComposeState::new(account_id, ComposeMode::New));
    }

    pub fn open_reply(&mut self, mail_id: &str, reply_all: bool, inline: bool) {
        let Some(mail) = self
            .messages
            .iter()
            .find(|mail| mail.id == mail_id)
            .cloned()
        else {
            return;
        };
        if self.compose.is_some() {
            self.save_current_draft();
        }
        let mode = if reply_all {
            ComposeMode::ReplyAll
        } else {
            ComposeMode::Reply
        };
        let mut compose = ComposeState::new(mail.account_id.clone(), mode);
        compose.in_reply_to = mail.message_id.clone().or_else(|| Some(mail.id.clone()));
        compose.thread_id = mail.thread_id.clone();
        let first_recipient = mail
            .reply_to
            .clone()
            .unwrap_or_else(|| mail.address.clone());
        let recipients = if reply_all {
            reply_all_recipients(&mail, &first_recipient)
        } else {
            first_recipient
        };
        compose.to.replace_text(recipients);
        compose.subject.replace_text(reply_subject(&mail.subject));
        compose.body.replace_text(quoted_body(&mail));
        compose.inline_under_mail_id = inline.then_some(mail.id.clone());
        self.compose = Some(compose);
    }

    pub fn open_forward(&mut self, mail_id: &str) {
        let Some(mail) = self
            .messages
            .iter()
            .find(|mail| mail.id == mail_id)
            .cloned()
        else {
            return;
        };
        if self.compose.is_some() {
            self.save_current_draft();
        }
        let mut compose = ComposeState::new(mail.account_id.clone(), ComposeMode::Forward);
        compose.subject.replace_text(forward_subject(&mail.subject));
        compose.body.replace_text(forwarded_body(&mail));
        self.compose = Some(compose);
    }

    pub fn save_current_draft(&mut self) {
        let Some(compose) = self.compose.clone() else {
            return;
        };
        if compose.to.text.trim().is_empty()
            && compose.cc.text.trim().is_empty()
            && compose.bcc.text.trim().is_empty()
            && compose.subject.text.trim().is_empty()
            && compose.body.text.trim().is_empty()
        {
            return;
        }
        let existing = compose
            .draft_id
            .as_deref()
            .and_then(|id| self.drafts.iter().find(|draft| draft.id == id))
            .cloned();
        let id = compose
            .draft_id
            .clone()
            .unwrap_or_else(|| self.next_local_id("draft"));
        let now = self.now_ms();
        let draft = Draft {
            calendar_context: existing
                .as_ref()
                .and_then(|draft| draft.calendar_context.clone()),
            id: id.clone(),
            account_id: compose.account_id.clone(),
            revision: existing
                .as_ref()
                .map_or(1, |draft| draft.revision.saturating_add(1)),
            updated_at: now,
            send_unknown: existing.as_ref().is_some_and(|draft| draft.send_unknown),
            html: existing.as_ref().and_then(|draft| draft.html.clone()),
            invitation: existing.as_ref().and_then(|draft| draft.invitation.clone()),
            cc: non_empty_addresses(&compose.cc.text),
            bcc: non_empty_addresses(&compose.bcc.text),
            attachments: existing
                .as_ref()
                .and_then(|draft| draft.attachments.clone()),
            to: split_addresses(&compose.to.text),
            subject: compose.subject.text.clone(),
            body: compose.body.text.clone(),
            in_reply_to: compose.in_reply_to.clone(),
            thread_id: compose.thread_id.clone(),
            references: existing.as_ref().and_then(|draft| draft.references.clone()),
        };
        if let Some(stored) = self.drafts.iter_mut().find(|stored| stored.id == draft.id) {
            *stored = draft.clone();
        } else {
            self.drafts.push(draft.clone());
        }
        self.pending_commands.push(BackendCommand::SaveDraft(draft));
        if let Some(current) = &mut self.compose {
            current.draft_id = Some(id);
            current.save_status = "Saved".into();
        }
    }

    pub fn send_current_compose(&mut self, scheduled_for: Option<i64>) {
        self.save_current_draft();
        let Some(compose) = self.compose.clone() else {
            return;
        };
        let Some(draft_id) = compose.draft_id.clone() else {
            return;
        };
        let Some(draft) = self
            .drafts
            .iter()
            .find(|draft| draft.id == draft_id)
            .cloned()
        else {
            return;
        };
        let now = self.now_ms();
        let due_at =
            scheduled_for.unwrap_or_else(|| now + self.undo_send_delay_secs as i64 * 1_000);
        let outbox_id = self.next_local_id("outbox");
        let status = OutboxStatus {
            id: outbox_id.clone(),
            account_id: draft.account_id.clone(),
            source_draft_id: draft.id.clone(),
            source_revision: draft.revision,
            state: OutboxState::Pending,
            created_at: now,
            updated_at: now,
            due_at,
            scheduled_for,
            review: false,
            warning: None,
        };
        self.outbox.push(status);
        self.drafts.retain(|stored| stored.id != draft.id);
        self.compose = None;
        self.pending_commands.push(BackendCommand::SendMail {
            outbox_id: outbox_id.clone(),
            account_id: draft.account_id.clone(),
            content: draft.content(),
            due_at,
        });
        self.push_toast(
            "Send scheduled",
            ToastKind::Info,
            Some(UndoAction::UndoSend {
                outbox_id,
                draft: Box::new(draft),
            }),
        );
    }

    pub fn apply_template(&mut self, template_id: &str) {
        let Some(template) = self
            .compose_prefs
            .templates
            .iter()
            .find(|template| template.id == template_id)
            .cloned()
        else {
            return;
        };
        let Some(compose) = &mut self.compose else {
            return;
        };
        if compose.subject.text.trim().is_empty() && !template.subject.trim().is_empty() {
            compose.subject.replace_text(template.subject.clone());
        }
        let mut body = compose.body.text.clone();
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(&template.body);
        compose.body.replace_text(body);
    }

    pub fn open_teach_dialog(&mut self, mail_id: &str) {
        let Some(mail) = self
            .messages
            .iter()
            .find(|mail| mail.id == mail_id)
            .cloned()
        else {
            return;
        };
        let target_tab = inbox_tab(&mail, &self.rules);
        self.teach_form = Some(TeachForm {
            mail_id: mail.id.clone(),
            sender: mail.address.clone(),
            subject: mail.subject.clone(),
            target_tab,
            category: mail.category,
            relevance: mail.relevance,
            instruction: TextEdit::new(""),
            account_scoped: false,
        });
        self.dialog = Some(DialogKind::Teach);
    }

    pub fn commit_teach_rule(&mut self) {
        let Some(form) = self.teach_form.clone() else {
            return;
        };
        let now = self.now_ms();
        let mut rule = Rule::user(
            self.next_local_id("rule"),
            form.sender,
            if form.instruction.text.trim().is_empty() {
                format!("Sort like {}", form.subject)
            } else {
                form.instruction.text.trim().to_string()
            },
            form.category,
            form.relevance,
        );
        rule.created_at = Some(now);
        rule.tab = Some(form.target_tab);
        rule.account_id = form
            .account_scoped
            .then(|| self.messages.iter().find(|mail| mail.id == form.mail_id))
            .flatten()
            .map(|mail| mail.account_id.clone());
        self.rules.push(rule.clone());
        self.pending_commands.push(BackendCommand::SaveRule(rule));
        self.teach_form = None;
        if self.dialog == Some(DialogKind::Teach) {
            self.dialog = None;
        }
    }

    pub fn complete_commitment(&mut self, id: &str) {
        self.change_commitment_status(id, CommitmentStatus::Done, "Completed by user");
    }

    pub fn reopen_commitment(&mut self, id: &str) {
        self.change_commitment_status(id, CommitmentStatus::NeedsWork, "Reopened by user");
    }

    pub fn quick_add_commitment(&mut self) {
        let text = self.quick_track_edit.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let now = self.now_ms();
        let id = self.next_local_id("commitment");
        let commitment = Commitment {
            id,
            account_id: self
                .accounts
                .first()
                .map(|account| account.id.clone())
                .unwrap_or_default(),
            source_mail_id: String::new(),
            text: text.clone(),
            reason: "Tracked manually".into(),
            status: CommitmentStatus::NeedsWork,
            due_at: None,
            due_date: None,
            follow_up_at: None,
            evidence_mail_ids: Vec::new(),
            project_id: self.selected_project_id.clone(),
            revision: 1,
            updated_at: now,
            history: vec![CommitmentChange {
                at: now,
                status: CommitmentStatus::NeedsWork,
                due_at: None,
                due_date: None,
                follow_up_at: None,
                reason: "Tracked manually".into(),
                text,
                evidence_mail_ids: Vec::new(),
            }],
            source_unavailable: None,
        };
        self.commitments.push(commitment.clone());
        self.pending_commands
            .push(BackendCommand::SaveCommitment(commitment));
        self.quick_track_edit.replace_text("");
    }

    pub fn approve_proposal(&mut self, id: &str) {
        if let Some(proposal) = self.proposals.iter_mut().find(|proposal| proposal.id == id)
            && proposal.status == AgentProposalStatus::Pending
        {
            proposal.status = AgentProposalStatus::Executing;
            self.pending_commands
                .push(BackendCommand::ApproveProposal(id.to_string()));
        }
    }

    pub fn reject_proposal(&mut self, id: &str) {
        let now = self.now_ms();
        if let Some(proposal) = self.proposals.iter_mut().find(|proposal| proposal.id == id)
            && matches!(
                proposal.status,
                AgentProposalStatus::Pending | AgentProposalStatus::Executing
            )
        {
            proposal.status = AgentProposalStatus::Rejected;
            proposal.receipt = Some(emc2_core::AgentProposalReceipt {
                at: now,
                message: "Rejected by user".into(),
                draft_id: None,
            });
            self.pending_commands
                .push(BackendCommand::RejectProposal(id.to_string()));
        }
    }

    pub fn apply_saved_view(&mut self, view_id: &str) {
        let Some(view) = self
            .saved_views
            .iter()
            .find(|view| view.id == view_id)
            .cloned()
        else {
            return;
        };
        let account_filter = view.definition.account_filter.trim();
        if !account_filter.is_empty()
            && !self
                .accounts
                .iter()
                .any(|account| account.id == account_filter || account.email == account_filter)
        {
            return;
        }
        let mail_view = match view.definition.view {
            SavedViewKind::Inbox => MailView::Inbox,
            SavedViewKind::Snoozed => MailView::Snoozed,
            SavedViewKind::Handled => MailView::Handled,
            SavedViewKind::Archive => MailView::Archive,
            SavedViewKind::Sent => MailView::Sent,
            SavedViewKind::All => MailView::AllCached,
            SavedViewKind::Drafts => MailView::Drafts,
        };
        self.route = NavRoute::Mail(mail_view);
        self.inbox_tab = view.definition.tab;
        self.search_edit.replace_text(view.definition.query.clone());
        self.account_filter = (!account_filter.is_empty()).then(|| account_filter.to_string());
        self.read_filter = view.definition.read_filter;
        self.mail_sort = match view.definition.sort {
            SavedViewSort::Newest => MailSort::Newest,
            SavedViewSort::Oldest => MailSort::Oldest,
            SavedViewSort::Relevance => MailSort::Relevance,
        };
        self.close_reader();
        self.selected_mail_ids.clear();
    }

    pub fn handle_key_shortcut(&mut self, key: Key, mods: Mods) -> bool {
        if !self.keyboard_shortcuts_enabled {
            return false;
        }
        let command_character = match &key {
            Key::Command(character) => Some(character.to_ascii_lowercase()),
            _ => None,
        };
        let text_character = match &key {
            Key::Text(text) if text.chars().count() == 1 => text
                .chars()
                .next()
                .map(|character| character.to_ascii_lowercase()),
            _ => None,
        };

        if command_character == Some('k')
            || (shortcut_modifier(mods) && text_character == Some('k'))
        {
            self.dialog = Some(DialogKind::CommandPalette);
            self.command_palette_edit.focused = true;
            return true;
        }

        if key == Key::Escape {
            if self.dialog.take().is_some() {
                self.command_palette_edit.focused = false;
                return true;
            }
            if self.compose.is_some() {
                self.save_current_draft();
                self.compose = None;
                return true;
            }
            if self.open_mail_id.take().is_some() {
                return true;
            }
            if !self.selected_mail_ids.is_empty() {
                self.selected_mail_ids.clear();
                return true;
            }
            return false;
        }

        if self.dialog.is_some() || self.any_text_input_focused() {
            return false;
        }

        if command_character == Some('z')
            || (shortcut_modifier(mods) && text_character == Some('z'))
        {
            let undo_send = self
                .toasts
                .iter()
                .rev()
                .find(|toast| matches!(&toast.undo_action, Some(UndoAction::UndoSend { .. })));
            if let Some(toast_id) = undo_send.map(|toast| toast.id) {
                self.undo_toast(toast_id);
                return true;
            }
            return false;
        }

        if key == Key::Down || text_character == Some('j') {
            self.select_next_mail();
            return true;
        }
        if key == Key::Up || text_character == Some('k') {
            self.select_prev_mail();
            return true;
        }
        if key == Key::Enter {
            if let Some(id) = self.cursor_mail_id.clone() {
                self.open_mail(&id);
                return true;
            }
            return false;
        }
        if text_character == Some('c') {
            self.open_new_compose();
            return true;
        }
        if text_character == Some('e') {
            if let Some(id) = self.action_mail_id() {
                self.archive_mail(&id);
                return true;
            }
            return false;
        }
        if text_character == Some('r') {
            if let Some(id) = self.action_mail_id() {
                self.open_reply(&id, false, true);
                return true;
            }
            return false;
        }
        if text_character == Some('s') {
            if let Some(id) = self.action_mail_id() {
                self.dialog = Some(DialogKind::Snooze(id));
                return true;
            }
            return false;
        }
        if matches!(&key, Key::Text(text) if text == "/") {
            self.search_edit.focused = true;
            return true;
        }
        if matches!(&key, Key::Text(text) if text == "?") {
            self.dialog = Some(DialogKind::Shortcuts);
            return true;
        }
        false
    }

    pub fn drain_pending_commands(&mut self) -> Vec<BackendCommand> {
        std::mem::take(&mut self.pending_commands)
    }

    fn action_mail_id(&self) -> Option<String> {
        self.open_mail_id
            .clone()
            .or_else(|| self.cursor_mail_id.clone())
    }

    fn any_text_input_focused(&self) -> bool {
        self.search_edit.focused
            || self.command_palette_edit.focused
            || self.settings_filter_edit.focused
            || self.contacts_search_edit.focused
            || self.quick_track_edit.focused
            || self.privacy_hidden_edit.focused
            || self.privacy_visible_edit.focused
            || self.signature_edit.focused
            || self.template_name_edit.focused
            || self.template_body_edit.focused
            || self.connect_form.email.focused
            || self.connect_form.name.focused
            || self.connect_form.password.focused
            || self.connect_form.imap_host.focused
            || self.connect_form.imap_port.focused
            || self.connect_form.smtp_host.focused
            || self.connect_form.smtp_port.focused
            || self
                .teach_form
                .as_ref()
                .is_some_and(|form| form.instruction.focused)
            || self.compose.as_ref().is_some_and(|compose| {
                compose.to.focused
                    || compose.cc.focused
                    || compose.bcc.focused
                    || compose.subject.focused
                    || compose.body.focused
            })
    }

    fn mail_in_view(&self, mail: &Mail, view: MailView, now: i64) -> bool {
        let trashed = is_trash(mail);
        let actively_snoozed = mail.snoozed_until.is_some_and(|until| until > now);
        match view {
            MailView::Inbox => {
                !trashed
                    && !mail.archived
                    && !actively_snoozed
                    && mail.handled.is_none()
                    && mail.direction != Some(MailDirection::Sent)
            }
            MailView::Sent => !trashed && mail.direction == Some(MailDirection::Sent),
            MailView::Drafts | MailView::Scheduled => false,
            MailView::Snoozed => !trashed && actively_snoozed,
            MailView::Handled => !trashed && mail.handled.is_some() && !mail.archived,
            MailView::Archive => !trashed && mail.archived,
            MailView::AllCached => true,
            MailView::Trash => trashed,
        }
    }

    fn save_mail_command(&mut self, id: &str) {
        if let Some(mail) = self.messages.iter().find(|mail| mail.id == id).cloned() {
            self.pending_commands.push(BackendCommand::SaveMail(mail));
        }
    }

    fn push_toast(
        &mut self,
        message: impl Into<String>,
        kind: ToastKind,
        undo_action: Option<UndoAction>,
    ) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.toasts.push(AppToast {
            id,
            message: message.into(),
            kind,
            undo_action,
        });
        id
    }

    fn next_local_id(&mut self, prefix: &str) -> String {
        loop {
            let id = format!("local-{prefix}-{}", self.next_id);
            self.next_id = self.next_id.saturating_add(1);
            if !self.local_id_in_use(&id) {
                return id;
            }
        }
    }

    fn local_id_in_use(&self, id: &str) -> bool {
        self.messages.iter().any(|mail| mail.id == id)
            || self.drafts.iter().any(|draft| draft.id == id)
            || self.outbox.iter().any(|entry| entry.id == id)
            || self.rules.iter().any(|rule| rule.id == id)
            || self
                .commitments
                .iter()
                .any(|commitment| commitment.id == id)
            || self.projects.iter().any(|project| project.id == id)
            || self.decisions.iter().any(|decision| decision.id == id)
            || self.calendar_events.iter().any(|event| event.id == id)
            || self.contacts.iter().any(|contact| contact.id == id)
            || self
                .recent_recipients
                .iter()
                .any(|recipient| recipient.id == id)
            || self.proposals.iter().any(|proposal| proposal.id == id)
            || self.saved_views.iter().any(|view| view.id == id)
    }

    fn change_commitment_status(&mut self, id: &str, status: CommitmentStatus, reason: &str) {
        let now = self.now_ms();
        let mut saved = None;
        if let Some(commitment) = self
            .commitments
            .iter_mut()
            .find(|commitment| commitment.id == id)
            && commitment.status != status
        {
            commitment.status = status;
            commitment.revision = commitment.revision.saturating_add(1);
            commitment.updated_at = now;
            commitment.history.push(CommitmentChange {
                at: now,
                status,
                due_at: commitment.due_at,
                due_date: commitment.due_date.clone(),
                follow_up_at: commitment.follow_up_at,
                reason: reason.into(),
                text: commitment.text.clone(),
                evidence_mail_ids: commitment.evidence_mail_ids.clone(),
            });
            saved = Some(commitment.clone());
        }
        if let Some(commitment) = saved {
            self.pending_commands
                .push(BackendCommand::SaveCommitment(commitment));
        }
    }
}

fn shortcut_modifier(mods: Mods) -> bool {
    mods.primary() || (mods.ctrl && !cfg!(target_os = "macos"))
}

fn real_now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn calendar_day(now: i64) -> (String, (i32, u32)) {
    let date = Utc
        .timestamp_millis_opt(now)
        .single()
        .unwrap_or_else(Utc::now)
        .date_naive();
    (
        format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day()),
        (date.year(), date.month()),
    )
}

fn is_trash(mail: &Mail) -> bool {
    mail.mailbox
        .as_ref()
        .is_some_and(|mailbox| mailbox.path.eq_ignore_ascii_case("trash"))
}

fn conversation_key(mail: &Mail) -> String {
    if let Some(thread_id) = mail.thread_id.as_deref().filter(|id| !id.trim().is_empty()) {
        return format!("thread:{}", thread_id.trim());
    }
    format!("subject:{}", normalized_subject(&mail.subject))
}

fn normalized_subject(subject: &str) -> String {
    let mut value = subject
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    loop {
        let stripped = ["re:", "fwd:", "fw:"]
            .iter()
            .find_map(|prefix| value.strip_prefix(prefix));
        let Some(rest) = stripped else {
            break;
        };
        value = rest.trim_start().to_string();
    }
    value
}

fn mail_privacy_input(mail: &Mail) -> MailPrivacyInput {
    MailPrivacyInput {
        sender: mail.sender.clone(),
        address: mail.address.clone(),
        to: mail.to.clone(),
        cc: mail.cc.clone().unwrap_or_default(),
        reply_to: mail.reply_to.clone().unwrap_or_default(),
        direction: mail.direction,
    }
}

fn split_addresses(text: &str) -> Vec<String> {
    text.split([',', ';'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

fn non_empty_addresses(text: &str) -> Option<Vec<String>> {
    let addresses = split_addresses(text);
    (!addresses.is_empty()).then_some(addresses)
}

fn reply_subject(subject: &str) -> String {
    if subject.len() >= 3 && subject[..3].eq_ignore_ascii_case("re:") {
        subject.to_string()
    } else {
        format!("Re: {subject}")
    }
}

fn forward_subject(subject: &str) -> String {
    if subject.len() >= 4 && subject[..4].eq_ignore_ascii_case("fwd:") {
        subject.to_string()
    } else {
        format!("Fwd: {subject}")
    }
}

fn quoted_body(mail: &Mail) -> String {
    let quoted = mail
        .body
        .lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "\n\nOn the original message, {} wrote:\n{quoted}",
        mail.sender
    )
}

fn forwarded_body(mail: &Mail) -> String {
    format!(
        "\n\n---------- Forwarded message ---------\nFrom: {} <{}>\nSubject: {}\n\n{}",
        mail.sender, mail.address, mail.subject, mail.body
    )
}

fn reply_all_recipients(mail: &Mail, first_recipient: &str) -> String {
    let mut recipients = vec![first_recipient.to_string()];
    for value in [mail.to.as_str(), mail.cc.as_deref().unwrap_or("")] {
        for recipient in value.split(',') {
            let recipient = recipient.trim();
            if !recipient.is_empty()
                && !recipient.eq_ignore_ascii_case(&mail.address)
                && !recipients
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(recipient))
            {
                recipients.push(recipient.to_string());
            }
        }
    }
    recipients.join(", ")
}

pub fn embedded_image_key(attachment_id: &str) -> String {
    format!("embedded:{attachment_id}")
}

fn collect_remote_image_nodes(nodes: &[MailContentNode], sources: &mut BTreeSet<String>) {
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
        collect_remote_image_nodes(children, sources);
    }
}

fn collect_embedded_image_nodes(
    nodes: &[MailContentNode],
    attachments: &[emc2_core::MailAttachment],
    embedded: &mut BTreeSet<String>,
) {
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
            && let Some(src) = attributes.get("src")
            && let Some(attachment) = embedded_attachment(src, attachments)
        {
            embedded.insert(attachment.id.clone());
        }
        collect_embedded_image_nodes(children, attachments, embedded);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use emc2_core::{ComposeTemplate, INBOX_TABS};

    fn key_text(value: &str) -> Key {
        Key::Text(value.to_string())
    }

    fn first_visible_id(state: &AppState) -> String {
        state.visible_messages().0[0].id.clone()
    }

    #[test]
    fn demo_loads_synthetic_data_across_all_six_tabs() {
        let state = AppState::demo();
        assert!(state.demo_mode);
        assert_eq!(state.now_ms(), emc2_core::DEMO_NOW);
        assert_eq!(state.accounts.len(), 3);
        assert!(state.messages.len() >= 20);
        for tab in INBOX_TABS {
            assert!(
                state
                    .messages
                    .iter()
                    .any(|mail| inbox_tab(mail, &state.rules) == tab.id),
                "missing {:?}",
                tab.id
            );
        }
        assert!(!state.commitments.is_empty());
        assert!(!state.projects.is_empty());
        assert!(!state.calendar_events.is_empty());
        assert!(!state.contacts.is_empty());
        assert!(!state.proposals.is_empty());
        assert!(!state.saved_views.is_empty());
    }

    #[test]
    fn privacy_and_remote_images_follow_adr_0127_state_machine() {
        let mut state = AppState::demo();
        assert!(!state.privacy_mode);
        assert!(state.remote_images_default);
        assert!(state.effective_show_images());

        state.toggle_remote_images();
        assert!(!state.remote_images_default);
        assert!(!state.effective_show_images());
        state.toggle_remote_images();
        assert!(state.effective_show_images());

        state.toggle_privacy_mode();
        assert!(state.privacy_mode);
        assert!(!state.effective_show_images());
        state.toggle_remote_images();
        assert!(state.privacy_session_show_images);
        assert!(state.effective_show_images());

        state.toggle_privacy_mode();
        assert!(!state.privacy_mode);
        assert!(state.effective_show_images());
        state.toggle_privacy_mode();
        assert!(state.privacy_mode);
        assert!(!state.privacy_session_show_images);
        assert!(!state.effective_show_images());
    }

    #[test]
    fn display_text_redacts_names_only_in_privacy_mode() {
        let mut state = AppState::demo();
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.id == "work-001")
            .cloned();
        let text = "Alex Morgan received a note from Maya Chen";
        assert_eq!(state.display_text(text, mail.as_ref()), text);
        state.toggle_privacy_mode();
        let redacted = state.display_text(text, mail.as_ref());
        assert_ne!(redacted, text);
        assert!(redacted.contains(emc2_core::PRIVACY_MASK));
    }

    #[test]
    fn search_filters_and_uses_one_typo_fallback() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::AllCached);
        state.search_edit.replace_text("atlas");
        let (exact, typo) = state.visible_messages();
        assert!(!exact.is_empty());
        assert!(!typo);
        assert!(
            exact
                .iter()
                .any(|mail| mail.subject.to_lowercase().contains("atlas"))
        );

        state.search_edit.replace_text("atlsa");
        let (fuzzy, typo) = state.visible_messages();
        assert!(typo);
        assert!(
            fuzzy
                .iter()
                .any(|mail| mail.subject.to_lowercase().contains("atlas"))
        );
    }

    #[test]
    fn archive_pushes_save_command_and_undo_restores_message() {
        let mut state = AppState::demo();
        state.inbox_tab = InboxTab::Primary;
        let id = first_visible_id(&state);
        let command_start = state.pending_commands.len();
        state.archive_mail(&id);
        assert!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == id)
                .is_some_and(|mail| mail.archived)
        );
        assert!(
            state.pending_commands[command_start..]
                .iter()
                .any(|command| matches!(command, BackendCommand::SaveMail(mail) if mail.id == id && mail.archived))
        );
        let toast = state
            .toasts
            .last()
            .expect("archive produces an undo toast")
            .clone();
        assert!(matches!(
            toast.undo_action,
            Some(UndoAction::Archive { .. })
        ));
        state.undo_toast(toast.id);
        assert!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == id)
                .is_some_and(|mail| !mail.archived)
        );
    }

    #[test]
    fn mark_handled_leaves_inbox_without_archiving() {
        let mut state = AppState::demo();
        let id = first_visible_id(&state);
        state.mark_handled(&id);
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.id == id)
            .expect("message remains cached");
        assert!(mail.handled.is_some());
        assert!(!mail.archived);
        assert!(
            !state
                .visible_messages()
                .0
                .iter()
                .any(|visible| visible.id == id)
        );
        state.route = NavRoute::Mail(MailView::Handled);
        assert!(
            state
                .visible_messages()
                .0
                .iter()
                .any(|visible| visible.id == id)
        );
    }

    #[test]
    fn compose_send_queues_outbox_and_undo_restores_exact_draft() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("compose opened");
            compose.to.replace_text("maya.chen@example.org");
            compose.subject.replace_text("Exact undo subject");
            compose.body.replace_text("Exact undo body");
        }
        let draft_count = state.drafts.len();
        state.send_current_compose(None);
        assert!(state.compose.is_none());
        assert_eq!(state.drafts.len(), draft_count);
        let outbox = state
            .outbox
            .last()
            .expect("send queues an outbox item")
            .clone();
        assert_eq!(outbox.state, OutboxState::Pending);
        assert_eq!(
            outbox.due_at,
            state.now_ms() + state.undo_send_delay_secs as i64 * 1_000
        );
        assert!(state.pending_commands.iter().any(
            |command| matches!(command, BackendCommand::SendMail { outbox_id, .. } if *outbox_id == outbox.id)
        ));
        let toast = state
            .toasts
            .last()
            .expect("send produces an undo toast")
            .clone();
        state.undo_toast(toast.id);
        assert!(!state.outbox.iter().any(|entry| entry.id == outbox.id));
        let restored = state
            .drafts
            .iter()
            .find(|draft| draft.subject == "Exact undo subject")
            .expect("undo restores exact draft");
        assert_eq!(restored.body, "Exact undo body");
        assert_eq!(restored.to, vec!["maya.chen@example.org"]);
        assert!(state.pending_commands.iter().any(
            |command| matches!(command, BackendCommand::CancelOutbox(id) if *id == outbox.id)
        ));
        assert!(
            state
                .compose
                .as_ref()
                .is_some_and(|compose| compose.body.text == "Exact undo body")
        );
    }

    #[test]
    fn ctrl_z_restores_latest_pending_send_outside_editors() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("compose opened");
            compose.to.replace_text("maya.chen@example.org");
            compose.subject.replace_text("Shortcut undo");
            compose.body.replace_text("Shortcut undo body");
        }
        state.send_current_compose(None);
        assert!(state.compose.is_none());
        let mods = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        assert!(state.handle_key_shortcut(key_text("z"), mods));
        assert!(
            state
                .drafts
                .iter()
                .any(|draft| draft.subject == "Shortcut undo")
        );
        assert!(
            state
                .compose
                .as_ref()
                .is_some_and(|compose| compose.subject.text == "Shortcut undo")
        );
    }

    #[test]
    fn templates_append_without_replacing_draft_text() {
        let mut state = AppState::demo();
        state.compose_prefs.templates.push(ComposeTemplate {
            id: "template-test".into(),
            name: "Test".into(),
            subject: "Template subject".into(),
            body: "template body".into(),
        });
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("compose opened");
            compose.subject.replace_text("Existing subject");
            compose.body.replace_text("existing body");
        }
        state.apply_template("template-test");
        let compose = state.compose.expect("compose remains open");
        assert_eq!(compose.subject.text, "Existing subject");
        assert_eq!(compose.body.text, "existing body\n\ntemplate body");
    }

    #[test]
    fn teach_rule_immediately_reclassifies_matching_sender() {
        let mut state = AppState::demo();
        let mail = state
            .messages
            .iter()
            .find(|mail| {
                inbox_tab(*mail, &state.rules) != InboxTab::Primary
                    && mail.direction != Some(MailDirection::Sent)
            })
            .cloned()
            .expect("demo has non-primary mail");
        state.open_teach_dialog(&mail.id);
        {
            let form = state.teach_form.as_mut().expect("teach form opened");
            form.target_tab = InboxTab::Primary;
            form.category = Category::Important;
            form.relevance = 3;
            form.instruction
                .replace_text("Always keep this sender primary");
        }
        state.commit_teach_rule();
        assert_eq!(inbox_tab(&mail, &state.rules), InboxTab::Primary);
        assert!(
            state
                .rules
                .iter()
                .any(|rule| { rule.sender == mail.address && rule.tab == Some(InboxTab::Primary) })
        );
        assert!(
            state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::SaveRule(_)))
        );
    }

    #[test]
    fn keyboard_navigation_archive_reader_escape_and_command_palette_work() {
        let mut state = AppState::demo();
        assert!(state.handle_key_shortcut(key_text("j"), Mods::default()));
        let first = state.cursor_mail_id.clone().expect("j selects first row");
        assert!(state.handle_key_shortcut(key_text("j"), Mods::default()));
        let second = state.cursor_mail_id.clone().expect("j moves cursor");
        assert_ne!(first, second);
        assert!(state.handle_key_shortcut(key_text("k"), Mods::default()));
        assert_eq!(state.cursor_mail_id.as_deref(), Some(first.as_str()));

        assert!(state.handle_key_shortcut(Key::Enter, Mods::default()));
        assert_eq!(state.open_mail_id.as_deref(), Some(first.as_str()));
        assert!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == first)
                .is_some_and(|mail| !mail.unread)
        );

        assert!(state.handle_key_shortcut(key_text("e"), Mods::default()));
        assert!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == first)
                .is_some_and(|mail| mail.archived)
        );
        assert!(state.handle_key_shortcut(Key::Escape, Mods::default()));
        assert_eq!(state.open_mail_id, None);

        assert!(state.handle_key_shortcut(Key::Command('k'), Mods::default()));
        assert_eq!(state.dialog, Some(DialogKind::CommandPalette));
        assert!(state.handle_key_shortcut(Key::Escape, Mods::default()));
        assert_eq!(state.dialog, None);
    }

    #[test]
    fn slash_focuses_search_and_question_opens_shortcuts() {
        let mut state = AppState::demo();
        assert!(state.handle_key_shortcut(key_text("/"), Mods::default()));
        assert!(state.search_edit.focused);
        state.search_edit.focused = false;
        assert!(state.handle_key_shortcut(key_text("?"), Mods::default()));
        assert_eq!(state.dialog, Some(DialogKind::Shortcuts));
    }
}
