use std::collections::HashSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use emc2_core::{DraftAttachment, Mail};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::crypto::DataKey;
use crate::error::StoreError;
use crate::store::{
    KIND_ATTACHMENT_HOLD, KIND_MAIL, KIND_UPLOAD, MailStore, StoreSession, delete_record_tx,
    get_record_tx, list_records_tx, put_mail_tx, put_record_tx,
};

pub const ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;
pub const MIME_SPOOL_BYTES: usize = 35 * 1024 * 1024;
pub const ATTACHMENT_CHUNK_BYTES: usize = 65_536;
pub const MAX_UPLOADS_PER_ACCOUNT_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_UPLOADS_GLOBAL_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_UPLOAD_ENTRIES: usize = 2_000;
pub const UPLOAD_ORPHAN_GRACE_MS: i64 = 3_600_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredUpload {
    pub account_id: String,
    pub filename: String,
    pub content_type: String,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reserved_bytes: Option<u64>,
    pub created_at: i64,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentHoldRef {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentHold {
    pub id: String,
    pub account_id: String,
    pub attachments: Vec<AttachmentHoldRef>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn valid_filename(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= 255
        && value != "."
        && value != ".."
        && !value
            .chars()
            .any(|ch| ch.is_control() || ch == '\u{7f}' || matches!(ch, '/' | '\\' | ':'))
}

fn valid_type_part(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'_' | b'!' | b'#' | b'$' | b'&' | b'^' | b'.' | b'+' | b'-'
                )
        })
}

fn valid_content_type(value: &str) -> bool {
    value.len() <= 127
        && value
            .split_once('/')
            .is_some_and(|(kind, subtype)| valid_type_part(kind) && valid_type_part(subtype))
}

fn validate_upload_metadata(filename: &str, content_type: &str) -> Result<(), StoreError> {
    if !valid_filename(filename) || !valid_content_type(content_type) {
        return Err(StoreError::invalid("Attachment metadata is unsafe."));
    }
    Ok(())
}

fn occupied(upload: &StoredUpload) -> u64 {
    if upload.complete {
        upload.size
    } else {
        upload
            .size
            .max(upload.reserved_bytes.unwrap_or(MIME_SPOOL_BYTES as u64))
    }
}

fn upload_base64_bytes(value: &str) -> Result<Vec<u8>, StoreError> {
    let bytes = BASE64.decode(value).map_err(|_| StoreError::Crypto)?;
    if BASE64.encode(&bytes) != value {
        return Err(StoreError::Crypto);
    }
    Ok(bytes)
}

fn insert_chunk_tx(
    conn: &Connection,
    key: &DataKey,
    id: &str,
    seq: u64,
    bytes: &[u8],
) -> Result<(), StoreError> {
    if bytes.len() > ATTACHMENT_CHUNK_BYTES {
        return Err(StoreError::invalid("Attachment chunk limit exceeded."));
    }
    let encoded = crate::crypto::encrypt_json(key, &BASE64.encode(bytes))?;
    conn.execute(
        "INSERT INTO attachment_chunks(id, seq, value) VALUES (?, ?, ?)",
        params![id, seq as i64, encoded],
    )?;
    Ok(())
}

fn chunk_bytes_tx(
    conn: &Connection,
    key: &DataKey,
    id: &str,
    seq: u64,
) -> Result<Option<Vec<u8>>, StoreError> {
    let mut statement =
        conn.prepare("SELECT value FROM attachment_chunks WHERE id = ? AND seq = ?")?;
    let mut rows = statement.query(params![id, seq as i64])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let encrypted = row.get::<_, String>(0)?;
    let encoded: String = crate::crypto::decrypt_json(key, &encrypted)?;
    Ok(Some(upload_base64_bytes(&encoded)?))
}

fn all_chunk_bytes_tx(
    conn: &Connection,
    key: &DataKey,
    id: &str,
) -> Result<Vec<Vec<u8>>, StoreError> {
    let mut chunks = Vec::new();
    for seq in 0u64.. {
        match chunk_bytes_tx(conn, key, id, seq)? {
            Some(bytes) => chunks.push(bytes),
            None => break,
        }
    }
    Ok(chunks)
}

fn chunk_bytes_total_tx(conn: &Connection, key: &DataKey, id: &str) -> Result<u64, StoreError> {
    let (count, max_seq): (i64, Option<i64>) = conn.query_row(
        "SELECT COUNT(*), MAX(seq) FROM attachment_chunks WHERE id = ?",
        params![id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if count < 0 || max_seq.is_some_and(|max| max < 0 || max != count - 1) {
        return Err(StoreError::invalid("Attachment bytes are incomplete."));
    }
    let mut total = 0u64;
    for seq in 0..count as u64 {
        let bytes = chunk_bytes_tx(conn, key, id, seq)?
            .ok_or_else(|| StoreError::invalid("Attachment bytes are incomplete."))?;
        total += bytes.len() as u64;
    }
    Ok(total)
}

pub(crate) fn begin_upload_tx(
    conn: &Connection,
    key: &DataKey,
    account_id: &str,
    filename: &str,
    content_type: &str,
    limit: u64,
) -> Result<String, StoreError> {
    validate_upload_metadata(filename, content_type)?;
    if limit == 0 || limit > MIME_SPOOL_BYTES as u64 {
        return Err(StoreError::invalid("Attachment byte limit is invalid."));
    }
    crate::store::require_account_tx(conn, key, account_id)?;
    let inventory = list_records_tx::<StoredUpload>(conn, key, KIND_UPLOAD)?;
    let account_bytes: u64 = inventory
        .iter()
        .filter(|upload| upload.account_id == account_id)
        .map(occupied)
        .sum();
    let global_bytes: u64 = inventory.iter().map(occupied).sum();
    if account_bytes + limit > MAX_UPLOADS_PER_ACCOUNT_BYTES
        || global_bytes + limit > MAX_UPLOADS_GLOBAL_BYTES
        || inventory.len() >= MAX_UPLOAD_ENTRIES
    {
        return Err(StoreError::conflict(
            "Attachment storage limit reached. Discard unused drafts and compact storage.",
        ));
    }
    let id = Uuid::new_v4().to_string();
    put_record_tx(
        conn,
        key,
        KIND_UPLOAD,
        &id,
        &StoredUpload {
            account_id: account_id.into(),
            filename: filename.into(),
            content_type: content_type.into(),
            size: 0,
            reserved_bytes: Some(limit),
            created_at: now_ms(),
            complete: false,
        },
    )?;
    Ok(id)
}

fn erase_upload_tx(conn: &Connection, _key: &DataKey, id: &str) -> Result<(), StoreError> {
    conn.execute("DELETE FROM attachment_chunks WHERE id = ?", params![id])?;
    delete_record_tx(conn, KIND_UPLOAD, id)?;
    Ok(())
}

fn validate_stored_upload(
    conn: &Connection,
    key: &DataKey,
    account_id: &str,
    file: &DraftAttachment,
) -> Result<Option<StoredUpload>, StoreError> {
    let DraftAttachment::Stored {
        id,
        filename,
        content_type,
        size,
    } = file
    else {
        return Ok(None);
    };
    let saved = get_record_tx::<StoredUpload>(conn, key, KIND_UPLOAD, id)?.ok_or_else(|| {
        StoreError::invalid(
            "Attachment identity changed or belongs to another account. Choose the file again.",
        )
    })?;
    if !saved.complete
        || saved.account_id != account_id
        || saved.size != *size
        || saved.filename != *filename
        || saved.content_type != *content_type
    {
        return Err(StoreError::invalid(
            "Attachment identity changed or belongs to another account. Choose the file again.",
        ));
    }
    Ok(Some(saved))
}

pub(crate) fn validate_attachment_refs_tx(
    conn: &Connection,
    key: &DataKey,
    account_id: &str,
    attachments: &[DraftAttachment],
) -> Result<(), StoreError> {
    for file in attachments {
        validate_stored_upload(conn, key, account_id, file)?;
    }
    Ok(())
}

pub(crate) fn remove_account_attachment_data_tx(
    conn: &Connection,
    key: &DataKey,
    account_id: &str,
) -> Result<(), StoreError> {
    let mut statement = conn.prepare("SELECT id, value FROM records WHERE kind = ?")?;
    let rows = statement.query_map(params![KIND_UPLOAD], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut upload_ids = Vec::new();
    for row in rows {
        let (id, encrypted) = row?;
        let upload: StoredUpload = crate::crypto::decrypt_json(key, &encrypted)?;
        if upload.account_id == account_id {
            upload_ids.push(id);
        }
    }
    for id in upload_ids {
        erase_upload_tx(conn, key, &id)?;
    }
    for hold in list_records_tx::<AttachmentHold>(conn, key, KIND_ATTACHMENT_HOLD)? {
        if hold.account_id == account_id {
            delete_record_tx(conn, KIND_ATTACHMENT_HOLD, &hold.id)?;
        }
    }
    Ok(())
}

impl MailStore {
    pub fn begin_upload(
        &self,
        account_id: &str,
        filename: &str,
        content_type: &str,
        limit: u64,
    ) -> Result<String, StoreError> {
        let id = self.with_transaction(|session| {
            begin_upload_tx(
                session.tx,
                session.key,
                account_id,
                filename,
                content_type,
                limit,
            )
        })?;
        self.active_uploads
            .lock()
            .map_err(|_| StoreError::Poisoned)?
            .insert(id.clone());
        Ok(id)
    }

    pub fn append_upload(&self, id: &str, seq: u64, bytes: &[u8]) -> Result<(), StoreError> {
        if !self
            .active_uploads
            .lock()
            .map_err(|_| StoreError::Poisoned)?
            .contains(id)
        {
            return Err(StoreError::conflict("Attachment upload is not active."));
        }
        let guard = crate::store::lock(&self.conn)?;
        let upload = get_record_tx::<StoredUpload>(&guard, &self.key, KIND_UPLOAD, id)?
            .ok_or_else(|| StoreError::not_found("Attachment upload missing."))?;
        if upload.complete {
            return Err(StoreError::conflict(
                "Attachment upload is already complete.",
            ));
        }
        insert_chunk_tx(&guard, &self.key, id, seq, bytes)
    }

    pub fn finish_upload(&self, id: &str, size: u64) -> Result<StoredUpload, StoreError> {
        let result = self.with_transaction(|session| {
            let mut upload =
                get_record_tx::<StoredUpload>(session.tx, session.key, KIND_UPLOAD, id)?
                    .ok_or_else(|| StoreError::not_found("Attachment upload missing."))?;
            if upload.complete {
                return Err(StoreError::conflict(
                    "Attachment upload is already complete.",
                ));
            }
            let actual = chunk_bytes_total_tx(session.tx, session.key, id)?;
            if actual != size || size > upload.reserved_bytes.unwrap_or(MIME_SPOOL_BYTES as u64) {
                return Err(StoreError::invalid("Attachment bytes are incomplete."));
            }
            upload.size = size;
            upload.complete = true;
            session.put_record(KIND_UPLOAD, id, &upload)?;
            Ok(upload)
        })?;
        self.active_uploads
            .lock()
            .map_err(|_| StoreError::Poisoned)?
            .remove(id);
        Ok(result)
    }

    pub fn erase_upload(&self, id: &str) -> Result<(), StoreError> {
        self.with_transaction(|session| erase_upload_tx(session.tx, session.key, id))?;
        self.active_uploads
            .lock()
            .map_err(|_| StoreError::Poisoned)?
            .remove(id);
        Ok(())
    }

    pub fn get_upload(&self, id: &str) -> Result<Option<StoredUpload>, StoreError> {
        self.get_record(KIND_UPLOAD, id)
    }

    pub fn upload_bytes(&self, id: &str) -> Result<Vec<u8>, StoreError> {
        let upload = self
            .get_upload(id)?
            .ok_or_else(|| StoreError::invalid("Attachment upload is incomplete."))?;
        if !upload.complete {
            return Err(StoreError::invalid("Attachment upload is incomplete."));
        }
        {
            let mut readers = self
                .attachment_readers
                .lock()
                .map_err(|_| StoreError::Poisoned)?;
            *readers.entry(id.into()).or_insert(0) += 1;
        }
        let result = (|| {
            let guard = crate::store::lock(&self.conn)?;
            let chunks = all_chunk_bytes_tx(&guard, &self.key, id)?;
            let bytes = chunks.concat();
            if bytes.len() as u64 != upload.size {
                return Err(StoreError::invalid("Attachment bytes are incomplete."));
            }
            Ok(bytes)
        })();
        let mut readers = self
            .attachment_readers
            .lock()
            .map_err(|_| StoreError::Poisoned)?;
        let remaining = readers.get(id).copied().unwrap_or(1).saturating_sub(1);
        if remaining == 0 {
            readers.remove(id);
        } else {
            readers.insert(id.into(), remaining);
        }
        result
    }

    pub fn store_upload_bytes(
        &self,
        account_id: &str,
        filename: &str,
        content_type: &str,
        chunks: impl IntoIterator<Item = Vec<u8>>,
        limit: u64,
    ) -> Result<DraftAttachment, StoreError> {
        let id = self.begin_upload(account_id, filename, content_type, limit)?;
        let result = (|| {
            let mut size = 0u64;
            let mut seq = 0u64;
            for chunk in chunks {
                size += chunk.len() as u64;
                if size > limit {
                    return Err(StoreError::invalid("Attachment byte limit exceeded."));
                }
                for piece in chunk.chunks(ATTACHMENT_CHUNK_BYTES) {
                    self.append_upload(&id, seq, piece)?;
                    seq += 1;
                }
            }
            self.finish_upload(&id, size)?;
            Ok(DraftAttachment::Stored {
                filename: filename.into(),
                content_type: content_type.into(),
                id: id.clone(),
                size,
            })
        })();
        if result.is_err() {
            let _ = self.erase_upload(&id);
        }
        result
    }

    pub fn validate_attachment_refs(
        &self,
        account_id: &str,
        attachments: &[DraftAttachment],
    ) -> Result<(), StoreError> {
        let guard = crate::store::lock(&self.conn)?;
        validate_attachment_refs_tx(&guard, &self.key, account_id, attachments)
    }

    pub fn hold_attachments(
        &self,
        account_id: &str,
        attachments: &[DraftAttachment],
    ) -> Result<Option<String>, StoreError> {
        self.with_transaction(|session| {
            validate_attachment_refs_tx(session.tx, session.key, account_id, attachments)?;
            let refs: Vec<AttachmentHoldRef> = attachments
                .iter()
                .filter_map(|file| match file {
                    DraftAttachment::Stored { id, .. } => {
                        Some(AttachmentHoldRef { id: id.clone() })
                    }
                    DraftAttachment::Inline { .. } => None,
                })
                .collect();
            if refs.is_empty() {
                return Ok(None);
            }
            let id = Uuid::new_v4().to_string();
            session.put_record(
                KIND_ATTACHMENT_HOLD,
                &id,
                &AttachmentHold {
                    id: id.clone(),
                    account_id: account_id.into(),
                    attachments: refs,
                },
            )?;
            Ok(Some(id))
        })
    }

    pub fn release_attachment_hold(&self, id: Option<&str>) -> Result<(), StoreError> {
        if let Some(id) = id {
            self.delete_record(KIND_ATTACHMENT_HOLD, id)?;
        }
        Ok(())
    }

    pub fn cleanup_uploads(&self, now: i64) -> Result<usize, StoreError> {
        self.with_transaction(|session| {
            let mut candidates = HashSet::new();
            let mut uploads = Vec::new();
            {
                let mut statement = session
                    .tx
                    .prepare("SELECT id, value FROM records WHERE kind = ?")?;
                let rows = statement.query_map(params![KIND_UPLOAD], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
                for row in rows {
                    let (id, encrypted) = row?;
                    candidates.insert(id.clone());
                    uploads.push((
                        id,
                        crate::crypto::decrypt_json::<StoredUpload>(session.key, &encrypted)?,
                    ));
                }
            }
            let mut references = self
                .active_uploads
                .lock()
                .map_err(|_| StoreError::Poisoned)?
                .iter()
                .cloned()
                .collect::<HashSet<_>>();
            references.extend(
                self.attachment_readers
                    .lock()
                    .map_err(|_| StoreError::Poisoned)?
                    .keys()
                    .cloned(),
            );
            fn visit(
                value: &Value,
                candidates: &HashSet<String>,
                references: &mut HashSet<String>,
            ) {
                match value {
                    Value::String(text) => {
                        if candidates.contains(text) {
                            references.insert(text.clone());
                        }
                    }
                    Value::Array(values) => values
                        .iter()
                        .for_each(|value| visit(value, candidates, references)),
                    Value::Object(values) => values
                        .values()
                        .for_each(|value| visit(value, candidates, references)),
                    _ => {}
                }
            }
            {
                let mut statement = session
                    .tx
                    .prepare("SELECT value FROM records WHERE kind != ?")?;
                let rows =
                    statement.query_map(params![KIND_UPLOAD], |row| row.get::<_, String>(0))?;
                for row in rows {
                    let value: Value = crate::crypto::decrypt_json(session.key, &row?)?;
                    visit(&value, &candidates, &mut references);
                }
            }
            let mut removed = 0;
            for (id, upload) in uploads {
                if !references.contains(&id) && now - upload.created_at >= UPLOAD_ORPHAN_GRACE_MS {
                    erase_upload_tx(session.tx, session.key, &id)?;
                    removed += 1;
                }
            }
            Ok(removed)
        })
    }

    pub fn backup_upload_content(
        &self,
        account_id: &str,
        file: &DraftAttachment,
    ) -> Result<String, StoreError> {
        self.validate_attachment_refs(account_id, std::slice::from_ref(file))?;
        let DraftAttachment::Stored { id, size, .. } = file else {
            return Err(StoreError::invalid(
                "Attachment bytes are incomplete. Backup was not created.",
            ));
        };
        let bytes = self.upload_bytes(id)?;
        if bytes.len() as u64 != *size {
            return Err(StoreError::invalid(
                "Attachment bytes are incomplete. Backup was not created.",
            ));
        }
        Ok(BASE64.encode(bytes))
    }

    pub fn rebind_downloaded_attachment(
        &self,
        mail_id: &str,
        attachment_id: &str,
        upload_id: &str,
    ) -> Result<Mail, StoreError> {
        self.with_transaction(|session| {
            let mut mail = get_record_tx::<Mail>(session.tx, session.key, KIND_MAIL, mail_id)?
                .ok_or_else(|| StoreError::not_found("Message not found."))?;
            let upload =
                get_record_tx::<StoredUpload>(session.tx, session.key, KIND_UPLOAD, upload_id)?
                    .ok_or_else(|| StoreError::not_found("Attachment upload missing."))?;
            if !upload.complete || upload.account_id != mail.account_id {
                return Err(StoreError::invalid(
                    "Attachment identity changed or belongs to another account.",
                ));
            }
            let attachments = mail
                .attachments
                .as_mut()
                .ok_or_else(|| StoreError::not_found("Attachment not found."))?;
            let file = attachments
                .iter_mut()
                .find(|file| file.id == attachment_id)
                .ok_or_else(|| StoreError::not_found("Attachment not found."))?;
            if file.filename != upload.filename || file.content_type != upload.content_type {
                return Err(StoreError::invalid("Attachment identity changed."));
            }
            file.size = upload.size;
            file.upload_id = Some(upload_id.into());
            file.unavailable = Some(false);
            file.size_is_estimate = Some(false);
            put_mail_tx(session.tx, session.key, &mail)?;
            Ok(mail)
        })
    }
}

pub(crate) fn restore_backup_upload_tx(
    session: &StoreSession<'_, '_>,
    account_id: &str,
    filename: &str,
    content_type: &str,
    content: &str,
) -> Result<DraftAttachment, StoreError> {
    let bytes = upload_base64_bytes(content)?;
    if bytes.len() > ATTACHMENT_BYTES {
        return Err(StoreError::invalid("Invalid backup attachment bytes"));
    }
    let id = begin_upload_tx(
        session.tx,
        session.key,
        account_id,
        filename,
        content_type,
        bytes.len() as u64,
    )?;
    for (seq, chunk) in bytes.chunks(ATTACHMENT_CHUNK_BYTES).enumerate() {
        insert_chunk_tx(session.tx, session.key, &id, seq as u64, chunk)?;
    }
    let mut upload = get_record_tx::<StoredUpload>(session.tx, session.key, KIND_UPLOAD, &id)?
        .ok_or_else(|| StoreError::not_found("Attachment upload missing."))?;
    upload.size = bytes.len() as u64;
    upload.complete = true;
    put_record_tx(session.tx, session.key, KIND_UPLOAD, &id, &upload)?;
    Ok(DraftAttachment::Stored {
        filename: filename.into(),
        content_type: content_type.into(),
        id,
        size: bytes.len() as u64,
    })
}
