use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use emc2_core::{
    AgentAction, AgentGrant, AgentPayload, AgentProposalPayload, AgentTool, DraftAttachment, Mail,
    MailDirection, MailPrivacyInput, PRIVACY_MASK, PrivacyAccount, collect_mail_private_names,
    compile_mail_search, redact_address, redact_sender_name, redact_text,
};
use emc2_store::MailStore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::actions::MailService;
use crate::agent::{
    conversation, conversation_members, list_agent_rules, parse_draft_attachments_input,
    propose_agent_action, remove_agent_rule, set_agent_rule, valid_zod_email,
};
use crate::agent_work::{
    AgentCommitmentInput, AgentProjectInput, create_agent_project, list_agent_commitments,
    list_agent_projects, track_agent_commitment,
};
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
            Self::Agent(grant) => {
                if tool == "unmark_handled" {
                    return grant.tools.contains(&AgentTool::MarkHandled);
                }
                if matches!(
                    tool,
                    "list_inbox_rules"
                        | "set_inbox_rule"
                        | "remove_inbox_rule"
                        | "manage_inbox_rules"
                ) {
                    return grant.tools.contains(&AgentTool::ManageInboxRules);
                }
                grant
                    .tools
                    .iter()
                    .any(|allowed| tool_name(*allowed) == tool)
            }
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

// This inventory mirrors server/mcp.ts. manage_inbox_rules remains accepted as
// an unadvertised compatibility alias for the Rust implementation's first rule tool.
const TOOLS: &[&str] = &[
    "get_connection_status",
    "list_accounts",
    "list_emails",
    "search_emails",
    "read_email",
    "get_thread",
    "reply_to_email",
    "archive_email",
    "mark_read",
    "mark_handled",
    "unmark_handled",
    "list_inbox_rules",
    "set_inbox_rule",
    "remove_inbox_rule",
    "propose_draft",
    "list_projects",
    "list_commitments",
    "create_project",
    "track_commitment",
];
const LEGACY_RULE_TOOL: &str = "manage_inbox_rules";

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
    let mut response = json_response(
        StatusCode::UNAUTHORIZED,
        json!({"error":"Invalid MCP bearer token."}),
    );
    response
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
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

fn tool_error_json(id: Value, value: Value) -> Value {
    rpc_result(
        id,
        json!({"content":[{"type":"text","text":value.to_string()}],"isError":true}),
    )
}

fn arg<'a>(args: &'a Value, snake: &str, camel: &str) -> Option<&'a Value> {
    args.get(snake).or_else(|| args.get(camel))
}

fn arg_string(args: &Value, snake: &str, camel: &str) -> Option<String> {
    arg(args, snake, camel)?.as_str().map(str::to_string)
}

fn optional_string(args: &Value, snake: &str, camel: &str) -> Result<Option<String>, MailError> {
    match arg(args, snake, camel) {
        None => Ok(None),
        Some(value) => value
            .as_str()
            .map(str::to_string)
            .map(Some)
            .ok_or_else(|| MailError::InvalidInput("Invalid string input.".into())),
    }
}

fn arg_bool(args: &Value, snake: &str, camel: &str, default: bool) -> Result<bool, MailError> {
    match arg(args, snake, camel) {
        None => Ok(default),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| MailError::InvalidInput("Invalid boolean input.".into())),
    }
}

fn arg_bool_any(args: &Value, keys: &[&str], default: bool) -> Result<bool, MailError> {
    for key in keys {
        if let Some(value) = args.get(*key) {
            return value
                .as_bool()
                .ok_or_else(|| MailError::InvalidInput("Invalid boolean input.".into()));
        }
    }
    Ok(default)
}

fn arg_id(args: &Value) -> Option<String> {
    args.get("id")
        .or_else(|| args.get("emailId"))
        .or_else(|| args.get("email_id"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn invalid_input(message: &str) -> MailError {
    MailError::InvalidInput(message.into())
}

fn require_agent<'a>(auth: &'a Auth) -> Result<&'a AgentGrant, MailError> {
    auth.agent().ok_or(MailError::Permission)
}

fn require_mail(state: &McpState, auth: &Auth, id: &str) -> Result<Mail, MailError> {
    let mail = state
        .store
        .get_mail(id)?
        .ok_or_else(|| MailError::NotFound("Mail not found.".into()))?;
    if !auth.account_allowed(&mail.account_id)
        || state.store.get_account(&mail.account_id)?.is_none()
    {
        return Err(MailError::Permission);
    }
    Ok(mail)
}

fn require_account_scope(state: &McpState, auth: &Auth, account_id: &str) -> Result<(), MailError> {
    if !auth.account_allowed(account_id) || state.store.get_account(account_id)?.is_none() {
        return Err(MailError::Permission);
    }
    Ok(())
}

fn iso_date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|date| date.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| "1970-01-01T00:00:00.000Z".into())
}

fn computed_category(mail: &Mail, now: i64) -> &'static str {
    if mail.archived {
        "archive"
    } else if mail.snoozed_until.is_some_and(|until| until > now) {
        "snoozed"
    } else {
        match mail.category {
            emc2_core::Category::Important => "important",
            emc2_core::Category::Other => "other",
        }
    }
}

fn handled_summary(mail: &Mail, names: Option<&[String]>) -> Option<Value> {
    let handled = mail.handled.as_ref()?;
    let mut value = json!({
        "at": iso_date(handled.at),
        "by": handled.by,
    });
    if let Some(reason) = &handled.reason {
        value["reason"] =
            json!(names.map_or_else(|| reason.clone(), |names| redact_text(reason, names),));
    }
    Some(value)
}

fn mail_summary(mail: &Mail, names: Option<&[String]>) -> Value {
    let now = chrono::Utc::now().timestamp_millis();
    let (sender, address, to, subject, preview) = if let Some(names) = names {
        (
            redact_sender_name(&mail.sender, names),
            redact_address(&mail.address, names),
            redact_address(&mail.to, names),
            redact_text(&mail.subject, names),
            redact_text(&mail.preview, names),
        )
    } else {
        (
            mail.sender.clone(),
            mail.address.clone(),
            mail.to.clone(),
            mail.subject.clone(),
            mail.preview.clone(),
        )
    };
    let mut value = json!({
        "id": mail.id,
        "from": {"name": sender, "address": address},
        "to": to,
        "subject": subject,
        "preview": preview,
        "date": iso_date(mail.date),
        "unread": mail.unread,
        "category": computed_category(mail, now),
        "relevance": mail.relevance,
        "accountId": mail.account_id,
        "direction": mail.direction.unwrap_or(MailDirection::Received),
        "pinned": mail.pinned == Some(true),
        "snoozedUntil": mail.snoozed_until,
    });
    if let Some(handled) = handled_summary(mail, names) {
        value["handled"] = handled;
    }
    value
}

fn redact_message_id(id: &str) -> String {
    if id.starts_with('<') && id.ends_with('>') {
        format!("<{PRIVACY_MASK}>")
    } else {
        PRIVACY_MASK.into()
    }
}

fn mail_full(mail: &Mail, names: Option<&[String]>) -> Value {
    let mut value = mail_summary(mail, names);
    let (body, cc, reply_to, message_id, in_reply_to, references) = if let Some(names) = names {
        (
            redact_text(&mail.body, names),
            mail.cc
                .as_deref()
                .map(|cc| redact_address(cc, names))
                .unwrap_or_default(),
            redact_address(mail.reply_to.as_deref().unwrap_or(&mail.address), names),
            mail.message_id.as_deref().map(redact_message_id),
            mail.in_reply_to.as_deref().map(redact_message_id),
            mail.references
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .map(|reference| redact_message_id(reference))
                .collect::<Vec<_>>(),
        )
    } else {
        (
            mail.body.clone(),
            mail.cc.clone().unwrap_or_default(),
            mail.reply_to
                .clone()
                .unwrap_or_else(|| mail.address.clone()),
            mail.message_id.clone(),
            mail.in_reply_to.clone(),
            mail.references.clone().unwrap_or_default(),
        )
    };
    if let Some(object) = value.as_object_mut() {
        object.insert("body".into(), json!(body));
        object.insert("cc".into(), json!(cc));
        object.insert("replyTo".into(), json!(reply_to));
        object.insert("messageId".into(), json!(message_id));
        object.insert("threadId".into(), json!(mail.thread_id));
        object.insert("references".into(), json!(references));
        if let Some(in_reply_to) = in_reply_to {
            object.insert("inReplyTo".into(), json!(in_reply_to));
        }
        if let Some(attachments) = &mail.attachments {
            object.insert("attachments".into(), json!(attachments));
        }
        // Raw headers are never part of the MCP response contract. Constructing
        // the response field-by-field also prevents future stored header data
        // from bypassing redaction.
        object.remove("rawHeaders");
    }
    value
}

fn redact_gap(gap: &str, names: &[String]) -> String {
    const PREFIX: &str = "Referenced message unavailable: ";
    if let Some(rest) = gap.strip_prefix(PREFIX) {
        format!("{PREFIX}{}", redact_message_id(rest))
    } else {
        redact_text(gap, names)
    }
}

fn privacy_input(mail: &Mail) -> MailPrivacyInput {
    MailPrivacyInput {
        sender: mail.sender.clone(),
        address: mail.address.clone(),
        to: mail.to.clone(),
        cc: mail.cc.clone().unwrap_or_default(),
        reply_to: mail.reply_to.clone().unwrap_or_default(),
        direction: mail.direction,
    }
}

fn redaction_names(
    state: &McpState,
    auth: &Auth,
    mails: &[Mail],
) -> Result<Vec<String>, MailError> {
    let stored = state
        .store
        .list_accounts()?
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
    let inputs = mails.iter().map(privacy_input).collect::<Vec<_>>();
    Ok(collect_mail_private_names(&accounts, &inputs))
}

fn redacted_page_summaries(
    state: &McpState,
    auth: &Auth,
    slice: &[Mail],
    permitted_mails: &[Mail],
) -> Result<Vec<Value>, MailError> {
    let page_members = conversation_members(slice, permitted_mails);
    let mut by_mail_id: HashMap<String, Vec<String>> = HashMap::new();
    let mut rows = Vec::with_capacity(slice.len());
    for mail in slice {
        let names = if let Some(names) = by_mail_id.get(&mail.id) {
            names.clone()
        } else {
            let thread = conversation_members(std::slice::from_ref(mail), &page_members);
            let names = redaction_names(state, auth, &thread)?;
            for member in &thread {
                by_mail_id.insert(member.id.clone(), names.clone());
            }
            names
        };
        rows.push(mail_summary(mail, Some(&names)));
    }
    Ok(rows)
}

#[derive(Debug)]
struct PageInput {
    view: Option<String>,
    category: Option<String>,
    account_id: Option<String>,
    unread_only: bool,
    pinned_only: bool,
    redact: bool,
    limit: usize,
    offset: usize,
}

fn parse_page_input(args: &Value) -> Result<PageInput, MailError> {
    let view = optional_string(args, "view", "view")?;
    if view
        .as_deref()
        .is_some_and(|view| !matches!(view, "inbox" | "sent" | "all"))
    {
        return Err(invalid_input("Invalid mail view."));
    }
    let category = optional_string(args, "category", "category")?;
    if category
        .as_deref()
        .is_some_and(|category| !matches!(category, "important" | "other" | "snoozed" | "archive"))
    {
        return Err(invalid_input("Invalid mail category."));
    }
    let limit = match arg(args, "limit", "limit") {
        None => 25,
        Some(value) => value
            .as_u64()
            .filter(|limit| (1..=100).contains(limit))
            .ok_or_else(|| invalid_input("Invalid page limit."))? as usize,
    };
    let offset = match arg(args, "offset", "offset") {
        None => 0,
        Some(value) => value
            .as_u64()
            .ok_or_else(|| invalid_input("Invalid page offset."))? as usize,
    };
    let unread_only = arg_bool_any(args, &["unreadOnly", "unread_only", "unread"], false)?;
    let pinned_only = arg_bool_any(args, &["pinnedOnly", "pinned_only", "pinned"], false)?;
    let redact = arg_bool(args, "redact", "redact", false)?;
    Ok(PageInput {
        view,
        category,
        account_id: optional_string(args, "account_id", "accountId")?,
        unread_only,
        pinned_only,
        redact,
        limit,
        offset,
    })
}

fn page_results(
    state: &McpState,
    auth: &Auth,
    args: &Value,
    query: Option<(&str, &str)>,
) -> Result<Value, MailError> {
    let input = parse_page_input(args)?;
    if let Some(account) = &input.account_id {
        require_account_scope(state, auth, account)?;
    }
    let permitted_mails = state
        .store
        .list_mails()?
        .into_iter()
        .filter(|mail| auth.account_allowed(&mail.account_id))
        .collect::<Vec<_>>();
    let mut compiled = None;
    let mut typos = false;
    let mut substring_query = None;
    if let Some((query, syntax)) = query {
        if syntax == "app" {
            let accounts = state
                .store
                .list_accounts()?
                .into_iter()
                .filter(|account| auth.account_allowed(&account.account.id))
                .map(|account| account.account)
                .collect::<Vec<_>>();
            let exact = compile_mail_search(query, &accounts, false);
            if exact.error().is_some() {
                return Err(invalid_input(
                    "Invalid search. Check quotes, fields, and dates.",
                ));
            }
            let exact_matches = permitted_mails.iter().any(|mail| exact.matches(mail));
            let mut active = exact;
            if !exact_matches && active.typo_eligible() {
                let fuzzy = compile_mail_search(query, &accounts, true);
                if permitted_mails.iter().any(|mail| fuzzy.matches(mail)) {
                    active = fuzzy;
                    typos = true;
                }
            }
            compiled = Some(active);
        } else {
            substring_query = Some(query.to_lowercase());
        }
    }
    let now = chrono::Utc::now().timestamp_millis();
    let mut matches = permitted_mails
        .iter()
        .filter(|mail| {
            (input.view.as_deref() != Some("sent") || mail.direction == Some(MailDirection::Sent))
                && (input.view.as_deref() != Some("inbox")
                    || (mail.direction != Some(MailDirection::Sent)
                        && !mail.archived
                        && mail.handled.is_none()
                        && mail.snoozed_until.is_none_or(|until| until <= now)))
                && input
                    .category
                    .as_deref()
                    .is_none_or(|category| computed_category(mail, now) == category)
                && input
                    .account_id
                    .as_ref()
                    .is_none_or(|account| account == &mail.account_id)
                && (!input.unread_only || mail.unread)
                && (!input.pinned_only || mail.pinned == Some(true))
                && match (&substring_query, &compiled) {
                    (Some(query), _) => [
                        mail.sender.as_str(),
                        mail.address.as_str(),
                        mail.subject.as_str(),
                        mail.body.as_str(),
                    ]
                    .iter()
                    .any(|value| value.to_lowercase().contains(query)),
                    (None, Some(search)) => search.matches(mail),
                    (None, None) => true,
                }
        })
        .cloned()
        .collect::<Vec<_>>();
    matches.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.id.cmp(&b.id)));
    let end = input.offset.saturating_add(input.limit);
    let slice = matches
        .iter()
        .skip(input.offset)
        .take(input.limit)
        .cloned()
        .collect::<Vec<_>>();
    let emails = if input.redact {
        redacted_page_summaries(state, auth, &slice, &permitted_mails)?
    } else {
        slice.iter().map(|mail| mail_summary(mail, None)).collect()
    };
    let mut result = json!({
        "emails": emails,
        "nextOffset": if end < matches.len() { json!(end) } else { Value::Null },
    });
    if typos {
        result["typos"] = json!(true);
    }
    Ok(result)
}

fn read_only_annotations() -> Value {
    json!({"readOnlyHint":true,"destructiveHint":false,"openWorldHint":false})
}

fn approval_annotations() -> Value {
    json!({"destructiveHint":false,"openWorldHint":true})
}

fn local_change_annotations() -> Value {
    json!({"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false})
}

fn annotations(name: &str) -> Value {
    match name {
        "get_connection_status"
        | "list_accounts"
        | "list_emails"
        | "search_emails"
        | "get_thread"
        | "list_inbox_rules"
        | "list_projects"
        | "list_commitments" => read_only_annotations(),
        "read_email" | "reply_to_email" | "archive_email" | "mark_read" => approval_annotations(),
        "mark_handled" | "unmark_handled" | "set_inbox_rule" | "create_project"
        | "track_commitment" => local_change_annotations(),
        "remove_inbox_rule" => {
            json!({"readOnlyHint":false,"destructiveHint":true,"idempotentHint":true,"openWorldHint":false})
        }
        "propose_draft" => json!({"destructiveHint":false,"openWorldHint":false}),
        _ => json!({}),
    }
}

fn tool_schema(name: &str) -> Value {
    let properties = match name {
        "read_email" => {
            json!({"id":{"type":"string"},"markRead":{"type":"boolean"},"redact":{"type":"boolean"}})
        }
        "get_thread" => json!({"id":{"type":"string"},"redact":{"type":"boolean"}}),
        "archive_email" | "mark_read" | "unmark_handled" => json!({"id":{"type":"string"}}),
        "mark_handled" => json!({"id":{"type":"string"},"reason":{"type":"string"}}),
        "search_emails" => {
            json!({"query":{"type":"string"},"syntax":{"type":"string","enum":["substring","app"]},"view":{"type":"string","enum":["inbox","sent","all"]},"category":{"type":"string","enum":["important","other","snoozed","archive"]},"accountId":{"type":"string"},"unreadOnly":{"type":"boolean"},"pinnedOnly":{"type":"boolean"},"redact":{"type":"boolean"},"limit":{"type":"number"},"offset":{"type":"number"}})
        }
        "list_emails" => {
            json!({"view":{"type":"string","enum":["inbox","sent","all"]},"category":{"type":"string","enum":["important","other","snoozed","archive"]},"accountId":{"type":"string"},"unreadOnly":{"type":"boolean"},"pinnedOnly":{"type":"boolean"},"redact":{"type":"boolean"},"limit":{"type":"number"},"offset":{"type":"number"}})
        }
        "reply_to_email" => {
            json!({"id":{"type":"string"},"body":{"type":"string"},"replyAll":{"type":"boolean"},"cc":{"type":"array","items":{"type":"string"}}})
        }
        "propose_draft" => {
            json!({"accountId":{"type":"string"},"content":{"type":"object"},"sourceMailId":{"type":"string"}})
        }
        "list_projects" | "list_commitments" | "list_inbox_rules" => {
            json!({"accountId":{"type":"string"}})
        }
        "create_project" => {
            json!({"requestId":{"type":"string"},"accountId":{"type":"string"},"name":{"type":"string"},"sourceMailIds":{"type":"array","items":{"type":"string"}}})
        }
        "track_commitment" => {
            json!({"requestId":{"type":"string"},"accountId":{"type":"string"},"sourceMailId":{"type":"string"},"text":{"type":"string"},"reason":{"type":"string"},"status":{"type":"string"}})
        }
        "set_inbox_rule" => {
            json!({"accountId":{"type":"string"},"sender":{"type":"string"},"tab":{"type":"string"},"reason":{"type":"string"},"condition":{"type":"object"}})
        }
        "remove_inbox_rule" => json!({"id":{"type":"string"}}),
        _ => json!({}),
    };
    json!({
        "name":name,
        "description":format!("Emc² {name}"),
        "inputSchema":{"type":"object","properties":properties,"additionalProperties":true},
        "annotations":annotations(name),
    })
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
    let grants = store.list_agent_grants().map_err(|_| ())?;
    if let Some(grant) = grants
        .into_iter()
        .find(|grant| token_equal(token, &grant.token))
    {
        return Ok(Auth::Agent(grant));
    }
    if settings
        .token
        .as_deref()
        .is_some_and(|master| !master.is_empty() && token_equal(token, master))
    {
        return Ok(Auth::Master);
    }
    Err(())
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

fn host_forbidden(headers: &HeaderMap) -> bool {
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
    else {
        return true;
    };
    let host = host.trim();
    let name = if let Some((name, port)) = host.rsplit_once(':')
        && !name.contains(':')
        && !port.is_empty()
        && port.chars().all(|ch| ch.is_ascii_digit())
    {
        name
    } else {
        host
    };
    !matches!(name, "127.0.0.1" | "localhost")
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
    !local.is_empty() && !domain.is_empty()
}

fn address_list(input: &str) -> Vec<String> {
    input
        .split(|ch| {
            matches!(
                ch,
                ' ' | '\t' | '\r' | '\n' | '<' | '>' | ',' | ';' | '"' | '\'' | '(' | ')'
            )
        })
        .filter(|token| token.contains('@'))
        .map(|token| token.trim_matches(|ch| matches!(ch, '.' | ':')))
        .filter(|token| valid_email(token))
        .map(str::to_string)
        .collect()
}

fn string_list(value: Option<&Value>) -> Result<Option<Vec<String>>, MailError> {
    let Some(value) = value else {
        return Ok(None);
    };
    if let Some(text) = value.as_str() {
        return Ok(Some(vec![text.to_string()]));
    }
    let Some(items) = value.as_array() else {
        return Err(invalid_input("Recipients are invalid."));
    };
    let mut output = Vec::with_capacity(items.len());
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(invalid_input("Recipients are invalid."));
        };
        output.push(text.to_string());
    }
    Ok(Some(output))
}

fn strict_string_list(value: Option<&Value>) -> Result<Option<Vec<String>>, MailError> {
    let Some(value) = value else {
        return Ok(None);
    };
    if !value.is_array() {
        return Err(invalid_input("Recipients are invalid."));
    }
    string_list(Some(value))
}

fn strict_optional_string(
    object: &Value,
    camel: &str,
    snake: &str,
) -> Result<Option<String>, MailError> {
    let mut present = Vec::new();
    for key in [camel, snake] {
        if let Some(value) = object.get(key) {
            present.push(value);
        }
    }
    if present.len() > 1 {
        return Err(invalid_input("Draft content is invalid."));
    }
    let Some(value) = present.pop() else {
        return Ok(None);
    };
    value
        .as_str()
        .map(str::to_string)
        .map(Some)
        .ok_or_else(|| invalid_input("Draft content is invalid."))
}

fn connection_status(state: &McpState, auth: &Auth) -> Result<Value, MailError> {
    let tools = auth
        .agent()
        .map(|grant| grant.tools.clone())
        .unwrap_or_default();
    let account_count = state
        .store
        .list_accounts()?
        .into_iter()
        .filter(|account| auth.account_allowed(&account.account.id))
        .count();
    Ok(json!({
        "version": 1,
        "capabilities": {
            "mailViews": ["inbox", "sent", "all"],
            "searchSyntax": ["substring", "app"],
            "mailFilters": ["pinnedOnly"],
            "redaction": ["accounts", "mail"],
            "reply": {"mode":"proposal","approval":"draft","sendsMail":false},
        },
        "permissions": {
            "tools": tools,
            "accountCount": account_count,
        },
    }))
}

fn handled_state(mail: &Mail) -> Value {
    json!({
        "id": mail.id,
        "handled": handled_summary(mail, None),
    })
}

fn validate_handled_reason(args: &Value) -> Result<String, MailError> {
    let reason = arg_string(args, "reason", "reason")
        .ok_or_else(|| invalid_input("Choose a reason between 1 and 500 characters."))?;
    let trimmed = reason.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 500 {
        return Err(invalid_input(
            "Choose a reason between 1 and 500 characters.",
        ));
    }
    Ok(trimmed.to_string())
}

fn rule_account_arg(args: &Value) -> Result<String, MailError> {
    let account = arg_string(args, "account_id", "accountId")
        .ok_or_else(|| invalid_input("accountId is required"))?;
    let trimmed = account.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 2000 {
        return Err(invalid_input("accountId is required"));
    }
    Ok(trimmed.to_string())
}

fn legacy_rule_args(args: &Value) -> Result<(String, Value), MailError> {
    let action = arg_string(args, "action", "action").unwrap_or_else(|| "list".into());
    match action.as_str() {
        "list" => {
            let account_id = rule_account_arg(args)?;
            Ok(("list_inbox_rules".into(), json!({"accountId":account_id})))
        }
        "remove" => {
            let id = arg_string(args, "rule_id", "ruleId")
                .or_else(|| arg_string(args, "id", "id"))
                .ok_or_else(|| invalid_input("ruleId is required"))?;
            Ok(("remove_inbox_rule".into(), json!({"id":id})))
        }
        "set" | "upsert" => {
            let rule = arg(args, "rule", "rule").cloned().unwrap_or_else(|| {
                let mut value = args.clone();
                if let Some(object) = value.as_object_mut() {
                    object.remove("action");
                    object.remove("rule");
                }
                value
            });
            Ok(("set_inbox_rule".into(), rule))
        }
        _ => Err(invalid_input(
            "manage_inbox_rules action must be list, set, upsert or remove",
        )),
    }
}

fn creation_failure() -> &'static str {
    "Creation not confirmed. Read scoped saved work before continuing. Retry only with the same requestId and identical input; never use a new requestId to retry an uncertain creation."
}

fn failure_payload(error: &MailError, auth: &Auth, tool: &str, mark_read_proposal: bool) -> Value {
    let text = error.to_string();
    if matches!(error, MailError::Permission) {
        let permission_tool = if tool == "unmark_handled" {
            "mark_handled"
        } else if tool == "read_email" && mark_read_proposal {
            "mark_read"
        } else if matches!(
            tool,
            "list_inbox_rules" | "set_inbox_rule" | "remove_inbox_rule"
        ) {
            "manage_inbox_rules"
        } else {
            tool
        };
        return if auth.agent().is_some() {
            json!({
                "code":"MCP_PERMISSION_REQUIRED",
                "error":format!("This connection does not allow {permission_tool}. In Settings, AI and agents, choose an assistant with the required account and permission and use its connection setup."),
            })
        } else {
            json!({
                "code":"MCP_ASSISTANT_REQUIRED",
                "error":"Connect an assistant in Settings, AI and agents. The general MCP token does not grant account access.",
            })
        };
    }
    if text == "Invalid search. Check quotes, fields, and dates." {
        return json!({
            "code":"MCP_INVALID_QUERY",
            "error":"Invalid search. Check quotes, fields, and dates.",
        });
    }
    if text.starts_with("You set this rule in Teach")
        || text.starts_with("Another assistant set this rule")
        || text.starts_with("Another assistant remove this rule")
        || text.starts_with("This sender is someone the user has written to")
        || text == "Rule not found."
    {
        return json!({"code":"MCP_RULE_REFUSED","error":text});
    }
    if text.starts_with("Another assistant marked this email handled")
        || text.starts_with("The user marked this email handled")
        || text == "Archived mail cannot be marked handled. It is already out of the Inbox."
    {
        return json!({"code":"MCP_HANDLED_REFUSED","error":text});
    }
    let generic = if matches!(tool, "create_project" | "track_commitment") {
        creation_failure()
    } else {
        "Operation failed. Check the account connection and wait for sync to finish, then try again. Do not retry a send without checking delivery."
    };
    json!({"error":generic})
}

fn call_tool(state: &McpState, auth: &Auth, name: &str, args: Value) -> Result<Value, MailError> {
    if !auth.tool_allowed(name) {
        return Err(MailError::Permission);
    }
    match name {
        "get_connection_status" => connection_status(state, auth),
        "list_accounts" => {
            let redact = arg_bool(&args, "redact", "redact", false)?;
            let accounts = state
                .store
                .list_accounts()?
                .into_iter()
                .filter(|account| auth.account_allowed(&account.account.id))
                .map(|account| {
                    json!({
                        "id": account.account.id.clone(),
                        "email": if redact { redact_address(&account.account.email, &[]) } else { account.account.email.clone() },
                        "provider": account.account.provider,
                    })
                })
                .collect::<Vec<_>>();
            Ok(json!(accounts))
        }
        "list_emails" => page_results(state, auth, &args, None),
        "search_emails" => {
            let query = optional_string(&args, "query", "query")?
                .map(|query| query.trim().to_string())
                .filter(|query| !query.is_empty() && query.chars().count() <= 2000)
                .ok_or_else(|| invalid_input("Invalid search input."))?;
            let syntax =
                optional_string(&args, "syntax", "syntax")?.unwrap_or_else(|| "substring".into());
            if !matches!(syntax.as_str(), "substring" | "app") {
                return Err(invalid_input("Invalid search syntax."));
            }
            page_results(state, auth, &args, Some((&query, &syntax)))
        }
        "read_email" => {
            let id = arg_id(&args).ok_or_else(|| invalid_input("id is required"))?;
            let mail = require_mail(state, auth, &id)?;
            let mark_read = arg_bool(&args, "mark_read", "markRead", false)?;
            if mark_read {
                let agent = require_agent(auth)?;
                return Ok(json!(propose_agent_action(
                    &state.store,
                    &agent.id,
                    AgentAction::Read,
                    AgentProposalPayload::Mail { mail_id: id },
                    None,
                    None,
                )?));
            }
            let redact = arg_bool(&args, "redact", "redact", false)?;
            if !redact {
                return Ok(mail_full(&mail, None));
            }
            let thread = conversation(&state.store, &id)?;
            let names = redaction_names(state, auth, &thread.messages)?;
            Ok(mail_full(&mail, Some(&names)))
        }
        "get_thread" => {
            let id = arg_id(&args).ok_or_else(|| invalid_input("id is required"))?;
            require_mail(state, auth, &id)?;
            let result = conversation(&state.store, &id)?;
            let redact = arg_bool(&args, "redact", "redact", false)?;
            let mut output = if redact {
                let names = redaction_names(state, auth, &result.messages)?;
                json!({
                    "emails": result.messages.iter().map(|mail| mail_full(mail, Some(&names))).collect::<Vec<_>>(),
                    "gaps": result.gaps.iter().map(|gap| redact_gap(gap, &names)).collect::<Vec<_>>(),
                })
            } else {
                json!({
                    "emails": result.messages.iter().map(|mail| mail_full(mail, None)).collect::<Vec<_>>(),
                    "gaps": result.gaps,
                })
            };
            if let Some(coverage) = &result.coverage {
                let mut coverage_value = serde_json::to_value(coverage)?;
                if redact && let Some(error) = &coverage.error {
                    let names = redaction_names(state, auth, &result.messages)?;
                    coverage_value["error"] = json!(redact_text(error, &names));
                }
                output["coverage"] = coverage_value;
            }
            Ok(output)
        }
        "archive_email" | "mark_read" => {
            let id = arg_id(&args).ok_or_else(|| invalid_input("id is required"))?;
            require_mail(state, auth, &id)?;
            let agent = require_agent(auth)?;
            Ok(json!(propose_agent_action(
                &state.store,
                &agent.id,
                if name == "archive_email" {
                    AgentAction::Archive
                } else {
                    AgentAction::Read
                },
                AgentProposalPayload::Mail { mail_id: id },
                None,
                None,
            )?))
        }
        "mark_handled" => {
            let id = arg_id(&args).ok_or_else(|| invalid_input("id is required"))?;
            require_mail(state, auth, &id)?;
            let reason = validate_handled_reason(&args)?;
            let agent = require_agent(auth)?;
            let mail = state.service.mark_handled_by(
                &id,
                Some((agent.id.clone(), agent.name.clone())),
                Some(reason),
            )?;
            Ok(json!({"email":handled_state(&mail)}))
        }
        "unmark_handled" => {
            let id = arg_id(&args).ok_or_else(|| invalid_input("id is required"))?;
            require_mail(state, auth, &id)?;
            let agent = require_agent(auth)?;
            let mail = state.service.clear_handled_by(&id, &agent.id)?;
            Ok(json!({"email":handled_state(&mail)}))
        }
        "reply_to_email" => {
            let id = arg_id(&args).ok_or_else(|| invalid_input("id is required"))?;
            let body = arg_string(&args, "body", "body")
                .filter(|body| !body.is_empty() && body.chars().count() <= 1_000_000)
                .ok_or_else(|| invalid_input("body is required"))?;
            let reply_all = arg_bool(&args, "reply_all", "replyAll", false)?;
            let explicit_cc = strict_string_list(arg(&args, "cc", "cc"))?.unwrap_or_default();
            if explicit_cc.len() > 100 || explicit_cc.iter().any(|cc| !valid_zod_email(cc)) {
                return Err(invalid_input("Recipients are invalid."));
            }
            let mail = require_mail(state, auth, &id)?;
            let account = state
                .store
                .get_account(&mail.account_id)?
                .ok_or(MailError::Permission)?;
            let original_to = address_list(&mail.to);
            let to = if mail.direction == Some(MailDirection::Sent) {
                original_to
                    .iter()
                    .find(|address| {
                        !address.eq_ignore_ascii_case(&account.account.email)
                    })
                    .cloned()
                    .or_else(|| original_to.first().cloned())
                    .ok_or_else(|| {
                        invalid_input(
                            "The original recipient is unavailable. Prepare a draft with explicit recipients.",
                        )
                    })?
            } else {
                mail.reply_to
                    .clone()
                    .filter(|reply_to| !reply_to.is_empty())
                    .unwrap_or_else(|| mail.address.clone())
            };
            let mut recipients = explicit_cc;
            if reply_all {
                recipients.extend(address_list(&format!(
                    "{}, {}",
                    mail.to,
                    mail.cc.clone().unwrap_or_default()
                )));
            }
            let mut seen = vec![account.account.email.to_lowercase(), to.to_lowercase()];
            let mut extra = Vec::new();
            for address in recipients {
                let key = address.to_lowercase();
                if seen.contains(&key) {
                    continue;
                }
                seen.push(key);
                extra.push(address);
            }
            let references = if let Some(message_id) = &mail.message_id {
                let mut references = mail
                    .references
                    .clone()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|reference| reference != message_id)
                    .collect::<Vec<_>>();
                if references.len() > 99 {
                    references = references.split_off(references.len() - 99);
                }
                references.push(message_id.clone());
                Some(references)
            } else {
                mail.references
                    .clone()
                    .filter(|references| !references.is_empty())
            };
            let payload = AgentPayload {
                account_id: mail.account_id.clone(),
                html: None,
                invitation: None,
                cc: Some(extra),
                bcc: None,
                attachments: None,
                to: vec![to],
                subject: if mail.subject.to_ascii_lowercase().starts_with("re:") {
                    mail.subject.clone()
                } else {
                    format!("Re: {}", mail.subject)
                },
                body,
                in_reply_to: mail.message_id.clone(),
                thread_id: mail.thread_id.clone(),
                references,
                send_unknown: None,
            };
            let agent = require_agent(auth)?;
            Ok(json!(propose_agent_action(
                &state.store,
                &agent.id,
                AgentAction::Send,
                AgentProposalPayload::Draft(Box::new(payload)),
                Some(mail.id),
                None,
            )?))
        }
        "propose_draft" => {
            let account_id = arg_string(&args, "account_id", "accountId")
                .ok_or_else(|| invalid_input("accountId is required"))?;
            require_account_scope(state, auth, &account_id)?;
            let mut content = args.get("content").cloned().unwrap_or_else(|| args.clone());
            if args.get("content").is_none()
                && let Some(object) = content.as_object_mut()
            {
                object.remove("accountId");
                object.remove("account_id");
                object.remove("sourceMailId");
                object.remove("source_mail_id");
            }
            const CONTENT_KEYS: &[&str] = &[
                "invitation",
                "to",
                "bcc",
                "cc",
                "attachments",
                "subject",
                "body",
                "inReplyTo",
                "in_reply_to",
                "threadId",
                "thread_id",
                "references",
                "sendUnknown",
                "send_unknown",
            ];
            if content.as_object().is_some_and(|object| {
                object
                    .keys()
                    .any(|key| !CONTENT_KEYS.contains(&key.as_str()))
            }) {
                return Err(invalid_input("Draft content is invalid."));
            }
            if content.get("html").is_some() || content.get("invitation").is_some() {
                return Err(invalid_input("MCP drafts are plain text only."));
            }
            let to = string_list(content.get("to"))?
                .ok_or_else(|| invalid_input("Recipients are invalid."))?;
            if to.len() > 100
                || to.iter().any(|recipient| recipient.chars().count() > 10000)
                || to
                    .iter()
                    .map(|recipient| recipient.len() + 1)
                    .sum::<usize>()
                    > 10001
            {
                return Err(invalid_input("Recipients are invalid."));
            }
            let cc = strict_string_list(content.get("cc"))?;
            let bcc = strict_string_list(content.get("bcc"))?;
            let cc_values = cc.as_deref().unwrap_or(&[]);
            let bcc_values = bcc.as_deref().unwrap_or(&[]);
            if cc_values.len() > 100
                || bcc_values.len() > 100
                || cc_values
                    .iter()
                    .chain(bcc_values.iter())
                    .any(|recipient| recipient.chars().count() > 320)
            {
                return Err(invalid_input("Recipients are invalid."));
            }
            let subject = content
                .get("subject")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid_input("Draft content is invalid."))?;
            let body = content
                .get("body")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid_input("Draft content is invalid."))?;
            if subject.chars().count() > 998 || body.chars().count() > 1_000_000 {
                return Err(invalid_input("Draft content is invalid."));
            }
            let in_reply_to = strict_optional_string(&content, "inReplyTo", "in_reply_to")?;
            let thread_id = strict_optional_string(&content, "threadId", "thread_id")?;
            let references = strict_string_list(content.get("references"))?;
            if in_reply_to
                .as_deref()
                .is_some_and(|value| value.chars().count() > 998)
                || thread_id
                    .as_deref()
                    .is_some_and(|value| value.chars().count() > 100)
                || references.as_ref().is_some_and(|values| {
                    values.len() > 100 || values.iter().any(|value| value.chars().count() > 998)
                })
            {
                return Err(invalid_input("Draft content is invalid."));
            }
            let attachments: Option<Vec<DraftAttachment>> = content
                .get("attachments")
                .map(parse_draft_attachments_input)
                .transpose()?;
            let send_unknown = match content
                .get("sendUnknown")
                .or_else(|| content.get("send_unknown"))
            {
                None => None,
                Some(value) => Some(
                    value
                        .as_bool()
                        .ok_or_else(|| invalid_input("Draft content is invalid."))?,
                ),
            };
            let payload = AgentPayload {
                account_id,
                html: None,
                invitation: None,
                cc,
                bcc,
                attachments,
                to,
                subject: subject.to_string(),
                body: body.to_string(),
                in_reply_to,
                thread_id,
                references,
                send_unknown,
            };
            let source_mail_id = arg_string(&args, "source_mail_id", "sourceMailId");
            let agent = require_agent(auth)?;
            Ok(json!(propose_agent_action(
                &state.store,
                &agent.id,
                AgentAction::Draft,
                AgentProposalPayload::Draft(Box::new(payload)),
                source_mail_id,
                None,
            )?))
        }
        "list_projects" => {
            let account_id = rule_account_arg(&args)?;
            let agent = require_agent(auth)?;
            Ok(json!({"projects":list_agent_projects(&state.store,&agent.id,&account_id)?}))
        }
        "list_commitments" => {
            let account_id = rule_account_arg(&args)?;
            let agent = require_agent(auth)?;
            Ok(json!({"commitments":list_agent_commitments(&state.store,&agent.id,&account_id)?}))
        }
        "create_project" => {
            let agent = require_agent(auth)?;
            let input: AgentProjectInput = serde_json::from_value(args.clone())
                .map_err(|_| MailError::InvalidInput("Invalid create_project input.".into()))?;
            Ok(json!(create_agent_project(&state.store, &agent.id, input)?))
        }
        "track_commitment" => {
            let agent = require_agent(auth)?;
            let input: AgentCommitmentInput = serde_json::from_value(args.clone())
                .map_err(|_| MailError::InvalidInput("Invalid track_commitment input.".into()))?;
            Ok(json!(track_agent_commitment(
                &state.store,
                &agent.id,
                input
            )?))
        }
        "list_inbox_rules" => {
            let account_id = rule_account_arg(&args)?;
            let agent = require_agent(auth)?;
            Ok(json!({"rules":list_agent_rules(&state.store,&agent.id,&account_id)?}))
        }
        "set_inbox_rule" => {
            let agent = require_agent(auth)?;
            let rule = set_agent_rule(&state.store, &agent.id, &args)?;
            Ok(json!({"rule":rule}))
        }
        "remove_inbox_rule" => {
            let id = arg_string(&args, "id", "id")
                .map(|id| id.trim().to_string())
                .filter(|id| !id.is_empty() && id.chars().count() <= 2000)
                .ok_or_else(|| invalid_input("id is required"))?;
            let agent = require_agent(auth)?;
            remove_agent_rule(&state.store, &agent.id, &id)?;
            Ok(json!({"ok":true}))
        }
        LEGACY_RULE_TOOL => {
            let (name, forwarded) = legacy_rule_args(&args)?;
            call_tool(state, auth, &name, forwarded)
        }
        _ => Err(invalid_input("unknown tool")),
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
            json!({"error":"Use MCP Streamable HTTP POST."}),
        );
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("POST"));
        return response;
    }
    if host_forbidden(&headers) || browser_forbidden(&headers) {
        return json_response(
            StatusCode::FORBIDDEN,
            json!({"error":"Only local, non-browser MCP requests are allowed."}),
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
            if !TOOLS.contains(&name) && name != LEGACY_RULE_TOOL {
                return json_response(StatusCode::OK, rpc_error(id, -32602, "Unknown tool"));
            }
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let mark_read_proposal = name == "read_email"
                && args
                    .get("markRead")
                    .or_else(|| args.get("mark_read"))
                    .and_then(Value::as_bool)
                    == Some(true);
            match call_tool(&state, &auth, name, args) {
                Ok(value) => tool_text(id, value),
                Err(error) => {
                    tool_error_json(id, failure_payload(&error, &auth, name, mark_read_proposal))
                }
            }
        }
        _ => rpc_error(id, -32601, "Method not found"),
    };
    json_response(StatusCode::OK, response)
}
