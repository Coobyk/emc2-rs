use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use emc2_core::{
    AgentAction, AgentGrant, AgentPayload, AgentProposalPayload, AgentTool, Commitment,
    CommitmentStatus, Mail, MailPrivacyInput, PrivacyAccount, Project, collect_mail_private_names,
    compile_mail_search, redact_address, redact_sender_name, redact_text,
};
use emc2_store::MailStore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::actions::MailService;
use crate::agent::{conversation, propose_agent_action};
use crate::error::MailError;

#[derive(Clone)]
pub(crate) struct McpState {
    pub store: Arc<MailStore>,
    pub service: Arc<MailService>,
}

#[derive(Clone)]
enum Auth {
    Master,
    Agent(AgentGrant),
}

impl Auth {
    fn tool_allowed(&self, tool: &str) -> bool {
        match self {
            Self::Master => tool == "get_connection_status",
            Self::Agent(grant) => grant
                .tools
                .iter()
                .any(|allowed| tool_name(*allowed) == tool),
        }
    }

    fn account_allowed(&self, account_id: &str) -> bool {
        match self {
            Self::Master => false,
            Self::Agent(grant) => grant
                .account_ids
                .iter()
                .any(|allowed| allowed == account_id),
        }
    }

    fn agent(&self) -> Option<&AgentGrant> {
        match self {
            Self::Master => None,
            Self::Agent(grant) => Some(grant),
        }
    }
}

fn tool_name(tool: AgentTool) -> &'static str {
    match tool {
        AgentTool::ListAccounts => "list_accounts",
        AgentTool::ListEmails => "list_emails",
        AgentTool::SearchEmails => "search_emails",
        AgentTool::ReadEmail => "read_email",
        AgentTool::GetThread => "get_thread",
        AgentTool::ReplyToEmail => "reply_to_email",
        AgentTool::ArchiveEmail => "archive_email",
        AgentTool::MarkRead => "mark_read",
        AgentTool::ProposeDraft => "propose_draft",
        AgentTool::ListProjects => "list_projects",
        AgentTool::ListCommitments => "list_commitments",
        AgentTool::CreateProject => "create_project",
        AgentTool::TrackCommitment => "track_commitment",
        AgentTool::MarkHandled => "mark_handled",
        AgentTool::ManageInboxRules => "manage_inbox_rules",
    }
}

const TOOLS: &[&str] = &[
    "get_connection_status",
    "list_accounts",
    "list_emails",
    "search_emails",
    "read_email",
    "get_thread",
    "archive_email",
    "mark_read",
    "mark_handled",
    "reply_to_email",
    "propose_draft",
    "list_projects",
    "list_commitments",
    "create_project",
    "track_commitment",
    "manage_inbox_rules",
];

fn hash_token(value: &str) -> [u8; 32] {
    Sha256::digest(value.as_bytes()).into()
}

fn token_equal(left: &str, right: &str) -> bool {
    hash_token(left).ct_eq(&hash_token(right)).into()
}

fn json_response(status: StatusCode, value: Value) -> Response {
    let mut response = (status, Json(value)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn auth_failure() -> Response {
    let mut response = json_response(StatusCode::UNAUTHORIZED, json!({"error":"Unauthorized."}));
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Bearer realm=\"emc2-mcp\""),
    );
    response
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

fn tool_text(id: Value, value: Value) -> Value {
    rpc_result(
        id,
        json!({"content":[{"type":"text","text":value.to_string()}]}),
    )
}

fn tool_error(id: Value, error: impl std::fmt::Display) -> Value {
    rpc_result(
        id,
        json!({"content":[{"type":"text","text":error.to_string()}],"isError":true}),
    )
}

fn arg<'a>(args: &'a Value, snake: &str, camel: &str) -> Option<&'a Value> {
    args.get(snake).or_else(|| args.get(camel))
}

fn arg_string(args: &Value, snake: &str, camel: &str) -> Option<String> {
    arg(args, snake, camel)?.as_str().map(str::to_string)
}

fn require_mail(state: &McpState, auth: &Auth, id: &str) -> Result<Mail, MailError> {
    let mail = state
        .store
        .get_mail(id)?
        .ok_or_else(|| MailError::NotFound("Mail not found.".into()))?;
    if !auth.account_allowed(&mail.account_id) {
        return Err(MailError::Permission);
    }
    Ok(mail)
}

fn public_account(account: &emc2_core::StoredAccount) -> Value {
    json!({
        "id": account.account.id,
        "email": account.account.email,
        "name": account.account.name,
        "provider": account.account.provider,
        "error": account.account.error,
        "syncFailure": account.account.sync_failure,
        "syncWarning": account.account.sync_warning,
        "syncStatus": account.account.sync_status,
        "hasSynced": account.has_synced,
    })
}

fn redaction_names(state: &McpState, auth: &Auth, mails: &[Mail]) -> Vec<String> {
    let stored = state
        .store
        .list_accounts()
        .unwrap_or_default()
        .into_iter()
        .filter(|account| auth.account_allowed(&account.account.id))
        .collect::<Vec<_>>();
    let accounts = stored
        .iter()
        .map(|account| PrivacyAccount {
            email: &account.account.email,
            name: account.account.name.as_deref(),
        })
        .collect::<Vec<_>>();
    let inputs = mails
        .iter()
        .map(|mail| MailPrivacyInput {
            sender: mail.sender.clone(),
            address: mail.address.clone(),
            to: mail.to.clone(),
            cc: mail.cc.clone().unwrap_or_default(),
            reply_to: mail.reply_to.clone().unwrap_or_default(),
            direction: mail.direction,
        })
        .collect::<Vec<_>>();
    collect_mail_private_names(&accounts, &inputs)
}

fn redact_recipient_list(value: &str, names: &[String]) -> String {
    value
        .split(',')
        .map(|part| {
            let whitespace = part.len() - part.trim_start().len();
            let (leading, rest) = part.split_at(whitespace);
            format!("{leading}{}", redact_address(rest.trim_end(), names))
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn shaped_mail(mail: &Mail, names: Option<&[String]>) -> Value {
    if let Some(names) = names {
        let mut value = serde_json::to_value(mail).unwrap_or_else(|_| json!({"id":mail.id}));
        let address = redact_address(&mail.address, names);
        let sender = redact_sender_name(&mail.sender, names);
        value["address"] = json!(address);
        value["addressPattern"] = json!("email");
        value["sender"] = json!(sender);
        value["to"] = json!(redact_recipient_list(&mail.to, names));
        if let Some(cc) = &mail.cc {
            value["cc"] = json!(redact_recipient_list(cc, names));
        }
        if let Some(reply_to) = &mail.reply_to {
            value["replyTo"] = json!(redact_address(reply_to, names));
        }
        value["subject"] = json!(redact_text(&mail.subject, names));
        value["preview"] = json!(redact_text(&mail.preview, names));
        value["body"] = json!(redact_text(&mail.body, names));
        if let Some(Some(html)) = &mail.html {
            value["html"] = json!(redact_text(html, names));
        }
        if let Some(handled) = &mail.handled {
            let mut handled_value = serde_json::to_value(handled).unwrap_or(Value::Null);
            if let Some(reason) = &handled.reason {
                handled_value["reason"] = json!(redact_text(reason, names));
            }
            value["handled"] = handled_value;
        }
        // Header lines can contain unredacted display names and are not part of
        // the MCP redaction contract.
        value
            .as_object_mut()
            .map(|object| object.remove("rawHeaders"));
        value
    } else {
        serde_json::to_value(mail).unwrap_or_else(|_| json!({"id":mail.id}))
    }
}

fn redacted_mail(mail: &Mail) -> Value {
    shaped_mail(mail, None)
}

fn shaped_mails(state: &McpState, auth: &Auth, mails: &[Mail], redact: bool) -> Vec<Value> {
    if redact {
        let names = redaction_names(state, auth, mails);
        mails
            .iter()
            .map(|mail| shaped_mail(mail, Some(&names)))
            .collect()
    } else {
        mails.iter().map(redacted_mail).collect()
    }
}

fn tool_schema(name: &str) -> Value {
    let properties = match name {
        "read_email" | "get_thread" | "archive_email" | "mark_read" | "mark_handled" => {
            json!({"emailId":{"type":"string"}})
        }
        "search_emails" => {
            json!({"query":{"type":"string"},"accountId":{"type":"string"},"offset":{"type":"number"},"limit":{"type":"number"},"redact":{"type":"boolean"}})
        }
        "list_emails" => {
            json!({"accountId":{"type":"string"},"limit":{"type":"number"},"offset":{"type":"number"},"redact":{"type":"boolean"},"category":{"type":"string"},"unread":{"type":"boolean"},"pinned":{"type":"boolean"},"view":{"type":"string","enum":["inbox","sent","all"]}})
        }
        "reply_to_email" => json!({"emailId":{"type":"string"},"body":{"type":"string"}}),
        "propose_draft" => {
            json!({"accountId":{"type":"string"},"to":{"type":"array","items":{"type":"string"}},"subject":{"type":"string"},"body":{"type":"string"}})
        }
        "create_project" => {
            json!({"name":{"type":"string"},"accountIds":{"type":"array","items":{"type":"string"}},"sourceMailIds":{"type":"array","items":{"type":"string"}}})
        }
        "track_commitment" => {
            json!({"accountId":{"type":"string"},"sourceMailId":{"type":"string"},"text":{"type":"string"},"reason":{"type":"string"}})
        }
        "manage_inbox_rules" => {
            json!({"action":{"type":"string"},"rule":{"type":"object"},"ruleId":{"type":"string"}})
        }
        _ => json!({}),
    };
    json!({"name":name,"description":format!("Emc² {name}"),"inputSchema":{"type":"object","properties":properties,"additionalProperties":true}})
}

fn authenticate(store: &MailStore, headers: &HeaderMap) -> Result<Auth, ()> {
    let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return Err(());
    };
    let Some(token) = value.strip_prefix("Bearer ") else {
        return Err(());
    };
    let settings = store.get_mcp_settings().map_err(|_| ())?;
    if let Some(master) = settings
        .token
        .as_deref()
        .filter(|master| !master.is_empty())
        && token_equal(token, master)
    {
        return Ok(Auth::Master);
    }
    let grants = store.list_agent_grants().map_err(|_| ())?;
    grants
        .into_iter()
        .find(|grant| token_equal(token, &grant.token))
        .map(Auth::Agent)
        .ok_or(())
}

fn browser_forbidden(headers: &HeaderMap) -> bool {
    if let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        && origin != "null"
    {
        return true;
    }
    headers
        .keys()
        .any(|name| name.as_str().starts_with("sec-fetch-"))
}

async fn call_tool(
    state: &McpState,
    auth: &Auth,
    name: &str,
    args: Value,
) -> Result<Value, MailError> {
    if !auth.tool_allowed(name) {
        return Err(MailError::Permission);
    }
    match name {
        "get_connection_status" => {
            let authenticated = match auth {
                Auth::Master => "connection",
                Auth::Agent(_) => "agent",
            };
            let accounts = auth
                .agent()
                .map(|grant| grant.account_ids.len())
                .unwrap_or(0);
            let tools = auth
                .agent()
                .map(|grant| {
                    grant
                        .tools
                        .iter()
                        .map(|tool| tool_name(*tool))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            Ok(json!({
                "server": {"name":"emc2","version":env!("CARGO_PKG_VERSION")},
                "protocolVersion":"2025-11-25",
                "authenticatedAs":authenticated,
                "capabilities":{"tools":{}},
                "permissions":{"grantedTools":tools,"accounts":accounts,"send":false}
            }))
        }
        "list_accounts" => {
            let accounts = state.store.list_accounts()?;
            Ok(json!(
                accounts
                    .into_iter()
                    .filter(|account| auth.account_allowed(&account.account.id))
                    .map(|account| public_account(&account))
                    .collect::<Vec<_>>()
            ))
        }
        "list_emails" => {
            let account_filter = arg_string(&args, "account_id", "accountId");
            if let Some(account) = &account_filter
                && !auth.account_allowed(account)
            {
                return Err(MailError::Permission);
            }
            let limit = arg(&args, "limit", "limit")
                .and_then(Value::as_u64)
                .unwrap_or(50)
                .clamp(1, 100) as usize;
            let offset = arg(&args, "offset", "offset")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(10_000) as usize;
            let view = arg_string(&args, "view", "view").unwrap_or_else(|| "inbox".into());
            let unread_only = arg(&args, "unread", "unread")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let pinned_only = arg(&args, "pinned", "pinned")
                .or_else(|| arg(&args, "pinned_only", "pinnedOnly"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let category = arg_string(&args, "category", "category");
            let now = chrono::Utc::now().timestamp_millis();
            let mut mails = state
                .store
                .list_mails()?
                .into_iter()
                .filter(|mail| auth.account_allowed(&mail.account_id))
                .filter(|mail| {
                    account_filter
                        .as_ref()
                        .is_none_or(|account| account == &mail.account_id)
                })
                .filter(|mail| match view.as_str() {
                    "sent" => mail.direction == Some(emc2_core::MailDirection::Sent),
                    "all" => true,
                    _ => !mail.archived && mail.snoozed_until.is_none_or(|at| at <= now),
                })
                .filter(|mail| !unread_only || mail.unread)
                .filter(|mail| !pinned_only || mail.pinned == Some(true))
                .filter(|mail| {
                    category.as_ref().is_none_or(|wanted| {
                        serde_json::to_value(mail.category)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_string))
                            == Some(wanted.clone())
                    })
                })
                .collect::<Vec<_>>();
            mails.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.id.cmp(&b.id)));
            let count = mails.len();
            let page: Vec<_> = mails.into_iter().skip(offset).take(limit).collect();
            let redact = arg(&args, "redact", "redact")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(
                json!({"emails":shaped_mails(state,auth,&page,redact),"count":count,"offset":offset,"limit":limit}),
            )
        }
        "search_emails" => {
            let query = arg_string(&args, "query", "query").unwrap_or_default();
            if query.len() > 8192 {
                return Err(MailError::InvalidInput(
                    "Invalid search. Check quotes, fields, and dates.".into(),
                ));
            }
            let account_filter = arg_string(&args, "account_id", "accountId");
            if let Some(account) = &account_filter
                && !auth.account_allowed(account)
            {
                return Err(MailError::Permission);
            }
            let accounts: Vec<_> = state
                .store
                .list_accounts()?
                .into_iter()
                .map(|account| account.account)
                .collect();
            let exact = compile_mail_search(&query, &accounts, false);
            if exact.error().is_some() {
                return Err(MailError::InvalidInput(
                    "Invalid search. Check quotes, fields, and dates.".into(),
                ));
            }
            let granted: Vec<_> = state
                .store
                .list_mails()?
                .into_iter()
                .filter(|mail| auth.account_allowed(&mail.account_id))
                .collect();
            let exact_hits = granted.iter().filter(|mail| exact.matches(mail)).count();
            let (compiled, typo_fallback) = if exact_hits == 0 && exact.typo_eligible() {
                let fuzzy = compile_mail_search(&query, &accounts, true);
                if granted.iter().any(|mail| fuzzy.matches(mail)) {
                    (fuzzy, true)
                } else {
                    (exact, false)
                }
            } else {
                (exact, false)
            };
            let limit = arg(&args, "limit", "limit")
                .and_then(Value::as_u64)
                .unwrap_or(50)
                .clamp(1, 100) as usize;
            let offset = arg(&args, "offset", "offset")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(10_000) as usize;
            let unread_only = arg(&args, "unread", "unread")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let pinned_only = arg(&args, "pinned", "pinned")
                .or_else(|| arg(&args, "pinned_only", "pinnedOnly"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut matches = granted
                .into_iter()
                .filter(|mail| compiled.matches(mail))
                .filter(|mail| {
                    account_filter
                        .as_ref()
                        .is_none_or(|account| account == &mail.account_id)
                })
                .filter(|mail| !unread_only || mail.unread)
                .filter(|mail| !pinned_only || mail.pinned == Some(true))
                .collect::<Vec<_>>();
            matches.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.id.cmp(&b.id)));
            let count = matches.len();
            let page: Vec<_> = matches.into_iter().skip(offset).take(limit).collect();
            let redact = arg(&args, "redact", "redact")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(
                json!({"emails":shaped_mails(state,auth,&page,redact),"count":count,"offset":offset,"limit":limit,"typoFallback":typo_fallback}),
            )
        }
        "read_email" => {
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            let mail = require_mail(state, auth, &id)?;
            let redact = arg(&args, "redact", "redact")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(
                shaped_mails(state, auth, std::slice::from_ref(&mail), redact)
                    .into_iter()
                    .next()
                    .unwrap_or(Value::Null),
            )
        }
        "get_thread" => {
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            require_mail(state, auth, &id)?;
            let result = conversation(&state.store, &id)?;
            let redact = arg(&args, "redact", "redact")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if redact {
                let names = redaction_names(state, auth, &result.messages);
                let mut coverage = serde_json::to_value(&result.coverage)?;
                if let Some(error) = result
                    .coverage
                    .as_ref()
                    .and_then(|coverage| coverage.error.as_ref())
                {
                    coverage["error"] = json!(redact_text(error, &names));
                }
                return Ok(json!({
                    "emails": result.messages.iter().map(|mail| shaped_mail(mail, Some(&names))).collect::<Vec<_>>(),
                    "gaps": result.gaps.iter().map(|gap| redact_text(gap, &names)).collect::<Vec<_>>(),
                    "coverage": coverage,
                }));
            }
            Ok(json!({
                "emails": result.messages.iter().map(redacted_mail).collect::<Vec<_>>(),
                "gaps": result.gaps,
                "coverage": result.coverage,
            }))
        }
        "archive_email" => {
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            require_mail(state, auth, &id)?;
            let agent = auth.agent().ok_or(MailError::Permission)?;
            Ok(json!(propose_agent_action(
                &state.store,
                &agent.id,
                AgentAction::Archive,
                AgentProposalPayload::Mail { mail_id: id },
                None,
                Some("mcp".into())
            )?))
        }
        "mark_read" => {
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            require_mail(state, auth, &id)?;
            let agent = auth.agent().ok_or(MailError::Permission)?;
            Ok(json!(propose_agent_action(
                &state.store,
                &agent.id,
                AgentAction::Read,
                AgentProposalPayload::Mail { mail_id: id },
                None,
                Some("mcp".into())
            )?))
        }
        "mark_handled" => {
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            require_mail(state, auth, &id)?;
            let reason = arg_string(&args, "reason", "reason");
            let agent = auth
                .agent()
                .map(|grant| (grant.id.clone(), grant.name.clone()));
            Ok(redacted_mail(
                &state.service.mark_handled_by(&id, agent, reason)?,
            ))
        }
        "reply_to_email" => {
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            let body = arg_string(&args, "body", "body")
                .filter(|body| !body.trim().is_empty() && body.len() <= 1_000_000)
                .ok_or_else(|| MailError::InvalidInput("body is required".into()))?;
            let mail = require_mail(state, auth, &id)?;
            let mut references = mail.references.clone().unwrap_or_default();
            if let Some(message_id) = &mail.message_id
                && !references.contains(message_id)
            {
                references.push(message_id.clone());
            }
            let payload = AgentPayload {
                account_id: mail.account_id.clone(),
                html: None,
                invitation: None,
                cc: None,
                bcc: None,
                attachments: None,
                to: vec![
                    mail.reply_to
                        .clone()
                        .unwrap_or_else(|| mail.address.clone()),
                ],
                subject: if mail.subject.to_ascii_lowercase().starts_with("re:") {
                    mail.subject.clone()
                } else {
                    format!("Re: {}", mail.subject)
                },
                body,
                in_reply_to: mail.message_id.clone(),
                thread_id: mail.thread_id.clone(),
                references: (!references.is_empty()).then_some(references),
                send_unknown: None,
            };
            let agent = auth.agent().ok_or(MailError::Permission)?;
            Ok(json!(propose_agent_action(
                &state.store,
                &agent.id,
                AgentAction::Send,
                AgentProposalPayload::Draft(Box::new(payload)),
                Some(mail.id),
                Some("mcp".into()),
            )?))
        }
        "propose_draft" => {
            let account_id = arg_string(&args, "account_id", "accountId")
                .ok_or_else(|| MailError::InvalidInput("accountId is required".into()))?;
            if !auth.account_allowed(&account_id) {
                return Err(MailError::Permission);
            }
            let payload = AgentPayload {
                account_id,
                html: arg_string(&args, "html", "html"),
                invitation: None,
                cc: arg(&args, "cc", "cc").and_then(|v| serde_json::from_value(v.clone()).ok()),
                bcc: arg(&args, "bcc", "bcc").and_then(|v| serde_json::from_value(v.clone()).ok()),
                attachments: None,
                to: arg(&args, "to", "to")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default(),
                subject: arg_string(&args, "subject", "subject").unwrap_or_default(),
                body: arg_string(&args, "body", "body").unwrap_or_default(),
                in_reply_to: arg_string(&args, "in_reply_to", "inReplyTo"),
                thread_id: arg_string(&args, "thread_id", "threadId"),
                references: arg(&args, "references", "references")
                    .and_then(|v| serde_json::from_value(v.clone()).ok()),
                send_unknown: None,
            };
            let source_mail_id = arg_string(&args, "source_mail_id", "sourceMailId");
            let agent = auth.agent().ok_or(MailError::Permission)?;
            Ok(json!(propose_agent_action(
                &state.store,
                &agent.id,
                AgentAction::Draft,
                AgentProposalPayload::Draft(Box::new(payload)),
                source_mail_id,
                Some("mcp".into()),
            )?))
        }
        "list_projects" => Ok(json!(state.store.list_projects()?)),
        "list_commitments" => Ok(json!(state.store.list_commitments()?)),
        "create_project" => {
            let account_ids: Vec<String> = arg(&args, "account_ids", "accountIds")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            if !account_ids
                .iter()
                .all(|account| auth.account_allowed(account))
            {
                return Err(MailError::Permission);
            }
            let project = Project {
                id: uuid::Uuid::new_v4().to_string(),
                name: arg_string(&args, "name", "name")
                    .ok_or_else(|| MailError::InvalidInput("name is required".into()))?,
                source_mail_ids: arg(&args, "source_mail_ids", "sourceMailIds")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default(),
                account_ids,
                cross_account_confirmed: false,
                revision: 0,
                updated_at: chrono::Utc::now().timestamp_millis(),
            };
            Ok(json!(state.store.save_project(&project, None)?))
        }
        "track_commitment" => {
            let account_id = arg_string(&args, "account_id", "accountId")
                .ok_or_else(|| MailError::InvalidInput("accountId is required".into()))?;
            if !auth.account_allowed(&account_id) {
                return Err(MailError::Permission);
            }
            let source_mail_id =
                arg_string(&args, "source_mail_id", "sourceMailId").unwrap_or_default();
            let commitment = Commitment {
                id: uuid::Uuid::new_v4().to_string(),
                account_id,
                source_mail_id: source_mail_id.clone(),
                text: arg_string(&args, "text", "text")
                    .ok_or_else(|| MailError::InvalidInput("text is required".into()))?,
                reason: arg_string(&args, "reason", "reason")
                    .unwrap_or_else(|| "Tracked by MCP agent".into()),
                status: CommitmentStatus::NeedsReply,
                due_at: None,
                due_date: None,
                follow_up_at: None,
                evidence_mail_ids: if source_mail_id.is_empty() {
                    Vec::new()
                } else {
                    vec![source_mail_id]
                },
                project_id: arg_string(&args, "project_id", "projectId"),
                revision: 0,
                updated_at: chrono::Utc::now().timestamp_millis(),
                history: Vec::new(),
                source_unavailable: None,
            };
            Ok(json!(state.store.save_commitment(&commitment, None)?))
        }
        "manage_inbox_rules" => {
            let action = arg_string(&args, "action", "action").unwrap_or_else(|| "list".into());
            match action.as_str() {
                "list" => Ok(json!(state.store.list_rules()?)),
                "remove" => {
                    let id = arg_string(&args, "rule_id", "ruleId")
                        .ok_or_else(|| MailError::InvalidInput("ruleId is required".into()))?;
                    Ok(json!({"removed":state.store.delete_rule(&id)?}))
                }
                "set" | "upsert" => {
                    let value = arg(&args, "rule", "rule")
                        .cloned()
                        .ok_or_else(|| MailError::InvalidInput("rule is required".into()))?;
                    let mut rule: emc2_core::Rule = serde_json::from_value(value)?;
                    if rule.id.is_empty() {
                        rule.id = uuid::Uuid::new_v4().to_string();
                    }
                    if let Some(agent) = auth.agent() {
                        rule.agent_id = Some(agent.id.clone());
                    }
                    if let Some(account) = &rule.account_id
                        && !auth.account_allowed(account)
                    {
                        return Err(MailError::Permission);
                    }
                    state.store.save_rule(&rule)?;
                    Ok(json!(rule))
                }
                _ => Err(MailError::InvalidInput(
                    "manage_inbox_rules action must be list, set, upsert or remove".into(),
                )),
            }
        }
        _ => Err(MailError::InvalidInput("unknown tool".into())),
    }
}

pub(crate) async fn handle_mcp(
    State(state): State<McpState>,
    method: Method,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let settings = match state.store.get_mcp_settings() {
        Ok(settings) => settings,
        Err(_) => {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error":"MCP settings unavailable."}),
            );
        }
    };
    if !settings.enabled {
        return json_response(StatusCode::NOT_FOUND, json!({"error":"MCP is disabled."}));
    }
    if method != Method::POST {
        let mut response = json_response(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({"error":"Method not allowed."}),
        );
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("POST"));
        return response;
    }
    if browser_forbidden(&headers) {
        return json_response(
            StatusCode::FORBIDDEN,
            json!({"error":"Browser requests are not allowed."}),
        );
    }
    let auth = match authenticate(&state.store, &headers) {
        Ok(auth) => auth,
        Err(()) => return auth_failure(),
    };
    let request: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return json_response(
                StatusCode::OK,
                rpc_error(Value::Null, -32700, "Parse error"),
            );
        }
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    if request.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return json_response(StatusCode::OK, rpc_error(id, -32600, "Invalid Request"));
    }
    let method_name = request.get("method").and_then(Value::as_str).unwrap_or("");
    let response = match method_name {
        "initialize" => rpc_result(
            id,
            json!({
                "protocolVersion": request.get("params").and_then(|p| p.get("protocolVersion")).and_then(Value::as_str).unwrap_or("2025-03-26"),
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name":"emc2","version":env!("CARGO_PKG_VERSION")}
            }),
        ),
        "tools/list" => rpc_result(
            id,
            json!({"tools":TOOLS.iter().map(|tool| tool_schema(tool)).collect::<Vec<_>>()}),
        ),
        "tools/call" => {
            let Some(params) = request.get("params") else {
                return json_response(StatusCode::OK, rpc_error(id, -32602, "Missing params"));
            };
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            if !TOOLS.contains(&name) {
                return json_response(StatusCode::OK, rpc_error(id, -32602, "Unknown tool"));
            }
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call_tool(&state, &auth, name, args).await {
                Ok(value) => tool_text(id, value),
                Err(error) => tool_error(id, error),
            }
        }
        _ => rpc_error(id, -32601, "Method not found"),
    };
    json_response(StatusCode::OK, response)
}
