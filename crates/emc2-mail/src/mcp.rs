use std::sync::Arc;

use axum::{Router, routing::any};
use emc2_store::MailStore;

use crate::actions::MailService;

mod state;

pub struct McpServerHandle {
    endpoint: String,
    shutdown: tokio::sync::oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl McpServerHandle {
    pub fn endpoint(&self) -> String {
        self.endpoint.clone()
    }

    pub async fn shutdown(self) {
        let _ = self.shutdown.send(());
        let _ = self.task.await;
    }
}

/// Start the loopback-only MCP server. Port zero requests an ephemeral local port.
/// The socket is never bound to a non-loopback interface.
pub async fn start_mcp_server(
    store: MailStore,
    service: Arc<MailService>,
    port: u16,
) -> crate::error::MailResult<McpServerHandle> {
    start_mcp_server_shared(Arc::new(store), service, port).await
}

pub async fn start_mcp_server_shared(
    store: Arc<MailStore>,
    service: Arc<MailService>,
    port: u16,
) -> crate::error::MailResult<McpServerHandle> {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await?;
    let endpoint = format!("http://{}", listener.local_addr()?);
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let app = Router::new()
        .route("/mcp", any(state::handle_mcp))
        .with_state(state::McpState { store, service });
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            })
            .await;
    });
    Ok(McpServerHandle {
        endpoint,
        shutdown: tx,
        task,
    })
}
