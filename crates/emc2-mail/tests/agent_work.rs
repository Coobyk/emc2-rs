use emc2_core::{
    Account, AccountCredentials, AgentAction, AgentGrant, AgentPayload, AgentProposal,
    AgentProposalPayload, AgentProposalStatus, AgentTool, CommitmentStatus, Mail, MailAttachment,
    MailDirection, Project, Provider, StoredAccount,
};
use emc2_mail::MailError;
use emc2_mail::agent::conversation_fingerprint;
use emc2_mail::agent_work::{
    AgentCommitmentInput, AgentProjectInput, create_agent_project, list_agent_commitments,
    list_agent_projects, track_agent_commitment,
};
use emc2_store::{MailStore, proposal_content_digest};
use uuid::Uuid;

const PROJECT_REQUEST: &str = "123e4567-e89b-42d3-a456-426614174000";
const COMMITMENT_REQUEST: &str = "123e4567-e89b-42d3-a456-426614174000";
const SECOND_REQUEST: &str = "123e4567-e89b-42d3-a456-426614174001";
const THIRD_REQUEST: &str = "123e4567-e89b-42d3-a456-426614174002";
const PROJECT_ID: &str = "agent-916cc9e70dd7949e8312c335b927e7b81b9650e19c12f520d6fe4bc5a883b064";
const COMMITMENT_ID: &str =
    "agent-bfc423c7579ed1b938b443c6752ea385b0e45259121400cd45bed782766972b5";

fn test_store() -> MailStore {
    let dir = std::env::temp_dir().join(format!("emc2-agent-work-test-{}", Uuid::new_v4()));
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
    Mail::new(
        format!("{account_id}:{remote}"),
        account_id,
        remote,
        "Sender",
        "sender@example.com",
        "user@example.com",
        "Synthetic project question",
        "Synthetic preview",
        "Can you review the synthetic project?",
        1_704_067_200_000,
    )
}

fn seeded_store() -> MailStore {
    let store = test_store();
    store.save_account(&account("a")).unwrap();
    store.save_account(&account("b")).unwrap();
    for remote in ["source", "evidence", "other"] {
        store.save_mail(&mail("a", remote)).unwrap();
    }
    store.save_mail(&mail("b", "source")).unwrap();
    store
}

fn work_grant(tools: Vec<AgentTool>) -> AgentGrant {
    AgentGrant {
        id: "agent-1".into(),
        name: "Synthetic work agent".into(),
        account_ids: vec!["a".into()],
        tools,
        token: "synthetic-token".into(),
        created_at: 1,
    }
}

fn all_work_tools() -> Vec<AgentTool> {
    vec![
        AgentTool::ListProjects,
        AgentTool::ListCommitments,
        AgentTool::CreateProject,
        AgentTool::TrackCommitment,
    ]
}

fn project_input(request_id: &str) -> AgentProjectInput {
    AgentProjectInput {
        request_id: request_id.into(),
        account_id: "a".into(),
        name: "Synthetic project".into(),
        source_mail_ids: vec!["a:source".into()],
    }
}

fn commitment_input(request_id: &str, project_id: Option<String>) -> AgentCommitmentInput {
    AgentCommitmentInput {
        request_id: request_id.into(),
        account_id: "a".into(),
        source_mail_id: "a:source".into(),
        text: "Send the first file".into(),
        reason: "Requested deliverable".into(),
        status: CommitmentStatus::NeedsWork,
        due_at: None,
        due_date: Some("2028-02-29".into()),
        follow_up_at: Some(1_845_896_400_000),
        evidence_mail_ids: vec!["a:evidence".into()],
        project_id,
    }
}

fn save_work_grant(store: &MailStore) {
    store
        .save_agent_grant(&work_grant(all_work_tools()))
        .unwrap();
}

#[test]
fn project_creation_uses_deterministic_ids_and_exact_idempotent_replay() {
    let store = seeded_store();
    save_work_grant(&store);
    let input = project_input(PROJECT_REQUEST);

    let project = create_agent_project(&store, "agent-1", input.clone()).unwrap();
    assert_eq!(project.id, PROJECT_ID);
    assert_eq!(project.account_ids, vec!["a"]);
    assert!(!project.cross_account_confirmed);
    assert_eq!(project.revision, 1);
    assert!(project.updated_at > 0);
    assert_eq!(store.list_projects().unwrap(), vec![project.clone()]);

    let replay = create_agent_project(&store, "agent-1", input.clone()).unwrap();
    assert_eq!(replay, project, "identical retry returns the saved record");

    let mut changed = input.clone();
    changed.name = "Changed project".into();
    let error = create_agent_project(&store, "agent-1", changed).unwrap_err();
    assert!(
        matches!(error, MailError::Conflict(_)),
        "differing reuse must conflict"
    );
    assert_eq!(store.list_projects().unwrap().len(), 1);

    let second = create_agent_project(&store, "agent-1", project_input(SECOND_REQUEST)).unwrap();
    assert_ne!(second.id, project.id);
    assert_eq!(store.list_projects().unwrap().len(), 2);
    assert!(
        store.list_agent_proposals().unwrap().is_empty(),
        "explicit local creation must not create proposals"
    );
}

#[test]
fn commitment_creation_normalizes_deadlines_and_preserves_revision_and_history() {
    let store = seeded_store();
    save_work_grant(&store);
    let project = create_agent_project(&store, "agent-1", project_input(PROJECT_REQUEST)).unwrap();
    let input = commitment_input(COMMITMENT_REQUEST, Some(project.id.clone()));

    let item = track_agent_commitment(&store, "agent-1", input.clone()).unwrap();
    assert_eq!(item.id, COMMITMENT_ID);
    assert_eq!(item.revision, 1);
    assert_eq!(item.due_date.as_deref(), Some("2028-02-29"));
    assert_eq!(item.due_at, Some(1_835_438_400_000));
    assert_eq!(item.follow_up_at, Some(1_845_896_400_000));
    assert_eq!(item.project_id.as_deref(), Some(project.id.as_str()));
    assert_eq!(item.history.len(), 1);
    assert_eq!(item.history[0].at, item.updated_at);
    assert_eq!(item.history[0].status, CommitmentStatus::NeedsWork);
    assert_eq!(item.history[0].evidence_mail_ids, vec!["a:evidence"]);

    let replay = track_agent_commitment(&store, "agent-1", input.clone()).unwrap();
    assert_eq!(
        replay, item,
        "identical retry returns the normalized record"
    );
    assert!(
        store.list_agent_proposals().unwrap().is_empty(),
        "explicit local creation must not create proposals"
    );

    let mut changed = input.clone();
    changed.text = "Changed deliverable".into();
    let error = track_agent_commitment(&store, "agent-1", changed).unwrap_err();
    assert!(
        matches!(error, MailError::Conflict(_)),
        "differing requestId reuse must conflict"
    );

    let second_input = commitment_input(SECOND_REQUEST, Some(project.id.clone()));
    let second = track_agent_commitment(&store, "agent-1", second_input).unwrap();
    assert_ne!(second.id, item.id);

    let mut user_edit = item.clone();
    user_edit.status = CommitmentStatus::Done;
    let user_edit = store
        .save_commitment(&user_edit, Some(item.revision))
        .unwrap();
    assert_eq!(user_edit.revision, 2);
    let error = track_agent_commitment(&store, "agent-1", input).unwrap_err();
    assert!(
        matches!(error, MailError::Conflict(_)),
        "a replay must not reopen or overwrite user-edited work"
    );
    assert_eq!(
        store
            .list_commitments()
            .unwrap()
            .into_iter()
            .find(|saved| saved.id == item.id)
            .unwrap()
            .status,
        CommitmentStatus::Done
    );
    assert!(
        list_agent_commitments(&store, "agent-1", "a")
            .unwrap()
            .into_iter()
            .any(|visible| visible.id == item.id),
        "closed work remains visible when its evidence is in scope"
    );
}

#[test]
fn invalid_inputs_and_missing_permissions_write_nothing() {
    let store = seeded_store();
    let valid_project = project_input(PROJECT_REQUEST);
    let valid_commitment = commitment_input(COMMITMENT_REQUEST, None);

    let error = create_agent_project(&store, "agent-1", valid_project.clone()).unwrap_err();
    assert!(matches!(error, MailError::Permission));
    let error = track_agent_commitment(&store, "agent-1", valid_commitment.clone()).unwrap_err();
    assert!(matches!(error, MailError::Permission));

    store
        .save_agent_grant(&work_grant(vec![
            AgentTool::ListProjects,
            AgentTool::ListCommitments,
        ]))
        .unwrap();
    assert!(matches!(
        create_agent_project(&store, "agent-1", valid_project.clone()).unwrap_err(),
        MailError::Permission
    ));
    assert!(matches!(
        track_agent_commitment(&store, "agent-1", valid_commitment.clone()).unwrap_err(),
        MailError::Permission
    ));
    save_work_grant(&store);

    let mut empty_sources = valid_project.clone();
    empty_sources.source_mail_ids.clear();
    let mut foreign_source = valid_project.clone();
    foreign_source.source_mail_ids = vec!["b:source".into()];
    let mut missing_source = valid_project.clone();
    missing_source.source_mail_ids = vec!["missing".into()];
    let mut invalid_project_request = valid_project.clone();
    invalid_project_request.request_id = "not-a-uuid".into();
    let mut foreign_account_project = valid_project.clone();
    foreign_account_project.account_id = "b".into();
    for input in [
        empty_sources,
        foreign_source,
        missing_source,
        invalid_project_request,
        foreign_account_project,
    ] {
        assert!(create_agent_project(&store, "agent-1", input).is_err());
    }

    let mut invalid_request = valid_commitment.clone();
    invalid_request.request_id = "not-a-uuid".into();
    let mut foreign_commitment_source = valid_commitment.clone();
    foreign_commitment_source.source_mail_id = "b:source".into();
    let mut foreign_evidence = valid_commitment.clone();
    foreign_evidence.evidence_mail_ids = vec!["b:source".into()];
    let mut missing_commitment_source = valid_commitment.clone();
    missing_commitment_source.source_mail_id = "missing".into();
    let mut invalid_date = valid_commitment.clone();
    invalid_date.due_date = Some("2027-02-29".into());
    let mut both_deadlines = valid_commitment.clone();
    both_deadlines.due_at = Some(1_845_896_400_000);
    let mut negative_follow_up = valid_commitment.clone();
    negative_follow_up.follow_up_at = Some(-1);
    let mut done = valid_commitment.clone();
    done.status = CommitmentStatus::Done;
    let mut cancelled = valid_commitment.clone();
    cancelled.status = CommitmentStatus::Cancelled;
    let mut missing_project = valid_commitment.clone();
    missing_project.project_id = Some("missing".into());
    for input in [
        invalid_request,
        foreign_commitment_source,
        foreign_evidence,
        missing_commitment_source,
        invalid_date,
        both_deadlines,
        negative_follow_up,
        done,
        cancelled,
        missing_project,
    ] {
        assert!(track_agent_commitment(&store, "agent-1", input).is_err());
    }

    assert!(store.list_projects().unwrap().is_empty());
    assert!(store.list_commitments().unwrap().is_empty());
}

#[test]
fn scoped_lists_hide_mixed_foreign_missing_and_historically_foreign_evidence() {
    let store = seeded_store();
    save_work_grant(&store);
    let project = create_agent_project(&store, "agent-1", project_input(PROJECT_REQUEST)).unwrap();
    let item = track_agent_commitment(
        &store,
        "agent-1",
        commitment_input(COMMITMENT_REQUEST, Some(project.id.clone())),
    )
    .unwrap();

    for project_record in [
        Project {
            id: "mixed".into(),
            name: "Foreign project label".into(),
            source_mail_ids: vec!["a:source".into(), "b:source".into()],
            account_ids: vec!["a".into(), "b".into()],
            cross_account_confirmed: true,
            revision: 0,
            updated_at: 0,
        },
        Project {
            id: "foreign".into(),
            name: "Foreign project label".into(),
            source_mail_ids: vec!["b:source".into()],
            account_ids: vec!["b".into()],
            cross_account_confirmed: false,
            revision: 0,
            updated_at: 0,
        },
        Project {
            id: "bad-sources".into(),
            name: "Foreign project label".into(),
            source_mail_ids: vec!["b:source".into()],
            account_ids: vec!["a".into()],
            cross_account_confirmed: false,
            revision: 0,
            updated_at: 0,
        },
        Project {
            id: "missing-sources".into(),
            name: "Foreign project label".into(),
            source_mail_ids: vec!["missing".into()],
            account_ids: vec!["a".into()],
            cross_account_confirmed: false,
            revision: 0,
            updated_at: 0,
        },
    ] {
        store.save_project(&project_record, None).unwrap();
    }

    let mut linked_mixed = item.clone();
    linked_mixed.id = "mixed".into();
    linked_mixed.text = "Foreign commitment label".into();
    linked_mixed.project_id = Some("mixed".into());
    let mut foreign = item.clone();
    foreign.id = "foreign".into();
    foreign.text = "Foreign commitment label".into();
    foreign.account_id = "b".into();
    foreign.source_mail_id = "b:source".into();
    foreign.evidence_mail_ids.clear();
    foreign.project_id = None;
    let mut bad_evidence = item.clone();
    bad_evidence.id = "bad-evidence".into();
    bad_evidence.text = "Foreign commitment label".into();
    bad_evidence.evidence_mail_ids = vec!["b:source".into()];
    bad_evidence.project_id = None;
    let mut bad_history = item.clone();
    bad_history.id = "bad-history".into();
    bad_history.text = "Foreign commitment label".into();
    bad_history.project_id = None;
    bad_history.history[0].evidence_mail_ids = vec!["b:source".into()];
    let mut missing_project = item.clone();
    missing_project.id = "missing-project".into();
    missing_project.text = "Foreign commitment label".into();
    missing_project.project_id = Some("missing".into());
    for commitment in [
        linked_mixed,
        foreign,
        bad_evidence,
        bad_history,
        missing_project,
    ] {
        store.save_commitment(&commitment, None).unwrap();
    }

    assert_eq!(
        list_agent_projects(&store, "agent-1", "a")
            .unwrap()
            .into_iter()
            .map(|project| project.id)
            .collect::<Vec<_>>(),
        vec![project.id.clone()]
    );
    assert_eq!(
        list_agent_commitments(&store, "agent-1", "a")
            .unwrap()
            .into_iter()
            .map(|commitment| commitment.id)
            .collect::<Vec<_>>(),
        vec![item.id.clone()]
    );

    store.delete_mail("a:source").unwrap();
    assert!(
        list_agent_projects(&store, "agent-1", "a")
            .unwrap()
            .is_empty()
    );
    assert!(
        list_agent_commitments(&store, "agent-1", "a")
            .unwrap()
            .is_empty()
    );
    assert!(create_agent_project(&store, "agent-1", project_input(PROJECT_REQUEST)).is_err());
    assert!(
        track_agent_commitment(
            &store,
            "agent-1",
            commitment_input(COMMITMENT_REQUEST, Some(project.id)),
        )
        .is_err()
    );
}

#[test]
fn replay_is_denied_after_grant_or_project_validity_changes() {
    let store = seeded_store();
    save_work_grant(&store);
    let project = create_agent_project(&store, "agent-1", project_input(PROJECT_REQUEST)).unwrap();
    let commitment = track_agent_commitment(
        &store,
        "agent-1",
        commitment_input(COMMITMENT_REQUEST, Some(project.id.clone())),
    )
    .unwrap();

    let mut without_project_tool = work_grant(all_work_tools());
    without_project_tool
        .tools
        .retain(|tool| *tool != AgentTool::CreateProject);
    store.save_agent_grant(&without_project_tool).unwrap();
    assert!(create_agent_project(&store, "agent-1", project_input(PROJECT_REQUEST)).is_err());

    let mut without_commitment_tool = work_grant(all_work_tools());
    without_commitment_tool
        .tools
        .retain(|tool| *tool != AgentTool::TrackCommitment);
    store.save_agent_grant(&without_commitment_tool).unwrap();
    assert!(
        track_agent_commitment(
            &store,
            "agent-1",
            commitment_input(COMMITMENT_REQUEST, Some(project.id.clone())),
        )
        .is_err()
    );

    save_work_grant(&store);
    store.delete_mail("a:evidence").unwrap();
    assert!(
        track_agent_commitment(
            &store,
            "agent-1",
            commitment_input(COMMITMENT_REQUEST, Some(project.id)),
        )
        .is_err()
    );
    assert_eq!(store.list_projects().unwrap().len(), 1);
    assert_eq!(store.list_commitments().unwrap().len(), 1);
    assert_eq!(
        store.list_commitments().unwrap()[0].id,
        commitment.id,
        "failed replay must not rewrite saved work"
    );
}

#[test]
fn legacy_due_at_derives_utc_date_and_empty_evidence_is_valid() {
    let store = seeded_store();
    save_work_grant(&store);
    let input = AgentCommitmentInput {
        request_id: THIRD_REQUEST.into(),
        account_id: " a ".into(),
        source_mail_id: " a:source ".into(),
        text: "  Wait for synthetic reply  ".into(),
        reason: "  Requested follow-up  ".into(),
        status: CommitmentStatus::Waiting,
        due_at: Some(1_845_896_400_000),
        due_date: None,
        follow_up_at: None,
        evidence_mail_ids: Vec::new(),
        project_id: None,
    };

    let item = track_agent_commitment(&store, "agent-1", input.clone()).unwrap();
    assert_eq!(item.account_id, "a");
    assert_eq!(item.source_mail_id, "a:source");
    assert_eq!(item.text, "Wait for synthetic reply");
    assert_eq!(item.reason, "Requested follow-up");
    assert_eq!(item.due_date.as_deref(), Some("2028-06-29"));
    assert_eq!(item.due_at, Some(1_845_896_400_000));
    assert!(item.evidence_mail_ids.is_empty());
    assert_eq!(item.history.len(), 1);
    assert_eq!(
        track_agent_commitment(&store, "agent-1", input).unwrap(),
        item
    );
}

#[test]
fn commitment_input_json_rejects_null_and_unknown_fields() {
    let input = commitment_input(COMMITMENT_REQUEST, None);
    let value = serde_json::to_value(&input).unwrap();
    let parsed: AgentCommitmentInput = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(parsed, input);

    let mut null_deadline = value.clone();
    null_deadline["dueAt"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<AgentCommitmentInput>(null_deadline).is_err());
    let mut unknown = value;
    unknown["confirmAccountIds"] = serde_json::json!(["a"]);
    assert!(serde_json::from_value::<AgentCommitmentInput>(unknown).is_err());
}

#[test]
fn proposal_content_digest_known_vector_is_unchanged() {
    let payload = AgentPayload {
        account_id: "a".into(),
        html: None,
        invitation: None,
        cc: None,
        bcc: None,
        attachments: None,
        to: vec!["person@example.com".into()],
        subject: "Reply".into(),
        body: "Proposed".into(),
        in_reply_to: None,
        thread_id: None,
        references: None,
        send_unknown: Some(false),
    };
    let mut proposal = AgentProposal {
        id: "proposal-1".into(),
        agent_id: "agent-1".into(),
        account_id: "a".into(),
        action: AgentAction::Draft,
        payload: AgentProposalPayload::Draft(Box::new(payload)),
        source_mail_id: None,
        source_fingerprint: None,
        source_changed: None,
        origin: Some("app".into()),
        digest: String::new(),
        created_at: 1,
        status: AgentProposalStatus::Pending,
        receipt: None,
    };
    proposal.digest = proposal_content_digest(&proposal);
    assert_eq!(
        proposal.digest,
        "99849def55f60d6aafdf5d2758ff657b3bcb76adee7bbb52c9f47b9fd4d53abf"
    );
}

fn vector_mail(id: &str) -> Mail {
    let mut mail = mail("a", "remote");
    mail.id = id.into();
    mail.remote_id = format!("remote-{id}");
    mail.direction = None;
    mail
}

#[test]
fn conversation_fingerprint_matches_typescript_json_stringify_vectors() {
    let store = test_store();

    let mut first = vector_mail("m1");
    first.remote_id = "r1".into();
    first.to = "user@example.com".into();
    first.address = "sender@example.com".into();
    first.subject = "Hello \"world\" 💥".into();
    first.body = "Line\n\u{7}end".into();
    store.save_mail(&first).unwrap();
    assert_eq!(
        conversation_fingerprint(&store, "m1").unwrap(),
        "83580c87bf710e5deeeab637f358e90905b02d17076bb28914fa8011f83f0450"
    );
    store.delete_mail("m1").unwrap();

    let mut second = vector_mail("m2");
    second.remote_id = "r2".into();
    second.message_id = Some("<m2@example.com>".into());
    second.in_reply_to = Some("<parent@example.com>".into());
    second.references = Some(vec![
        "<parent@example.com>".into(),
        "<missing@example.com>".into(),
    ]);
    second.thread_id = Some("thread-1".into());
    second.to = "User <user@example.com>".into();
    second.cc = Some("cc@example.com".into());
    second.reply_to = Some("reply@example.com".into());
    second.address = "sender@example.com".into();
    second.subject = "Re: thread".into();
    second.body = "body".into();
    second.direction = Some(MailDirection::Sent);
    second.attachments = Some(vec![MailAttachment {
        id: "file".into(),
        filename: "a.txt".into(),
        content_type: "text/plain".into(),
        size: 5,
        unavailable: None,
        content_id: Some(None),
        upload_id: None,
        source_index: Some(0),
        remote_part: None,
        size_is_estimate: None,
        content: None,
    }]);
    store.save_mail(&second).unwrap();
    assert_eq!(
        conversation_fingerprint(&store, "m2").unwrap(),
        "48b58c36c2b5086554ba09235711c7ed17566d04b6ca828d681aab6274246ff4"
    );
    store.delete_mail("m2").unwrap();

    let mut third = vector_mail("m3");
    third.remote_id = "r3".into();
    third.message_id = Some("<m3@example.com>".into());
    third.references = Some(Vec::new());
    third.thread_id = Some("thread-2".into());
    third.to = "user@example.com".into();
    third.address = "sender@example.com".into();
    third.subject = "ASCII".into();
    third.body = String::new();
    third.attachments = Some(Vec::new());
    third.direction = Some(MailDirection::Received);
    store.save_mail(&third).unwrap();
    assert_eq!(
        conversation_fingerprint(&store, "m3").unwrap(),
        "ce3943dedc56dc0cf15981f00fa66fe72c2cd3edab2e5ff47ebe4236c28274ae"
    );
    store.delete_mail("m3").unwrap();

    let mut imap = vector_mail("m4");
    imap.remote_id = "r4".into();
    imap.to = "user@example.com".into();
    imap.address = "sender@example.com".into();
    imap.subject = "IMAP".into();
    imap.body = "attachment".into();
    imap.attachments = Some(vec![MailAttachment {
        id: "imap-file".into(),
        filename: "report.pdf".into(),
        content_type: "application/pdf".into(),
        size: 1024,
        unavailable: Some(true),
        content_id: None,
        upload_id: None,
        source_index: None,
        remote_part: Some("2".into()),
        size_is_estimate: Some(true),
        content: None,
    }]);
    store.save_mail(&imap).unwrap();
    assert_eq!(
        conversation_fingerprint(&store, "m4").unwrap(),
        "1ce00704ec79d1b56da6f22ccc9bc276641e3677d8b3528d0fe07dbe5483b8e5"
    );

    let downloaded = imap.attachments.as_mut().unwrap().first_mut().unwrap();
    downloaded.unavailable = Some(false);
    downloaded.upload_id = Some("upload-1".into());
    downloaded.size_is_estimate = Some(false);
    store.save_mail(&imap).unwrap();
    assert_eq!(
        conversation_fingerprint(&store, "m4").unwrap(),
        "28309d5f2c77421e839a551c18f55991fb7728ed70a0b574c669ae5cb6fbf63f"
    );

    imap.attachments = Some(vec![MailAttachment {
        id: "gmail-file".into(),
        filename: "report.pdf".into(),
        content_type: "application/pdf".into(),
        size: 1024,
        unavailable: Some(false),
        content_id: None,
        upload_id: Some("upload-1".into()),
        source_index: None,
        remote_part: Some("part".into()),
        size_is_estimate: Some(false),
        content: None,
    }]);
    store.save_mail(&imap).unwrap();
    assert_eq!(
        conversation_fingerprint(&store, "m4").unwrap(),
        "4f31b6fd0338888d8d651099e5b3112a6af7440187e77d06a6776915d850019b"
    );
}
