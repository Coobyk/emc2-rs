use std::collections::HashSet;

use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::StoreError;
use crate::store::{
    KIND_ATTACHMENT, KIND_MAIL, KIND_MAINTENANCE, MailStore, delete_record_tx, lock, put_record_tx,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageStats {
    pub page_count: u64,
    pub free_pages: u64,
    pub page_size: u64,
}

impl StorageStats {
    pub fn bytes(&self) -> u64 {
        self.page_count.saturating_mul(self.page_size)
    }

    pub fn free_bytes(&self) -> u64 {
        self.free_pages.saturating_mul(self.page_size)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionReport {
    pub before_bytes: u64,
    pub after_bytes: u64,
    pub free_pages_before: u64,
    pub removed_orphan_attachments: usize,
    pub removed_uploads: usize,
    pub checkpointed: bool,
    pub vacuumed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceState {
    pub last_inventory_at: i64,
}

const KNOWN_KINDS: &[&str] = &[
    "upload",
    "attachmentHold",
    "workspaceMailState",
    "savedView",
    "outbox",
    "availability",
    "calendarOffer",
    "calendarOperation",
    "commitment",
    "googleCalendar",
    "googleCalendarWindow",
    "calendarEvent",
    "project",
    "decision",
    "coverage",
    "proposal",
    "agent",
    "agentProvider",
    "agentAutomation",
    "attachment",
    "config",
    "maintenance",
    "compose",
    "privacyWords",
    "account",
    "mail",
    "mailSummary",
    "label",
    "rule",
    "meta",
    "mcp",
    "draft",
    "contact",
    "recentRecipient",
    "template",
    "signature",
];

impl MailStore {
    pub fn storage_stats(&self) -> Result<StorageStats, StoreError> {
        let conn = lock(&self.conn)?;
        let page_count: u64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0))?;
        let free_pages: u64 = conn.query_row("PRAGMA freelist_count", [], |row| row.get(0))?;
        let page_size: u64 = conn.query_row("PRAGMA page_size", [], |row| row.get(0))?;
        Ok(StorageStats {
            page_count,
            free_pages,
            page_size,
        })
    }

    pub fn checkpoint_truncate(&self) -> Result<bool, StoreError> {
        let conn = lock(&self.conn)?;
        let (busy, _log, _checkpointed): (i64, i64, i64) =
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        Ok(busy == 0)
    }

    pub fn compact_store(&self, vacuum: bool) -> Result<CompactionReport, StoreError> {
        let before = self.storage_stats()?;
        {
            let conn = lock(&self.conn)?;
            let mut statement = conn.prepare("SELECT DISTINCT kind FROM records")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            for row in rows {
                let kind = row?;
                if !KNOWN_KINDS.contains(&kind.as_str()) {
                    return Err(StoreError::invalid(
                        "Storage contains an unknown record kind. Cleanup aborted.",
                    ));
                }
            }
        }

        let removed_orphan_attachments = self.with_transaction(|session| {
            let mut references = HashSet::new();
            for mail in session.list_records::<emc2_core::Mail>(KIND_MAIL)? {
                for attachment in mail.attachments.as_deref().unwrap_or(&[]) {
                    references.insert(format!("{}:{}", mail.id, attachment.id));
                }
            }
            let mut statement = session
                .tx
                .prepare("SELECT id, value FROM records WHERE kind = ?")?;
            let rows = statement.query_map(params![KIND_ATTACHMENT], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut ids = Vec::new();
            for row in rows {
                let (id, encrypted) = row?;
                let value: Value = crate::crypto::decrypt_json(session.key, &encrypted)?;
                if value.get("accountId").and_then(Value::as_str).is_none()
                    || value.get("content").and_then(Value::as_str).is_none()
                {
                    return Err(StoreError::invalid(
                        "Attachment inventory is incomplete. Cleanup aborted.",
                    ));
                }
                ids.push(id);
            }
            let mut removed = 0;
            for id in ids {
                if !references.contains(&id) {
                    delete_record_tx(session.tx, KIND_ATTACHMENT, &id)?;
                    removed += 1;
                }
            }
            Ok(removed)
        })?;

        let removed_uploads = self.cleanup_uploads(chrono::Utc::now().timestamp_millis())?;
        {
            let conn = lock(&self.conn)?;
            put_record_tx(
                &conn,
                &self.key,
                KIND_MAINTENANCE,
                "state",
                &MaintenanceState {
                    last_inventory_at: chrono::Utc::now().timestamp_millis(),
                },
            )?;
        }
        let checkpointed = self.checkpoint_truncate()?;
        if vacuum {
            let conn = lock(&self.conn)?;
            conn.execute_batch("VACUUM")?;
        }
        let after = self.storage_stats()?;
        Ok(CompactionReport {
            before_bytes: before.bytes(),
            after_bytes: after.bytes(),
            free_pages_before: before.free_pages,
            removed_orphan_attachments,
            removed_uploads,
            checkpointed,
            vacuumed: vacuum,
        })
    }
}
