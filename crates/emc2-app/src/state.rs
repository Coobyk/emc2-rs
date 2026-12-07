use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use chrono::{Datelike, TimeZone, Timelike, Utc};
use emc2_core::{
    Account, AgentProposal, AgentProposalStatus, CalendarEvent, CalendarPerson, Category,
    Commitment, CommitmentChange, CommitmentStatus, ComposePreferences, ContactImportFormat,
    ContactImportPreview, Draft, DraftContent, InboxTab, Mail, MailContentNode, MailDirection,
    MailHandled, MailHandledBy, MailMailbox, MailPrivacyInput, McpSettings, OutboxState,
    OutboxStatus, PrivacyAccount, PrivacyWords, Project, ProjectDecision, Provider,
    RecentRecipient, Rule, RuleCondition, SavedContact, SavedView, SavedViewDefinition,
    SavedViewKind, SavedViewSort, SentCoverage, SyntheticDataset, apply_privacy_words,
    blank_event_fields, collect_mail_private_names, compile_mail_search, compose_markup,
    embedded_attachment, event_fields, event_input, image_source, inbox_tab, learned_owner_names,
    meeting_fields, move_event_start, parse_mail_content, redact_private_text,
    scoped_message_names,
};
use rune::{Image, ImageCache, Key, Mods, TextEdit};

use crate::theme::ThemeConfig;

pub use emc2_core::ReadFilter;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorkView {
    #[default]
    Today,
    Calendar,
    Projects,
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
    Branding,
    Connection,
    PhoneAccess,
    Notifications,
    Privacy,
    Interaction,
    Mcp,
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
        Self::Work(WorkView::Today)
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

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum ReadingLayout {
    #[default]
    Split,
    Full,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum FrameInset {
    #[default]
    Inset,
    Flush,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum WindowControlStyle {
    #[default]
    Mac,
    Windows,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum RelevanceFilter {
    #[default]
    All,
    Low,
    Medium,
    High,
}

impl RelevanceFilter {
    pub fn matches(self, relevance: u8) -> bool {
        match self {
            Self::All => true,
            Self::Low => relevance == 1,
            Self::Medium => relevance == 2,
            Self::High => relevance >= 3,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShellRegion {
    #[default]
    List,
    Sidebar,
    Search,
    Reader,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum InteractionAction {
    Next,
    Previous,
    Open,
    Important,
    Other,
    Search,
    Compose,
    ForwardMail,
    Reply,
    Done,
    Snooze,
    SelectMail,
    Pin,
    ReplyAll,
    Unread,
    Inbox,
    Read,
    Teach,
    Density,
    Sidebar,
    Privacy,
    Settings,
    Help,
    Back,
    Forward,
    GoInbox,
    GoSent,
    GoDrafts,
    GoAll,
    GoPinned,
    GoSnoozed,
    ReturnToList,
}

impl InteractionAction {
    pub const ALL: [Self; 32] = [
        Self::Next,
        Self::Previous,
        Self::Open,
        Self::Important,
        Self::Other,
        Self::Search,
        Self::Compose,
        Self::ForwardMail,
        Self::Reply,
        Self::Done,
        Self::Snooze,
        Self::SelectMail,
        Self::Pin,
        Self::ReplyAll,
        Self::Unread,
        Self::Inbox,
        Self::Read,
        Self::Teach,
        Self::Density,
        Self::Sidebar,
        Self::Privacy,
        Self::Settings,
        Self::Help,
        Self::Back,
        Self::Forward,
        Self::GoInbox,
        Self::GoSent,
        Self::GoDrafts,
        Self::GoAll,
        Self::GoPinned,
        Self::GoSnoozed,
        Self::ReturnToList,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Next => "Next email",
            Self::Previous => "Previous email",
            Self::Open => "Open email",
            Self::Important => "Inbox",
            Self::Other => "Next Inbox category",
            Self::Search => "Search",
            Self::Compose => "Compose",
            Self::ForwardMail => "Forward message",
            Self::Reply => "Reply",
            Self::Done => "Archive",
            Self::Snooze => "Snooze",
            Self::SelectMail => "Toggle bulk selection",
            Self::Pin => "Pin / unpin email",
            Self::ReplyAll => "Reply all",
            Self::Unread => "Mark as unread",
            Self::Inbox => "Move to Inbox",
            Self::Read => "Mark as read",
            Self::Teach => "Teach sorting",
            Self::Density => "Comfortable / Compact",
            Self::Sidebar => "Show / hide sidebar",
            Self::Privacy => "Hide personal information on / off",
            Self::Settings => "Settings",
            Self::Help => "Keyboard shortcuts",
            Self::Back => "Back",
            Self::Forward => "Forward",
            Self::GoInbox => "Go to Inbox",
            Self::GoSent => "Go to Sent",
            Self::GoDrafts => "Go to Drafts",
            Self::GoAll => "Go to All cached",
            Self::GoPinned => "Go to Pinned",
            Self::GoSnoozed => "Go to Snoozed",
            Self::ReturnToList => "Return to email list",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShortcutBinding {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub meta: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
}

impl ShortcutBinding {
    pub fn new(key: &str) -> Self {
        Self {
            key: key.into(),
            prefix: None,
            ctrl: false,
            meta: false,
            alt: false,
            shift: false,
        }
    }
    pub fn shifted(key: &str) -> Self {
        Self {
            shift: true,
            ..Self::new(key)
        }
    }
    pub fn sequence(prefix: &str, key: &str) -> Self {
        Self {
            prefix: Some(prefix.into()),
            ..Self::new(key)
        }
    }
    pub fn alt(key: &str) -> Self {
        Self {
            alt: true,
            ..Self::new(key)
        }
    }
    pub fn canonical(mut self) -> Self {
        self.prefix = self.prefix.map(|prefix| prefix.to_lowercase());
        if self.key.chars().count() == 1 {
            self.key = self.key.to_lowercase();
        }
        self.shift &= (self.key.chars().count() == 1
            && self.key.chars().all(|c| c.is_ascii_alphabetic()))
            || matches!(
                self.key.as_str(),
                "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" | "Enter"
            );
        self
    }
    fn matches(&self, key: &Key, mods: Mods, sequence_prefix: Option<&str>) -> bool {
        let binding = self.clone().canonical();
        if binding.prefix.as_deref() != sequence_prefix {
            return false;
        }
        let key_matches = match key {
            Key::Text(text) if text.chars().count() == 1 => text.eq_ignore_ascii_case(&binding.key),
            Key::Enter => binding.key == "Enter",
            Key::Up => binding.key == "ArrowUp",
            Key::Down => binding.key == "ArrowDown",
            Key::Left => binding.key == "ArrowLeft",
            Key::Right => binding.key == "ArrowRight",
            _ => false,
        };
        key_matches
            && mods.ctrl == binding.ctrl
            && mods.logo == binding.meta
            && mods.alt == binding.alt
            && mods.shift == binding.shift
    }
    pub fn label(&self) -> String {
        let binding = self.clone().canonical();
        let key = match binding.key.as_str() {
            "ArrowLeft" => "Left".into(),
            "ArrowRight" => "Right".into(),
            "ArrowUp" => "Up".into(),
            "ArrowDown" => "Down".into(),
            key if key.chars().count() == 1 => key.to_uppercase(),
            key => key.to_string(),
        };
        let mut parts = Vec::new();
        if binding.ctrl {
            parts.push("Ctrl".to_string());
        }
        if binding.meta {
            parts.push("Cmd".to_string());
        }
        if binding.alt {
            parts.push("Alt".to_string());
        }
        if binding.shift {
            parts.push("Shift".to_string());
        }
        parts.push(key);
        let chord = parts.join("+");
        binding
            .prefix
            .map(|prefix| format!("{} then {chord}", prefix.to_uppercase()))
            .unwrap_or(chord)
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InteractionPreferences {
    pub opening_single_click: bool,
    pub mouse_history: bool,
    pub touch_navigation: bool,
    pub mail_gestures: bool,
    pub shortcuts: BTreeMap<InteractionAction, ShortcutBinding>,
}

impl Default for InteractionPreferences {
    fn default() -> Self {
        use InteractionAction as A;
        Self {
            opening_single_click: false,
            mouse_history: true,
            touch_navigation: true,
            mail_gestures: true,
            shortcuts: BTreeMap::from([
                (A::Next, ShortcutBinding::new("j")),
                (A::Previous, ShortcutBinding::new("k")),
                (A::Open, ShortcutBinding::new("o")),
                (A::Important, ShortcutBinding::new("i")),
                (A::Other, ShortcutBinding::shifted("o")),
                (A::Search, ShortcutBinding::new("/")),
                (A::Compose, ShortcutBinding::new("c")),
                (A::ForwardMail, ShortcutBinding::new("f")),
                (A::Reply, ShortcutBinding::new("r")),
                (A::Done, ShortcutBinding::new("e")),
                (A::Snooze, ShortcutBinding::new("b")),
                (A::SelectMail, ShortcutBinding::new("x")),
                (A::Pin, ShortcutBinding::new("s")),
                (A::ReplyAll, ShortcutBinding::new("a")),
                (A::Unread, ShortcutBinding::shifted("u")),
                (A::Inbox, ShortcutBinding::new("v")),
                (A::Read, ShortcutBinding::shifted("i")),
                (A::Teach, ShortcutBinding::new("m")),
                (A::Density, ShortcutBinding::new("d")),
                (A::Sidebar, ShortcutBinding::new("[")),
                (A::Privacy, ShortcutBinding::new("p")),
                (A::Settings, ShortcutBinding::new(",")),
                (A::Help, ShortcutBinding::new("?")),
                (A::Back, ShortcutBinding::alt("ArrowLeft")),
                (A::Forward, ShortcutBinding::alt("ArrowRight")),
                (A::GoInbox, ShortcutBinding::sequence("g", "i")),
                (A::GoSent, ShortcutBinding::sequence("g", "t")),
                (A::GoDrafts, ShortcutBinding::sequence("g", "d")),
                (A::GoAll, ShortcutBinding::sequence("g", "a")),
                (A::GoPinned, ShortcutBinding::sequence("g", "s")),
                (A::GoSnoozed, ShortcutBinding::sequence("g", "b")),
                (A::ReturnToList, ShortcutBinding::new("u")),
            ]),
        }
    }
}

impl InteractionPreferences {
    pub fn binding(&self, action: InteractionAction) -> &ShortcutBinding {
        static FALLBACK: std::sync::OnceLock<ShortcutBinding> = std::sync::OnceLock::new();
        self.shortcuts
            .get(&action)
            .unwrap_or_else(|| FALLBACK.get_or_init(|| ShortcutBinding::new("")))
    }
    pub fn validate(&self) -> Option<String> {
        InteractionAction::ALL
            .iter()
            .find_map(|action| validate_shortcut(*action, self.binding(*action), self))
    }
}

pub fn validate_shortcut(
    action: InteractionAction,
    shortcut: &ShortcutBinding,
    value: &InteractionPreferences,
) -> Option<String> {
    let binding = shortcut.clone().canonical();
    if binding.key.is_empty() {
        return Some("Choose a shortcut key.".into());
    }
    if binding.prefix.is_some() {
        let valid =
            binding.prefix.as_deref().is_some_and(|p| {
                p.chars().count() == 1 && p.chars().all(|c| c.is_ascii_lowercase())
            }) && binding.key.chars().count() == 1
                && binding.key.chars().all(|c| c.is_ascii_lowercase())
                && !binding.ctrl
                && !binding.meta
                && !binding.alt
                && !binding.shift;
        if !valid {
            return Some("Sequences need two letters without modifiers.".into());
        }
    }
    if binding.prefix.as_deref() == Some("t") {
        return Some("T is reserved as the Teach sorting alias.".into());
    }
    let navigation = binding.alt
        && !binding.ctrl
        && !binding.meta
        && !binding.shift
        && matches!(binding.key.as_str(), "ArrowLeft" | "ArrowRight");
    let simple = binding.key.chars().count() == 1
        && binding
            .key
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || ",./;[]'\\?".contains(c));
    if !(simple || matches!(binding.key.as_str(), "Enter" | "ArrowUp" | "ArrowDown") || navigation)
    {
        return Some("Choose a letter, punctuation key, Enter, or an arrow shortcut. Escape and editing keys are reserved.".into());
    }
    if binding.ctrl || binding.meta || (binding.alt && !navigation && !binding.shift) {
        return Some("Command, Control, and Alt shortcuts are reserved for the system. Use a single key, Shift combination, or Alt+Left/Right.".into());
    }
    if binding.key.chars().count() == 1
        && binding
            .key
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
        && !binding.shift
        && !binding.alt
    {
        return Some("Number keys are reserved for account filters.".into());
    }
    if binding.prefix.is_none()
        && binding.key == "t"
        && !binding.shift
        && !binding.alt
        && action != InteractionAction::Teach
    {
        return Some("T is reserved as the Teach sorting alias.".into());
    }
    for other in InteractionAction::ALL {
        if other == action {
            continue;
        }
        let existing = value.binding(other).clone().canonical();
        let same = existing == binding;
        let blocked_prefix = binding.prefix.is_none()
            && existing.prefix.as_deref() == Some(binding.key.as_str())
            && !binding.shift
            && !binding.alt;
        let shadows_plain = binding.prefix.as_deref() == Some(existing.key.as_str())
            && existing.prefix.is_none()
            && !existing.shift
            && !existing.alt;
        if same || blocked_prefix || shadows_plain {
            return Some(format!("Already used for {}.", other.label()));
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
pub struct NavigationLocation {
    pub route: NavRoute,
    pub inbox_tab: InboxTab,
    pub account_filter: Option<String>,
    pub label_filter: Option<String>,
    pub query: String,
    pub read_filter: ReadFilter,
    pub relevance_filter: RelevanceFilter,
    pub mail_sort: MailSort,
    pub selected_mail_id: Option<String>,
    pub opened: bool,
}

impl NavigationLocation {
    fn same_menu(&self, other: &Self) -> bool {
        self.route == other.route
            && self.inbox_tab == other.inbox_tab
            && self.account_filter == other.account_filter
            && self.label_filter == other.label_filter
            && self.query == other.query
            && self.read_filter == other.read_filter
            && self.relevance_filter == other.relevance_filter
            && self.mail_sort == other.mail_sort
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PendingForwardPreparation {
    pub request_id: u64,
    pub mail_id: String,
    pub account_id: String,
    pub remote_id: String,
    pub location: NavigationLocation,
    pub compose_generation: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavigationHistory {
    pub entries: Vec<NavigationLocation>,
    pub index: usize,
    pub editing_search: bool,
    pub reader: Option<NavigationLocation>,
}

pub const THEME_PALETTE_FIELD_COUNT: usize = 12;

#[derive(Clone, Debug)]
pub struct CustomThemeEditorState {
    pub id: Option<String>,
    pub name: TextEdit,
    pub dark_scheme: bool,
    pub advanced: bool,
    pub dark: Vec<TextEdit>,
    pub light: Vec<TextEdit>,
    pub error: Option<String>,
}

fn palette_values(palette: &emc2_core::ThemePalette) -> [String; THEME_PALETTE_FIELD_COUNT] {
    [
        palette.canvas.clone(),
        palette.surface.clone(),
        palette.raised.clone(),
        palette.text.clone(),
        palette.secondary_text.clone(),
        palette.muted_text.clone(),
        palette.accent.clone(),
        palette.link.clone(),
        palette.border.clone(),
        palette.danger.clone(),
        palette.reason.clone(),
        palette.veil.clone(),
    ]
}

fn edits_from_palette(palette: &emc2_core::ThemePalette) -> Vec<TextEdit> {
    palette_values(palette)
        .into_iter()
        .map(TextEdit::new)
        .collect()
}

impl CustomThemeEditorState {
    pub fn new_blank() -> Self {
        let dark = emc2_core::generate_palette("#101014", "#286cf2", emc2_core::ThemeScheme::Dark);
        let light =
            emc2_core::generate_palette("#ffffff", "#286cf2", emc2_core::ThemeScheme::Light);
        Self {
            id: None,
            name: TextEdit::new(""),
            dark_scheme: true,
            advanced: false,
            dark: edits_from_palette(&dark),
            light: edits_from_palette(&light),
            error: None,
        }
    }

    pub fn from_theme(theme: &emc2_core::CustomTheme) -> Self {
        Self {
            id: Some(theme.id.clone()),
            name: TextEdit::new(theme.name.clone()),
            dark_scheme: true,
            advanced: true,
            dark: edits_from_palette(&theme.palettes.dark),
            light: edits_from_palette(&theme.palettes.light),
            error: None,
        }
    }

    pub fn replace_palette(&mut self, dark_scheme: bool, palette: &emc2_core::ThemePalette) {
        let values = palette_values(palette);
        let edits = if dark_scheme {
            &mut self.dark
        } else {
            &mut self.light
        };
        for (edit, value) in edits.iter_mut().zip(values) {
            edit.replace_text(value);
        }
    }

    pub fn palette(&self, dark_scheme: bool) -> Result<emc2_core::ThemePalette, String> {
        let edits = if dark_scheme { &self.dark } else { &self.light };
        let color = |index: usize| {
            emc2_core::normalize_theme_color(&edits[index].text).map_err(str::to_string)
        };
        let mut palette = emc2_core::ThemePalette {
            canvas: color(0)?,
            surface: color(1)?,
            raised: color(2)?,
            text: color(3)?,
            secondary_text: color(4)?,
            muted_text: color(5)?,
            accent: color(6)?,
            link: color(7)?,
            border: color(8)?,
            danger: color(9)?,
            reason: color(10)?,
            veil: color(11)?,
        };
        if !self.advanced {
            palette = emc2_core::generate_palette(
                &palette.canvas,
                &palette.accent,
                if dark_scheme {
                    emc2_core::ThemeScheme::Dark
                } else {
                    emc2_core::ThemeScheme::Light
                },
            );
        }
        Ok(palette)
    }

    pub fn theme(&self) -> Result<emc2_core::CustomTheme, String> {
        let name = emc2_core::validate_theme_name(&self.name.text).map_err(str::to_string)?;
        let mut theme = emc2_core::CustomTheme {
            id: self
                .id
                .clone()
                .unwrap_or_else(|| format!("custom:{}", uuid::Uuid::new_v4())),
            name,
            palettes: emc2_core::ThemePalettes {
                dark: self.palette(true)?,
                light: self.palette(false)?,
            },
        };
        emc2_core::validate_custom_theme(&mut theme).map_err(str::to_string)?;
        Ok(theme)
    }
}

#[derive(Clone, Default)]
pub struct CustomThemeImportState {
    pub text: TextEdit,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct ShellPreferenceStore {
    inner: Arc<std::sync::Mutex<rune::prefs::Prefs>>,
}

impl ShellPreferenceStore {
    pub fn memory() -> Self {
        Self {
            inner: Arc::new(std::sync::Mutex::new(rune::prefs::Prefs::memory())),
        }
    }
    pub fn open(app_id: &str) -> Self {
        Self {
            inner: Arc::new(std::sync::Mutex::new(rune::prefs::Prefs::open(app_id))),
        }
    }
    pub fn get<T: serde::de::DeserializeOwned>(&self, key: &str) -> Option<T> {
        self.inner.lock().ok()?.get(key)
    }
    pub fn set<T: serde::Serialize + ?Sized>(&self, key: &str, value: &T) -> bool {
        self.inner
            .lock()
            .ok()
            .is_some_and(|mut prefs| prefs.set(key, value).is_ok())
    }

    pub fn set_value_async(&self, key: &str, value: serde_json::Value) {
        let persistent = self
            .inner
            .lock()
            .ok()
            .is_some_and(|prefs| prefs.is_persistent());
        if !persistent {
            let _ = self.set(key, &value);
            return;
        }
        let store = self.clone();
        let key = key.to_string();
        std::thread::spawn(move || {
            let _ = store.set(&key, &value);
        });
    }
}

impl Default for ShellPreferenceStore {
    fn default() -> Self {
        Self::memory()
    }
}

#[derive(Clone, PartialEq)]
struct ShellPreferenceSnapshot {
    theme: ThemeConfig,
    notifications: emc2_core::NotificationPreferences,
    sidebar_open: bool,
    sidebar_folded: BTreeSet<String>,
    reading_layout: ReadingLayout,
    frame_inset: FrameInset,
    privacy_mode: bool,
    remote_images_default: bool,
    single_click_open: bool,
    keyboard_shortcuts_enabled: bool,
    reader_toolbar_mode: ReaderToolbarMode,
    interaction: InteractionPreferences,
    window_controls: WindowControlStyle,
    window_controls_right: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ComposeMode {
    #[default]
    New,
    Reply,
    ReplyAll,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RecipientField {
    #[default]
    To,
    Cc,
    Bcc,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecipientCompletion {
    /// The recipient field whose last edit produced the open suggestion list.
    pub field: Option<RecipientField>,
    /// Highlighted suggestion index; `None` until arrow keys move it.
    pub active: Option<usize>,
    /// Escape hides the list until the field's text changes again.
    pub dismissed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ComposeSendPhase {
    #[default]
    Editing,
    PendingAcknowledgement {
        client_outbox_id: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComposerBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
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
    pub rich_body: bool,
    pub link_open: bool,
    pub link_edit: TextEdit,
    pub link_hidden_edit: TextEdit,
    pub link_veiled: bool,
    pub body_revealed: bool,
    pub minimized: bool,
    pub expanded: bool,
    pub window_box: Option<ComposerBox>,
    pub resize_start_box: Option<ComposerBox>,
    pub inline_under_mail_id: Option<String>,
    pub save_status: String,
    /// "Send later" mode: when open, `schedule_edit` holds a UTC `YYYY-MM-DD HH:MM` value.
    pub schedule_open: bool,
    pub schedule_edit: TextEdit,
    pub account_menu_open: bool,
    pub recipient_completion: RecipientCompletion,
    pub send_phase: ComposeSendPhase,
}

fn compose_body_edit(body: &str, html: Option<&str>) -> TextEdit {
    let edit = html
        .filter(|html| !html.trim().is_empty())
        .map(TextEdit::from_html)
        .unwrap_or_else(|| TextEdit::new(body));
    edit.rich()
        .allow_marks([
            rune::edit::Mark::Bold,
            rune::edit::Mark::Italic,
            rune::edit::Mark::Underline,
            rune::edit::Mark::Link(String::new()),
        ])
        .allow_blocks([
            rune::edit::Block::Paragraph,
            rune::edit::Block::Bullet(0),
            rune::edit::Block::Numbered(0),
            rune::edit::Block::Quote,
        ])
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
            body: compose_body_edit("", None),
            rich_body: false,
            link_open: false,
            link_edit: TextEdit::new(""),
            link_hidden_edit: TextEdit::new(""),
            link_veiled: false,
            body_revealed: false,
            minimized: false,
            expanded: false,
            window_box: None,
            resize_start_box: None,
            inline_under_mail_id: None,
            save_status: String::new(),
            schedule_open: false,
            schedule_edit: TextEdit::new(""),
            account_menu_open: false,
            recipient_completion: RecipientCompletion::default(),
            send_phase: ComposeSendPhase::Editing,
        }
    }

    pub fn send_frozen(&self) -> bool {
        matches!(
            self.send_phase,
            ComposeSendPhase::PendingAcknowledgement { .. }
        )
    }

    pub fn pending_outbox_id(&self) -> Option<&str> {
        match &self.send_phase {
            ComposeSendPhase::PendingAcknowledgement { client_outbox_id } => {
                Some(client_outbox_id.as_str())
            }
            ComposeSendPhase::Editing => None,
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
        state.body = compose_body_edit(&draft.body, draft.html.as_deref());
        state.rich_body = draft.html.is_some();
        state.save_status = "Saved".into();
        state
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateTimePickerKind {
    Date,
    Time,
    DateTime,
    DateTimeSpace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateTimePickerTarget {
    EventStartDate,
    EventEndDate,
    EventStartTime,
    EventEndTime,
    SnoozeUntil,
    BulkSnoozeUntil,
    OfferFirstDay,
    OfferLastDay,
    OfferWorkingStart,
    OfferWorkingEnd,
    ComposeSchedule,
    OutboxSchedule,
}

impl DateTimePickerTarget {
    pub fn kind(self) -> DateTimePickerKind {
        match self {
            Self::EventStartDate
            | Self::EventEndDate
            | Self::OfferFirstDay
            | Self::OfferLastDay => DateTimePickerKind::Date,
            Self::EventStartTime
            | Self::EventEndTime
            | Self::OfferWorkingStart
            | Self::OfferWorkingEnd => DateTimePickerKind::Time,
            Self::SnoozeUntil | Self::BulkSnoozeUntil => DateTimePickerKind::DateTime,
            Self::ComposeSchedule | Self::OutboxSchedule => DateTimePickerKind::DateTimeSpace,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DateTimePickerState {
    pub target: DateTimePickerTarget,
    pub anchor_key: String,
    pub month: chrono::NaiveDate,
    pub focused_date: chrono::NaiveDate,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OfferTimesForm {
    pub open: bool,
    pub mail_id: Option<String>,
    pub preferences_open: bool,
    pub days: [bool; 7],
    pub start: TextEdit,
    pub end: TextEdit,
    pub duration_minutes: TextEdit,
    pub buffer_minutes: TextEdit,
    pub time_zone: TextEdit,
    pub first_day: TextEdit,
    pub last_day: TextEdit,
    pub local_only: bool,
    pub included: Vec<emc2_core::BusySelection>,
    pub recipient_zone: TextEdit,
    pub preview_offer_id: Option<String>,
    pub selected: Vec<usize>,
    pub pending: Option<&'static str>,
    pub error: Option<String>,
}

impl Default for OfferTimesForm {
    fn default() -> Self {
        let mut days = [false; 7];
        days[1..=5].fill(true);
        let today = chrono::Local::now().date_naive();
        Self {
            open: false,
            mail_id: None,
            preferences_open: false,
            days,
            start: TextEdit::new("09:00"),
            end: TextEdit::new("17:00"),
            duration_minutes: TextEdit::new("30"),
            buffer_minutes: TextEdit::new("0"),
            time_zone: TextEdit::new("UTC"),
            first_day: TextEdit::new(today.format("%Y-%m-%d").to_string()),
            last_day: TextEdit::new(
                (today + chrono::Duration::days(6))
                    .format("%Y-%m-%d")
                    .to_string(),
            ),
            local_only: false,
            included: Vec::new(),
            recipient_zone: TextEdit::new(""),
            preview_offer_id: None,
            selected: Vec::new(),
            pending: None,
            error: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConnectAccountForm {
    pub provider: Provider,
    pub email: TextEdit,
    pub name: TextEdit,
    pub password: TextEdit,
    pub username: TextEdit,
    pub oauth_client_id: TextEdit,
    pub oauth_client_secret: TextEdit,
    pub imap_host: TextEdit,
    pub imap_port: TextEdit,
    pub smtp_host: TextEdit,
    pub smtp_port: TextEdit,
    pub error: Option<String>,
    pub pending: bool,
    pub form_visible: bool,
    pub smtp_port_select_open: bool,
}

impl Default for ConnectAccountForm {
    fn default() -> Self {
        Self {
            provider: Provider::Gmail,
            email: TextEdit::new(""),
            name: TextEdit::new(""),
            password: TextEdit::new(""),
            username: TextEdit::new(""),
            oauth_client_id: TextEdit::new(""),
            oauth_client_secret: TextEdit::new(""),
            imap_host: TextEdit::new(""),
            imap_port: TextEdit::new(""),
            smtp_host: TextEdit::new(""),
            smtp_port: TextEdit::new(""),
            error: None,
            pending: false,
            form_visible: false,
            smtp_port_select_open: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TeachForm {
    pub mail_id: String,
    pub sender: String,
    pub subject: String,
    pub category: Category,
    pub relevance: u8,
    pub instruction: TextEdit,
    pub apply_existing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarEventStepTarget {
    StartDate,
    StartTime,
    EndDate,
    EndTime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CalendarEventForm {
    pub creation_id: String,
    baseline: emc2_core::EventFields,
    pub event_id: Option<String>,
    pub revision: Option<u32>,
    pub all_day: bool,
    pub account_id: Option<String>,
    pub source_mail_id: Option<String>,
    pub confirm_delete: bool,
    pub account_select_open: bool,
    pub lost_account: bool,
    pub error: Option<String>,
    pub title: TextEdit,
    pub start_anchor_date: String,
    pub start_anchor_time: String,
    pub start_date: TextEdit,
    pub start_time: TextEdit,
    pub end_date: TextEdit,
    pub end_time: TextEdit,
    pub attendees: TextEdit,
    pub location: TextEdit,
    pub meet_link: TextEdit,
    pub notes: TextEdit,
}

impl CalendarEventForm {
    fn new(
        fields: emc2_core::EventFields,
        creation_id: String,
        event_id: Option<String>,
        revision: Option<u32>,
    ) -> Self {
        Self {
            creation_id,
            baseline: fields.clone(),
            event_id,
            revision,
            all_day: fields.all_day,
            account_id: (!fields.account_id.is_empty()).then_some(fields.account_id),
            source_mail_id: fields.source_mail_id,
            confirm_delete: false,
            account_select_open: false,
            lost_account: false,
            error: None,
            title: TextEdit::new(fields.title),
            start_anchor_date: fields.start_date.clone(),
            start_anchor_time: fields.start_time.clone(),
            start_date: TextEdit::new(fields.start_date),
            start_time: TextEdit::new(fields.start_time),
            end_date: TextEdit::new(fields.end_date),
            end_time: TextEdit::new(fields.end_time),
            attendees: TextEdit::new(fields.attendees),
            location: TextEdit::new(fields.location),
            meet_link: TextEdit::new(fields.meet_link),
            notes: TextEdit::new(fields.notes),
        }
    }

    fn fields(&self) -> emc2_core::EventFields {
        emc2_core::EventFields {
            title: self.title.text.clone(),
            all_day: self.all_day,
            start_date: self.start_date.text.clone(),
            start_time: self.start_time.text.clone(),
            end_date: self.end_date.text.clone(),
            end_time: self.end_time.text.clone(),
            attendees: self.attendees.text.clone(),
            location: self.location.text.clone(),
            meet_link: self.meet_link.text.clone(),
            notes: self.notes.text.clone(),
            account_id: self.account_id.clone().unwrap_or_default(),
            source_mail_id: self.source_mail_id.clone(),
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.fields() != self.baseline
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContactEditKind {
    New,
    Edit(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContactEditState {
    pub kind: ContactEditKind,
    pub account_id: String,
    pub name: TextEdit,
    pub email: TextEdit,
    pub account_open: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContactImportState {
    pub provider: String,
    pub account_id: String,
    pub format: Option<ContactImportFormat>,
    pub content: String,
    pub preview: Option<ContactImportPreview>,
    pub update_names: bool,
    pub pending: bool,
    pub provider_open: bool,
    pub account_open: bool,
    pub changes_open: bool,
    pub visible: bool,
    pub error: Option<String>,
    pub status: Option<String>,
}

impl Default for ContactImportState {
    fn default() -> Self {
        Self {
            provider: "google".into(),
            account_id: String::new(),
            format: None,
            content: String::new(),
            preview: None,
            update_names: false,
            pending: false,
            provider_open: false,
            account_open: false,
            changes_open: false,
            visible: false,
            error: None,
            status: None,
        }
    }
}

impl ContactImportState {
    pub fn reset_file(&mut self) {
        self.format = None;
        self.content.clear();
        self.preview = None;
        self.update_names = false;
        self.changes_open = false;
        self.error = None;
        self.status = None;
    }

    pub fn close_dropdowns(&mut self) {
        self.provider_open = false;
        self.account_open = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedViewEditKind {
    Create,
    Rename,
    Delete,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedViewEditState {
    pub kind: SavedViewEditKind,
    pub view_id: Option<String>,
    pub revision: u32,
    pub definition: Option<SavedViewDefinition>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuAnchor {
    Trigger(String),
    Pointer { x: f32, y: f32, return_key: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogKind {
    CommandPalette,
    Snooze(String),
    BulkSnooze(Vec<String>),
    BulkTrash(Vec<String>),
    Teach,
    ConnectAccount,
    DisconnectAccount(String),
    CalendarEventEditor,
    Shortcuts,
    UnsubscribeReview(String),
    ReaderMoreMenu(String),
    GmailLabels(String),
    SavedViewEditor,
    DeleteContact(String),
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
pub enum PendingUndoCompletion {
    Pin { previous: Option<bool> },
    Snooze { previous: Option<i64> },
    Handled { previous: Option<MailHandled> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailErrorStyle {
    Raw,
    TrashProvider,
    UndoUnconfirmed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UndoAction {
    Pin {
        mail_id: String,
        account_id: String,
        previous: Option<bool>,
        fingerprint: String,
    },
    Handled {
        mail_id: String,
        account_id: String,
        previous: Option<MailHandled>,
        fingerprint: String,
    },
    Snooze {
        mail_id: String,
        account_id: String,
        previous: Option<i64>,
        fingerprint: String,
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
    pub mail_id: Option<String>,
    pub created_ms: i64,
    pub duration_ms: u32,
}

/// Correlates a fire-and-forget compose send with its durable backend
/// acknowledgement. The UI command remains ordered after the draft save; this
/// record lets later composer code close or recover only after the outbox
/// enqueue result arrives.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingSend {
    pub client_outbox_id: String,
    pub account_id: String,
    /// Draft ID the client used when the send was submitted. Save-failure
    /// events correlate with this ID even after canonical ID reconciliation.
    pub client_draft_id: String,
    /// Current best draft ID for the same lineage; aliases may canonicalize it.
    pub source_draft_id: String,
    pub source_revision: u32,
    pub scheduled_for: Option<i64>,
    /// Exact frozen draft snapshot admitted for sending.
    pub draft: Draft,
    pub save_error: Option<String>,
}

fn draft_ids_match(
    aliases: &BTreeMap<(String, String), String>,
    account_id: &str,
    left: &str,
    right: &str,
) -> bool {
    if left == right {
        return true;
    }
    let forward = aliases
        .get(&(account_id.to_string(), left.to_string()))
        .is_some_and(|canonical| canonical == right);
    let reverse = aliases
        .get(&(account_id.to_string(), right.to_string()))
        .is_some_and(|canonical| canonical == left);
    forward || reverse
}

fn outbox_entry_matches_pending(
    aliases: &BTreeMap<(String, String), String>,
    entry: &OutboxStatus,
    pending: &PendingSend,
) -> bool {
    entry.id == pending.client_outbox_id
        || (entry.account_id == pending.account_id
            && entry.source_revision == pending.source_revision
            && (draft_ids_match(
                aliases,
                &pending.account_id,
                &entry.source_draft_id,
                &pending.source_draft_id,
            ) || draft_ids_match(
                aliases,
                &pending.account_id,
                &entry.source_draft_id,
                &pending.client_draft_id,
            )))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PendingOutboxCancel {
    pub open_composer: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutboxCancelCompletion {
    pub composer_preserved: bool,
    pub send_unknown: bool,
    pub schedule_only: bool,
}

#[derive(Clone, Debug)]
pub enum RemoteImageLoad {
    Loading,
    Ready(Image),
    Failed,
}

#[derive(Clone, PartialEq)]
pub struct OAuthClientInput {
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
}

impl std::fmt::Debug for OAuthClientInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OAuthClientInput")
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiSortStatus {
    pub enabled: bool,
    pub provider: String,
    pub key_present: bool,
    pub endpoint: String,
    pub model: String,
    pub testing: bool,
    pub last_error: Option<String>,
    pub last_test_ok: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentGrantSummary {
    pub id: String,
    pub name: String,
    pub account_ids: Vec<String>,
    pub tools: Vec<String>,
    pub created_at: String,
}

/// UI-safe backup preview facts. The token is a short-lived import capability,
/// never an account or store secret; backup contents remain backend-only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackupPreviewState {
    pub token: String,
    pub digest: String,
    pub expires_at: i64,
    pub created_at: String,
    pub app_version: String,
    pub added: BTreeMap<String, usize>,
    pub skipped: BTreeMap<String, usize>,
    pub missing_accounts: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkMailAction {
    Read,
    Unread,
    Archive,
    Inbox,
    Snooze,
    Pin,
    Unpin,
    Trash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkMailItemStatus {
    Done,
    Failed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulkMailItemResult {
    pub mail_id: String,
    pub account_id: String,
    pub status: BulkMailItemStatus,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BulkMailOutcome {
    pub action: BulkMailAction,
    pub results: Vec<BulkMailItemResult>,
    pub items: Vec<Mail>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ActiveBulkMailBatch {
    pub action: BulkMailAction,
    pub items: Vec<Mail>,
    pub pending: BTreeSet<(String, String)>,
    pub results: BTreeMap<(String, String), BulkMailItemStatus>,
}

impl ActiveBulkMailBatch {
    fn new(
        action: BulkMailAction,
        items: Vec<Mail>,
        immediate: BTreeMap<(String, String), BulkMailItemStatus>,
    ) -> Self {
        let pending = items
            .iter()
            .map(|mail| (mail.id.clone(), mail.account_id.clone()))
            .filter(|key| !immediate.contains_key(key))
            .collect();
        Self {
            action,
            items,
            pending,
            results: immediate,
        }
    }

    fn outcome(&self) -> BulkMailOutcome {
        let results = self
            .items
            .iter()
            .map(|mail| {
                let key = (mail.id.clone(), mail.account_id.clone());
                BulkMailItemResult {
                    mail_id: mail.id.clone(),
                    account_id: mail.account_id.clone(),
                    status: self
                        .results
                        .get(&key)
                        .copied()
                        .unwrap_or(BulkMailItemStatus::Unknown),
                }
            })
            .collect();
        BulkMailOutcome {
            action: self.action,
            results,
            items: self.items.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SettingsScopeSection {
    Connection,
    Backup,
    Sorting,
    Privacy,
    Branding,
    Mcp,
    Compose,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ActionScope {
    Connect,
    Accounts,
    Account(String),
    Settings(SettingsScopeSection),
}

impl ActionScope {
    pub fn exclusive(&self) -> bool {
        matches!(
            self,
            Self::Settings(SettingsScopeSection::Connection | SettingsScopeSection::Backup)
        )
    }

    fn backup(&self) -> bool {
        matches!(self, Self::Settings(SettingsScopeSection::Backup))
    }

    fn provider_work(&self) -> bool {
        !matches!(self, Self::Settings(_))
            || matches!(
                self,
                Self::Settings(SettingsScopeSection::Connection | SettingsScopeSection::Sorting)
            )
    }

    pub fn conflicts(&self, other: &Self) -> bool {
        self == other
            || self.backup()
            || other.backup()
            || matches!(
                (self, other),
                (Self::Accounts, Self::Account(_)) | (Self::Account(_), Self::Accounts)
            )
            || (self.exclusive() && other.provider_work())
            || (other.exclusive() && self.provider_work())
    }
}

#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum BackendCommand {
    /// Marker queued immediately after a scoped command. Because the worker
    /// processes commands sequentially, its completion event ends the scope
    /// exactly when the preceding command has settled.
    FinishActionScope(ActionScope),
    SyncAll,
    SaveMail(Mail),
    SaveMailBulkAction {
        mail: Mail,
        action: BulkMailAction,
    },
    SaveMailReadBatch(Vec<Mail>),
    MarkOpenedMailRead(Mail),
    ExpandConversation {
        mail_id: String,
        account_id: String,
    },
    ConversationExpansionTaskSettled {
        mail_id: String,
    },
    PrepareForward {
        mail_id: String,
        account_id: String,
        request_id: u64,
    },
    DeleteMail(String),
    SaveRule(Rule),
    DeleteRule(String),
    SaveDraft(Draft),
    DeleteDraft(String),
    SaveDraftChecked {
        account_id: String,
        draft_id: String,
        content: DraftContent,
        expected_revision: u32,
    },
    DeleteDraftChecked {
        account_id: String,
        draft_id: String,
        expected_revision: u32,
        confirm_unknown: bool,
    },
    SendMail {
        outbox_id: String,
        account_id: String,
        content: DraftContent,
        source_draft_id: String,
        source_revision: u32,
        schedule_at: Option<i64>,
    },
    CancelOutbox(String),
    RescheduleOutbox {
        id: String,
        schedule_at: i64,
    },
    DiscardOutbox {
        id: String,
        confirm_unknown: bool,
    },
    SendOutboxNow(String),
    ConnectGoogleCalendar(String),
    SyncGoogleCalendar {
        account_id: String,
        from: String,
        to: String,
    },
    UpdateGoogleCalendarSelection {
        account_id: String,
        selected_ids: Vec<String>,
    },
    GoogleInvitationRsvp {
        mail_id: String,
        fingerprint: String,
        response: emc2_core::InvitationResponse,
        request_id: String,
        reconcile: bool,
    },
    GoogleEventRsvp {
        account_id: String,
        event_id: String,
        response: emc2_core::CalendarResponse,
        request_id: String,
        reconcile: bool,
    },
    CreateGoogleMeeting {
        event_id: String,
        revision: u32,
        reconcile: bool,
    },
    ConnectAccount {
        provider: Provider,
        email: String,
        name: Option<String>,
        password: Option<String>,
        username: Option<String>,
        imap_host: Option<String>,
        imap_port: Option<u16>,
        smtp_host: Option<String>,
        smtp_port: Option<u16>,
        oauth: Option<OAuthClientInput>,
    },
    CancelGmailOAuth,
    RemoveAccount(String),
    SyncAccount(String),
    SyncSent {
        account_ids: Vec<String>,
        notice: bool,
    },
    RenameAccount {
        account_id: String,
        name: Option<String>,
    },
    SaveCommitment(Commitment),
    SaveProject(Project),
    SaveAvailabilitySettings(emc2_core::AvailabilitySettings),
    CheckOfferTimes(emc2_core::OfferCheckInput),
    PrepareOfferDraft {
        offer_id: String,
        source_mail_id: String,
        fingerprint: String,
        selected: Vec<usize>,
    },
    BookOffer {
        offer_id: String,
        source_mail_id: String,
        fingerprint: String,
        slot: usize,
    },
    SaveCalendarEvent(CalendarEvent),
    DeleteCalendarEvent {
        event_id: String,
        revision: u32,
    },
    PrepareEventInvitation {
        event_id: String,
        revision: u32,
        method: emc2_core::InvitationMethod,
    },
    PrepareInvitationReply {
        mail_id: String,
        fingerprint: String,
        response: emc2_core::InvitationResponse,
        review_token: Option<String>,
    },
    ApplyCalendarMessage {
        mail_id: String,
        fingerprint: String,
        review_token: Option<String>,
    },
    ApplyContactImport {
        content: String,
        format: ContactImportFormat,
        account_id: String,
        update_names: bool,
        revision: String,
    },
    CreateContact {
        account_id: String,
        name: String,
        email: String,
    },
    SaveContact(SavedContact),
    DeleteContact(String),
    DeleteRecentRecipient(String),
    SearchProvider {
        account_id: String,
        query: String,
        run_id: u64,
    },
    CancelProviderSearch,
    ProviderSearchTaskSettled {
        run_id: u64,
    },
    SaveComposePreferences(ComposePreferences),
    SaveConnectionSettings {
        client_id: Option<String>,
        client_secret: Option<String>,
        provider: String,
        api_key: Option<String>,
    },
    SaveInboxAutopilotSettings(emc2_core::InboxAutopilotSettings),
    SavePrivacyWords(PrivacyWords),
    UpdateMcp(McpSettings),
    ApproveProposal(String),
    RejectProposal(String),
    SaveAiSortSettings {
        enabled: bool,
        provider: String,
        api_key: Option<String>,
    },
    ClearAiSortKey,
    TestAiSortSettings {
        provider: String,
        api_key: Option<String>,
    },
    ExportBackup {
        passphrase: String,
        path: PathBuf,
    },
    PreviewBackup {
        passphrase: String,
        path: PathBuf,
    },
    ImportBackup {
        passphrase: String,
        path: PathBuf,
        token: String,
        expected_sha256: String,
    },
    RegenerateMcpToken,
    CopyMcpToken,
    CopyOpenCodeConfig {
        id: String,
    },
    SetupOpenCode {
        id: String,
        replace_confirmed: bool,
    },
    CreateAgentGrant {
        name: String,
        account_ids: Vec<String>,
        tools: Vec<String>,
    },
    UpdateAgentGrant {
        id: String,
        name: String,
        account_ids: Vec<String>,
        tools: Vec<String>,
    },
    DeleteAgentGrant {
        id: String,
    },
    RotateAgentGrantToken {
        id: String,
    },
    CreateSavedView {
        name: String,
        definition: SavedViewDefinition,
    },
    RenameSavedView {
        id: String,
        name: String,
        revision: u32,
    },
    DeleteSavedView {
        id: String,
        revision: u32,
    },
    CheckForUpdates,
    RetrieveAttachment {
        mail_id: String,
        attachment_id: String,
    },
    DownloadAttachment {
        mail_id: String,
        attachment_id: String,
        path: PathBuf,
    },
    CancelAttachmentDownload {
        mail_id: String,
        attachment_id: String,
    },
    CancelAllAttachmentDownloads,
    AttachmentDownloadTaskSettled {
        key: String,
    },
    SaveAttachment {
        mail_id: String,
        attachment_id: String,
        path: PathBuf,
    },
    LoadRemoteImage {
        mail_id: String,
        src: String,
    },
    LoadLogo {
        domain: String,
    },
    ImportNotificationSound {
        path: PathBuf,
    },
    RemoveNotificationSound,
    ResetNotificationSound,
    SyncLogos,
    LoadEmbeddedImage {
        mail_id: String,
        attachment_id: String,
        key: String,
    },
    LoadAttachmentPreview {
        mail_id: String,
        attachment_id: String,
        key: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderSearchPhase {
    Running,
    Done(emc2_core::ProviderSearchResult),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderSearchState {
    pub key: String,
    pub run_id: u64,
    pub phase: ProviderSearchPhase,
}

#[derive(Clone, Debug, Default)]
pub struct MailSelection {
    order: Vec<String>,
    membership: BTreeSet<String>,
}

impl MailSelection {
    pub fn insert(&mut self, key: String) -> bool {
        if self.membership.insert(key.clone()) {
            self.order.push(key);
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, key: &str) -> bool {
        if self.membership.remove(key) {
            self.order.retain(|existing| existing != key);
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.membership.clear();
    }

    pub fn contains(&self, key: &str) -> bool {
        self.membership.contains(key)
    }

    pub fn iter(&self) -> std::slice::Iter<'_, String> {
        self.order.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn extend(&mut self, keys: impl IntoIterator<Item = String>) {
        for key in keys {
            self.insert(key);
        }
    }
}

impl FromIterator<String> for MailSelection {
    fn from_iter<T: IntoIterator<Item = String>>(iter: T) -> Self {
        let mut selection = Self::default();
        selection.extend(iter);
        selection
    }
}

#[derive(Clone)]
pub struct AppState {
    pub search_edit: TextEdit,
    pub search_applied: String,
    pub search_pending: bool,
    pub search_invalid: Option<String>,
    pub search_typos: bool,
    pub search_options_open: bool,
    pub provider_search: Option<ProviderSearchState>,
    pub interaction: InteractionPreferences,
    pub navigation: NavigationHistory,
    pub focus_region: ShellRegion,
    pub preference_store: ShellPreferenceStore,
    pub command_palette_edit: TextEdit,
    pub bulk_snooze_edit: TextEdit,
    pub bulk_snooze_error: Option<String>,
    pub settings_filter_edit: TextEdit,
    pub contacts_search_edit: TextEdit,
    pub compose: Option<ComposeState>,
    pub connect_form: ConnectAccountForm,
    pub offer_times: OfferTimesForm,
    pub teach_form: Option<TeachForm>,
    pub calendar_event_form: Option<CalendarEventForm>,
    pub quick_track_edit: TextEdit,
    pub outbox_reschedule_edit: TextEdit,
    pub privacy_hidden_edit: TextEdit,
    pub privacy_visible_edit: TextEdit,
    pub signature_edit: TextEdit,
    pub template_name_edit: TextEdit,
    pub template_body_edit: TextEdit,
    pub backup_export_passphrase: TextEdit,
    pub backup_export_confirm: TextEdit,
    pub backup_import_passphrase: TextEdit,
    pub ai_sort_api_key: TextEdit,
    pub connection_client_id: TextEdit,
    pub connection_client_secret: TextEdit,
    pub agent_grant_name: TextEdit,
    pub saved_view_name_edit: TextEdit,
    pub datetime_picker: Option<DateTimePickerState>,

    pub accounts: Vec<Account>,
    pub messages: Vec<Mail>,
    pub labels: Vec<emc2_core::GmailLabel>,
    pub drafts: Vec<Draft>,
    pub outbox: Vec<OutboxStatus>,
    pub rules: Vec<Rule>,
    pub commitments: Vec<Commitment>,
    pub projects: Vec<Project>,
    pub decisions: Vec<ProjectDecision>,
    pub sent_coverage: Vec<SentCoverage>,
    pub conversation_notes_open: BTreeSet<String>,
    pub calendar_events: Vec<CalendarEvent>,
    pub availability_settings: Option<emc2_core::AvailabilitySettings>,
    pub calendar_offers: Vec<emc2_core::CalendarOffer>,
    pub google_calendars: Vec<emc2_core::GoogleCalendarConnection>,
    pub google_calendar_windows: Vec<emc2_core::GoogleCalendarWindow>,
    pub calendar_operations: Vec<emc2_core::CalendarOperation>,
    pub contacts: Vec<SavedContact>,
    pub recent_recipients: Vec<RecentRecipient>,
    pub contact_import: ContactImportState,
    pub contact_edit: Option<ContactEditState>,
    pub proposals: Vec<AgentProposal>,
    pub saved_views: Vec<SavedView>,
    pub saved_view_edit: Option<SavedViewEditState>,
    pub mcp: McpSettings,
    pub compose_prefs: ComposePreferences,
    pub inbox_autopilot: emc2_core::InboxAutopilotSettings,
    pub privacy_words: PrivacyWords,
    pub ai_sort: AiSortStatus,
    pub google_configured: bool,
    pub google_client_id: Option<String>,
    pub google_calendar_connect_pending: Option<String>,
    pub agent_grants: Vec<AgentGrantSummary>,
    pub notified_missed_schedule_keys: BTreeSet<String>,
    pub backup_busy: bool,
    pub backup_notice: Option<String>,
    pub backup_error: Option<String>,
    pub backup_preview: Option<BackupPreviewState>,
    pub update_status: emc2_core::updates::UpdateCheckStatus,
    pub key_source_label: String,
    pub profile_mode_label: String,
    pub legacy_import_summary: Option<String>,

    pub theme: ThemeConfig,
    pub notifications: emc2_core::NotificationPreferences,
    pub custom_notification_sound: bool,
    pub notification_audio_busy: bool,
    pub notification_sound_player: Option<rune::Player>,
    pub notification_sound_started_at: Option<std::time::Instant>,
    pub custom_theme_editor: Option<CustomThemeEditorState>,
    pub custom_theme_import: Option<CustomThemeImportState>,
    pub custom_theme_feedback: Option<String>,
    pub custom_theme_delete: Option<String>,
    pub sidebar_open: bool,
    pub sidebar_folded: BTreeSet<String>,
    pub sidebar_heading_hovered: Option<String>,
    pub sidebar_heading_focused: Option<String>,
    pub mobile_sidebar_open: bool,
    pub settings_return_route: Option<NavRoute>,
    pub settings_modal: bool,
    pub reading_layout: ReadingLayout,
    pub frame_inset: FrameInset,
    pub window_controls: WindowControlStyle,
    pub window_controls_right: bool,
    pub window_focused: bool,
    pub route: NavRoute,
    pub inbox_tab: InboxTab,
    pub account_filter: Option<String>,
    pub label_filter: Option<String>,
    pub label_filter_open: bool,
    pub read_filter_open: bool,
    pub relevance_filter_open: bool,
    pub sort_filter_open: bool,
    pub read_filter: ReadFilter,
    pub relevance_filter: RelevanceFilter,
    pub mail_sort: MailSort,
    pub cursor_mail_id: Option<String>,
    pub open_mail_id: Option<String>,
    pub reader_paper_for: Option<String>,
    pub selected_mail_ids: MailSelection,
    pub expanded_thread_ids: BTreeSet<String>,
    pub conversation_expansions: BTreeSet<String>,
    pub conversation_expansion_errors: BTreeMap<String, String>,
    pub invitation_reviewed: BTreeSet<String>,
    /// Messages the user explicitly collapsed while they were the open
    /// (selected) message, which wins over the default expanded state.
    pub collapsed_thread_ids: BTreeSet<String>,
    pub expanded_quote_ids: BTreeSet<String>,
    pub privacy_mode: bool,
    pub remote_images_default: bool,
    pub privacy_session_show_images: bool,
    pub single_click_open: bool,
    pub keyboard_shortcuts_enabled: bool,
    pub undo_send_delay_secs: u64,
    pub reader_toolbar_mode: ReaderToolbarMode,
    pub dialog: Option<DialogKind>,
    pub menu_anchor: Option<MenuAnchor>,
    pub menu_focus_key: Option<String>,
    pub menu_hover_key: Option<String>,
    pub menu_viewport_size: Option<(f32, f32)>,
    pub menu_panel_size: Option<(f32, f32)>,
    pub menu_anchor_point: Option<(f32, f32)>,
    pub close_confirmation_open: bool,
    pub opencode_replace_confirmation: Option<String>,
    pub opencode_setup_saved_id: Option<String>,
    pub today_filter: TodayFilter,
    pub selected_commitment_id: Option<String>,
    pub selected_project_id: Option<String>,
    pub selected_calendar_day: String,
    pub calendar_month_year: (i32, u32),
    pub toasts: Vec<AppToast>,
    pub toast_overflow_expanded: bool,
    pub hovered_toast_ids: BTreeSet<u64>,
    pub focused_toast_ids: BTreeSet<u64>,
    pub toast_pause_remaining_ms: BTreeMap<u64, u32>,
    pub syncing: bool,
    pub sent_sync_pending: bool,
    pub sent_sync_accounts: BTreeSet<String>,
    pub sent_sync_notice_pending: bool,
    pub workspace_coverage_open: bool,
    pub last_sync: Option<i64>,
    pub status_note: Option<String>,
    pub demo_mode: bool,
    pub linux_local_key_fallback: bool,
    pub pending_commands: Vec<BackendCommand>,
    pub mail_mutations: BTreeSet<(String, String)>,
    pub pending_reads: BTreeSet<(String, String)>,
    pub pending_mail_success_notices: BTreeMap<(String, String), String>,
    pub pending_mail_action_commands: BTreeMap<(String, String), BackendCommand>,
    pub pending_mail_undo_specs: BTreeMap<(String, String), PendingUndoCompletion>,
    pub pending_mail_error_styles: BTreeMap<(String, String), MailErrorStyle>,
    pub active_action_scopes: BTreeSet<ActionScope>,
    pub pending_scope_success: BTreeMap<ActionScope, String>,
    pub pending_rename_account: Option<String>,
    pub pending_undo_key: Option<(String, String)>,
    pub forward_preparation: Option<PendingForwardPreparation>,
    pub compose_generation: u64,
    pub(crate) bulk_mail_batch: Option<ActiveBulkMailBatch>,
    pub bulk_mail_outcome: Option<BulkMailOutcome>,
    pub bulk_outcome_open: bool,
    pub bulk_outcome_rows_open: bool,
    pub pending_sends: Vec<PendingSend>,
    pub pending_outbox_cancels: BTreeMap<String, PendingOutboxCancel>,
    pub draft_id_aliases: BTreeMap<(String, String), String>,
    pub outbox_id_aliases: BTreeMap<String, String>,
    pub image_cache: Option<Arc<ImageCache>>,
    pub remote_images: BTreeMap<String, RemoteImageLoad>,
    pub attachment_previews: BTreeSet<String>,
    pub attachment_downloads_busy: BTreeSet<String>,
    pub logo_images: BTreeMap<String, RemoteImageLoad>,
    pub logo_scan_busy: bool,

    /// When set, `now_ms` is deterministic. Demo and headless states set this;
    /// runtime states leave it empty and use UTC time.
    pub fixed_now_ms: Option<i64>,
    search_seen_text: String,
    search_edit_changed_ms: Option<i64>,
    pending_sequence_prefix: Option<String>,
    sequence_started_ms: Option<i64>,
    saved_preferences: Option<ShellPreferenceSnapshot>,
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
        state.labels = dataset.labels;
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
        state.sent_coverage = dataset.workspace.coverage;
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
        let mut state = Self {
            search_edit: TextEdit::new(""),
            search_applied: String::new(),
            search_pending: false,
            search_invalid: None,
            search_typos: false,
            search_options_open: false,
            provider_search: None,
            interaction: InteractionPreferences::default(),
            navigation: NavigationHistory::default(),
            focus_region: ShellRegion::List,
            preference_store: ShellPreferenceStore::memory(),
            command_palette_edit: TextEdit::new(""),
            bulk_snooze_edit: TextEdit::new(""),
            bulk_snooze_error: None,
            settings_filter_edit: TextEdit::new(""),
            contacts_search_edit: TextEdit::new(""),
            compose: None,
            connect_form: ConnectAccountForm::default(),
            offer_times: OfferTimesForm::default(),
            teach_form: None,
            calendar_event_form: None,
            quick_track_edit: TextEdit::new(""),
            outbox_reschedule_edit: TextEdit::new(""),
            privacy_hidden_edit: TextEdit::new(""),
            privacy_visible_edit: TextEdit::new(""),
            signature_edit: TextEdit::new(""),
            template_name_edit: TextEdit::new(""),
            template_body_edit: TextEdit::new(""),
            backup_export_passphrase: TextEdit::new(""),
            backup_export_confirm: TextEdit::new(""),
            backup_import_passphrase: TextEdit::new(""),
            ai_sort_api_key: TextEdit::new(""),
            connection_client_id: TextEdit::new(""),
            connection_client_secret: TextEdit::new(""),
            agent_grant_name: TextEdit::new(""),
            saved_view_name_edit: TextEdit::new(""),
            datetime_picker: None,
            accounts: Vec::new(),
            messages: Vec::new(),
            labels: Vec::new(),
            drafts: Vec::new(),
            outbox: Vec::new(),
            rules: Vec::new(),
            commitments: Vec::new(),
            projects: Vec::new(),
            decisions: Vec::new(),
            sent_coverage: Vec::new(),
            conversation_notes_open: BTreeSet::new(),
            calendar_events: Vec::new(),
            availability_settings: None,
            calendar_offers: Vec::new(),
            google_calendars: Vec::new(),
            google_calendar_windows: Vec::new(),
            calendar_operations: Vec::new(),
            contacts: Vec::new(),
            recent_recipients: Vec::new(),
            contact_import: ContactImportState::default(),
            contact_edit: None,
            proposals: Vec::new(),
            saved_views: Vec::new(),
            saved_view_edit: None,
            mcp: McpSettings {
                enabled: false,
                allow_sending: false,
                token: None,
                endpoint: None,
            },
            compose_prefs: ComposePreferences::default(),
            inbox_autopilot: emc2_core::InboxAutopilotSettings::default(),
            privacy_words: PrivacyWords::default(),
            ai_sort: AiSortStatus::default(),
            google_configured: false,
            google_client_id: None,
            google_calendar_connect_pending: None,
            agent_grants: Vec::new(),
            notified_missed_schedule_keys: BTreeSet::new(),
            backup_busy: false,
            backup_notice: None,
            backup_error: None,
            backup_preview: None,
            update_status: emc2_core::updates::UpdateCheckStatus::Idle,
            key_source_label: "Demo synthetic data".into(),
            profile_mode_label: "Demo profile".into(),
            legacy_import_summary: None,
            theme: ThemeConfig::default(),
            notifications: emc2_core::NotificationPreferences::default(),
            custom_notification_sound: false,
            notification_audio_busy: false,
            notification_sound_player: None,
            notification_sound_started_at: None,
            custom_theme_editor: None,
            custom_theme_import: None,
            custom_theme_feedback: None,
            custom_theme_delete: None,
            sidebar_open: true,
            sidebar_folded: BTreeSet::new(),
            sidebar_heading_hovered: None,
            sidebar_heading_focused: None,
            mobile_sidebar_open: false,
            settings_return_route: None,
            settings_modal: false,
            reading_layout: ReadingLayout::Split,
            frame_inset: FrameInset::Inset,
            window_controls: WindowControlStyle::Mac,
            window_controls_right: false,
            window_focused: true,
            route: NavRoute::default(),
            inbox_tab: InboxTab::Primary,
            account_filter: None,
            label_filter: None,
            label_filter_open: false,
            read_filter_open: false,
            relevance_filter_open: false,
            sort_filter_open: false,
            read_filter: ReadFilter::All,
            relevance_filter: RelevanceFilter::All,
            mail_sort: MailSort::Newest,
            cursor_mail_id: None,
            open_mail_id: None,
            reader_paper_for: None,
            selected_mail_ids: MailSelection::default(),
            expanded_thread_ids: BTreeSet::new(),
            conversation_expansions: BTreeSet::new(),
            conversation_expansion_errors: BTreeMap::new(),
            invitation_reviewed: BTreeSet::new(),
            collapsed_thread_ids: BTreeSet::new(),
            expanded_quote_ids: BTreeSet::new(),
            privacy_mode: false,
            remote_images_default: true,
            privacy_session_show_images: false,
            single_click_open: false,
            keyboard_shortcuts_enabled: true,
            undo_send_delay_secs: 10,
            reader_toolbar_mode: ReaderToolbarMode::CompactOneRow,
            dialog: None,
            menu_anchor: None,
            menu_focus_key: None,
            menu_hover_key: None,
            menu_viewport_size: None,
            menu_panel_size: None,
            menu_anchor_point: None,
            close_confirmation_open: false,
            opencode_replace_confirmation: None,
            opencode_setup_saved_id: None,
            today_filter: TodayFilter::Open,
            selected_commitment_id: None,
            selected_project_id: None,
            selected_calendar_day,
            calendar_month_year,
            toasts: Vec::new(),
            toast_overflow_expanded: false,
            hovered_toast_ids: BTreeSet::new(),
            focused_toast_ids: BTreeSet::new(),
            toast_pause_remaining_ms: BTreeMap::new(),
            syncing: false,
            sent_sync_pending: false,
            sent_sync_accounts: BTreeSet::new(),
            sent_sync_notice_pending: false,
            workspace_coverage_open: false,
            last_sync: None,
            status_note: None,
            demo_mode,
            linux_local_key_fallback: false,
            pending_commands: Vec::new(),
            mail_mutations: BTreeSet::new(),
            pending_reads: BTreeSet::new(),
            pending_mail_success_notices: BTreeMap::new(),
            pending_mail_action_commands: BTreeMap::new(),
            pending_mail_undo_specs: BTreeMap::new(),
            pending_mail_error_styles: BTreeMap::new(),
            active_action_scopes: BTreeSet::new(),
            pending_scope_success: BTreeMap::new(),
            pending_rename_account: None,
            pending_undo_key: None,
            forward_preparation: None,
            compose_generation: 0,
            bulk_mail_batch: None,
            bulk_mail_outcome: None,
            bulk_outcome_open: false,
            bulk_outcome_rows_open: false,
            pending_sends: Vec::new(),
            pending_outbox_cancels: BTreeMap::new(),
            draft_id_aliases: BTreeMap::new(),
            outbox_id_aliases: BTreeMap::new(),
            image_cache: None,
            remote_images: BTreeMap::new(),
            attachment_previews: BTreeSet::new(),
            attachment_downloads_busy: BTreeSet::new(),
            logo_images: BTreeMap::new(),
            logo_scan_busy: false,
            fixed_now_ms,
            search_seen_text: String::new(),
            search_edit_changed_ms: None,
            pending_sequence_prefix: None,
            sequence_started_ms: None,
            saved_preferences: None,
            next_id: 1,
        };
        let location = state.navigation_location();
        state.navigation.entries.push(location);
        state
    }

    fn set_calendar_day_from_now(&mut self, now: i64) {
        let (day, month) = calendar_day(now);
        self.selected_calendar_day = day;
        self.calendar_month_year = month;
    }

    pub fn now_ms(&self) -> i64 {
        self.fixed_now_ms.unwrap_or_else(real_now_ms)
    }

    fn shell_preference_snapshot(&self) -> ShellPreferenceSnapshot {
        ShellPreferenceSnapshot {
            theme: self.theme.clone(),
            notifications: self.notifications.clone(),
            sidebar_open: self.sidebar_open,
            sidebar_folded: self.sidebar_folded.clone(),
            reading_layout: self.reading_layout,
            frame_inset: self.frame_inset,
            privacy_mode: self.privacy_mode,
            remote_images_default: self.remote_images_default,
            single_click_open: self.single_click_open,
            keyboard_shortcuts_enabled: self.keyboard_shortcuts_enabled,
            reader_toolbar_mode: self.reader_toolbar_mode,
            interaction: self.interaction.clone(),
            window_controls: self.window_controls,
            window_controls_right: self.window_controls_right,
        }
    }

    pub fn install_shell_preferences(&mut self, store: ShellPreferenceStore) {
        self.preference_store = store;
        self.load_shell_preferences();
        self.saved_preferences = Some(self.shell_preference_snapshot());
    }

    pub fn load_shell_preferences(&mut self) {
        let store = self.preference_store.clone();
        if let Some(value) = store.get::<bool>("sidebar-open") {
            self.sidebar_open = value;
        }
        if let Some(value) = store.get::<BTreeSet<String>>("sidebar-folded") {
            self.sidebar_folded = value;
        }
        if let Some(value) = store.get::<ReadingLayout>("reading-layout") {
            self.reading_layout = value;
        }
        if let Some(value) = store.get::<FrameInset>("frame-inset") {
            self.frame_inset = value;
        }
        if let Some(value) = store.get::<WindowControlStyle>("window-controls-style") {
            self.window_controls = value;
        }
        if let Some(value) = store.get::<bool>("window-controls-right") {
            self.window_controls_right = value;
        }
        if let Some(value) = store.get::<bool>("privacy-mode") {
            self.privacy_mode = value;
        }
        if let Some(value) = store.get::<bool>("remote-images-default") {
            self.remote_images_default = value;
        }
        if let Some(value) = store.get::<bool>("single-click-open") {
            self.single_click_open = value;
        }
        if let Some(value) = store.get::<bool>("keyboard-shortcuts-enabled") {
            self.keyboard_shortcuts_enabled = value;
        }
        if let Some(value) = store.get::<String>("reader-toolbar-mode") {
            self.reader_toolbar_mode = match value.as_str() {
                "actions-only" => ReaderToolbarMode::ActionsOnly,
                "two-rows" => ReaderToolbarMode::TwoRows,
                _ => ReaderToolbarMode::CompactOneRow,
            };
        }
        if let Some(value) = store.get::<InteractionPreferences>("interaction")
            && value.validate().is_none()
        {
            self.single_click_open = value.opening_single_click;
            self.interaction = value;
        }
        self.interaction.opening_single_click = self.single_click_open;
        if let Some(value) = store.get::<emc2_core::NotificationPreferences>("notifications") {
            self.notifications = value.validated();
            if self.notifications.sound == emc2_core::NotificationSound::Custom {
                self.notifications.sound = emc2_core::NotificationSound::System;
            }
        }
        if let Some(value) = store.get::<String>("appearance") {
            self.theme.appearance = match value.as_str() {
                "dark" => crate::theme::AppearanceMode::Dark,
                "light" => crate::theme::AppearanceMode::Light,
                _ => crate::theme::AppearanceMode::System,
            };
        }
        if let Some(value) = store.get::<String>("density") {
            self.theme.density = match value.as_str() {
                "compact" => crate::theme::Density::Compact,
                _ => crate::theme::Density::Comfortable,
            };
        }
        if let Some(value) = store.get::<f32>("font-scale") {
            self.theme.font_scale = value.clamp(0.85, 1.5);
        }
        if let Some(value) = store.get::<String>("theme-preset")
            && let Some(preset) = crate::theme::ThemePreset::from_stable_id(&value)
        {
            self.theme.preset = preset;
        }
        if let Some(value) = store.get::<String>("accent") {
            self.theme.accent = crate::theme::AccentChoice::ALL
                .into_iter()
                .find(|accent| accent.stable_id() == value)
                .unwrap_or(self.theme.accent);
        }
        if let Some(mut value) = store.get::<Vec<emc2_core::CustomTheme>>("custom-themes") {
            for theme in &mut value {
                let _ = emc2_core::validate_custom_theme(theme);
            }
            value.retain(|theme| emc2_core::validate_custom_theme(&mut theme.clone()).is_ok());
            if emc2_core::validate_theme_library(&value).is_ok() {
                self.theme.custom_themes = value;
            }
        }
        if let Some(value) = store.get::<String>("selected-custom-theme")
            && self
                .theme
                .custom_themes
                .iter()
                .any(|theme| theme.id == value)
        {
            self.theme.selected_custom_theme = Some(value);
        }
        if let Some(value) = store.get::<String>("backdrop") {
            self.theme.backdrop = match value.as_str() {
                "subtle" => crate::theme::BackdropMode::Subtle,
                "glass" => crate::theme::BackdropMode::Glass,
                _ => crate::theme::BackdropMode::Off,
            };
        }
        if let Some(value) = store.get::<f32>("window-opacity") {
            self.theme.window_opacity = value.clamp(0.0, 1.0);
        }
    }

    pub fn notification_delivery_changed(&self) -> bool {
        self.saved_preferences.as_ref().is_some_and(|saved| {
            saved.notifications != self.notifications || saved.privacy_mode != self.privacy_mode
        })
    }

    pub fn persist_shell_preferences_if_changed(&mut self) -> bool {
        self.interaction.opening_single_click = self.single_click_open;
        let snapshot = self.shell_preference_snapshot();
        if self.saved_preferences.as_ref() == Some(&snapshot) {
            return false;
        }
        let store = self.preference_store.clone();
        fn put<T: serde::Serialize>(store: &ShellPreferenceStore, key: &str, value: &T) {
            if let Ok(value) = serde_json::to_value(value) {
                store.set_value_async(key, value);
            }
        }
        put(&store, "sidebar-open", &snapshot.sidebar_open);
        put(&store, "sidebar-folded", &snapshot.sidebar_folded);
        put(&store, "reading-layout", &snapshot.reading_layout);
        put(&store, "frame-inset", &snapshot.frame_inset);
        put(&store, "window-controls-style", &snapshot.window_controls);
        put(
            &store,
            "window-controls-right",
            &snapshot.window_controls_right,
        );
        put(&store, "privacy-mode", &snapshot.privacy_mode);
        put(
            &store,
            "remote-images-default",
            &snapshot.remote_images_default,
        );
        put(&store, "single-click-open", &snapshot.single_click_open);
        put(
            &store,
            "keyboard-shortcuts-enabled",
            &snapshot.keyboard_shortcuts_enabled,
        );
        put(
            &store,
            "reader-toolbar-mode",
            &match snapshot.reader_toolbar_mode {
                ReaderToolbarMode::CompactOneRow => "compact",
                ReaderToolbarMode::ActionsOnly => "actions-only",
                ReaderToolbarMode::TwoRows => "two-rows",
            },
        );
        put(&store, "interaction", &snapshot.interaction);
        put(&store, "notifications", &snapshot.notifications);
        put(
            &store,
            "appearance",
            &match snapshot.theme.appearance {
                crate::theme::AppearanceMode::System => "system",
                crate::theme::AppearanceMode::Dark => "dark",
                crate::theme::AppearanceMode::Light => "light",
            },
        );
        put(
            &store,
            "density",
            &match snapshot.theme.density {
                crate::theme::Density::Comfortable => "comfortable",
                crate::theme::Density::Compact => "compact",
            },
        );
        put(&store, "font-scale", &snapshot.theme.font_scale);
        put(&store, "theme-preset", &snapshot.theme.preset.stable_id());
        put(&store, "accent", &snapshot.theme.accent.stable_id());
        put(&store, "custom-themes", &snapshot.theme.custom_themes);
        put(
            &store,
            "selected-custom-theme",
            &snapshot.theme.selected_custom_theme,
        );
        put(
            &store,
            "backdrop",
            &match snapshot.theme.backdrop {
                crate::theme::BackdropMode::Off => "off",
                crate::theme::BackdropMode::Subtle => "subtle",
                crate::theme::BackdropMode::Glass => "glass",
            },
        );
        put(&store, "window-opacity", &snapshot.theme.window_opacity);
        self.saved_preferences = Some(snapshot);
        true
    }

    pub fn navigation_location(&self) -> NavigationLocation {
        NavigationLocation {
            route: self.route,
            inbox_tab: self.inbox_tab,
            account_filter: self.account_filter.clone(),
            label_filter: self.label_filter.clone(),
            query: self.search_applied.clone(),
            read_filter: self.read_filter,
            relevance_filter: self.relevance_filter,
            mail_sort: self.mail_sort,
            selected_mail_id: self.cursor_mail_id.clone(),
            opened: self.open_mail_id.is_some(),
        }
    }

    fn update_history_selection(&mut self) {
        if self.navigation.entries.is_empty() {
            return;
        }
        let index = self.navigation.index.min(self.navigation.entries.len() - 1);
        self.navigation.index = index;
        self.navigation.entries[index].selected_mail_id = self.cursor_mail_id.clone();
        self.navigation.entries[index].opened = self.open_mail_id.is_some();
    }

    pub fn record_navigation_visit(&mut self, search_edit: bool) {
        let location = self.navigation_location();
        if self.navigation.entries.is_empty() {
            self.navigation.entries.push(location);
            self.navigation.index = 0;
            self.navigation.editing_search = search_edit;
            return;
        }
        let index = self.navigation.index.min(self.navigation.entries.len() - 1);
        self.navigation.index = index;
        if self.navigation.entries[index].same_menu(&location) {
            self.navigation.entries[index].selected_mail_id = location.selected_mail_id;
            self.navigation.entries[index].opened = location.opened;
            return;
        }
        if search_edit && self.navigation.editing_search {
            self.navigation.entries[index] = location;
        } else {
            self.navigation.entries.truncate(index + 1);
            self.navigation.entries.push(location);
            self.navigation.index = self.navigation.entries.len() - 1;
        }
        self.navigation.editing_search = search_edit;
        self.navigation.reader = None;
    }

    pub fn sync_external_navigation(&mut self) {
        let location = self.navigation_location();
        let missing = self.navigation.entries.is_empty();
        let changed = !missing && {
            let index = self.navigation.index.min(self.navigation.entries.len() - 1);
            !self.navigation.entries[index].same_menu(&location)
        };
        if missing || changed {
            self.record_navigation_visit(false);
        } else {
            self.update_history_selection();
        }
    }

    pub fn navigate_to(&mut self, route: NavRoute) {
        if let NavRoute::Settings(section) = route {
            self.open_settings(section);
            return;
        }
        self.route = route;
        self.settings_modal = false;
        if matches!(route, NavRoute::Mail(MailView::Inbox)) {
            self.focus_region = ShellRegion::List;
        }
        self.record_navigation_visit(false);
    }

    pub fn set_account_filter_nav(&mut self, account_id: Option<String>) {
        self.forget_provider_search();
        self.route = NavRoute::Mail(MailView::Inbox);
        self.account_filter =
            account_id.filter(|id| self.accounts.iter().any(|account| account.id == *id));
        self.cursor_mail_id = None;
        self.open_mail_id = None;
        self.record_navigation_visit(false);
    }

    pub fn set_inbox_tab_nav(&mut self, tab: InboxTab) {
        if self.route != NavRoute::Mail(MailView::Inbox) {
            self.route = NavRoute::Mail(MailView::Inbox);
        }
        self.inbox_tab = tab;
        self.record_navigation_visit(false);
    }

    pub fn open_settings(&mut self, section: SettingsSection) {
        if !matches!(self.route, NavRoute::Settings(_)) {
            self.settings_return_route = Some(self.route);
        }
        self.route = NavRoute::Settings(section);
        self.settings_modal = true;
        self.focus_region = ShellRegion::List;
        self.record_navigation_visit(false);
    }

    pub fn close_settings(&mut self) {
        if !self.settings_modal && !matches!(self.route, NavRoute::Settings(_)) {
            return;
        }
        self.route = self
            .settings_return_route
            .unwrap_or(NavRoute::Work(WorkView::Today));
        self.settings_return_route = None;
        self.settings_modal = false;
        self.record_navigation_visit(false);
    }

    fn apply_navigation_location(&mut self, location: &NavigationLocation) {
        self.forget_provider_search();
        self.route = location.route;
        self.inbox_tab = location.inbox_tab;
        self.account_filter = location
            .account_filter
            .clone()
            .filter(|id| self.accounts.iter().any(|account| account.id == *id));
        self.label_filter = location.label_filter.clone();
        self.search_applied = location.query.clone();
        self.search_edit.replace_text(location.query.clone());
        self.search_seen_text = location.query.clone();
        self.search_pending = false;
        self.search_edit_changed_ms = None;
        self.read_filter = location.read_filter;
        self.relevance_filter = location.relevance_filter;
        self.mail_sort = location.mail_sort;
        self.settings_modal = matches!(location.route, NavRoute::Settings(_));
        if !self.settings_modal {
            self.settings_return_route = None;
        }
        let selected_exists = location
            .selected_mail_id
            .as_ref()
            .is_some_and(|id| self.messages.iter().any(|mail| mail.id == *id));
        self.cursor_mail_id = if selected_exists {
            location.selected_mail_id.clone()
        } else {
            None
        };
        self.open_mail_id = if location.opened && selected_exists {
            location.selected_mail_id.clone()
        } else {
            None
        };
        if matches!(location.route, NavRoute::Settings(_)) {
            self.cursor_mail_id = location.selected_mail_id.clone();
            self.open_mail_id = if location.opened {
                location.selected_mail_id.clone()
            } else {
                None
            };
        }
        self.navigation.editing_search = false;
    }

    pub fn can_go_back(&self) -> bool {
        self.open_mail_id.is_some() || self.navigation.index > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.navigation.reader.is_some()
            || self.navigation.index + 1 < self.navigation.entries.len()
    }

    pub fn go_back(&mut self) -> bool {
        if self.open_mail_id.is_some() && !matches!(self.route, NavRoute::Settings(_)) {
            let mut location = self.navigation_location();
            location.opened = true;
            self.navigation.reader = Some(location);
            self.close_reader();
            return true;
        }
        if self.navigation.index == 0 {
            return false;
        }
        self.update_history_selection();
        self.navigation.index -= 1;
        let location = self.navigation.entries[self.navigation.index].clone();
        self.apply_navigation_location(&location);
        self.navigation.reader = None;
        true
    }

    pub fn go_forward(&mut self) -> bool {
        if let Some(location) = self.navigation.reader.clone() {
            self.apply_navigation_location(&location);
            self.navigation.reader = None;
            return true;
        }
        if self.navigation.index + 1 >= self.navigation.entries.len() {
            return false;
        }
        self.update_history_selection();
        self.navigation.index += 1;
        let location = self.navigation.entries[self.navigation.index].clone();
        self.apply_navigation_location(&location);
        true
    }

    pub fn apply_search_text(&mut self, text: String, record_history: bool) {
        self.forget_provider_search();
        let entering = !text.trim().is_empty()
            && (self.search_applied.trim().is_empty() || !matches!(self.route, NavRoute::Mail(_)));
        if entering {
            self.route = NavRoute::Mail(MailView::AllCached);
            self.settings_modal = false;
            self.account_filter = None;
            self.label_filter = None;
            self.read_filter = ReadFilter::All;
            self.relevance_filter = RelevanceFilter::All;
            self.cursor_mail_id = None;
            self.open_mail_id = None;
        }
        self.search_applied = text.clone();
        self.search_seen_text = text;
        self.search_pending = false;
        self.search_edit_changed_ms = None;
        let query = self.search_applied.trim();
        if query.is_empty() {
            self.search_invalid = None;
            self.search_typos = false;
        } else {
            let exact = compile_mail_search(query, &self.accounts, false);
            self.search_invalid = exact.error().map(str::to_string);
            self.search_typos = self.search_invalid.is_none()
                && exact.typo_eligible()
                && !self.messages.iter().any(|mail| exact.matches(mail))
                && {
                    let fuzzy = compile_mail_search(query, &self.accounts, true);
                    self.messages.iter().any(|mail| fuzzy.matches(mail))
                };
        }
        if record_history {
            self.record_navigation_visit(true);
        }
    }

    pub fn open_snooze_dialog(&mut self, mail_id: &str) {
        if self
            .messages
            .iter()
            .find(|mail| mail.id == mail_id)
            .is_some_and(|mail| mail.archived || is_sent(mail))
        {
            return;
        }
        self.dialog = Some(DialogKind::Snooze(mail_id.to_string()));
        self.menu_anchor = None;
        self.menu_focus_key = None;
        self.menu_hover_key = None;
        self.menu_viewport_size = None;
        self.menu_panel_size = None;
        self.menu_anchor_point = None;
        let now = self.now_ms();
        if let Some(until) = self
            .messages
            .iter()
            .find(|mail| mail.id == mail_id)
            .and_then(|mail| mail.snoozed_until)
            .filter(|until| *until > now)
            && let Some(local) = chrono::Local.timestamp_millis_opt(until).single()
        {
            self.command_palette_edit
                .replace_text(local.format("%Y-%m-%dT%H:%M").to_string());
            self.command_palette_edit.focused = true;
        }
    }

    pub fn open_snooze_menu(&mut self, mail_id: &str, anchor: MenuAnchor) {
        self.open_snooze_dialog(mail_id);
        self.menu_anchor = Some(anchor);
    }

    pub fn open_reader_menu(&mut self, mail_id: &str, anchor: MenuAnchor) {
        self.dialog = Some(DialogKind::ReaderMoreMenu(mail_id.to_string()));
        self.menu_anchor = Some(anchor);
        self.menu_focus_key = None;
        self.menu_hover_key = None;
        self.menu_viewport_size = None;
        self.menu_panel_size = None;
        self.menu_anchor_point = None;
    }

    pub fn menu_trigger_anchor(&self) -> Option<MenuAnchor> {
        match &self.menu_anchor {
            Some(MenuAnchor::Trigger(key)) => Some(MenuAnchor::Trigger(key.clone())),
            Some(MenuAnchor::Pointer { return_key, .. }) => {
                Some(MenuAnchor::Trigger(return_key.clone()))
            }
            None => None,
        }
    }

    pub fn clear_menu_state(&mut self) {
        self.menu_anchor = None;
        self.menu_focus_key = None;
        self.menu_hover_key = None;
        self.menu_viewport_size = None;
        self.menu_panel_size = None;
        self.menu_anchor_point = None;
    }

    pub fn close_search_options(&mut self) {
        self.search_options_open = false;
        self.label_filter_open = false;
        self.read_filter_open = false;
        self.relevance_filter_open = false;
        self.sort_filter_open = false;
    }

    pub fn set_search_text_programmatic(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.search_edit.replace_text(text.clone());
        self.apply_search_text(text, false);
    }

    pub fn provider_search_key(account_id: &str, query: &str) -> String {
        format!(
            "{account_id}
{query}"
        )
    }

    pub fn start_provider_search(&mut self, account_id: &str) {
        let query = self.search_applied.clone();
        if query.trim().is_empty() {
            return;
        }
        static NEXT_RUN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let run_id = NEXT_RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let key = Self::provider_search_key(account_id, &query);
        self.provider_search = Some(ProviderSearchState {
            key,
            run_id,
            phase: ProviderSearchPhase::Running,
        });
        self.pending_commands.push(BackendCommand::SearchProvider {
            account_id: account_id.into(),
            query,
            run_id,
        });
    }

    fn forget_provider_search(&mut self) {
        if matches!(
            self.provider_search.as_ref().map(|run| &run.phase),
            Some(ProviderSearchPhase::Running)
        ) {
            self.pending_commands
                .push(BackendCommand::CancelProviderSearch);
        }
        self.provider_search = None;
    }

    pub fn cancel_provider_search(&mut self) {
        if matches!(
            self.provider_search.as_ref().map(|run| &run.phase),
            Some(ProviderSearchPhase::Running)
        ) {
            self.provider_search = None;
            self.pending_commands
                .push(BackendCommand::CancelProviderSearch);
        }
    }

    pub fn clear_search(&mut self) {
        self.set_search_text_programmatic("");
        self.close_search_options();
        self.search_invalid = None;
        self.search_typos = false;
        self.record_navigation_visit(true);
    }

    pub fn poll_shell(&mut self, now_seconds: f32) -> bool {
        let now_ms = (now_seconds * 1000.0) as i64;
        self.request_logo_images();
        let mut changed = false;
        let text = self.search_edit.text.clone();
        if text != self.search_seen_text {
            self.search_seen_text = text;
            self.search_edit_changed_ms = Some(now_ms);
            self.search_pending = true;
            changed = true;
        }
        if self.search_pending
            && self
                .search_edit_changed_ms
                .is_some_and(|edited| now_ms.saturating_sub(edited) >= 120)
        {
            let text = self.search_edit.text.clone();
            self.apply_search_text(text, true);
            changed = true;
        }
        let toast_count = self.toasts.len();
        let wall_now_ms = self.now_ms();
        self.toasts.retain(|toast| {
            toast.kind == ToastKind::Error
                || toast.duration_ms == 0
                || self.toast_pause_remaining_ms.contains_key(&toast.id)
                || wall_now_ms.saturating_sub(toast.created_ms) < i64::from(toast.duration_ms)
        });
        self.hovered_toast_ids
            .retain(|id| self.toasts.iter().any(|toast| toast.id == *id));
        self.focused_toast_ids
            .retain(|id| self.toasts.iter().any(|toast| toast.id == *id));
        self.toast_pause_remaining_ms
            .retain(|id, _| self.toasts.iter().any(|toast| toast.id == *id));
        changed |= self.toasts.len() != toast_count;
        if self.toasts.len() <= 3 && self.toast_overflow_expanded {
            self.toast_overflow_expanded = false;
            changed = true;
        }
        let before = self.navigation_location();
        self.sync_external_navigation();
        changed || self.navigation_location() != before
    }

    pub fn set_toast_hover_pause(&mut self, id: u64, paused: bool) {
        self.set_toast_pause_source(id, paused, true);
    }

    pub fn set_toast_focus_pause(&mut self, id: u64, paused: bool) {
        self.set_toast_pause_source(id, paused, false);
    }

    fn set_toast_pause_source(&mut self, id: u64, active: bool, hover: bool) {
        let was_paused =
            self.hovered_toast_ids.contains(&id) || self.focused_toast_ids.contains(&id);
        if active {
            if hover {
                self.hovered_toast_ids.insert(id);
            } else {
                self.focused_toast_ids.insert(id);
            }
        } else if hover {
            self.hovered_toast_ids.remove(&id);
        } else {
            self.focused_toast_ids.remove(&id);
        }
        let paused = self.hovered_toast_ids.contains(&id) || self.focused_toast_ids.contains(&id);
        let now = self.now_ms();
        if paused && !was_paused {
            if let Some(toast) = self.toasts.iter().find(|toast| toast.id == id) {
                let elapsed = now
                    .saturating_sub(toast.created_ms)
                    .clamp(0, i64::from(toast.duration_ms)) as u32;
                self.toast_pause_remaining_ms
                    .insert(id, toast.duration_ms.saturating_sub(elapsed));
            }
        } else if !paused
            && was_paused
            && let Some(remaining) = self.toast_pause_remaining_ms.remove(&id)
            && let Some(toast) = self.toasts.iter_mut().find(|toast| toast.id == id)
        {
            toast.duration_ms = remaining;
            toast.created_ms = now;
        }
    }

    pub fn visible_inbox_count(&self) -> usize {
        let now = self.now_ms();
        self.messages
            .iter()
            .filter(|mail| self.mail_in_view(mail, MailView::Inbox, now))
            .filter(|mail| {
                self.account_filter
                    .as_ref()
                    .is_none_or(|account| *account == mail.account_id)
            })
            .count()
    }

    pub fn offer_source_info_command(&self, mail_id: &str) -> Option<(String, String)> {
        let mail = self.messages.iter().find(|mail| mail.id == mail_id)?;
        let account = self
            .accounts
            .iter()
            .find(|account| account.id == mail.account_id)?;
        let value = serde_json::json!([
            mail.id,
            mail.account_id,
            account.email,
            mail.remote_id,
            mail.message_id,
            mail.thread_id,
            mail.in_reply_to,
            mail.references,
            mail.address,
            mail.reply_to,
            mail.to,
            mail.cc,
            mail.subject,
            mail.body,
        ]);
        let fingerprint = emc2_core::sha256_hex(value.to_string().as_bytes());
        let header = if mail.direction == Some(emc2_core::MailDirection::Sent) {
            mail.to.as_str()
        } else {
            mail.reply_to.as_deref().unwrap_or(&mail.address)
        };
        let recipient = if let Some(start) = header.rfind('<') {
            let end = header[start + 1..].find('>')?;
            header[start + 1..start + 1 + end].trim().to_string()
        } else {
            header
                .split_whitespace()
                .rfind(|token| token.contains('@'))?
                .trim_matches(|ch| matches!(ch, '<' | '>' | '(' | ')' | ';' | ','))
                .to_string()
        };
        Some((fingerprint, recipient))
    }

    pub fn availability_from_offer_form(&self) -> Result<emc2_core::AvailabilitySettings, String> {
        let form = &self.offer_times;
        let days = form
            .days
            .iter()
            .enumerate()
            .filter_map(|(day, enabled)| enabled.then_some(day as u8))
            .collect::<Vec<_>>();
        let duration_minutes = form
            .duration_minutes
            .text
            .trim()
            .parse::<u32>()
            .map_err(|_| "Meeting length must be between 5 and 480 minutes.".to_string())?;
        let buffer_minutes = form
            .buffer_minutes
            .text
            .trim()
            .parse::<u32>()
            .map_err(|_| "Buffer must be at most 120 minutes.".to_string())?;
        let settings = emc2_core::AvailabilitySettings {
            days,
            start: form.start.text.trim().to_string(),
            end: form.end.text.trim().to_string(),
            duration_minutes,
            buffer_minutes,
            time_zone: form.time_zone.text.trim().to_string(),
        };
        emc2_core::validate_availability_settings(&settings)?;
        Ok(settings)
    }

    pub fn apply_offer_settings_to_form(&mut self) {
        let Some(settings) = self.availability_settings.clone() else {
            return;
        };
        self.offer_times.days = [false; 7];
        for day in settings.days {
            if let Some(enabled) = self.offer_times.days.get_mut(day as usize) {
                *enabled = true;
            }
        }
        self.offer_times.start.replace_text(settings.start);
        self.offer_times.end.replace_text(settings.end);
        self.offer_times
            .duration_minutes
            .replace_text(settings.duration_minutes.to_string());
        self.offer_times
            .buffer_minutes
            .replace_text(settings.buffer_minutes.to_string());
        self.offer_times.time_zone.replace_text(settings.time_zone);
    }

    pub fn snoozed_count(&self) -> usize {
        let now = self.now_ms();
        self.messages
            .iter()
            .filter(|mail| self.mail_in_view(mail, MailView::Snoozed, now))
            .count()
    }

    pub fn handled_count(&self) -> usize {
        let now = self.now_ms();
        self.messages
            .iter()
            .filter(|mail| self.mail_in_view(mail, MailView::Handled, now))
            .count()
    }

    pub fn due_count(&self) -> Option<usize> {
        let now = self.now_ms();
        Some(
            self.commitments
                .iter()
                .filter(|item| {
                    self.account_filter
                        .as_ref()
                        .is_none_or(|account| *account == item.account_id)
                        && !matches!(
                            item.status,
                            CommitmentStatus::Done | CommitmentStatus::Cancelled
                        )
                        && item.follow_up_at.is_some_and(|due| due <= now)
                })
                .count(),
        )
    }

    pub fn account_attention_count(&self) -> usize {
        self.accounts
            .iter()
            .filter(|account| account.error.is_some() || account.sync_failure.is_some())
            .count()
    }

    pub fn toggle_sidebar_fold(&mut self, section: impl Into<String>) {
        let section = section.into();
        if !self.sidebar_folded.remove(&section) {
            self.sidebar_folded.insert(section);
        }
    }

    pub fn cycle_focus_region(&mut self, backwards: bool) {
        use ShellRegion as R;
        let mut regions = Vec::with_capacity(4);
        if self.sidebar_open {
            regions.push(R::Sidebar);
        }
        regions.push(R::Search);
        regions.push(R::List);
        if self.open_mail_id.is_some() && self.reading_layout == ReadingLayout::Split {
            regions.push(R::Reader);
        }
        if regions.is_empty() {
            return;
        }
        let index = regions
            .iter()
            .position(|region| *region == self.focus_region);
        let next = match index {
            Some(index) if backwards => (index + regions.len() - 1) % regions.len(),
            Some(index) => (index + 1) % regions.len(),
            None if backwards => regions.len() - 1,
            None => 0,
        };
        self.focus_region = regions[next];
    }

    pub fn focus_key_for_region(&self) -> &'static str {
        match self.focus_region {
            ShellRegion::Sidebar => "sidebar",
            ShellRegion::Search => "toolbar-search",
            ShellRegion::List => "mail-list-scroll",
            ShellRegion::Reader => "reader-scroll",
        }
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
        if let Some(compose) = &mut self.compose {
            if self.privacy_mode {
                if !compose.body.text.is_empty() {
                    compose.body_revealed = false;
                }
                compose.link_veiled = !compose.link_edit.text.is_empty();
            } else {
                compose.link_veiled = false;
            }
        }
        for key in self.attachment_previews.iter().cloned().collect::<Vec<_>>() {
            self.remote_images.remove(&key);
        }
        self.attachment_previews.clear();
        if !self.attachment_downloads_busy.is_empty() {
            self.attachment_downloads_busy.clear();
            self.pending_commands
                .push(BackendCommand::CancelAllAttachmentDownloads);
        }
        if !self.privacy_mode {
            self.request_logo_images();
        }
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

    pub fn receive_logo_image(&mut self, domain: &str, result: Result<Arc<[u8]>, String>) {
        let ready = result.ok().and_then(|bytes| {
            self.image_cache
                .as_ref()
                .map(|cache| cache.load_scaled(bytes, 36.0, 2.0))
        });
        self.logo_images.insert(
            domain.to_string(),
            ready.map_or(RemoteImageLoad::Failed, RemoteImageLoad::Ready),
        );
    }

    pub fn logo_image(&self, domain: &str) -> Option<&Image> {
        match self.logo_images.get(domain) {
            Some(RemoteImageLoad::Ready(image)) => Some(image),
            _ => None,
        }
    }

    pub fn request_logo_images(&mut self) {
        if self.privacy_mode {
            return;
        }
        let mut seen = BTreeSet::new();
        for mail in self.messages.iter().take(160) {
            let Some(domain) = emc2_mail::logo_domain_for_address(&mail.address) else {
                continue;
            };
            if !seen.insert(domain.clone()) || self.logo_images.contains_key(&domain) {
                continue;
            }
            self.logo_images
                .insert(domain.clone(), RemoteImageLoad::Loading);
            self.pending_commands
                .push(BackendCommand::LoadLogo { domain });
            if seen.len() >= 64 {
                break;
            }
        }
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
        let view = match self.route {
            NavRoute::Mail(view) => view,
            // Mail-list tests and reader overlays can mount mail state without a mail route.
            // Keep the historical inbox projection there while the shell itself defaults to Today.
            _ => MailView::Inbox,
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
            .filter(|mail| self.relevance_filter.matches(mail.relevance))
            .filter(|mail| {
                self.label_filter.as_ref().is_none_or(|label| {
                    let active = label.split_once(':').is_some_and(|(account_id, label_id)| {
                        self.labels.iter().any(|known| {
                            known.account_id == account_id
                                && known.id == label_id
                                && self
                                    .account_filter
                                    .as_ref()
                                    .is_none_or(|account| account == &known.account_id)
                        })
                    });
                    if !active {
                        return true;
                    }
                    let (account_id, label_id) = label.split_once(':').expect("active label");
                    mail.account_id == account_id
                        && mail
                            .label_ids
                            .as_ref()
                            .is_some_and(|labels| labels.iter().any(|item| item == label_id))
                })
            })
            .collect();

        let query = self.search_applied.trim();
        let mut typo_fallback = false;
        if !query.is_empty() {
            let matcher = compile_mail_search(query, &self.accounts, self.search_typos);
            result.retain(|mail| matcher.matches(mail));
            typo_fallback = self.search_typos;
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

    pub fn start_conversation_expansion(&mut self, mail_id: &str) {
        if self.conversation_expansions.contains(mail_id) {
            return;
        }
        let Some(mail) = self
            .messages
            .iter()
            .find(|mail| mail.id == mail_id)
            .cloned()
        else {
            return;
        };
        let can_expand = mail
            .thread_id
            .as_deref()
            .is_some_and(|thread| !thread.is_empty())
            && self
                .accounts
                .iter()
                .find(|account| account.id == mail.account_id)
                .is_some_and(|account| account.provider == Provider::Gmail);
        if !can_expand {
            return;
        }
        self.conversation_expansions.insert(mail.id.clone());
        self.conversation_expansion_errors.remove(&mail.id);
        self.pending_commands
            .push(BackendCommand::ExpandConversation {
                mail_id: mail.id,
                account_id: mail.account_id,
            });
    }

    pub fn finish_conversation_expansion(
        &mut self,
        mail_id: &str,
        account_id: &str,
        result: Result<(), String>,
    ) {
        let Some(mail) = self.messages.iter().find(|mail| mail.id == mail_id) else {
            return;
        };
        if mail.account_id != account_id {
            return;
        }
        self.conversation_expansions.remove(mail_id);
        match result {
            Ok(()) => {
                self.conversation_expansion_errors.remove(mail_id);
            }
            Err(error) => {
                self.conversation_expansion_errors
                    .insert(mail_id.to_string(), error);
            }
        }
    }

    pub fn conversation_for(&self, mail_id: &str) -> Vec<&Mail> {
        let Some(index) = selection_key_index(&self.messages, mail_id) else {
            return Vec::new();
        };
        let target = &self.messages[index];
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

    fn mail_undo_fingerprint(&self, mail_id: &str, account_id: &str) -> Option<String> {
        self.messages
            .iter()
            .find(|mail| mail.id == mail_id && mail.account_id == account_id)
            .and_then(|mail| serde_json::to_vec(mail).ok())
            .map(|bytes| emc2_core::sha256_hex(&bytes))
    }

    fn undo_mail_version_matches(
        &self,
        mail_id: &str,
        account_id: &str,
        fingerprint: &str,
    ) -> bool {
        self.mail_undo_fingerprint(mail_id, account_id).as_deref() == Some(fingerprint)
    }

    fn reject_changed_mail_undo(&mut self) {
        self.push_toast(
            "Undo was not confirmed and was not retried. Refresh mail before acting again. Undo unavailable: the email changed or this action is no longer current.",
            ToastKind::Error,
            None,
        );
    }

    pub fn settings_scope_busy(&self, section: SettingsScopeSection) -> bool {
        self.scope_busy(&ActionScope::Settings(section))
    }

    pub fn background_scope_blocked(&self, scope: &ActionScope) -> bool {
        self.active_action_scopes
            .iter()
            .any(|active| active.conflicts(scope))
    }

    pub fn background_blocks_mail(&self, account_id: &str) -> bool {
        self.active_action_scopes.iter().any(|scope| {
            scope.exclusive()
                || matches!(scope, ActionScope::Accounts)
                || matches!(scope, ActionScope::Account(id) if id == account_id)
        })
    }

    pub fn account_mail_busy(&self, account_id: &str) -> bool {
        self.background_scope_blocked(&ActionScope::Account(account_id.to_string()))
            || self
                .mail_mutations
                .iter()
                .any(|(_, account)| account == account_id)
            || self
                .pending_reads
                .iter()
                .any(|(_, account)| account == account_id)
            || self.bulk_mail_batch.as_ref().is_some_and(|batch| {
                batch
                    .pending
                    .iter()
                    .any(|(_, account)| account == account_id)
            })
    }

    pub fn scope_busy(&self, scope: &ActionScope) -> bool {
        self.background_scope_blocked(scope)
            || (scope.exclusive() && self.mail_work_pending())
            || match scope {
                ActionScope::Accounts => self
                    .accounts
                    .iter()
                    .any(|account| self.account_mail_busy(&account.id)),
                ActionScope::Account(account_id) => self.account_mail_busy(account_id),
                _ => false,
            }
    }

    pub fn mail_work_pending(&self) -> bool {
        self.bulk_mail_batch_pending()
            || !self.mail_mutations.is_empty()
            || !self.pending_reads.is_empty()
    }

    pub fn perform_scoped(&mut self, scope: ActionScope, command: BackendCommand) -> bool {
        if self.scope_busy(&scope) {
            return false;
        }
        self.active_action_scopes.insert(scope.clone());
        self.pending_commands.push(command);
        self.pending_commands
            .push(BackendCommand::FinishActionScope(scope));
        true
    }

    pub fn perform_scoped_with_copy(
        &mut self,
        scope: ActionScope,
        command: BackendCommand,
        success_copy: &str,
    ) -> bool {
        if !self.perform_scoped(scope.clone(), command) {
            return false;
        }
        self.pending_scope_success
            .insert(scope, success_copy.to_string());
        true
    }

    pub fn finish_scoped_action(&mut self, scope: &ActionScope) {
        self.active_action_scopes.remove(scope);
    }

    pub fn mail_mutation_busy(&self, id: &str) -> bool {
        // Electron mailBusy covers draft/send admission, scopes, batch,
        // mutations and pending reads, but not sending itself; Rust drafts
        // admit locally, so there is no admission window to mirror here.
        selection_key_index(&self.messages, id).is_some_and(|index| {
            let mail = &self.messages[index];
            self.background_blocks_mail(&mail.account_id)
                || self.bulk_batch_has_index(index)
                || self.sent_sync_accounts.contains(&mail.account_id)
                || self
                    .pending_reads
                    .contains(&(mail.id.clone(), mail.account_id.clone()))
                || self
                    .mail_mutations
                    .contains(&(mail.id.clone(), mail.account_id.clone()))
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn submit_desired_mail_action(
        &mut self,
        desired: Mail,
        success_notice: Option<&str>,
        undo_spec: Option<PendingUndoCompletion>,
        error_style: MailErrorStyle,
    ) {
        let key = (desired.id.clone(), desired.account_id.clone());
        self.mail_mutations.insert(key.clone());
        if let Some(success_notice) = success_notice {
            self.pending_mail_success_notices
                .insert(key.clone(), success_notice.to_string());
        }
        if let Some(undo_spec) = undo_spec {
            self.pending_mail_undo_specs.insert(key.clone(), undo_spec);
        }
        if error_style != MailErrorStyle::Raw {
            self.pending_mail_error_styles
                .insert(key.clone(), error_style);
        }
        let command = BackendCommand::SaveMail(desired);
        self.pending_mail_action_commands
            .insert(key, command.clone());
        self.pending_commands.push(command);
    }

    fn submit_explicit_mail_action(
        &mut self,
        index: usize,
        action: BulkMailAction,
        success_notice: Option<&str>,
    ) {
        let mail = self.messages[index].clone();
        let key = (mail.id.clone(), mail.account_id.clone());
        self.mail_mutations.insert(key.clone());
        if let Some(success_notice) = success_notice {
            self.pending_mail_success_notices
                .insert(key.clone(), success_notice.to_string());
        }
        let command = BackendCommand::SaveMailBulkAction { mail, action };
        self.pending_mail_action_commands
            .insert(key, command.clone());
        self.pending_commands.push(command);
    }

    pub fn archive_mail(&mut self, id: &str) {
        if self.mail_mutation_busy(id) {
            return;
        }
        let Some(index) = selection_key_index(&self.messages, id) else {
            return;
        };
        if self.messages[index].archived || is_sent(&self.messages[index]) {
            return;
        }
        self.submit_explicit_mail_action(index, BulkMailAction::Archive, Some("Email archived."));
    }

    pub fn mark_handled(&mut self, id: &str) {
        if self.mail_mutation_busy(id) {
            return;
        }
        let Some(index) = selection_key_index(&self.messages, id) else {
            return;
        };
        let mail = &self.messages[index];
        if mail.handled.is_some() || mail.archived || is_sent(mail) {
            return;
        }
        let now = self.now_ms();
        let mut desired = self.messages[index].clone();
        desired.handled = Some(MailHandled {
            at: now,
            by: MailHandledBy::You,
            agent_id: None,
            agent_name: None,
            reason: None,
        });
        self.selected_mail_ids.remove(id);
        self.submit_desired_mail_action(
            desired,
            Some("Marked handled. It stays in your provider's Inbox."),
            Some(PendingUndoCompletion::Handled { previous: None }),
            MailErrorStyle::Raw,
        );
    }

    pub fn unhandle_mail(&mut self, id: &str) {
        if self.mail_mutation_busy(id) {
            return;
        }
        let Some(index) = selection_key_index(&self.messages, id) else {
            return;
        };
        let Some(previous) = self.messages[index].handled.clone() else {
            return;
        };
        let mut desired = self.messages[index].clone();
        desired.handled = None;
        self.submit_desired_mail_action(
            desired,
            Some("Email returned to inbox."),
            Some(PendingUndoCompletion::Handled {
                previous: Some(previous),
            }),
            MailErrorStyle::Raw,
        );
    }

    pub fn toggle_unread(&mut self, id: &str) {
        let Some(unread) = self
            .messages
            .iter()
            .find(|mail| mail.id == id)
            .map(|mail| mail.unread)
        else {
            return;
        };
        self.set_mail_unread(id, !unread);
    }

    pub fn toggle_pin(&mut self, id: &str) {
        if self.mail_mutation_busy(id) {
            return;
        }
        let Some(index) = selection_key_index(&self.messages, id) else {
            return;
        };
        let previous = self.messages[index].pinned;
        let pinned = !previous.unwrap_or(false);
        let mut desired = self.messages[index].clone();
        desired.pinned = pinned.then_some(true);
        self.submit_desired_mail_action(
            desired,
            Some(if pinned {
                "Email pinned."
            } else {
                "Email unpinned."
            }),
            Some(PendingUndoCompletion::Pin { previous }),
            MailErrorStyle::Raw,
        );
    }

    pub fn snooze_mail(&mut self, id: &str, until_ms: i64) {
        if self.mail_mutation_busy(id) {
            return;
        }
        let now = self.now_ms();
        if until_ms < now || until_ms > now + 366 * 86_400_000 {
            return;
        }
        let Some(index) = selection_key_index(&self.messages, id) else {
            return;
        };
        if self.messages[index].archived || is_sent(&self.messages[index]) {
            return;
        }
        let previous = self.messages[index].snoozed_until;
        let mut desired = self.messages[index].clone();
        desired.snoozed_until = Some(until_ms);
        self.selected_mail_ids.remove(id);
        self.submit_desired_mail_action(
            desired,
            Some("Email snoozed."),
            Some(PendingUndoCompletion::Snooze { previous }),
            MailErrorStyle::Raw,
        );
    }

    pub fn move_to_trash(&mut self, id: &str) {
        if self.mail_mutation_busy(id) || self.syncing {
            return;
        }
        let Some(index) = selection_key_index(&self.messages, id) else {
            return;
        };
        if is_trash(&self.messages[index]) {
            return;
        }
        let mail = &self.messages[index];
        let provider = self
            .accounts
            .iter()
            .find(|account| account.id == mail.account_id)
            .map(|account| account.provider);
        if mail.archived && provider != Some(Provider::Gmail) && mail.message_id.is_none() {
            return;
        }
        self.submit_explicit_mail_action(
            index,
            BulkMailAction::Trash,
            Some("Email moved to Trash."),
        );
    }

    fn finish_bulk_batch_if_ready(&mut self) {
        let ready = self
            .bulk_mail_batch
            .as_ref()
            .is_some_and(|batch| batch.pending.is_empty());
        if !ready {
            return;
        }
        let Some(batch) = self.bulk_mail_batch.take() else {
            return;
        };
        let outcome = batch.outcome();
        if outcome
            .results
            .iter()
            .all(|result| result.status == BulkMailItemStatus::Done)
        {
            self.push_toast(
                format!("{} messages updated.", outcome.results.len()),
                ToastKind::Success,
                None,
            );
        } else {
            let done = outcome
                .results
                .iter()
                .filter(|result| result.status == BulkMailItemStatus::Done)
                .count();
            let failed = outcome
                .results
                .iter()
                .filter(|result| result.status == BulkMailItemStatus::Failed)
                .count();
            let unknown = outcome
                .results
                .iter()
                .filter(|result| result.status == BulkMailItemStatus::Unknown)
                .count();
            self.push_toast(
                format!(
                    "{done} done, {failed} failed, {unknown} unknown. Review action results before trying again."
                ),
                ToastKind::Error,
                None,
            );
            self.bulk_outcome_open = false;
            self.bulk_outcome_rows_open = false;
            self.bulk_mail_outcome = Some(outcome);
        }
    }

    fn bulk_result_status(provider_attempted: bool) -> BulkMailItemStatus {
        if provider_attempted {
            BulkMailItemStatus::Unknown
        } else {
            BulkMailItemStatus::Failed
        }
    }

    pub(crate) fn record_bulk_mail_result(
        &mut self,
        mail_id: &str,
        account_id: &str,
        result: &Result<(), String>,
        provider_attempted: bool,
    ) -> bool {
        let key = (mail_id.to_string(), account_id.to_string());
        let Some(batch) = self.bulk_mail_batch.as_mut() else {
            return false;
        };
        if !batch.pending.remove(&key) {
            return false;
        }
        let status = match result {
            Ok(()) => BulkMailItemStatus::Done,
            Err(_) => Self::bulk_result_status(provider_attempted),
        };
        batch.results.insert(key, status);
        self.finish_bulk_batch_if_ready();
        true
    }

    pub fn dismiss_bulk_mail_outcome(&mut self) {
        self.bulk_mail_outcome = None;
    }

    pub fn bulk_mail_batch_pending(&self) -> bool {
        self.bulk_mail_batch
            .as_ref()
            .is_some_and(|batch| !batch.pending.is_empty())
    }

    fn bulk_batch_has_index(&self, index: usize) -> bool {
        self.bulk_mail_batch.as_ref().is_some_and(|batch| {
            let mail = &self.messages[index];
            batch
                .pending
                .contains(&(mail.id.clone(), mail.account_id.clone()))
        })
    }

    pub fn run_bulk_action(
        &mut self,
        keys: &[String],
        action: BulkMailAction,
        until_ms: Option<i64>,
    ) -> usize {
        if self.bulk_mail_batch_pending() || self.syncing {
            return 0;
        }
        let mut targets: Vec<(String, usize)> = Vec::new();
        let mut seen = BTreeSet::new();
        for key in keys {
            let Some(index) = selection_key_index(&self.messages, key) else {
                continue;
            };
            let identity = (
                self.messages[index].id.clone(),
                self.messages[index].account_id.clone(),
            );
            if seen.insert(identity) {
                targets.push((key.clone(), index));
            }
        }
        if targets.is_empty()
            || targets
                .iter()
                .any(|(key, _)| self.selected_mail_mutation_busy(key))
        {
            return 0;
        }

        let now = self.now_ms();
        let mut submitted = Vec::new();
        let mut immediate = BTreeMap::new();
        let mut changed = Vec::new();
        for (_, index) in targets {
            let before = self.messages[index].clone();
            let identity = (before.id.clone(), before.account_id.clone());
            submitted.push(before.clone());
            let mut candidate = before.clone();
            match apply_bulk_mutation(&mut candidate, action, until_ms, now) {
                Err(()) => {
                    immediate.insert(identity, BulkMailItemStatus::Failed);
                }
                Ok(false) if matches!(action, BulkMailAction::Archive | BulkMailAction::Trash) => {
                    // Electron submits explicit archive/trash operations even when the row
                    // already appears to be in that state; only read/inbox-style no-ops are
                    // locally short-circuited.
                    changed.push(candidate);
                }
                Ok(false) => {
                    immediate.insert(identity, BulkMailItemStatus::Done);
                }
                Ok(true) => {
                    changed.push(candidate);
                }
            }
        }
        if submitted.is_empty() {
            return 0;
        }
        self.bulk_mail_outcome = None;
        self.bulk_outcome_open = false;
        self.bulk_outcome_rows_open = false;
        self.bulk_mail_batch = Some(ActiveBulkMailBatch::new(action, submitted, immediate));
        let changed_count = changed.len();
        for mail in &changed {
            self.mail_mutations
                .insert((mail.id.clone(), mail.account_id.clone()));
        }
        match action {
            BulkMailAction::Read | BulkMailAction::Unread => {
                if !changed.is_empty() {
                    let command = BackendCommand::SaveMailReadBatch(changed.clone());
                    for mail in &changed {
                        self.pending_mail_action_commands
                            .insert((mail.id.clone(), mail.account_id.clone()), command.clone());
                    }
                    self.pending_commands.push(command);
                }
            }
            _ => {
                for mail in changed {
                    let command = BackendCommand::SaveMailBulkAction {
                        mail: mail.clone(),
                        action,
                    };
                    self.pending_mail_action_commands
                        .insert((mail.id.clone(), mail.account_id.clone()), command.clone());
                    self.pending_commands.push(command);
                }
            }
        }
        self.finish_bulk_batch_if_ready();
        self.selected_mail_ids.clear();
        changed_count
    }

    pub fn bulk_archive(&mut self) {
        let keys: Vec<String> = self.selected_mail_ids.iter().cloned().collect();
        self.run_bulk_action(&keys, BulkMailAction::Archive, None);
    }

    pub fn bulk_mark_read(&mut self, unread: bool) {
        let keys: Vec<String> = self.selected_mail_ids.iter().cloned().collect();
        self.run_bulk_action(
            &keys,
            if unread {
                BulkMailAction::Unread
            } else {
                BulkMailAction::Read
            },
            None,
        );
    }

    pub fn bulk_set_pin(&mut self, pinned: bool) {
        let keys: Vec<String> = self.selected_mail_ids.iter().cloned().collect();
        self.run_bulk_action(
            &keys,
            if pinned {
                BulkMailAction::Pin
            } else {
                BulkMailAction::Unpin
            },
            None,
        );
    }

    pub fn bulk_toggle_pin(&mut self) {
        let keys: Vec<String> = self.selected_mail_ids.iter().cloned().collect();
        let all_pinned = keys.iter().all(|key| {
            selection_key_index(&self.messages, key)
                .is_some_and(|index| self.messages[index].pinned.unwrap_or(false))
        });
        self.run_bulk_action(
            &keys,
            if all_pinned {
                BulkMailAction::Unpin
            } else {
                BulkMailAction::Pin
            },
            None,
        );
    }

    pub fn open_bulk_snooze_dialog(&mut self, keys: Vec<String>) {
        if keys.is_empty() {
            return;
        }
        self.bulk_snooze_edit.replace_text("");
        self.bulk_snooze_edit.focused = true;
        self.bulk_snooze_error = None;
        self.dialog = Some(DialogKind::BulkSnooze(keys));
    }

    pub fn open_bulk_trash_dialog(&mut self, keys: Vec<String>) {
        if !keys.is_empty() {
            self.dialog = Some(DialogKind::BulkTrash(keys));
        }
    }

    pub fn bulk_restore_inbox(&mut self) {
        let keys: Vec<String> = self.selected_mail_ids.iter().cloned().collect();
        self.run_bulk_action(&keys, BulkMailAction::Inbox, None);
    }

    pub fn bulk_restore_inbox_keys(&mut self, keys: &[String]) -> usize {
        self.run_bulk_action(keys, BulkMailAction::Inbox, None)
    }

    pub fn bulk_snooze_keys(&mut self, keys: &[String], until_ms: i64) -> usize {
        self.run_bulk_action(keys, BulkMailAction::Snooze, Some(until_ms))
    }

    pub fn bulk_trash_keys(&mut self, keys: &[String]) -> usize {
        self.run_bulk_action(keys, BulkMailAction::Trash, None)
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

    fn submit_read_if_actionable(&mut self, index: usize) {
        let identity = (
            self.messages[index].id.clone(),
            self.messages[index].account_id.clone(),
        );
        let read_submit_blocked = self.messages[index].direction == Some(MailDirection::Sent)
            || self.bulk_batch_has_index(index)
            || self.mail_mutations.contains(&identity);
        if self.messages[index].unread
            && !read_submit_blocked
            && !self.pending_reads.contains(&identity)
        {
            self.pending_reads.insert(identity);
            self.pending_commands
                .push(BackendCommand::MarkOpenedMailRead(
                    self.messages[index].clone(),
                ));
        }
    }

    pub fn open_mail(&mut self, id: &str) {
        let conversation = self.conversation_for(id);
        if conversation.is_empty() {
            return;
        }
        let Some(index) = selection_key_index(&self.messages, id) else {
            return;
        };
        let opened_id = self.messages[index].id.clone();
        let conversation_ids: BTreeSet<String> =
            conversation.iter().map(|mail| mail.id.clone()).collect();
        let changing_reader = self.open_mail_id.as_deref() != Some(opened_id.as_str());
        if changing_reader {
            self.expanded_thread_ids.clear();
            self.collapsed_thread_ids.clear();
            self.expanded_quote_ids.clear();
            self.conversation_notes_open.clear();
            self.conversation_expansion_errors.clear();
        }
        self.submit_read_if_actionable(index);
        self.open_mail_id = Some(opened_id);
        self.cursor_mail_id = Some(id.to_string());
        self.expanded_thread_ids
            .retain(|expanded| !conversation_ids.contains(expanded));
        self.collapsed_thread_ids
            .retain(|collapsed| !conversation_ids.contains(collapsed));
        self.request_open_remote_images();
    }

    pub fn select_conversation_mail(&mut self, id: &str) {
        let Some(mail) = self.messages.iter().find(|mail| mail.id == id).cloned() else {
            return;
        };
        self.route = NavRoute::Mail(if mail.direction == Some(MailDirection::Sent) {
            MailView::Sent
        } else if mail.archived {
            MailView::Archive
        } else if mail
            .snoozed_until
            .is_some_and(|until| until > self.now_ms())
        {
            MailView::Snoozed
        } else if mail.handled.is_some() {
            MailView::Handled
        } else {
            MailView::Inbox
        });
        self.inbox_tab = inbox_tab(&mail, &self.rules);
        self.account_filter = None;
        self.label_filter = None;
        self.read_filter = ReadFilter::All;
        self.relevance_filter = RelevanceFilter::All;
        self.search_applied.clear();
        self.search_seen_text.clear();
        self.search_edit.replace_text("");
        self.search_invalid = None;
        self.search_typos = false;
        self.search_pending = false;
        self.open_mail(id);
    }

    pub fn toggle_reader_paper(&mut self, mail_id: &str) {
        if self.reader_paper_for.as_deref() == Some(mail_id) {
            self.reader_paper_for = None;
        } else {
            self.reader_paper_for = Some(mail_id.to_string());
        }
    }

    pub fn close_reader(&mut self) {
        self.open_mail_id = None;
        self.expanded_thread_ids.clear();
        self.collapsed_thread_ids.clear();
        self.expanded_quote_ids.clear();
        self.conversation_notes_open.clear();
        self.conversation_expansion_errors.clear();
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

    fn selected_mail_mutation_busy(&self, key: &str) -> bool {
        self.mail_mutation_busy(key)
    }

    pub fn undo_action_blocked(&self, action: &UndoAction) -> bool {
        if self.syncing || self.dialog.is_some() || self.pending_undo_key.is_some() {
            return true;
        }
        match action {
            UndoAction::Pin {
                mail_id,
                account_id,
                ..
            }
            | UndoAction::Handled {
                mail_id,
                account_id,
                ..
            }
            | UndoAction::Snooze {
                mail_id,
                account_id,
                ..
            } => {
                let _ = account_id;
                self.mail_mutation_busy(mail_id)
            }
            UndoAction::UndoSend { .. } => false,
        }
    }

    pub fn undo_toast(&mut self, toast_id: u64) {
        let Some(index) = self.toasts.iter().position(|toast| toast.id == toast_id) else {
            return;
        };
        let Some(action) = self.toasts[index].undo_action.clone() else {
            self.toasts.remove(index);
            return;
        };
        if self.undo_action_blocked(&action) {
            return;
        }
        self.toasts.remove(index);
        match action {
            UndoAction::Pin {
                mail_id,
                account_id,
                previous,
                fingerprint,
            } => {
                if !self.undo_mail_version_matches(&mail_id, &account_id, &fingerprint) {
                    self.reject_changed_mail_undo();
                    return;
                }
                if let Some(desired) = self
                    .messages
                    .iter()
                    .find(|mail| mail.id == mail_id && mail.account_id == account_id)
                    .cloned()
                {
                    let mut desired = desired;
                    desired.pinned = previous;
                    let key = (desired.id.clone(), desired.account_id.clone());
                    self.submit_desired_mail_action(
                        desired,
                        Some("Local action undone."),
                        None,
                        MailErrorStyle::UndoUnconfirmed,
                    );
                    self.pending_undo_key = Some(key);
                }
            }
            UndoAction::Handled {
                mail_id,
                account_id,
                previous,
                fingerprint,
            } => {
                if !self.undo_mail_version_matches(&mail_id, &account_id, &fingerprint) {
                    self.reject_changed_mail_undo();
                    return;
                }
                if let Some(desired) = self
                    .messages
                    .iter()
                    .find(|mail| mail.id == mail_id && mail.account_id == account_id)
                    .cloned()
                {
                    let mut desired = desired;
                    desired.handled = previous;
                    let key = (desired.id.clone(), desired.account_id.clone());
                    self.submit_desired_mail_action(
                        desired,
                        Some("Local action undone."),
                        None,
                        MailErrorStyle::UndoUnconfirmed,
                    );
                    self.pending_undo_key = Some(key);
                }
            }
            UndoAction::Snooze {
                mail_id,
                account_id,
                previous,
                fingerprint,
            } => {
                if !self.undo_mail_version_matches(&mail_id, &account_id, &fingerprint) {
                    self.reject_changed_mail_undo();
                    return;
                }
                if let Some(desired) = self
                    .messages
                    .iter()
                    .find(|mail| mail.id == mail_id && mail.account_id == account_id)
                    .cloned()
                {
                    let mut desired = desired;
                    desired.snoozed_until = previous;
                    let key = (desired.id.clone(), desired.account_id.clone());
                    self.submit_desired_mail_action(
                        desired,
                        Some("Local action undone."),
                        None,
                        MailErrorStyle::UndoUnconfirmed,
                    );
                    self.pending_undo_key = Some(key);
                }
            }
            UndoAction::UndoSend { outbox_id, .. } => {
                // Cancellation is not confirmed yet. Keep the outbox entry and
                // the source draft closed until OutboxCancelFinished commits
                // the restored canonical draft; otherwise a Submitting or Sent
                // refusal would open a duplicate-send path.
                self.pending_commands
                    .push(BackendCommand::CancelOutbox(outbox_id));
                self.status_note = Some(
                    "Undo requested. The outbox entry stays visible until cancellation is confirmed."
                        .into(),
                );
            }
        }
    }

    pub fn compose_send_frozen(&self) -> bool {
        self.compose.as_ref().is_some_and(ComposeState::send_frozen)
    }

    fn keep_frozen_composer(&self) -> bool {
        if self.compose_send_frozen() {
            return true;
        }
        false
    }

    pub fn open_composer(&mut self, compose: ComposeState) {
        self.compose_generation = self.compose_generation.saturating_add(1);
        self.compose = Some(compose);
    }

    pub fn open_new_compose(&mut self) {
        if self.keep_frozen_composer() {
            self.status_note =
                Some("The current send is being queued; its composer stays open.".into());
            return;
        }
        if self.compose.is_some() {
            self.save_current_draft();
        }
        let account_id = self
            .account_filter
            .clone()
            .filter(|account| self.accounts.iter().any(|item| item.id == *account))
            .or_else(|| self.accounts.first().map(|account| account.id.clone()))
            .unwrap_or_default();
        self.open_composer(ComposeState::new(account_id, ComposeMode::New));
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
        if self.keep_frozen_composer() {
            self.status_note =
                Some("The current send is being queued; its composer stays open.".into());
            return;
        }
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
        self.open_composer(compose);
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
        if self.forward_preparation.is_some()
            || self.compose.is_some()
            || self.mail_mutation_busy(&mail.id)
        {
            return;
        }
        let request_id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.forward_preparation = Some(PendingForwardPreparation {
            request_id,
            mail_id: mail.id.clone(),
            account_id: mail.account_id.clone(),
            remote_id: mail.remote_id.clone(),
            location: self.navigation_location(),
            compose_generation: self.compose_generation,
        });
        self.mail_mutations
            .insert((mail.id.clone(), mail.account_id.clone()));
        self.pending_commands.push(BackendCommand::PrepareForward {
            mail_id: mail.id,
            account_id: mail.account_id,
            request_id,
        });
    }

    pub fn finish_forward_preparation(
        &mut self,
        mail_id: &str,
        account_id: &str,
        request_id: u64,
        result: Result<Draft, String>,
    ) {
        self.mail_mutations
            .remove(&(mail_id.to_string(), account_id.to_string()));
        let Some(request) = self.forward_preparation.clone() else {
            return;
        };
        if request.request_id != request_id
            || request.mail_id != mail_id
            || request.account_id != account_id
        {
            return;
        }
        self.forward_preparation = None;
        let input_still_valid = self
            .accounts
            .iter()
            .any(|account| account.id == request.account_id)
            && self.messages.iter().any(|mail| {
                mail.id == request.mail_id
                    && mail.account_id == request.account_id
                    && mail.remote_id == request.remote_id
            })
            && self.navigation_location() == request.location
            && self.compose_generation == request.compose_generation
            && self.compose.is_none();
        match result {
            Ok(draft) if input_still_valid => {
                self.upsert_draft_snapshot(draft.clone());
                self.open_composer(ComposeState::from_draft(&draft));
            }
            Ok(draft) => {
                self.upsert_draft_snapshot(draft);
                self.status_note = Some(
                    "Forward finished in the background. Check Drafts for recovery. No mail was sent."
                        .into(),
                );
            }
            Err(_) => {
                self.status_note = Some("Forward could not be prepared. No mail was sent.".into());
            }
        }
    }

    pub fn save_current_draft(&mut self) {
        let Some(compose) = self.compose.clone() else {
            return;
        };
        if compose.send_frozen() {
            return;
        }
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
        let formatted = if compose.rich_body || !compose.body.is_plain() {
            match compose_markup(&compose.body.to_html()) {
                Ok(content) => Some(content),
                Err(error) => {
                    if let Some(current) = &mut self.compose {
                        current.save_status = error;
                    }
                    return;
                }
            }
        } else {
            None
        };
        let body = formatted
            .as_ref()
            .map(|content| content.body.clone())
            .unwrap_or_else(|| compose.body.text.clone());
        let html = formatted.map(|content| content.html);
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
            html,
            invitation: existing.as_ref().and_then(|draft| draft.invitation.clone()),
            cc: non_empty_addresses(&compose.cc.text),
            bcc: non_empty_addresses(&compose.bcc.text),
            attachments: existing
                .as_ref()
                .and_then(|draft| draft.attachments.clone()),
            to: split_addresses(&compose.to.text),
            subject: compose.subject.text.clone(),
            body,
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
        if compose.send_frozen() {
            return;
        }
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
        let outbox_id = self.next_local_id("outbox");
        if let Some(current) = &mut self.compose {
            current.send_phase = ComposeSendPhase::PendingAcknowledgement {
                client_outbox_id: outbox_id.clone(),
            };
            current.save_status = "Saving draft and queueing send…".into();
        }
        self.pending_sends.push(PendingSend {
            client_outbox_id: outbox_id.clone(),
            account_id: draft.account_id.clone(),
            client_draft_id: draft.id.clone(),
            source_draft_id: draft.id.clone(),
            source_revision: draft.revision,
            scheduled_for,
            draft: draft.clone(),
            save_error: None,
        });
        self.pending_commands.push(BackendCommand::SendMail {
            outbox_id,
            account_id: draft.account_id.clone(),
            content: draft.content(),
            source_draft_id: draft.id.clone(),
            source_revision: draft.revision,
            schedule_at: scheduled_for,
        });
        self.status_note = Some("Saving draft and queueing send…".into());
    }

    pub fn remember_draft_alias(&mut self, account_id: &str, legacy_id: &str, canonical_id: &str) {
        if legacy_id != canonical_id {
            self.draft_id_aliases.insert(
                (account_id.to_string(), legacy_id.to_string()),
                canonical_id.to_string(),
            );
        }
    }

    pub fn reconcile_draft_alias(&mut self, account_id: &str, legacy_id: &str, canonical_id: &str) {
        self.remember_draft_alias(account_id, legacy_id, canonical_id);
        if legacy_id == canonical_id {
            return;
        }
        if let Some(compose) = &mut self.compose
            && compose.account_id == account_id
            && compose.draft_id.as_deref() == Some(legacy_id)
        {
            compose.draft_id = Some(canonical_id.to_string());
        }
        for pending in &mut self.pending_sends {
            if pending.account_id == account_id && pending.source_draft_id == legacy_id {
                pending.source_draft_id = canonical_id.to_string();
                if pending.draft.id == legacy_id {
                    pending.draft.id = canonical_id.to_string();
                }
            }
        }
        for entry in &mut self.outbox {
            if entry.account_id == account_id && entry.source_draft_id == legacy_id {
                entry.source_draft_id = canonical_id.to_string();
            }
        }
    }

    pub fn reconcile_outbox_alias(&mut self, legacy_id: &str, canonical_id: &str) {
        if legacy_id == canonical_id {
            return;
        }
        self.outbox_id_aliases
            .insert(legacy_id.to_string(), canonical_id.to_string());
        for toast in &mut self.toasts {
            if let Some(UndoAction::UndoSend { outbox_id, .. }) = &mut toast.undo_action
                && outbox_id == legacy_id
            {
                *outbox_id = canonical_id.to_string();
            }
        }
    }

    pub fn reconcile_saved_draft(&mut self, client_draft_id: &str, saved: &Draft) {
        self.reconcile_draft_alias(&saved.account_id, client_draft_id, &saved.id);
        if client_draft_id != saved.id
            && let Some(index) = self
                .drafts
                .iter()
                .position(|draft| draft.id == client_draft_id)
        {
            if self.drafts[index].revision > saved.revision {
                // A newer optimistic edit is already queued. Move it onto the
                // canonical lineage without regressing its content or revision.
                self.drafts[index].id = saved.id.clone();
            } else {
                self.drafts.remove(index);
            }
        }
        match self.drafts.iter().position(|draft| draft.id == saved.id) {
            Some(index) if self.drafts[index].revision <= saved.revision => {
                self.drafts[index] = saved.clone();
            }
            None => self.drafts.push(saved.clone()),
            _ => {}
        }
        for pending in &mut self.pending_sends {
            if pending.account_id == saved.account_id
                && (draft_ids_match(
                    &self.draft_id_aliases,
                    &pending.account_id,
                    client_draft_id,
                    &pending.client_draft_id,
                ) || draft_ids_match(
                    &self.draft_id_aliases,
                    &pending.account_id,
                    &saved.id,
                    &pending.source_draft_id,
                ))
            {
                pending.save_error = None;
            }
        }
        if let Some(compose) = &mut self.compose
            && !compose.send_frozen()
            && compose.account_id == saved.account_id
            && compose.draft_id.as_deref() == Some(saved.id.as_str())
        {
            compose.save_status = "Saved".into();
        }
    }

    pub fn note_draft_save_failure(&mut self, client_draft_id: &str, error: &str) {
        for pending in &mut self.pending_sends {
            if draft_ids_match(
                &self.draft_id_aliases,
                &pending.account_id,
                client_draft_id,
                &pending.client_draft_id,
            ) || draft_ids_match(
                &self.draft_id_aliases,
                &pending.account_id,
                client_draft_id,
                &pending.source_draft_id,
            ) {
                pending.save_error = Some(error.to_string());
            }
        }
        if let Some(compose) = &mut self.compose {
            let matches = compose.draft_id.as_deref().is_some_and(|draft_id| {
                draft_ids_match(
                    &self.draft_id_aliases,
                    &compose.account_id,
                    client_draft_id,
                    draft_id,
                )
            });
            if matches {
                compose.save_status = if compose.send_frozen() {
                    format!("Draft save failed; waiting for send queue result: {error}")
                } else {
                    format!("Not saved: {error}")
                };
            }
        }
    }

    fn upsert_draft_snapshot(&mut self, snapshot: Draft) {
        match self.drafts.iter().position(|draft| draft.id == snapshot.id) {
            Some(index) if self.drafts[index].revision <= snapshot.revision => {
                let send_unknown = self.drafts[index].send_unknown || snapshot.send_unknown;
                self.drafts[index] = Draft {
                    send_unknown,
                    ..snapshot
                };
            }
            None => self.drafts.push(snapshot),
            _ => {}
        }
    }

    fn restore_failed_pending_send(&mut self, pending: PendingSend, error: &str) {
        let mut snapshot = pending.draft.clone();
        snapshot.id = pending.source_draft_id.clone();
        snapshot.revision = pending.source_revision;
        let conflicts = self.drafts.iter().any(|draft| {
            draft.id == snapshot.id
                && draft.revision > snapshot.revision
                && draft.content() != snapshot.content()
        });
        if !conflicts {
            self.upsert_draft_snapshot(snapshot.clone());
        }
        let matches_frozen = self
            .compose
            .as_ref()
            .and_then(ComposeState::pending_outbox_id)
            == Some(pending.client_outbox_id.as_str());
        if matches_frozen && let Some(compose) = &mut self.compose {
            compose.send_phase = ComposeSendPhase::Editing;
            compose.draft_id = Some(snapshot.id.clone());
            compose.account_id = snapshot.account_id.clone();
            compose.in_reply_to = snapshot.in_reply_to.clone();
            compose.thread_id = snapshot.thread_id.clone();
            compose.to.replace_text(snapshot.to.join(", "));
            compose.cc.replace_text(
                snapshot
                    .cc
                    .as_ref()
                    .map(|items| items.join(", "))
                    .unwrap_or_default(),
            );
            compose.bcc.replace_text(
                snapshot
                    .bcc
                    .as_ref()
                    .map(|items| items.join(", "))
                    .unwrap_or_default(),
            );
            compose.show_cc_bcc = snapshot.cc.as_ref().is_some_and(|items| !items.is_empty())
                || snapshot.bcc.as_ref().is_some_and(|items| !items.is_empty());
            compose.subject.replace_text(snapshot.subject.clone());
            compose.body.replace_text(snapshot.body.clone());
            compose.save_status = format!("Not queued: {error}. Exact draft preserved.");
        } else if self.compose.is_none() {
            let mut compose = ComposeState::from_draft(&snapshot);
            compose.save_status = format!("Not queued: {error}. Exact draft preserved.");
            self.open_composer(compose);
        }
    }

    pub fn apply_outbox_enqueue_result(
        &mut self,
        client_outbox_id: &str,
        result: Result<OutboxStatus, String>,
    ) {
        let pending = self
            .pending_sends
            .iter()
            .position(|send| send.client_outbox_id == client_outbox_id)
            .map(|index| self.pending_sends.remove(index));
        match result {
            Ok(status) => {
                if let Some(pending) = pending {
                    self.remember_draft_alias(
                        &status.account_id,
                        &pending.client_draft_id,
                        &status.source_draft_id,
                    );
                    if pending.source_draft_id != status.source_draft_id {
                        self.reconcile_draft_alias(
                            &status.account_id,
                            &pending.source_draft_id,
                            &status.source_draft_id,
                        );
                    }
                    let mut inserted = false;
                    for entry in &mut self.outbox {
                        if entry.id == client_outbox_id
                            || entry.id == status.id
                            || outbox_entry_matches_pending(&self.draft_id_aliases, entry, &pending)
                        {
                            *entry = status.clone();
                            inserted = true;
                        }
                    }
                    if !inserted {
                        self.outbox.push(status.clone());
                    }
                    let mut seen = BTreeSet::new();
                    self.outbox.retain(|entry| seen.insert(entry.id.clone()));
                    self.reconcile_outbox_alias(client_outbox_id, &status.id);

                    let mut reconciled_draft = pending.draft.clone();
                    reconciled_draft.id = status.source_draft_id.clone();
                    reconciled_draft.revision = status.source_revision;
                    self.upsert_draft_snapshot(reconciled_draft.clone());
                    if self
                        .compose
                        .as_ref()
                        .and_then(ComposeState::pending_outbox_id)
                        == Some(client_outbox_id)
                    {
                        self.compose = None;
                    }
                    let undo_action =
                        pending
                            .scheduled_for
                            .is_none()
                            .then(|| UndoAction::UndoSend {
                                outbox_id: status.id.clone(),
                                draft: Box::new(reconciled_draft),
                            });
                    self.push_toast(
                        if pending.scheduled_for.is_some() {
                            "Send scheduled"
                        } else {
                            "Send queued"
                        },
                        ToastKind::Info,
                        undo_action,
                    );
                    self.status_note = Some(if pending.scheduled_for.is_some() {
                        "Send scheduled.".into()
                    } else {
                        "Send queued.".into()
                    });
                } else {
                    let mut inserted = false;
                    for entry in &mut self.outbox {
                        if entry.id == client_outbox_id || entry.id == status.id {
                            *entry = status.clone();
                            inserted = true;
                        }
                    }
                    if !inserted {
                        self.outbox.push(status.clone());
                    }
                    self.reconcile_outbox_alias(client_outbox_id, &status.id);
                }
            }
            Err(error) => {
                self.outbox.retain(|entry| entry.id != client_outbox_id);
                for toast in &mut self.toasts {
                    if matches!(
                        &toast.undo_action,
                        Some(UndoAction::UndoSend { outbox_id, .. })
                            if outbox_id == client_outbox_id
                    ) {
                        toast.undo_action = None;
                    }
                }
                if let Some(pending) = pending {
                    self.restore_failed_pending_send(pending, &error);
                }
            }
        }
    }

    pub fn finish_demo_pending_sends(&mut self) -> bool {
        if !self.demo_mode || self.pending_sends.is_empty() {
            return false;
        }
        let client_ids: Vec<String> = self
            .pending_sends
            .iter()
            .map(|pending| pending.client_outbox_id.clone())
            .collect();
        for client_outbox_id in client_ids {
            let Some(pending) = self
                .pending_sends
                .iter()
                .find(|pending| pending.client_outbox_id == client_outbox_id)
                .cloned()
            else {
                continue;
            };
            let now = self.now_ms();
            let status = OutboxStatus {
                id: pending.client_outbox_id.clone(),
                account_id: pending.account_id.clone(),
                source_draft_id: pending.source_draft_id.clone(),
                source_revision: pending.source_revision,
                state: OutboxState::Pending,
                created_at: now,
                updated_at: now,
                due_at: pending
                    .scheduled_for
                    .unwrap_or_else(|| now + self.undo_send_delay_secs as i64 * 1_000),
                scheduled_for: pending.scheduled_for,
                review: false,
                warning: None,
            };
            self.apply_outbox_enqueue_result(&client_outbox_id, Ok(status));
        }
        true
    }

    pub fn reconcile_canonical_drafts(&mut self, canonical: Vec<Draft>) {
        let mut drafts = canonical;
        for pending in &self.pending_sends {
            let mut matched = false;
            for draft in drafts.iter_mut() {
                let matches = draft.account_id == pending.account_id
                    && (draft_ids_match(
                        &self.draft_id_aliases,
                        &pending.account_id,
                        &draft.id,
                        &pending.source_draft_id,
                    ) || draft_ids_match(
                        &self.draft_id_aliases,
                        &pending.account_id,
                        &draft.id,
                        &pending.client_draft_id,
                    ));
                if matches {
                    matched = true;
                    if draft.revision < pending.source_revision
                        || draft.content() != pending.draft.content()
                    {
                        let id = draft.id.clone();
                        *draft = pending.draft.clone();
                        draft.id = id;
                    }
                }
            }
            if !matched {
                let mut overlay = pending.draft.clone();
                overlay.id = pending.source_draft_id.clone();
                overlay.revision = pending.source_revision;
                drafts.push(overlay);
            }
        }
        self.drafts = drafts;
    }

    pub fn reconcile_canonical_outbox(&mut self, canonical: Vec<OutboxStatus>) {
        let mut outbox = canonical;
        for pending in &self.pending_sends {
            let represented = outbox
                .iter()
                .any(|entry| outbox_entry_matches_pending(&self.draft_id_aliases, entry, pending));
            if represented {
                continue;
            }
            if let Some(local) = self
                .outbox
                .iter()
                .find(|entry| outbox_entry_matches_pending(&self.draft_id_aliases, entry, pending))
                .cloned()
            {
                outbox.push(local);
            }
        }
        self.outbox = outbox;
    }

    pub fn record_outbox_cancel_intent(
        &mut self,
        requested_outbox_id: String,
        open_composer: bool,
    ) -> bool {
        match self.pending_outbox_cancels.entry(requested_outbox_id) {
            std::collections::btree_map::Entry::Occupied(_) => false,
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(PendingOutboxCancel { open_composer });
                true
            }
        }
    }

    pub fn apply_outbox_cancel_result(
        &mut self,
        requested_outbox_id: &str,
        outbox_id: &str,
        result: Result<Draft, String>,
    ) -> Result<OutboxCancelCompletion, String> {
        let intent = self
            .pending_outbox_cancels
            .remove(requested_outbox_id)
            .or_else(|| self.pending_outbox_cancels.remove(outbox_id));
        self.pending_sends.retain(|send| {
            send.client_outbox_id != requested_outbox_id && send.client_outbox_id != outbox_id
        });
        let restored = result?;
        self.outbox
            .retain(|entry| entry.id != requested_outbox_id && entry.id != outbox_id);
        if let Some(existing) = self.drafts.iter_mut().find(|draft| draft.id == restored.id) {
            *existing = restored.clone();
        } else {
            self.drafts.push(restored.clone());
        }
        let open_requested = intent.is_none_or(|intent| intent.open_composer);
        let composer_active = self.compose.is_some();
        let opened_composer = open_requested && !composer_active;
        // A delayed cancellation must not replace a newer composer. When no
        // composer is active, open the restored source exactly once.
        if opened_composer {
            let mut compose = ComposeState::from_draft(&restored);
            compose.save_status = "Recovered unsent draft".into();
            self.open_composer(compose);
        }
        Ok(OutboxCancelCompletion {
            composer_preserved: open_requested && composer_active,
            send_unknown: restored.send_unknown,
            schedule_only: intent.is_some_and(|intent| !intent.open_composer),
        })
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
        if compose.send_frozen() {
            return;
        }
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
        self.teach_form = Some(TeachForm {
            mail_id: mail.id.clone(),
            sender: mail.address.clone(),
            subject: mail.subject.clone(),
            category: mail.category,
            relevance: mail.relevance,
            instruction: TextEdit::new(""),
            apply_existing: false,
        });
        self.dialog = Some(DialogKind::Teach);
    }

    pub fn commit_teach_rule(&mut self) {
        self.commit_teach_rule_with_condition(None);
    }

    pub fn commit_teach_rule_with_condition(&mut self, condition: Option<RuleCondition>) {
        let Some(form) = self.teach_form.clone() else {
            return;
        };
        let now = self.now_ms();
        let Some(source) = self
            .messages
            .iter()
            .find(|mail| mail.id == form.mail_id)
            .cloned()
        else {
            return;
        };
        let instruction = if form.instruction.text.trim().is_empty() {
            "Manually confirmed sender rule.".to_string()
        } else {
            form.instruction.text.trim().to_string()
        };
        let same_rule = |rule: &Rule| {
            rule.account_id.as_deref() == Some(source.account_id.as_str())
                && rule.sender.eq_ignore_ascii_case(&form.sender)
                && rule.condition == condition
        };
        let existing_id = self
            .rules
            .iter()
            .find(|rule| same_rule(rule))
            .map(|rule| rule.id.clone());
        let mut rule = Rule::user(
            existing_id.unwrap_or_else(|| self.next_local_id("rule")),
            form.sender,
            instruction.clone(),
            form.category,
            form.relevance,
        );
        rule.created_at = Some(
            self.rules
                .iter()
                .map(|rule| rule.created_at.unwrap_or(0) + 1)
                .max()
                .unwrap_or(now)
                .max(now),
        );
        rule.account_id = Some(source.account_id.clone());
        rule.condition = condition;
        if !form.apply_existing {
            rule.excluded_mail_ids = Some(
                self.messages
                    .iter()
                    .filter(|mail| mail.account_id == source.account_id)
                    .map(|mail| mail.id.clone())
                    .collect(),
            );
        }
        self.rules.retain(|existing| existing.id != rule.id);
        self.rules.push(rule.clone());
        self.perform_scoped(
            ActionScope::Settings(SettingsScopeSection::Sorting),
            BackendCommand::SaveRule(rule.clone()),
        );
        if form.apply_existing {
            let mut updated = Vec::new();
            for mail in &mut self.messages {
                if emc2_core::matching_rule(mail, &self.rules)
                    .is_some_and(|matched| matched.id == rule.id)
                {
                    mail.category = rule.category;
                    mail.relevance = rule.relevance;
                    mail.reason = instruction.clone();
                    updated.push(mail.clone());
                }
            }
            for mail in updated {
                self.pending_commands.push(BackendCommand::SaveMail(mail));
            }
        }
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

    fn local_now_parts(&self) -> (chrono::NaiveDate, chrono::NaiveTime) {
        let local = chrono::Local
            .timestamp_millis_opt(self.now_ms())
            .single()
            .unwrap_or_else(chrono::Local::now);
        (local.date_naive(), local.time())
    }

    pub(crate) fn datetime_target_value(&self, target: DateTimePickerTarget) -> Option<&str> {
        match target {
            DateTimePickerTarget::EventStartDate => self
                .calendar_event_form
                .as_ref()
                .map(|form| form.start_date.text.as_str()),
            DateTimePickerTarget::EventEndDate => self
                .calendar_event_form
                .as_ref()
                .map(|form| form.end_date.text.as_str()),
            DateTimePickerTarget::EventStartTime => self
                .calendar_event_form
                .as_ref()
                .map(|form| form.start_time.text.as_str()),
            DateTimePickerTarget::EventEndTime => self
                .calendar_event_form
                .as_ref()
                .map(|form| form.end_time.text.as_str()),
            DateTimePickerTarget::SnoozeUntil => Some(self.command_palette_edit.text.as_str()),
            DateTimePickerTarget::BulkSnoozeUntil => Some(self.bulk_snooze_edit.text.as_str()),
            DateTimePickerTarget::OfferFirstDay => Some(self.offer_times.first_day.text.as_str()),
            DateTimePickerTarget::OfferLastDay => Some(self.offer_times.last_day.text.as_str()),
            DateTimePickerTarget::OfferWorkingStart => Some(self.offer_times.start.text.as_str()),
            DateTimePickerTarget::OfferWorkingEnd => Some(self.offer_times.end.text.as_str()),
            DateTimePickerTarget::ComposeSchedule => self
                .compose
                .as_ref()
                .map(|compose| compose.schedule_edit.text.as_str()),
            DateTimePickerTarget::OutboxSchedule => Some(self.outbox_reschedule_edit.text.as_str()),
        }
    }

    fn datetime_target_edit(&mut self, target: DateTimePickerTarget) -> Option<&mut TextEdit> {
        match target {
            DateTimePickerTarget::EventStartDate => self
                .calendar_event_form
                .as_mut()
                .map(|form| &mut form.start_date),
            DateTimePickerTarget::EventEndDate => self
                .calendar_event_form
                .as_mut()
                .map(|form| &mut form.end_date),
            DateTimePickerTarget::EventStartTime => self
                .calendar_event_form
                .as_mut()
                .map(|form| &mut form.start_time),
            DateTimePickerTarget::EventEndTime => self
                .calendar_event_form
                .as_mut()
                .map(|form| &mut form.end_time),
            DateTimePickerTarget::SnoozeUntil => Some(&mut self.command_palette_edit),
            DateTimePickerTarget::BulkSnoozeUntil => Some(&mut self.bulk_snooze_edit),
            DateTimePickerTarget::OfferFirstDay => Some(&mut self.offer_times.first_day),
            DateTimePickerTarget::OfferLastDay => Some(&mut self.offer_times.last_day),
            DateTimePickerTarget::OfferWorkingStart => Some(&mut self.offer_times.start),
            DateTimePickerTarget::OfferWorkingEnd => Some(&mut self.offer_times.end),
            DateTimePickerTarget::ComposeSchedule => self
                .compose
                .as_mut()
                .map(|compose| &mut compose.schedule_edit),
            DateTimePickerTarget::OutboxSchedule => Some(&mut self.outbox_reschedule_edit),
        }
    }

    fn datetime_value_parts(
        target: DateTimePickerTarget,
        value: &str,
    ) -> (Option<chrono::NaiveDate>, Option<chrono::NaiveTime>) {
        match target.kind() {
            DateTimePickerKind::Date => (
                chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok(),
                None,
            ),
            DateTimePickerKind::Time => {
                (None, chrono::NaiveTime::parse_from_str(value, "%H:%M").ok())
            }
            DateTimePickerKind::DateTime | DateTimePickerKind::DateTimeSpace => {
                let separator = if target.kind() == DateTimePickerKind::DateTime {
                    'T'
                } else {
                    ' '
                };
                let mut parts = value.splitn(2, separator);
                let date = parts
                    .next()
                    .and_then(|date| chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok());
                let time = parts
                    .next()
                    .and_then(|time| chrono::NaiveTime::parse_from_str(time, "%H:%M").ok());
                (date, time)
            }
        }
    }

    pub fn toggle_datetime_picker(
        &mut self,
        target: DateTimePickerTarget,
        anchor_key: impl Into<String>,
    ) {
        let anchor_key = anchor_key.into();
        if self
            .datetime_picker
            .as_ref()
            .is_some_and(|picker| picker.target == target && picker.anchor_key == anchor_key)
        {
            self.datetime_picker = None;
            return;
        }
        let (today, _) = self.local_now_parts();
        let value = self.datetime_target_value(target).unwrap_or("").to_string();
        let (date, _) = Self::datetime_value_parts(target, &value);
        let date = date.unwrap_or(today);
        self.datetime_picker = Some(DateTimePickerState {
            target,
            anchor_key,
            month: date.with_day(1).unwrap_or(date),
            focused_date: date,
        });
    }

    pub fn close_datetime_picker(&mut self) {
        self.datetime_picker = None;
    }

    pub fn move_datetime_picker_month(&mut self, delta: i32) {
        let Some(picker) = self.datetime_picker.as_mut() else {
            return;
        };
        let current = picker.month.year() * 12 + picker.month.month() as i32 - 1;
        let next = (current + delta).clamp(0, 9999 * 12 + 11);
        picker.month = chrono::NaiveDate::from_ymd_opt(next / 12, (next % 12 + 1) as u32, 1)
            .unwrap_or(picker.month);
    }

    pub fn datetime_picker_date_allowed(&self, date: chrono::NaiveDate) -> bool {
        let Some(picker) = &self.datetime_picker else {
            return false;
        };
        let (today, _) = self.local_now_parts();
        match picker.target {
            DateTimePickerTarget::EventStartDate => (chrono::NaiveDate::from_ymd_opt(1970, 1, 1)
                .unwrap()
                ..=chrono::NaiveDate::from_ymd_opt(9999, 12, 31).unwrap())
                .contains(&date),
            DateTimePickerTarget::EventEndDate => {
                let start = self
                    .calendar_event_form
                    .as_ref()
                    .and_then(|form| {
                        chrono::NaiveDate::parse_from_str(&form.start_date.text, "%Y-%m-%d").ok()
                    })
                    .unwrap_or(chrono::NaiveDate::from_ymd_opt(1970, 1, 1).unwrap());
                let max = start
                    .checked_add_days(chrono::Days::new(14))
                    .unwrap_or(chrono::NaiveDate::from_ymd_opt(9999, 12, 31).unwrap());
                (start..=max).contains(&date)
            }
            DateTimePickerTarget::OfferLastDay => {
                let first =
                    chrono::NaiveDate::parse_from_str(&self.offer_times.first_day.text, "%Y-%m-%d")
                        .ok();
                first.is_none_or(|first| date >= first)
            }
            DateTimePickerTarget::SnoozeUntil => date >= today,
            DateTimePickerTarget::ComposeSchedule | DateTimePickerTarget::OutboxSchedule => {
                let max = today
                    .checked_add_days(chrono::Days::new(366))
                    .unwrap_or(chrono::NaiveDate::from_ymd_opt(9999, 12, 31).unwrap());
                (today..=max).contains(&date)
            }
            _ => true,
        }
    }

    pub fn move_datetime_picker_date(&mut self, delta_days: i64) {
        let Some(picker) = self.datetime_picker.as_mut() else {
            return;
        };
        let step = delta_days.signum();
        let mut date = picker.focused_date;
        for _ in 0..delta_days.abs() {
            let Some(candidate) = date.checked_add_signed(chrono::Duration::days(step)) else {
                break;
            };
            if !self.datetime_picker_date_allowed(candidate) {
                break;
            }
            date = candidate;
        }
        let Some(picker) = self.datetime_picker.as_mut() else {
            return;
        };
        picker.focused_date = date;
        picker.month = date.with_day(1).unwrap_or(date);
    }

    pub fn move_datetime_picker_date_months(&mut self, delta_months: i32) {
        let Some(picker) = self.datetime_picker.as_ref() else {
            return;
        };
        let date = picker.focused_date;
        let total = date.year() * 12 + date.month() as i32 - 1 + delta_months;
        let Some(month) = chrono::NaiveDate::from_ymd_opt(
            total.div_euclid(12),
            total.rem_euclid(12) as u32 + 1,
            1,
        ) else {
            return;
        };
        let next_month_total = month.year() * 12 + month.month() as i32;
        let Some(following) = chrono::NaiveDate::from_ymd_opt(
            next_month_total.div_euclid(12),
            next_month_total.rem_euclid(12) as u32 + 1,
            1,
        ) else {
            return;
        };
        let month_days = (following - chrono::Duration::days(1)).day();
        let day = date.day().min(month_days);
        let Some(candidate) = month.with_day(day) else {
            return;
        };
        if !self.datetime_picker_date_allowed(candidate) {
            return;
        }
        if let Some(picker) = self.datetime_picker.as_mut() {
            picker.focused_date = candidate;
            picker.month = month;
        }
    }

    pub fn move_datetime_picker_date_to_week_edge(&mut self, end: bool) {
        let Some(picker) = self.datetime_picker.as_ref() else {
            return;
        };
        let weekday = picker.focused_date.weekday().num_days_from_sunday() as i64;
        let delta = if end { 6 - weekday } else { -weekday };
        self.move_datetime_picker_date(delta);
    }

    pub fn choose_focused_datetime_picker_date(&mut self) {
        let Some(date) = self
            .datetime_picker
            .as_ref()
            .map(|picker| picker.focused_date)
        else {
            return;
        };
        self.choose_datetime_picker_date(date);
    }

    pub fn choose_datetime_picker_date(&mut self, date: chrono::NaiveDate) {
        let Some(picker) = self.datetime_picker.clone() else {
            return;
        };
        if !self.datetime_picker_date_allowed(date) {
            return;
        }
        let target = picker.target;
        let value = self.datetime_target_value(target).unwrap_or("").to_string();
        let (_, current_time) = Self::datetime_value_parts(target, &value);
        let (_, now_time) = self.local_now_parts();
        let time = current_time.unwrap_or_else(|| {
            chrono::NaiveTime::from_hms_opt(now_time.hour(), now_time.minute(), 0).unwrap()
        });
        let formatted = match target.kind() {
            DateTimePickerKind::Date => date.format("%Y-%m-%d").to_string(),
            DateTimePickerKind::Time => return,
            DateTimePickerKind::DateTime => {
                format!("{}T{}", date.format("%Y-%m-%d"), time.format("%H:%M"))
            }
            DateTimePickerKind::DateTimeSpace => {
                format!("{} {}", date.format("%Y-%m-%d"), time.format("%H:%M"))
            }
        };
        if let Some(edit) = self.datetime_target_edit(target) {
            edit.replace_text(formatted);
            edit.set_caret(edit.text.len());
        }
        if let Some(current) = self.datetime_picker.as_mut() {
            current.focused_date = date;
        }
        self.finish_datetime_picker_choice(target);
    }

    pub fn choose_datetime_picker_time(&mut self, time: chrono::NaiveTime) {
        let Some(picker) = self.datetime_picker.clone() else {
            return;
        };
        let target = picker.target;
        let value = self.datetime_target_value(target).unwrap_or("").to_string();
        let (current_date, _) = Self::datetime_value_parts(target, &value);
        let (today, _) = self.local_now_parts();
        let date = current_date.unwrap_or(today);
        let formatted = match target.kind() {
            DateTimePickerKind::Time => time.format("%H:%M").to_string(),
            DateTimePickerKind::Date => return,
            DateTimePickerKind::DateTime => {
                format!("{}T{}", date.format("%Y-%m-%d"), time.format("%H:%M"))
            }
            DateTimePickerKind::DateTimeSpace => {
                format!("{} {}", date.format("%Y-%m-%d"), time.format("%H:%M"))
            }
        };
        if let Some(edit) = self.datetime_target_edit(target) {
            edit.replace_text(formatted);
            edit.set_caret(edit.text.len());
        }
        self.finish_datetime_picker_choice(target);
    }

    pub fn move_datetime_target_segment(
        &mut self,
        target: DateTimePickerTarget,
        direction: i32,
    ) -> bool {
        let Some(edit) = self.datetime_target_edit(target) else {
            return false;
        };
        let boundaries: &[usize] = match target.kind() {
            DateTimePickerKind::Date => &[5, 8],
            DateTimePickerKind::Time => &[3],
            DateTimePickerKind::DateTime | DateTimePickerKind::DateTimeSpace => &[5, 8, 11, 14],
        };
        let caret = edit.focus;
        let mut starts = vec![0usize];
        starts.extend_from_slice(boundaries);
        let current = starts
            .iter()
            .rposition(|start| *start <= caret)
            .unwrap_or(0);
        let next = if direction > 0 {
            starts.get(current + 1).copied().unwrap_or(edit.text.len())
        } else {
            starts[current.saturating_sub(1)]
        };
        edit.set_caret(next);
        true
    }

    pub fn step_datetime_target(&mut self, target: DateTimePickerTarget, delta: i32) -> bool {
        let Some(edit) = self.datetime_target_edit(target) else {
            return false;
        };
        let caret = edit.focus;
        let value = edit.text.clone();
        let next = match target.kind() {
            DateTimePickerKind::Date => {
                if target == DateTimePickerTarget::OfferLastDay {
                    let first = self.offer_times.first_day.text.clone();
                    let min = if chrono::NaiveDate::parse_from_str(&first, "%Y-%m-%d").is_ok() {
                        first
                    } else {
                        "1970-01-01".into()
                    };
                    emc2_core::step_date_input_value_bounded(
                        &value,
                        caret,
                        delta,
                        &min,
                        "9999-12-31",
                    )
                } else if target == DateTimePickerTarget::OfferFirstDay {
                    emc2_core::step_date_input_value(&value, caret, delta)
                } else {
                    None
                }
            }
            DateTimePickerKind::Time => emc2_core::step_time_input_value(&value, caret, delta),
            DateTimePickerKind::DateTime => {
                let min = chrono::Local
                    .timestamp_millis_opt(self.now_ms())
                    .single()
                    .map(|time| time.format("%Y-%m-%dT%H:%M").to_string())
                    .unwrap_or_default();
                emc2_core::step_datetime_input_value(&value, caret, delta, &min)
            }
            DateTimePickerKind::DateTimeSpace => {
                let as_datetime = value.replacen(' ', "T", 1);
                let min = chrono::Local
                    .timestamp_millis_opt(self.now_ms() + 60_000)
                    .single()
                    .map(|time| time.format("%Y-%m-%dT%H:%M").to_string())
                    .unwrap_or_default();
                emc2_core::step_datetime_input_value(&as_datetime, caret, delta, &min).map(|next| {
                    let timestamp = chrono::NaiveDateTime::parse_from_str(&next, "%Y-%m-%dT%H:%M")
                        .ok()
                        .and_then(|naive| chrono::Local.from_local_datetime(&naive).earliest())
                        .map(|time| time.timestamp_millis());
                    if timestamp.is_some_and(|at| at > self.now_ms() + 366 * 86_400_000) {
                        value.clone()
                    } else {
                        next.replacen('T', " ", 1)
                    }
                })
            }
        };
        let Some(next) = next else { return false };
        let Some(edit) = self.datetime_target_edit(target) else {
            return false;
        };
        edit.replace_text(next);
        edit.set_caret(caret.min(edit.text.len()));
        if matches!(
            target,
            DateTimePickerTarget::OfferFirstDay | DateTimePickerTarget::OfferLastDay
        ) {
            self.offer_times.preview_offer_id = None;
            self.offer_times.selected.clear();
        }
        true
    }

    fn finish_datetime_picker_choice(&mut self, target: DateTimePickerTarget) {
        if matches!(
            target,
            DateTimePickerTarget::EventStartDate | DateTimePickerTarget::EventStartTime
        ) {
            self.move_calendar_event_start();
        }
        if matches!(
            target,
            DateTimePickerTarget::OfferFirstDay | DateTimePickerTarget::OfferLastDay
        ) {
            self.offer_times.preview_offer_id = None;
            self.offer_times.selected.clear();
        }
        self.datetime_picker = None;
    }

    fn normalize_calendar_event_form_account(&mut self) {
        if let Some(form) = self.calendar_event_form.as_mut() {
            form.lost_account = form.account_id.as_deref().is_some_and(|account_id| {
                !self.accounts.iter().any(|account| account.id == account_id)
            });
            if form.lost_account {
                form.account_id = None;
                form.baseline.account_id.clear();
            }
        }
    }

    pub fn open_new_calendar_event(&mut self) {
        let fields = blank_event_fields(self.now_ms(), Some(&self.selected_calendar_day), "");
        self.calendar_event_form = Some(CalendarEventForm::new(
            fields,
            uuid::Uuid::new_v4().to_string(),
            None,
            None,
        ));
        self.dialog = Some(DialogKind::CalendarEventEditor);
    }

    pub fn open_calendar_event_editor(&mut self, event_id: &str) {
        let Some(event) = self
            .calendar_events
            .iter()
            .find(|event| event.id == event_id)
            .cloned()
        else {
            return;
        };
        self.calendar_event_form = Some(CalendarEventForm::new(
            event_fields(&event),
            uuid::Uuid::new_v4().to_string(),
            Some(event.id.clone()),
            Some(event.revision),
        ));
        self.normalize_calendar_event_form_account();
        self.dialog = Some(DialogKind::CalendarEventEditor);
    }

    pub fn open_meeting_dialog(&mut self, mail_id: &str) {
        let Some(mail) = self
            .messages
            .iter()
            .find(|mail| mail.id == mail_id)
            .cloned()
        else {
            return;
        };
        let own = self
            .accounts
            .iter()
            .map(|account| account.email.clone())
            .collect::<Vec<_>>();
        self.calendar_event_form = Some(CalendarEventForm::new(
            meeting_fields(&mail, &own, self.now_ms()),
            uuid::Uuid::new_v4().to_string(),
            None,
            None,
        ));
        self.normalize_calendar_event_form_account();
        self.dialog = Some(DialogKind::CalendarEventEditor);
    }

    pub fn move_calendar_event_field_segment(
        &mut self,
        target: CalendarEventStepTarget,
        direction: i32,
    ) -> bool {
        let Some(form) = self.calendar_event_form.as_mut() else {
            return false;
        };
        let (edit, boundaries) = match target {
            CalendarEventStepTarget::StartDate => (&mut form.start_date, &[5, 8][..]),
            CalendarEventStepTarget::EndDate => (&mut form.end_date, &[5, 8][..]),
            CalendarEventStepTarget::StartTime => (&mut form.start_time, &[3][..]),
            CalendarEventStepTarget::EndTime => (&mut form.end_time, &[3][..]),
        };
        let caret = edit.focus;
        let mut starts = vec![0usize];
        starts.extend_from_slice(boundaries);
        let current = starts
            .iter()
            .rposition(|start| *start <= caret)
            .unwrap_or(0);
        let next = if direction > 0 {
            starts.get(current + 1).copied().unwrap_or(edit.text.len())
        } else {
            starts[current.saturating_sub(1)]
        };
        edit.set_caret(next);
        true
    }

    pub fn step_calendar_event_field(
        &mut self,
        target: CalendarEventStepTarget,
        delta: i32,
    ) -> bool {
        let mut move_start = false;
        if let Some(form) = self.calendar_event_form.as_mut() {
            let current_start_date = form.start_date.text.clone();
            let (edit, date, time) = match target {
                CalendarEventStepTarget::StartDate => (&mut form.start_date, true, false),
                CalendarEventStepTarget::StartTime => (&mut form.start_time, false, true),
                CalendarEventStepTarget::EndDate => (&mut form.end_date, true, false),
                CalendarEventStepTarget::EndTime => (&mut form.end_time, false, true),
            };
            let caret = edit.focus;
            let next = if date {
                let start_date = current_start_date.clone();
                let (min, max) = if matches!(target, CalendarEventStepTarget::EndDate) {
                    let min = if chrono::NaiveDate::parse_from_str(&start_date, "%Y-%m-%d").is_ok()
                    {
                        start_date.clone()
                    } else {
                        "1970-01-01".to_string()
                    };
                    let max = emc2_core::add_days_to_date(&min, 14)
                        .unwrap_or_else(|| "9999-12-31".to_string());
                    (min, max)
                } else {
                    ("1970-01-01".to_string(), "9999-12-31".to_string())
                };
                emc2_core::step_date_input_value_bounded(&edit.text, caret, delta, &min, &max)
            } else if time {
                emc2_core::step_time_input_value(&edit.text, caret, delta)
            } else {
                None
            };
            if let Some(next) = next {
                edit.replace_text(next);
                edit.set_caret(caret.min(edit.text.len()));
                move_start = matches!(
                    target,
                    CalendarEventStepTarget::StartDate | CalendarEventStepTarget::StartTime
                );
            }
        }
        if move_start {
            self.move_calendar_event_start();
        }
        true
    }

    pub fn move_calendar_event_start(&mut self) {
        if let Some(form) = self.calendar_event_form.as_mut() {
            let start_date = form.start_date.text.clone();
            let start_time = form.start_time.text.clone();
            let mut before = form.fields();
            before.start_date = form.start_anchor_date.clone();
            before.start_time = form.start_anchor_time.clone();
            let fields = move_event_start(&before, &start_date, &start_time);
            form.end_date.replace_text(fields.end_date);
            form.end_time.replace_text(fields.end_time);
            let date_valid = chrono::NaiveDate::parse_from_str(&start_date, "%Y-%m-%d").is_ok();
            let time_valid = chrono::NaiveTime::parse_from_str(&start_time, "%H:%M").is_ok();
            if date_valid && (form.all_day || time_valid) {
                form.start_anchor_date = start_date;
                form.start_anchor_time = start_time;
            }
        }
    }

    pub fn save_calendar_event_form(&mut self) {
        let Some(form) = self.calendar_event_form.clone() else {
            return;
        };
        let input = match event_input(&form.fields()) {
            Ok(input) => input,
            Err(error) => {
                if let Some(form) = self.calendar_event_form.as_mut() {
                    form.error = Some(error);
                }
                return;
            }
        };
        if input
            .account_id
            .as_deref()
            .is_some_and(|account_id| !self.accounts.iter().any(|account| account.id == account_id))
        {
            if let Some(form) = self.calendar_event_form.as_mut() {
                form.error = Some("Choose a connected account.".into());
            }
            return;
        }
        if let Some(source_mail_id) = input.source_mail_id.as_deref() {
            let source = self.messages.iter().find(|mail| mail.id == source_mail_id);
            let source_account = source.map(|mail| mail.account_id.as_str()).or_else(|| {
                form.event_id.as_deref().and_then(|id| {
                    self.calendar_events
                        .iter()
                        .find(|event| event.id == id)
                        .and_then(|event| event.account_id.as_deref())
                })
            });
            if source.is_none()
                && form.event_id.as_deref().and_then(|id| {
                    self.calendar_events
                        .iter()
                        .find(|event| event.id == id)
                        .and_then(|event| event.source_mail_id.as_deref())
                }) != Some(source_mail_id)
            {
                if let Some(form) = self.calendar_event_form.as_mut() {
                    form.error = Some("The linked email is no longer available.".into());
                }
                return;
            }
            if input.account_id.as_deref() != source_account {
                if let Some(form) = self.calendar_event_form.as_mut() {
                    form.error = Some("The linked email belongs to another account.".into());
                }
                return;
            }
        }
        let attendees = input
            .attendees
            .iter()
            .map(|email| CalendarPerson {
                email: email.clone(),
                name: None,
                response: None,
                self_person: None,
                organizer: None,
            })
            .collect::<Vec<_>>();
        let now = self.now_ms();
        let next = if let Some(event_id) = form.event_id.as_deref() {
            let Some(existing) = self
                .calendar_events
                .iter()
                .find(|event| event.id == event_id)
                .cloned()
            else {
                if let Some(form) = self.calendar_event_form.as_mut() {
                    form.error = Some("Event not found.".into());
                }
                return;
            };
            if existing.work_session.is_some()
                || existing.source != emc2_core::CalendarEventSource::Local
            {
                if let Some(form) = self.calendar_event_form.as_mut() {
                    form.error = Some("Edit synced events in their own calendar.".into());
                }
                return;
            }
            if existing.uid.is_some() && input.account_id != existing.account_id {
                if let Some(form) = self.calendar_event_form.as_mut() {
                    form.error = Some("An invited event cannot change accounts.".into());
                }
                return;
            }
            CalendarEvent {
                title: input.title.clone(),
                start: input.start.clone(),
                end: input.end.clone(),
                all_day: input.all_day,
                account_id: input.account_id.clone(),
                location: input.location.clone(),
                description: input.description.clone(),
                meet_link: input.meet_link.clone(),
                attendees,
                source_mail_id: input.source_mail_id.clone(),
                revision: existing.revision + 1,
                updated_at: now,
                ..existing
            }
        } else {
            CalendarEvent {
                id: form.creation_id.clone(),
                source: emc2_core::CalendarEventSource::Local,
                title: input.title.clone(),
                start: input.start.clone(),
                end: input.end.clone(),
                all_day: input.all_day,
                account_id: input.account_id.clone(),
                location: input.location.clone(),
                description: input.description.clone(),
                meet_link: input.meet_link.clone(),
                attendees,
                source_mail_id: input.source_mail_id.clone(),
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
                revision: 1,
                updated_at: now,
                work_session: None,
            }
        };
        if let Some(index) = self
            .calendar_events
            .iter()
            .position(|event| event.id == next.id)
        {
            self.calendar_events[index] = next.clone();
        } else {
            self.calendar_events.push(next.clone());
        }
        self.pending_commands
            .push(BackendCommand::SaveCalendarEvent(next));
        self.calendar_event_form = None;
        self.dialog = None;
        self.status_note = Some("Calendar event saved locally.".into());
    }

    pub fn delete_calendar_event_from_form(&mut self) {
        let Some(form) = self.calendar_event_form.clone() else {
            return;
        };
        let (Some(event_id), Some(revision)) = (form.event_id, form.revision) else {
            return;
        };
        self.calendar_events.retain(|event| event.id != event_id);
        self.pending_commands
            .push(BackendCommand::DeleteCalendarEvent { event_id, revision });
        self.calendar_event_form = None;
        self.dialog = None;
        self.status_note = Some("Calendar event deleted locally.".into());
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

    pub fn open_new_contact(&mut self) {
        let account_id = self
            .account_filter
            .clone()
            .filter(|id| self.accounts.iter().any(|account| account.id == *id))
            .or_else(|| self.accounts.first().map(|account| account.id.clone()))
            .unwrap_or_default();
        let mut edit = ContactEditState {
            kind: ContactEditKind::New,
            account_id,
            name: TextEdit::new(""),
            email: TextEdit::new(""),
            account_open: false,
        };
        edit.name.focused = true;
        self.contact_edit = Some(edit);
    }

    pub fn open_contact_edit(&mut self, id: &str) {
        let Some(contact) = self.contacts.iter().find(|contact| contact.id == id) else {
            return;
        };
        let mut edit = ContactEditState {
            kind: ContactEditKind::Edit(contact.id.clone()),
            account_id: contact.account_id.clone(),
            name: TextEdit::new(""),
            email: TextEdit::new(""),
            account_open: false,
        };
        edit.name.replace_text(contact.name.clone());
        edit.email.replace_text(contact.email.clone());
        self.contact_edit = Some(edit);
    }

    pub fn current_saved_view_definition(&self) -> Option<SavedViewDefinition> {
        let NavRoute::Mail(view) = self.route else {
            return None;
        };
        let view = match view {
            MailView::Inbox => SavedViewKind::Inbox,
            MailView::Snoozed => SavedViewKind::Snoozed,
            MailView::Handled => SavedViewKind::Handled,
            MailView::Archive => SavedViewKind::Archive,
            MailView::Sent => SavedViewKind::Sent,
            MailView::AllCached => SavedViewKind::All,
            MailView::Drafts => SavedViewKind::Drafts,
            MailView::Scheduled | MailView::Trash => return None,
        };
        Some(SavedViewDefinition {
            view,
            tab: self.inbox_tab,
            query: self.search_applied.clone(),
            account_filter: self.account_filter.clone().unwrap_or_else(|| "all".into()),
            label_filter: self.label_filter.clone().unwrap_or_else(|| "all".into()),
            read_filter: self.read_filter,
            relevance_filter: match self.relevance_filter {
                RelevanceFilter::All => emc2_core::RelevanceFilter::All,
                RelevanceFilter::Low => emc2_core::RelevanceFilter::One,
                RelevanceFilter::Medium => emc2_core::RelevanceFilter::Two,
                RelevanceFilter::High => emc2_core::RelevanceFilter::Three,
            },
            sort: match self.mail_sort {
                MailSort::Newest => SavedViewSort::Newest,
                MailSort::Oldest => SavedViewSort::Oldest,
                MailSort::Relevance => SavedViewSort::Relevance,
            },
        })
    }

    pub fn can_save_current_view(&self) -> bool {
        self.current_saved_view_definition()
            .is_some_and(|definition| {
                emc2_core::valid_saved_view_definition(&definition)
                    && (!definition.query.trim().is_empty()
                        || definition.account_filter != "all"
                        || definition.label_filter != "all"
                        || definition.read_filter != ReadFilter::All
                        || definition.relevance_filter != emc2_core::RelevanceFilter::All
                        || definition.sort != SavedViewSort::Newest)
            })
    }

    pub fn open_saved_view_create(&mut self) {
        let Some(definition) = self.current_saved_view_definition() else {
            return;
        };
        if !self.can_save_current_view() {
            return;
        }
        self.saved_view_edit = Some(SavedViewEditState {
            kind: SavedViewEditKind::Create,
            view_id: None,
            revision: 0,
            definition: Some(definition),
        });
        self.saved_view_name_edit.replace_text("");
        self.dialog = Some(DialogKind::SavedViewEditor);
    }

    pub fn open_saved_view_rename(&mut self, view_id: &str) {
        let Some(view) = self
            .saved_views
            .iter()
            .find(|view| view.id == view_id)
            .cloned()
        else {
            return;
        };
        self.saved_view_edit = Some(SavedViewEditState {
            kind: SavedViewEditKind::Rename,
            view_id: Some(view.id),
            revision: view.revision,
            definition: None,
        });
        self.saved_view_name_edit.replace_text(view.name);
        self.dialog = Some(DialogKind::SavedViewEditor);
    }

    pub fn open_saved_view_delete(&mut self, view_id: &str) {
        let Some(view) = self
            .saved_views
            .iter()
            .find(|view| view.id == view_id)
            .cloned()
        else {
            return;
        };
        self.saved_view_edit = Some(SavedViewEditState {
            kind: SavedViewEditKind::Delete,
            view_id: Some(view.id),
            revision: view.revision,
            definition: None,
        });
        self.saved_view_name_edit.replace_text(view.name);
        self.dialog = Some(DialogKind::SavedViewEditor);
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
        let any_account = account_filter.is_empty() || account_filter == "all";
        if !any_account
            && !self
                .accounts
                .iter()
                .any(|account| account.id == account_filter || account.email == account_filter)
        {
            self.status_note = Some("The saved account or label is no longer available.".into());
            return;
        }
        let label_filter = view.definition.label_filter.trim();
        let any_label = label_filter.is_empty() || label_filter == "all";
        if !any_label {
            let label_available = self.labels.iter().any(|label| {
                format!("{}:{}", label.account_id, label.id) == label_filter
                    && (any_account || account_filter == label.account_id)
            });
            if !label_available {
                self.status_note =
                    Some("The saved account or label is no longer available.".into());
                return;
            }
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
        self.apply_search_text(view.definition.query.clone(), false);
        self.account_filter = (!any_account).then(|| account_filter.to_string());
        self.label_filter = (!any_label).then(|| label_filter.to_string());
        self.read_filter = view.definition.read_filter;
        self.relevance_filter = match view.definition.relevance_filter {
            emc2_core::RelevanceFilter::All => RelevanceFilter::All,
            emc2_core::RelevanceFilter::One => RelevanceFilter::Low,
            emc2_core::RelevanceFilter::Two => RelevanceFilter::Medium,
            emc2_core::RelevanceFilter::Three => RelevanceFilter::High,
        };
        self.mail_sort = match view.definition.sort {
            SavedViewSort::Newest => MailSort::Newest,
            SavedViewSort::Oldest => MailSort::Oldest,
            SavedViewSort::Relevance => MailSort::Relevance,
        };
        self.close_reader();
        self.selected_mail_ids.clear();
        self.record_navigation_visit(false);
    }

    pub fn set_mail_unread(&mut self, mail_id: &str, unread: bool) {
        if self.mail_mutation_busy(mail_id) {
            return;
        }
        if !unread {
            if let Some(index) = selection_key_index(&self.messages, mail_id) {
                self.submit_read_if_actionable(index);
            }
            return;
        }
        let Some(index) = selection_key_index(&self.messages, mail_id) else {
            return;
        };
        if is_sent(&self.messages[index]) || self.messages[index].unread {
            return;
        }
        let mut requested = self.messages[index].clone();
        requested.unread = true;
        let key = (requested.id.clone(), requested.account_id.clone());
        self.mail_mutations.insert(key.clone());
        let command = BackendCommand::SaveMail(requested);
        self.pending_mail_action_commands
            .insert(key, command.clone());
        self.pending_commands.push(command);
    }

    pub fn restore_mail_to_inbox(&mut self, mail_id: &str) {
        if self.mail_mutation_busy(mail_id) {
            return;
        }
        let Some(index) = selection_key_index(&self.messages, mail_id) else {
            return;
        };
        let mail = &self.messages[index];
        if is_sent(mail) || (!mail.archived && !is_trash(mail)) {
            return;
        }
        self.submit_explicit_mail_action(index, BulkMailAction::Inbox, None);
    }

    pub fn unsnooze_mail(&mut self, mail_id: &str) {
        if self.mail_mutation_busy(mail_id) {
            return;
        }
        let Some(index) = selection_key_index(&self.messages, mail_id) else {
            return;
        };
        let Some(previous) = self.messages[index].snoozed_until else {
            return;
        };
        let mut desired = self.messages[index].clone();
        desired.snoozed_until = None;
        self.submit_desired_mail_action(
            desired,
            Some("Email returned to inbox."),
            Some(PendingUndoCompletion::Snooze {
                previous: Some(previous),
            }),
            MailErrorStyle::Raw,
        );
    }

    pub fn toggle_cursor_selection(&mut self) {
        let Some(id) = self.cursor_mail_id.clone() else {
            return;
        };
        if !self.selected_mail_ids.remove(&id) {
            self.selected_mail_ids.insert(id);
        }
    }

    pub fn toggle_density(&mut self) {
        self.theme.density = match self.theme.density {
            crate::theme::Density::Comfortable => crate::theme::Density::Compact,
            crate::theme::Density::Compact => crate::theme::Density::Comfortable,
        };
    }

    pub fn advance_inbox_tab(&mut self) {
        use InboxTab as T;
        const TABS: [T; 6] = [
            T::Primary,
            T::Social,
            T::Promotions,
            T::Newsletters,
            T::Transactions,
            T::Updates,
        ];
        let index = TABS
            .iter()
            .position(|tab| *tab == self.inbox_tab)
            .unwrap_or(0);
        self.set_inbox_tab_nav(TABS[(index + 1) % TABS.len()]);
    }

    fn mail_shortcut_scope(&self) -> bool {
        matches!(self.route, NavRoute::Mail(view) if view != MailView::Drafts)
            || (matches!(self.route, NavRoute::Work(_)) && self.open_mail_id.is_some())
    }

    fn run_interaction_action(&mut self, action: InteractionAction) -> bool {
        use InteractionAction as A;
        let mail_scope = self.mail_shortcut_scope();
        match action {
            A::Next if mail_scope => {
                self.select_next_mail();
                true
            }
            A::Previous if mail_scope => {
                self.select_prev_mail();
                true
            }
            A::Open if mail_scope => {
                if let Some(id) = self.cursor_mail_id.clone() {
                    self.open_mail(&id);
                    self.focus_region = ShellRegion::Reader;
                    true
                } else {
                    false
                }
            }
            A::Important => {
                self.navigate_to(NavRoute::Mail(MailView::Inbox));
                true
            }
            A::Other if self.route == NavRoute::Mail(MailView::Inbox) => {
                self.advance_inbox_tab();
                true
            }
            A::Search => {
                self.search_edit.focused = true;
                self.focus_region = ShellRegion::Search;
                true
            }
            A::Compose => {
                self.open_new_compose();
                true
            }
            A::ForwardMail if mail_scope => {
                if let Some(id) = self.action_mail_id() {
                    self.open_forward(&id);
                    true
                } else {
                    false
                }
            }
            A::Reply if mail_scope => {
                if let Some(id) = self.action_mail_id() {
                    self.open_reply(&id, false, true);
                    true
                } else {
                    false
                }
            }
            A::ReplyAll if mail_scope => {
                if let Some(id) = self.action_mail_id() {
                    self.open_reply(&id, true, true);
                    true
                } else {
                    false
                }
            }
            A::Done if mail_scope => {
                if !self.selected_mail_ids.is_empty() {
                    self.bulk_archive();
                    true
                } else if let Some(id) = self.action_mail_id() {
                    self.archive_mail(&id);
                    true
                } else {
                    false
                }
            }
            A::Snooze if mail_scope => {
                if let Some(id) = self.action_mail_id() {
                    self.open_snooze_dialog(&id);
                    true
                } else {
                    false
                }
            }
            A::SelectMail if mail_scope => {
                self.toggle_cursor_selection();
                true
            }
            A::Pin if mail_scope => {
                if !self.selected_mail_ids.is_empty() {
                    self.bulk_toggle_pin();
                    true
                } else if let Some(id) = self.action_mail_id() {
                    self.toggle_pin(&id);
                    true
                } else {
                    false
                }
            }
            A::Unread if mail_scope => {
                if !self.selected_mail_ids.is_empty() {
                    self.bulk_mark_read(true);
                    true
                } else if let Some(id) = self.action_mail_id() {
                    self.set_mail_unread(&id, true);
                    true
                } else {
                    false
                }
            }
            A::Read if mail_scope => {
                if !self.selected_mail_ids.is_empty() {
                    self.bulk_mark_read(false);
                    true
                } else if let Some(id) = self.action_mail_id() {
                    self.set_mail_unread(&id, false);
                    true
                } else {
                    false
                }
            }
            A::Inbox if mail_scope => {
                if let Some(id) = self.action_mail_id() {
                    self.restore_mail_to_inbox(&id);
                    true
                } else {
                    false
                }
            }
            A::Teach if mail_scope => {
                if let Some(id) = self.action_mail_id() {
                    self.open_teach_dialog(&id);
                    true
                } else {
                    false
                }
            }
            A::Density => {
                self.toggle_density();
                true
            }
            A::Sidebar => {
                self.sidebar_open = !self.sidebar_open;
                true
            }
            A::Privacy => {
                self.privacy_mode = !self.privacy_mode;
                if self.privacy_mode {
                    self.privacy_session_show_images = false;
                }
                true
            }
            A::Settings => {
                let section = match self.route {
                    NavRoute::Settings(section) => section,
                    _ => SettingsSection::Interaction,
                };
                if self.settings_modal {
                    self.close_settings();
                } else {
                    self.open_settings(section);
                }
                true
            }
            A::Help => {
                self.dialog = Some(DialogKind::Shortcuts);
                true
            }
            A::Back => self.go_back(),
            A::Forward => self.go_forward(),
            A::GoInbox => {
                self.navigate_to(NavRoute::Mail(MailView::Inbox));
                true
            }
            A::GoSent => {
                self.navigate_to(NavRoute::Mail(MailView::Sent));
                true
            }
            A::GoDrafts => {
                self.navigate_to(NavRoute::Mail(MailView::Drafts));
                true
            }
            A::GoAll => {
                self.navigate_to(NavRoute::Mail(MailView::AllCached));
                true
            }
            A::GoPinned => {
                self.navigate_to(NavRoute::Mail(MailView::AllCached));
                self.relevance_filter = RelevanceFilter::High;
                self.record_navigation_visit(false);
                true
            }
            A::GoSnoozed => {
                self.navigate_to(NavRoute::Mail(MailView::Snoozed));
                true
            }
            A::ReturnToList if self.open_mail_id.is_some() => {
                self.close_reader();
                self.focus_region = ShellRegion::List;
                true
            }
            _ => false,
        }
    }

    fn compose_scoped_action_allowed(action: InteractionAction) -> bool {
        matches!(
            action,
            InteractionAction::Search
                | InteractionAction::Privacy
                | InteractionAction::Back
                | InteractionAction::Forward
                | InteractionAction::Settings
                | InteractionAction::Help
                | InteractionAction::Compose
                | InteractionAction::Sidebar
        )
    }

    fn run_compose_scoped_action(&mut self, action: InteractionAction) -> bool {
        if !Self::compose_scoped_action_allowed(action) {
            return true;
        }
        if matches!(
            action,
            InteractionAction::Back
                | InteractionAction::Forward
                | InteractionAction::Help
                | InteractionAction::Compose
        ) {
            if self.compose_send_frozen() {
                self.status_note =
                    Some("The current send is being queued; its composer stays open.".into());
                return true;
            }
            self.save_current_draft();
            self.compose = None;
            crate::compose::clear_composer_draft_delete_interaction();
        }
        self.run_interaction_action(action)
    }

    fn handle_compose_scoped_key(&mut self, key: Key, mods: Mods, now: i64) -> bool {
        let text_character = match &key {
            Key::Text(text) if text.chars().count() == 1 => text
                .chars()
                .next()
                .map(|character| character.to_ascii_lowercase()),
            _ => None,
        };

        if let Some(prefix) = self.pending_sequence_prefix.clone() {
            self.pending_sequence_prefix = None;
            self.sequence_started_ms = None;
            for action in InteractionAction::ALL {
                if Self::compose_scoped_action_allowed(action)
                    && self
                        .interaction
                        .binding(action)
                        .matches(&key, mods, Some(&prefix))
                {
                    return self.run_compose_scoped_action(action);
                }
            }
            return text_character.is_some_and(|character| character.is_ascii_alphabetic());
        }

        if !mods.ctrl
            && !mods.cmd
            && !mods.alt
            && !mods.logo
            && !mods.shift
            && let Some(character) = text_character
        {
            let prefix = character.to_string();
            if InteractionAction::ALL.into_iter().any(|action| {
                Self::compose_scoped_action_allowed(action)
                    && self.interaction.binding(action).prefix.as_deref() == Some(prefix.as_str())
            }) {
                self.pending_sequence_prefix = Some(prefix);
                self.sequence_started_ms = Some(now);
                return true;
            }
        }

        for action in InteractionAction::ALL {
            if self.interaction.binding(action).prefix.is_none()
                && self.interaction.binding(action).matches(&key, mods, None)
            {
                return self.run_compose_scoped_action(action);
            }
        }
        false
    }

    pub fn handle_key_shortcut(&mut self, key: Key, mods: Mods) -> bool {
        if !self.keyboard_shortcuts_enabled {
            return false;
        }
        let now = self.now_ms();
        if self
            .sequence_started_ms
            .is_some_and(|started| now.saturating_sub(started) > 1500)
        {
            self.pending_sequence_prefix = None;
            self.sequence_started_ms = None;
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

        if key == Key::BrowserBack {
            return self.go_back();
        }
        if key == Key::BrowserForward {
            return self.go_forward();
        }
        if key == Key::Function(6) {
            let scoped_out = self.dialog.is_some()
                || self.compose.is_some()
                || self.settings_modal
                || (self.any_text_input_focused() && !self.search_edit.focused);
            if !scoped_out {
                self.cycle_focus_region(mods.shift);
                return true;
            }
            return false;
        }
        if command_character == Some('k')
            || (shortcut_modifier(mods) && text_character == Some('k'))
        {
            if matches!(self.dialog, Some(DialogKind::CommandPalette)) {
                self.dialog = None;
                self.command_palette_edit.focused = false;
            } else {
                self.dialog = Some(DialogKind::CommandPalette);
                self.command_palette_edit.focused = true;
            }
            return true;
        }

        if key == Key::Escape {
            self.pending_sequence_prefix = None;
            self.sequence_started_ms = None;
            if self.dialog.take().is_some() {
                self.command_palette_edit.focused = false;
                return true;
            }
            if self.settings_modal || matches!(self.route, NavRoute::Settings(_)) {
                self.close_settings();
                return true;
            }
            if self.search_edit.focused {
                self.clear_search();
                self.search_edit.focused = false;
                return true;
            }
            if self.offer_times.open {
                if self.offer_times.pending.is_none() {
                    self.offer_times.open = false;
                    self.offer_times.mail_id = None;
                }
                return true;
            }
            if self.compose.is_some() {
                if self.compose_send_frozen() {
                    self.status_note =
                        Some("The current send is being queued; its composer stays open.".into());
                    return true;
                }
                self.save_current_draft();
                self.compose = None;
                return true;
            }
            if self.mobile_sidebar_open {
                self.mobile_sidebar_open = false;
                return true;
            }
            if self.open_mail_id.take().is_some() {
                self.focus_region = ShellRegion::List;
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

        if self.compose.is_some() {
            return self.handle_compose_scoped_key(key, mods, now);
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
        if shortcut_modifier(mods) && matches!(&key, Key::Text(text) if text == "=" || text == "+")
        {
            self.theme.font_scale = (self.theme.font_scale + 0.1).min(1.5);
            return true;
        }
        if shortcut_modifier(mods) && matches!(&key, Key::Text(text) if text == "-") {
            self.theme.font_scale = (self.theme.font_scale - 0.1).max(0.85);
            return true;
        }
        if shortcut_modifier(mods) && matches!(&key, Key::Text(text) if text == "0") {
            self.theme.font_scale = 1.0;
            return true;
        }

        if !mods.ctrl
            && !mods.cmd
            && !mods.alt
            && !mods.logo
            && !mods.shift
            && let Key::Text(text) = &key
            && text.chars().count() == 1
            && let Some(digit) = text.chars().next().and_then(|c| c.to_digit(10))
        {
            if digit == 0 && self.route == NavRoute::Mail(MailView::Inbox) {
                self.set_account_filter_nav(None);
                return true;
            }
            let index = digit.saturating_sub(1) as usize;
            if digit >= 1
                && self.route == NavRoute::Mail(MailView::Inbox)
                && index < self.accounts.len().min(9)
            {
                let id = self.accounts[index].id.clone();
                self.set_account_filter_nav(Some(id));
                return true;
            }
        }

        if cfg!(target_os = "macos") && mods.cmd && !mods.alt && !mods.ctrl {
            if matches!(&key, Key::Text(text) if text == "[") {
                return self.go_back();
            }
            if matches!(&key, Key::Text(text) if text == "]") {
                return self.go_forward();
            }
        }

        if key == Key::Down {
            return self.run_interaction_action(InteractionAction::Next);
        }
        if key == Key::Up {
            return self.run_interaction_action(InteractionAction::Previous);
        }

        if let Some(prefix) = self.pending_sequence_prefix.clone() {
            self.pending_sequence_prefix = None;
            self.sequence_started_ms = None;
            for action in InteractionAction::ALL {
                if self
                    .interaction
                    .binding(action)
                    .matches(&key, mods, Some(&prefix))
                    && self.run_interaction_action(action)
                {
                    return true;
                }
            }
            return text_character.is_some_and(|character| character.is_ascii_alphabetic());
        }

        if !mods.ctrl
            && !mods.cmd
            && !mods.alt
            && !mods.logo
            && !mods.shift
            && text_character == Some('g')
        {
            self.pending_sequence_prefix = Some("g".into());
            self.sequence_started_ms = Some(now);
            return true;
        }

        for action in InteractionAction::ALL {
            if self.interaction.binding(action).prefix.is_none()
                && self.interaction.binding(action).matches(&key, mods, None)
                && self.run_interaction_action(action)
            {
                return true;
            }
        }

        let open_default = self
            .interaction
            .binding(InteractionAction::Open)
            .clone()
            .canonical()
            == ShortcutBinding::new("o").canonical();
        if open_default && key == Key::Enter {
            return self.run_interaction_action(InteractionAction::Open);
        }
        let teach_default = self
            .interaction
            .binding(InteractionAction::Teach)
            .clone()
            .canonical()
            == ShortcutBinding::new("m").canonical();
        if teach_default
            && !mods.ctrl
            && !mods.cmd
            && !mods.alt
            && !mods.logo
            && !mods.shift
            && text_character == Some('t')
        {
            return self.run_interaction_action(InteractionAction::Teach);
        }
        false
    }

    pub fn drain_pending_commands(&mut self) -> Vec<BackendCommand> {
        std::mem::take(&mut self.pending_commands)
    }

    pub fn close_guarded_unsaved_work(&self) -> bool {
        let compose_dirty = self.compose.as_ref().is_some_and(|compose| {
            compose.save_status == "Unsaved changes"
                || compose.send_frozen()
                || compose
                    .draft_id
                    .as_ref()
                    .and_then(|id| self.drafts.iter().find(|draft| &draft.id == id))
                    .is_some_and(|draft| draft.send_unknown)
        });
        compose_dirty
            || self
                .calendar_event_form
                .as_ref()
                .is_some_and(|form| form.is_dirty())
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
            || self.calendar_event_form.as_ref().is_some_and(|form| {
                form.title.focused
                    || form.start_date.focused
                    || form.start_time.focused
                    || form.end_date.focused
                    || form.end_time.focused
                    || form.attendees.focused
                    || form.location.focused
                    || form.meet_link.focused
                    || form.notes.focused
            })
            || self.outbox_reschedule_edit.focused
            || self.privacy_hidden_edit.focused
            || self.privacy_visible_edit.focused
            || self.signature_edit.focused
            || self.template_name_edit.focused
            || self.template_body_edit.focused
            || self.ai_sort_api_key.focused
            || self.connection_client_id.focused
            || self.connection_client_secret.focused
            || self.agent_grant_name.focused
            || self.connect_form.email.focused
            || self.connect_form.name.focused
            || self.connect_form.password.focused
            || self.connect_form.oauth_client_id.focused
            || self.connect_form.oauth_client_secret.focused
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
                    || compose.schedule_edit.focused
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

    pub fn finish_opened_mail_read(
        &mut self,
        mail_id: &str,
        account_id: &str,
        remote_id: &str,
        result: Result<(), String>,
    ) {
        self.pending_reads
            .remove(&(mail_id.to_string(), account_id.to_string()));
        match result {
            Ok(()) => {
                if let Some(index) = self.messages.iter().position(|mail| {
                    mail.id == mail_id
                        && mail.account_id == account_id
                        && mail.remote_id == remote_id
                }) {
                    self.messages[index].unread = false;
                    if let Some(labels) = self.messages[index].label_ids.as_mut() {
                        labels.retain(|label| label != "UNREAD");
                    }
                }
            }
            Err(error) => {
                self.push_toast(
                    format!("{error} Use Mark as read or reopen the email to retry."),
                    ToastKind::Error,
                    None,
                );
            }
        }
    }

    pub fn finish_demo_mail_mutation(&mut self, mail_id: &str, account_id: &str) {
        self.mail_mutations
            .remove(&(mail_id.to_string(), account_id.to_string()));
        self.pending_commands.retain(|command| {
            !matches!(
                command,
                BackendCommand::SaveMail(mail)
                    if mail.id == mail_id && mail.account_id == account_id
            ) && !matches!(
                command,
                BackendCommand::SaveMailBulkAction { mail, .. }
                    if mail.id == mail_id && mail.account_id == account_id
            )
        });
    }

    pub fn finish_demo_mail_mutations(&mut self) -> bool {
        if self.mail_mutations.is_empty() && self.pending_reads.is_empty() {
            return false;
        }
        let pending_reads = self.pending_reads.iter().cloned().collect::<Vec<_>>();
        for (mail_id, account_id) in pending_reads {
            if let Some(remote_id) = self
                .messages
                .iter()
                .find(|mail| mail.id == mail_id && mail.account_id == account_id)
                .map(|mail| mail.remote_id.clone())
            {
                self.finish_opened_mail_read(&mail_id, &account_id, &remote_id, Ok(()));
            } else {
                self.pending_reads.remove(&(mail_id, account_id));
            }
        }
        if let Some(batch) = self.bulk_mail_batch.as_mut() {
            for key in std::mem::take(&mut batch.pending) {
                batch.results.insert(key, BulkMailItemStatus::Done);
            }
        }
        self.finish_bulk_batch_if_ready();
        let forward_commands = self
            .pending_commands
            .iter()
            .filter_map(|command| match command {
                BackendCommand::PrepareForward {
                    mail_id,
                    account_id,
                    request_id,
                } => Some((mail_id.clone(), account_id.clone(), *request_id)),
                _ => None,
            })
            .collect::<Vec<_>>();
        for (mail_id, account_id, request_id) in forward_commands {
            let result = self
                .messages
                .iter()
                .find(|mail| mail.id == mail_id)
                .cloned()
                .ok_or_else(|| "Message not found.".to_string())
                .and_then(|mail| {
                    emc2_core::forward::forward_content_with(&mail, |_| None).map(|content| {
                        let id = format!("forward-draft-{request_id}");
                        Draft {
                            calendar_context: None,
                            id,
                            account_id: mail.account_id.clone(),
                            revision: 1,
                            updated_at: self.now_ms(),
                            send_unknown: false,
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
                        }
                    })
                });
            self.finish_forward_preparation(&mail_id, &account_id, request_id, result);
        }
        let mail_commands = self
            .pending_mail_action_commands
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for command in mail_commands {
            match command {
                BackendCommand::SaveMailBulkAction { mail, action } => match action {
                    BulkMailAction::Trash => {
                        self.messages.retain(|current| {
                            !(current.id == mail.id && current.account_id == mail.account_id)
                        });
                    }
                    BulkMailAction::Archive | BulkMailAction::Inbox => {
                        if let Some(current) = self.messages.iter_mut().find(|current| {
                            current.id == mail.id && current.account_id == mail.account_id
                        }) {
                            if action == BulkMailAction::Archive {
                                current.archived = true;
                                if let Some(labels) = current.label_ids.as_mut() {
                                    labels.retain(|label| label != "INBOX");
                                }
                            } else {
                                current.archived = false;
                                current.mailbox = None;
                                let mut labels = current.label_ids.take().unwrap_or_default();
                                if !labels.iter().any(|label| label == "INBOX") {
                                    labels.push("INBOX".into());
                                    labels.sort();
                                }
                                current.label_ids = Some(labels);
                            }
                        }
                    }
                    BulkMailAction::Pin | BulkMailAction::Unpin | BulkMailAction::Snooze => {
                        if let Some(current) = self.messages.iter_mut().find(|current| {
                            current.id == mail.id && current.account_id == mail.account_id
                        }) {
                            match action {
                                BulkMailAction::Pin => current.pinned = Some(true),
                                BulkMailAction::Unpin => current.pinned = None,
                                BulkMailAction::Snooze => {
                                    current.snoozed_until = mail.snoozed_until;
                                }
                                _ => {}
                            }
                        }
                    }
                    BulkMailAction::Read | BulkMailAction::Unread => {}
                },
                BackendCommand::SaveMailReadBatch(requested) => {
                    for requested_mail in requested {
                        if let Some(index) = self.messages.iter().position(|current| {
                            current.id == requested_mail.id
                                && current.account_id == requested_mail.account_id
                        }) {
                            self.messages[index].unread = requested_mail.unread;
                            if requested_mail.unread {
                                let mut labels =
                                    self.messages[index].label_ids.take().unwrap_or_default();
                                if !labels.iter().any(|label| label == "UNREAD") {
                                    labels.push("UNREAD".into());
                                    labels.sort();
                                }
                                self.messages[index].label_ids = Some(labels);
                            } else if let Some(labels) = self.messages[index].label_ids.as_mut() {
                                labels.retain(|label| label != "UNREAD");
                            }
                        }
                    }
                }
                BackendCommand::SaveMail(requested) => {
                    if let Some(index) = self.messages.iter().position(|current| {
                        current.id == requested.id && current.account_id == requested.account_id
                    }) {
                        self.messages[index] = requested;
                    }
                }
                _ => {}
            }
        }
        let completions = self
            .mail_mutations
            .iter()
            .filter_map(|key| {
                self.pending_mail_success_notices.remove(key).map(|notice| {
                    (
                        key.clone(),
                        notice,
                        self.pending_mail_undo_specs.remove(key),
                    )
                })
            })
            .collect::<Vec<_>>();
        for ((mail_id, account_id), notice, undo_spec) in completions {
            let undo_action = undo_spec.and_then(|spec| {
                let fingerprint = self.mail_undo_fingerprint(&mail_id, &account_id)?;
                Some(match spec {
                    PendingUndoCompletion::Pin { previous } => UndoAction::Pin {
                        mail_id: mail_id.clone(),
                        account_id: account_id.clone(),
                        previous,
                        fingerprint,
                    },
                    PendingUndoCompletion::Snooze { previous } => UndoAction::Snooze {
                        mail_id: mail_id.clone(),
                        account_id: account_id.clone(),
                        previous,
                        fingerprint,
                    },
                    PendingUndoCompletion::Handled { previous } => UndoAction::Handled {
                        mail_id: mail_id.clone(),
                        account_id: account_id.clone(),
                        previous,
                        fingerprint,
                    },
                })
            });
            self.push_toast(notice, ToastKind::Success, undo_action);
        }
        for key in self.mail_mutations.iter().cloned().collect::<Vec<_>>() {
            self.pending_mail_action_commands.remove(&key);
            self.pending_mail_undo_specs.remove(&key);
            self.pending_mail_error_styles.remove(&key);
            if self.pending_undo_key.as_ref() == Some(&key) {
                self.pending_undo_key = None;
            }
        }
        self.mail_mutations.clear();
        self.pending_commands.retain(|command| {
            !matches!(
                command,
                BackendCommand::SaveMail(_)
                    | BackendCommand::SaveMailBulkAction { .. }
                    | BackendCommand::SaveMailReadBatch(_)
                    | BackendCommand::MarkOpenedMailRead(_)
                    | BackendCommand::PrepareForward { .. }
            )
        });
        true
    }

    fn push_toast(
        &mut self,
        message: impl Into<String>,
        kind: ToastKind,
        undo_action: Option<UndoAction>,
    ) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        if kind == ToastKind::Success && !self.notifications.confirmations {
            return id;
        }
        self.toasts.push(AppToast {
            id,
            message: message.into(),
            kind,
            undo_action,
            mail_id: None,
            created_ms: self.now_ms(),
            duration_ms: self.notifications.duration_ms,
        });
        id
    }

    pub fn push_mail_toast(&mut self, mail: &Mail, privacy: bool) -> Option<u64> {
        if !self.notifications.new_mail {
            return None;
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let message = emc2_core::mail_notice(mail.into(), &self.notifications, privacy);
        self.toasts.push(AppToast {
            id,
            message,
            kind: ToastKind::Info,
            undo_action: None,
            mail_id: Some(mail.id.clone()),
            created_ms: self.now_ms(),
            duration_ms: self.notifications.duration_ms,
        });
        Some(id)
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

fn decode_selection_key_part(value: &str) -> String {
    value
        .replace("%1F", &'\u{1f}'.to_string())
        .replace("%25", "%")
}

fn selection_key_matches(mail: &Mail, key: &str) -> bool {
    if let Some((account, id)) = key.split_once('\u{1f}') {
        mail.account_id == decode_selection_key_part(account)
            && mail.id == decode_selection_key_part(id)
    } else {
        mail.id == decode_selection_key_part(key)
    }
}

fn apply_bulk_mutation(
    mail: &mut Mail,
    action: BulkMailAction,
    until_ms: Option<i64>,
    now: i64,
) -> Result<bool, ()> {
    if is_sent(mail)
        && !matches!(
            action,
            BulkMailAction::Pin | BulkMailAction::Unpin | BulkMailAction::Trash
        )
    {
        return Err(());
    }
    match action {
        BulkMailAction::Read => {
            if !mail.unread {
                return Ok(false);
            }
            mail.unread = false;
        }
        BulkMailAction::Unread => {
            if mail.unread {
                return Ok(false);
            }
            mail.unread = true;
        }
        BulkMailAction::Archive => {
            if mail.archived {
                return Ok(false);
            }
            mail.archived = true;
        }
        BulkMailAction::Inbox => {
            if !mail.archived && !is_trash(mail) {
                return Ok(false);
            }
            mail.archived = false;
            if let Some(mailbox) = mail.mailbox.as_mut()
                && mailbox.path.eq_ignore_ascii_case("trash")
            {
                mailbox.path = "INBOX".into();
            }
        }
        BulkMailAction::Snooze => {
            let Some(until) = until_ms else {
                return Err(());
            };
            if mail.archived || until < now || until > now + 366 * 86_400_000 {
                return Err(());
            }
            if mail.snoozed_until == Some(until) {
                return Ok(false);
            }
            mail.snoozed_until = Some(until);
        }
        BulkMailAction::Pin => {
            if mail.pinned == Some(true) {
                return Ok(false);
            }
            mail.pinned = Some(true);
        }
        BulkMailAction::Unpin => {
            if mail.pinned.is_none() {
                return Ok(false);
            }
            mail.pinned = None;
        }
        BulkMailAction::Trash => {
            if is_trash(mail) {
                return Ok(false);
            }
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
        }
    }
    Ok(true)
}

fn selection_key_index(messages: &[Mail], key: &str) -> Option<usize> {
    if !key.contains('\u{1f}') {
        let id = decode_selection_key_part(key);
        if messages.iter().filter(|mail| mail.id == id).count() != 1 {
            return None;
        }
    }
    messages
        .iter()
        .position(|mail| selection_key_matches(mail, key))
}

fn is_sent(mail: &Mail) -> bool {
    mail.direction == Some(MailDirection::Sent)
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
    fn saved_view_restores_label_relevance_and_sort() {
        let mut state = AppState::demo();
        let mut view = state.saved_views[0].clone();
        view.definition.account_filter = "acct-work".into();
        view.definition.label_filter = "acct-work:label-clients".into();
        view.definition.relevance_filter = emc2_core::RelevanceFilter::Two;
        view.definition.sort = SavedViewSort::Oldest;
        view.id = "view-important-copy".into();
        state.saved_views.push(view);
        state.apply_saved_view("view-important-copy");
        assert_eq!(state.account_filter.as_deref(), Some("acct-work"));
        assert_eq!(
            state.label_filter.as_deref(),
            Some("acct-work:label-clients")
        );
        assert_eq!(state.relevance_filter, RelevanceFilter::Medium);
        assert_eq!(state.mail_sort, MailSort::Oldest);
    }

    #[test]
    fn unavailable_saved_view_label_does_not_change_location() {
        let mut state = AppState::demo();
        let mut view = state.saved_views[0].clone();
        view.id = "view-missing-label".into();
        view.definition.label_filter = "acct-work:missing".into();
        state.saved_views.push(view);
        let route = state.route;
        state.apply_saved_view("view-missing-label");
        assert_eq!(state.route, route);
        assert_eq!(state.label_filter, None);
        assert_eq!(
            state.status_note.as_deref(),
            Some("The saved account or label is no longer available.")
        );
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
        state.apply_search_text("atlas".into(), false);
        let (exact, typo) = state.visible_messages();
        assert!(!exact.is_empty());
        assert!(!typo);
        assert!(
            exact
                .iter()
                .any(|mail| mail.subject.to_lowercase().contains("atlas"))
        );

        state.apply_search_text("atlsa".into(), false);
        let (fuzzy, typo) = state.visible_messages();
        assert!(typo);
        assert!(
            fuzzy
                .iter()
                .any(|mail| mail.subject.to_lowercase().contains("atlas"))
        );
    }

    #[test]
    fn archive_pushes_save_command_without_a_local_undo_receipt() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.inbox_tab = InboxTab::Primary;
        let id = first_visible_id(&state);
        let command_start = state.pending_commands.len();
        state.archive_mail(&id);
        assert!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == id)
                .is_some_and(|mail| !mail.archived),
            "archive is not optimistic"
        );
        assert!(
            state.pending_commands[command_start..]
                .iter()
                .any(|command| matches!(command, BackendCommand::SaveMailBulkAction { mail, action } if mail.id == id && *action == BulkMailAction::Archive))
        );
        assert!(
            state
                .toasts
                .last()
                .is_none_or(|toast| toast.message != "Email archived."),
            "the success toast waits for backend confirmation"
        );
        state.finish_demo_mail_mutations();
        assert!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == id)
                .is_some_and(|mail| mail.archived)
        );
        let toast = state
            .toasts
            .last()
            .expect("confirmed archive produces a success toast")
            .clone();
        assert_eq!(toast.message, "Email archived.");
        assert!(toast.undo_action.is_none());
    }

    #[test]
    fn undo_lock_is_global_until_the_inverse_completes() {
        let mut state = AppState::demo();
        let first = state.messages[0].id.clone();
        let second = state.messages[1].id.clone();
        state.toggle_pin(&first);
        state.finish_demo_mail_mutations();
        state.toggle_pin(&second);
        state.finish_demo_mail_mutations();
        let first_toast = state
            .toasts
            .iter()
            .find(|toast| matches!(toast.undo_action, Some(UndoAction::Pin { .. })))
            .expect("first pin toast")
            .clone();
        let second_toast = state
            .toasts
            .iter()
            .rev()
            .find(|toast| matches!(toast.undo_action, Some(UndoAction::Pin { .. })))
            .expect("second pin toast")
            .clone();
        assert_ne!(first_toast.id, second_toast.id);

        state.undo_toast(first_toast.id);
        assert!(
            state.pending_undo_key.is_some(),
            "the inverse submission holds the global undo lock"
        );
        state.undo_toast(second_toast.id);
        assert!(
            state.toasts.iter().any(|toast| toast.id == second_toast.id),
            "a second undo stays available while the first is in flight"
        );
        state.finish_demo_mail_mutations();
        assert!(state.pending_undo_key.is_none());
        state.undo_toast(second_toast.id);
        assert!(
            !state.toasts.iter().any(|toast| toast.id == second_toast.id),
            "the second undo is consumed once the lock releases"
        );
    }

    #[test]
    fn trash_refuses_syncing_and_message_id_less_archived_non_gmail() {
        let mut state = AppState::demo();
        let id = state.messages[0].id.clone();
        let account_id = state.messages[0].account_id.clone();
        state
            .accounts
            .iter_mut()
            .find(|account| account.id == account_id)
            .expect("account")
            .provider = Provider::Imap;
        {
            let mail = &mut state.messages[0];
            mail.archived = true;
            mail.message_id = None;
        }
        let commands = state.pending_commands.len();
        state.move_to_trash(&id);
        assert_eq!(state.pending_commands.len(), commands);

        state
            .accounts
            .iter_mut()
            .find(|account| account.id == account_id)
            .expect("account")
            .provider = Provider::Gmail;
        state.move_to_trash(&id);
        assert!(state.pending_commands.len() > commands);
        state.finish_demo_mail_mutations();
        state.pending_commands.clear();

        state
            .accounts
            .iter_mut()
            .find(|account| account.id == account_id)
            .expect("account")
            .provider = Provider::Imap;
        state.messages[0].message_id = Some("<m@example.org>".into());
        state.messages[0].archived = false;
        state.syncing = true;
        let commands = state.pending_commands.len();
        state.move_to_trash(&id);
        assert_eq!(state.pending_commands.len(), commands);
    }

    #[test]
    fn undo_waits_for_the_original_mutation_and_rejects_intervening_writes() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.inbox_tab = InboxTab::Primary;
        let id = first_visible_id(&state);
        state.toggle_pin(&id);
        state.finish_demo_mail_mutations();
        let toast = state
            .toasts
            .last()
            .expect("pin produces an undo toast after confirmation")
            .clone();
        assert!(matches!(toast.undo_action, Some(UndoAction::Pin { .. })));

        let snooze_until = state.now_ms() + 3_600_000;
        state.snooze_mail(&id, snooze_until);
        state.undo_toast(toast.id);
        assert!(
            state.toasts.iter().any(|current| current.id == toast.id),
            "a busy undo remains available instead of consuming its receipt"
        );

        state.finish_demo_mail_mutations();
        state.undo_toast(toast.id);

        let mail = state
            .messages
            .iter()
            .find(|mail| mail.id == id)
            .expect("message remains present");
        assert_eq!(mail.pinned, Some(true));
        assert_eq!(mail.snoozed_until, Some(snooze_until));
        assert!(
            state.toasts.iter().any(|current| {
                current.kind == ToastKind::Error
                    && current.message.contains(
                        "Undo was not confirmed and was not retried. Refresh mail before acting again."
                    )
                    && current.message.contains(
                        "Undo unavailable: the email changed or this action is no longer current."
                    )
            }),
            "conflict uses the exact Electron undo copy"
        );
        assert!(
            !state.toasts.iter().any(|current| current.id == toast.id),
            "a conflict consumes the undo receipt without retrying it"
        );
    }

    #[test]
    fn bulk_read_batches_changed_messages_after_busy_work_completes() {
        let mut state = AppState::demo();
        let first = state.messages[0].id.clone();
        let second = state.messages[1].id.clone();
        state.messages[0].unread = true;
        state.messages[1].unread = true;
        state.messages[2].unread = true;
        let composite = format!("{}\u{1f}{first}", state.messages[0].account_id);
        state.selected_mail_ids = [composite, second.clone(), state.messages[2].id.clone()]
            .into_iter()
            .collect();
        state
            .mail_mutations
            .insert((second.clone(), state.messages[1].account_id.clone()));
        state.bulk_mark_read(false);
        assert!(
            !state.selected_mail_ids.is_empty(),
            "one busy row blocks the whole Electron bulk action"
        );
        assert!(state.pending_commands.is_empty());
        state
            .mail_mutations
            .remove(&(second.clone(), state.messages[1].account_id.clone()));
        state.bulk_mark_read(false);
        assert!(state.selected_mail_ids.is_empty());
        let batches: Vec<&[Mail]> = state
            .pending_commands
            .iter()
            .filter_map(|command| match command {
                BackendCommand::SaveMailReadBatch(mails) => Some(mails.as_slice()),
                _ => None,
            })
            .collect();
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].len(), 2);
        assert!(
            batches[0]
                .iter()
                .all(|mail| !mail.unread && mail.id != second)
        );
    }

    #[test]
    fn bulk_submission_preserves_selection_insertion_order() {
        let mut state = AppState::demo();
        let first = state.messages[0].id.clone();
        let third = state.messages[2].id.clone();
        state.messages[0].unread = true;
        state.messages[2].unread = true;
        state.selected_mail_ids.insert(third.clone());
        state.selected_mail_ids.insert(first.clone());
        let keys: Vec<String> = state.selected_mail_ids.iter().cloned().collect();
        state.run_bulk_action(&keys, BulkMailAction::Read, None);
        let batch = state.bulk_mail_batch.as_ref().expect("active batch");
        assert_eq!(
            batch
                .items
                .iter()
                .map(|mail| mail.id.as_str())
                .collect::<Vec<_>>(),
            vec![third.as_str(), first.as_str()]
        );
    }

    #[test]
    fn bulk_actions_wait_for_sync_before_submission() {
        let mut state = AppState::demo();
        let id = state.messages[0].id.clone();
        state.messages[0].unread = true;
        state.selected_mail_ids = [id].into_iter().collect();
        state.syncing = true;
        state.bulk_mark_read(false);
        assert!(state.messages[0].unread);
        assert!(state.bulk_mail_batch.is_none());
        assert!(
            !state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::SaveMailReadBatch(_)))
        );
        assert!(!state.selected_mail_ids.is_empty());
    }

    #[test]
    fn bulk_outcome_distinguishes_unknown_and_failed_without_retrying() {
        let mut state = AppState::demo();
        let first = state.messages[0].id.clone();
        let first_account = state.messages[0].account_id.clone();
        let sent = state.messages[1].id.clone();
        state.messages[0].unread = true;
        state.selected_mail_ids = [first.clone(), sent.clone()].into_iter().collect();
        state.bulk_mark_read(false);
        assert!(state.bulk_mail_batch_pending());
        assert!(state.bulk_mail_outcome.is_none());

        state.record_bulk_mail_result(
            &first,
            &first_account,
            &Err("provider batch partially failed".into()),
            true,
        );

        let outcome = state
            .bulk_mail_outcome
            .as_ref()
            .expect("mixed outcome remains for review");
        assert_eq!(outcome.results.len(), 2);
        assert_eq!(
            outcome
                .results
                .iter()
                .find(|result| result.mail_id == first)
                .map(|result| result.status),
            Some(BulkMailItemStatus::Unknown)
        );
        assert_eq!(
            outcome
                .results
                .iter()
                .find(|result| result.mail_id == sent)
                .map(|result| result.status),
            Some(BulkMailItemStatus::Failed)
        );
        assert!(state.toasts.iter().any(|toast| {
            toast.kind == ToastKind::Error
                && toast
                    .message
                    .contains("Review action results before trying again")
        }));
        assert_eq!(
            state
                .pending_commands
                .iter()
                .filter(|command| matches!(command, BackendCommand::SaveMailReadBatch(_)))
                .count(),
            1,
            "unknown rows are not resubmitted through the single-message path"
        );
        state.dismiss_bulk_mail_outcome();
        assert!(state.bulk_mail_outcome.is_none());
    }

    #[test]
    fn successful_bulk_batch_reports_one_success_notice_without_review_ui() {
        let mut state = AppState::demo();
        let first = state.messages[0].id.clone();
        let account = state.messages[0].account_id.clone();
        state.messages[0].unread = true;
        state.selected_mail_ids = [first.clone()].into_iter().collect();
        state.bulk_mark_read(false);
        state.record_bulk_mail_result(&first, &account, &Ok(()), false);
        assert!(state.bulk_mail_outcome.is_none());
        assert!(!state.bulk_mail_batch_pending());
        assert!(state.toasts.iter().any(
            |toast| toast.kind == ToastKind::Success && toast.message == "1 messages updated."
        ));
    }

    #[test]
    fn bulk_actions_preserve_independent_state_and_wait_for_busy_rows() {
        let mut state = AppState::demo();
        let first = state.messages[0].id.clone();
        let second = state.messages[1].id.clone();
        let future = state.now_ms() + 60_000;
        let first_key = format!("{}\u{1f}{first}", state.messages[0].account_id);
        state.messages[0].snoozed_until = Some(future);
        state.selected_mail_ids = [first_key.clone()].into_iter().collect();
        state.bulk_archive();
        assert!(
            !state.messages[0].archived,
            "bulk archive is not optimistic"
        );
        assert_eq!(state.messages[0].snoozed_until, Some(future));
        assert!(state.pending_commands.iter().any(|command| {
            matches!(command, BackendCommand::SaveMailBulkAction { mail, action: BulkMailAction::Archive } if mail.id == first)
        }));
        state.finish_demo_mail_mutations();
        assert!(state.messages[0].archived);
        assert_eq!(state.messages[0].snoozed_until, Some(future));

        state.messages[0].handled = Some(MailHandled {
            at: state.now_ms(),
            by: MailHandledBy::You,
            agent_id: None,
            agent_name: None,
            reason: None,
        });
        state.messages[1].archived = true;
        state
            .mail_mutations
            .insert((second.clone(), state.messages[1].account_id.clone()));
        state.selected_mail_ids = [first_key, second.clone()].into_iter().collect();
        state.bulk_restore_inbox();
        assert!(
            state.messages[0].archived,
            "one busy row blocks the whole Electron bulk action"
        );
        assert!(state.messages[1].archived);
        state
            .mail_mutations
            .remove(&(second.clone(), state.messages[1].account_id.clone()));
        state.bulk_restore_inbox();
        assert!(
            state.messages[0].archived,
            "bulk inbox restoration is not optimistic"
        );
        state.finish_demo_mail_mutations();
        assert!(!state.messages[0].archived);
        assert_eq!(state.messages[0].snoozed_until, Some(future));
        assert!(state.messages[0].handled.is_some());
        assert!(
            state.messages[1].archived,
            "the Sent row is a failed batch item, not an Inbox mutation"
        );
    }

    #[test]
    fn scoped_actions_conflict_and_block_mail_exactly() {
        let mut state = AppState::demo();
        let account = state.accounts[0].id.clone();
        let other = state
            .accounts
            .get(1)
            .map(|account| account.id.clone())
            .unwrap_or_else(|| "acct-other".into());
        assert!(state.perform_scoped(
            ActionScope::Account(account.clone()),
            BackendCommand::SyncAccount(account.clone()),
        ));
        assert!(
            !state.perform_scoped(
                ActionScope::Account(account.clone()),
                BackendCommand::SyncAccount(account.clone()),
            ),
            "the same account scope conflicts with itself"
        );
        assert!(
            !state.scope_busy(&ActionScope::Connect),
            "unrelated connect work is not blocked by one account action"
        );
        assert!(
            state.scope_busy(&ActionScope::Accounts),
            "the aggregate accounts scope conflicts with any account action"
        );
        assert!(
            !state.scope_busy(&ActionScope::Account(other.clone())),
            "a different account scope remains available"
        );
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.account_id == account)
            .expect("account mail")
            .id
            .clone();
        assert!(
            state.mail_mutation_busy(&mail),
            "an active account action blocks mail mutations for that account"
        );
        state.finish_scoped_action(&ActionScope::Account(account.clone()));
        assert!(!state.scope_busy(&ActionScope::Accounts));
        assert!(!state.mail_mutation_busy(&mail));
    }

    #[test]
    fn backup_scope_conflicts_with_every_scope_and_exclusive_scopes_block_provider_work() {
        let mut state = AppState::demo();
        let backup = ActionScope::Settings(SettingsScopeSection::Backup);
        let connection = ActionScope::Settings(SettingsScopeSection::Connection);
        let privacy = ActionScope::Settings(SettingsScopeSection::Privacy);
        assert!(state.perform_scoped(backup.clone(), BackendCommand::SyncAll));
        assert!(state.scope_busy(&ActionScope::Connect));
        assert!(state.scope_busy(&ActionScope::Accounts));
        assert!(state.scope_busy(&privacy));
        assert!(state.scope_busy(&connection));
        state.finish_scoped_action(&backup);

        assert!(state.perform_scoped(connection.clone(), BackendCommand::SyncAll));
        assert!(
            state.scope_busy(&ActionScope::Connect),
            "exclusive connection settings block provider work"
        );
        assert!(
            !state.scope_busy(&privacy),
            "exclusive connection settings do not block unrelated settings sections"
        );
        state.finish_scoped_action(&connection);

        assert!(state.perform_scoped(privacy.clone(), BackendCommand::SyncAll));
        assert!(
            !state.scope_busy(&ActionScope::Connect),
            "non-exclusive settings sections never block provider work"
        );
        assert!(
            !state.mail_mutation_busy(&state.messages[0].id.clone()),
            "non-exclusive settings sections never block mail"
        );
    }

    #[test]
    fn exclusive_scope_stays_busy_while_mail_work_is_pending() {
        let mut state = AppState::demo();
        let backup = ActionScope::Settings(SettingsScopeSection::Backup);
        assert!(!state.scope_busy(&backup));
        let id = state.messages[0].id.clone();
        state.archive_mail(&id);
        assert!(
            state.scope_busy(&backup),
            "pending mail mutations block exclusive settings work"
        );
        assert!(
            !state.perform_scoped(backup.clone(), BackendCommand::SyncAll),
            "exclusive settings work is refused while mail work is pending"
        );
        state.finish_demo_mail_mutations();
        assert!(state.perform_scoped(backup, BackendCommand::SyncAll));
    }

    #[test]
    fn mutation_busy_blocks_a_second_action_until_completion() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.inbox_tab = InboxTab::Primary;
        let id = first_visible_id(&state);
        state.open_mail(&id);
        state.archive_mail(&id);
        assert!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == id)
                .is_some_and(|mail| !mail.archived),
            "the pending provider read keeps the archive action blocked"
        );
        state.finish_demo_mail_mutations();
        state.archive_mail(&id);
        assert!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == id)
                .is_some_and(|mail| !mail.archived),
            "the submitted archive waits for backend confirmation"
        );
        state.finish_demo_mail_mutations();
        assert!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == id)
                .is_some_and(|mail| mail.archived)
        );
    }

    #[test]
    fn local_mail_actions_use_exact_success_copy_and_undo_receipts() {
        let mut state = AppState::demo();
        let id = state.messages[0].id.clone();

        state.toggle_pin(&id);
        assert!(
            state.toasts.is_empty(),
            "pin is not optimistic and surfaces no toast before confirmation"
        );
        state.finish_demo_mail_mutations();
        let toast = state.toasts.last().expect("pin toast").clone();
        assert_eq!(toast.message, "Email pinned.");
        assert!(matches!(toast.undo_action, Some(UndoAction::Pin { .. })));
        assert_eq!(state.messages[0].pinned, Some(true));
        state.undo_toast(toast.id);
        assert_eq!(
            state.messages[0].pinned,
            Some(true),
            "undo is not optimistic"
        );
        state.finish_demo_mail_mutations();
        assert_eq!(state.messages[0].pinned, None);
        assert!(
            state
                .toasts
                .iter()
                .any(|toast| toast.message == "Local action undone.")
        );

        let snoozed_until = state.now_ms() + 60_000;
        state.snooze_mail(&id, snoozed_until);
        state.finish_demo_mail_mutations();
        let toast = state
            .toasts
            .iter()
            .rev()
            .find(|toast| toast.message == "Email snoozed.")
            .expect("snooze toast")
            .clone();
        assert!(matches!(toast.undo_action, Some(UndoAction::Snooze { .. })));
        state.undo_toast(toast.id);
        state.finish_demo_mail_mutations();
        assert_eq!(state.messages[0].snoozed_until, None);

        state.snooze_mail(&id, snoozed_until);
        state.finish_demo_mail_mutations();
        state.toasts.clear();
        state.unsnooze_mail(&id);
        state.finish_demo_mail_mutations();
        let toast = state.toasts.last().expect("unsnooze toast").clone();
        assert_eq!(toast.message, "Email returned to inbox.");
        state.undo_toast(toast.id);
        state.finish_demo_mail_mutations();
        assert_eq!(state.messages[0].snoozed_until, Some(snoozed_until));
        state.unsnooze_mail(&id);
        state.finish_demo_mail_mutations();
        state.toasts.clear();

        state.mark_handled(&id);
        state.finish_demo_mail_mutations();
        let toast = state.toasts.last().expect("handled toast").clone();
        assert_eq!(
            toast.message,
            "Marked handled. It stays in your provider's Inbox."
        );
        assert_eq!(
            state.messages[0]
                .handled
                .as_ref()
                .and_then(|h| h.reason.as_deref()),
            None
        );
        state.undo_toast(toast.id);
        state.finish_demo_mail_mutations();
        assert!(state.messages[0].handled.is_none());

        state.mark_handled(&id);
        state.finish_demo_mail_mutations();
        state.toasts.clear();
        state.unhandle_mail(&id);
        state.finish_demo_mail_mutations();
        let toast = state.toasts.last().expect("unhandled toast").clone();
        assert_eq!(toast.message, "Email returned to inbox.");
        assert!(state.messages[0].handled.is_none());
        state.undo_toast(toast.id);
        state.finish_demo_mail_mutations();
        assert!(state.messages[0].handled.is_some());
    }

    #[test]
    fn inbox_restore_and_unsnooze_change_independent_flags() {
        let mut state = AppState::demo();
        let id = state.messages[0].id.clone();
        let now = state.now_ms();
        let snoozed_until = now + 60_000;
        {
            let mail = &mut state.messages[0];
            mail.archived = true;
            mail.snoozed_until = Some(snoozed_until);
            mail.handled = Some(MailHandled {
                at: now,
                by: MailHandledBy::You,
                agent_id: None,
                agent_name: None,
                reason: None,
            });
        }
        state.restore_mail_to_inbox(&id);
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.id == id)
            .expect("message remains cached");
        assert!(mail.archived, "inbox restoration is not optimistic");
        state.finish_demo_mail_mutations();
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.id == id)
            .expect("message remains cached");
        assert!(!mail.archived);
        assert_eq!(mail.snoozed_until, Some(snoozed_until));
        assert!(mail.handled.is_some());
        state.unsnooze_mail(&id);
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.id == id)
            .expect("message remains cached");
        assert_eq!(
            mail.snoozed_until,
            Some(snoozed_until),
            "unsnooze is not optimistic"
        );
        state.finish_demo_mail_mutations();
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.id == id)
            .expect("message remains cached");
        assert_eq!(mail.snoozed_until, None);
        assert!(mail.handled.is_some());
    }

    #[test]
    fn sent_mail_exposes_only_pin_trash_and_compose_actions() {
        let mut state = AppState::demo();
        let id = state.messages[0].id.clone();
        state.messages[0].direction = Some(MailDirection::Sent);
        state.messages[0].archived = false;
        state.messages[0].unread = false;
        let command_start = state.pending_commands.len();
        state.archive_mail(&id);
        state.mark_handled(&id);
        state.open_snooze_dialog(&id);
        state.toggle_unread(&id);
        state.set_mail_unread(&id, true);
        state.restore_mail_to_inbox(&id);
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.id == id)
            .expect("message remains cached");
        assert!(!mail.archived);
        assert!(mail.handled.is_none());
        assert!(!mail.unread);
        assert_eq!(state.dialog, None);
        assert_eq!(state.pending_commands.len(), command_start);
    }

    #[test]
    fn snooze_requires_actionable_mail_and_a_future_time_within_one_year() {
        let mut state = AppState::demo();
        let id = state.messages[0].id.clone();
        let command_start = state.pending_commands.len();
        state.snooze_mail(&id, state.now_ms() - 1);
        assert_eq!(state.messages[0].snoozed_until, None);
        assert_eq!(state.pending_commands.len(), command_start);
        state.messages[0].archived = true;
        state.snooze_mail(&id, state.now_ms() + 60_000);
        assert_eq!(state.messages[0].snoozed_until, None);
        state.messages[0].archived = false;
        let until = state.now_ms() + 60_000;
        state.snooze_mail(&id, until);
        assert_eq!(
            state.messages[0].snoozed_until, None,
            "snooze is not optimistic"
        );
        state.finish_demo_mail_mutations();
        assert_eq!(state.messages[0].snoozed_until, Some(until));
    }

    #[test]
    fn mark_handled_leaves_inbox_without_archiving() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        let id = first_visible_id(&state);
        state.mark_handled(&id);
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.id == id)
            .expect("message remains cached");
        assert!(mail.handled.is_none(), "mark handled is not optimistic");
        state.finish_demo_mail_mutations();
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
        let outbox_count = state.outbox.len();
        state.send_current_compose(None);
        assert!(
            state
                .compose
                .as_ref()
                .is_some_and(|compose| compose.send_frozen()),
            "submitting freezes the exact composer until enqueue is acknowledged"
        );
        assert_eq!(state.outbox.len(), outbox_count);
        assert!(state.finish_demo_pending_sends());
        assert!(state.compose.is_none());
        assert_eq!(state.drafts.len(), draft_count + 1);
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
        let save_index = state
            .pending_commands
            .iter()
            .position(|command| matches!(command, BackendCommand::SaveDraft(_)))
            .expect("send saves the draft first");
        let send_index = state
            .pending_commands
            .iter()
            .position(
                |command| matches!(command, BackendCommand::SendMail { outbox_id, .. } if *outbox_id == outbox.id),
            )
            .expect("send queues the outbox command");
        assert!(save_index < send_index);
        let saved_draft = state
            .pending_commands
            .iter()
            .find_map(|command| match command {
                BackendCommand::SaveDraft(draft) if draft.subject == "Exact undo subject" => {
                    Some(draft.clone())
                }
                _ => None,
            })
            .expect("send is preceded by exact draft save");
        let toast = state
            .toasts
            .last()
            .expect("send produces an undo toast")
            .clone();
        state.undo_toast(toast.id);
        assert!(state.pending_commands.iter().any(
            |command| matches!(command, BackendCommand::CancelOutbox(id) if *id == outbox.id)
        ));
        assert!(
            state.pending_outbox_cancels.is_empty(),
            "undo-send uses the implicit recovery path"
        );
        assert!(
            state.outbox.iter().any(|entry| entry.id == outbox.id),
            "unacknowledged cancellation keeps the outbox entry visible"
        );
        assert!(state.compose.is_none());
        assert_eq!(
            state
                .drafts
                .iter()
                .filter(|draft| draft.subject == "Exact undo subject")
                .count(),
            1,
            "unacknowledged cancellation does not restore a duplicate draft"
        );
        let failed = state.apply_outbox_cancel_result(
            &outbox.id,
            &outbox.id,
            Err("This send is already being submitted.".into()),
        );
        assert!(failed.is_err());
        assert!(state.compose.is_none());
        assert!(state.outbox.iter().any(|entry| entry.id == outbox.id));
        assert!(
            state
                .apply_outbox_cancel_result(&outbox.id, &outbox.id, Ok(saved_draft))
                .is_ok()
        );
        let restored = state
            .drafts
            .iter()
            .find(|draft| draft.subject == "Exact undo subject")
            .expect("confirmed undo restores exact draft");
        assert_eq!(restored.body, "Exact undo body");
        assert_eq!(restored.to, vec!["maya.chen@example.org"]);
        assert!(
            state
                .compose
                .as_ref()
                .is_some_and(|compose| compose.body.text == "Exact undo body")
        );
    }

    #[test]
    fn failed_enqueue_restores_frozen_exact_draft_and_snapshot_overlay() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("compose opened");
            compose.to.replace_text("maya.chen@example.org");
            compose.subject.replace_text("Durable recovery subject");
            compose.body.replace_text("Durable recovery body");
        }
        state.send_current_compose(None);
        let client_outbox_id = state
            .compose
            .as_ref()
            .and_then(|compose| compose.pending_outbox_id().map(|id| id.to_string()))
            .expect("send freezes composer with its client outbox id");
        state.reconcile_canonical_drafts(Vec::new());
        state.reconcile_canonical_outbox(Vec::new());
        assert!(
            state
                .drafts
                .iter()
                .any(|draft| draft.subject == "Durable recovery subject"),
            "a stale canonical snapshot must not erase the frozen recovery draft"
        );
        state.apply_outbox_enqueue_result(&client_outbox_id, Err("draft save refused".into()));
        let compose = state
            .compose
            .as_ref()
            .expect("failure keeps exact composer");
        assert!(!compose.send_frozen());
        assert_eq!(compose.subject.text, "Durable recovery subject");
        assert_eq!(compose.body.text, "Durable recovery body");
        assert!(compose.save_status.contains("draft save refused"));
        assert!(
            state
                .drafts
                .iter()
                .any(|draft| draft.subject == "Durable recovery subject")
        );
        assert!(
            !state
                .outbox
                .iter()
                .any(|entry| entry.id == client_outbox_id)
        );
        assert!(state.pending_sends.is_empty());
    }

    #[test]
    fn scheduled_send_has_no_immediate_undo_shortcut() {
        let mut state = AppState::demo();
        state.open_new_compose();
        {
            let compose = state.compose.as_mut().expect("compose opened");
            compose.to.replace_text("maya.chen@example.org");
            compose.subject.replace_text("Scheduled subject");
            compose.body.replace_text("Scheduled body");
        }
        state.send_current_compose(Some(state.now_ms() + 60_000));
        assert!(
            state
                .compose
                .as_ref()
                .is_some_and(|compose| compose.send_frozen())
        );
        assert!(state.finish_demo_pending_sends());
        assert!(
            !state
                .toasts
                .iter()
                .any(|toast| matches!(&toast.undo_action, Some(UndoAction::UndoSend { .. }))),
            "scheduled sends require separate recovery actions"
        );
        assert!(
            !state
                .pending_commands
                .iter()
                .any(|command| matches!(command, BackendCommand::CancelOutbox(_)))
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
        assert!(
            state
                .compose
                .as_ref()
                .is_some_and(|compose| compose.send_frozen())
        );
        assert!(state.finish_demo_pending_sends());
        assert!(state.compose.is_none());
        let saved_draft = state
            .pending_commands
            .iter()
            .find_map(|command| match command {
                BackendCommand::SaveDraft(draft) if draft.subject == "Shortcut undo" => {
                    Some(draft.clone())
                }
                _ => None,
            })
            .expect("shortcut send saves the draft first");
        let outbox_id = state.outbox.last().expect("outbox entry").id.clone();
        let mods = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        assert!(state.handle_key_shortcut(key_text("z"), mods));
        assert_eq!(
            state
                .drafts
                .iter()
                .filter(|draft| draft.subject == "Shortcut undo")
                .count(),
            1,
            "shortcut undo does not duplicate the reconciled source draft before confirmation"
        );
        assert!(
            state
                .apply_outbox_cancel_result(&outbox_id, &outbox_id, Ok(saved_draft))
                .is_ok()
        );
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
    fn teach_rules_match_electron_account_scope_and_future_only_defaults() {
        let mut state = AppState::demo();
        let mail = state.messages[0].clone();
        let original_category = mail.category;
        state.open_teach_dialog(&mail.id);
        {
            let form = state.teach_form.as_mut().expect("teach form opened");
            form.category = Category::Important;
            form.relevance = 3;
        }
        state.commit_teach_rule();
        let rule = state
            .rules
            .iter()
            .find(|rule| rule.sender == mail.address)
            .expect("teach rule saved");
        assert_eq!(rule.account_id.as_deref(), Some(mail.account_id.as_str()));
        assert_eq!(rule.tab, None);
        assert_eq!(rule.instruction, "Manually confirmed sender rule.");
        assert_eq!(
            rule.excluded_mail_ids.as_ref().map(Vec::len),
            Some(
                state
                    .messages
                    .iter()
                    .filter(|message| message.account_id == mail.account_id)
                    .count()
            )
        );
        let current = state
            .messages
            .iter()
            .find(|message| message.id == mail.id)
            .expect("source mail remains cached");
        assert_eq!(current.category, original_category);
    }

    #[test]
    fn teach_rule_reclassifies_existing_matches_only_when_requested() {
        let mut state = AppState::demo();
        let mail = state.messages[0].clone();
        state.open_teach_dialog(&mail.id);
        {
            let form = state.teach_form.as_mut().expect("teach form opened");
            form.category = Category::Important;
            form.relevance = 3;
            form.instruction
                .replace_text("Always keep this sender primary");
            form.apply_existing = true;
        }
        state.commit_teach_rule();
        let current = state
            .messages
            .iter()
            .find(|message| message.id == mail.id)
            .expect("source mail remains cached");
        assert_eq!(current.category, Category::Important);
        assert_eq!(current.relevance, 3);
        assert_eq!(current.reason, "Always keep this sender primary");
        assert!(state.pending_commands.iter().any(
            |command| matches!(command, BackendCommand::SaveMail(saved) if saved.id == mail.id)
        ));
    }

    #[test]
    fn opened_read_is_coalesced_nonoptimistic_identity_checked_and_blocks_mutations() {
        let mut state = AppState::demo();
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.unread && mail.direction != Some(MailDirection::Sent))
            .expect("unread fixture")
            .clone();
        state.open_mail(&mail.id);
        state.open_mail(&mail.id);
        assert_eq!(
            state
                .pending_commands
                .iter()
                .filter(|command| matches!(command, BackendCommand::MarkOpenedMailRead(_)))
                .count(),
            1,
            "a pending open-read is coalesced"
        );
        assert!(
            state
                .messages
                .iter()
                .find(|current| current.id == mail.id)
                .is_some_and(|current| current.unread),
            "read-on-open is not optimistic"
        );
        assert!(state.mail_mutation_busy(&mail.id));

        state.finish_opened_mail_read(&mail.id, &mail.account_id, "stale-remote", Ok(()));
        assert!(
            state
                .messages
                .iter()
                .find(|current| current.id == mail.id)
                .is_some_and(|current| current.unread),
            "a changed remote identity is not marked read"
        );
        state.finish_opened_mail_read(&mail.id, &mail.account_id, &mail.remote_id, Ok(()));
        assert!(
            state
                .messages
                .iter()
                .find(|current| current.id == mail.id)
                .is_some_and(|current| !current.unread)
        );
        assert!(!state.mail_mutation_busy(&mail.id));
    }

    #[test]
    fn manual_mark_read_uses_the_same_nonoptimistic_pending_read_path() {
        let mut state = AppState::demo();
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.unread && mail.direction != Some(MailDirection::Sent))
            .expect("unread fixture")
            .clone();
        state.set_mail_unread(&mail.id, false);
        assert!(
            state
                .messages
                .iter()
                .find(|current| current.id == mail.id)
                .is_some_and(|current| current.unread),
            "manual read waits for the provider"
        );
        assert_eq!(state.pending_reads.len(), 1);
        assert!(state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::MarkOpenedMailRead(requested) if requested.id == mail.id
        )));
        assert!(!state.pending_commands.iter().any(|command| matches!(
            command,
            BackendCommand::SaveMail(requested) if requested.id == mail.id
        )));
        state.finish_opened_mail_read(&mail.id, &mail.account_id, &mail.remote_id, Ok(()));
        assert!(
            state
                .messages
                .iter()
                .find(|current| current.id == mail.id)
                .is_some_and(|current| !current.unread)
        );
    }

    #[test]
    fn opened_read_failure_uses_exact_retry_notice_and_can_be_retried() {
        let mut state = AppState::demo();
        let mail = state
            .messages
            .iter()
            .find(|mail| mail.unread && mail.direction != Some(MailDirection::Sent))
            .expect("unread fixture")
            .clone();
        state.open_mail(&mail.id);
        state.finish_opened_mail_read(
            &mail.id,
            &mail.account_id,
            &mail.remote_id,
            Err("offline".into()),
        );
        assert_eq!(
            state.toasts.last().map(|toast| toast.message.as_str()),
            Some("offline Use Mark as read or reopen the email to retry.")
        );
        assert!(state.pending_reads.is_empty());
        assert!(
            state
                .messages
                .iter()
                .find(|current| current.id == mail.id)
                .is_some_and(|current| current.unread)
        );
        state.open_mail(&mail.id);
        assert_eq!(
            state.pending_reads.len(),
            1,
            "reopening retries after failure"
        );
    }

    #[test]
    fn keyboard_navigation_archive_reader_escape_and_command_palette_work() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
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
                .is_some_and(|mail| mail.unread),
            "read-on-open is not optimistic"
        );
        assert!(!state.pending_reads.is_empty());
        state.finish_demo_mail_mutations();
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
                .is_some_and(|mail| !mail.archived),
            "archive is not optimistic"
        );
        assert!(!state.mail_mutations.is_empty());
        state.finish_demo_mail_mutations();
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
        assert!(state.handle_key_shortcut(Key::Command('k'), Mods::default()));
        assert_eq!(state.dialog, None);
        assert!(!state.command_palette_edit.focused);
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

    #[test]
    fn default_route_is_today_and_sidebar_counts_follow_original_truth() {
        let state = AppState::demo();
        assert_eq!(state.route, NavRoute::Work(WorkView::Today));
        assert_eq!(NavRoute::default(), NavRoute::Work(WorkView::Today));
        assert_eq!(
            state.visible_inbox_count(),
            state
                .messages
                .iter()
                .filter(|mail| {
                    !mail.archived
                        && mail.handled.is_none()
                        && mail.direction != Some(MailDirection::Sent)
                        && !mail
                            .mailbox
                            .as_ref()
                            .is_some_and(|mailbox| mailbox.path.eq_ignore_ascii_case("trash"))
                        && mail
                            .snoozed_until
                            .is_none_or(|until| until <= state.now_ms())
                })
                .count()
        );
        assert!(state.due_count().is_some());
    }

    #[test]
    fn navigation_history_coalesces_search_and_restores_reader_forward() {
        let mut state = AppState::demo();
        state.navigate_to(NavRoute::Mail(MailView::Inbox));
        assert_eq!(state.navigation.entries.len(), 2);

        state.apply_search_text("atlas".into(), true);
        assert_eq!(state.route, NavRoute::Mail(MailView::AllCached));
        assert_eq!(state.navigation.entries.len(), 3);
        let id = state
            .visible_messages()
            .0
            .first()
            .map(|mail| mail.id.clone())
            .expect("search result");
        state.apply_search_text("atlas project".into(), true);
        assert_eq!(
            state.navigation.entries.len(),
            3,
            "continued search editing replaces the entry"
        );
        state.open_mail(&id);
        assert!(state.can_go_back());
        assert!(state.go_back());
        assert_eq!(state.open_mail_id, None, "back first closes the reader");
        assert!(state.can_go_forward());
        assert!(state.go_forward());
        assert_eq!(
            state.open_mail_id.as_deref(),
            Some(id.as_str()),
            "forward restores the stashed reader"
        );
    }

    #[test]
    fn search_debounce_commits_after_120ms_and_invalid_queries_are_exposed() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.search_edit.replace_text("atlas");
        state.search_pending = true;
        state.search_edit_changed_ms = Some(1_000);
        state.poll_shell(1.0);
        assert!(state.search_pending);
        assert!(state.search_applied.is_empty());
        assert!(state.poll_shell(1.120));
        assert_eq!(state.search_applied, "atlas");
        assert_eq!(state.route, NavRoute::Mail(MailView::AllCached));

        state.search_edit.replace_text("before:bad");
        state.search_pending = true;
        state.search_edit_changed_ms = Some(2_000);
        state.poll_shell(2.0);
        state.poll_shell(2.120);
        assert!(state.search_invalid.is_some());
    }

    #[test]
    fn shortcut_registry_uses_original_mail_actions_and_route_guards() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        assert!(state.handle_key_shortcut(key_text("j"), Mods::default()));
        let id = state.cursor_mail_id.clone().expect("cursor");

        assert!(state.handle_key_shortcut(key_text("s"), Mods::default()));
        state.finish_demo_mail_mutations();
        assert!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == id)
                .is_some_and(|mail| mail.pinned.unwrap_or(false))
        );
        assert!(state.handle_key_shortcut(key_text("b"), Mods::default()));
        assert!(matches!(state.dialog, Some(DialogKind::Snooze(_))));
        state.dialog = None;

        state.route = NavRoute::Mail(MailView::Drafts);
        let before = state.cursor_mail_id.clone();
        assert!(!state.handle_key_shortcut(key_text("j"), Mods::default()));
        assert_eq!(
            state.cursor_mail_id, before,
            "list movement is inert on Drafts"
        );

        state.route = NavRoute::Work(WorkView::Today);
        assert!(state.handle_key_shortcut(key_text("g"), Mods::default()));
        assert!(state.handle_key_shortcut(key_text("i"), Mods::default()));
        assert_eq!(state.route, NavRoute::Mail(MailView::Inbox));
    }

    #[test]
    fn compose_keyboard_scope_matches_electron_allowed_actions() {
        let mut state = AppState::demo();
        state.route = NavRoute::Mail(MailView::Inbox);
        state.select_next_mail();
        let id = state.cursor_mail_id.clone().expect("cursor");
        let pinned = state
            .messages
            .iter()
            .find(|mail| mail.id == id)
            .and_then(|mail| mail.pinned)
            .unwrap_or(false);
        state.open_new_compose();
        state
            .compose
            .as_mut()
            .expect("composer")
            .body
            .replace_text("first draft body");

        assert!(state.handle_key_shortcut(key_text("s"), Mods::default()));
        assert_eq!(
            state
                .messages
                .iter()
                .find(|mail| mail.id == id)
                .and_then(|mail| mail.pinned)
                .unwrap_or(false),
            pinned,
            "mail mutation shortcuts stay blocked while composing"
        );
        assert!(state.compose.is_some());

        let privacy = state.privacy_mode;
        assert!(state.handle_key_shortcut(key_text("p"), Mods::default()));
        assert_eq!(state.privacy_mode, !privacy);
        assert!(
            state.compose.is_some(),
            "privacy does not close the composer"
        );

        assert!(state.handle_key_shortcut(key_text("c"), Mods::default()));
        assert!(state.compose.is_some(), "compose opens a fresh composer");
        assert_eq!(
            state.compose.as_ref().expect("fresh composer").body.text,
            ""
        );
        assert!(
            state
                .drafts
                .iter()
                .any(|draft| draft.body == "first draft body"),
            "leaving the first composer saves its draft"
        );

        assert!(state.handle_key_shortcut(key_text("?"), Mods::default()));
        assert!(matches!(state.dialog, Some(DialogKind::Shortcuts)));
        assert!(
            state.compose.is_none(),
            "help saves and closes the composer"
        );
    }

    #[test]
    fn compose_keyboard_scope_keeps_editor_keys_and_custom_sequences() {
        let mut state = AppState::demo();
        state.open_new_compose();
        let privacy = state.privacy_mode;
        state.compose.as_mut().expect("composer").subject.focused = true;
        assert!(!state.handle_key_shortcut(key_text("p"), Mods::default()));
        assert_eq!(state.privacy_mode, privacy);

        state.compose.as_mut().expect("composer").subject.focused = false;
        state.interaction.shortcuts.insert(
            InteractionAction::Compose,
            ShortcutBinding::sequence("x", "c"),
        );
        assert!(state.handle_key_shortcut(key_text("x"), Mods::default()));
        assert_eq!(state.pending_sequence_prefix.as_deref(), Some("x"));
        assert!(state.handle_key_shortcut(key_text("c"), Mods::default()));
        assert!(state.compose.is_some());
    }

    #[test]
    fn shortcut_validation_rejects_conflicts_sequences_and_reserved_keys() {
        let prefs = InteractionPreferences::default();
        assert!(prefs.validate().is_none());
        assert!(
            validate_shortcut(InteractionAction::Next, &ShortcutBinding::new("k"), &prefs)
                .is_some()
        );
        assert!(
            validate_shortcut(
                InteractionAction::Search,
                &ShortcutBinding::new("1"),
                &prefs
            )
            .is_some()
        );
        assert!(
            validate_shortcut(
                InteractionAction::Search,
                &ShortcutBinding::sequence("t", "x"),
                &prefs
            )
            .is_some()
        );
        assert!(
            validate_shortcut(
                InteractionAction::Search,
                &ShortcutBinding::new("Escape"),
                &prefs
            )
            .is_some()
        );
    }

    #[test]
    fn settings_is_modal_history_state_and_restores_return_route() {
        let mut state = AppState::demo();
        state.navigate_to(NavRoute::Mail(MailView::Inbox));
        state.open_settings(SettingsSection::Interaction);
        assert_eq!(
            state.route,
            NavRoute::Settings(SettingsSection::Interaction)
        );
        assert!(state.settings_modal);
        assert_eq!(
            state.settings_return_route,
            Some(NavRoute::Mail(MailView::Inbox))
        );
        state.close_settings();
        assert_eq!(state.route, NavRoute::Mail(MailView::Inbox));
        assert!(!state.settings_modal);
    }

    #[test]
    fn shell_preferences_round_trip_through_store() {
        let store = ShellPreferenceStore::memory();
        let mut state = AppState::demo();
        state.install_shell_preferences(store.clone());
        state.sidebar_open = false;
        state.sidebar_folded.insert("mail".into());
        state.reading_layout = ReadingLayout::Full;
        state.frame_inset = FrameInset::Flush;
        state.window_controls = WindowControlStyle::Windows;
        state.window_controls_right = true;
        state.single_click_open = true;
        state.theme.preset = crate::theme::ThemePreset::Forest;
        state.theme.accent = crate::theme::AccentChoice::Orange;
        state.theme.backdrop = crate::theme::BackdropMode::Subtle;
        state.theme.window_opacity = 0.42;
        assert!(state.persist_shell_preferences_if_changed());

        let mut restored = AppState::empty();
        restored.install_shell_preferences(store);
        assert!(!restored.sidebar_open);
        assert!(restored.sidebar_folded.contains("mail"));
        assert_eq!(restored.reading_layout, ReadingLayout::Full);
        assert_eq!(restored.frame_inset, FrameInset::Flush);
        assert_eq!(restored.window_controls, WindowControlStyle::Windows);
        assert!(restored.window_controls_right);
        assert!(restored.single_click_open);
        assert!(restored.interaction.opening_single_click);
        assert_eq!(restored.theme.preset, crate::theme::ThemePreset::Forest);
        assert_eq!(restored.theme.accent, crate::theme::AccentChoice::Orange);
        assert_eq!(restored.theme.backdrop, crate::theme::BackdropMode::Subtle);
        assert_eq!(restored.theme.window_opacity, 0.42);
    }

    #[test]
    fn oauth_client_input_debug_redacts_secret() {
        let input = OAuthClientInput {
            client_id: Some("client-id".into()),
            client_secret: Some("client-secret-value".into()),
        };
        let rendered = format!("{input:?}");
        assert!(rendered.contains("<redacted>"));
        assert!(!rendered.contains("client-secret-value"));
    }

    #[test]
    fn hovered_toasts_pause_and_resume_their_dismissal_timer() {
        let mut state = AppState::demo();
        let start = state.now_ms();
        state.toasts.push(AppToast {
            id: 99,
            message: "Paused".into(),
            kind: ToastKind::Info,
            undo_action: None,
            mail_id: None,
            created_ms: start - 1_000,
            duration_ms: 2_000,
        });
        state.set_toast_hover_pause(99, true);
        state.fixed_now_ms = Some(start + 1_500);
        state.poll_shell(0.0);
        assert_eq!(state.toasts.len(), 1, "hovering pauses expiry");

        state.set_toast_hover_pause(99, false);
        assert_eq!(state.toasts[0].duration_ms, 1_000);
        state.fixed_now_ms = Some(start + 2_499);
        state.poll_shell(0.0);
        assert_eq!(state.toasts.len(), 1);
        state.fixed_now_ms = Some(start + 2_500);
        state.poll_shell(0.0);
        assert!(state.toasts.is_empty());
    }

    #[test]
    fn forward_prepares_one_backend_draft_and_opens_it() {
        let mut state = AppState::demo();
        let draft_count = state.drafts.len();
        state.open_forward("work-001");
        assert!(state.compose.is_none(), "preparation is asynchronous");
        assert!(state.forward_preparation.is_some());
        assert!(state.mail_mutation_busy("work-001"));
        assert_eq!(
            state
                .pending_commands
                .iter()
                .filter(|command| matches!(command, BackendCommand::PrepareForward { .. }))
                .count(),
            1
        );
        state.open_forward("work-001");
        assert_eq!(
            state
                .pending_commands
                .iter()
                .filter(|command| matches!(command, BackendCommand::PrepareForward { .. }))
                .count(),
            1,
            "a busy forward does not submit a duplicate"
        );

        assert!(state.finish_demo_mail_mutations());
        let compose = state.compose.as_ref().expect("forward draft opens");
        assert_eq!(compose.subject.text, "Fwd: Atlas launch checklist");
        assert!(compose.to.text.is_empty());
        assert!(
            compose
                .body
                .text
                .contains("---------- Forwarded message ----------")
        );
        assert!(
            compose
                .body
                .text
                .contains("From: Maya Chen <maya.chen@example.org>")
        );
        assert!(
            compose
                .body
                .text
                .contains("To: Alex Morgan <alex.morgan@example.com>")
        );
        assert!(
            compose
                .body
                .text
                .contains("The remaining risk is the email migration window.")
        );
        assert_eq!(state.drafts.len(), draft_count + 1);
        let draft = state.drafts.last().expect("forward draft saved");
        assert_eq!(draft.in_reply_to, None);
        assert_eq!(draft.thread_id, None);
        assert_eq!(draft.references, None);
        assert!(state.forward_preparation.is_none());
        assert!(!state.mail_mutation_busy("work-001"));
    }

    #[test]
    fn forward_completion_after_compose_generation_change_stays_in_background() {
        let mut state = AppState::demo();
        state.open_forward("work-001");
        state.open_new_compose();
        assert!(state.finish_demo_mail_mutations());
        let compose = state
            .compose
            .as_ref()
            .expect("replacement composer remains");
        assert!(compose.subject.text.is_empty());
        assert_eq!(
            state.status_note.as_deref(),
            Some(
                "Forward finished in the background. Check Drafts for recovery. No mail was sent."
            )
        );
    }

    #[test]
    fn forward_completion_after_navigation_change_stays_in_background() {
        let mut state = AppState::demo();
        state.open_forward("work-001");
        state.account_filter = Some("acct-personal".into());
        assert!(state.finish_demo_mail_mutations());
        assert!(state.compose.is_none());
        assert_eq!(
            state.status_note.as_deref(),
            Some(
                "Forward finished in the background. Check Drafts for recovery. No mail was sent."
            )
        );
    }

    #[test]
    fn forward_failure_uses_exact_no_send_notice_and_clears_mutation() {
        let mut state = AppState::demo();
        state.open_forward("work-001");
        let request = state.forward_preparation.clone().expect("forward request");
        state.finish_forward_preparation(
            "work-001",
            "acct-work",
            request.request_id,
            Err("synthetic failure".into()),
        );
        assert!(state.compose.is_none());
        assert!(!state.mail_mutation_busy("work-001"));
        assert_eq!(
            state.status_note.as_deref(),
            Some("Forward could not be prepared. No mail was sent.")
        );
    }

    #[test]
    fn f6_cycles_shell_regions() {
        let mut state = AppState::demo();
        assert_eq!(state.focus_region, ShellRegion::List);
        assert!(state.handle_key_shortcut(Key::Function(6), Mods::default()));
        assert_eq!(
            state.focus_region,
            ShellRegion::Sidebar,
            "a closed reader is skipped"
        );
        assert!(state.handle_key_shortcut(
            Key::Function(6),
            Mods {
                shift: true,
                ..Mods::default()
            }
        ));
        assert_eq!(state.focus_region, ShellRegion::List);
        state.dialog = Some(DialogKind::Shortcuts);
        assert!(
            !state.handle_key_shortcut(Key::Function(6), Mods::default()),
            "dialogs keep their focus scope"
        );
    }
}
