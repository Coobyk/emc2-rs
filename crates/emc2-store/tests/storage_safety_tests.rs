use std::fs;
use std::path::PathBuf;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use emc2_core::{
    Account, AccountCredentials, AgentAction, AgentPayload, AgentProposal, AgentProposalPayload,
    AgentProposalStatus, DraftAttachment, Mail, Provider, StoredAccount,
};
use emc2_store::{
    DesktopPlatform, KeySource, MailStore, SafeStorageAdapter, StoreError, SyncUpsertOutcome,
    generate_key, proposal_content_digest, resolve_desktop_data_key,
};
use uuid::Uuid;

struct TempProfile {
    path: PathBuf,
}

impl TempProfile {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("emc2-store-safety-{name}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempProfile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct MemorySafeStorage {
    available: bool,
}

impl SafeStorageAdapter for MemorySafeStorage {
    fn encryption_available(&self) -> bool {
        self.available
    }

    fn encrypt_string(&self, plaintext: &str) -> Result<Vec<u8>, StoreError> {
        if !self.available {
            return Err(StoreError::Keyring("unavailable".into()));
        }
        let mut output = b"memory-wrapper:".to_vec();
        output.extend(plaintext.bytes().map(|byte| byte ^ 0x5a));
        Ok(output)
    }

    fn decrypt_string(&self, ciphertext: &[u8]) -> Result<String, StoreError> {
        if !self.available {
            return Err(StoreError::Keyring("unavailable".into()));
        }
        let encoded = ciphertext
            .strip_prefix(b"memory-wrapper:")
            .ok_or(StoreError::InvalidKey)?;
        let plaintext: Vec<u8> = encoded.iter().map(|byte| *byte ^ 0x5a).collect();
        String::from_utf8(plaintext).map_err(|_| StoreError::InvalidKey)
    }
}

fn open_store(profile: &TempProfile) -> MailStore {
    MailStore::open_with_key(&profile.path, generate_key()).unwrap()
}

fn account(id: &str) -> StoredAccount {
    StoredAccount {
        account: Account {
            id: id.into(),
            email: "owner@example.com".into(),
            name: Some("Owner".into()),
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

fn mail(account_id: &str, id: &str) -> Mail {
    Mail::new(
        format!("{account_id}:{id}"),
        account_id,
        format!("remote-{id}"),
        "Alice Sender",
        "alice@example.com",
        "owner@example.com",
        "Subject",
        "Body",
        "Body",
        1_700_000_000_000,
    )
}

#[test]
fn protected_key_profiles_fail_closed_and_linux_fallback_is_narrow() {
    let profile = TempProfile::new("protected-key");
    let storage = MemorySafeStorage { available: true };
    let (created, source) =
        resolve_desktop_data_key(&profile.path, DesktopPlatform::Windows, &storage).unwrap();
    assert_eq!(source, KeySource::Protected);
    let protected_before = fs::read(profile.path.join("key.protected")).unwrap();
    let (reopened, _) =
        resolve_desktop_data_key(&profile.path, DesktopPlatform::Windows, &storage).unwrap();
    assert_eq!(reopened.to_base64(), created.to_base64());
    assert_eq!(
        fs::read(profile.path.join("key.protected")).unwrap(),
        protected_before
    );

    let digest = emc2_core::sha256_hex(&protected_before);
    let record = serde_json::json!({
        "version": 1,
        "name": "Wrong App",
        "sourceProtectedKeySha256": digest,
        "wrappedKey": BASE64.encode(&protected_before),
    });
    fs::write(profile.path.join("key.current.json"), record.to_string()).unwrap();
    assert!(resolve_desktop_data_key(&profile.path, DesktopPlatform::Windows, &storage).is_err());
    assert_eq!(
        fs::read(profile.path.join("key.protected")).unwrap(),
        protected_before
    );

    let unavailable = MemorySafeStorage { available: false };
    let windows = TempProfile::new("windows-no-keyring");
    assert!(matches!(
        resolve_desktop_data_key(&windows.path, DesktopPlatform::Windows, &unavailable),
        Err(StoreError::MissingKey)
    ));
    assert!(!windows.path.join("key.local").exists());

    let linux = TempProfile::new("linux-fallback");
    let (fallback, source) =
        resolve_desktop_data_key(&linux.path, DesktopPlatform::Linux, &unavailable).unwrap();
    assert_eq!(source, KeySource::LinuxLocalFallback);
    let text = fs::read_to_string(linux.path.join("key.local")).unwrap();
    assert_eq!(text, fallback.to_base64());
    assert!(!linux.path.join("key.protected").exists());

    let existing = TempProfile::new("existing-db-no-key");
    fs::write(existing.path.join("mail.sqlite"), b"sqlite-bytes").unwrap();
    assert!(matches!(
        resolve_desktop_data_key(&existing.path, DesktopPlatform::Linux, &unavailable),
        Err(StoreError::MissingKey)
    ));
    assert!(!existing.path.join("key.local").exists());
}

#[test]
fn upload_chunks_validate_identity_holds_and_cleanup() {
    let profile = TempProfile::new("uploads");
    let store = open_store(&profile);
    save_account(&store, "a");
    let bytes = b"attachment bytes".to_vec();
    let stored = store
        .store_upload_bytes("a", "file.txt", "text/plain", vec![bytes.clone()], 1024)
        .unwrap();
    let DraftAttachment::Stored { id, size, .. } = stored.clone() else {
        panic!("stored upload")
    };
    assert_eq!(size, bytes.len() as u64);
    assert_eq!(store.upload_bytes(&id).unwrap(), bytes);
    store
        .validate_attachment_refs("a", std::slice::from_ref(&stored))
        .unwrap();
    assert!(
        store
            .validate_attachment_refs("b", std::slice::from_ref(&stored))
            .is_err()
    );

    let hold = store.hold_attachments("a", &[stored]).unwrap().unwrap();
    let mut meta = store.get_upload(&id).unwrap().unwrap();
    meta.created_at -= emc2_store::attachments::UPLOAD_ORPHAN_GRACE_MS + 1;
    store.put_record("upload", &id, &meta).unwrap();
    assert_eq!(
        store
            .cleanup_uploads(chrono::Utc::now().timestamp_millis())
            .unwrap(),
        0
    );
    store.release_attachment_hold(Some(&hold)).unwrap();
    assert_eq!(
        store
            .cleanup_uploads(chrono::Utc::now().timestamp_millis())
            .unwrap(),
        1
    );
    assert!(store.get_upload(&id).unwrap().is_none());

    let interrupted = store
        .begin_upload("a", "partial.bin", "application/octet-stream", 10)
        .unwrap();
    store.append_upload(&interrupted, 0, b"part").unwrap();
    store.erase_upload(&interrupted).unwrap();
    assert!(store.get_upload(&interrupted).unwrap().is_none());
}

#[test]
fn create_draft_uses_zod_codepoint_bounds_and_utf16_joined_recipient_refine() {
    let profile = TempProfile::new("draft-length-semantics");
    let store = open_store(&profile);
    save_account(&store, "a");
    let content = |to: Vec<String>| emc2_core::DraftContent {
        html: None,
        invitation: None,
        cc: None,
        bcc: None,
        attachments: None,
        to,
        subject: "Length semantics".into(),
        body: "Draft body".into(),
        in_reply_to: None,
        thread_id: None,
        references: None,
        send_unknown: Some(false),
    };

    // Two BMP recipients reach exactly 10,000 UTF-16 units when joined. Their
    // UTF-8 byte length is much larger and must not matter.
    store
        .create_draft("a", content(vec!["é".repeat(5000), "é".repeat(4999)]))
        .unwrap();

    // The CC recipient limit counts Unicode code points. Two hundred astral
    // characters are therefore valid CC text even though they occupy 400 UTF-16
    // units.
    let mut codepoint_content = content(vec!["person@example.com".into()]);
    codepoint_content.cc = Some(vec!["😀".repeat(200)]);
    store.create_draft("a", codepoint_content).unwrap();

    // An individual recipient limit counts Unicode code points, so 10,000
    // astral characters remain valid despite being 20,000 UTF-16 units. The
    // joined recipient limit counts UTF-16 units and rejects the same input.
    let astral = "😀".repeat(10_000);
    assert_eq!(astral.chars().count(), 10_000);
    assert_eq!(astral.encode_utf16().count(), 20_000);
    assert!(store.create_draft("a", content(vec![astral])).is_err());
}

#[test]
fn create_draft_validates_stored_attachment_refs_before_writing() {
    let profile = TempProfile::new("draft-attachment-validation");
    let store = open_store(&profile);
    save_account(&store, "a");
    let stored = store
        .store_upload_bytes("a", "file.txt", "text/plain", vec![b"bytes".to_vec()], 1024)
        .unwrap();
    let content = |attachment: DraftAttachment| emc2_core::DraftContent {
        html: None,
        invitation: None,
        cc: None,
        bcc: None,
        attachments: Some(vec![attachment]),
        to: vec!["person@example.com".into()],
        subject: "Stored attachment".into(),
        body: "Draft body".into(),
        in_reply_to: None,
        thread_id: None,
        references: None,
        send_unknown: Some(false),
    };

    store.create_draft("a", content(stored.clone())).unwrap();
    assert_eq!(store.list_drafts("a").unwrap().len(), 1);

    let mut mismatched = stored.clone();
    let DraftAttachment::Stored { id, size, .. } = &mut mismatched else {
        panic!("stored upload")
    };
    let upload_id = id.clone();
    *size += 1;
    assert!(store.create_draft("a", content(mismatched)).is_err());
    assert_eq!(store.list_drafts("a").unwrap().len(), 1);

    store.erase_upload(&upload_id).unwrap();
    assert!(store.create_draft("a", content(stored)).is_err());
    assert_eq!(store.list_drafts("a").unwrap().len(), 1);
}

#[test]
fn create_draft_validates_inline_attachment_schema_and_totals() {
    let profile = TempProfile::new("draft-inline-attachment-validation");
    let store = open_store(&profile);
    save_account(&store, "a");
    let content = |attachments: Vec<DraftAttachment>| emc2_core::DraftContent {
        html: None,
        invitation: None,
        cc: None,
        bcc: None,
        attachments: Some(attachments),
        to: vec!["person@example.com".into()],
        subject: "Inline attachments".into(),
        body: "Draft body".into(),
        in_reply_to: None,
        thread_id: None,
        references: None,
        send_unknown: Some(false),
    };
    let inline = |filename: &str, content: String| DraftAttachment::Inline {
        filename: filename.into(),
        content_type: "text/plain".into(),
        content,
    };

    store
        .create_draft(
            "a",
            content(vec![inline("ok.txt", BASE64.encode(b"hello"))]),
        )
        .unwrap();
    assert!(
        store
            .create_draft(
                "a",
                content(vec![inline("bad/name.txt", BASE64.encode(b"hello"))])
            )
            .is_err()
    );
    assert!(
        store
            .create_draft("a", content(vec![inline("bad.txt", "QR==".into())]))
            .is_err(),
        "non-canonical base64 padding bits are rejected"
    );
    assert!(
        store
            .create_draft("a", content(vec![inline("bad.txt", "abc".into())]))
            .is_err(),
        "non-quad base64 is rejected"
    );
    assert!(
        store
            .create_draft(
                "a",
                content(vec![DraftAttachment::Inline {
                    filename: "bad.txt".into(),
                    content_type: "not-a-mime-type".into(),
                    content: BASE64.encode(b"hello"),
                }])
            )
            .is_err()
    );

    let oversized_part = BASE64.encode(vec![0u8; 400_000]);
    assert!(
        store
            .create_draft(
                "a",
                content(vec![
                    inline("one.bin", oversized_part.clone()),
                    inline("two.bin", oversized_part.clone()),
                    inline("three.bin", oversized_part),
                ])
            )
            .is_err(),
        "legacy inline attachments share the 1 MiB total cap"
    );
    assert!(
        store
            .create_draft(
                "a",
                content(
                    (0..21)
                        .map(|index| inline(&format!("empty-{index}.txt"), String::new()))
                        .collect()
                )
            )
            .is_err(),
        "the 20-attachment count cap applies even to empty inline content"
    );
}

#[test]
fn backup_restores_stored_attachment_bytes_as_fresh_account_bound_uploads() {
    let profile = TempProfile::new("backup-attachments");
    let store = open_store(&profile);
    save_account(&store, "a");
    let bytes = b"exact backup attachment bytes".to_vec();
    let attachment = store
        .store_upload_bytes("a", "backup.txt", "text/plain", vec![bytes.clone()], 1024)
        .unwrap();
    let mut content = emc2_core::DraftContent {
        html: None,
        invitation: None,
        cc: None,
        bcc: None,
        attachments: Some(vec![attachment]),
        to: vec!["person@example.com".into()],
        subject: "Backup attachment".into(),
        body: "secret draft body".into(),
        in_reply_to: None,
        thread_id: None,
        references: None,
        send_unknown: Some(false),
    };
    let draft = store.create_draft("a", content.clone()).unwrap();
    let backup = store.export_backup("correct horse").unwrap();
    let DraftAttachment::Stored { id: old_upload, .. } =
        draft.attachments.as_ref().unwrap()[0].clone()
    else {
        panic!("stored")
    };
    store
        .delete_draft("a", &draft.id, draft.revision, true)
        .unwrap();
    store.erase_upload(&old_upload).unwrap();

    let report = store
        .import_backup(&backup.file, "correct horse", &backup.sha256)
        .unwrap();
    assert_eq!(report.missing_accounts, 0);
    let restored = store.get_draft("a", &draft.id).unwrap().unwrap();
    let DraftAttachment::Stored {
        id: new_upload,
        size,
        ..
    } = restored.attachments.as_ref().unwrap()[0].clone()
    else {
        panic!("stored")
    };
    assert_ne!(new_upload, old_upload);
    assert_eq!(size, bytes.len() as u64);
    assert_eq!(store.upload_bytes(&new_upload).unwrap(), bytes);

    content.attachments = None;
}

#[test]
fn unknown_json_fields_survive_typed_rewrites_and_compaction_is_conservative() {
    let profile = TempProfile::new("json-maintenance");
    let store = open_store(&profile);
    save_account(&store, "a");
    let message = mail("a", "m1");
    let mut raw = serde_json::to_value(&message).unwrap();
    raw.as_object_mut().unwrap().insert(
        "legacyWorkspaceField".into(),
        serde_json::json!({"unicode":"", "null": null}),
    );
    store.put_json_record("mail", &message.id, &raw).unwrap();
    let mut changed = message.clone();
    changed.subject = "Rewritten".into();
    store.save_mail(&changed).unwrap();
    let after = store.get_json_record("mail", &message.id).unwrap().unwrap();
    assert_eq!(after["legacyWorkspaceField"]["unicode"], "");
    assert!(
        after["legacyWorkspaceField"]
            .as_object()
            .unwrap()
            .contains_key("null")
    );

    store
        .put_json_record(
            "attachment",
            "orphan",
            &serde_json::json!({"accountId":"a","content":BASE64.encode(b"orphan")}),
        )
        .unwrap();
    let report = store.compact_store(false).unwrap();
    assert_eq!(report.removed_orphan_attachments, 1);
    assert!(report.checkpointed);
    assert!(
        store
            .get_json_record("attachment", "orphan")
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .put_json_record("mysteryKind", "x", &serde_json::json!({}))
            .is_ok()
    );
    assert!(store.compact_store(false).is_err());
}

#[test]
fn sync_upsert_preserves_local_state_and_archive_detection_is_account_bound() {
    let profile = TempProfile::new("sync-primitives");
    let store = open_store(&profile);
    save_account(&store, "a");
    save_account(&store, "b");
    let mut original = mail("a", "m1");
    original.pinned = Some(true);
    store.save_mail(&original).unwrap();
    let mut incoming = mail("a", "m1");
    incoming.subject = "Provider updated".into();
    let outcome = store.upsert_synced_mail(&incoming).unwrap();
    assert_eq!(outcome, SyncUpsertOutcome::Updated);
    let merged = store.get_mail(&original.id).unwrap().unwrap();
    assert_eq!(merged.subject, "Provider updated");
    assert_eq!(merged.pinned, Some(true));
    let unchanged = store.upsert_synced_mail(&merged).unwrap();
    assert_eq!(unchanged, SyncUpsertOutcome::Unchanged);

    let foreign = mail("b", "other");
    store.save_mail(&foreign).unwrap();
    let missing = std::collections::HashSet::new();
    let archived = store.archive_missing_received_mail("a", &missing).unwrap();
    assert_eq!(archived, vec![original.id.clone()]);
    assert!(store.get_mail(&original.id).unwrap().unwrap().archived);
    assert!(!store.get_mail(&foreign.id).unwrap().unwrap().archived);
}

#[test]
fn proposal_approval_is_digest_bound_and_consumed_exactly_once() {
    let profile = TempProfile::new("proposal-primitives");
    let store = open_store(&profile);
    save_account(&store, "a");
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
    store.save_agent_proposal(&proposal).unwrap();
    let executing = store
        .consume_agent_proposal_approval("proposal-1", &proposal.digest, None, true, false)
        .unwrap();
    assert_eq!(executing.status, AgentProposalStatus::Executing);
    assert!(
        store
            .consume_agent_proposal_approval("proposal-1", &proposal.digest, None, true, false)
            .is_err()
    );
    let completed = store
        .complete_agent_proposal(
            "proposal-1",
            "Saved to Drafts. Not sent.",
            Some("draft-1".into()),
        )
        .unwrap();
    assert_eq!(completed.status, AgentProposalStatus::Succeeded);
    assert_eq!(
        completed.receipt.unwrap().draft_id.as_deref(),
        Some("draft-1")
    );
}
