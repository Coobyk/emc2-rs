use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use emc2_core::{AgentGrant, AgentTool, Commitment, CommitmentStatus, DraftContent, Mail, Project};
use emc2_store::MailStore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::actions::MailService;
use crate::error::MailError;

#[derive(Clone)]
pub(crate) struct McpState {
    pub store: MailStore,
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
            Self::Master => true,
            Self::Agent(grant) => grant
                .tools
                .iter()
                .any(|allowed| tool_name(*allowed) == tool),
        }
    }

    fn account_allowed(&self, account_id: &str) -> bool {
        match self {
            Self::Master => true,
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

fn redacted_mail(mail: &Mail) -> Value {
    serde_json::to_value(mail).unwrap_or_else(|_| json!({"id":mail.id}))
}

fn tool_schema(name: &str) -> Value {
    let properties = match name {
        "read_email" | "get_thread" | "archive_email" | "mark_read" | "mark_handled" => {
            json!({"emailId":{"type":"string"}})
        }
        "search_emails" => json!({"query":{"type":"string"},"accountId":{"type":"string"}}),
        "list_emails" => json!({"accountId":{"type":"string"},"limit":{"type":"number"}}),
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
                .min(200) as usize;
            let mut summaries = state.store.list_mail_summaries()?;
            summaries.retain(|mail| {
                auth.account_allowed(&mail.account_id)
                    && account_filter
                        .as_ref()
                        .is_none_or(|account| account == &mail.account_id)
            });
            summaries.truncate(limit);
            Ok(json!(summaries))
        }
        "search_emails" => {
            let query = arg_string(&args, "query", "query")
                .unwrap_or_default()
                .to_lowercase();
            let account_filter = arg_string(&args, "account_id", "accountId");
            if let Some(account) = &account_filter
                && !auth.account_allowed(account)
            {
                return Err(MailError::Permission);
            }
            let mut matches = state
                .store
                .list_mails()?
                .into_iter()
                .filter(|mail| auth.account_allowed(&mail.account_id))
                .filter(|mail| {
                    account_filter
                        .as_ref()
                        .is_none_or(|account| account == &mail.account_id)
                })
                .filter(|mail| {
                    query.is_empty()
                        || format!(
                            "{} {} {} {}",
                            mail.sender, mail.subject, mail.preview, mail.body
                        )
                        .to_lowercase()
                        .contains(&query)
                })
                .collect::<Vec<_>>();
            matches.truncate(100);
            Ok(json!(matches.iter().map(redacted_mail).collect::<Vec<_>>()))
        }
        "read_email" => {
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            Ok(redacted_mail(&require_mail(state, auth, &id)?))
        }
        "get_thread" => {
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            let mail = require_mail(state, auth, &id)?;
            let messages = state
                .store
                .list_mails()?
                .into_iter()
                .filter(|candidate| candidate.account_id == mail.account_id)
                .filter(|candidate| {
                    candidate.id == mail.id
                        || (mail.thread_id.is_some() && candidate.thread_id == mail.thread_id)
                        || candidate.message_id.is_some()
                            && candidate.message_id == mail.in_reply_to
                        || candidate.in_reply_to.is_some()
                            && candidate.in_reply_to == mail.message_id
                })
                .collect::<Vec<_>>();
            Ok(
                json!({"messages":messages.iter().map(redacted_mail).collect::<Vec<_>>() ,"evidence":"Local evidence only."}),
            )
        }
        "archive_email" => {
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            require_mail(state, auth, &id)?;
            Ok(redacted_mail(&state.service.archive_mail(&id).await?))
        }
        "mark_read" => {
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            require_mail(state, auth, &id)?;
            Ok(redacted_mail(&state.service.set_unread(&id, false).await?))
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
            if !state.store.get_mcp_settings()?.allow_sending {
                return Err(MailError::Permission);
            }
            let id = arg_string(&args, "email_id", "emailId")
                .ok_or_else(|| MailError::InvalidInput("emailId is required".into()))?;
            let body = arg_string(&args, "body", "body").unwrap_or_default();
            let mail = require_mail(state, auth, &id)?;
            let account = state
                .store
                .get_account(&mail.account_id)?
                .ok_or_else(|| MailError::NotFound("Account not found.".into()))?;
            let mut references = mail.references.clone().unwrap_or_default();
            if let Some(message_id) = &mail.message_id
                && !references.contains(message_id)
            {
                references.push(message_id.clone());
            }
            let draft = DraftContent {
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
            let result = state
                .service
                .transport()
                .send_message(&account, &draft)
                .await?;
            for recipient in &draft.to {
                let _ = state
                    .store
                    .record_recent_recipient(&account.account.id, recipient);
            }
            Ok(json!({"messageId":result.message_id,"sentCopyWarning":result.sent_copy_warning}))
        }
        "propose_draft" => {
            let account_id = arg_string(&args, "account_id", "accountId")
                .ok_or_else(|| MailError::InvalidInput("accountId is required".into()))?;
            if !auth.account_allowed(&account_id) {
                return Err(MailError::Permission);
            }
            let content = DraftContent {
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
                in_reply_to: None,
                thread_id: None,
                references: None,
                send_unknown: None,
            };
            Ok(json!(state.store.create_draft(&account_id, content)?))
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
            json!({"tools":TOOLS.iter().filter(|tool| auth.tool_allowed(tool)).map(|tool| tool_schema(tool)).collect::<Vec<_>>()}),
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
