use std::net::IpAddr;
use std::time::Duration;

use emc2_core::{public_unsubscribe_address, unsubscribe_url};
use futures_util::StreamExt;
use hickory_resolver::TokioResolver;
use hickory_resolver::lookup::Lookup;
use hickory_resolver::net::{DnsError, NetError};
use hickory_resolver::proto::op::ResponseCode;
use hickory_resolver::proto::rr::RData;

use crate::error::{MailError, MailResult};
use crate::logos::registrable_domain;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_BYTES: usize = 128 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BimiOutcome {
    Missing,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BimiResult {
    Found(Vec<u8>),
    Missing,
    Failed,
}

pub fn parse_bimi_record(txt: &str) -> Option<url::Url> {
    let mut parts = txt.split(';');
    let first = parts.next()?;
    let (name, value) = first.split_once('=')?;
    if !name.trim().eq_ignore_ascii_case("v") || !value.trim().eq_ignore_ascii_case("bimi1") {
        return None;
    }
    for part in parts {
        let Some((tag, location)) = part.split_once('=') else {
            continue;
        };
        if tag.trim().eq_ignore_ascii_case("l") {
            let location = location.trim();
            if location.is_empty() {
                return None;
            }
            return unsubscribe_url(location);
        }
    }
    None
}

fn no_records(error: &NetError) -> bool {
    matches!(
        error,
        NetError::Dns(DnsError::NoRecordsFound(no_records))
            if matches!(no_records.response_code, ResponseCode::NoError | ResponseCode::NXDomain)
    )
}

enum TxtRecords {
    Records(Vec<String>),
    NoRecord,
    Failed,
}

async fn txt_records(resolver: &TokioResolver, name: String) -> TxtRecords {
    match resolver.txt_lookup(name).await {
        Ok(lookup) => TxtRecords::Records(txt_strings(&lookup)),
        Err(error) if no_records(&error) => TxtRecords::NoRecord,
        Err(_) => TxtRecords::Failed,
    }
}

fn txt_strings(lookup: &Lookup) -> Vec<String> {
    lookup
        .answers()
        .iter()
        .filter_map(|record| match &record.data {
            RData::TXT(txt) => Some(
                txt.txt_data
                    .iter()
                    .map(|part| String::from_utf8_lossy(part).into_owned())
                    .collect::<String>(),
            ),
            _ => None,
        })
        .collect()
}

enum AddressRecords {
    Records(Vec<std::net::SocketAddr>),
    NoRecord,
    Failed,
}

async fn address_records(resolver: &TokioResolver, host: &str) -> AddressRecords {
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        return AddressRecords::Records(vec![std::net::SocketAddr::new(ip, 443)]);
    }
    match resolver.lookup_ip(host).await {
        Ok(lookup) => AddressRecords::Records(
            lookup
                .iter()
                .map(|ip| std::net::SocketAddr::new(ip, 443))
                .collect(),
        ),
        Err(error) if no_records(&error) => AddressRecords::NoRecord,
        Err(_) => AddressRecords::Failed,
    }
}

fn valid_svg(bytes: &[u8]) -> bool {
    let prefix = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]);
    let start = prefix.trim_start();
    let lower = start.to_ascii_lowercase();
    lower.starts_with("<?xml") || lower.starts_with("<svg") || lower.starts_with("<!doctype svg")
}

async fn fetch_bimi_svg(
    url: url::Url,
    addresses: &[std::net::SocketAddr],
) -> MailResult<Option<Vec<u8>>> {
    if addresses.is_empty()
        || !addresses
            .iter()
            .all(|address| public_unsubscribe_address(&address.ip().to_string()))
    {
        return Ok(None);
    }
    let host = url
        .host_str()
        .ok_or_else(|| MailError::InvalidInput("BIMI logo URL has no host".into()))?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(REQUEST_TIMEOUT)
        .resolve_to_addrs(host, addresses)
        .user_agent("Mozilla/5.0")
        .build()
        .map_err(MailError::transport)?;
    let response = client
        .get(url)
        .header("Accept", "image/svg+xml")
        .send()
        .await
        .map_err(MailError::transport)?;
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if response.status() != reqwest::StatusCode::OK
        || content_type != "image/svg+xml"
        || response.headers().contains_key("content-encoding")
    {
        return Ok(None);
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BYTES as u64)
    {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(MailError::transport)?;
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Ok(None);
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() || !valid_svg(&bytes) {
        return Ok(None);
    }
    Ok(Some(bytes))
}

async fn lookup_bimi(domain: &str) -> BimiResult {
    let Ok(resolver) = TokioResolver::builder_tokio().and_then(|builder| builder.build()) else {
        return BimiResult::Failed;
    };
    let mut candidates = vec![domain.to_string()];
    let registrable = registrable_domain(domain);
    if registrable != domain {
        candidates.push(registrable);
    }
    let mut failed = false;
    for candidate in candidates {
        let records = match txt_records(&resolver, format!("default._bimi.{candidate}")).await {
            TxtRecords::Records(records) => records,
            TxtRecords::NoRecord => continue,
            TxtRecords::Failed => {
                failed = true;
                continue;
            }
        };
        for record in records {
            let Some(url) = parse_bimi_record(&record) else {
                continue;
            };
            let host = url.host_str().unwrap_or_default();
            let addresses = match address_records(&resolver, host).await {
                AddressRecords::Records(addresses) => addresses,
                AddressRecords::NoRecord => return BimiResult::Missing,
                AddressRecords::Failed => return BimiResult::Failed,
            };
            return match fetch_bimi_svg(url, &addresses).await {
                Ok(Some(bytes)) => BimiResult::Found(bytes),
                Ok(None) => BimiResult::Missing,
                Err(_) => BimiResult::Failed,
            };
        }
    }
    if failed {
        BimiResult::Failed
    } else {
        BimiResult::Missing
    }
}

/// Resolve the sender-published BIMI SVG for a domain. The certificate field
/// is intentionally not validated, matching the Electron service: BIMI ranks
/// below the curated registry and above the favicon fallback, with DNS and
/// logo fetches bounded by one eight-second deadline.
pub async fn bimi_logo(domain: &str) -> BimiResult {
    tokio::time::timeout(REQUEST_TIMEOUT, lookup_bimi(domain))
        .await
        .unwrap_or(BimiResult::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_case_insensitive_bimi_location() {
        assert_eq!(
            parse_bimi_record("v=BIMI1; l=https://brand-mail.com/logo.svg")
                .as_ref()
                .map(url::Url::as_str),
            Some("https://brand-mail.com/logo.svg")
        );
        assert_eq!(
            parse_bimi_record("V=bimi1 ; a=; L=https://cdn.brand-mail.com/logo.svg")
                .as_ref()
                .map(url::Url::as_str),
            Some("https://cdn.brand-mail.com/logo.svg")
        );
    }

    #[test]
    fn rejects_declined_invalid_insecure_and_private_locations() {
        for record in [
            "v=BIMI1; l=",
            "v=BIMI1",
            "l=https://brand-mail.com/logo.svg; v=BIMI1",
            "v=BIMI1; l=http://brand-mail.com/logo.svg",
            "v=BIMI1; l=https://127.0.0.1/logo.svg",
            "v=BIMI1; l=https://user@brand-mail.com/logo.svg",
        ] {
            assert_eq!(parse_bimi_record(record), None, "{record}");
        }
    }
}
