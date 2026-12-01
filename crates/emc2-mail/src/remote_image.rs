use std::net::ToSocketAddrs;
use std::time::Duration;

use emc2_core::{embedded_image_type, image_source, public_unsubscribe_address};
use futures_util::StreamExt;

use crate::error::{MailError, MailResult};

/// Maximum encoded bytes admitted for one remote image. This matches the
/// Electron service and is separate from Rune's decoded-pixel limits.
pub const REMOTE_IMAGE_BYTES: usize = 5 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteImage {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

/// Fetch one HTTPS image after validating the URL and every DNS answer. The
/// resolved public addresses are pinned into reqwest, redirects are disabled,
/// and the encoded body is capped while streaming. This intentionally mirrors
/// the Electron reader's fallback service rather than letting the UI fetch an
/// arbitrary sender-controlled URL.
pub async fn fetch_remote_image(source: &str) -> MailResult<RemoteImage> {
    let without_fragment = source.split('#').next().unwrap_or(source);
    let canonical = image_source(without_fragment).ok_or_else(|| {
        MailError::InvalidInput("only public HTTPS image URLs can be loaded".into())
    })?;
    let url = url::Url::parse(&canonical)
        .map_err(|_| MailError::InvalidInput("remote image URL is invalid".into()))?;
    let host = url
        .host_str()
        .ok_or_else(|| MailError::InvalidInput("remote image URL has no host".into()))?
        .to_string();
    let resolve_host = host.clone();
    let addrs = tokio::task::spawn_blocking(move || {
        (resolve_host.as_str(), 443)
            .to_socket_addrs()
            .map(|addrs| addrs.collect::<Vec<_>>())
    })
    .await
    .map_err(MailError::transport)??;
    if addrs.is_empty()
        || !addrs
            .iter()
            .all(|addr| public_unsubscribe_address(&addr.ip().to_string()))
    {
        return Err(MailError::InvalidInput(
            "remote image host does not resolve only to public addresses".into(),
        ));
    }

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .resolve_to_addrs(&host, &addrs)
        .user_agent("Mozilla/5.0")
        .build()
        .map_err(MailError::transport)?;
    let response = client
        .get(url)
        .header(
            "Accept",
            "image/avif,image/webp,image/png,image/jpeg,image/gif,image/*;q=0.8",
        )
        .send()
        .await
        .map_err(MailError::transport)?;
    if !response.status().is_success() {
        return Err(MailError::transport(format!(
            "remote image returned HTTP {}",
            response.status()
        )));
    }
    if response.headers().contains_key("content-encoding") {
        return Err(MailError::InvalidInput(
            "remote image uses an unsupported content encoding".into(),
        ));
    }
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !embedded_image_type(&content_type) {
        return Err(MailError::InvalidInput(
            "remote image response is not a supported image".into(),
        ));
    }
    if response
        .content_length()
        .is_some_and(|length| length > REMOTE_IMAGE_BYTES as u64)
    {
        return Err(MailError::InvalidInput(
            "remote image exceeds the encoded size limit".into(),
        ));
    }

    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(MailError::transport)?;
        if bytes.len() + chunk.len() > REMOTE_IMAGE_BYTES {
            return Err(MailError::InvalidInput(
                "remote image exceeds the encoded size limit".into(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        return Err(MailError::InvalidInput(
            "remote image response was empty".into(),
        ));
    }
    Ok(RemoteImage {
        content_type,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_private_and_non_https_sources_before_network() {
        for source in [
            "http://example.com/image.png",
            "https://localhost/image.png",
            "https://127.0.0.1/image.png",
            "https://user@example.com/image.png",
            "cid:embedded",
        ] {
            assert!(fetch_remote_image(source).await.is_err(), "{source}");
        }
    }
}
