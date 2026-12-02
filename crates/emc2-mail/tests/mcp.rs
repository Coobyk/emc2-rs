use std::sync::Arc;

use emc2_core::{
    Account, AccountCredentials, AgentGrant, AgentProposalStatus, AgentTool, Category, Commitment,
    CommitmentStatus, DraftAttachment, InboxTab, Mail, MailDirection, MailHandled, MailHandledBy,
    McpSettings, Project, Provider, Rule, StoredAccount,
};
use emc2_mail::{MailService, MockTransport};
use emc2_store::MailStore;
use serde_json::{Value, json};

fn test_store() -> MailStore {
    let dir = std::env::temp_dir().join(format!("emc2-mcp-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    MailStore::open(&dir).unwrap()
}

fn account(id: &str) -> StoredAccount {
    StoredAccount {
        account: Account {
            id: id.into(),
            email: format!("{id}@example.com"),
            name: Some("Synthetic User".into()),
            provider: Provider::Imap,
            error: None,
            sync_failure: None,
            sync_warning: None,
            sync_status: None,
        },
        has_synced: None,
        credentials: AccountCredentials::default(),
    }
}

fn mail(account_id: &str) -> Mail {
    let mut mail = Mail::new(
        format!("{account_id}:1:1"),
        account_id,
        "1:1",
        "Sender",
        "sender@example.com",
        "user@example.com",
        "Searchable subject",
        "Searchable preview",
        "Searchable body",
        1,
    );
    mail.message_id = Some("<m1@example.com>".into());
    mail
}

struct Fixture {
    store: Arc<MailStore>,
    transport: Arc<MockTransport>,
    service: Arc<MailService>,
    server: emc2_mail::McpServerHandle,
}

async fn make_fixture(enabled: bool, allow_sending: bool) -> Fixture {
    let store = test_store();
    store.save_account(&account("a")).unwrap();
    store.save_account(&account("b")).unwrap();
    store.save_mail(&mail("a")).unwrap();
    store
        .save_mcp_settings(&McpSettings {
            enabled,
            allow_sending,
            token: Some("master-token".into()),
            endpoint: None,
        })
        .unwrap();
    let transport = Arc::new(MockTransport::new());
    let store = Arc::new(store);
    let service = Arc::new(MailService::new_shared(store.clone(), transport.clone()));
    let server = emc2_mail::start_mcp_server_shared(store.clone(), service.clone(), 0)
        .await
        .unwrap();
    assert!(server.endpoint().starts_with("http://127.0.0.1:"));
    Fixture {
        store,
        transport,
        service,
        server,
    }
}

async fn rpc(endpoint: &str, bearer: Option<&str>, body: Value) -> reqwest::Response {
    let mut request = reqwest::Client::new()
        .post(format!("{endpoint}/mcp"))
        .json(&body);
    if let Some(token) = bearer {
        request = request.bearer_auth(token);
    }
    request.send().await.unwrap()
}

fn call(name: &str, arguments: Value) -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}})
}

async fn tool(endpoint: &str, bearer: &str, name: &str, arguments: Value) -> Value {
    rpc(endpoint, Some(bearer), call(name, arguments))
        .await
        .json::<Value>()
        .await
        .unwrap()
}

fn decode_tool(result: &Value) -> Value {
    serde_json::from_str(result["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn grant(id: &str, token: &str, tools: Vec<AgentTool>) -> AgentGrant {
    AgentGrant {
        id: id.into(),
        name: format!("Synthetic {id}"),
        account_ids: vec!["a".into()],
        tools,
        token: token.into(),
        created_at: 1,
    }
}

#[tokio::test]
async fn disabled_by_default_shape_and_auth_browser_invariants() {
    let fixture = make_fixture(false, false).await;
    let response = rpc(
        &fixture.server.endpoint(),
        Some("master-token"),
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
    )
    .await;
    assert_eq!(response.status(), 404);
    fixture.server.shutdown().await;

    let fixture = make_fixture(true, false).await;
    let endpoint = fixture.server.endpoint();
    assert_eq!(
        rpc(
            &endpoint,
            None,
            json!({"jsonrpc":"2.0","id":1,"method":"initialize"})
        )
        .await
        .status(),
        401
    );
    assert_eq!(
        rpc(
            &endpoint,
            Some("wrong"),
            json!({"jsonrpc":"2.0","id":1,"method":"initialize"})
        )
        .await
        .status(),
        401
    );
    let browser = reqwest::Client::new()
        .post(format!("{endpoint}/mcp"))
        .bearer_auth("master-token")
        .header("Origin", "https://evil.example")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize"}))
        .send()
        .await
        .unwrap();
    assert_eq!(browser.status(), 403);
    let fetch = reqwest::Client::new()
        .post(format!("{endpoint}/mcp"))
        .bearer_auth("master-token")
        .header("Sec-Fetch-Site", "cross-site")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize"}))
        .send()
        .await
        .unwrap();
    assert_eq!(fetch.status(), 403);
    let get = reqwest::Client::new()
        .get(format!("{endpoint}/mcp"))
        .bearer_auth("master-token")
        .send()
        .await
        .unwrap();
    assert_eq!(get.status(), 405);
    assert_eq!(get.headers().get("allow").unwrap(), "POST");
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn master_token_discovers_inventory_but_never_accesses_accounts() {
    let fixture = make_fixture(true, false).await;
    let endpoint = fixture.server.endpoint();
    let init = rpc(&endpoint, Some("master-token"), json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}})).await.json::<Value>().await.unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "emc2");
    let tools = rpc(
        &endpoint,
        Some("master-token"),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await
    .json::<Value>()
    .await
    .unwrap();
    let names: Vec<_> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    for expected in [
        "get_connection_status",
        "list_accounts",
        "search_emails",
        "archive_email",
        "reply_to_email",
        "list_inbox_rules",
        "set_inbox_rule",
        "remove_inbox_rule",
        "unmark_handled",
    ] {
        assert!(names.contains(&expected), "missing {expected}");
    }
    let status = rpc(
        &endpoint,
        Some("master-token"),
        call("get_connection_status", json!({})),
    )
    .await
    .json::<Value>()
    .await
    .unwrap();
    assert!(
        !status["result"]["isError"].as_bool().unwrap_or(false),
        "{status}"
    );
    assert!(
        status["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("\"accountCount\":0")
    );
    let accounts = rpc(
        &endpoint,
        Some("master-token"),
        call("list_accounts", json!({})),
    )
    .await
    .json::<Value>()
    .await
    .unwrap();
    assert_eq!(accounts["result"]["isError"], true);
    assert!(
        !accounts["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("a@example.com")
    );
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn reply_creates_exactly_one_never_sent_proposal() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&AgentGrant {
            id: "agent-1".into(),
            name: "Reply scoped".into(),
            account_ids: vec!["a".into()],
            tools: vec![AgentTool::ReplyToEmail],
            token: "agent-token".into(),
            created_at: 1,
        })
        .unwrap();
    let endpoint = fixture.server.endpoint();
    let response = rpc(
        &endpoint,
        Some("agent-token"),
        call("reply_to_email", json!({"emailId":"a:1:1","body":"reply"})),
    )
    .await
    .json::<Value>()
    .await
    .unwrap();
    assert!(
        !response["result"]["isError"].as_bool().unwrap_or(false),
        "{response}"
    );
    let text = response["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("\"status\":\"pending\""), "{text}");
    assert!(text.contains("\"action\":\"send\""), "{text}");
    assert!(
        fixture.transport.calls().is_empty(),
        "proposal must never submit SMTP/provider mail"
    );
    assert!(
        fixture.store.list_drafts("a").unwrap().is_empty(),
        "approval has not created the editable draft yet"
    );
    assert!(!fixture.store.list_agent_proposals().unwrap().is_empty());
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn agent_token_enforces_tool_and_account_scope() {
    let fixture = make_fixture(true, true).await;
    let grant = AgentGrant {
        id: "agent-1".into(),
        name: "Scoped".into(),
        account_ids: vec!["a".into()],
        tools: vec![AgentTool::ListAccounts, AgentTool::ReadEmail],
        token: "agent-token".into(),
        created_at: 1,
    };
    fixture.store.save_agent_grant(&grant).unwrap();
    let endpoint = fixture.server.endpoint();
    let tools = rpc(
        &endpoint,
        Some("agent-token"),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .await
    .json::<Value>()
    .await
    .unwrap();
    let names: Vec<_> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(
        names.len() > 2,
        "tools/list is capability inventory, not authorization"
    );
    let denied_tool = rpc(
        &endpoint,
        Some("agent-token"),
        call("archive_email", json!({"emailId":"a:1:1"})),
    )
    .await
    .json::<Value>()
    .await
    .unwrap();
    assert_eq!(denied_tool["result"]["isError"], true);
    fixture.store.save_mail(&mail("b")).unwrap();
    let denied_account = rpc(
        &endpoint,
        Some("agent-token"),
        call("read_email", json!({"emailId":"b:1:1"})),
    )
    .await
    .json::<Value>()
    .await
    .unwrap();
    assert_eq!(denied_account["result"]["isError"], true);
    let allowed = rpc(
        &endpoint,
        Some("agent-token"),
        call("read_email", json!({"emailId":"a:1:1"})),
    )
    .await
    .json::<Value>()
    .await
    .unwrap();
    assert!(!allowed["result"]["isError"].as_bool().unwrap_or(false));
    let mut archive_grant = grant.clone();
    archive_grant.tools.push(AgentTool::ArchiveEmail);
    fixture.store.save_agent_grant(&archive_grant).unwrap();
    let proposal = rpc(
        &endpoint,
        Some("agent-token"),
        call("archive_email", json!({"emailId":"a:1:1"})),
    )
    .await
    .json::<Value>()
    .await
    .unwrap();
    assert!(
        !proposal["result"]["isError"].as_bool().unwrap_or(false),
        "{proposal}"
    );
    assert!(
        !fixture.store.get_mail("a:1:1").unwrap().unwrap().archived,
        "proposal must not mutate mail before approval"
    );
    assert!(fixture.transport.calls().is_empty());
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn inbox_views_categories_and_search_follow_typescript_semantics() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-views",
            "view-token",
            vec![AgentTool::ListEmails, AgentTool::SearchEmails],
        ))
        .unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    let mut sent = mail("a");
    sent.id = "a:sent".into();
    sent.date = 60;
    sent.direction = Some(MailDirection::Sent);
    let mut handled = mail("a");
    handled.id = "a:handled".into();
    handled.date = 50;
    handled.handled = Some(MailHandled {
        at: 1,
        by: MailHandledBy::You,
        agent_id: None,
        agent_name: None,
        reason: None,
    });
    let mut archived = mail("a");
    archived.id = "a:archive".into();
    archived.date = 40;
    archived.archived = true;
    let mut snoozed = mail("a");
    snoozed.id = "a:snoozed".into();
    snoozed.date = 30;
    snoozed.snoozed_until = Some(now + 60_000);
    let mut expired = mail("a");
    expired.id = "a:expired".into();
    expired.date = 20;
    expired.unread = true;
    expired.pinned = Some(true);
    expired.snoozed_until = Some(now - 1);
    for item in [sent, handled, archived, snoozed, expired] {
        fixture.store.save_mail(&item).unwrap();
    }

    let endpoint = fixture.server.endpoint();
    let response = tool(
        &endpoint,
        "view-token",
        "list_emails",
        json!({"view":"inbox","limit":10}),
    )
    .await;
    assert!(
        !response["result"]["isError"].as_bool().unwrap_or(false),
        "{response}"
    );
    let decoded = decode_tool(&response);
    let ids: Vec<_> = decoded["emails"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["a:expired", "a:1:1"]);
    let first_page = decode_tool(
        &tool(
            &endpoint,
            "view-token",
            "list_emails",
            json!({"view":"inbox","limit":1}),
        )
        .await,
    );
    assert_eq!(first_page["emails"][0]["id"], "a:expired");
    assert_eq!(first_page["nextOffset"], 1);
    let second_page = decode_tool(
        &tool(
            &endpoint,
            "view-token",
            "list_emails",
            json!({"view":"inbox","limit":1,"offset":1}),
        )
        .await,
    );
    assert_eq!(second_page["emails"][0]["id"], "a:1:1");
    assert_eq!(second_page["nextOffset"], Value::Null);
    for (input, expected) in [
        (json!({"view":"inbox","unreadOnly":true}), "a:expired"),
        (json!({"view":"inbox","pinnedOnly":true}), "a:expired"),
    ] {
        let filtered = decode_tool(&tool(&endpoint, "view-token", "list_emails", input).await);
        let ids: Vec<_> = filtered["emails"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec![expected]);
    }

    for (category, expected) in [("archive", "a:archive"), ("snoozed", "a:snoozed")] {
        let response = tool(
            &endpoint,
            "view-token",
            "list_emails",
            json!({"view":"all","category":category}),
        )
        .await;
        let decoded = decode_tool(&response);
        let ids: Vec<_> = decoded["emails"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec![expected]);
    }
    let all = decode_tool(&tool(&endpoint, "view-token", "list_emails", json!({"limit":10})).await);
    assert_eq!(all["emails"].as_array().unwrap().len(), 6);

    let search = decode_tool(
        &tool(
            &endpoint,
            "view-token",
            "search_emails",
            json!({"query":"searchable","view":"inbox","limit":10}),
        )
        .await,
    );
    let ids: Vec<_> = search["emails"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["a:expired", "a:1:1"]);
    let substring_literal = decode_tool(
        &tool(
            &endpoint,
            "view-token",
            "search_emails",
            json!({"query":"subject:searchable"}),
        )
        .await,
    );
    assert_eq!(substring_literal["emails"].as_array().unwrap().len(), 0);

    for input in [
        json!({"view":"bogus"}),
        json!({"limit":101}),
        json!({"query":"x","syntax":"bogus"}),
    ] {
        let tool_name = if input.get("query").is_some() {
            "search_emails"
        } else {
            "list_emails"
        };
        let response = tool(&endpoint, "view-token", tool_name, input).await;
        assert_eq!(response["result"]["isError"], true, "{response}");
    }
    let invalid = tool(
        &endpoint,
        "view-token",
        "search_emails",
        json!({"query":"subject:\"broken","syntax":"app"}),
    )
    .await;
    let error = decode_tool(&invalid);
    assert_eq!(error["code"], "MCP_INVALID_QUERY");
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn handled_marks_are_owned_bounded_reversible_and_refuse_archived_mail() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-handled",
            "handled-token",
            vec![AgentTool::MarkHandled],
        ))
        .unwrap();
    let endpoint = fixture.server.endpoint();
    let marked = tool(
        &endpoint,
        "handled-token",
        "mark_handled",
        json!({"id":"a:1:1","reason":"Synthetic work completed"}),
    )
    .await;
    assert!(
        !marked["result"]["isError"].as_bool().unwrap_or(false),
        "{marked}"
    );
    let decoded = decode_tool(&marked);
    assert_eq!(decoded["email"]["handled"]["by"], "agent");
    assert_eq!(
        decoded["email"]["handled"]["reason"],
        "Synthetic work completed"
    );

    let replaced = tool(
        &endpoint,
        "handled-token",
        "mark_handled",
        json!({"id":"a:1:1","reason":"Own mark updated"}),
    )
    .await;
    assert!(!replaced["result"]["isError"].as_bool().unwrap_or(false));
    let unmarked = tool(
        &endpoint,
        "handled-token",
        "unmark_handled",
        json!({"id":"a:1:1"}),
    )
    .await;
    assert!(
        !unmarked["result"]["isError"].as_bool().unwrap_or(false),
        "{unmarked}"
    );
    assert_eq!(decode_tool(&unmarked)["email"]["handled"], Value::Null);

    let mut user_marked = mail("a");
    user_marked.id = "a:user-mark".into();
    user_marked.handled = Some(MailHandled {
        at: 1,
        by: MailHandledBy::You,
        agent_id: None,
        agent_name: None,
        reason: None,
    });
    let mut other_marked = mail("a");
    other_marked.id = "a:other-mark".into();
    other_marked.handled = Some(MailHandled {
        at: 1,
        by: MailHandledBy::Agent,
        agent_id: Some("other-agent".into()),
        agent_name: Some("Other".into()),
        reason: None,
    });
    let mut archived = mail("a");
    archived.id = "a:archived".into();
    archived.archived = true;
    for item in [user_marked, other_marked, archived] {
        fixture.store.save_mail(&item).unwrap();
    }
    for (id, expected) in [
        ("a:user-mark", "MCP_HANDLED_REFUSED"),
        ("a:other-mark", "MCP_HANDLED_REFUSED"),
        ("a:archived", "MCP_HANDLED_REFUSED"),
    ] {
        let response = tool(
            &endpoint,
            "handled-token",
            "mark_handled",
            json!({"id":id,"reason":"try"}),
        )
        .await;
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert_eq!(decode_tool(&response)["code"], expected);
    }
    for id in ["a:user-mark", "a:other-mark"] {
        let response = tool(
            &endpoint,
            "handled-token",
            "unmark_handled",
            json!({"id":id}),
        )
        .await;
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert_eq!(decode_tool(&response)["code"], "MCP_HANDLED_REFUSED");
    }
    for reason in ["".to_string(), "x".repeat(501)] {
        let response = tool(
            &endpoint,
            "handled-token",
            "mark_handled",
            json!({"id":"a:1:1","reason":reason}),
        )
        .await;
        assert_eq!(response["result"]["isError"], true);
    }
    assert!(fixture.transport.calls().is_empty());
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn inbox_rules_are_scoped_owned_correspondent_safe_and_resort_after_writes() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-rules",
            "rules-token",
            vec![AgentTool::ManageInboxRules],
        ))
        .unwrap();
    fixture
        .store
        .save_rule(&Rule {
            created_at: Some(1),
            excluded_mail_ids: None,
            account_id: Some("a".into()),
            condition: None,
            id: "user-rule".into(),
            sender: "sender@example.com".into(),
            instruction: "Teach rule".into(),
            category: Category::Important,
            relevance: 2,
            tab: Some(InboxTab::Primary),
            agent_id: None,
        })
        .unwrap();
    fixture
        .store
        .save_rule(&Rule {
            created_at: Some(2),
            excluded_mail_ids: None,
            account_id: Some("a".into()),
            condition: None,
            id: "other-rule".into(),
            sender: "other@example.com".into(),
            instruction: "Other assistant".into(),
            category: Category::Other,
            relevance: 1,
            tab: Some(InboxTab::Updates),
            agent_id: Some("other-agent".into()),
        })
        .unwrap();
    let endpoint = fixture.server.endpoint();
    let listed = decode_tool(
        &tool(
            &endpoint,
            "rules-token",
            "list_inbox_rules",
            json!({"accountId":"a"}),
        )
        .await,
    );
    let rules = listed["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 2);
    assert!(rules.iter().any(|rule| rule["createdBy"] == "you"));
    let legacy_listed = tool(
        &endpoint,
        "rules-token",
        "manage_inbox_rules",
        json!({"action":"list","accountId":"a"}),
    )
    .await;
    assert!(
        !legacy_listed["result"]["isError"]
            .as_bool()
            .unwrap_or(false)
    );

    let change_user = tool(
        &endpoint,
        "rules-token",
        "set_inbox_rule",
        json!({"accountId":"a","sender":"sender@example.com","tab":"promotions","reason":"move"}),
    )
    .await;
    assert_eq!(decode_tool(&change_user)["code"], "MCP_RULE_REFUSED");
    let remove_user = tool(
        &endpoint,
        "rules-token",
        "remove_inbox_rule",
        json!({"id":"user-rule"}),
    )
    .await;
    assert_eq!(decode_tool(&remove_user)["code"], "MCP_RULE_REFUSED");
    let remove_other = tool(
        &endpoint,
        "rules-token",
        "remove_inbox_rule",
        json!({"id":"other-rule"}),
    )
    .await;
    assert_eq!(decode_tool(&remove_other)["code"], "MCP_RULE_REFUSED");

    let mut sent = mail("a");
    sent.id = "a:sent-correspondent".into();
    sent.direction = Some(MailDirection::Sent);
    sent.to = "vip@example.com".into();
    fixture.store.save_mail(&sent).unwrap();
    let correspondent = tool(
        &endpoint,
        "rules-token",
        "set_inbox_rule",
        json!({"accountId":"a","sender":"vip@example.com","tab":"promotions","reason":"move"}),
    )
    .await;
    assert_eq!(decode_tool(&correspondent)["code"], "MCP_RULE_REFUSED");

    let mut bot = mail("a");
    bot.id = "a:bot".into();
    bot.address = "bot@example.com".into();
    fixture.store.save_mail(&bot).unwrap();
    let created = tool(
        &endpoint,
        "rules-token",
        "set_inbox_rule",
        json!({"accountId":"a","sender":"bot@example.com","tab":"updates","reason":"automation"}),
    )
    .await;
    assert!(
        !created["result"]["isError"].as_bool().unwrap_or(false),
        "{created}"
    );
    let rule = decode_tool(&created)["rule"].clone();
    assert_eq!(rule["createdBy"], "assistant");
    assert_eq!(rule["tab"], "updates");
    let resort = fixture.store.get_mail("a:bot").unwrap().unwrap();
    assert_eq!(resort.category, Category::Other);
    assert_eq!(resort.relevance, 1);
    let removed = tool(
        &endpoint,
        "rules-token",
        "remove_inbox_rule",
        json!({"id":rule["id"].as_str().unwrap()}),
    )
    .await;
    assert!(
        !removed["result"]["isError"].as_bool().unwrap_or(false),
        "{removed}"
    );
    let restored = fixture.store.get_mail("a:bot").unwrap().unwrap();
    assert_eq!(restored.category, Category::Important);
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn projects_and_commitments_are_account_scoped_and_creation_replays_exactly() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-work",
            "work-token",
            vec![
                AgentTool::ListProjects,
                AgentTool::ListCommitments,
                AgentTool::CreateProject,
                AgentTool::TrackCommitment,
            ],
        ))
        .unwrap();
    fixture.store.save_mail(&mail("b")).unwrap();
    let endpoint = fixture.server.endpoint();
    let project_input = json!({
        "requestId": uuid::Uuid::new_v4().to_string(),
        "accountId": "a",
        "name": "Synthetic project",
        "sourceMailIds": ["a:1:1"],
    });
    let created = tool(
        &endpoint,
        "work-token",
        "create_project",
        project_input.clone(),
    )
    .await;
    assert!(
        !created["result"]["isError"].as_bool().unwrap_or(false),
        "{created}"
    );
    let project = decode_tool(&created);
    assert_eq!(project["accountIds"], json!(["a"]));
    assert_eq!(project["revision"], 1);
    let replay = decode_tool(
        &tool(
            &endpoint,
            "work-token",
            "create_project",
            project_input.clone(),
        )
        .await,
    );
    assert_eq!(replay, project);
    let mut conflict_input = project_input.clone();
    conflict_input["name"] = json!("Changed project");
    let conflict = tool(&endpoint, "work-token", "create_project", conflict_input).await;
    assert_eq!(conflict["result"]["isError"], true);

    let commitment_input = json!({
        "requestId": uuid::Uuid::new_v4().to_string(),
        "accountId": "a",
        "sourceMailId": "a:1:1",
        "text": "Send the synthetic file",
        "reason": "Requested deliverable",
        "status": "needs-work",
        "dueDate": "2028-02-29",
        "followUpAt": 1845896400000i64,
        "evidenceMailIds": [],
        "projectId": project["id"].as_str().unwrap(),
    });
    let tracked = tool(
        &endpoint,
        "work-token",
        "track_commitment",
        commitment_input.clone(),
    )
    .await;
    assert!(
        !tracked["result"]["isError"].as_bool().unwrap_or(false),
        "{tracked}"
    );
    let commitment = decode_tool(&tracked);
    assert_eq!(commitment["status"], "needs-work");
    assert_eq!(commitment["dueDate"], "2028-02-29");
    let replay = decode_tool(
        &tool(
            &endpoint,
            "work-token",
            "track_commitment",
            commitment_input,
        )
        .await,
    );
    assert_eq!(replay, commitment);

    for project_record in [
        Project {
            id: "foreign-project".into(),
            name: "Foreign project label".into(),
            source_mail_ids: vec!["b:1:1".into()],
            account_ids: vec!["b".into()],
            cross_account_confirmed: false,
            revision: 0,
            updated_at: 0,
        },
        Project {
            id: "missing-sources".into(),
            name: "Missing sources".into(),
            source_mail_ids: vec!["missing".into()],
            account_ids: vec!["a".into()],
            cross_account_confirmed: false,
            revision: 0,
            updated_at: 0,
        },
    ] {
        fixture.store.save_project(&project_record, None).unwrap();
    }
    let base_commitment = |id: &str, account_id: &str, source: &str| Commitment {
        id: id.into(),
        account_id: account_id.into(),
        source_mail_id: source.into(),
        text: "Foreign commitment label".into(),
        reason: "synthetic".into(),
        status: CommitmentStatus::NeedsWork,
        due_at: None,
        due_date: None,
        follow_up_at: None,
        evidence_mail_ids: Vec::new(),
        project_id: None,
        revision: 0,
        updated_at: 0,
        history: Vec::new(),
        source_unavailable: None,
    };
    fixture
        .store
        .save_commitment(&base_commitment("foreign-commitment", "b", "b:1:1"), None)
        .unwrap();
    let mut bad_evidence = base_commitment("bad-evidence", "a", "a:1:1");
    bad_evidence.evidence_mail_ids = vec!["b:1:1".into()];
    fixture.store.save_commitment(&bad_evidence, None).unwrap();
    let mut missing_project = base_commitment("missing-project", "a", "a:1:1");
    missing_project.project_id = Some("missing".into());
    fixture
        .store
        .save_commitment(&missing_project, None)
        .unwrap();

    let projects = decode_tool(
        &tool(
            &endpoint,
            "work-token",
            "list_projects",
            json!({"accountId":"a"}),
        )
        .await,
    );
    let project_ids: Vec<_> = projects["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(project_ids, vec![project["id"].as_str().unwrap()]);
    let commitments = decode_tool(
        &tool(
            &endpoint,
            "work-token",
            "list_commitments",
            json!({"accountId":"a"}),
        )
        .await,
    );
    let commitment_ids: Vec<_> = commitments["commitments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(commitment_ids, vec![commitment["id"].as_str().unwrap()]);
    let denied = tool(
        &endpoint,
        "work-token",
        "list_projects",
        json!({"accountId":"b"}),
    )
    .await;
    assert_eq!(decode_tool(&denied)["code"], "MCP_PERMISSION_REQUIRED");
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn redaction_reply_recipients_and_mark_read_match_review_contracts() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-read",
            "read-token",
            vec![
                AgentTool::ListAccounts,
                AgentTool::ListEmails,
                AgentTool::ReadEmail,
                AgentTool::GetThread,
                AgentTool::ReplyToEmail,
                AgentTool::MarkRead,
            ],
        ))
        .unwrap();
    let mut original = mail("a");
    original.sender = "Alice".into();
    original.address = "alice@example.com".into();
    original.to = "\"Me\" <a@example.com>, Bob <bob@example.com>".into();
    original.cc = Some("Carol <carol@example.com>".into());
    original.reply_to = Some("reply@example.com".into());
    original.subject = "Dave Participant asked Alice".into();
    original.date = 100;
    original.unread = true;
    original.message_id = Some("<message@example.com>".into());
    original.thread_id = Some("thread".into());
    original.references = Some(vec!["<missing-parent@example.com>".into()]);
    fixture.store.save_mail(&original).unwrap();
    let mut reply = original.clone();
    reply.id = "a:thread-reply".into();
    reply.remote_id = "reply".into();
    reply.sender = "Dave Participant".into();
    reply.address = "dave@example.com".into();
    reply.date = 1;
    reply.in_reply_to = original.message_id.clone();
    reply.references = original.message_id.clone().map(|id| vec![id]);
    fixture.store.save_mail(&reply).unwrap();

    let endpoint = fixture.server.endpoint();
    let accounts = decode_tool(
        &tool(
            &endpoint,
            "read-token",
            "list_accounts",
            json!({"redact":true}),
        )
        .await,
    );
    assert_eq!(accounts[0]["email"], "••••••••");
    let page = decode_tool(
        &tool(
            &endpoint,
            "read-token",
            "list_emails",
            json!({"accountId":"a","limit":1,"redact":true}),
        )
        .await,
    );
    let subject = page["emails"][0]["subject"].as_str().unwrap();
    assert!(!subject.contains("Dave Participant"), "{subject}");
    assert!(subject.contains("••••••••"), "{subject}");

    let read = decode_tool(
        &tool(
            &endpoint,
            "read-token",
            "read_email",
            json!({"id":"a:1:1","redact":true}),
        )
        .await,
    );
    assert_eq!(read["messageId"], "<••••••••>");
    assert_eq!(read["references"], json!(["<••••••••>"]));
    assert!(read.get("rawHeaders").is_none());
    let raw_read =
        decode_tool(&tool(&endpoint, "read-token", "read_email", json!({"id":"a:1:1"})).await);
    assert!(raw_read.get("rawHeaders").is_none());
    let thread = decode_tool(
        &tool(
            &endpoint,
            "read-token",
            "get_thread",
            json!({"id":"a:1:1","redact":true}),
        )
        .await,
    );
    assert!(
        thread["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap == "Referenced message unavailable: <••••••••>"),
        "{thread}"
    );

    let mark = decode_tool(
        &tool(
            &endpoint,
            "read-token",
            "read_email",
            json!({"id":"a:1:1","markRead":true,"redact":true}),
        )
        .await,
    );
    assert_eq!(mark["action"], "read");
    assert_eq!(mark["status"], "pending");
    assert!(fixture.store.get_mail("a:1:1").unwrap().unwrap().unread);

    let mut sent = original.clone();
    sent.id = "a:sent".into();
    sent.remote_id = "sent".into();
    sent.direction = Some(MailDirection::Sent);
    sent.address = "a@example.com".into();
    sent.to = "Bob <bob@example.com>, Other <other@example.com>".into();
    sent.cc = Some("Carol <carol@example.com>, Me <a@example.com>".into());
    fixture.store.save_mail(&sent).unwrap();
    let proposal = decode_tool(
        &tool(
            &endpoint,
            "read-token",
            "reply_to_email",
            json!({"id":"a:sent","body":"Follow up","replyAll":true}),
        )
        .await,
    );
    assert_eq!(proposal["payload"]["to"], json!(["bob@example.com"]));
    assert_eq!(
        proposal["payload"]["cc"],
        json!(["other@example.com", "carol@example.com"])
    );
    assert!(fixture.transport.calls().is_empty());
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn proposal_approval_requires_exact_digest_and_current_conversation() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-approval",
            "approval-token",
            vec![AgentTool::ReplyToEmail],
        ))
        .unwrap();
    let endpoint = fixture.server.endpoint();
    let response = tool(
        &endpoint,
        "approval-token",
        "reply_to_email",
        json!({"id":"a:1:1","body":"Synthetic reply"}),
    )
    .await;
    assert!(
        !response["result"]["isError"].as_bool().unwrap_or(false),
        "{response}"
    );
    let proposal = decode_tool(&response);
    let id = proposal["id"].as_str().unwrap();
    let digest = proposal["digest"].as_str().unwrap();

    let wrong = emc2_mail::agent::approve_agent_proposal(
        &fixture.store,
        &fixture.service,
        id,
        "wrong-digest",
    )
    .await
    .unwrap_err();
    assert!(
        matches!(wrong, emc2_mail::MailError::Conflict(_)),
        "{wrong}"
    );
    assert_eq!(
        fixture
            .store
            .list_agent_proposals()
            .unwrap()
            .iter()
            .find(|item| item.id == id)
            .unwrap()
            .status,
        emc2_core::AgentProposalStatus::Pending
    );

    let mut changed = fixture.store.get_mail("a:1:1").unwrap().unwrap();
    changed.body.push_str("changed after approval");
    fixture.store.save_mail(&changed).unwrap();
    let stale =
        emc2_mail::agent::approve_agent_proposal(&fixture.store, &fixture.service, id, digest)
            .await
            .unwrap_err();
    assert!(
        matches!(stale, emc2_mail::MailError::Conflict(_)),
        "{stale}"
    );
    assert!(fixture.store.list_drafts("a").unwrap().is_empty());
    assert!(fixture.transport.calls().is_empty());
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn propose_draft_preserves_review_shape_and_rejects_non_plain_or_unknown_content() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-draft",
            "draft-token",
            vec![AgentTool::ProposeDraft],
        ))
        .unwrap();
    let endpoint = fixture.server.endpoint();
    let proposed = tool(
        &endpoint,
        "draft-token",
        "propose_draft",
        json!({
            "accountId":"a",
            "sourceMailId":"a:1:1",
            "content":{
                "to":["one@example.test","two@example.test"],
                "bcc":["hidden@example.test"],
                "subject":"Synthetic draft",
                "body":"Review first"
            }
        }),
    )
    .await;
    assert!(
        !proposed["result"]["isError"].as_bool().unwrap_or(false),
        "{proposed}"
    );
    let decoded = decode_tool(&proposed);
    assert_eq!(decoded["action"], "draft");
    assert_eq!(decoded["status"], "pending");
    assert_eq!(
        decoded["payload"]["to"],
        json!(["one@example.test", "two@example.test"])
    );
    assert_eq!(decoded["payload"]["bcc"], json!(["hidden@example.test"]));
    assert!(fixture.store.list_drafts("a").unwrap().is_empty());
    assert!(fixture.transport.calls().is_empty());
    for content in [
        json!({"to":["one@example.test"],"subject":"x","body":"x","html":"<b>x</b>"}),
        json!({"to":["one@example.test"],"subject":"x","body":"x","unexpected":true}),
    ] {
        let rejected = tool(
            &endpoint,
            "draft-token",
            "propose_draft",
            json!({"accountId":"a","content":content}),
        )
        .await;
        assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    }
    assert!(fixture.store.list_drafts("a").unwrap().is_empty());
    assert!(fixture.transport.calls().is_empty());
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn propose_draft_uses_utf16_joined_recipient_limit() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-utf16-recipients",
            "utf16-recipient-token",
            vec![AgentTool::ProposeDraft],
        ))
        .unwrap();
    let endpoint = fixture.server.endpoint();
    let accepted = tool(
        &endpoint,
        "utf16-recipient-token",
        "propose_draft",
        json!({
            "accountId":"a",
            "content":{
                "to":["é".repeat(5000),"é".repeat(4999)],
                "subject":"Synthetic",
                "body":"Review"
            }
        }),
    )
    .await;
    assert!(
        !accepted["result"]["isError"].as_bool().unwrap_or(false),
        "{accepted}"
    );
    let proposal = decode_tool(&accepted);
    let completed = emc2_mail::agent::approve_agent_proposal(
        &fixture.store,
        &fixture.service,
        proposal["id"].as_str().unwrap(),
        proposal["digest"].as_str().unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(completed.status, AgentProposalStatus::Succeeded);
    assert_eq!(fixture.store.list_drafts("a").unwrap().len(), 1);

    let rejected = tool(
        &endpoint,
        "utf16-recipient-token",
        "propose_draft",
        json!({
            "accountId":"a",
            "content":{
                "to":["é".repeat(5000),"é".repeat(5000)],
                "subject":"Synthetic",
                "body":"Review"
            }
        }),
    )
    .await;
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    assert_eq!(fixture.store.list_agent_proposals().unwrap().len(), 1);
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn propose_draft_enforces_attachment_contract_before_and_at_approval() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-draft-attachments",
            "draft-attachment-token",
            vec![AgentTool::ProposeDraft],
        ))
        .unwrap();
    let stored_a = fixture
        .store
        .store_upload_bytes(
            "a",
            "stored.txt",
            "text/plain",
            vec![b"stored bytes".to_vec()],
            1024,
        )
        .unwrap();
    let stored_b = fixture
        .store
        .store_upload_bytes(
            "b",
            "other.txt",
            "text/plain",
            vec![b"other account".to_vec()],
            1024,
        )
        .unwrap();
    let endpoint = fixture.server.endpoint();
    let base = || json!({"to":["one@example.test"],"subject":"Synthetic","body":"Review"});

    let mut valid_inline = base();
    valid_inline["attachments"] =
        json!([{"filename":"inline.txt","contentType":"text/plain","content":"eA=="}]);
    let inline = tool(
        &endpoint,
        "draft-attachment-token",
        "propose_draft",
        json!({"accountId":"a","content":valid_inline}),
    )
    .await;
    assert!(
        !inline["result"]["isError"].as_bool().unwrap_or(false),
        "{inline}"
    );

    let DraftAttachment::Stored {
        filename,
        content_type,
        id,
        size,
    } = stored_a.clone()
    else {
        panic!("stored upload")
    };
    let mut valid_stored = base();
    valid_stored["attachments"] = json!([{"filename":filename.clone(),"contentType":content_type.clone(),"id":id.clone(),"size":size}]);
    let stored = tool(
        &endpoint,
        "draft-attachment-token",
        "propose_draft",
        json!({"accountId":"a","content":valid_stored}),
    )
    .await;
    assert!(
        !stored["result"]["isError"].as_bool().unwrap_or(false),
        "{stored}"
    );
    assert_eq!(fixture.store.list_agent_proposals().unwrap().len(), 2);

    let DraftAttachment::Stored {
        filename: b_filename,
        content_type: b_type,
        id: b_id,
        size: b_size,
    } = stored_b
    else {
        panic!("stored upload")
    };
    let oversized_inline = "AAAA".repeat(174_764);
    let mut invalid_inputs = vec![
        json!([{"filename":"x.txt","contentType":"text/plain","content":"eA==","id":"123e4567-e89b-42d3-a456-426614174000"}]),
        json!([{"filename":"x.txt","contentType":"text/plain","content":"eA==","size":1}]),
        json!([{"filename":"../x.txt","contentType":"text/plain","content":"eA=="}]),
        json!([{"filename":"x.txt","contentType":"not a type","content":"eA=="}]),
        json!([{"filename":"x.txt","contentType":"text/plain","content":"YR=="}]),
        json!([{"filename":"x.txt","contentType":"text/plain","content":" YQ=="}]),
        json!([{"filename":"x.txt","contentType":"text/plain","content":oversized_inline}]),
        json!(
            (0..21)
                .map(|_| json!({"filename":"x.txt","contentType":"text/plain","content":""}))
                .collect::<Vec<_>>()
        ),
        json!([{"filename":b_filename,"contentType":b_type,"id":b_id,"size":b_size}]),
        json!([{"filename":filename,"contentType":content_type,"id":id.clone(),"size":size+1}]),
    ];
    invalid_inputs
        .push(json!([{"filename":"x.txt","contentType":"text/plain","id":"not-a-uuid","size":1}]));
    for attachments in invalid_inputs {
        let mut content = base();
        content["attachments"] = attachments;
        let rejected = tool(
            &endpoint,
            "draft-attachment-token",
            "propose_draft",
            json!({"accountId":"a","content":content}),
        )
        .await;
        assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    }
    assert_eq!(fixture.store.list_agent_proposals().unwrap().len(), 2);

    let proposal = decode_tool(&stored);
    fixture.store.erase_upload(&id).unwrap();
    let completed = emc2_mail::agent::approve_agent_proposal(
        &fixture.store,
        &fixture.service,
        proposal["id"].as_str().unwrap(),
        proposal["digest"].as_str().unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(completed.status, AgentProposalStatus::Failed);
    assert!(fixture.store.list_drafts("a").unwrap().is_empty());
    assert!(fixture.transport.calls().is_empty());
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn reply_to_email_enforces_plain_send_schema_before_proposal() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-plain-reply",
            "plain-reply-token",
            vec![AgentTool::ReplyToEmail],
        ))
        .unwrap();
    let endpoint = fixture.server.endpoint();
    let proposal_count = || fixture.store.list_agent_proposals().unwrap().len();

    let mut formatted_reply_to = mail("a");
    formatted_reply_to.id = "a:formatted-reply-to".into();
    formatted_reply_to.reply_to = Some("Reply Name <reply@example.com>".into());
    fixture.store.save_mail(&formatted_reply_to).unwrap();
    let rejected_address = tool(
        &endpoint,
        "plain-reply-token",
        "reply_to_email",
        json!({"id":"a:formatted-reply-to","body":"reply"}),
    )
    .await;
    assert_eq!(rejected_address["result"]["isError"], true);
    assert_eq!(proposal_count(), 0);

    let mut controlled = mail("a");
    controlled.id = "a:controlled".into();
    controlled.subject = "bad\r\nsubject".into();
    fixture.store.save_mail(&controlled).unwrap();
    let rejected_subject = tool(
        &endpoint,
        "plain-reply-token",
        "reply_to_email",
        json!({"id":"a:controlled","body":"reply"}),
    )
    .await;
    assert_eq!(rejected_subject["result"]["isError"], true);
    assert_eq!(proposal_count(), 0);

    let mut header_id = mail("a");
    header_id.id = "a:header-id".into();
    header_id.message_id = Some("<bad\nid@example.com>".into());
    fixture.store.save_mail(&header_id).unwrap();
    let rejected_header = tool(
        &endpoint,
        "plain-reply-token",
        "reply_to_email",
        json!({"id":"a:header-id","body":"reply"}),
    )
    .await;
    assert_eq!(rejected_header["result"]["isError"], true);
    assert_eq!(proposal_count(), 0);

    let body = format!("{}😀", "x".repeat(999_999));
    let rejected_utf16 = tool(
        &endpoint,
        "plain-reply-token",
        "reply_to_email",
        json!({"id":"a:1:1","body":body}),
    )
    .await;
    assert_eq!(rejected_utf16["result"]["isError"], true);
    assert_eq!(proposal_count(), 0);
    let rejected_cc = tool(
        &endpoint,
        "plain-reply-token",
        "reply_to_email",
        json!({"id":"a:1:1","body":"reply","cc":["plain@example"]}),
    )
    .await;
    assert_eq!(rejected_cc["result"]["isError"], true);
    assert_eq!(proposal_count(), 0);
    let rejected_serialized_size = tool(
        &endpoint,
        "plain-reply-token",
        "reply_to_email",
        json!({"id":"a:1:1","body":"é".repeat(1_000_000)}),
    )
    .await;
    assert_eq!(rejected_serialized_size["result"]["isError"], true);
    assert_eq!(proposal_count(), 0);

    let accepted = tool(
        &endpoint,
        "plain-reply-token",
        "reply_to_email",
        json!({"id":"a:1:1","body":"reply","cc":["first.last+tag@example.com"]}),
    )
    .await;
    assert!(
        !accepted["result"]["isError"].as_bool().unwrap_or(false),
        "{accepted}"
    );
    assert_eq!(proposal_count(), 1);
    fixture.server.shutdown().await;
}

#[tokio::test]
async fn read_email_mark_read_permission_names_mark_read() {
    let fixture = make_fixture(true, false).await;
    fixture
        .store
        .save_agent_grant(&grant(
            "agent-read-only",
            "read-only-token",
            vec![AgentTool::ReadEmail],
        ))
        .unwrap();
    let response = tool(
        &fixture.server.endpoint(),
        "read-only-token",
        "read_email",
        json!({"id":"a:1:1","markRead":true}),
    )
    .await;
    assert_eq!(response["result"]["isError"], true);
    let decoded = decode_tool(&response);
    assert_eq!(decoded["code"], "MCP_PERMISSION_REQUIRED");
    assert!(
        decoded["error"]
            .as_str()
            .unwrap()
            .contains("does not allow mark_read"),
        "{decoded}"
    );

    let conflicting = tool(
        &fixture.server.endpoint(),
        "read-only-token",
        "read_email",
        json!({"id":"a:1:1","mark_read":true,"markRead":false}),
    )
    .await;
    assert_eq!(conflicting["result"]["isError"], true);
    let decoded = decode_tool(&conflicting);
    assert!(
        decoded["error"]
            .as_str()
            .unwrap()
            .contains("does not allow mark_read"),
        "{decoded}"
    );

    let snake_false = tool(
        &fixture.server.endpoint(),
        "read-only-token",
        "read_email",
        json!({"id":"a:1:1","mark_read":false,"markRead":true}),
    )
    .await;
    assert!(
        !snake_false["result"]["isError"].as_bool().unwrap_or(false),
        "{snake_false}"
    );
    assert!(fixture.store.list_agent_proposals().unwrap().is_empty());
    fixture.server.shutdown().await;
}
