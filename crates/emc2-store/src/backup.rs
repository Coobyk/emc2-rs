use std::collections::{BTreeMap, HashMap, HashSet};

use aes_gcm::aead::{Aead, KeyInit, Payload as AeadPayload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use emc2_core::{
    AgentProposal, ComposePreferences, ComposeTemplate, Draft, DraftAttachment, Mail, MailHandled,
    ProjectDecision, Provider, Rule, sha256_hex,
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::attachments::{ATTACHMENT_BYTES, restore_backup_upload_tx};
use crate::error::StoreError;
use crate::store::{
    BackupPreviewState, KIND_COMMITMENT, KIND_COMPOSE, KIND_DECISION, KIND_DRAFT, KIND_MAIL,
    KIND_PROJECT, KIND_PROPOSAL, KIND_RULE, MailStore, get_record_tx, list_records_tx, put_mail_tx,
};

pub const BACKUP_MAX_BYTES: usize = 128 * 1024 * 1024;
const BACKUP_FORMAT: &str = "emc2-workspace-backup";
const BACKUP_AAD: &[u8] = b"emc2-workspace-backup:1";
const SCRYPT_N: u32 = 131_072;
const SCRYPT_LOG_N: u8 = 17;
const SCRYPT_R: u32 = 8;
const SCRYPT_P: u32 = 1;
const KIND_TEMPLATE: &str = "template";
const KIND_SIGNATURE: &str = "signature";
const KIND_WORKSPACE_MAIL_STATE: &str = "workspaceMailState";
const SUPPORTED_KINDS: [&str; 9] = [
    KIND_COMMITMENT,
    KIND_PROJECT,
    KIND_DECISION,
    KIND_RULE,
    KIND_DRAFT,
    KIND_PROPOSAL,
    KIND_TEMPLATE,
    KIND_SIGNATURE,
    KIND_WORKSPACE_MAIL_STATE,
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupManifest {
    pub format_version: u8,
    pub app_version: String,
    pub created_at: String,
    pub counts: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackupAccount {
    pub id: String,
    pub email: String,
    pub provider: Provider,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackupRecordEnvelope {
    pub kind: String,
    pub id: String,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceBackupPayload {
    pub manifest: BackupManifest,
    pub accounts: Vec<BackupAccount>,
    pub records: Vec<BackupRecordEnvelope>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSignature {
    pub account_id: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceMailState {
    pub id: String,
    pub account_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    pub snoozed_until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handled: Option<MailHandled>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupExport {
    pub file: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupPreview {
    pub report: BackupReport,
    pub token: String,
    pub digest: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupReport {
    pub manifest: BackupManifest,
    pub added: BTreeMap<String, usize>,
    pub skipped: BTreeMap<String, usize>,
    pub missing_accounts: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct BackupKdf {
    name: String,
    #[serde(rename = "N")]
    n: u32,
    r: u32,
    p: u32,
    salt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct BackupEnvelope {
    format: String,
    version: u8,
    kdf: BackupKdf,
    iv: String,
    tag: String,
    data: String,
}

pub fn backup_sha256(file: &str) -> String {
    sha256_hex(file.as_bytes())
}

fn passphrase(value: &str) -> Result<&str, StoreError> {
    if !(12..=1024).contains(&value.len()) {
        return Err(StoreError::backup(
            "Use a passphrase of 12 to 1024 characters.",
        ));
    }
    Ok(value)
}

fn zero_counts() -> BTreeMap<String, usize> {
    SUPPORTED_KINDS
        .iter()
        .map(|kind| ((*kind).to_string(), 0usize))
        .collect()
}

fn push_record<T: Serialize>(
    records: &mut Vec<BackupRecordEnvelope>,
    kind: &str,
    id: &str,
    value: &T,
) -> Result<(), StoreError> {
    records.push(BackupRecordEnvelope {
        kind: kind.into(),
        id: id.into(),
        value: serde_json::to_value(value)?,
    });
    Ok(())
}

fn check_backup_content(content: &str) -> Result<usize, StoreError> {
    let bytes = BASE64.decode(content).map_err(|_| invalid_backup())?;
    if BASE64.encode(&bytes) != content || bytes.len() > ATTACHMENT_BYTES {
        return Err(invalid_backup());
    }
    Ok(bytes.len())
}

fn export_attachment_object(
    store: &MailStore,
    item: &mut Value,
    account_id: &str,
) -> Result<(), StoreError> {
    let file: DraftAttachment =
        serde_json::from_value(item.clone()).map_err(|_| invalid_backup())?;
    match file {
        DraftAttachment::Stored {
            id,
            filename,
            content_type,
            size,
        } => {
            let reference = DraftAttachment::Stored {
                id,
                filename,
                content_type,
                size,
            };
            let content = store.backup_upload_content(account_id, &reference)?;
            let object = item.as_object_mut().ok_or_else(invalid_backup)?;
            object.remove("id");
            object.remove("size");
            object.insert("content".into(), Value::String(content));
        }
        DraftAttachment::Inline { content, .. } => {
            check_backup_content(&content)?;
        }
    }
    Ok(())
}

fn export_attachments(
    store: &MailStore,
    object: &mut serde_json::Map<String, Value>,
    account_id: &str,
) -> Result<(), StoreError> {
    let Some(items) = object.get_mut("attachments").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    if items.len() > 20 {
        return Err(invalid_backup());
    }
    for item in items {
        export_attachment_object(store, item, account_id)?;
    }
    Ok(())
}

fn portable_backup_record<T: Serialize>(
    store: &MailStore,
    kind: &str,
    value: &T,
) -> Result<Value, StoreError> {
    let mut value = serde_json::to_value(value)?;
    if kind == KIND_DRAFT {
        let object = value.as_object_mut().ok_or_else(invalid_backup)?;
        let account_id = object
            .get("accountId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        export_attachments(store, object, &account_id)?;
    }
    if kind == KIND_PROPOSAL {
        let object = value.as_object_mut().ok_or_else(invalid_backup)?;
        if let Some(payload) = object.get_mut("payload").and_then(Value::as_object_mut) {
            let account_id = payload
                .get("accountId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            export_attachments(store, payload, &account_id)?;
        }
    }
    Ok(value)
}

fn restore_backup_attachments(
    session: &crate::store::StoreSession<'_, '_>,
    object: &mut serde_json::Map<String, Value>,
    account_id: &str,
) -> Result<(), StoreError> {
    let Some(items) = object.get_mut("attachments").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    if items.len() > 20 {
        return Err(invalid_backup());
    }
    let mut total = 0usize;
    for item in items {
        let (filename, content_type, content) = {
            let object = item.as_object().ok_or_else(invalid_backup)?;
            (
                object
                    .get("filename")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid_backup)?
                    .to_string(),
                object
                    .get("contentType")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid_backup)?
                    .to_string(),
                object
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid_backup)?
                    .to_string(),
            )
        };
        total += check_backup_content(&content)?;
        if total > ATTACHMENT_BYTES {
            return Err(invalid_backup());
        }
        let restored =
            restore_backup_upload_tx(session, account_id, &filename, &content_type, &content)?;
        *item = serde_json::to_value(restored)?;
    }
    Ok(())
}

fn restore_record_backup_attachments(
    session: &crate::store::StoreSession<'_, '_>,
    row: &mut BackupRecordEnvelope,
) -> Result<(), StoreError> {
    if row.kind == KIND_DRAFT {
        let object = row.value.as_object_mut().ok_or_else(invalid_backup)?;
        let account_id = object
            .get("accountId")
            .and_then(Value::as_str)
            .ok_or_else(invalid_backup)?
            .to_string();
        restore_backup_attachments(session, object, &account_id)?;
    }
    if row.kind == KIND_PROPOSAL {
        let object = row.value.as_object_mut().ok_or_else(invalid_backup)?;
        if let Some(payload) = object.get_mut("payload").and_then(Value::as_object_mut) {
            let account_id = payload
                .get("accountId")
                .and_then(Value::as_str)
                .ok_or_else(invalid_backup)?
                .to_string();
            restore_backup_attachments(session, payload, &account_id)?;
        }
    }
    Ok(())
}

fn capture_payload(store: &MailStore) -> Result<WorkspaceBackupPayload, StoreError> {
    let mut records = Vec::new();
    for commitment in store.list_commitments()? {
        push_record(&mut records, KIND_COMMITMENT, &commitment.id, &commitment)?;
    }
    for project in store.list_projects()? {
        push_record(&mut records, KIND_PROJECT, &project.id, &project)?;
    }
    for decision in store.list_decisions()? {
        push_record(&mut records, KIND_DECISION, &decision.id, &decision)?;
    }
    for rule in store.list_rules()? {
        push_record(&mut records, KIND_RULE, &rule.id, &rule)?;
    }
    for draft in store.list_records::<Draft>(KIND_DRAFT)? {
        let value = portable_backup_record(store, KIND_DRAFT, &draft)?;
        push_record(&mut records, KIND_DRAFT, &draft.id, &value)?;
    }
    for proposal in store.list_agent_proposals()? {
        let value = portable_backup_record(store, KIND_PROPOSAL, &proposal)?;
        push_record(&mut records, KIND_PROPOSAL, &proposal.id, &value)?;
    }
    let compose = store.get_compose_preferences()?;
    for template in &compose.templates {
        push_record(&mut records, KIND_TEMPLATE, &template.id, template)?;
    }
    for (account_id, body) in &compose.signatures {
        push_record(
            &mut records,
            KIND_SIGNATURE,
            account_id,
            &BackupSignature {
                account_id: account_id.clone(),
                body: body.clone(),
            },
        )?;
    }

    let mut mail_states: BTreeMap<String, WorkspaceMailState> = store
        .list_records::<WorkspaceMailState>(KIND_WORKSPACE_MAIL_STATE)?
        .into_iter()
        .map(|state| (state.id.clone(), state))
        .collect();
    for mail in store.list_mails()? {
        if mail.pinned == Some(true) || mail.snoozed_until.is_some() || mail.handled.is_some() {
            mail_states.insert(
                mail.id.clone(),
                WorkspaceMailState {
                    id: mail.id.clone(),
                    account_id: mail.account_id.clone(),
                    pinned: mail.pinned,
                    snoozed_until: mail.snoozed_until,
                    handled: mail.handled.clone(),
                },
            );
        }
    }
    for state in mail_states.values() {
        push_record(&mut records, KIND_WORKSPACE_MAIL_STATE, &state.id, state)?;
    }

    let mut backup_attachment_bytes = 0usize;
    for record in &records {
        if record.kind != KIND_DRAFT && record.kind != KIND_PROPOSAL {
            continue;
        }
        let containers: Vec<&Value> = if record.kind == KIND_DRAFT {
            vec![&record.value]
        } else {
            record.value.get("payload").into_iter().collect()
        };
        for container in containers {
            if let Some(items) = container.get("attachments").and_then(Value::as_array) {
                for item in items {
                    if let Some(content) = item.get("content").and_then(Value::as_str) {
                        backup_attachment_bytes += check_backup_content(content)?;
                        if backup_attachment_bytes > BACKUP_MAX_BYTES * 70 / 100 {
                            return Err(StoreError::backup(
                                "Backup exceeds the 128 MiB file limit.",
                            ));
                        }
                    }
                }
            }
        }
    }

    let mut counts = zero_counts();
    for record in &records {
        *counts.entry(record.kind.clone()).or_insert(0) += 1;
    }
    let accounts = store
        .list_accounts()?
        .into_iter()
        .map(|account| BackupAccount {
            id: account.account.id,
            email: account.account.email,
            provider: account.account.provider,
        })
        .collect();
    let payload = WorkspaceBackupPayload {
        manifest: BackupManifest {
            format_version: 1,
            app_version: env!("CARGO_PKG_VERSION").into(),
            created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            counts,
        },
        accounts,
        records,
    };
    validate_payload(&payload)?;
    Ok(payload)
}

fn validate_payload(payload: &WorkspaceBackupPayload) -> Result<(), StoreError> {
    if payload.manifest.format_version != 1 {
        return Err(StoreError::backup(
            "Unsupported backup format version. Update Emc² before importing this file.",
        ));
    }
    if payload.accounts.len() > 10_000 || payload.records.len() > 100_000 {
        return Err(StoreError::backup("Backup exceeds safe record limits."));
    }
    if !SUPPORTED_KINDS
        .iter()
        .all(|kind| payload.manifest.counts.contains_key(*kind))
    {
        return Err(StoreError::backup(
            "Backup manifest counts are incompatible.",
        ));
    }
    if payload.manifest.counts.len() != SUPPORTED_KINDS.len() {
        return Err(StoreError::backup(
            "Backup manifest counts are incompatible.",
        ));
    }
    let mut counts = zero_counts();
    let mut record_ids = HashSet::new();
    let mut account_ids = HashSet::new();
    for account in &payload.accounts {
        if account.id.is_empty() || account.id.len() > 2000 || !account_ids.insert(&account.id) {
            return Err(StoreError::backup("Backup accounts are corrupt."));
        }
    }
    for record in &payload.records {
        if !SUPPORTED_KINDS.contains(&record.kind.as_str())
            || record.id.is_empty()
            || record.id.len() > 2000
            || !record_ids.insert((record.kind.clone(), record.id.clone()))
        {
            return Err(StoreError::backup(
                "Backup records are corrupt or duplicated.",
            ));
        }
        validate_record(record)?;
        *counts.entry(record.kind.clone()).or_insert(0) += 1;
    }
    if counts != payload.manifest.counts {
        return Err(StoreError::backup(
            "Backup manifest counts do not match its records.",
        ));
    }
    Ok(())
}

fn validate_record(record: &BackupRecordEnvelope) -> Result<(), StoreError> {
    let value_id = match record.kind.as_str() {
        KIND_COMMITMENT => serde_json::from_value::<emc2_core::Commitment>(record.value.clone())
            .map(|value| value.id),
        KIND_PROJECT => {
            serde_json::from_value::<emc2_core::Project>(record.value.clone()).map(|value| value.id)
        }
        KIND_DECISION => {
            serde_json::from_value::<ProjectDecision>(record.value.clone()).map(|value| value.id)
        }
        KIND_RULE => serde_json::from_value::<Rule>(record.value.clone()).map(|value| value.id),
        KIND_DRAFT => serde_json::from_value::<Draft>(record.value.clone()).map(|value| value.id),
        KIND_PROPOSAL => {
            serde_json::from_value::<AgentProposal>(record.value.clone()).map(|value| value.id)
        }
        KIND_TEMPLATE => {
            serde_json::from_value::<ComposeTemplate>(record.value.clone()).map(|value| value.id)
        }
        KIND_SIGNATURE => serde_json::from_value::<BackupSignature>(record.value.clone())
            .map(|value| value.account_id),
        KIND_WORKSPACE_MAIL_STATE => {
            serde_json::from_value::<WorkspaceMailState>(record.value.clone()).map(|value| value.id)
        }
        _ => return Err(StoreError::backup("Unsupported backup record kind.")),
    }
    .map_err(|_| StoreError::backup("Backup record has an incompatible shape."))?;
    if value_id != record.id {
        return Err(StoreError::backup(
            "Backup record identity does not match its envelope.",
        ));
    }
    Ok(())
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes
}

fn derive_backup_key(passphrase: &str, salt: &[u8; 32]) -> Result<[u8; 32], StoreError> {
    let params = scrypt::Params::new(SCRYPT_LOG_N, SCRYPT_R, SCRYPT_P)
        .map_err(|_| StoreError::backup("Backup key parameters are unavailable."))?;
    let mut key = [0u8; 32];
    scrypt::scrypt(passphrase.as_bytes(), salt, &params, &mut key)
        .map_err(|_| StoreError::backup("Backup key derivation failed."))?;
    Ok(key)
}

fn seal_payload(payload: &WorkspaceBackupPayload, password: &str) -> Result<String, StoreError> {
    let password = passphrase(password)?;
    let salt = random_bytes::<32>();
    let iv = random_bytes::<12>();
    let key = derive_backup_key(password, &salt)?;
    let plaintext = serde_json::to_vec(payload)?;
    let cipher = Aes256Gcm::new((&key).into());
    let encrypted = cipher
        .encrypt(
            Nonce::from_slice(&iv),
            AeadPayload {
                msg: &plaintext,
                aad: BACKUP_AAD,
            },
        )
        .map_err(|_| StoreError::backup("Backup encryption failed."))?;
    if encrypted.len() < 16 {
        return Err(StoreError::backup("Backup encryption failed."));
    }
    let tag_at = encrypted.len() - 16;
    let envelope = BackupEnvelope {
        format: BACKUP_FORMAT.into(),
        version: 1,
        kdf: BackupKdf {
            name: "scrypt".into(),
            n: SCRYPT_N,
            r: SCRYPT_R,
            p: SCRYPT_P,
            salt: BASE64.encode(salt),
        },
        iv: BASE64.encode(iv),
        tag: BASE64.encode(&encrypted[tag_at..]),
        data: BASE64.encode(&encrypted[..tag_at]),
    };
    let file = serde_json::to_string(&envelope)?;
    if file.len() > BACKUP_MAX_BYTES {
        return Err(StoreError::backup("Backup exceeds the 128 MiB file limit."));
    }
    Ok(file)
}

fn canonical_base64(value: &str) -> Option<Vec<u8>> {
    let bytes = BASE64.decode(value).ok()?;
    (BASE64.encode(&bytes) == value).then_some(bytes)
}

fn invalid_backup() -> StoreError {
    StoreError::backup("Wrong passphrase or damaged backup file. Nothing was imported.")
}

fn open_payload(file: &str, password: &str) -> Result<WorkspaceBackupPayload, StoreError> {
    let password = passphrase(password)?;
    if file.len() > BACKUP_MAX_BYTES {
        return Err(invalid_backup());
    }
    let envelope: BackupEnvelope = serde_json::from_str(file).map_err(|_| invalid_backup())?;
    if envelope.format != BACKUP_FORMAT || envelope.version != 1 {
        return Err(StoreError::backup(
            "Unsupported backup format version. Update Emc² before importing this file.",
        ));
    }
    if envelope.kdf.name != "scrypt"
        || envelope.kdf.n != SCRYPT_N
        || envelope.kdf.r != SCRYPT_R
        || envelope.kdf.p != SCRYPT_P
    {
        return Err(invalid_backup());
    }
    let salt = canonical_base64(&envelope.kdf.salt).ok_or_else(invalid_backup)?;
    let iv = canonical_base64(&envelope.iv).ok_or_else(invalid_backup)?;
    let tag = canonical_base64(&envelope.tag).ok_or_else(invalid_backup)?;
    let data = canonical_base64(&envelope.data).ok_or_else(invalid_backup)?;
    if salt.len() != 32 || iv.len() != 12 || tag.len() != 16 {
        return Err(invalid_backup());
    }
    let mut salt_bytes = [0u8; 32];
    salt_bytes.copy_from_slice(&salt);
    let key = derive_backup_key(password, &salt_bytes)?;
    let mut encrypted = data;
    encrypted.extend_from_slice(&tag);
    let cipher = Aes256Gcm::new((&key).into());
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&iv),
            AeadPayload {
                msg: &encrypted,
                aad: BACKUP_AAD,
            },
        )
        .map_err(|_| invalid_backup())?;
    let payload: WorkspaceBackupPayload =
        serde_json::from_slice(&plaintext).map_err(|_| invalid_backup())?;
    validate_payload(&payload).map_err(|_| invalid_backup())?;
    Ok(payload)
}

struct ReferenceMapper<'a> {
    accounts: &'a [BackupAccount],
    account_mapping: &'a HashMap<String, String>,
    required: HashSet<String>,
}

impl ReferenceMapper<'_> {
    fn account_id(&mut self, source: &str) -> String {
        self.required.insert(source.into());
        self.account_mapping
            .get(source)
            .cloned()
            .unwrap_or_else(|| source.into())
    }

    fn mail_id(&mut self, source: &str) -> String {
        for account in self.accounts {
            let prefix = format!("{}:", account.id);
            if let Some(rest) = source.strip_prefix(&prefix) {
                return format!("{}:{}", self.account_id(&account.id), rest);
            }
        }
        source.into()
    }

    fn value(&mut self, value: &mut Value) {
        match value {
            Value::Object(object) => {
                for (key, child) in object.iter_mut() {
                    match key.as_str() {
                        "accountId" => {
                            if let Some(source) = child.as_str() {
                                *child = Value::String(self.account_id(source));
                            }
                        }
                        "accountIds" => {
                            if let Some(values) = child.as_array_mut() {
                                for item in values {
                                    if let Some(source) = item.as_str() {
                                        *item = Value::String(self.account_id(source));
                                    }
                                }
                            }
                        }
                        "sourceMailId" | "mailId" => {
                            if let Some(source) = child.as_str() {
                                *child = Value::String(self.mail_id(source));
                            }
                        }
                        "sourceMailIds" | "evidenceMailIds" | "excludedMailIds" => {
                            if let Some(values) = child.as_array_mut() {
                                for item in values {
                                    if let Some(source) = item.as_str() {
                                        *item = Value::String(self.mail_id(source));
                                    }
                                }
                            }
                        }
                        _ => self.value(child),
                    }
                }
            }
            Value::Array(values) => {
                for child in values {
                    self.value(child);
                }
            }
            _ => {}
        }
    }
}

fn prepare_records(
    payload: &WorkspaceBackupPayload,
    account_mapping: &HashMap<String, String>,
) -> (Vec<BackupRecordEnvelope>, usize) {
    let mut mapper = ReferenceMapper {
        accounts: &payload.accounts,
        account_mapping,
        required: HashSet::new(),
    };
    let mut records = Vec::with_capacity(payload.records.len());
    for row in &payload.records {
        let mut row = row.clone();
        mapper.value(&mut row.value);
        if row.kind == KIND_DRAFT
            && let Some(object) = row.value.as_object_mut()
        {
            object.remove("invitation");
            object.remove("calendarContext");
        }
        if row.kind == KIND_PROPOSAL
            && let Some(object) = row.value.as_object_mut()
        {
            if matches!(
                object.get("status").and_then(Value::as_str),
                Some("pending" | "executing")
            ) {
                object.insert("status".into(), Value::String("unknown".into()));
            }
            if let Some(payload) = object.get_mut("payload").and_then(Value::as_object_mut) {
                payload.remove("invitation");
                payload.remove("calendarContext");
            }
        }
        if row.kind == KIND_SIGNATURE
            && let Some(account_id) = row.value.get("accountId").and_then(Value::as_str)
        {
            row.id = account_id.to_string();
        }
        if row.kind == KIND_WORKSPACE_MAIL_STATE
            && let Some(source_id) = row
                .value
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
        {
            let mapped_id = mapper.mail_id(&source_id);
            row.value["id"] = Value::String(mapped_id.clone());
            row.id = mapped_id;
        }
        records.push(row);
    }
    let missing = mapper
        .required
        .into_iter()
        .filter(|source| !account_mapping.contains_key(source))
        .count();
    (records, missing)
}

impl MailStore {
    /// Capture portable workspace records and seal them with the exact Emc²
    /// version-1 scrypt + AES-256-GCM envelope. The returned SHA-256 is a
    /// fingerprint of the complete encrypted file and must be verified before
    /// restore.
    pub fn export_backup(&self, passphrase: &str) -> Result<BackupExport, StoreError> {
        let payload = capture_payload(self)?;
        let account_mapping: HashMap<String, String> = payload
            .accounts
            .iter()
            .map(|account| (account.id.clone(), account.id.clone()))
            .collect();
        let (_, missing) = prepare_records(&payload, &account_mapping);
        if missing != 0 {
            return Err(StoreError::backup(
                "Backup contains retained work for a removed account. Reassign or remove that work before exporting.",
            ));
        }
        let file = seal_payload(&payload, passphrase)?;
        let sha256 = backup_sha256(&file);
        Ok(BackupExport { file, sha256 })
    }

    pub fn preview_backup(
        &self,
        file: &str,
        passphrase: &str,
    ) -> Result<BackupPreview, StoreError> {
        let digest = backup_sha256(file);
        let payload = open_payload(file, passphrase)?;
        validate_payload(&payload)?;
        let accounts = self.list_accounts()?;
        let mut account_mapping = HashMap::new();
        for source in &payload.accounts {
            let matches: Vec<_> = accounts
                .iter()
                .filter(|account| {
                    account.account.provider == source.provider
                        && account.account.email.eq_ignore_ascii_case(&source.email)
                })
                .collect();
            if matches.len() == 1 {
                account_mapping.insert(source.id.clone(), matches[0].account.id.clone());
            }
        }
        let (records, missing_accounts) = prepare_records(&payload, &account_mapping);
        let mut added = zero_counts();
        let mut skipped = zero_counts();
        for row in &records {
            validate_record(row).map_err(|_| invalid_backup())?;
            if self.get_record::<Value>(&row.kind, &row.id)?.is_some() {
                *skipped.entry(row.kind.clone()).or_insert(0) += 1;
            } else {
                *added.entry(row.kind.clone()).or_insert(0) += 1;
            }
        }
        let token = Uuid::new_v4().to_string();
        let expires_at = chrono::Utc::now().timestamp_millis() + 5 * 60 * 1000;
        *self
            .backup_preview
            .lock()
            .map_err(|_| StoreError::Poisoned)? = Some(BackupPreviewState {
            token: token.clone(),
            digest: digest.clone(),
            expires_at,
        });
        Ok(BackupPreview {
            report: BackupReport {
                manifest: payload.manifest.clone(),
                added,
                skipped,
                missing_accounts,
            },
            token,
            digest,
            expires_at,
        })
    }

    pub fn import_preview_backup(
        &self,
        file: &str,
        passphrase: &str,
        token: &str,
    ) -> Result<BackupReport, StoreError> {
        let digest = backup_sha256(file);
        {
            let mut state = self
                .backup_preview
                .lock()
                .map_err(|_| StoreError::Poisoned)?;
            let valid = state.as_ref().is_some_and(|preview| {
                preview.token == token
                    && preview.digest == digest
                    && preview.expires_at >= chrono::Utc::now().timestamp_millis()
            });
            if !valid {
                return Err(StoreError::conflict(
                    "Backup preview expired. Preview the file again before importing.",
                ));
            }
            *state = None;
        }
        self.import_backup(file, passphrase, &digest)
    }

    /// Verify the encrypted file checksum, passphrase, authentication tag and
    /// payload shape before merging records. Existing records are skipped, not
    /// overwritten; any incompatibility aborts the complete transaction.
    pub fn import_backup(
        &self,
        file: &str,
        passphrase: &str,
        expected_sha256: &str,
    ) -> Result<BackupReport, StoreError> {
        if expected_sha256.len() != 64
            || !expected_sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            || !backup_sha256(file).eq_ignore_ascii_case(expected_sha256)
        {
            return Err(StoreError::ChecksumMismatch);
        }
        let payload = open_payload(file, passphrase)?;
        let accounts = self.list_accounts()?;
        let mut account_mapping = HashMap::new();
        for source in &payload.accounts {
            let matches: Vec<_> = accounts
                .iter()
                .filter(|account| {
                    account.account.provider == source.provider
                        && account.account.email.eq_ignore_ascii_case(&source.email)
                })
                .collect();
            if matches.len() == 1 {
                account_mapping.insert(source.id.clone(), matches[0].account.id.clone());
            }
        }
        let (records, missing_accounts) = prepare_records(&payload, &account_mapping);
        if missing_accounts != 0 {
            return Err(StoreError::backup(
                "Connect each backup account first, with one matching email address and provider. Nothing was imported.",
            ));
        }

        self.with_transaction(|session| {
            let mut added = zero_counts();
            let mut skipped = zero_counts();
            let mut compose = get_record_tx::<ComposePreferences>(
                session.tx,
                session.key,
                KIND_COMPOSE,
                "preferences",
            )?
            .unwrap_or_default();
            let mut draft_counts: BTreeMap<String, usize> = BTreeMap::new();
            for draft in list_records_tx::<Draft>(session.tx, session.key, KIND_DRAFT)? {
                *draft_counts.entry(draft.account_id).or_insert(0) += 1;
            }
            let mut template_ids: HashSet<String> = compose
                .templates
                .iter()
                .map(|template| template.id.clone())
                .collect();

            for mut row in records {
                validate_record(&row).map_err(|_| invalid_backup())?;
                let exists = match row.kind.as_str() {
                    KIND_TEMPLATE => template_ids.contains(&row.id),
                    KIND_SIGNATURE => compose.signatures.contains_key(&row.id),
                    KIND_WORKSPACE_MAIL_STATE => {
                        session
                            .get_record::<WorkspaceMailState>(KIND_WORKSPACE_MAIL_STATE, &row.id)?
                            .is_some()
                            || session
                                .get_record::<Mail>(KIND_MAIL, &row.id)?
                                .is_some_and(|mail| {
                                    mail.pinned == Some(true)
                                        || mail.snoozed_until.is_some()
                                        || mail.handled.is_some()
                                })
                    }
                    _ => session
                        .get_record::<Value>(&row.kind, &row.id)?
                        .is_some(),
                };
                if exists {
                    *skipped.entry(row.kind.clone()).or_insert(0) += 1;
                    continue;
                }
                restore_record_backup_attachments(session, &mut row)?;

                match row.kind.as_str() {
                    KIND_TEMPLATE => {
                        if template_ids.len() >= 50 {
                            return Err(StoreError::backup(
                                "Backup would exceed the 50-template limit. Nothing was imported.",
                            ));
                        }
                        let template: ComposeTemplate = serde_json::from_value(row.value.clone())
                            .map_err(|_| invalid_backup())?;
                        template_ids.insert(template.id.clone());
                        compose.templates.push(template);
                    }
                    KIND_SIGNATURE => {
                        let signature: BackupSignature = serde_json::from_value(row.value.clone())
                            .map_err(|_| invalid_backup())?;
                        compose.signatures.insert(row.id.clone(), signature.body);
                    }
                    KIND_WORKSPACE_MAIL_STATE => {
                        let state: WorkspaceMailState = serde_json::from_value(row.value.clone())
                            .map_err(|_| invalid_backup())?;
                        if let Some(mut mail) = session
                            .get_record::<Mail>(KIND_MAIL, &row.id)?
                            .filter(|mail: &Mail| mail.account_id == state.account_id)
                        {
                            mail.pinned = state.pinned;
                            mail.snoozed_until = state.snoozed_until;
                            mail.handled = state.handled.clone();
                            put_mail_tx(session.tx, session.key, &mail)?;
                        } else {
                            session.put_record(KIND_WORKSPACE_MAIL_STATE, &row.id, &state)?;
                        }
                    }
                    KIND_DRAFT => {
                        let draft: Draft = serde_json::from_value(row.value.clone())
                            .map_err(|_| invalid_backup())?;
                        let count = draft_counts.entry(draft.account_id.clone()).or_insert(0);
                        *count += 1;
                        if *count > 100 {
                            return Err(StoreError::backup(
                                "Backup would exceed the 100-draft account limit. Nothing was imported.",
                            ));
                        }
                        session.put_record(KIND_DRAFT, &row.id, &draft)?;
                    }
                    _ => {
                        session.put_record(&row.kind, &row.id, &row.value)?;
                    }
                }
                *added.entry(row.kind.clone()).or_insert(0) += 1;
            }
            session.put_record(KIND_COMPOSE, "preferences", &compose)?;
            Ok(BackupReport {
                manifest: payload.manifest.clone(),
                added,
                skipped,
                missing_accounts,
            })
        })
    }
}
