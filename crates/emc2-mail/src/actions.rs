use std::sync::Arc;

use emc2_core::{
    DraftContent, Invitation, InvitationMethod, Mail, MailHandled, MailHandledBy, OutboxState,
    SendPayload, apply_sort_decision, inbox_tab, sort_mail_local,
};
use emc2_store::MailStore;

use crate::error::{MailError, MailResult};
use crate::provider::{MailTransport, SharedTransport};

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn validate_calendar_send(
    store: &MailStore,
    account: &emc2_core::StoredAccount,
    entry: &emc2_core::OutboxRecord,
) -> MailResult<()> {
    let Some(value) = &entry.payload.invitation else {
        return Ok(());
    };
    let invalid = |message: &'static str| MailError::InvalidInput(message.into());
    let invitation: Invitation = serde_json::from_value(value.clone()).map_err(|_| {
        invalid("Invitation draft changed. Recover the saved draft before sending.")
    })?;
    let draft = store
        .get_draft(&account.account.id, &entry.status.source_draft_id)?
        .ok_or_else(|| {
            invalid("Invitation draft changed. Recover the saved draft before sending.")
        })?;
    if draft.revision != entry.status.source_revision {
        return Err(invalid(
            "Invitation draft changed. Recover the saved draft before sending.",
        ));
    }
    let mut stored = draft.content();
    stored.send_unknown = entry.payload.send_unknown;
    if stored != payload_content(&entry.payload) {
        return Err(invalid(
            "Invitation draft changed. Recover the saved draft before sending.",
        ));
    }
    let Some(context) = &draft.calendar_context else {
        return Err(invalid(
            "Calendar event changed. Review it before sending this draft.",
        ));
    };
    let event = store
        .get_calendar_event(&context.event_id)?
        .ok_or_else(|| invalid("Calendar event changed. Review it before sending this draft."))?;
    if event.account_id.as_deref() != Some(account.account.id.as_str())
        || event.revision != context.revision
        || event.sequence != Some(invitation.sequence)
    {
        return Err(invalid(
            "Calendar event changed. Review it before sending this draft.",
        ));
    }
    if let Some(source_mail_id) = &context.source_mail_id {
        let mail = store
            .get_mail(source_mail_id)?
            .ok_or_else(|| invalid("Invitation source changed. Reopen it before replying."))?;
        if mail.account_id != account.account.id
            || Some(emc2_core::invitation_fingerprint(&mail)) != context.source_fingerprint
        {
            return Err(invalid(
                "Invitation source changed. Reopen it before replying.",
            ));
        }
    }
    let own = account.account.email.as_str();
    if if invitation.method == InvitationMethod::Reply {
        invitation.attendees.len() != 1 || !invitation.attendees[0].email.eq_ignore_ascii_case(own)
    } else {
        !invitation.organizer.eq_ignore_ascii_case(own)
    } {
        return Err(invalid("The invitation belongs to another account."));
    }
    Ok(())
}

fn payload_content(payload: &SendPayload) -> DraftContent {
    DraftContent {
        html: payload.html.clone(),
        invitation: payload.invitation.clone(),
        cc: payload.cc.clone(),
        bcc: payload.bcc.clone(),
        attachments: payload.attachments.clone(),
        to: payload.to.clone(),
        subject: payload.subject.clone(),
        body: payload.body.clone(),
        in_reply_to: payload.in_reply_to.clone(),
        thread_id: payload.thread_id.clone(),
        references: payload.references.clone(),
        send_unknown: payload.send_unknown,
    }
}

fn refuse_foreign_handled(mail: &Mail, agent_id: &str) -> MailResult<()> {
    let Some(handled) = &mail.handled else {
        return Ok(());
    };
    if handled.by == MailHandledBy::Agent && handled.agent_id.as_deref() == Some(agent_id) {
        return Ok(());
    }
    Err(MailError::InvalidInput(
        if handled.by == MailHandledBy::Agent {
            "Another assistant marked this email handled. Only it or the user can change that."
        } else if handled.by == MailHandledBy::Autopilot {
            "Inbox autopilot marked this email handled. Only the user can change that."
        } else {
            "The user marked this email handled. Only the user can change that."
        }
        .into(),
    ))
}

/// Mail operations shared by the desktop API, outbox worker and MCP server.
/// Provider mutations go through MailTransport; Handled, Snooze and Pin remain
/// strictly local to this client.
pub struct MailService {
    store: Arc<MailStore>,
    transport: SharedTransport,
}

impl MailService {
    pub fn new(store: MailStore, transport: Arc<dyn MailTransport>) -> Self {
        Self::new_shared(Arc::new(store), transport)
    }

    pub fn new_shared(store: Arc<MailStore>, transport: Arc<dyn MailTransport>) -> Self {
        Self { store, transport }
    }

    pub fn store(&self) -> &MailStore {
        self.store.as_ref()
    }
    pub fn transport(&self) -> &SharedTransport {
        &self.transport
    }

    pub async fn sync_account(&self, account_id: &str) -> MailResult<Vec<Mail>> {
        self.sync_account_with_limit(account_id, 100).await
    }

    pub async fn sync_account_with_limit(
        &self,
        account_id: &str,
        limit: usize,
    ) -> MailResult<Vec<Mail>> {
        let account = self
            .store
            .get_account(account_id)?
            .ok_or_else(|| MailError::NotFound("Account not found.".into()))?;
        let rules = self.store.list_rules()?;
        let fetched = self.transport.sync_inbox(&account, limit).await?;
        if account.has_synced != Some(true) {
            let mut synced_account = account.clone();
            synced_account.has_synced = Some(true);
            self.store.save_account(&synced_account)?;
        }
        let mut saved = Vec::new();
        for mut mail in fetched {
            if let Some(existing) = self.store.get_mail(&mail.id)? {
                mail.pinned = existing.pinned;
                mail.snoozed_until = existing.snoozed_until;
                mail.handled = existing.handled;
            }
            let decision = sort_mail_local(&mail, &rules);
            apply_sort_decision(&mut mail, &decision);
            let summary = emc2_core::mail_summary(&mail, &rules);
            let _ = inbox_tab(&summary, &rules);
            self.store.save_mail(&mail)?;
            saved.push(mail);
        }
        self.store.set_last_sync(now_ms())?;
        Ok(saved)
    }

    pub async fn sync_all(&self) -> MailResult<Vec<Mail>> {
        self.sync_all_with_limit(100).await
    }

    pub async fn sync_all_with_limit(&self, limit: usize) -> MailResult<Vec<Mail>> {
        let accounts = self.store.list_accounts()?;
        let mut output = Vec::new();
        for account in accounts {
            output.extend(
                self.sync_account_with_limit(&account.account.id, limit)
                    .await?,
            );
        }
        Ok(output)
    }

    fn require_mail_account(&self, id: &str) -> MailResult<(Mail, emc2_core::StoredAccount)> {
        let mail = self
            .store
            .get_mail(id)?
            .ok_or_else(|| MailError::NotFound("Mail not found.".into()))?;
        let account = self
            .store
            .get_account(&mail.account_id)?
            .ok_or_else(|| MailError::NotFound("Account not found.".into()))?;
        Ok((mail, account))
    }

    pub async fn archive_mail(&self, id: &str) -> MailResult<Mail> {
        let (mut mail, account) = self.require_mail_account(id)?;
        self.transport.archive_remote(&account, &mail).await?;
        mail.archived = true;
        self.store.save_mail(&mail)?;
        Ok(mail)
    }

    /// Handled is deliberately local-only and is never pushed to the provider.
    pub fn mark_handled(&self, id: &str) -> MailResult<Mail> {
        self.mark_handled_by(id, None, None)
    }

    /// Agent-aware variant used by the permission-checked MCP tool. An
    /// assistant may replace only its own local mark; user and other-assistant
    /// decisions are immutable to it.
    pub fn mark_handled_by(
        &self,
        id: &str,
        agent: Option<(String, String)>,
        reason: Option<String>,
    ) -> MailResult<Mail> {
        let mut mail = self
            .store
            .get_mail(id)?
            .ok_or_else(|| MailError::NotFound("Mail not found.".into()))?;
        if mail.direction == Some(emc2_core::MailDirection::Sent) {
            return Err(MailError::InvalidInput(
                "Sent mail cannot be marked handled.".into(),
            ));
        }
        if mail.archived {
            return Err(MailError::InvalidInput(
                "Archived mail cannot be marked handled. It is already out of the Inbox.".into(),
            ));
        }
        if let Some((agent_id, _)) = &agent {
            refuse_foreign_handled(&mail, agent_id)?;
        }
        let reason = reason
            .map(|value| {
                let trimmed = value.trim();
                if trimmed.is_empty() || trimmed.chars().count() > 500 {
                    Err(MailError::InvalidInput(
                        "Choose a reason between 1 and 500 characters.".into(),
                    ))
                } else {
                    Ok(trimmed.to_string())
                }
            })
            .transpose()?;
        mail.handled = Some(MailHandled {
            at: now_ms(),
            by: if agent.is_some() {
                MailHandledBy::Agent
            } else {
                MailHandledBy::You
            },
            agent_id: agent.as_ref().map(|(id, _)| id.clone()),
            agent_name: agent.map(|(_, name)| name),
            reason,
        });
        self.store.save_mail(&mail)?;
        Ok(mail)
    }

    pub fn clear_handled(&self, id: &str) -> MailResult<Mail> {
        let mut mail = self
            .store
            .get_mail(id)?
            .ok_or_else(|| MailError::NotFound("Mail not found.".into()))?;
        mail.handled = None;
        self.store.save_mail(&mail)?;
        Ok(mail)
    }

    /// Agent-aware unhandle. The permission grant is shared with mark_handled.
    pub fn clear_handled_by(&self, id: &str, agent_id: &str) -> MailResult<Mail> {
        let mut mail = self
            .store
            .get_mail(id)?
            .ok_or_else(|| MailError::NotFound("Mail not found.".into()))?;
        refuse_foreign_handled(&mail, agent_id)?;
        mail.handled = None;
        self.store.save_mail(&mail)?;
        Ok(mail)
    }

    pub async fn set_unread(&self, id: &str, unread: bool) -> MailResult<Mail> {
        let (mut mail, account) = self.require_mail_account(id)?;
        self.transport
            .set_unread_remote(&account, &mail, unread)
            .await?;
        mail.unread = unread;
        self.store.save_mail(&mail)?;
        Ok(mail)
    }

    /// Snooze is deliberately local-only.
    pub fn snooze_mail(&self, id: &str, until_ms: Option<i64>) -> MailResult<Mail> {
        let mut mail = self
            .store
            .get_mail(id)?
            .ok_or_else(|| MailError::NotFound("Mail not found.".into()))?;
        if until_ms.is_some() && mail.archived {
            return Err(MailError::InvalidInput(
                "Archived mail cannot be snoozed. Move it to Inbox first.".into(),
            ));
        }
        if let Some(until) = until_ms {
            let now = now_ms();
            if until < now || until > now + 366 * 86_400_000 {
                return Err(MailError::InvalidInput(
                    "Choose a snooze time within the next year.".into(),
                ));
            }
        }
        mail.snoozed_until = until_ms;
        self.store.save_mail(&mail)?;
        Ok(mail)
    }

    pub fn toggle_pin(&self, id: &str) -> MailResult<Mail> {
        let mut mail = self
            .store
            .get_mail(id)?
            .ok_or_else(|| MailError::NotFound("Mail not found.".into()))?;
        mail.pinned = Some(!mail.pinned.unwrap_or(false));
        self.store.save_mail(&mail)?;
        Ok(mail)
    }

    pub async fn trash_mail(&self, id: &str) -> MailResult<()> {
        let (mail, account) = self.require_mail_account(id)?;
        self.transport.trash_remote(&account, &mail).await?;
        self.store.delete_mail(id)?;
        Ok(())
    }

    /// Execute one pending outbox entry exactly once. Only an explicit pre-acceptance
    /// protocol rejection is failed; every transport uncertainty becomes Unknown.
    pub async fn send_outbox_item(&self, outbox_id: &str) -> MailResult<OutboxState> {
        let entry = self
            .store
            .get_outbox(outbox_id)?
            .ok_or_else(|| MailError::NotFound("Outbox entry not found.".into()))?;
        if entry.status.state != OutboxState::Pending {
            return Err(MailError::Conflict(
                "Only pending outbox entries can be sent.".into(),
            ));
        }
        let account = self
            .store
            .get_account(&entry.payload.account_id)?
            .ok_or_else(|| MailError::NotFound("Account not found.".into()))?;
        if let Err(error) = validate_calendar_send(&self.store, &account, &entry) {
            return Ok(self
                .store
                .fail_outbox_before_submission(outbox_id, Some(error.to_string()))?
                .state);
        }
        self.store.mark_outbox_submitting(outbox_id)?;
        let content = payload_content(&entry.payload);
        match self.transport.send_message(&account, &content).await {
            Ok(result) => {
                let state = self
                    .store
                    .mark_outbox_sent(outbox_id, result.sent_copy_warning)?;
                for recipient in entry
                    .payload
                    .to
                    .iter()
                    .chain(entry.payload.cc.iter().flatten())
                    .chain(entry.payload.bcc.iter().flatten())
                {
                    let _ = self
                        .store
                        .record_recent_recipient(&entry.payload.account_id, recipient);
                }
                Ok(state.state)
            }
            Err(error) if error.rejected_before_acceptance() => Ok(self
                .store
                .mark_outbox_failed(outbox_id, Some(error.to_string()))?
                .state),
            Err(error) => Ok(self
                .store
                .mark_outbox_unknown(outbox_id, Some(error.to_string()))?
                .state),
        }
    }

    /// Flush due pending entries. Review entries are never retried automatically.
    pub async fn process_due_outbox(&self, now_ms: i64) -> MailResult<usize> {
        let due: Vec<String> = self
            .store
            .list_outbox()?
            .into_iter()
            .filter(|entry| {
                entry.status.state == OutboxState::Pending
                    && !entry.status.review
                    && entry.status.due_at <= now_ms
            })
            .map(|entry| entry.status.id)
            .collect();
        let mut processed = 0;
        for id in due {
            self.send_outbox_item(&id).await?;
            processed += 1;
        }
        Ok(processed)
    }
}
