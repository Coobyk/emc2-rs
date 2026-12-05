use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use emc2_core::{
    Account, AccountCredentials, AvailabilitySettings, BusyPeriod, CalendarEvent,
    CalendarEventSource, Commitment, CommitmentStatus, ComposePreferences, ComposeTemplate,
    ContactImportFormat, DraftContent, InboxTab, Mail, MailSearchMatch, OfferCheckInput,
    OutboxState, Project, Provider, ReadFilter, RelevanceFilter, Rule, SavedViewDefinition,
    SavedViewKind, SavedViewSort, SendPayload, StoredAccount, WorkSession, WorkSessionStatus,
    preview_contact_import,
};
use emc2_store::{
    DataKey, MailStore, StoreError, backup_sha256, encode_key_for_environment, generate_key,
    resolve_data_key,
};
use rusqlite::Connection;
use uuid::Uuid;

struct TempProfile {
    path: PathBuf,
}

impl TempProfile {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("emc2-store-test-{name}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempProfile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn open_store(profile: &TempProfile) -> MailStore {
    MailStore::open_with_key(&profile.path, generate_key()).unwrap()
}

fn account(id: &str) -> StoredAccount {
    StoredAccount {
        account: Account {
            id: id.into(),
            email: format!("{id}@example.com"),
            name: Some(format!("Owner {id}")),
            provider: Provider::Fastmail,
            error: None,
            sync_failure: None,
            sync_warning: None,
            sync_status: None,
        },
        has_synced: Some(true),
        credentials: AccountCredentials::default(),
    }
}

fn save_account(store: &MailStore, id: &str) {
    store.save_account(&account(id)).unwrap();
}

fn mail(account_id: &str, id: &str, subject: &str, body: &str) -> Mail {
    Mail::new(
        format!("{account_id}:{id}"),
        account_id,
        format!("remote-{id}"),
        "Alice Sender",
        "alice@example.com",
        format!("{account_id}@example.com"),
        subject,
        body,
        body,
        1_700_000_000_000,
    )
}

fn draft_content(subject: &str) -> DraftContent {
    DraftContent {
        html: None,
        invitation: None,
        cc: None,
        bcc: None,
        attachments: None,
        to: vec!["person@example.com".into()],
        subject: subject.into(),
        body: "Draft body".into(),
        in_reply_to: None,
        thread_id: None,
        references: None,
        send_unknown: Some(false),
    }
}

fn payload_from(draft: &emc2_core::Draft) -> SendPayload {
    SendPayload {
        account_id: draft.account_id.clone(),
        html: draft.html.clone(),
        invitation: draft.invitation.clone(),
        cc: draft.cc.clone(),
        bcc: draft.bcc.clone(),
        attachments: draft.attachments.clone(),
        to: draft.to.clone(),
        subject: draft.subject.clone(),
        body: draft.body.clone(),
        in_reply_to: draft.in_reply_to.clone(),
        thread_id: draft.thread_id.clone(),
        references: draft.references.clone(),
        send_unknown: Some(draft.send_unknown),
    }
}

fn commitment(id: &str, account_id: &str) -> Commitment {
    Commitment {
        id: id.into(),
        account_id: account_id.into(),
        source_mail_id: format!("{account_id}:m1"),
        text: "Follow up".into(),
        reason: "Promised in mail".into(),
        status: CommitmentStatus::NeedsWork,
        due_at: None,
        due_date: None,
        follow_up_at: None,
        evidence_mail_ids: vec![format!("{account_id}:m1")],
        project_id: None,
        revision: 0,
        updated_at: 0,
        history: Vec::new(),
        source_unavailable: None,
    }
}

fn project(id: &str, account_id: &str) -> Project {
    Project {
        id: id.into(),
        name: "Launch".into(),
        source_mail_ids: vec![format!("{account_id}:m1")],
        account_ids: vec![account_id.into()],
        cross_account_confirmed: false,
        revision: 0,
        updated_at: 0,
    }
}

fn event(id: &str, start: &str, end: &str, work_session: Option<WorkSession>) -> CalendarEvent {
    CalendarEvent {
        id: id.into(),
        source: CalendarEventSource::Local,
        title: id.into(),
        start: start.into(),
        end: end.into(),
        all_day: false,
        account_id: None,
        location: None,
        description: None,
        meet_link: None,
        attendees: Vec::new(),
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
        work_session,
    }
}

fn view_definition() -> SavedViewDefinition {
    SavedViewDefinition {
        view: SavedViewKind::Inbox,
        tab: InboxTab::Primary,
        query: String::new(),
        account_filter: "all".into(),
        label_filter: "all".into(),
        read_filter: ReadFilter::All,
        relevance_filter: RelevanceFilter::All,
        sort: SavedViewSort::Newest,
    }
}

#[test]
fn sqlite_schema_pragmas_and_values_are_encrypted() {
    let profile = TempProfile::new("schema");
    let store = open_store(&profile);
    save_account(&store, "a");
    store
        .save_mail(&mail(
            "a",
            "m1",
            "wire-compatible subject",
            "wire-compatible body",
        ))
        .unwrap();

    let conn = Connection::open(profile.path.join("mail.sqlite")).unwrap();
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    let synchronous: i64 = conn
        .query_row("PRAGMA synchronous", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal.to_lowercase(), "wal");
    assert_eq!(synchronous, 2);
    let schema: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'records'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(schema.contains("kind TEXT"));
    assert!(schema.contains("id TEXT"));
    assert!(schema.contains("value TEXT NOT NULL"));
    assert!(schema.contains("PRIMARY KEY"));
    let values: Vec<String> = conn
        .prepare("SELECT value FROM records")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(|row| row.unwrap())
        .collect();
    assert!(!values.is_empty());
    assert!(values.iter().all(|value| {
        !value.contains("wire-compatible") && !value.contains("a@example.com") && value.len() > 64
    }));
}

#[test]
fn missing_and_invalid_keys_never_replace_an_existing_database() {
    let profile = TempProfile::new("keys");
    let key = generate_key();
    let store = MailStore::open_with_key(&profile.path, key).unwrap();
    save_account(&store, "a");
    drop(store);

    let err = resolve_data_key(&profile.path, None).unwrap_err();
    assert!(matches!(err, StoreError::MissingKey));

    fs::write(profile.path.join("key"), b"bad").unwrap();
    let err = resolve_data_key(&profile.path, None).unwrap_err();
    assert!(matches!(err, StoreError::InvalidKey));

    fs::write(profile.path.join("key"), [7u8; 32]).unwrap();
    let resolved = resolve_data_key(&profile.path, None).unwrap();
    assert_eq!(resolved.1, emc2_store::KeySource::LocalFile);
    assert!(profile.path.join("mail.sqlite").exists());

    let wrong_key = MailStore::open_with_key(&profile.path, generate_key()).unwrap();
    assert!(matches!(
        wrong_key.list_accounts().unwrap_err(),
        StoreError::Crypto
    ));
}

#[test]
fn transactions_roll_back_every_record_on_error() {
    let profile = TempProfile::new("transaction");
    let store = open_store(&profile);
    let result = store.with_transaction(|session| {
        session.put_record("config", "transaction-test", &"value")?;
        Err::<(), _>(StoreError::InvalidInput("rollback".into()))
    });
    assert!(matches!(result, Err(StoreError::InvalidInput(_))));
    assert!(
        store
            .get_record::<String>("config", "transaction-test")
            .unwrap()
            .is_none()
    );
}

#[test]
fn explicit_environment_key_decodes_and_rejects_noncanonical_values() {
    let key = generate_key();
    let encoded = encode_key_for_environment(&key);
    let decoded = DataKey::from_base64(&encoded).unwrap();
    assert_eq!(decoded.to_base64(), key.to_base64());
    assert!(DataKey::from_base64(&encoded[..encoded.len() - 2]).is_err());
    assert!(DataKey::from_base64("AAAA").is_err());
}

#[test]
fn mail_summaries_refresh_and_search_uses_body_with_typo_fallback() {
    let profile = TempProfile::new("mail-search");
    let store = open_store(&profile);
    save_account(&store, "a");
    let original = mail(
        "a",
        "m1",
        "Quarterly roadmap",
        "Please confirm your presence at the roadmap review.",
    );
    store.save_mail(&original).unwrap();
    let summaries = store.list_mail_summaries().unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].id, "a:m1");
    assert!(!summaries[0].content_version.is_empty());

    let exact = store.search_cached_mail("presence").unwrap();
    assert!(
        exact
            .matches
            .iter()
            .any(|found| matches!(found, MailSearchMatch::Mail { id, .. } if id == "a:m1"))
    );
    assert!(exact.typos.is_none());

    let typo = store.search_cached_mail("presece").unwrap();
    assert_eq!(typo.typos, Some(true));
    assert!(
        typo.matches
            .iter()
            .any(|found| matches!(found, MailSearchMatch::Mail { id, .. } if id == "a:m1"))
    );

    let mut changed = original.clone();
    changed.subject = "Changed subject".into();
    store.save_mail(&changed).unwrap();
    let summary = store.list_mail_summaries().unwrap().remove(0);
    assert_eq!(summary.subject, "Changed subject");
    assert_ne!(summary.content_version, summaries[0].content_version);
    store.delete_mail("a:m1").unwrap();
    assert!(store.get_mail("a:m1").unwrap().is_none());
    assert!(store.list_mail_summaries().unwrap().is_empty());
}

#[test]
fn draft_revisions_are_optimistic_and_delete_requires_current_revision() {
    let profile = TempProfile::new("drafts");
    let store = open_store(&profile);
    save_account(&store, "a");
    let mut invalid = draft_content("Invalid");
    invalid.subject = "x".repeat(999);
    assert!(matches!(
        store.create_draft("a", invalid).unwrap_err(),
        StoreError::InvalidInput(_)
    ));
    let mut calendar = draft_content("Calendar");
    calendar.invitation = Some(serde_json::json!({"method": "REQUEST"}));
    assert!(matches!(
        store.create_draft("a", calendar).unwrap_err(),
        StoreError::InvalidInput(_)
    ));

    let draft = store.create_draft("a", draft_content("First")).unwrap();
    assert_eq!(draft.revision, 1);
    let mut content = draft.content();
    content.subject = "Updated".into();

    let stale = store
        .save_draft("a", &draft.id, content.clone(), draft.revision + 9)
        .unwrap_err();
    assert!(matches!(stale, StoreError::RevisionConflict { .. }));
    let saved = store
        .save_draft("a", &draft.id, content, draft.revision)
        .unwrap();
    assert_eq!(saved.revision, 2);
    assert_eq!(saved.subject, "Updated");

    assert!(matches!(
        store.delete_draft("a", &draft.id, 1, false).unwrap_err(),
        StoreError::RevisionConflict { .. }
    ));
    store.delete_draft("a", &draft.id, 2, false).unwrap();
    assert!(store.get_draft("a", &draft.id).unwrap().is_none());
}

#[test]
fn outbox_undo_schedule_unknown_and_restart_recovery_follow_the_state_machine() {
    let profile = TempProfile::new("outbox");
    let store = open_store(&profile);
    save_account(&store, "a");
    let preferences = ComposePreferences {
        undo_send_seconds: Some(30),
        ..ComposePreferences::default()
    };
    store.save_compose_preferences(&preferences).unwrap();

    let draft = store.create_draft("a", draft_content("Undo")).unwrap();
    let payload = payload_from(&draft);
    let queued = store
        .enqueue_outbox(payload.clone(), &draft.id, draft.revision, None)
        .unwrap();
    assert_eq!(queued.state, OutboxState::Pending);
    assert!(queued.due_at >= queued.created_at + 29_000);
    let duplicate = store
        .enqueue_outbox(payload.clone(), &draft.id, draft.revision, None)
        .unwrap();
    assert_eq!(duplicate.id, queued.id);

    let restored = store.cancel_outbox_to_draft(&queued.id).unwrap();
    assert_eq!(restored.revision, draft.revision + 1);
    assert!(!restored.send_unknown);
    assert!(store.get_outbox(&queued.id).unwrap().is_none());

    let future = chrono::Utc::now().timestamp_millis() + 60 * 60 * 1000;
    let scheduled = store
        .enqueue_outbox(payload, &restored.id, restored.revision, Some(future))
        .unwrap();
    assert_eq!(scheduled.scheduled_for, Some(future));
    assert_eq!(store.recover_pending_on_restart().unwrap(), 1);
    let review = store.get_outbox(&scheduled.id).unwrap().unwrap().status;
    assert!(review.review);
    let rescheduled = store
        .reschedule_outbox(&scheduled.id, future + 60_000)
        .unwrap();
    assert!(!rescheduled.review);

    store.mark_outbox_submitting(&scheduled.id).unwrap();
    assert!(matches!(
        store.cancel_outbox_to_draft(&scheduled.id).unwrap_err(),
        StoreError::Conflict(_)
    ));
    assert_eq!(store.recover_pending_on_restart().unwrap(), 1);
    let interrupted = store.get_outbox(&scheduled.id).unwrap().unwrap().status;
    assert_eq!(interrupted.state, OutboxState::Unknown);
    assert!(interrupted.review);
    let recovered = store.cancel_outbox_to_draft(&scheduled.id).unwrap();
    assert!(recovered.send_unknown);

    let sent_draft = store
        .create_draft("a", draft_content("Send success"))
        .unwrap();
    let sent_payload = payload_from(&sent_draft);
    let sent = store
        .enqueue_outbox(sent_payload, &sent_draft.id, sent_draft.revision, None)
        .unwrap();
    store.mark_outbox_submitting(&sent.id).unwrap();
    let done = store
        .mark_outbox_sent(&sent.id, Some("Sent copy unavailable".into()))
        .unwrap();
    assert_eq!(done.state, OutboxState::Sent);
    assert_eq!(done.warning.as_deref(), Some("Sent copy unavailable"));
    assert!(store.get_draft("a", &sent_draft.id).unwrap().is_none());
}

#[test]
fn contacts_import_recents_saved_views_and_settings_round_trip() {
    let profile = TempProfile::new("contacts-settings");
    let store = open_store(&profile);
    save_account(&store, "a");
    assert!(!store.get_mcp_settings().unwrap().enabled);
    assert!(!store.get_mcp_settings().unwrap().allow_sending);

    assert!(matches!(
        store
            .create_contact("a", "Bad\nName", "bad@example.com")
            .unwrap_err(),
        StoreError::InvalidInput(_)
    ));
    assert!(matches!(
        store
            .create_contact("a", "Bad Address", "not-an-address")
            .unwrap_err(),
        StoreError::InvalidInput(_)
    ));
    let existing = store
        .create_contact("a", "Old Name", "old@example.com")
        .unwrap();
    let content = "name,email\nNew Person,new@example.com\nRenamed Person,old@example.com\n";
    let before = store.list_contacts().unwrap();
    let preview =
        preview_contact_import(content, ContactImportFormat::Csv, "a", &before, true).unwrap();
    assert_eq!(preview.added, 1);
    assert_eq!(preview.updated, 1);
    let applied = store
        .apply_contact_import(
            content,
            ContactImportFormat::Csv,
            "a",
            true,
            &preview.revision,
        )
        .unwrap();
    assert_eq!(applied.added, 1);
    assert!(
        store
            .list_contacts()
            .unwrap()
            .iter()
            .any(|contact| contact.email == "new@example.com")
    );
    assert_eq!(
        store
            .list_contacts()
            .unwrap()
            .iter()
            .find(|contact| contact.id == existing.id)
            .unwrap()
            .name,
        "Renamed Person"
    );
    assert!(matches!(
        store
            .apply_contact_import(
                content,
                ContactImportFormat::Csv,
                "a",
                true,
                &preview.revision
            )
            .unwrap_err(),
        StoreError::Conflict(_)
    ));
    assert!(matches!(
        store
            .create_contact("a", "Duplicate", "NEW@example.com")
            .unwrap_err(),
        StoreError::Conflict(_)
    ));

    assert!(
        store
            .record_recent_recipient("a", "a@example.com")
            .unwrap()
            .is_none()
    );
    let recent = store
        .record_recent_recipient("a", "person@example.com")
        .unwrap()
        .unwrap();
    assert_eq!(recent.email, "person@example.com");
    assert_eq!(store.list_recent_recipients(Some("a")).unwrap().len(), 1);

    let view = store.create_view("Important", view_definition()).unwrap();
    let mut renamed = view.clone();
    renamed.name = "Renamed".into();
    assert!(matches!(
        store.save_view(&renamed, view.revision + 1).unwrap_err(),
        StoreError::RevisionConflict { .. }
    ));
    let saved = store.save_view(&renamed, view.revision).unwrap();
    assert_eq!(saved.revision, 2);
    store.delete_view(&view.id, 2).unwrap();

    let settings = emc2_core::McpSettings {
        enabled: true,
        allow_sending: false,
        token: Some("token".into()),
        endpoint: None,
    };
    store.save_mcp_settings(&settings).unwrap();
    assert_eq!(store.get_mcp_settings().unwrap(), settings);
    let mut config = BTreeMap::new();
    config.insert("theme".into(), "dark".into());
    store.save_config(&config).unwrap();
    assert_eq!(store.get_config().unwrap(), config);
    store.set_last_sync(123).unwrap();
    assert_eq!(store.get_last_sync().unwrap(), Some(123));
}

#[test]
fn workspace_revisions_commitment_history_and_work_session_conflicts() {
    let profile = TempProfile::new("workspace");
    let store = open_store(&profile);
    save_account(&store, "a");

    let mut first = commitment("c1", "a");
    first.text = "First text".into();
    let saved = store.save_commitment(&first, None).unwrap();
    assert_eq!(saved.revision, 1);
    assert_eq!(saved.history.len(), 1);
    let mut update = saved.clone();
    update.status = CommitmentStatus::Done;
    let updated = store.save_commitment(&update, Some(1)).unwrap();
    assert_eq!(updated.revision, 2);
    assert_eq!(updated.history.len(), 2);
    assert!(matches!(
        store.save_commitment(&update, Some(1)).unwrap_err(),
        StoreError::RevisionConflict { .. }
    ));

    let project = store.save_project(&project("p1", "a"), None).unwrap();
    assert_eq!(project.revision, 1);
    assert_eq!(store.workspace().unwrap().projects.len(), 1);

    let ordinary = event(
        "ordinary",
        "2030-01-10T10:00:00Z",
        "2030-01-10T11:00:00Z",
        None,
    );
    store.save_calendar_event(&ordinary, None).unwrap();
    let session = WorkSession {
        commitment_id: "c1".into(),
        busy: true,
        status: WorkSessionStatus::Planned,
        creation_input: "test".into(),
    };
    let conflict = event(
        "work-1",
        "2030-01-10T10:30:00Z",
        "2030-01-10T11:30:00Z",
        Some(session.clone()),
    );
    assert!(matches!(
        store.save_calendar_event(&conflict, None).unwrap_err(),
        StoreError::Conflict(_)
    ));
    let mut free = conflict.clone();
    free.id = "work-free".into();
    free.work_session.as_mut().unwrap().busy = false;
    let saved_free = store.save_calendar_event(&free, None).unwrap();
    assert_eq!(saved_free.revision, 1);
    let finished = store
        .transition_work_session("work-free", 1, WorkSessionStatus::Finished)
        .unwrap();
    assert_eq!(
        finished.work_session.unwrap().status,
        WorkSessionStatus::Finished
    );
}

#[test]
fn seed_dataset_populates_only_synthetic_records() {
    let profile = TempProfile::new("seed");
    let store = open_store(&profile);
    let dataset = emc2_core::SyntheticDataset::demo();
    store.seed_dataset(&dataset).unwrap();
    assert!(!store.list_accounts().unwrap().is_empty());
    assert!(
        store
            .list_accounts()
            .unwrap()
            .iter()
            .all(|account| account.account.email.contains("@example."))
    );
    assert!(!store.list_mails().unwrap().is_empty());
    assert!(!store.workspace().unwrap().commitments.is_empty());
}

#[test]
fn encrypted_backup_round_trips_verifies_checksum_and_never_overwrites() {
    let source_profile = TempProfile::new("backup-source");
    let source = open_store(&source_profile);
    save_account(&source, "a");
    let mut pinned_mail = mail("a", "m1", "Backup mail", "Backup body");
    pinned_mail.pinned = Some(true);
    source.save_mail(&pinned_mail).unwrap();
    let draft = source
        .create_draft("a", draft_content("Backup draft"))
        .unwrap();
    source
        .save_commitment(&commitment("c1", "a"), None)
        .unwrap();
    source.save_project(&project("p1", "a"), None).unwrap();
    source
        .save_rule(&Rule::user(
            "r1",
            "alice@example.com",
            "important",
            emc2_core::Category::Important,
            3,
        ))
        .unwrap();
    let mut compose = ComposePreferences::default();
    compose.templates.push(ComposeTemplate {
        id: "t1".into(),
        name: "Hello".into(),
        subject: "Hello".into(),
        body: "Template body".into(),
    });
    compose.signatures.insert("a".into(), "Signature".into());
    source.save_compose_preferences(&compose).unwrap();

    let backup = source
        .export_backup("correct horse battery staple")
        .unwrap();
    assert_eq!(backup.sha256, backup_sha256(&backup.file));
    assert!(backup.file.contains("emc2-workspace-backup"));
    assert!(!backup.file.contains("Backup draft"));

    let target_profile = TempProfile::new("backup-target");
    let target = open_store(&target_profile);
    let mut remapped_account = account("b");
    remapped_account.account.email = "a@example.com".into();
    target.save_account(&remapped_account).unwrap();
    let mut target_mail = mail("b", "m1", "Backup mail", "Backup body");
    target_mail.pinned = None;
    target.save_mail(&target_mail).unwrap();
    let report = target
        .import_backup(&backup.file, "correct horse battery staple", &backup.sha256)
        .unwrap();
    assert_eq!(report.added.get("draft"), Some(&1));
    assert_eq!(report.added.get("commitment"), Some(&1));
    assert_eq!(target.list_commitments().unwrap().len(), 1);
    assert_eq!(target.list_commitments().unwrap()[0].account_id, "b");
    assert_eq!(target.list_commitments().unwrap()[0].source_mail_id, "b:m1");
    assert_eq!(target.list_projects().unwrap().len(), 1);
    assert_eq!(target.list_projects().unwrap()[0].account_ids, vec!["b"]);
    assert_eq!(target.list_rules().unwrap().len(), 1);
    assert_eq!(
        target.get_draft("b", &draft.id).unwrap().unwrap().subject,
        "Backup draft"
    );
    assert_eq!(target.get_compose_preferences().unwrap().templates.len(), 1);
    assert!(
        target
            .get_compose_preferences()
            .unwrap()
            .signatures
            .contains_key("b")
    );
    assert_eq!(target.get_mail("b:m1").unwrap().unwrap().pinned, Some(true));
    assert!(
        target
            .list_records::<emc2_store::WorkspaceMailState>("workspaceMailState")
            .unwrap()
            .is_empty()
    );

    let second = target
        .import_backup(&backup.file, "correct horse battery staple", &backup.sha256)
        .unwrap();
    assert_eq!(second.skipped.get("draft"), Some(&1));
    assert_eq!(target.list_commitments().unwrap().len(), 1);

    assert!(matches!(
        target
            .import_backup(
                &backup.file,
                "correct horse battery staple",
                &"0".repeat(64)
            )
            .unwrap_err(),
        StoreError::ChecksumMismatch
    ));
    assert!(matches!(
        target
            .import_backup(&backup.file, "wrong wrong wrong wrong", &backup.sha256)
            .unwrap_err(),
        StoreError::Backup(_)
    ));
    let tampered = backup.file.replacen("\"version\":1", "\"version\":2", 1);
    assert!(matches!(
        target
            .import_backup(
                &tampered,
                "correct horse battery staple",
                &backup_sha256(&tampered)
            )
            .unwrap_err(),
        StoreError::Backup(_)
    ));
}

#[test]
fn embedded_attachment_bytes_are_encrypted_and_roundtrip() {
    let profile = TempProfile::new("embedded-attachment");
    let store = open_store(&profile);
    save_account(&store, "acct");
    let mut message = mail("acct", "embedded", "Embedded image", "Body");
    let bytes = vec![137, 80, 78, 71, 1, 2, 3];
    message.html = Some(Some(
        r#"<html><body><img src="cid:logo"></body></html>"#.to_string(),
    ));
    message.attachments = Some(vec![emc2_core::MailAttachment {
        id: "attachment-1".into(),
        filename: "logo.png".into(),
        content_type: "image/png".into(),
        size: bytes.len() as u64,
        unavailable: None,
        content_id: Some(Some("logo".into())),
        upload_id: None,
        source_index: Some(0),
        remote_part: None,
        size_is_estimate: None,
        content: Some(bytes.clone()),
    }]);

    store.save_mail(&message).expect("save embedded mail");
    assert_eq!(
        store
            .get_attachment_bytes(&message.id, "attachment-1")
            .expect("read attachment"),
        Some(bytes)
    );
    let persisted = store
        .get_mail(&message.id)
        .expect("read mail")
        .expect("mail");
    let attachment = &persisted.attachments.as_ref().expect("attachments")[0];
    assert_eq!(attachment.unavailable, None);
    assert_eq!(attachment.content, None);

    let database = profile.path.join("mail.sqlite");
    let conn = Connection::open(database).expect("open raw sqlite");
    let encrypted: String = conn
        .query_row(
            "SELECT value FROM records WHERE kind = 'attachment' AND id = ?",
            [format!("{}:attachment-1", message.id)],
            |row| row.get(0),
        )
        .expect("encrypted attachment record");
    assert!(!encrypted.contains("logo.png"));
    assert!(!encrypted.contains("aW1hZ2U"));
}

#[test]
fn availability_offers_validate_source_identity_and_exclude_local_busy_time() {
    let profile = TempProfile::new("availability-offers");
    let store = open_store(&profile);
    save_account(&store, "acct");
    let message = mail("acct", "offer-source", "Planning", "Can we meet?");
    store.save_mail(&message).unwrap();
    let source = store.offer_source_info(&message.id).unwrap();
    assert_eq!(source.recipient, "alice@example.com");
    assert_eq!(source.fingerprint.len(), 64);

    let settings = AvailabilitySettings {
        days: vec![0, 1, 2, 3, 4, 5, 6],
        start: "00:00".into(),
        end: "23:59".into(),
        duration_minutes: 60,
        buffer_minutes: 0,
        time_zone: "UTC".into(),
    };
    store.save_availability_settings(&settings).unwrap();
    let day = (chrono::Utc::now() + chrono::Duration::days(2))
        .format("%Y-%m-%d")
        .to_string();
    store
        .save_calendar_event(
            &event(
                "busy",
                &format!("{day}T12:00:00.000Z"),
                &format!("{day}T13:00:00.000Z"),
                None,
            ),
            None,
        )
        .unwrap();
    let input = OfferCheckInput {
        id: Uuid::new_v4().to_string(),
        source_mail_id: message.id.clone(),
        fingerprint: source.fingerprint.clone(),
        first_day: day.clone(),
        last_day: day,
        google: vec![],
    };
    let offer = store.check_calendar_offer(&input).unwrap();
    assert_eq!(offer.account_id, "acct");
    assert_eq!(offer.recipient, "alice@example.com");
    assert!(!offer.slots.is_empty());
    assert!(
        offer
            .slots
            .iter()
            .all(|slot| slot.start != format!("{}T12:00:00.000Z", input.first_day))
    );
    let replay = store.check_calendar_offer(&input).unwrap();
    assert_eq!(replay, offer);
    let google_busy = BusyPeriod {
        start: offer.slots[0].start.clone(),
        end: offer.slots[0].end.clone(),
    };
    let mut google_input = input.clone();
    google_input.id = "google-offer".into();
    google_input.google = vec![emc2_core::BusySelection {
        account_id: "acct".into(),
        calendar_ids: vec!["primary".into()],
    }];
    let with_google = store
        .check_calendar_offer_with_google_busy(&google_input, &[google_busy])
        .unwrap();
    assert!(!with_google.slots.contains(&offer.slots[0]));
    let mut changed = input.clone();
    changed.fingerprint = "0".repeat(64);
    assert!(matches!(
        store.check_calendar_offer(&changed).unwrap_err(),
        StoreError::Conflict(_)
    ));
    let mut google = input.clone();
    google.id = Uuid::new_v4().to_string();
    google.google = vec![emc2_core::BusySelection {
        account_id: "acct".into(),
        calendar_ids: vec!["primary".into()],
    }];
    assert!(matches!(
        store.check_calendar_offer(&google).unwrap_err(),
        StoreError::Conflict(_)
    ));

    let draft = store
        .prepare_offer_draft(&offer.id, &message.id, &source.fingerprint, &[1, 0])
        .unwrap();
    assert_eq!(draft.account_id, "acct");
    assert_eq!(draft.to, vec!["alice@example.com"]);
    assert_eq!(draft.subject, "Re: Planning");
    assert!(
        draft
            .body
            .contains("Would one of these times work for you?")
    );
    assert!(draft.body.contains("Time zone: UTC"));
    assert!(draft.body.contains("These times are not reserved."));
    let replayed = store
        .prepare_offer_draft(&offer.id, &message.id, &source.fingerprint, &[0, 1])
        .unwrap();
    assert_eq!(replayed.id, draft.id);
    assert!(matches!(
        store
            .prepare_offer_draft(&offer.id, &message.id, &source.fingerprint, &[0])
            .unwrap_err(),
        StoreError::Conflict(_)
    ));

    let booked = store
        .book_calendar_offer(&offer.id, &message.id, &source.fingerprint, 0)
        .unwrap();
    assert_eq!(booked.source, CalendarEventSource::Local);
    assert_eq!(booked.account_id.as_deref(), Some("acct"));
    assert_eq!(booked.source_mail_id.as_deref(), Some(message.id.as_str()));
    assert_eq!(booked.attendees[0].email, "alice@example.com");
    let replayed_booking = store
        .book_calendar_offer(&offer.id, &message.id, &source.fingerprint, 0)
        .unwrap();
    assert_eq!(replayed_booking.id, booked.id);
    assert!(matches!(
        store
            .book_calendar_offer(&offer.id, &message.id, &source.fingerprint, 1)
            .unwrap_err(),
        StoreError::Conflict(_)
    ));
}
