use std::sync::Arc;

use emc2_core::{
    Account, AccountCredentials, DraftContent, Mail, OutboxState, Provider, SendPayload,
    StoredAccount,
};
use emc2_mail::{MailService, MockCall, MockTransport, SendResult};
use emc2_store::MailStore;

fn test_store() -> MailStore {
    let dir = std::env::temp_dir().join(format!("emc2-mail-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    MailStore::open(&dir).unwrap()
}

fn account(id: &str) -> StoredAccount {
    StoredAccount {
        account: Account {
            id: id.into(),
            email: format!("{id}@example.com"),
            name: Some("Synthetic User".into()),
            provider: Provider::Imap,
            error: None,
            sync_failure: None,
            sync_warning: None,
            sync_status: None,
        },
        has_synced: None,
        credentials: AccountCredentials::default(),
    }
}

fn mail(account_id: &str, remote: &str) -> Mail {
    let mut mail = Mail::new(
        format!("{account_id}:{remote}"),
        account_id,
        remote,
        "Sender",
        "sender@example.com",
        "user@example.com",
        "Project question?",
        "Project question preview",
        "Can you review the project?",
        1_704_067_200_000,
    );
    mail.unread = true;
    mail
}

fn draft_content() -> DraftContent {
    DraftContent {
        html: None,
        invitation: None,
        cc: None,
        bcc: None,
        attachments: None,
        to: vec!["recipient@example.com".into()],
        subject: "Synthetic send".into(),
        body: "Synthetic body".into(),
        in_reply_to: None,
        thread_id: None,
        references: None,
        send_unknown: None,
    }
}

fn payload(account_id: &str, content: &DraftContent) -> SendPayload {
    SendPayload {
        account_id: account_id.into(),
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
        send_unknown: Some(content.send_unknown.unwrap_or(false)),
    }
}

#[tokio::test]
async fn sync_classifies_and_preserves_local_flags() {
    let store = test_store();
    let account = account("a");
    store.save_account(&account).unwrap();
    let mut existing = mail("a", "1:1");
    existing.pinned = Some(true);
    existing.snoozed_until = Some(123);
    existing.handled = Some(emc2_core::MailHandled {
        at: 1,
        by: emc2_core::MailHandledBy::You,
        agent_id: None,
        agent_name: None,
        reason: None,
    });
    store.save_mail(&existing).unwrap();

    let transport = Arc::new(MockTransport::with_inbox(vec![mail("a", "1:1")]));
    let store = Arc::new(store);
    let service = MailService::new_shared(store.clone(), transport.clone());
    let synced = service.sync_account_with_limit("a", 10).await.unwrap();
    assert_eq!(synced.len(), 1);
    let saved = store.get_mail(&existing.id).unwrap().unwrap();
    assert_eq!(saved.pinned, Some(true));
    assert_eq!(saved.snoozed_until, Some(123));
    assert!(saved.handled.is_some());
    assert!(store.get_last_sync().unwrap().is_some());
    assert!(matches!(transport.calls()[0], MockCall::Sync { .. }));
}

#[tokio::test]
async fn archive_uses_provider_and_local_only_states_do_not() {
    let store = test_store();
    let account = account("a");
    store.save_account(&account).unwrap();
    let mut item = mail("a", "1:2");
    let original_snooze = chrono::Utc::now().timestamp_millis() + 60_000;
    item.snoozed_until = Some(original_snooze);
    store.save_mail(&item).unwrap();
    let transport = Arc::new(MockTransport::new());
    let store = Arc::new(store);
    let service = MailService::new_shared(store.clone(), transport.clone());

    let archived = service.archive_mail(&item.id).await.unwrap();
    assert!(archived.archived);
    assert_eq!(archived.snoozed_until, Some(original_snooze));
    assert!(
        transport
            .calls()
            .iter()
            .any(|call| matches!(call, MockCall::Archive { .. }))
    );

    let calls_before = transport.calls().len();
    let archived_handled = service.mark_handled(&item.id).err();
    assert!(
        archived_handled.is_some(),
        "archived mail cannot be marked handled"
    );
    let snoozed = service.snooze_mail(&item.id, Some(999)).err();
    assert!(snoozed.is_some(), "archived mail cannot be snoozed");
    let unarchived = {
        let mut m = archived.clone();
        m.archived = false;
        store.save_mail(&m).unwrap();
        m
    };
    let handled = service.mark_handled(&unarchived.id).unwrap();
    assert!(handled.handled.is_some());
    assert!(service.snooze_mail(&unarchived.id, Some(999)).is_err());
    let future_snooze = chrono::Utc::now().timestamp_millis() + 60_000;
    let snoozed = service
        .snooze_mail(&unarchived.id, Some(future_snooze))
        .unwrap();
    assert_eq!(snoozed.snoozed_until, Some(future_snooze));
    assert_eq!(
        transport.calls().len(),
        calls_before,
        "handled/snooze must remain local"
    );
}

#[tokio::test]
async fn sent_copy_warning_is_success_and_never_retried() {
    let store = test_store();
    let account = account("a");
    store.save_account(&account).unwrap();
    let content = draft_content();
    let draft = store.create_draft("a", content.clone()).unwrap();
    let status = store
        .enqueue_outbox(payload("a", &content), &draft.id, draft.revision, None)
        .unwrap();

    let transport = Arc::new(MockTransport::new());
    transport.push_send_result(Ok(SendResult {
        message_id: Some("synthetic-message".into()),
        sent_copy_warning: Some("Sent copy failed".into()),
    }));
    let store = Arc::new(store);
    let service = MailService::new_shared(store.clone(), transport.clone());
    let state = service.send_outbox_item(&status.id).await.unwrap();
    assert_eq!(state, OutboxState::Sent);
    let entry = store.get_outbox(&status.id).unwrap().unwrap();
    assert_eq!(entry.status.warning.as_deref(), Some("Sent copy failed"));
    let send_calls = transport
        .calls()
        .iter()
        .filter(|call| matches!(call, MockCall::Send { .. }))
        .count();
    assert_eq!(
        send_calls, 1,
        "a Sent-copy warning must never retry an accepted send"
    );
}

#[tokio::test]
async fn uncertain_transport_outcome_becomes_unknown_not_failed() {
    let store = test_store();
    let account = account("a");
    store.save_account(&account).unwrap();
    let content = draft_content();
    let draft = store.create_draft("a", content.clone()).unwrap();
    let status = store
        .enqueue_outbox(payload("a", &content), &draft.id, draft.revision, None)
        .unwrap();
    let transport = Arc::new(MockTransport::new());
    transport.push_send_result(Err(emc2_mail::MailError::transport(
        "connection dropped after DATA",
    )));
    let store = Arc::new(store);
    let service = MailService::new_shared(store.clone(), transport);
    assert_eq!(
        service.send_outbox_item(&status.id).await.unwrap(),
        OutboxState::Unknown
    );
}

fn invitation_mail(account_id: &str) -> Mail {
    let invitation = emc2_core::Invitation {
        uid: "validate-invite".into(),
        sequence: 1,
        method: emc2_core::InvitationMethod::Request,
        organizer: "organizer@example.com".into(),
        attendees: vec![emc2_core::InvitationAttendee {
            email: format!("{account_id}@example.com"),
            response: emc2_core::InvitationResponse::NeedsAction,
        }],
        title: "Validation meeting".into(),
        start: "2026-12-10T10:00:00.000Z".into(),
        end: "2026-12-10T11:00:00.000Z".into(),
        all_day: false,
        location: None,
        notes: None,
        meet_link: None,
    };
    let mut mail = mail(account_id, "calendar-invite");
    mail.address = "organizer@example.com".into();
    mail.invitation = Some(emc2_core::MailInvitation::Ok {
        invitation: serde_json::to_value(invitation).unwrap(),
    });
    mail
}

#[tokio::test]
async fn calendar_send_validates_current_draft_event_and_source() {
    let store = test_store();
    let account = account("a");
    store.save_account(&account).unwrap();
    let source = invitation_mail("a");
    store.save_mail(&source).unwrap();
    let fingerprint = emc2_core::invitation_fingerprint(&source);
    let draft = store
        .prepare_invitation_reply(
            &source.id,
            &fingerprint,
            emc2_core::InvitationResponse::Accepted,
            None,
        )
        .unwrap();
    let content = draft.content();
    let status = store
        .enqueue_outbox(payload("a", &content), &draft.id, draft.revision, None)
        .unwrap();
    let transport = Arc::new(MockTransport::new());
    let store = Arc::new(store);
    let service = MailService::new_shared(store.clone(), transport.clone());
    let state = service.send_outbox_item(&status.id).await.unwrap();
    assert_eq!(state, OutboxState::Sent);
    assert!(
        transport
            .calls()
            .iter()
            .any(|call| matches!(call, MockCall::Send { .. }))
    );
}

#[tokio::test]
async fn changed_calendar_event_fails_before_submission() {
    let store = test_store();
    let account = account("a");
    store.save_account(&account).unwrap();
    let source = invitation_mail("a");
    store.save_mail(&source).unwrap();
    let fingerprint = emc2_core::invitation_fingerprint(&source);
    let draft = store
        .prepare_invitation_reply(
            &source.id,
            &fingerprint,
            emc2_core::InvitationResponse::Accepted,
            None,
        )
        .unwrap();
    let content = draft.content();
    let status = store
        .enqueue_outbox(payload("a", &content), &draft.id, draft.revision, None)
        .unwrap();
    let mut event = store.list_calendar_events().unwrap()[0].clone();
    event = store
        .save_calendar_event(&event, Some(event.revision))
        .expect("advance event revision");
    assert_ne!(
        event.revision,
        draft.calendar_context.as_ref().unwrap().revision
    );
    let transport = Arc::new(MockTransport::new());
    let store = Arc::new(store);
    let service = MailService::new_shared(store.clone(), transport.clone());
    let state = service.send_outbox_item(&status.id).await.unwrap();
    assert_eq!(state, OutboxState::Failed);
    assert!(
        !transport
            .calls()
            .iter()
            .any(|call| matches!(call, MockCall::Send { .. }))
    );
}
