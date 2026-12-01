use std::sync::Arc;

use emc2_core::{
    Account, AccountCredentials, AgentGrant, AgentTool, Mail, McpSettings, Provider, StoredAccount,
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
    let server = emc2_mail::start_mcp_server_shared(store.clone(), service, 0)
        .await
        .unwrap();
    assert!(server.endpoint().starts_with("http://127.0.0.1:"));
    Fixture {
        store,
        transport,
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
        "manage_inbox_rules",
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
            .contains("\"accounts\":0")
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
