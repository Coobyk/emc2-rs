use std::collections::{HashMap, HashSet};

use emc2_core::{
    AgentAction, AgentGrant, AgentPayload, AgentProposal, AgentProposalPayload,
    AgentProposalReceipt, AgentProposalStatus, AgentTool, Category, Conversation, DraftContent,
    InboxTab, LOCAL_EVIDENCE_CAVEAT, Mail, Rule, RuleCondition, apply_sort_decision,
    correspondents, is_correspondent, matches_rule, matching_rule, sha256_hex, sort_mail_local,
};
use emc2_store::MailStore;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::MailService;
use crate::error::{MailError, MailResult};

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn reference_keys(mail: &Mail) -> HashSet<String> {
    [mail.message_id.clone(), mail.in_reply_to.clone()]
        .into_iter()
        .flatten()
        .chain(mail.references.clone().unwrap_or_default())
        .collect()
}

/// Exact same-account conversation closure through provider thread IDs and
/// RFC message references. Thread IDs and Message-IDs never join accounts.
pub fn conversation_members(sources: &[Mail], candidates: &[Mail]) -> Vec<Mail> {
    let mut selected: HashMap<String, Mail> = sources
        .iter()
        .map(|mail| (mail.id.clone(), mail.clone()))
        .collect();
    loop {
        let mut added = false;
        for candidate in candidates {
            if selected.contains_key(&candidate.id) {
                continue;
            }
            let joins = selected.values().any(|mail| {
                mail.account_id == candidate.account_id
                    && ((mail.thread_id.is_some() && mail.thread_id == candidate.thread_id)
                        || !reference_keys(mail).is_disjoint(&reference_keys(candidate)))
            });
            if joins {
                selected.insert(candidate.id.clone(), candidate.clone());
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    let mut messages: Vec<_> = selected.into_values().collect();
    messages.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.id.cmp(&b.id)));
    messages
}

pub fn conversation(store: &MailStore, id: &str) -> MailResult<Conversation> {
    let source = store
        .get_mail(id)?
        .ok_or_else(|| MailError::NotFound("Message not found.".into()))?;
    let all = store.list_mails()?;
    let messages = conversation_members(std::slice::from_ref(&source), &all);
    let observed: HashSet<_> = messages
        .iter()
        .filter_map(|mail| mail.message_id.clone())
        .collect();
    let mut missing = Vec::new();
    for mail in &messages {
        for reference in mail
            .in_reply_to
            .iter()
            .chain(mail.references.iter().flatten())
        {
            if !observed.contains(reference) && !missing.contains(reference) {
                missing.push(reference.clone());
            }
        }
    }
    let coverage = store
        .list_coverage()?
        .into_iter()
        .find(|coverage| coverage.account_id == source.account_id);
    let mut gaps = vec![LOCAL_EVIDENCE_CAVEAT.to_string()];
    gaps.extend(
        missing
            .into_iter()
            .map(|value| format!("Referenced message unavailable: {value}")),
    );
    if coverage.is_none() {
        gaps.push("Sent evidence has not been imported.".into());
    }
    if let Some(coverage) = &coverage {
        if let Some(error) = &coverage.error {
            gaps.push(error.clone());
        }
        if coverage.truncated {
            gaps.push(format!(
                "Sent evidence is limited to {} messages.",
                coverage.bound
            ));
        }
    }
    Ok(Conversation {
        account_id: source.account_id,
        messages,
        gaps,
        coverage,
    })
}

fn fingerprint_identity(mail: &Mail) -> Value {
    json!({
        "id": mail.id,
        "accountId": mail.account_id,
        "remoteId": mail.remote_id,
        "messageId": mail.message_id,
        "inReplyTo": mail.in_reply_to,
        "references": mail.references,
        "threadId": mail.thread_id,
        "to": mail.to,
        "cc": mail.cc,
        "replyTo": mail.reply_to,
        "address": mail.address,
        "subject": mail.subject,
        "body": mail.body,
        "attachments": mail.attachments,
        "direction": mail.direction,
    })
}

pub fn conversation_fingerprint(store: &MailStore, id: &str) -> MailResult<String> {
    let result = conversation(store, id)?;
    let identities: Vec<_> = result.messages.iter().map(fingerprint_identity).collect();
    Ok(sha256_hex(serde_json::to_string(&identities)?.as_bytes()))
}

pub fn tool_for_action(action: AgentAction) -> AgentTool {
    match action {
        AgentAction::Send => AgentTool::ReplyToEmail,
        AgentAction::Draft => AgentTool::ProposeDraft,
        AgentAction::Archive => AgentTool::ArchiveEmail,
        AgentAction::Read => AgentTool::MarkRead,
    }
}

pub fn assert_agent(
    store: &MailStore,
    agent_id: &str,
    tool: AgentTool,
    account_id: Option<&str>,
) -> MailResult<AgentGrant> {
    let grant = store
        .list_agent_grants()?
        .into_iter()
        .find(|grant| grant.id == agent_id)
        .ok_or(MailError::Permission)?;
    if !grant.tools.contains(&tool)
        || account_id.is_some_and(|account| !grant.account_ids.iter().any(|id| id == account))
        || account_id.is_some_and(|account| store.get_account(account).ok().flatten().is_none())
    {
        return Err(MailError::Permission);
    }
    Ok(grant)
}

/// Create an immutable digest-bound agent proposal. No provider mutation,
/// sending or draft creation happens here.
pub fn propose_agent_action(
    store: &MailStore,
    agent_id: &str,
    action: AgentAction,
    payload: AgentProposalPayload,
    source_mail_id: Option<String>,
    origin: Option<String>,
) -> MailResult<AgentProposal> {
    let (account_id, source_mail_id) = match &payload {
        AgentProposalPayload::Draft(content) => (content.account_id.clone(), source_mail_id),
        AgentProposalPayload::Mail { mail_id } => {
            let mail = store
                .get_mail(mail_id)?
                .ok_or_else(|| MailError::NotFound("Message not found.".into()))?;
            (mail.account_id.clone(), Some(mail.id.clone()))
        }
    };
    assert_agent(store, agent_id, tool_for_action(action), Some(&account_id))?;
    let source_fingerprint = if let Some(source) = &source_mail_id {
        let mail = store.get_mail(source)?.ok_or_else(|| {
            MailError::InvalidInput(
                "Choose available source messages from the permitted account.".into(),
            )
        })?;
        if mail.account_id != account_id {
            return Err(MailError::InvalidInput(
                "Choose available source messages from the permitted account.".into(),
            ));
        }
        Some(conversation_fingerprint(store, source)?)
    } else {
        None
    };
    let id = uuid::Uuid::new_v4().to_string();
    let created_at = now_ms();
    let mut proposal = AgentProposal {
        id,
        agent_id: agent_id.into(),
        account_id,
        action,
        payload,
        source_mail_id,
        source_fingerprint,
        source_changed: None,
        origin,
        digest: String::new(),
        created_at,
        status: AgentProposalStatus::Pending,
        receipt: None,
    };
    proposal.digest = emc2_store::proposal_content_digest(&proposal);
    store.save_agent_proposal(&proposal)?;
    Ok(proposal)
}

fn payload_content(payload: &AgentPayload) -> DraftContent {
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

fn approval_revoked(store: &MailStore, proposal: &AgentProposal) -> MailResult<()> {
    assert_agent(
        store,
        &proposal.agent_id,
        tool_for_action(proposal.action),
        Some(&proposal.account_id),
    )?;
    if proposal.origin.as_deref() != Some("app") && !store.get_mcp_settings()?.enabled {
        return Err(MailError::Permission);
    }
    if let Some(source) = &proposal.source_mail_id
        && (store.get_mail(source)?.is_none()
            || conversation_fingerprint(store, source)?
                != proposal.source_fingerprint.as_deref().unwrap_or(""))
    {
        return Err(MailError::Conflict(
            "Conversation evidence changed. Request a fresh proposal.".into(),
        ));
    }
    Ok(())
}

/// Consume and execute one exact pending approval. Send-shaped proposals only
/// create editable drafts; this function never submits provider mail.
pub async fn approve_agent_proposal(
    store: &MailStore,
    service: &MailService,
    proposal_id: &str,
    expected_digest: &str,
) -> MailResult<AgentProposal> {
    let proposal = store
        .list_agent_proposals()?
        .into_iter()
        .find(|proposal| proposal.id == proposal_id)
        .ok_or_else(|| MailError::NotFound("Proposal not found.".into()))?;
    if proposal.status != AgentProposalStatus::Pending || proposal.digest != expected_digest {
        return Err(MailError::Conflict(
            "Proposal changed or has already been consumed.".into(),
        ));
    }
    let authorized = assert_agent(
        store,
        &proposal.agent_id,
        tool_for_action(proposal.action),
        Some(&proposal.account_id),
    )
    .is_ok();
    let current_fingerprint = if let Some(source) = &proposal.source_mail_id {
        if store.get_mail(source)?.is_none() {
            return Err(MailError::Conflict(
                "Conversation evidence changed. Request a fresh proposal.".into(),
            ));
        }
        Some(conversation_fingerprint(store, source)?)
    } else {
        None
    };
    if proposal.source_mail_id.is_some()
        && current_fingerprint.as_deref() != proposal.source_fingerprint.as_deref()
    {
        return Err(MailError::Conflict(
            "Conversation evidence changed. Request a fresh proposal.".into(),
        ));
    }
    let executing = store.consume_agent_proposal_approval(
        &proposal.id,
        expected_digest,
        current_fingerprint.as_deref(),
        authorized,
        store.get_mcp_settings()?.enabled,
    )?;

    let execute = async {
        approval_revoked(store, &executing)?;
        let mut message = "Action completed.".to_string();
        let mut draft_id = None;
        match (&executing.action, &executing.payload) {
            (AgentAction::Draft | AgentAction::Send, AgentProposalPayload::Draft(payload)) => {
                let draft = store.create_draft(&payload.account_id, payload_content(payload))?;
                draft_id = Some(draft.id);
                if executing.action == AgentAction::Send {
                    message =
                        "Saved to Drafts. Not sent. Edit and send it from the composer.".into();
                }
            }
            (AgentAction::Archive, AgentProposalPayload::Mail { mail_id }) => {
                service.archive_mail(mail_id).await?;
            }
            (AgentAction::Read, AgentProposalPayload::Mail { mail_id }) => {
                service.set_unread(mail_id, false).await?;
            }
            _ => {
                return Err(MailError::InvalidInput(
                    "Proposal payload does not match its action.".into(),
                ));
            }
        }
        Ok::<_, MailError>((message, draft_id))
    };

    let (status, message, draft_id) = match execute.await {
        Ok((message, draft_id)) => (AgentProposalStatus::Succeeded, message, draft_id),
        Err(error) => (
            if matches!(error, MailError::Transport(_)) {
                AgentProposalStatus::Unknown
            } else {
                AgentProposalStatus::Failed
            },
            if matches!(error, MailError::Transport(_)) {
                "Execution outcome is uncertain. Check the source and account before proposing again.".to_string()
            } else {
                "Execution failed. Check the source and account before proposing again.".to_string()
            },
            None,
        ),
    };
    let mut completed = executing;
    completed.status = status;
    completed.receipt = Some(AgentProposalReceipt {
        at: now_ms(),
        message,
        draft_id,
    });
    store.save_agent_proposal(&completed)?;
    Ok(completed)
}

fn invalid_input(message: &str) -> MailError {
    MailError::InvalidInput(message.into())
}

fn bounded_text(value: &str, max_chars: usize) -> MailResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > max_chars {
        return Err(invalid_input("Invalid bounded text input."));
    }
    Ok(trimmed.to_string())
}

fn valid_email(value: &str) -> bool {
    if value.is_empty()
        || value.chars().count() > 320
        || value.chars().any(char::is_whitespace)
        || value.chars().any(char::is_control)
    {
        return false;
    }
    let mut parts = value.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty() && !domain.is_empty() && domain.contains('.')
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentRuleInput {
    pub account_id: String,
    pub sender: String,
    pub tab: InboxTab,
    pub reason: String,
    pub condition: Option<RuleCondition>,
}

impl AgentRuleInput {
    fn normalized(mut self) -> MailResult<Self> {
        self.account_id = bounded_text(&self.account_id, 2000)?;
        self.reason = bounded_text(&self.reason, 500)?;
        if !valid_email(&self.sender) {
            return Err(invalid_input("Choose a valid sender address."));
        }
        if let Some(RuleCondition::Contains { contains, .. }) = &mut self.condition {
            let trimmed = contains.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 300 {
                return Err(invalid_input("Choose a valid rule condition."));
            }
            *contains = trimmed.to_string();
        }
        Ok(self)
    }
}

fn rule_refused(message: &str) -> MailError {
    MailError::InvalidInput(message.into())
}

fn valid_condition_shape(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let Some(field) = object.get("field").and_then(Value::as_str) else {
        return false;
    };
    if matches!(field, "subject" | "body" | "recipient") {
        object.len() == 2
            && object
                .get("contains")
                .is_some_and(|value| value.is_string())
    } else if matches!(field, "hasAttachment" | "directQuestion") {
        object.len() == 1
    } else {
        false
    }
}

fn same_rule(left: &Rule, right: &AgentRuleInput) -> bool {
    left.account_id.as_deref() == Some(right.account_id.as_str())
        && left.sender.eq_ignore_ascii_case(&right.sender)
        && left.condition == right.condition
}

pub fn agent_rule_view(rule: &Rule) -> Value {
    let tab = rule.tab.or(match rule.category {
        Category::Important => Some(InboxTab::Primary),
        Category::Other => None,
    });
    let mut value = json!({
        "id": rule.id,
        "accountId": rule.account_id,
        "sender": rule.sender,
        "reason": rule.instruction,
        "createdBy": if rule.agent_id.is_some() { "assistant" } else { "you" },
        "createdAt": rule.created_at,
    });
    if let Some(tab) = tab {
        value["tab"] = json!(tab);
    }
    if let Some(condition) = &rule.condition {
        value["condition"] = json!(condition);
    }
    value
}

pub fn list_agent_rules(
    store: &MailStore,
    agent_id: &str,
    account_id: &str,
) -> MailResult<Vec<Value>> {
    assert_agent(
        store,
        agent_id,
        AgentTool::ManageInboxRules,
        Some(account_id),
    )?;
    let mut rules = store
        .list_rules()?
        .into_iter()
        .filter(|rule| rule.account_id.as_deref() == Some(account_id))
        .collect::<Vec<_>>();
    rules.sort_by(|a, b| b.created_at.unwrap_or(0).cmp(&a.created_at.unwrap_or(0)));
    Ok(rules.iter().map(agent_rule_view).collect())
}

pub fn set_agent_rule(store: &MailStore, agent_id: &str, value: &Value) -> MailResult<Value> {
    if value
        .get("condition")
        .is_some_and(|condition| !valid_condition_shape(condition))
    {
        return Err(invalid_input("Invalid inbox rule input."));
    }
    let input: AgentRuleInput = serde_json::from_value(value.clone())
        .map_err(|_| invalid_input("Invalid inbox rule input."))?
        .normalized()?;
    assert_agent(
        store,
        agent_id,
        AgentTool::ManageInboxRules,
        Some(&input.account_id),
    )?;
    let existing_rules = store.list_rules()?;
    let old = existing_rules.iter().find(|rule| same_rule(rule, &input));
    if let Some(old) = old {
        if old.agent_id.is_none() {
            return Err(rule_refused(
                "You set this rule in Teach. Assistants cannot change your rules.",
            ));
        }
        if old.agent_id.as_deref() != Some(agent_id) {
            return Err(rule_refused(
                "Another assistant set this rule. Assistants can change only their own rules.",
            ));
        }
    }
    if input.tab != InboxTab::Primary {
        let mails = store.list_mails()?;
        let known = correspondents(mails.iter());
        if is_correspondent(&known, &input.account_id, &input.sender) {
            return Err(rule_refused(
                "This sender is someone the user has written to. Their mail stays in Primary; only the user can move it.",
            ));
        }
    }
    let category = if input.tab == InboxTab::Primary {
        Category::Important
    } else {
        Category::Other
    };
    let relevance = if input.tab == InboxTab::Primary { 2 } else { 1 };
    let created_at = existing_rules
        .iter()
        .map(|rule| rule.created_at.unwrap_or(0) + 1)
        .max()
        .unwrap_or(0)
        .max(now_ms());
    let rule = Rule {
        created_at: Some(created_at),
        excluded_mail_ids: None,
        account_id: Some(input.account_id.clone()),
        condition: input.condition.clone(),
        id: old
            .map(|rule| rule.id.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        sender: input.sender.clone(),
        instruction: input.reason.clone(),
        category,
        relevance,
        tab: Some(input.tab),
        agent_id: Some(agent_id.to_string()),
    };
    store.save_rule(&rule)?;
    let rules = store.list_rules()?;
    for mail in store.list_mails()? {
        if matching_rule(&mail, &rules).is_some_and(|matched| matched.id == rule.id) {
            let mut next = mail;
            next.category = rule.category;
            next.relevance = rule.relevance;
            next.reason = rule.instruction.clone();
            store.save_mail(&next)?;
        }
    }
    Ok(agent_rule_view(&rule))
}

pub fn remove_agent_rule(store: &MailStore, agent_id: &str, id: &str) -> MailResult<Rule> {
    let rule = store
        .list_rules()?
        .into_iter()
        .find(|rule| rule.id == id)
        .filter(|rule| rule.account_id.is_some())
        .ok_or_else(|| rule_refused("Rule not found."))?;
    let account_id = rule.account_id.clone().unwrap_or_default();
    assert_agent(
        store,
        agent_id,
        AgentTool::ManageInboxRules,
        Some(&account_id),
    )?;
    if rule.agent_id.is_none() {
        return Err(rule_refused(
            "You set this rule in Teach. Assistants cannot remove your rules.",
        ));
    }
    if rule.agent_id.as_deref() != Some(agent_id) {
        return Err(rule_refused(
            "Another assistant set this rule. Assistants can remove only their own rules.",
        ));
    }
    store.delete_rule(id)?;
    let rules = store.list_rules()?;
    for mail in store.list_mails()? {
        if matches_rule(&mail, &rule) {
            let mut next = mail.clone();
            let decision = sort_mail_local(&mail, &rules);
            apply_sort_decision(&mut next, &decision);
            store.save_mail(&next)?;
        }
    }
    Ok(rule)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_closure_does_not_cross_accounts() {
        let mut a = Mail::new(
            "a:1",
            "a",
            "1",
            "S",
            "s@example.com",
            "me@example.com",
            "s",
            "p",
            "b",
            2,
        );
        a.message_id = Some("same-token".into());
        let mut b = Mail::new(
            "b:1",
            "b",
            "1",
            "S",
            "s@example.com",
            "me@example.com",
            "s",
            "p",
            "b",
            1,
        );
        b.message_id = Some("same-token".into());
        let members = conversation_members(std::slice::from_ref(&a), &[a.clone(), b]);
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].account_id, "a");
    }
}
