use std::net::ToSocketAddrs;
use std::time::Duration;

use emc2_core::{public_unsubscribe_address, unsubscribe_url};

use crate::error::{MailError, MailResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnsubscribeOutcome {
    Confirmed,
    Unconfirmed(String),
    Rejected(String),
}

/// Execute a user-reviewed RFC 8058 one-click unsubscribe exactly once.
/// Every DNS answer must be public, redirects are disabled and uncertain
/// outcomes are surfaced without automatic retry.
pub async fn execute_one_click_unsubscribe(url: &str) -> MailResult<UnsubscribeOutcome> {
    let parsed = unsubscribe_url(url).ok_or_else(|| {
        MailError::InvalidInput("unsubscribe URL is not a reviewed public HTTPS URL".into())
    })?;
    let host = parsed
        .host_str()
        .ok_or_else(|| MailError::InvalidInput("unsubscribe URL has no host".into()))?;
    let port = parsed.port().unwrap_or(443);
    let addrs: Vec<_> = (host, port).to_socket_addrs()?.collect();
    if addrs.is_empty()
        || !addrs
            .iter()
            .all(|addr| public_unsubscribe_address(&addr.ip().to_string()))
    {
        return Err(MailError::InvalidInput(
            "unsubscribe host does not resolve only to public addresses".into(),
        ));
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(7))
        .resolve_to_addrs(host, &addrs)
        .build()
        .map_err(MailError::transport)?;
    let response = client
        .post(parsed)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body("List-Unsubscribe=One-Click")
        .send()
        .await;
    match response {
        Ok(response) if response.status().is_success() => Ok(UnsubscribeOutcome::Confirmed),
        Ok(response) if response.status().is_redirection() => Ok(UnsubscribeOutcome::Rejected(
            "unsubscribe endpoint attempted a redirect".into(),
        )),
        Ok(response) => Ok(UnsubscribeOutcome::Unconfirmed(format!(
            "HTTP {}",
            response.status()
        ))),
        Err(error) => Ok(UnsubscribeOutcome::Unconfirmed(error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_non_public_or_invalid_destinations_before_network() {
        for url in [
            "http://example.com/unsubscribe",
            "https://localhost/unsubscribe",
            "https://127.0.0.1/unsubscribe",
            "not a url",
        ] {
            assert!(execute_one_click_unsubscribe(url).await.is_err(), "{url}");
        }
    }
}
