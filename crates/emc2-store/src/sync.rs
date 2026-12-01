use std::collections::HashSet;

use emc2_core::{Mail, MailDirection};

use crate::error::StoreError;
use crate::store::{KIND_MAIL, MailStore, put_mail_tx};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncUpsertOutcome {
    Created,
    Updated,
    Unchanged,
}

impl MailStore {
    pub fn upsert_synced_mail(&self, incoming: &Mail) -> Result<SyncUpsertOutcome, StoreError> {
        self.with_transaction(|session| {
            let existing = session.get_record::<Mail>(KIND_MAIL, &incoming.id)?;
            let mut stored = incoming.clone();
            let outcome = if let Some(existing) = existing {
                if existing.account_id != incoming.account_id
                    || existing.remote_id != incoming.remote_id
                {
                    return Err(StoreError::conflict("Cached message identity changed."));
                }
                stored.category = existing.category;
                stored.relevance = existing.relevance;
                stored.reason = existing.reason.clone();
                stored.pinned = existing.pinned;
                stored.snoozed_until = existing.snoozed_until;
                stored.handled = existing.handled.clone();
                if let (Some(incoming_files), Some(existing_files)) =
                    (stored.attachments.as_mut(), existing.attachments.as_ref())
                {
                    for file in incoming_files {
                        if let Some(previous) = existing_files
                            .iter()
                            .find(|previous| previous.id == file.id)
                            && previous.upload_id.is_some()
                            && file.upload_id.is_none()
                        {
                            file.upload_id = previous.upload_id.clone();
                            file.unavailable = Some(false);
                            file.size = previous.size;
                            file.size_is_estimate = Some(false);
                        }
                    }
                }
                if stored == existing {
                    SyncUpsertOutcome::Unchanged
                } else {
                    SyncUpsertOutcome::Updated
                }
            } else {
                SyncUpsertOutcome::Created
            };
            if outcome != SyncUpsertOutcome::Unchanged {
                put_mail_tx(session.tx, session.key, &stored)?;
            }
            Ok(outcome)
        })
    }

    pub fn archive_missing_received_mail(
        &self,
        account_id: &str,
        present_remote_ids: &HashSet<String>,
    ) -> Result<Vec<String>, StoreError> {
        self.with_transaction(|session| {
            let mut archived = Vec::new();
            for mut mail in session.list_records::<Mail>(KIND_MAIL)? {
                if mail.account_id == account_id
                    && mail.direction != Some(MailDirection::Sent)
                    && !mail.archived
                    && !present_remote_ids.contains(&mail.remote_id)
                {
                    mail.archived = true;
                    put_mail_tx(session.tx, session.key, &mail)?;
                    archived.push(mail.id);
                }
            }
            archived.sort();
            Ok(archived)
        })
    }
}
