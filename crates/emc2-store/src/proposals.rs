use emc2_core::{AgentProposal, AgentProposalReceipt, AgentProposalStatus, sha256_hex};

use crate::error::StoreError;
use crate::store::{KIND_PROPOSAL, MailStore};

pub fn proposal_content_digest(proposal: &AgentProposal) -> String {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct DigestContent<'a> {
        id: &'a str,
        agent_id: &'a str,
        account_id: &'a str,
        action: emc2_core::AgentAction,
        payload: &'a emc2_core::AgentProposalPayload,
        #[serde(skip_serializing_if = "Option::is_none")]
        source_mail_id: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        source_fingerprint: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<&'a str>,
        created_at: i64,
    }
    let content = DigestContent {
        id: &proposal.id,
        agent_id: &proposal.agent_id,
        account_id: &proposal.account_id,
        action: proposal.action,
        payload: &proposal.payload,
        source_mail_id: proposal.source_mail_id.as_deref(),
        source_fingerprint: proposal.source_fingerprint.as_deref(),
        origin: proposal.origin.as_deref(),
        created_at: proposal.created_at,
    };
    sha256_hex(
        serde_json::to_string(&content)
            .unwrap_or_default()
            .as_bytes(),
    )
}

impl MailStore {
    pub fn consume_agent_proposal_approval(
        &self,
        id: &str,
        expected_digest: &str,
        current_source_fingerprint: Option<&str>,
        authorized: bool,
        mcp_enabled: bool,
    ) -> Result<AgentProposal, StoreError> {
        self.with_transaction(|session| {
            let mut proposal = session
                .get_record::<AgentProposal>(KIND_PROPOSAL, id)?
                .ok_or_else(|| StoreError::not_found("Proposal not found."))?;
            if proposal.status != AgentProposalStatus::Pending || proposal.digest != expected_digest
            {
                return Err(StoreError::conflict(
                    "Proposal changed or has already been consumed.",
                ));
            }
            if proposal.digest != proposal_content_digest(&proposal) {
                return Err(StoreError::conflict(
                    "Proposal changed or has already been consumed.",
                ));
            }
            if !authorized {
                return Err(StoreError::conflict(
                    "This agent has no grant for that account and tool.",
                ));
            }
            if proposal.origin.as_deref() != Some("app") && !mcp_enabled {
                return Err(StoreError::conflict(
                    "MCP is disabled. Agent approvals are revoked.",
                ));
            }
            if proposal.source_mail_id.is_some()
                && current_source_fingerprint != proposal.source_fingerprint.as_deref()
            {
                return Err(StoreError::conflict(
                    "Conversation evidence changed. Request a fresh proposal.",
                ));
            }
            proposal.status = AgentProposalStatus::Executing;
            proposal.receipt = Some(AgentProposalReceipt {
                at: chrono::Utc::now().timestamp_millis(),
                message: "Approval consumed. Execution started; interruption must not be retried."
                    .into(),
                draft_id: None,
            });
            session.put_record(KIND_PROPOSAL, id, &proposal)?;
            Ok(proposal)
        })
    }

    pub fn complete_agent_proposal(
        &self,
        id: &str,
        message: &str,
        draft_id: Option<String>,
    ) -> Result<AgentProposal, StoreError> {
        self.finish_agent_proposal(id, AgentProposalStatus::Succeeded, message, draft_id)
    }

    pub fn fail_agent_proposal(&self, id: &str) -> Result<AgentProposal, StoreError> {
        self.finish_agent_proposal(
            id,
            AgentProposalStatus::Failed,
            "Execution failed. Check the source and account before proposing again.",
            None,
        )
    }

    fn finish_agent_proposal(
        &self,
        id: &str,
        status: AgentProposalStatus,
        message: &str,
        draft_id: Option<String>,
    ) -> Result<AgentProposal, StoreError> {
        self.with_transaction(|session| {
            let mut proposal = session
                .get_record::<AgentProposal>(KIND_PROPOSAL, id)?
                .ok_or_else(|| StoreError::not_found("Proposal not found."))?;
            if proposal.status != AgentProposalStatus::Executing {
                return Err(StoreError::conflict("Proposal execution is not active."));
            }
            proposal.status = status;
            proposal.receipt = Some(AgentProposalReceipt {
                at: chrono::Utc::now().timestamp_millis(),
                message: message.into(),
                draft_id,
            });
            session.put_record(KIND_PROPOSAL, id, &proposal)?;
            Ok(proposal)
        })
    }
}
