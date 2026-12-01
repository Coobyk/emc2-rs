use std::time::Duration;

use emc2_core::{
    JevSortDecision, Mail, Rule, SortingUnavailable, parse_jev_decision, sort_mail_local,
};

/// Small typed-answer client for a System One/Jev-compatible endpoint.
/// The endpoint must be HTTPS, except for loopback development endpoints.
pub struct JevSortClient {
    endpoint: String,
    api_key: Option<String>,
    client: reqwest::Client,
}

impl JevSortClient {
    pub fn new(
        endpoint: impl Into<String>,
        api_key: Option<String>,
    ) -> Result<Self, SortingUnavailable> {
        let endpoint = endpoint.into();
        let parsed = url::Url::parse(&endpoint)
            .map_err(|_| SortingUnavailable("Sorting endpoint is not a valid URL.".into()))?;
        let loopback = parsed.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        if parsed.scheme() != "https" && !loopback {
            return Err(SortingUnavailable(
                "Sorting endpoint must use HTTPS.".into(),
            ));
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|error| SortingUnavailable(error.to_string()))?;
        Ok(Self {
            endpoint,
            api_key,
            client,
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn has_key(&self) -> bool {
        self.api_key.as_deref().is_some_and(|key| !key.is_empty())
    }

    /// Ask the remote classifier. The request intentionally contains bounded
    /// metadata rather than asking the model to generate free-form prose.
    pub async fn classify_remote(
        &self,
        mail: &Mail,
    ) -> Result<JevSortDecision, SortingUnavailable> {
        let key = self
            .api_key
            .as_deref()
            .filter(|key| !key.is_empty())
            .ok_or_else(|| {
                SortingUnavailable(
                    "Sorting provider key is missing; local sorting was used.".into(),
                )
            })?;
        let text = format!("{} {}", mail.subject, mail.preview)
            .chars()
            .take(4096)
            .collect::<String>();
        let body = serde_json::json!({
            "state": {
                "sender": mail.sender,
                "address": mail.address,
                "subject": mail.subject,
                "text": text,
            },
            "questions": {
                "category": {"type":"choice", "choices":["important","other"]},
                "relevance": {"type":"score", "min":0, "max":2},
                "reason": {"type":"choice", "choices":[
                    "Potential personal correspondence", "Transactional or security notice",
                    "Work or project correspondence", "Marketing, newsletter or bulk mail",
                    "Potential correspondence"
                ]}
            }
        });
        let response = self
            .client
            .post(&self.endpoint)
            .bearer_auth(key)
            .json(&body)
            .send()
            .await
            .map_err(|error| {
                SortingUnavailable(format!("Sorting provider unavailable: {error}"))
            })?;
        if !response.status().is_success() {
            return Err(SortingUnavailable(format!(
                "Sorting provider returned HTTP {}; local sorting was used.",
                response.status()
            )));
        }
        let text = response.text().await.map_err(|error| {
            SortingUnavailable(format!(
                "Sorting provider response could not be read: {error}"
            ))
        })?;
        parse_jev_decision(&text)
    }

    /// Use the typed remote classifier when configured and fall back to the
    /// deterministic local sorter on every missing-key, network or parse failure.
    pub async fn classify_with_fallback(
        &self,
        mail: &Mail,
        rules: &[Rule],
    ) -> (JevSortDecision, Option<SortingUnavailable>) {
        match self.classify_remote(mail).await {
            Ok(decision) => (decision, None),
            Err(error) => (sort_mail_local(mail, rules), Some(error)),
        }
    }

    pub fn local_decision(&self, mail: &Mail, rules: &[Rule]) -> JevSortDecision {
        sort_mail_local(mail, rules)
    }
}
