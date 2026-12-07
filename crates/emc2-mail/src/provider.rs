use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::future::Future;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpStream, ToSocketAddrs};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use emc2_core::{
    DraftAttachment, DraftContent, GmailLabel, GmailLabelType, Mail, MailAttachment, MailDirection,
    Provider, ProviderSearchMailbox, ProviderSearchPlan, ProviderSearchTerm, ProviderTextField,
    StoredAccount,
};
use futures_util::{Stream, StreamExt};
use lettre::address::{Address, Envelope};
use lettre::message::{Attachment, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use native_tls::TlsConnector;
use rand::RngCore;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

use crate::error::{MailError, MailResult};
use crate::imap_special_use::imap_sent_name_matches;
use crate::mime::{
    GMAIL_RESPONSE_LIMIT, RAW_MAIL_LIMIT, canonical_base64_size, decode_gmail_source,
    parse_raw_message,
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type AttachmentByteStream = Pin<Box<dyn Stream<Item = MailResult<Vec<u8>>> + Send>>;

pub const GOOGLE_CLIENT_ID_KEY: &str = "GOOGLE_CLIENT_ID";
pub const GOOGLE_CLIENT_SECRET_KEY: &str = "GOOGLE_CLIENT_SECRET";

/// Google OAuth client configuration. The client secret is an application
/// credential, never an account password; its debug representation is redacted
/// because backend commands and errors may be printed while diagnosing the UI.
#[derive(Clone, PartialEq, Eq)]
pub struct GoogleOAuthConfig {
    pub client_id: String,
    pub client_secret: Option<String>,
}

impl fmt::Debug for GoogleOAuthConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GoogleOAuthConfig")
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// HTTP endpoints used by Google mail and calendar providers. Production uses
/// Google's public endpoints; tests can point these at a loopback server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoogleEndpoints {
    token_url: String,
    gmail_base_url: String,
    calendar_base_url: String,
}

impl Default for GoogleEndpoints {
    fn default() -> Self {
        Self {
            token_url: "https://oauth2.googleapis.com/token".into(),
            gmail_base_url: "https://gmail.googleapis.com".into(),
            calendar_base_url: "https://www.googleapis.com".into(),
        }
    }
}

impl GoogleEndpoints {
    pub fn new(
        token_url: impl Into<String>,
        gmail_base_url: impl Into<String>,
        calendar_base_url: impl Into<String>,
    ) -> Self {
        Self {
            token_url: token_url.into(),
            gmail_base_url: gmail_base_url.into().trim_end_matches('/').into(),
            calendar_base_url: calendar_base_url.into().trim_end_matches('/').into(),
        }
    }

    pub fn token_url(&self) -> &str {
        &self.token_url
    }

    pub fn gmail_url(&self, path: &str) -> String {
        format!("{}/{}", self.gmail_base_url, path.trim_start_matches('/'))
    }

    pub fn calendar_url(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.calendar_base_url,
            path.trim_start_matches('/')
        )
    }
}

fn valid_oauth_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 2000
        && value
            .chars()
            .all(|ch| !ch.is_whitespace() && !ch.is_control())
}

impl GoogleOAuthConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_oauth_value(&self.client_id) {
            return Err("Enter a valid Google OAuth client ID.".into());
        }
        if self
            .client_secret
            .as_deref()
            .is_some_and(|value| !valid_oauth_value(value))
        {
            return Err("Enter a valid Google OAuth client secret.".into());
        }
        Ok(())
    }

    fn env_value(name: &str) -> Option<String> {
        std::env::var(name)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    /// Read the process environment. `EMC2_` names are preferred so inherited
    /// desktop development variables cannot silently replace app configuration.
    pub fn from_env() -> Option<Self> {
        let client_id = Self::env_value("EMC2_GOOGLE_CLIENT_ID")
            .or_else(|| Self::env_value("GOOGLE_CLIENT_ID"))?;
        let client_secret = Self::env_value("EMC2_GOOGLE_CLIENT_SECRET")
            .or_else(|| Self::env_value("GOOGLE_CLIENT_SECRET"));
        let config = Self {
            client_id,
            client_secret,
        };
        config.validate().ok()?;
        Some(config)
    }

    /// Resolve encrypted connection settings. Environment configuration is a
    /// fallback only when no client ID is stored; a stored ID is never paired
    /// with an unrelated process-level secret. Invalid values are treated as
    /// absent rather than being sent to Google.
    pub fn from_config(config: &BTreeMap<String, String>) -> Option<Self> {
        let configured = |name: &str| {
            config
                .get(name)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        if let Some(client_id) = configured(GOOGLE_CLIENT_ID_KEY) {
            let config = Self {
                client_id,
                client_secret: configured(GOOGLE_CLIENT_SECRET_KEY),
            };
            config.validate().ok()?;
            return Some(config);
        }
        Self::from_env()
    }
}

pub fn valid_account_email(email: &str) -> bool {
    email.len() <= 320
        && !email.chars().any(char::is_whitespace)
        && email.split('@').count() == 2
        && email.split('@').all(|part| !part.is_empty())
}

/// Input needed for one interactive Gmail connection. `existing_refresh_token`
/// is only a re-consent fallback; a first-time connection must receive a fresh
/// offline token from Google.
pub struct GmailOAuthRequest {
    pub config: GoogleOAuthConfig,
    pub login_hint: Option<String>,
    pub existing_refresh_token: Option<String>,
    pub calendar: bool,
}

pub struct GmailOAuthOutcome {
    pub email: String,
    pub scope: Option<String>,
    /// Offline access can be absent when Google reuses an earlier grant. The
    /// backend may fall back to the existing account token only after it has
    /// verified that the profile email matches that account.
    pub refresh_token: Option<String>,
}

/// Interactive OAuth is separate from MailTransport so tests can inject a
/// completed synthetic consent without contacting Google or opening a socket.
pub trait GmailOAuthConnector: Send + Sync {
    fn connect<'a>(
        &'a self,
        request: GmailOAuthRequest,
        on_authorization_url: Box<dyn FnOnce(String) + Send>,
    ) -> BoxFuture<'a, MailResult<GmailOAuthOutcome>>;
}

fn random_base64url() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn pkce_challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn google_authorization_url(
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    challenge: &str,
    login_hint: Option<&str>,
    calendar: bool,
) -> String {
    let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
        .expect("static Google authorization URL");
    {
        let mut scopes = vec!["https://www.googleapis.com/auth/gmail.modify"];
        if calendar {
            scopes.extend(emc2_core::GOOGLE_CALENDAR_EVENT_SCOPES);
            scopes.push(emc2_core::GOOGLE_CALENDAR_FREEBUSY_SCOPE);
        }
        let scopes = scopes.join(" ");
        let mut query = url.query_pairs_mut();
        query
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", &scopes)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("include_granted_scopes", "true")
            .append_pair("state", state)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
        if let Some(hint) = login_hint.filter(|hint| !hint.is_empty()) {
            query.append_pair("login_hint", hint);
        }
    }
    url.into()
}

#[derive(Clone, PartialEq, Eq)]
enum OAuthCallback {
    Code { state: String, code: String },
    Error { state: String },
}

impl fmt::Debug for OAuthCallback {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code { state, .. } => formatter
                .debug_struct("OAuthCallback::Code")
                .field("state", state)
                .field("code", &"<redacted>")
                .finish(),
            Self::Error { state } => formatter
                .debug_struct("OAuthCallback::Error")
                .field("state", state)
                .finish(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CallbackParseError {
    Malformed,
    WrongPath,
    MissingState,
    MissingCode,
}

fn callback_query(url: &Url) -> Result<BTreeMap<String, String>, CallbackParseError> {
    let mut query = BTreeMap::new();
    for (key, value) in url.query_pairs() {
        if query.insert(key.into_owned(), value.into_owned()).is_some() {
            return Err(CallbackParseError::Malformed);
        }
    }
    Ok(query)
}

fn parse_callback_request(head: &str) -> Result<OAuthCallback, CallbackParseError> {
    let line = head.lines().next().ok_or(CallbackParseError::Malformed)?;
    let mut parts = line.split_whitespace();
    if parts.next() != Some("GET")
        || !parts
            .nth(1)
            .is_some_and(|version| version.starts_with("HTTP/"))
    {
        return Err(CallbackParseError::Malformed);
    }
    let target = line
        .split_whitespace()
        .nth(1)
        .ok_or(CallbackParseError::Malformed)?;
    if !target.starts_with('/') || target.len() > 4096 {
        return Err(CallbackParseError::Malformed);
    }
    let url = Url::parse(&format!("http://127.0.0.1{target}"))
        .map_err(|_| CallbackParseError::Malformed)?;
    if url.path() != "/oauth/google/callback" {
        return Err(CallbackParseError::WrongPath);
    }
    let query = callback_query(&url)?;
    let state = query
        .get("state")
        .filter(|state| !state.is_empty())
        .cloned()
        .ok_or(CallbackParseError::MissingState)?;
    if query.contains_key("error") {
        return Ok(OAuthCallback::Error { state });
    }
    let code = query
        .get("code")
        .filter(|code| !code.is_empty())
        .cloned()
        .ok_or(CallbackParseError::MissingCode)?;
    Ok(OAuthCallback::Code { state, code })
}

/// Loopback-only OAuth receiver and token exchanger for desktop Gmail setup.
/// The receiver is bound to an ephemeral IPv4 loopback port, accepts only the
/// callback path, requires a single-use state and closes after the first
/// syntactically valid consent response. PKCE prevents use of an intercepted
/// code by another local process.
pub struct LoopbackGmailOAuth {
    client: reqwest::Client,
    timeout: Duration,
    endpoints: GoogleEndpoints,
}

impl LoopbackGmailOAuth {
    pub fn new() -> Self {
        Self::with_endpoints(GoogleEndpoints::default())
    }

    pub fn with_endpoints(endpoints: GoogleEndpoints) -> Self {
        Self {
            client: reqwest::Client::new(),
            timeout: Duration::from_secs(600),
            endpoints,
        }
    }

    async fn write_response(
        stream: &mut tokio::net::TcpStream,
        status: &str,
        body: &str,
    ) -> MailResult<()> {
        let response = format!(
            "HTTP/1.1 {status}\r\ncontent-type: text/plain; charset=utf-8\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).await?;
        let _ = stream.shutdown().await;
        Ok(())
    }

    async fn read_callback_head(stream: &mut tokio::net::TcpStream) -> MailResult<String> {
        let mut head = Vec::with_capacity(1024);
        let mut chunk = [0u8; 1024];
        loop {
            if head.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
            if head.len() >= 8192 {
                return Err(MailError::InvalidInput(
                    "Google sign-in callback was too large.".into(),
                ));
            }
            let read = stream.read(&mut chunk).await?;
            if read == 0 {
                break;
            }
            head.extend_from_slice(&chunk[..read]);
        }
        String::from_utf8(head).map_err(|_| {
            MailError::InvalidInput("Google sign-in callback was not HTTP text.".into())
        })
    }

    async fn wait_for_callback(
        listener: TcpListener,
        expected_state: &str,
        timeout: Duration,
    ) -> MailResult<String> {
        let wait = async {
            let mut rejected = 0usize;
            loop {
                let (mut stream, peer) = listener.accept().await?;
                if !peer.ip().is_loopback() {
                    continue;
                }
                let parsed = match Self::read_callback_head(&mut stream).await {
                    Ok(head) => parse_callback_request(&head),
                    Err(error) => {
                        rejected += 1;
                        let _ = Self::write_response(
                            &mut stream,
                            "400 Bad Request",
                            "Invalid sign-in response.",
                        )
                        .await;
                        if rejected >= 8 {
                            return Err(error);
                        }
                        continue;
                    }
                };
                match parsed {
                    Ok(OAuthCallback::Code { state, code }) if state == expected_state => {
                        Self::write_response(
                            &mut stream,
                            "200 OK",
                            "Account connected. You can close this tab and return to Emc².",
                        )
                        .await?;
                        return Ok(code);
                    }
                    Ok(OAuthCallback::Error { state }) if state == expected_state => {
                        let _ = Self::write_response(
                            &mut stream,
                            "200 OK",
                            "Google sign-in was cancelled. You can close this tab and return to Emc².",
                        )
                        .await;
                        return Err(MailError::InvalidInput(
                            "Google sign-in was cancelled.".into(),
                        ));
                    }
                    Ok(OAuthCallback::Code { .. }) | Ok(OAuthCallback::Error { .. }) => {
                        rejected += 1;
                        let _ = Self::write_response(
                            &mut stream,
                            "400 Bad Request",
                            "Invalid or expired sign-in state.",
                        )
                        .await;
                    }
                    Err(CallbackParseError::MissingCode) => {
                        let _ = Self::write_response(
                            &mut stream,
                            "400 Bad Request",
                            "Google did not return an authorization code.",
                        )
                        .await;
                        return Err(MailError::InvalidInput(
                            "Google did not return an authorization code.".into(),
                        ));
                    }
                    Err(_) => {
                        rejected += 1;
                        let _ = Self::write_response(
                            &mut stream,
                            "400 Bad Request",
                            "Invalid sign-in response.",
                        )
                        .await;
                    }
                }
                if rejected >= 8 {
                    return Err(MailError::InvalidInput(
                        "Google sign-in received too many invalid responses.".into(),
                    ));
                }
            }
        };
        match tokio::time::timeout(timeout, wait).await {
            Ok(result) => result,
            Err(_) => Err(MailError::InvalidInput(
                "Google sign-in timed out. Start it again from Emc².".into(),
            )),
        }
    }

    async fn exchange_code(
        &self,
        config: &GoogleOAuthConfig,
        code: &str,
        redirect_uri: &str,
        verifier: &str,
    ) -> MailResult<TokenResponse> {
        let mut form = vec![
            ("client_id", config.client_id.clone()),
            ("code", code.to_string()),
            ("code_verifier", verifier.to_string()),
            ("grant_type", "authorization_code".into()),
            ("redirect_uri", redirect_uri.to_string()),
        ];
        if let Some(secret) = &config.client_secret {
            form.push(("client_secret", secret.clone()));
        }
        let response = self
            .client
            .post(self.endpoints.token_url())
            .form(&form)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            return Err(GmailTransport::api_error(
                response.status(),
                "authorization exchange",
            ));
        }
        response.json().await.map_err(MailError::transport)
    }

    async fn profile_email(&self, access_token: &str) -> MailResult<String> {
        #[derive(Deserialize)]
        struct GmailProfile {
            #[serde(rename = "emailAddress")]
            email_address: Option<String>,
        }
        let response = self
            .client
            .get(self.endpoints.gmail_url("gmail/v1/users/me/profile"))
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            return Err(GmailTransport::api_error(response.status(), "profile read"));
        }
        let profile: GmailProfile = response.json().await.map_err(MailError::transport)?;
        let email = profile.email_address.ok_or_else(|| {
            MailError::InvalidInput("Google did not return the Gmail address.".into())
        })?;
        if !valid_account_email(&email) {
            return Err(MailError::InvalidInput(
                "Google returned an invalid Gmail address.".into(),
            ));
        }
        Ok(email)
    }

    async fn connect_inner(
        &self,
        request: GmailOAuthRequest,
        on_authorization_url: Box<dyn FnOnce(String) + Send>,
    ) -> MailResult<GmailOAuthOutcome> {
        request.config.validate().map_err(MailError::InvalidInput)?;
        if request.config.client_secret.is_none() {
            return Err(MailError::InvalidInput(
                "Google sign-in needs the OAuth client secret.".into(),
            ));
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}/oauth/google/callback");
        let state = random_base64url();
        let verifier = random_base64url();
        let challenge = pkce_challenge(&verifier);
        let authorization = google_authorization_url(
            &request.config.client_id,
            &redirect_uri,
            &state,
            &challenge,
            request.login_hint.as_deref(),
            request.calendar,
        );
        on_authorization_url(authorization);
        let code = Self::wait_for_callback(listener, &state, self.timeout).await?;
        let tokens = self
            .exchange_code(&request.config, &code, &redirect_uri, &verifier)
            .await?;
        let access_token = tokens.access_token;
        if access_token.is_empty() {
            return Err(MailError::InvalidInput(
                "Google did not return access for the Gmail profile check.".into(),
            ));
        }
        let email = self.profile_email(&access_token).await?;
        if let Some(expected) = request.login_hint.as_deref()
            && !expected.eq_ignore_ascii_case(&email)
        {
            return Err(MailError::InvalidInput(
                "Sign in with the Gmail account entered in Emc².".into(),
            ));
        }
        let refresh_token = tokens
            .refresh_token
            .filter(|token| !token.is_empty())
            .or(request.existing_refresh_token);
        Ok(GmailOAuthOutcome {
            email,
            scope: tokens.scope,
            refresh_token,
        })
    }
}

impl Default for LoopbackGmailOAuth {
    fn default() -> Self {
        Self::new()
    }
}

impl GmailOAuthConnector for LoopbackGmailOAuth {
    fn connect<'a>(
        &'a self,
        request: GmailOAuthRequest,
        on_authorization_url: Box<dyn FnOnce(String) + Send>,
    ) -> BoxFuture<'a, MailResult<GmailOAuthOutcome>> {
        Box::pin(async move { self.connect_inner(request, on_authorization_url).await })
    }
}

#[derive(Debug, Clone, Default)]
pub struct RemoteMoveIdentity {
    pub remote_id: Option<String>,
    pub mailbox: Option<emc2_core::MailMailbox>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderSearchFetch {
    pub messages: Vec<Mail>,
    pub examined: usize,
    pub complete: bool,
    pub narrowed: Vec<&'static str>,
    pub mailboxes: Vec<ProviderSearchMailbox>,
}

pub type ProviderSearchKnown = Arc<dyn Fn(&str, Option<&str>) -> bool + Send + Sync>;

/// Messages returned as untouched were not submitted to the provider and must
/// use the ordinary single-message path. Messages marked unknown may have been
/// changed remotely; callers must never retry them automatically.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnreadBatchOutcome {
    pub untouched_mail_ids: Vec<String>,
}

#[derive(Debug)]
pub struct UnreadBatchFailure {
    pub error: MailError,
    pub untouched_mail_ids: Vec<String>,
    pub unknown_mail_ids: Vec<String>,
}

pub type UnreadBatchResult = Result<UnreadBatchOutcome, UnreadBatchFailure>;

fn provider_search_cancelled(cancel: &AtomicBool) -> MailResult<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(MailError::InvalidInput("cancelled".into()))
    } else {
        Ok(())
    }
}

pub fn gmail_search_query(plan: &ProviderSearchPlan) -> (String, Vec<&'static str>) {
    let mut narrowed: Vec<&'static str> = plan
        .device_only
        .iter()
        .map(|term| match term {
            emc2_core::DeviceOnlySearchTerm::Account => "account:",
            emc2_core::DeviceOnlySearchTerm::Pinned => "is:pinned",
        })
        .collect();
    let mut parts = Vec::new();
    for term in &plan.terms {
        match term {
            ProviderSearchTerm::Read { read } => {
                parts.push(if *read {
                    "is:read".into()
                } else {
                    "is:unread".into()
                });
            }
            ProviderSearchTerm::Date { edge, at } => {
                let seconds = at / 1000;
                parts.push(match edge {
                    emc2_core::ProviderDateEdge::After => format!("after:{}", seconds - 1),
                    emc2_core::ProviderDateEdge::Before => format!("before:{seconds}"),
                });
            }
            ProviderSearchTerm::Text {
                field,
                value,
                exclude,
            } => {
                let value = format!("\"{value}\"");
                if *field == ProviderTextField::Body {
                    if !narrowed.contains(&"body:") {
                        narrowed.push("body:");
                    }
                    if !exclude {
                        parts.push(value);
                    }
                } else if *field == ProviderTextField::To {
                    if *exclude {
                        parts.push(format!("-to:{value}"));
                        parts.push(format!("-cc:{value}"));
                    } else {
                        parts.push(format!("{{to:{value} cc:{value}}}"));
                    }
                } else {
                    let prefix = match field {
                        ProviderTextField::Any => "",
                        ProviderTextField::From => "from:",
                        ProviderTextField::Subject => "subject:",
                        ProviderTextField::To | ProviderTextField::Body => unreachable!(),
                    };
                    parts.push(format!(
                        "{}{prefix}{value}",
                        if *exclude { "-" } else { "" }
                    ));
                }
            }
        }
    }
    (parts.join(" "), narrowed)
}

#[derive(Debug, Clone, PartialEq)]
pub struct SentImport {
    pub messages: Vec<Mail>,
    pub truncated: bool,
}

/// Shared contract used by live providers and completely synthetic tests.
pub trait MailTransport: Send + Sync {
    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>>;
    /// Fetch bounded Sent evidence. Implementations must preserve provider
    /// identity strictly and report whether older sent mail remains outside
    /// the requested bound.
    fn sync_sent<'a>(
        &'a self,
        _account: &'a StoredAccount,
        _bound: usize,
    ) -> BoxFuture<'a, MailResult<SentImport>> {
        Box::pin(async move {
            Err(MailError::Unavailable(
                "This provider cannot import Sent evidence.".into(),
            ))
        })
    }
    /// Validate that the supplied account can authenticate before it is saved.
    /// Transports with a cheaper capability probe should override this; the
    /// fallback performs the smallest inbox sync.
    fn validate_account<'a>(&'a self, account: &'a StoredAccount) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            self.sync_inbox(account, 1).await?;
            Ok(())
        })
    }
    fn sync_labels<'a>(
        &'a self,
        _account: &'a StoredAccount,
    ) -> BoxFuture<'a, MailResult<Vec<GmailLabel>>> {
        Box::pin(async move { Ok(Vec::new()) })
    }
    /// Fetch every raw message in one provider thread. Implementations must
    /// reject cross-thread or unavailable identities instead of substituting
    /// partial cached data.
    fn fetch_thread<'a>(
        &'a self,
        _account: &'a StoredAccount,
        _thread_id: &'a str,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            Err(MailError::Unavailable(
                "This provider cannot expand conversations remotely.".into(),
            ))
        })
    }
    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<RemoteMoveIdentity>>;
    fn set_unread_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> BoxFuture<'a, MailResult<()>>;
    fn set_unread_remote_batch<'a>(
        &'a self,
        _account: &'a StoredAccount,
        mails: &'a [Mail],
        _unread: bool,
    ) -> BoxFuture<'a, UnreadBatchResult> {
        let untouched_mail_ids = mails.iter().map(|mail| mail.id.clone()).collect();
        Box::pin(async move { Ok(UnreadBatchOutcome { untouched_mail_ids }) })
    }
    fn restore_remote<'a>(
        &'a self,
        _account: &'a StoredAccount,
        _mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<RemoteMoveIdentity>> {
        Box::pin(async move {
            Err(MailError::Unavailable(
                "This provider cannot restore mail to the inbox.".into(),
            ))
        })
    }
    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>>;
    fn update_labels_remote<'a>(
        &'a self,
        _account: &'a StoredAccount,
        _mail: &'a Mail,
        _label_ids: &'a [String],
        _custom_ids: &'a [String],
    ) -> BoxFuture<'a, MailResult<Vec<String>>> {
        Box::pin(async move {
            Err(MailError::Unavailable(
                "Custom Gmail label mutation requires a Gmail provider.".into(),
            ))
        })
    }
    fn retrieve_attachment<'a>(
        &'a self,
        _account: &'a StoredAccount,
        _mail: &'a Mail,
        _file: &'a MailAttachment,
    ) -> BoxFuture<'a, MailResult<Vec<u8>>> {
        Box::pin(async move {
            Err(MailError::Unavailable(
                "This provider cannot retrieve message attachments.".into(),
            ))
        })
    }
    /// Retrieve decoded attachment bytes incrementally. Implementations must
    /// validate remote identity before yielding bytes, honor `cancel` while
    /// reading provider I/O and avoid materializing the complete attachment in
    /// memory when the provider protocol supports streaming.
    fn retrieve_attachment_stream<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        file: &'a MailAttachment,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, MailResult<AttachmentByteStream>> {
        Box::pin(async move {
            let bytes = self.retrieve_attachment(account, mail, file).await?;
            if cancel.load(Ordering::SeqCst) {
                return Err(MailError::Cancelled);
            }
            Ok(
                Box::pin(futures_util::stream::once(async move { Ok(bytes) }))
                    as AttachmentByteStream,
            )
        })
    }
    fn search_provider<'a>(
        &'a self,
        _account: &'a StoredAccount,
        _plan: ProviderSearchPlan,
        _limit: usize,
        _known: ProviderSearchKnown,
        _cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, MailResult<ProviderSearchFetch>> {
        Box::pin(async move {
            Err(MailError::Unavailable(
                "This provider cannot search older mail.".into(),
            ))
        })
    }
    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> BoxFuture<'a, MailResult<SendResult>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderPreset {
    pub imap_host: &'static str,
    pub imap_port: u16,
    pub smtp_host: &'static str,
    pub smtp_port: u16,
}

pub struct ProviderPresets;

impl ProviderPresets {
    pub fn for_provider(provider: Provider) -> Option<ProviderPreset> {
        match provider {
            Provider::Gmail | Provider::GmailImap => Some(ProviderPreset {
                imap_host: "imap.gmail.com",
                imap_port: 993,
                smtp_host: "smtp.gmail.com",
                smtp_port: 465,
            }),
            Provider::Icloud => Some(ProviderPreset {
                imap_host: "imap.mail.me.com",
                imap_port: 993,
                smtp_host: "smtp.mail.me.com",
                smtp_port: 587,
            }),
            Provider::Fastmail => Some(ProviderPreset {
                imap_host: "imap.fastmail.com",
                imap_port: 993,
                smtp_host: "smtp.fastmail.com",
                smtp_port: 465,
            }),
            Provider::Yahoo => Some(ProviderPreset {
                imap_host: "imap.mail.yahoo.com",
                imap_port: 993,
                smtp_host: "smtp.mail.yahoo.com",
                smtp_port: 465,
            }),
            Provider::Imap => None,
        }
    }

    pub fn account_settings(account: &StoredAccount) -> MailResult<(String, u16, String, u16)> {
        if let Some(preset) = Self::for_provider(account.account.provider) {
            return Ok((
                account
                    .credentials
                    .imap_host
                    .clone()
                    .unwrap_or_else(|| preset.imap_host.into()),
                account.credentials.imap_port.unwrap_or(preset.imap_port),
                account
                    .credentials
                    .smtp_host
                    .clone()
                    .unwrap_or_else(|| preset.smtp_host.into()),
                account.credentials.smtp_port.unwrap_or(preset.smtp_port),
            ));
        }
        let imap_host = account
            .credentials
            .imap_host
            .clone()
            .ok_or_else(|| MailError::InvalidInput("missing IMAP host".into()))?;
        let imap_port = account
            .credentials
            .imap_port
            .ok_or_else(|| MailError::InvalidInput("missing IMAP port".into()))?;
        let smtp_host = account
            .credentials
            .smtp_host
            .clone()
            .ok_or_else(|| MailError::InvalidInput("missing SMTP host".into()))?;
        let smtp_port = account
            .credentials
            .smtp_port
            .ok_or_else(|| MailError::InvalidInput("missing SMTP port".into()))?;
        Ok((imap_host, imap_port, smtp_host, smtp_port))
    }
}

#[derive(Debug, Clone, Default)]
pub struct SendResult {
    pub message_id: Option<String>,
    pub sent_copy_warning: Option<String>,
}

fn imap_batch_uid(mail: &Mail) -> Option<(String, u32)> {
    if mail.archived
        || mail.mailbox.is_some()
        || matches!(mail.direction, Some(MailDirection::Sent))
    {
        return None;
    }
    let (validity, uid) = mail.remote_id.split_once(':')?;
    if validity.is_empty() || !validity.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let parsed_uid = uid.parse::<u32>().ok()?;
    if parsed_uid == 0 || uid != parsed_uid.to_string() {
        return None;
    }
    Some((validity.to_string(), parsed_uid))
}

fn remote_parts(mail: &Mail) -> MailResult<(u32, u32)> {
    let Some((validity, uid)) = mail.remote_id.split_once(':') else {
        return Err(MailError::InvalidInput(
            "remote id is not an IMAP UID".into(),
        ));
    };
    let validity = validity
        .parse::<u32>()
        .map_err(|_| MailError::InvalidInput("invalid IMAP UIDVALIDITY".into()))?;
    let uid = uid
        .parse::<u32>()
        .map_err(|_| MailError::InvalidInput("invalid IMAP UID".into()))?;
    Ok((validity, uid))
}

fn spawn_imap_cancel_watcher(cancel: Arc<AtomicBool>, tcp: TcpStream, finished: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        while !finished.load(Ordering::SeqCst) {
            if cancel.load(Ordering::SeqCst) {
                let _ = tcp.shutdown(Shutdown::Both);
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
}

/// Type-erased IMAP transport. Production sessions always use the TLS
/// variant; the plaintext variant exists only for the loopback protocol
/// harness and requires both a loopback host and the explicit
/// `EMC2_IMAP_LOOPBACK_PLAINTEXT` opt-in. It is never a fallback for a
/// remote server.
pub(crate) enum ImapStream {
    Tls(native_tls::TlsStream<std::net::TcpStream>, ImapCapture),
    Plain(std::net::TcpStream, ImapCapture),
}

/// Shared log of every byte the server sends. The `imap` crate strips tagged
/// completion lines from command responses, but RFC 4315 COPYUID only travels
/// in the tagged line, so copy/move identity is recovered from this tee.
pub(crate) type ImapCapture = Arc<std::sync::Mutex<Vec<u8>>>;

impl std::io::Read for ImapStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let (result, capture) = match self {
            Self::Tls(stream, capture) => (stream.read(buf), capture),
            Self::Plain(stream, capture) => (stream.read(buf), capture),
        };
        if let Ok(read) = result
            && read > 0
            && let Ok(mut log) = capture.lock()
        {
            log.extend_from_slice(&buf[..read]);
        }
        result
    }
}

impl std::io::Write for ImapStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Tls(stream, _) => stream.write(buf),
            Self::Plain(stream, _) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Tls(stream, _) => stream.flush(),
            Self::Plain(stream, _) => stream.flush(),
        }
    }
}

impl imap::extensions::idle::SetReadTimeout for ImapStream {
    fn set_read_timeout(
        &mut self,
        timeout: Option<std::time::Duration>,
    ) -> imap::error::Result<()> {
        match self {
            Self::Tls(stream, _) => {
                std::net::TcpStream::set_read_timeout(stream.get_ref(), timeout)
                    .map_err(imap::error::Error::Io)
            }
            Self::Plain(stream, _) => std::net::TcpStream::set_read_timeout(stream, timeout)
                .map_err(imap::error::Error::Io),
        }
    }
}

// Loopback plaintext exists only for the in-process protocol harness. It is
// armed either by the explicit environment opt-in or, in tests, through the
// crate-private static; it can never apply to a remote host.
#[cfg(test)]
pub(crate) static IMAP_LOOPBACK_PLAINTEXT_TEST: AtomicBool = AtomicBool::new(false);

fn loopback_plaintext_allowed(host: &str) -> bool {
    let loopback = matches!(host, "127.0.0.1" | "::1" | "localhost");
    if !loopback {
        return false;
    }
    if std::env::var_os("EMC2_IMAP_LOOPBACK_PLAINTEXT").is_some() {
        return true;
    }
    #[cfg(test)]
    {
        if IMAP_LOOPBACK_PLAINTEXT_TEST.load(Ordering::SeqCst) {
            return true;
        }
    }
    false
}

fn connect_imap_tls_parts(
    host: &str,
    port: u16,
    tls: &TlsConnector,
    cancel: Option<&Arc<AtomicBool>>,
) -> MailResult<(imap::Client<ImapStream>, std::net::TcpStream, ImapCapture)> {
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(MailError::transport)?;
    let mut last_error = None;
    for address in addresses {
        let stream = match std::net::TcpStream::connect_timeout(&address, Duration::from_secs(15)) {
            Ok(stream) => stream,
            Err(error) => {
                last_error = Some(error);
                continue;
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .map_err(MailError::transport)?;
        stream
            .set_write_timeout(Some(Duration::from_secs(60)))
            .map_err(MailError::transport)?;
        let cancel_stream = stream.try_clone().map_err(MailError::transport)?;
        if let Some(cancel) = cancel {
            let connect_finished = Arc::new(AtomicBool::new(false));
            spawn_imap_cancel_watcher(
                Arc::clone(cancel),
                cancel_stream.try_clone().map_err(MailError::transport)?,
                Arc::clone(&connect_finished),
            );
            let capture: ImapCapture = Arc::new(std::sync::Mutex::new(Vec::new()));
            let connected = (|| {
                let transport = if loopback_plaintext_allowed(host) {
                    ImapStream::Plain(stream, Arc::clone(&capture))
                } else {
                    ImapStream::Tls(
                        tls.connect(host, stream).map_err(MailError::transport)?,
                        Arc::clone(&capture),
                    )
                };
                let mut client = imap::Client::new(transport);
                client.read_greeting().map_err(MailError::transport)?;
                MailResult::Ok(client)
            })();
            connect_finished.store(true, Ordering::SeqCst);
            return connected.map(|client| (client, cancel_stream, capture));
        }
        let capture: ImapCapture = Arc::new(std::sync::Mutex::new(Vec::new()));
        let transport = if loopback_plaintext_allowed(host) {
            ImapStream::Plain(stream, Arc::clone(&capture))
        } else {
            ImapStream::Tls(
                tls.connect(host, stream).map_err(MailError::transport)?,
                Arc::clone(&capture),
            )
        };
        let mut client = imap::Client::new(transport);
        client.read_greeting().map_err(MailError::transport)?;
        return Ok((client, cancel_stream, capture));
    }
    Err(MailError::transport(last_error.map_or_else(
        || "no IMAP server address resolved".to_string(),
        |error| error.to_string(),
    )))
}

fn imap_session_parts_cancellable(
    account: &StoredAccount,
    cancel: Option<Arc<AtomicBool>>,
    finished: Arc<AtomicBool>,
) -> MailResult<(imap::Session<ImapStream>, std::net::TcpStream, ImapCapture)> {
    let (host, port, _, _) = ProviderPresets::account_settings(account)?;
    let username = account
        .credentials
        .username
        .clone()
        .unwrap_or_else(|| account.account.email.clone());
    let password = account
        .credentials
        .password
        .clone()
        .ok_or_else(|| MailError::InvalidInput("missing IMAP password".into()))?;
    let tls = TlsConnector::builder()
        .build()
        .map_err(MailError::transport)?;
    let (client, cancel_stream, capture) =
        connect_imap_tls_parts(host.as_str(), port, &tls, cancel.as_ref())?;
    if let Some(cancel) = cancel {
        spawn_imap_cancel_watcher(
            cancel,
            cancel_stream.try_clone().map_err(MailError::transport)?,
            finished,
        );
    }
    let session = client
        .login(username, password)
        .map_err(|error| MailError::transport(error.0))?;
    Ok((session, cancel_stream, capture))
}

fn imap_session_parts(
    account: &StoredAccount,
) -> MailResult<(imap::Session<ImapStream>, std::net::TcpStream, ImapCapture)> {
    imap_session_parts_cancellable(account, None, Arc::new(AtomicBool::new(false)))
}

fn imap_session(account: &StoredAccount) -> MailResult<(imap::Session<ImapStream>, ImapCapture)> {
    imap_session_parts(account).map(|(session, _, capture)| (session, capture))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MailboxInfo {
    name: String,
    leaf_name: String,
    attributes: Vec<String>,
}

impl MailboxInfo {
    fn from_imap(name: &imap::types::Name) -> Self {
        let full = name.name().to_string();
        let leaf = name
            .delimiter()
            .and_then(|delimiter| full.rsplit(delimiter).next())
            .unwrap_or(&full)
            .to_string();
        Self {
            name: full,
            leaf_name: leaf,
            attributes: name.attributes().iter().map(mailbox_attribute).collect(),
        }
    }

    fn has_attribute(&self, attribute: &str) -> bool {
        self.attributes.iter().any(|item| item == attribute)
    }

    fn selectable(&self) -> bool {
        !self.has_attribute("\\noselect") && !self.has_attribute("\\nonexistent")
    }
}

fn mailbox_attribute(attribute: &imap::types::NameAttribute<'_>) -> String {
    match attribute {
        imap::types::NameAttribute::NoInferiors => "\\noinferiors".into(),
        imap::types::NameAttribute::NoSelect => "\\noselect".into(),
        imap::types::NameAttribute::Marked => "\\marked".into(),
        imap::types::NameAttribute::Unmarked => "\\unmarked".into(),
        imap::types::NameAttribute::Custom(value) => value.to_ascii_lowercase(),
    }
}

fn mailbox_infos(session: &mut imap::Session<ImapStream>) -> MailResult<Vec<MailboxInfo>> {
    let names = session
        .list(Some(""), Some("*"))
        .map_err(MailError::transport)?;
    Ok(names.iter().map(MailboxInfo::from_imap).collect())
}

fn mailbox_for_operation(mail: &Mail, fallback: &str) -> String {
    mail.mailbox
        .as_ref()
        .map(|mailbox| mailbox.path.clone())
        .unwrap_or_else(|| fallback.into())
}

/// Connect, examine INBOX and wait for one IMAP IDLE wakeup.
///
/// Mirrors the Electron `ImapWatch` connection: the watch connection never
/// fetches, it only reports that something in INBOX changed so the ordinary
/// sync path can run. Returns `Ok(())` when the server reported activity or
/// closed the idle cleanly; any transport error means the watch connection is
/// dead and must be re-established by the caller.
#[cfg(test)]
pub(crate) fn imap_inbox_idle_once(account: &StoredAccount) -> MailResult<()> {
    match imap_inbox_idle_watch(account, None)? {
        ImapIdleOutcome::Changed | ImapIdleOutcome::Stopped => Ok(()),
    }
}

/// The result of one interruptible INBOX watch connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImapIdleOutcome {
    /// The server reported activity in INBOX.
    Changed,
    /// The caller's stop flag was set between idle slices.
    Stopped,
}

/// Connect, examine INBOX and wait for IMAP IDLE activity, re-entering IDLE
/// in bounded slices so a stop flag stays observable.
///
/// Mirrors the Electron `ImapWatch` connection: the watch connection never
/// fetches, it only reports that something in INBOX changed so the ordinary
/// sync path can run. Returns `Err` when the watch connection is dead and must
/// be re-established by the caller.
pub fn imap_inbox_idle_watch(
    account: &StoredAccount,
    stop: Option<&AtomicBool>,
) -> MailResult<ImapIdleOutcome> {
    let stopped = |stop: Option<&AtomicBool>| stop.is_some_and(|flag| flag.load(Ordering::SeqCst));
    if stopped(stop) {
        return Ok(ImapIdleOutcome::Stopped);
    }
    let (mut session, _) = imap_session(account)?;
    session.examine("INBOX").map_err(MailError::transport)?;
    let result = (|| {
        loop {
            if stopped(stop) {
                return Ok(ImapIdleOutcome::Stopped);
            }
            let outcome = session
                .idle()
                .and_then(|idle| idle.wait_with_timeout(std::time::Duration::from_secs(60)));
            match outcome {
                Ok(imap::extensions::idle::WaitOutcome::MailboxChanged) => {
                    return Ok(ImapIdleOutcome::Changed);
                }
                Ok(imap::extensions::idle::WaitOutcome::TimedOut) => continue,
                Err(error) => return Err(error),
            }
        }
    })();
    let logout_result = session.logout();
    match result {
        Ok(outcome) => {
            logout_result.map_err(MailError::transport)?;
            Ok(outcome)
        }
        Err(error) => Err(match error {
            imap::error::Error::Io(io) => MailError::transport(io),
            other => MailError::transport(other),
        }),
    }
}

fn validate_uid(mailbox: &imap::types::Mailbox, mail: &Mail) -> MailResult<u32> {
    let (expected, uid) = remote_parts(mail)?;
    if mailbox.uid_validity != Some(expected) {
        return Err(MailError::Conflict(
            "mailbox UIDVALIDITY changed; sync before mutating this message".into(),
        ));
    }
    Ok(uid)
}

fn select_mailbox(
    session: &mut imap::Session<ImapStream>,
    mailbox: &str,
) -> MailResult<imap::types::Mailbox> {
    session.select(mailbox).map_err(MailError::transport)
}

fn seen_store_preflight(mailbox: &imap::types::Mailbox, unread: bool) -> bool {
    // Removing a flag is always permitted. Adding \Seen follows imapflow's
    // permanentFlags preflight; an absent list is unrestricted in IMAP, while
    // \* permits new permanent keywords.
    unread
        || mailbox.permanent_flags.is_empty()
        || mailbox
            .permanent_flags
            .iter()
            .any(|flag| matches!(flag, imap::types::Flag::Seen | imap::types::Flag::MayCreate))
}

fn could_not_mark_read_error(unread: bool, plural: bool) -> MailError {
    MailError::Conflict(format!(
        "Could not mark {} as {}. Sync and try again.",
        if plural { "these emails" } else { "this email" },
        if unread { "unread" } else { "read" }
    ))
}

fn envelope_address(value: &str, field: &str) -> MailResult<Address> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 320 {
        return Err(MailError::InvalidInput(format!("invalid {field} address")));
    }
    trimmed
        .parse()
        .map_err(|_| MailError::InvalidInput(format!("invalid {field} address")))
}

fn compose_body(account: &StoredAccount, draft: &DraftContent) -> MailResult<MultiPart> {
    let body = match draft.html.as_deref().filter(|html| !html.trim().is_empty()) {
        Some(html) => MultiPart::alternative_plain_html(draft.body.clone(), html.to_string()),
        None => MultiPart::alternative().singlepart(SinglePart::plain(draft.body.clone())),
    };
    let attachments = draft.attachments.as_deref().unwrap_or(&[]);
    if attachments.is_empty() && draft.invitation.is_none() {
        return Ok(body);
    }
    let mut mixed = MultiPart::mixed().multipart(body);
    if let Some(value) = &draft.invitation {
        let invitation: emc2_core::Invitation = serde_json::from_value(value.clone())
            .map_err(|_| MailError::InvalidInput("invalid calendar invitation".into()))?;
        let ics = emc2_core::generate_icalendar_now(
            &invitation,
            (invitation.method == emc2_core::InvitationMethod::Reply)
                .then_some(account.account.email.as_str()),
        )
        .map_err(MailError::InvalidInput)?;
        let content_type = format!(
            "text/calendar; method={}",
            match invitation.method {
                emc2_core::InvitationMethod::Request => "REQUEST",
                emc2_core::InvitationMethod::Reply => "REPLY",
                emc2_core::InvitationMethod::Cancel => "CANCEL",
            }
        );
        mixed = mixed.singlepart(
            Attachment::new("invitation.ics".to_string()).body(
                ics.into_bytes(),
                content_type
                    .parse()
                    .map_err(|_| MailError::InvalidInput("invalid calendar content type".into()))?,
            ),
        );
    }
    for attachment in attachments {
        match attachment {
            DraftAttachment::Inline {
                filename,
                content,
                content_type,
            } => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(content)
                    .map_err(|_| {
                        MailError::InvalidInput("attachment is not valid base64".into())
                    })?;
                mixed = mixed.singlepart(Attachment::new(filename.clone()).body(
                    bytes,
                    content_type.parse().map_err(|_| {
                        MailError::InvalidInput("invalid attachment content type".into())
                    })?,
                ));
            }
            DraftAttachment::Stored { .. } => {
                return Err(MailError::InvalidInput(
                    "stored attachments are unavailable in emc2-mail".into(),
                ));
            }
        }
    }
    Ok(mixed)
}

fn build_mime_message(
    account: &StoredAccount,
    draft: &DraftContent,
    include_bcc_header: bool,
) -> MailResult<Message> {
    if draft.to.is_empty() {
        return Err(MailError::InvalidInput("draft has no recipient".into()));
    }
    let mut builder = Message::builder()
        .from(
            format!(
                "{} <{}>",
                account
                    .account
                    .name
                    .as_deref()
                    .unwrap_or(&account.account.email),
                account.account.email
            )
            .parse()
            .map_err(|_| MailError::InvalidInput("invalid account address".into()))?,
        )
        .subject(draft.subject.clone())
        .message_id(None);
    for item in &draft.to {
        builder = builder.to(item
            .parse()
            .map_err(|_| MailError::InvalidInput("invalid To address".into()))?);
    }
    for item in draft.cc.iter().flatten() {
        builder = builder.cc(item
            .parse()
            .map_err(|_| MailError::InvalidInput("invalid Cc address".into()))?);
    }
    if include_bcc_header {
        for item in draft.bcc.iter().flatten() {
            builder = builder.bcc(
                item.parse()
                    .map_err(|_| MailError::InvalidInput("invalid Bcc address".into()))?,
            );
        }
    }
    if include_bcc_header {
        builder = builder.keep_bcc();
    }
    if let Some(value) = &draft.in_reply_to {
        builder = builder.in_reply_to(value.clone());
    }
    if let Some(values) = draft
        .references
        .as_ref()
        .filter(|values| !values.is_empty())
    {
        builder = builder.references(values.join(" "));
    }
    builder
        .multipart(compose_body(account, draft)?)
        .map_err(MailError::transport)
}

pub(crate) struct PreparedMessage {
    pub message: Message,
    pub smtp_raw: Vec<u8>,
    pub gmail_raw: Vec<u8>,
    pub envelope: Envelope,
}

/// Build distinct SMTP and Gmail wire forms. SMTP and local Sent copies never
/// contain a Bcc header; Bcc exists only in the SMTP envelope. Gmail's API has
/// no separate envelope, so its provider-specific raw form retains Bcc exactly
/// as the original Gmail path did and Gmail strips it for recipients.
fn build_message(account: &StoredAccount, draft: &DraftContent) -> MailResult<PreparedMessage> {
    let message = build_mime_message(account, draft, false)?;
    let gmail_message = build_mime_message(account, draft, true)?;
    let mut recipients = Vec::new();
    for item in &draft.to {
        recipients.push(envelope_address(item, "To")?);
    }
    for item in draft.cc.iter().flatten() {
        recipients.push(envelope_address(item, "Cc")?);
    }
    for item in draft.bcc.iter().flatten() {
        recipients.push(envelope_address(item, "Bcc")?);
    }
    let from = envelope_address(&account.account.email, "account")?;
    let envelope = Envelope::new(Some(from), recipients)
        .map_err(|_| MailError::InvalidInput("draft has no envelope recipient".into()))?;
    Ok(PreparedMessage {
        smtp_raw: message.formatted(),
        gmail_raw: gmail_message.formatted(),
        message,
        envelope,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SentFolderResolution {
    Existing(String),
    Create(String),
}

fn resolve_sent_folder(folders: &[MailboxInfo]) -> SentFolderResolution {
    if let Some(folder) = folders
        .iter()
        .find(|folder| folder.selectable() && folder.has_attribute("\\sent"))
    {
        return SentFolderResolution::Existing(folder.name.clone());
    }
    for candidate in ["sent", "sent items", "[gmail]/sent mail"] {
        if let Some(folder) = folders
            .iter()
            .find(|folder| folder.selectable() && folder.name.eq_ignore_ascii_case(candidate))
        {
            return SentFolderResolution::Existing(folder.name.clone());
        }
    }
    if let Some(folder) = folders
        .iter()
        .find(|folder| folder.selectable() && folder.name.to_ascii_lowercase().contains("sent"))
    {
        return SentFolderResolution::Existing(folder.name.clone());
    }
    SentFolderResolution::Create("Sent".into())
}

fn folder_has_known_special_use(folder: &MailboxInfo) -> bool {
    [
        "\\all",
        "\\archive",
        "\\drafts",
        "\\flagged",
        "\\junk",
        "\\sent",
        "\\trash",
    ]
    .iter()
    .any(|attribute| folder.has_attribute(attribute))
}

fn unique_sent_import_folder(
    folders: &[MailboxInfo],
    has_special_use_extension: bool,
) -> MailResult<String> {
    let declared: Vec<&MailboxInfo> = folders
        .iter()
        .filter(|folder| folder.has_attribute("\\sent"))
        .collect();
    let has_declared = !declared.is_empty();
    let candidates: Vec<&MailboxInfo> = if declared.is_empty() {
        folders
            .iter()
            .filter(|folder| {
                imap_sent_name_matches(&folder.leaf_name)
                    && (!has_special_use_extension || !folder_has_known_special_use(folder))
            })
            .collect()
    } else {
        declared
    };
    let ambiguous = !has_declared
        && candidates.len() == 1
        && folders.iter().any(|folder| {
            !std::ptr::eq(folder, candidates[0]) && imap_sent_name_matches(&folder.leaf_name)
        });
    if candidates.len() != 1
        || ambiguous
        || candidates[0].name.is_empty()
        || candidates[0].name.eq_ignore_ascii_case("INBOX")
        || !candidates[0].selectable()
    {
        return Err(MailError::Unavailable(
            "A unique selectable Sent folder is unavailable.".into(),
        ));
    }
    Ok(candidates[0].name.clone())
}

fn unique_declared_mailbox(folders: &[MailboxInfo], attribute: &str) -> Option<String> {
    let matches: Vec<&MailboxInfo> = folders
        .iter()
        .filter(|folder| {
            folder.selectable()
                && folder.has_attribute(attribute)
                && !folder.name.eq_ignore_ascii_case("INBOX")
        })
        .collect();
    (matches.len() == 1).then(|| matches[0].name.clone())
}

fn append_sent_copy(account: &StoredAccount, raw: &[u8]) -> MailResult<()> {
    let (mut session, _) = imap_session(account)?;
    let folders = mailbox_infos(&mut session)?;
    let folder = match resolve_sent_folder(&folders) {
        SentFolderResolution::Existing(folder) => folder,
        SentFolderResolution::Create(folder) => {
            session.create(&folder).map_err(MailError::transport)?;
            folder
        }
    };
    session
        .append_with_flags(&folder, raw, &[imap::types::Flag::Seen])
        .map_err(MailError::transport)?;
    let _ = session.logout();
    Ok(())
}

fn should_append_sent_copy(provider: Provider) -> bool {
    // Gmail SMTP already files accepted mail in Sent; an IMAP append duplicates it.
    !matches!(provider, Provider::GmailImap)
}

fn smtp_response_is_rejection(status: Option<u16>) -> bool {
    matches!(status, Some(400..=599))
}

fn smtp_error(error: lettre::transport::smtp::Error) -> MailError {
    // Explicit negative SMTP replies are definite protocol rejections, so every
    // 4xx/5xx response is definite; client, network, TLS and timeout failures
    // remain uncertain transport outcomes.
    if smtp_response_is_rejection(error.status().map(u16::from)) {
        MailError::rejected(error)
    } else {
        MailError::transport(error)
    }
}

fn smtp_transport(account: &StoredAccount) -> MailResult<AsyncSmtpTransport<Tokio1Executor>> {
    let (_, _, host, port) = ProviderPresets::account_settings(account)?;
    let username = account
        .credentials
        .username
        .clone()
        .unwrap_or_else(|| account.account.email.clone());
    let password = account
        .credentials
        .password
        .clone()
        .ok_or_else(|| MailError::InvalidInput("missing SMTP password".into()))?;
    let builder = if port == 465 {
        AsyncSmtpTransport::<Tokio1Executor>::relay(&host).map_err(MailError::transport)?
    } else {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host).map_err(MailError::transport)?
    };
    Ok(builder
        .port(port)
        .credentials(Credentials::new(username, password))
        // Allow delivery to continue when only some recipients are accepted.
        // lettre can tolerate rejected RCPTs, but its final DATA response carries
        // no accepted or rejected recipient breakdown, so Emc² cannot surface a
        // partial-rejection warning without inventing data.
        .allow_partial_recipients(true)
        .timeout(Some(Duration::from_secs(20)))
        .build())
}

type TlsSession = imap::Session<ImapStream>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ImapCopyIdentity {
    uid_validity: u32,
    uid: u32,
}

fn parse_copyuid(response: &[u8], source_uid: u32) -> MailResult<Option<ImapCopyIdentity>> {
    let text = String::from_utf8_lossy(response);
    for line in text.lines() {
        let upper = line.to_ascii_uppercase();
        let Some(start) = upper.find("[COPYUID ") else {
            continue;
        };
        let Some(end) = line[start..].find(']').map(|offset| start + offset) else {
            return Err(MailError::Transport("Invalid COPYUID response.".into()));
        };
        let fields: Vec<&str> = line[start + 9..end].split_whitespace().collect();
        if fields.len() != 3 {
            return Err(MailError::Transport("Invalid COPYUID response.".into()));
        }
        let uid_validity = fields[0]
            .parse::<u32>()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| MailError::Transport("Invalid COPYUID response.".into()))?;
        let source = fields[1]
            .parse::<u32>()
            .ok()
            .filter(|value| *value == source_uid)
            .ok_or_else(|| MailError::Transport("Invalid COPYUID response.".into()))?;
        let uid = fields[2]
            .parse::<u32>()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| MailError::Transport("Invalid COPYUID response.".into()))?;
        let _ = source;
        return Ok(Some(ImapCopyIdentity { uid_validity, uid }));
    }
    Ok(None)
}

fn imap_uid_copy_or_move(
    session: &mut TlsSession,
    capture: &ImapCapture,
    verb: &str,
    uid: u32,
    target: &str,
) -> MailResult<Option<ImapCopyIdentity>> {
    let start = capture.lock().map(|log| log.len()).unwrap_or(0);
    session
        .run_command_and_read_response(format!("UID {verb} {uid} {}", imap_quote(target)))
        .map_err(MailError::transport)?;
    // The crate strips the tagged completion line that carries COPYUID, so
    // the identity is recovered from the raw capture tee instead of the
    // command response.
    let bytes = capture
        .lock()
        .map(|log| log.get(start..).unwrap_or(&[]).to_vec())
        .unwrap_or_default();
    parse_copyuid(&bytes, uid)
}

fn imap_copy_or_move(
    session: &mut TlsSession,
    capture: &ImapCapture,
    uid: u32,
    target: &str,
    atomic_move: bool,
) -> MailResult<Option<ImapCopyIdentity>> {
    if atomic_move {
        imap_uid_copy_or_move(session, capture, "MOVE", uid, target)
    } else {
        imap_uid_copy_or_move(session, capture, "COPY", uid, target)
    }
}

fn imap_has_move(session: &mut TlsSession) -> bool {
    session
        .capabilities()
        .map(|caps| {
            caps.has_str("MOVE") || (caps.has_str("IMAP4rev2") && !caps.has_str("IMAP4rev1"))
        })
        .unwrap_or(false)
}

fn imap_has_uidplus(session: &mut TlsSession) -> bool {
    session
        .capabilities()
        .map(|caps| caps.has_str("UIDPLUS"))
        .unwrap_or(false)
}

fn imap_move(
    session: &mut TlsSession,
    capture: &ImapCapture,
    uid: u32,
    target: &str,
) -> MailResult<()> {
    // COPY + \Deleted + EXPUNGE is never a safe fallback: EXPUNGE can remove
    // unrelated messages in the selected mailbox.
    if !imap_has_move(session) {
        return Err(MailError::Unavailable(
            "This server does not support safe atomic MOVE. Change this email in your provider."
                .into(),
        ));
    }
    imap_copy_or_move(session, capture, uid, target, true).map(|_| ())
}

fn validated_imap_message_id(mail: &Mail) -> MailResult<&str> {
    let Some(message_id) = mail
        .message_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Err(MailError::Conflict(
            "This archived email has no Message-ID. Change it in your provider.".into(),
        ));
    };
    if message_id.len() > 998
        || message_id
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(MailError::Conflict(
            "This archived email has an invalid Message-ID. Move it in your provider.".into(),
        ));
    }
    Ok(message_id)
}

fn envelope_message_id(fetch: &imap::types::Fetch) -> Option<String> {
    fetch
        .envelope()
        .and_then(|envelope| envelope.message_id)
        .map(|value| {
            String::from_utf8_lossy(value)
                .trim()
                .trim_matches(['<', '>'])
                .to_string()
        })
}

fn validate_bound_imap_message(
    session: &mut TlsSession,
    binding: &emc2_core::MailMailbox,
    message_id: &str,
) -> MailResult<u32> {
    let selected = select_mailbox(session, &binding.path)?;
    let validity = binding.uid_validity.parse::<u32>().map_err(|_| {
        MailError::Conflict(
            "This archived email has no confirmed mailbox binding. Change it in your provider."
                .into(),
        )
    })?;
    if selected.uid_validity != Some(validity) {
        return Err(MailError::Conflict(
            "This archived email has no confirmed mailbox binding. Change it in your provider."
                .into(),
        ));
    }
    let uid = u32::try_from(binding.uid)
        .ok()
        .filter(|uid| *uid > 0)
        .ok_or_else(|| {
            MailError::Conflict(
                "Could not identify this archived email. Move it in your provider.".into(),
            )
        })?;
    let fetched = session
        .uid_fetch(uid.to_string(), "(UID ENVELOPE)")
        .map_err(MailError::transport)?;
    let Some(metadata) = fetched.iter().find(|fetch| fetch.uid == Some(uid)) else {
        return Err(MailError::Conflict(
            "Could not identify this archived email. Change it in your provider.".into(),
        ));
    };
    if envelope_message_id(metadata).as_deref() != Some(message_id) {
        return Err(MailError::Conflict(
            "Could not identify this archived email. Change it in your provider.".into(),
        ));
    }
    Ok(uid)
}

fn validate_operation_uid(
    session: &mut TlsSession,
    mailbox: &imap::types::Mailbox,
    mail: &Mail,
) -> MailResult<u32> {
    if mail.archived
        && let Some(binding) = mail.mailbox.as_ref()
    {
        let message_id = validated_imap_message_id(mail)?;
        return validate_bound_imap_message(session, binding, message_id);
    }
    let uid = validate_uid(mailbox, mail)?;
    if let Some(message_id) = mail.message_id.as_deref() {
        let fetched = session
            .uid_fetch(uid.to_string(), "(UID ENVELOPE)")
            .map_err(MailError::transport)?;
        let Some(metadata) = fetched.iter().find(|fetch| fetch.uid == Some(uid)) else {
            return Err(MailError::Conflict(
                "Email identity changed. It was not moved.".into(),
            ));
        };
        if envelope_message_id(metadata).as_deref()
            != Some(message_id.trim().trim_matches(['<', '>']))
        {
            return Err(MailError::Conflict(
                "Email identity changed. It was not moved.".into(),
            ));
        }
    }
    Ok(uid)
}

fn imap_quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn imap_date(at: i64, offset_days: i64) -> MailResult<String> {
    let date = chrono::DateTime::from_timestamp_millis(at)
        .ok_or_else(|| MailError::InvalidInput("search date is unavailable".into()))?
        .date_naive()
        + chrono::Duration::days(offset_days);
    Ok(date.format("%d-%b-%Y").to_string())
}

pub fn imap_search_query(plan: &ProviderSearchPlan) -> MailResult<(String, Vec<&'static str>)> {
    let narrowed: Vec<&'static str> = plan
        .device_only
        .iter()
        .map(|term| match term {
            emc2_core::DeviceOnlySearchTerm::Account => "account:",
            emc2_core::DeviceOnlySearchTerm::Pinned => "is:pinned",
        })
        .collect();
    let mut parts = Vec::new();
    for term in &plan.terms {
        match term {
            ProviderSearchTerm::Read { read } => {
                parts.push(if *read {
                    "SEEN".into()
                } else {
                    "UNSEEN".into()
                });
            }
            ProviderSearchTerm::Date { edge, at } => {
                parts.push(match edge {
                    emc2_core::ProviderDateEdge::After => format!("SINCE {}", imap_date(*at, -1)?),
                    emc2_core::ProviderDateEdge::Before => format!("BEFORE {}", imap_date(*at, 1)?),
                });
            }
            ProviderSearchTerm::Text {
                field,
                value,
                exclude,
            } => {
                let value = imap_quote(value);
                let matched = match field {
                    ProviderTextField::Any => format!("TEXT {value}"),
                    ProviderTextField::From => format!("FROM {value}"),
                    ProviderTextField::Subject => format!("SUBJECT {value}"),
                    ProviderTextField::Body => format!("BODY {value}"),
                    ProviderTextField::To => format!("OR TO {value} CC {value}"),
                };
                parts.push(if *exclude {
                    format!("NOT {matched}")
                } else {
                    matched
                });
            }
        }
    }
    if parts.is_empty() {
        return Err(MailError::InvalidInput(
            "Add a search term the provider can match.".into(),
        ));
    }
    Ok((parts.join(" "), narrowed))
}

pub struct ImapSmtpTransport;
impl ImapSmtpTransport {
    pub fn new() -> Self {
        Self
    }
}
impl Default for ImapSmtpTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl MailTransport for ImapSmtpTransport {
    fn validate_account<'a>(&'a self, account: &'a StoredAccount) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let imap_account = account.clone();
            tokio::task::spawn_blocking(move || {
                let (mut session, _) = imap_session(&imap_account)?;
                select_mailbox(&mut session, "INBOX")?;
                let _ = session.logout();
                Ok::<(), MailError>(())
            })
            .await
            .map_err(|_| MailError::Join)??;

            if !smtp_transport(account)?
                .test_connection()
                .await
                .map_err(smtp_error)?
            {
                return Err(MailError::Unavailable(
                    "SMTP server did not accept the connection".into(),
                ));
            }
            Ok(())
        })
    }

    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            let account = account.clone();
            tokio::task::spawn_blocking(move || {
                let (mut session, _) = imap_session(&account)?;
                let mailbox = select_mailbox(&mut session, "INBOX")?;
                let validity = mailbox
                    .uid_validity
                    .ok_or_else(|| MailError::Unavailable("IMAP UIDVALIDITY unavailable".into()))?;
                if mailbox.exists == 0 {
                    let _ = session.logout();
                    return Ok(Vec::new());
                }
                let metadata = session
                    .uid_fetch("1:*", "(UID FLAGS RFC822.SIZE)")
                    .map_err(MailError::transport)?;
                let mut rows: Vec<_> = metadata
                    .iter()
                    .filter_map(|fetch| fetch.uid.map(|uid| (uid, fetch.size.unwrap_or(0))))
                    .collect();
                rows.sort_unstable();
                rows.reverse();
                rows.truncate(limit.max(1));
                if rows.is_empty() {
                    let _ = session.logout();
                    return Ok(Vec::new());
                }
                let ordinary: Vec<u32> = rows
                    .iter()
                    .filter(|(_, size)| *size as usize <= RAW_MAIL_LIMIT)
                    .map(|(uid, _)| *uid)
                    .collect();
                let mut output = Vec::new();
                for (uid, _size) in rows
                    .iter()
                    .filter(|(_, size)| *size as usize > RAW_MAIL_LIMIT)
                {
                    let metadata = session
                        .uid_fetch(uid.to_string(), "(UID FLAGS ENVELOPE BODYSTRUCTURE)")
                        .map_err(MailError::transport)?;
                    let Some(fetch) = metadata.iter().find(|fetch| fetch.uid == Some(*uid)) else {
                        return Err(MailError::Transport("incomplete IMAP metadata read".into()));
                    };
                    let mut mail =
                        recover_imap_metadata(&account, &format!("{validity}:{uid}"), fetch)?;
                    mail.mailbox = Some(emc2_core::MailMailbox {
                        path: "INBOX".into(),
                        uid_validity: validity.to_string(),
                        uid: u64::from(*uid),
                    });
                    output.push(mail);
                }
                if ordinary.is_empty() {
                    let _ = session.logout();
                    return Ok(output);
                }
                let uid_set = ordinary
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let fetched = session
                    .uid_fetch(uid_set.as_str(), "(UID FLAGS BODY.PEEK[])")
                    .map_err(MailError::transport)?;
                let mut fetched_rows: Vec<_> = fetched
                    .iter()
                    .filter_map(|fetch| fetch.uid.map(|uid| (uid, fetch)))
                    .collect();
                fetched_rows.sort_by_key(|(uid, _)| *uid);
                fetched_rows.reverse();
                for (uid, fetch) in fetched_rows {
                    let Some(raw) = fetch.body() else { continue };
                    let mut mail = parse_raw_message(
                        raw,
                        &account.account.id,
                        &format!("{validity}:{uid}"),
                        Some("received"),
                    )?;
                    mail.unread = !fetch
                        .flags()
                        .iter()
                        .any(|flag| matches!(flag, imap::types::Flag::Seen));
                    mail.mailbox = Some(emc2_core::MailMailbox {
                        path: "INBOX".into(),
                        uid_validity: validity.to_string(),
                        uid: u64::from(uid),
                    });
                    output.push(mail);
                }
                let _ = session.logout();
                Ok(output)
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }
    fn sync_sent<'a>(
        &'a self,
        account: &'a StoredAccount,
        bound: usize,
    ) -> BoxFuture<'a, MailResult<SentImport>> {
        Box::pin(async move {
            if !(1..=100).contains(&bound) {
                return Err(MailError::InvalidInput(
                    "Sent import bound must be between 1 and 100.".into(),
                ));
            }
            let account = account.clone();
            tokio::task::spawn_blocking(move || {
                let (mut session, _) = imap_session(&account)?;
                let result = (|| {
                    let folders = mailbox_infos(&mut session)?;
                    let capabilities = session.capabilities().map_err(MailError::transport)?;
                    let has_special_use =
                        capabilities.has_str("SPECIAL-USE") || capabilities.has_str("IMAP4rev2");
                    let path = unique_sent_import_folder(&folders, has_special_use)?;
                    let mailbox = session.examine(&path).map_err(MailError::transport)?;
                    let uid_validity =
                        mailbox
                            .uid_validity
                            .filter(|value| *value > 0)
                            .ok_or_else(|| {
                                MailError::Unavailable(
                                    "Sent mailbox identity is unavailable.".into(),
                                )
                            })?;
                    let uid_next = mailbox.uid_next;
                    let encoded_path =
                        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(path.as_bytes());
                    let mut messages = Vec::new();
                    if mailbox.exists > 0 {
                        let start = mailbox
                            .exists
                            .saturating_sub(bound as u32)
                            .saturating_add(1)
                            .max(1);
                        let range = format!("{start}:*");
                        let query = format!("(UID FLAGS BODY.PEEK[]<0.{}>)", RAW_MAIL_LIMIT + 1);
                        let fetched = session
                            .fetch(range, query.as_str())
                            .map_err(MailError::transport)?;
                        for fetch in fetched.iter() {
                            let Some(uid) = fetch.uid.filter(|uid| *uid > 0) else {
                                return Err(MailError::rejected(
                                    "Sent email source or identity is unavailable.",
                                ));
                            };
                            let Some(raw) = fetch.body() else {
                                return Err(MailError::rejected(
                                    "Sent email source or identity is unavailable.",
                                ));
                            };
                            if messages.len() >= bound {
                                return Err(MailError::rejected(
                                    "Sent email source or identity is unavailable.",
                                ));
                            }
                            let remote_id = format!("sent:{encoded_path}:{uid_validity}:{uid}");
                            if messages
                                .iter()
                                .any(|mail: &Mail| mail.remote_id == remote_id)
                            {
                                return Err(MailError::rejected(
                                    "Sent mailbox changed during retrieval.",
                                ));
                            }
                            let mut mail = parse_raw_message(
                                raw,
                                &account.account.id,
                                &remote_id,
                                Some("sent"),
                            )?;
                            mail.direction = Some(MailDirection::Sent);
                            mail.unread = !fetch
                                .flags()
                                .iter()
                                .any(|flag| matches!(flag, imap::types::Flag::Seen));
                            mail.mailbox = Some(emc2_core::MailMailbox {
                                path: path.clone(),
                                uid_validity: uid_validity.to_string(),
                                uid: u64::from(uid),
                            });
                            messages.push(mail);
                        }
                    }
                    let final_mailbox = session.examine(&path).map_err(MailError::transport)?;
                    if final_mailbox.exists != mailbox.exists
                        || final_mailbox.uid_validity != Some(uid_validity)
                        || final_mailbox.uid_next != uid_next
                        || messages.len()
                            != usize::try_from(mailbox.exists)
                                .unwrap_or(usize::MAX)
                                .min(bound)
                    {
                        return Err(MailError::rejected(
                            "Sent mailbox changed during retrieval.",
                        ));
                    }
                    Ok(SentImport {
                        truncated: mailbox.exists as usize > bound,
                        messages,
                    })
                })();
                let _ = session.logout();
                result
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }

    fn search_provider<'a>(
        &'a self,
        account: &'a StoredAccount,
        plan: ProviderSearchPlan,
        limit: usize,
        known: ProviderSearchKnown,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, MailResult<ProviderSearchFetch>> {
        Box::pin(async move {
            let account = account.clone();
            tokio::task::spawn_blocking(move || {
                let (query, narrowed) = imap_search_query(&plan)?;
                provider_search_cancelled(&cancel)?;
                let (mut session, _) = imap_session(&account)?;
                let result = (|| {
                    let folders = mailbox_infos(&mut session)?;
                    let declared = |attribute: &str| {
                        let matches: Vec<&MailboxInfo> = folders
                            .iter()
                            .filter(|folder| {
                                folder.selectable()
                                    && folder.has_attribute(attribute)
                                    && !folder.name.eq_ignore_ascii_case("INBOX")
                            })
                            .collect();
                        (matches.len() == 1).then(|| matches[0].name.clone())
                    };
                    let roles: Vec<(ProviderSearchMailbox, &str)> =
                        if account.account.provider == Provider::GmailImap {
                            vec![(ProviderSearchMailbox::All, "\\all")]
                        } else {
                            vec![
                                (ProviderSearchMailbox::Archive, "\\archive"),
                                (ProviderSearchMailbox::Sent, "\\sent"),
                            ]
                        };
                    let boxes: Vec<(ProviderSearchMailbox, String)> = roles
                        .into_iter()
                        .filter_map(|(role, attribute)| {
                            declared(attribute).map(|path| (role, path))
                        })
                        .collect();
                    if boxes.is_empty() {
                        return Err(MailError::Unavailable(
                            "This account declares no archive or Sent folder to search.".into(),
                        ));
                    }
                    let mut messages = Vec::new();
                    let mut examined = 0usize;
                    let mut complete = true;
                    let mut searched = Vec::new();
                    let mut seen_message_ids = HashSet::new();
                    for (role, path) in boxes {
                        if examined >= limit {
                            complete = false;
                            break;
                        }
                        provider_search_cancelled(&cancel)?;
                        let mailbox = select_mailbox(&mut session, &path)?;
                        let validity = mailbox
                            .uid_validity
                            .ok_or_else(|| {
                                MailError::Unavailable("IMAP UIDVALIDITY unavailable".into())
                            })?
                            .to_string();
                        searched.push(role);
                        let found = session.uid_search(&query).map_err(MailError::transport)?;
                        let mut newest: Vec<u32> =
                            found.into_iter().filter(|uid| *uid > 0).collect();
                        newest.sort_unstable_by(|a, b| b.cmp(a));
                        let remaining = limit - examined;
                        let chosen: Vec<u32> = newest.iter().copied().take(remaining).collect();
                        if chosen.len() < newest.len() {
                            complete = false;
                        }
                        examined += chosen.len();
                        let prefix = if role == ProviderSearchMailbox::Sent {
                            "sent"
                        } else {
                            "mailbox"
                        };
                        let encoded_path = base64::engine::general_purpose::URL_SAFE_NO_PAD
                            .encode(path.as_bytes());
                        let remote_id =
                            |uid: u32| format!("{prefix}:{encoded_path}:{validity}:{uid}");
                        let mut wanted = Vec::new();
                        for chunk in chosen.chunks(50) {
                            provider_search_cancelled(&cancel)?;
                            if chunk.is_empty() {
                                continue;
                            }
                            let set = chunk
                                .iter()
                                .map(u32::to_string)
                                .collect::<Vec<_>>()
                                .join(",");
                            let fetched = session
                                .uid_fetch(set, "(UID ENVELOPE)")
                                .map_err(MailError::transport)?;
                            for fetch in fetched.iter() {
                                let Some(uid) = fetch.uid else { continue };
                                if !chunk.contains(&uid) {
                                    continue;
                                }
                                let message_id = fetch
                                    .envelope()
                                    .and_then(|envelope| envelope.message_id)
                                    .map(|value| {
                                        String::from_utf8_lossy(value)
                                            .trim()
                                            .trim_matches(['<', '>'])
                                            .to_string()
                                    })
                                    .filter(|value| !value.is_empty());
                                let id = format!("{}:{}", account.account.id, remote_id(uid));
                                if known(&id, message_id.as_deref())
                                    || message_id
                                        .as_ref()
                                        .is_some_and(|value| seen_message_ids.contains(value))
                                {
                                    continue;
                                }
                                if let Some(value) = &message_id {
                                    seen_message_ids.insert(value.clone());
                                }
                                wanted.push(uid);
                            }
                        }
                        for chunk in wanted.chunks(10) {
                            provider_search_cancelled(&cancel)?;
                            let set = chunk
                                .iter()
                                .map(u32::to_string)
                                .collect::<Vec<_>>()
                                .join(",");
                            let fetched = session
                                .uid_fetch(set, "(UID FLAGS BODY.PEEK[])")
                                .map_err(MailError::transport)?;
                            for fetch in fetched.iter() {
                                let Some(uid) = fetch.uid else { continue };
                                if !chunk.contains(&uid) {
                                    continue;
                                }
                                let Some(raw) = fetch.body() else {
                                    return Err(MailError::Transport(
                                        "Email source or identity is unavailable.".into(),
                                    ));
                                };
                                let direction =
                                    (role == ProviderSearchMailbox::Sent).then_some("sent");
                                let mut mail = parse_raw_message(
                                    raw,
                                    &account.account.id,
                                    &remote_id(uid),
                                    direction,
                                )?;
                                mail.unread = !fetch
                                    .flags()
                                    .iter()
                                    .any(|flag| matches!(flag, imap::types::Flag::Seen));
                                mail.mailbox = Some(emc2_core::MailMailbox {
                                    path: path.clone(),
                                    uid_validity: validity.clone(),
                                    uid: u64::from(uid),
                                });
                                messages.push(mail);
                            }
                        }
                    }
                    Ok(ProviderSearchFetch {
                        messages,
                        examined,
                        complete,
                        narrowed,
                        mailboxes: searched,
                    })
                })();
                let _ = session.logout();
                result
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }

    fn retrieve_attachment<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        file: &'a MailAttachment,
    ) -> BoxFuture<'a, MailResult<Vec<u8>>> {
        Box::pin(async move {
            const ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
            if file.size_is_estimate != Some(true) && file.size > ATTACHMENT_BYTES {
                return Err(MailError::InvalidInput(
                    "Download supports attachments up to 25 MiB.".into(),
                ));
            }
            let (account, mail, file) = (account.clone(), mail.clone(), file.clone());
            tokio::task::spawn_blocking(move || {
                let (validity, uid) = imap_download_ids(&mail)?;
                let mailbox_name = mail
                    .mailbox
                    .as_ref()
                    .map(|mailbox| mailbox.path.clone())
                    .unwrap_or_else(|| "INBOX".into());
                let (mut session, _) = imap_session(&account)?;
                let result = (|| {
                    let selected = select_mailbox(&mut session, &mailbox_name)?;
                    if selected.uid_validity != Some(validity) {
                        return Err(MailError::Conflict(
                            "Mailbox identifiers changed. Sync before downloading.".into(),
                        ));
                    }
                    let fetched = session
                        .uid_fetch(uid.to_string(), "(UID ENVELOPE BODYSTRUCTURE)")
                        .map_err(MailError::transport)?;
                    let Some(metadata) = fetched.iter().find(|fetch| fetch.uid == Some(uid)) else {
                        return Err(MailError::rejected("Email identity changed."));
                    };
                    if let Some(expected) = &mail.message_id {
                        let actual = metadata
                            .envelope()
                            .and_then(|envelope| envelope.message_id)
                            .map(|value| {
                                String::from_utf8_lossy(value)
                                    .trim()
                                    .trim_matches(['<', '>'])
                                    .to_string()
                            });
                        if actual.as_deref() != Some(expected.as_str()) {
                            return Err(MailError::rejected("Email identity changed."));
                        }
                    }
                    let mut files = Vec::new();
                    let mut nodes = 0usize;
                    let structure = metadata.bodystructure().ok_or(MailError::Parse)?;
                    collect_imap_attachments(
                        &account.account.id,
                        &mail.remote_id,
                        structure,
                        &mut Vec::new(),
                        0,
                        &mut nodes,
                        &mut files,
                    )?;
                    let matches: Vec<_> = files
                        .iter()
                        .filter(|part| {
                            part.filename == file.filename
                                && file
                                    .remote_part
                                    .as_ref()
                                    .is_none_or(|remote| Some(remote) == part.remote_part.as_ref())
                        })
                        .collect();
                    if matches.len() != 1 {
                        return Err(MailError::rejected(
                            "Attachment part identity is ambiguous. Sync before downloading.",
                        ));
                    }
                    let part_id = matches[0]
                        .remote_part
                        .clone()
                        .ok_or_else(|| MailError::rejected("Attachment part is unavailable."))?;
                    let section = session
                        .uid_fetch(uid.to_string(), format!("(UID BODY.PEEK[{part_id}])"))
                        .map_err(MailError::transport)?;
                    let Some(fetch) = section.iter().find(|fetch| fetch.uid == Some(uid)) else {
                        return Err(MailError::rejected(
                            "Attachment part is no longer available. Sync before downloading.",
                        ));
                    };
                    let path_parts: MailResult<Vec<u32>> = part_id
                        .split('.')
                        .map(|part| {
                            part.parse::<u32>()
                                .map_err(|_| MailError::InvalidInput("invalid IMAP part".into()))
                        })
                        .collect();
                    let path = imap_proto::types::SectionPath::Part(path_parts?, None);
                    let encoded = fetch.section(&path).ok_or_else(|| {
                        MailError::rejected(
                            "Attachment part is no longer available. Sync before downloading.",
                        )
                    })?;
                    let encoding = imap_part_encoding(structure, &mut Vec::new(), &part_id)
                        .ok_or(MailError::Parse)?;
                    let bytes = decode_imap_part(encoded, &encoding)?;
                    if file.size_is_estimate != Some(true) && bytes.len() as u64 != file.size {
                        return Err(MailError::rejected("Attachment size changed."));
                    }
                    if let Some(index) = file.source_index {
                        let mut digest = Sha256::new();
                        digest.update(
                            format!("{}:{}:{index}:", account.account.id, mail.remote_id)
                                .as_bytes(),
                        );
                        digest.update(&bytes);
                        if format!("{:x}", digest.finalize()) != file.id {
                            return Err(MailError::rejected("Attachment identity changed."));
                        }
                    }
                    Ok(bytes)
                })();
                let _ = session.logout();
                result
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }

    fn retrieve_attachment_stream<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        file: &'a MailAttachment,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, MailResult<AttachmentByteStream>> {
        Box::pin(async move {
            const ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
            if file.size_is_estimate != Some(true) && file.size > ATTACHMENT_BYTES {
                return Err(MailError::InvalidInput(
                    "Download supports attachments up to 25 MiB.".into(),
                ));
            }
            if cancel.load(Ordering::SeqCst) {
                return Err(MailError::Cancelled);
            }
            let (validation_account, validation_mail, validation_file) =
                (account.clone(), mail.clone(), file.clone());
            let validation_cancel = Arc::clone(&cancel);
            let mut validation = tokio::task::spawn_blocking(move || {
                validate_imap_attachment_part(
                    &validation_account,
                    &validation_mail,
                    &validation_file,
                    validation_cancel,
                )
            });
            let (validity, uid, mailbox, part_id, encoding) = tokio::select! {
                result = &mut validation => result.map_err(|_| MailError::Join)??,
                _ = async {
                    loop {
                        if cancel.load(Ordering::SeqCst) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                } => {
                    return Err(MailError::Cancelled);
                }
            };
            if cancel.load(Ordering::SeqCst) {
                return Err(MailError::Cancelled);
            }
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let download_account = account.clone();
            let download_file = file.clone();
            let download_cancel = Arc::clone(&cancel);
            std::thread::spawn(move || {
                let result = (|| -> MailResult<()> {
                    let finished = Arc::new(AtomicBool::new(false));
                    let (mut imap, _cancel_tcp) = ManualImap::connect(
                        &download_account,
                        Arc::clone(&download_cancel),
                        Arc::clone(&finished),
                    )?;
                    let result = (|| {
                        imap.examine(&mailbox, validity)?;
                        let mut decoder = ImapTransferDecoder::new(&encoding)?;
                        let bytes =
                            imap.stream_part(uid, &part_id, &mut decoder, &download_cancel, &tx)?;
                        if download_file.size_is_estimate != Some(true)
                            && bytes != download_file.size
                        {
                            return Err(MailError::rejected("Attachment size changed."));
                        }
                        if download_cancel.load(Ordering::SeqCst) {
                            return Err(MailError::Cancelled);
                        }
                        let _ = imap.command("LOGOUT");
                        Ok(())
                    })();
                    finished.store(true, Ordering::SeqCst);
                    result
                })();
                if let Err(error) = result {
                    let error = if download_cancel.load(Ordering::SeqCst) {
                        MailError::Cancelled
                    } else {
                        error
                    };
                    let _ = tx.send(Err(error));
                }
            });
            Ok(Box::pin(async_stream::try_stream! {
                while let Some(item) = rx.recv().await {
                    yield item?;
                }
            }) as AttachmentByteStream)
        })
    }

    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<RemoteMoveIdentity>> {
        Box::pin(async move {
            let (account, mail) = (account.clone(), mail.clone());
            tokio::task::spawn_blocking(move || {
                let (mut session, capture) = imap_session(&account)?;
                let selected =
                    select_mailbox(&mut session, &mailbox_for_operation(&mail, "INBOX"))?;
                let uid = validate_operation_uid(&mut session, &selected, &mail)?;
                let folders = mailbox_infos(&mut session)?;
                let google_imap = account.account.provider == Provider::GmailImap;
                let attribute = if google_imap { "\\all" } else { "\\archive" };
                let declared = unique_declared_mailbox(&folders, attribute);
                let target = match declared.or_else(|| (!google_imap).then(|| "Archive".to_string())) {
                    Some(target) => target,
                    None => {
                        return Err(MailError::Unavailable(
                            "Gmail All Mail is unavailable. Enable it in IMAP before archiving.".into(),
                        ));
                    }
                };
                if !imap_has_move(&mut session) {
                    return Err(MailError::Unavailable(
                        "This server does not support safe Archive. Archive this email in your provider.".into(),
                    ));
                }
                if !folders.iter().any(|folder| folder.name == target) {
                    session.create(&target).map_err(MailError::transport)?;
                }
                let moved = imap_copy_or_move(&mut session, &capture, uid, &target, true)?;
                let binding = moved.map(|identity| emc2_core::MailMailbox {
                    path: target.clone(),
                    uid_validity: identity.uid_validity.to_string(),
                    uid: u64::from(identity.uid),
                });
                let _ = session.logout();
                Ok(RemoteMoveIdentity {
                    remote_id: None,
                    mailbox: binding,
                })
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }
    fn set_unread_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let (account, mail) = (account.clone(), mail.clone());
            tokio::task::spawn_blocking(move || {
                let (mut session, _) = imap_session(&account)?;
                let selected =
                    select_mailbox(&mut session, &mailbox_for_operation(&mail, "INBOX"))?;
                let uid = validate_operation_uid(&mut session, &selected, &mail)?;
                if !seen_store_preflight(&selected, unread) {
                    return Err(could_not_mark_read_error(unread, false));
                }
                session
                    .uid_store(
                        uid.to_string(),
                        if unread {
                            "-FLAGS (\\Seen)"
                        } else {
                            "+FLAGS (\\Seen)"
                        },
                    )
                    .map_err(|_| could_not_mark_read_error(unread, false))?;
                let _ = session.logout();
                Ok(())
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }

    fn set_unread_remote_batch<'a>(
        &'a self,
        account: &'a StoredAccount,
        mails: &'a [Mail],
        unread: bool,
    ) -> BoxFuture<'a, UnreadBatchResult> {
        Box::pin(async move {
            let (account, mails) = (account.clone(), mails.to_vec());
            let join_unknown: Vec<String> = mails.iter().map(|mail| mail.id.clone()).collect();
            tokio::task::spawn_blocking(move || {
                let parsed: Vec<Option<(String, u32)>> = mails.iter().map(imap_batch_uid).collect();
                let eligible: Vec<(usize, String, u32)> = parsed
                    .iter()
                    .enumerate()
                    .filter_map(|(index, parts)| {
                        parts
                            .as_ref()
                            .map(|(validity, uid)| (index, validity.clone(), *uid))
                    })
                    .collect();
                let initially_untouchable: Vec<String> = parsed
                    .iter()
                    .enumerate()
                    .filter(|(_, parts)| parts.is_none())
                    .map(|(index, _)| mails[index].id.clone())
                    .collect();
                let initially_attempted: Vec<String> = eligible
                    .iter()
                    .map(|(index, _, _)| mails[*index].id.clone())
                    .collect();
                let (mut session, _) = match imap_session(&account) {
                    Ok(session) => session,
                    Err(error) => {
                        return Err(UnreadBatchFailure {
                            error,
                            untouched_mail_ids: initially_untouchable,
                            unknown_mail_ids: initially_attempted,
                        });
                    }
                };
                let result = (|| {
                    let selected = match select_mailbox(&mut session, "INBOX") {
                        Ok(selected) => selected,
                        Err(error) => {
                            return Err(UnreadBatchFailure {
                                error,
                                untouched_mail_ids: initially_untouchable.clone(),
                                unknown_mail_ids: initially_attempted.clone(),
                            });
                        }
                    };
                    let current_validity =
                        selected.uid_validity.map(|validity| validity.to_string());
                    let mut untouched = initially_untouchable.clone();
                    let mut candidates = Vec::new();
                    for (index, validity, uid) in &eligible {
                        if current_validity.as_ref() == Some(validity) {
                            candidates.push((*index, *uid));
                        } else {
                            untouched.push(mails[*index].id.clone());
                        }
                    }
                    if candidates.is_empty() {
                        return Ok(UnreadBatchOutcome {
                            untouched_mail_ids: untouched,
                        });
                    }
                    if !seen_store_preflight(&selected, unread) {
                        return Err(UnreadBatchFailure {
                            error: could_not_mark_read_error(unread, true),
                            untouched_mail_ids: untouched,
                            unknown_mail_ids: candidates
                                .iter()
                                .map(|(index, _)| mails[*index].id.clone())
                                .collect(),
                        });
                    }
                    let set = candidates
                        .iter()
                        .map(|(_, uid)| uid.to_string())
                        .collect::<Vec<_>>()
                        .join(",");
                    match session.uid_store(
                        set,
                        if unread {
                            "-FLAGS (\\Seen)"
                        } else {
                            "+FLAGS (\\Seen)"
                        },
                    ) {
                        Ok(_) => Ok(UnreadBatchOutcome {
                            untouched_mail_ids: untouched,
                        }),
                        Err(_) => Err(UnreadBatchFailure {
                            error: could_not_mark_read_error(unread, true),
                            untouched_mail_ids: untouched,
                            unknown_mail_ids: candidates
                                .iter()
                                .map(|(index, _)| mails[*index].id.clone())
                                .collect(),
                        }),
                    }
                })();
                let _ = session.logout();
                result
            })
            .await
            .map_err(|_| UnreadBatchFailure {
                error: MailError::Join,
                untouched_mail_ids: Vec::new(),
                unknown_mail_ids: join_unknown,
            })?
        })
    }

    fn restore_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<RemoteMoveIdentity>> {
        Box::pin(async move {
            let (account, mail) = (account.clone(), mail.clone());
            tokio::task::spawn_blocking(move || {
                let Some(binding) = mail.mailbox.as_ref() else {
                    return Err(MailError::Conflict(
                        "archive mailbox identity unavailable; sync before restoring".into(),
                    ));
                };
                let message_id = validated_imap_message_id(&mail)?;
                let (mut session, capture) = imap_session(&account)?;
                let uid = validate_bound_imap_message(&mut session, binding, message_id)?;
                let gmail_copy = account.account.provider == Provider::GmailImap;
                if (!gmail_copy && !imap_has_move(&mut session)) || !imap_has_uidplus(&mut session) {
                    return Err(MailError::Unavailable(
                        "This server does not support safe Move to Inbox with confirmed identifiers. Move it in your provider.".into(),
                    ));
                }
                let moved = imap_copy_or_move(&mut session, &capture, uid, "INBOX", !gmail_copy)?;
                let Some(identity) = moved else {
                    return Err(MailError::Conflict(
                        "Email moved to Inbox, but its new identifiers are unavailable. Sync before changing it again.".into(),
                    ));
                };
                let _ = session.logout();
                Ok(RemoteMoveIdentity {
                    remote_id: Some(format!("{}:{}", identity.uid_validity, identity.uid)),
                    mailbox: None,
                })
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }
    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            let (account, mail) = (account.clone(), mail.clone());
            tokio::task::spawn_blocking(move || {
                let (mut session, capture) = imap_session(&account)?;
                let selected =
                    select_mailbox(&mut session, &mailbox_for_operation(&mail, "INBOX"))?;
                let uid = validate_operation_uid(&mut session, &selected, &mail)?;
                let folders = mailbox_infos(&mut session)?;
                let target = unique_declared_mailbox(&folders, "\\trash").ok_or_else(|| {
                    MailError::Unavailable(
                        "A unique Trash folder is unavailable. Move this email in your provider."
                            .into(),
                    )
                })?;
                let source = mailbox_for_operation(&mail, "INBOX");
                if target == source || target.eq_ignore_ascii_case("INBOX") {
                    return Err(MailError::Unavailable(
                        "The Trash folder is unsafe. Move this email in your provider.".into(),
                    ));
                }
                imap_move(&mut session, &capture, uid, &target)?;
                let _ = session.logout();
                Ok(())
            })
            .await
            .map_err(|_| MailError::Join)?
        })
    }
    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> BoxFuture<'a, MailResult<SendResult>> {
        Box::pin(async move {
            let prepared = build_message(account, draft)?;
            let message_id = prepared
                .message
                .headers()
                .get_raw("Message-ID")
                .map(|v| v.to_string());
            smtp_transport(account)?
                .send_raw(&prepared.envelope, &prepared.smtp_raw)
                .await
                .map_err(smtp_error)?;
            let warning = if should_append_sent_copy(account.account.provider) {
                let account_copy = account.clone();
                let raw = prepared.smtp_raw.clone();
                match tokio::task::spawn_blocking(move || append_sent_copy(&account_copy, &raw))
                    .await
                {
                    Ok(Ok(())) => None,
                    Ok(Err(error)) => Some(error.to_string()),
                    Err(_) => Some("Sent-copy append task did not finish".into()),
                }
            } else {
                None
            };
            Ok(SendResult {
                message_id,
                sent_copy_warning: warning,
            })
        })
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    scope: Option<String>,
}
#[derive(Deserialize)]
struct GmailList {
    messages: Option<Vec<GmailId>>,
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
}
#[derive(Deserialize)]
struct GmailId {
    id: String,
    #[serde(rename = "threadId")]
    thread_id: Option<String>,
}
#[derive(Deserialize)]
struct GmailMessage {
    id: String,
    #[serde(rename = "threadId")]
    thread_id: Option<String>,
    #[serde(rename = "labelIds")]
    label_ids: Option<Vec<String>>,
    #[serde(rename = "internalDate")]
    internal_date: Option<String>,
    raw: Option<String>,
}

#[derive(Deserialize)]
struct GmailSentMessage {
    id: Option<String>,
    #[serde(rename = "threadId")]
    thread_id: Option<String>,
    #[serde(rename = "labelIds")]
    label_ids: Option<Vec<String>>,
    #[serde(rename = "internalDate")]
    internal_date: Option<String>,
    raw: Option<String>,
}

#[derive(Deserialize)]
struct GmailMetadata {
    id: String,
    #[serde(rename = "threadId")]
    thread_id: Option<String>,
    #[serde(rename = "labelIds")]
    label_ids: Option<Vec<String>>,
    #[serde(rename = "internalDate")]
    internal_date: Option<String>,
    payload: Option<GmailPart>,
}

#[derive(Deserialize)]
struct GmailPart {
    #[serde(rename = "mimeType")]
    mime_type: Option<String>,
    filename: Option<String>,
    headers: Option<Vec<GmailHeader>>,
    body: Option<GmailPartBody>,
    parts: Option<Vec<GmailPart>>,
}

#[derive(Deserialize)]
struct GmailPartBody {
    #[serde(rename = "attachmentId")]
    attachment_id: Option<String>,
    size: Option<u64>,
}

#[derive(Deserialize)]
struct GmailHeader {
    name: Option<String>,
    value: Option<String>,
}

fn gmail_metadata_fields() -> String {
    let mut part = "partId,mimeType,filename,headers,body(attachmentId,size)".to_string();
    for _ in 0..16 {
        part = format!("partId,mimeType,filename,headers,body(attachmentId,size),parts({part})");
    }
    format!("id,threadId,labelIds,internalDate,payload({part})")
}

fn metadata_attachment(
    account_id: &str,
    remote_id: &str,
    attachment_id: &str,
    filename: &str,
    content_type: &str,
    size: u64,
) -> MailAttachment {
    let cleaned: String = filename
        .chars()
        .map(|ch| {
            if ch.is_control() || ch == '\u{7f}' || matches!(ch, '/' | '\\') {
                '_'
            } else {
                ch
            }
        })
        .take(255)
        .collect();
    let valid_type = content_type.len() <= 127
        && content_type.split_once('/').is_some_and(|(kind, sub)| {
            !kind.is_empty()
                && !sub.is_empty()
                && kind
                    .chars()
                    .chain(sub.chars())
                    .all(|ch| ch.is_ascii_alphanumeric() || "!#$&^.+-_".contains(ch))
        });
    let mut digest = Sha256::new();
    digest.update(format!("{account_id}:{remote_id}:gmail:{attachment_id}").as_bytes());
    MailAttachment {
        id: format!("{:x}", digest.finalize()),
        filename: if cleaned.is_empty() {
            "attachment".into()
        } else {
            cleaned
        },
        content_type: if valid_type {
            content_type.to_ascii_lowercase()
        } else {
            "application/octet-stream".into()
        },
        size,
        unavailable: Some(true),
        content_id: None,
        upload_id: None,
        source_index: None,
        remote_part: Some(attachment_id.into()),
        size_is_estimate: None,
        content: None,
    }
}

fn collect_gmail_attachments(
    account_id: &str,
    remote_id: &str,
    part: &GmailPart,
    depth: usize,
    files: &mut Vec<MailAttachment>,
) -> MailResult<()> {
    if depth > 16 || files.len() >= 128 {
        return Err(MailError::ParseLimit);
    }
    if let (Some(filename), Some(body)) = (&part.filename, &part.body)
        && !filename.is_empty()
        && let (Some(attachment_id), Some(size)) = (&body.attachment_id, body.size)
    {
        files.push(metadata_attachment(
            account_id,
            remote_id,
            attachment_id,
            filename,
            part.mime_type
                .as_deref()
                .unwrap_or("application/octet-stream"),
            size,
        ));
    }
    for child in part.parts.as_deref().unwrap_or(&[]) {
        collect_gmail_attachments(account_id, remote_id, child, depth + 1, files)?;
    }
    Ok(())
}

fn safe_metadata_header(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch == '\r' || ch == '\n' || ch == '\0' {
                ' '
            } else {
                ch
            }
        })
        .take(8192)
        .collect()
}

fn metadata_body_source(headers: &[GmailHeader]) -> String {
    const BODY: &str = "Message body was not parsed because the source exceeds the automatic import limit. Attachments can be downloaded separately.";
    let kept = [
        "from",
        "to",
        "cc",
        "reply-to",
        "subject",
        "date",
        "message-id",
        "in-reply-to",
        "references",
    ];
    let mut source = String::new();
    for header in headers
        .iter()
        .filter(|header| {
            header
                .name
                .as_deref()
                .is_some_and(|name| kept.contains(&name.to_ascii_lowercase().as_str()))
        })
        .take(64)
    {
        source.push_str(header.name.as_deref().unwrap_or(""));
        source.push_str(": ");
        source.push_str(&safe_metadata_header(header.value.as_deref().unwrap_or("")));
        source.push_str("\r\n");
    }
    format!("{source}Content-Type: text/plain; charset=utf-8\r\n\r\n{BODY}")
}

fn metadata_body_source_pairs(headers: &[(String, String)]) -> String {
    const BODY: &str = "Message body was not parsed because the source exceeds the automatic import limit. Attachments can be downloaded separately.";
    let kept = [
        "from",
        "to",
        "cc",
        "reply-to",
        "subject",
        "date",
        "message-id",
        "in-reply-to",
        "references",
    ];
    let mut source = String::new();
    for (name, value) in headers
        .iter()
        .filter(|(name, _)| kept.contains(&name.to_ascii_lowercase().as_str()))
        .take(64)
    {
        source.push_str(name);
        source.push_str(": ");
        source.push_str(&safe_metadata_header(value));
        source.push_str("\r\n");
    }
    format!("{source}Content-Type: text/plain; charset=utf-8\r\n\r\n{BODY}")
}

fn imap_metadata_attachment(
    account_id: &str,
    remote_id: &str,
    part_id: &str,
    filename: &str,
    content_type: &str,
    size: u64,
) -> MailAttachment {
    let mut file =
        metadata_attachment(account_id, remote_id, part_id, filename, content_type, size);
    let mut digest = Sha256::new();
    digest.update(format!("{account_id}:{remote_id}:imap:{part_id}").as_bytes());
    file.id = format!("{:x}", digest.finalize());
    file.size_is_estimate = Some(true);
    file
}

fn param_value<'a>(params: Option<&'a [(&'a str, &'a str)]>, wanted: &str) -> Option<&'a str> {
    params?.iter().find_map(|(name, value)| {
        (name.eq_ignore_ascii_case(wanted) && !value.is_empty()).then_some(*value)
    })
}

fn bodystructure_filename<'a>(
    common: &'a imap_proto::types::BodyContentCommon<'a>,
) -> Option<&'a str> {
    common
        .disposition
        .as_ref()
        .and_then(|disposition| param_value(disposition.params.as_deref(), "filename"))
        .or_else(|| param_value(common.ty.params.as_deref(), "name"))
}

#[allow(clippy::too_many_arguments)]
fn collect_imap_attachments(
    account_id: &str,
    remote_id: &str,
    part: &imap_proto::types::BodyStructure<'_>,
    path: &mut Vec<u32>,
    depth: usize,
    nodes: &mut usize,
    files: &mut Vec<MailAttachment>,
) -> MailResult<()> {
    *nodes += 1;
    if depth > 16 || *nodes > 128 || files.len() >= 128 {
        return Err(MailError::ParseLimit);
    }
    match part {
        imap_proto::types::BodyStructure::Multipart { bodies, .. } => {
            for (index, child) in bodies.iter().enumerate() {
                path.push(index as u32 + 1);
                collect_imap_attachments(
                    account_id,
                    remote_id,
                    child,
                    path,
                    depth + 1,
                    nodes,
                    files,
                )?;
                path.pop();
            }
        }
        imap_proto::types::BodyStructure::Basic { common, other, .. }
        | imap_proto::types::BodyStructure::Text { common, other, .. }
        | imap_proto::types::BodyStructure::Message { common, other, .. } => {
            if let Some(filename) = bodystructure_filename(common) {
                if path.is_empty() {
                    path.push(1);
                }
                let part_id = path
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(".");
                let wire = u64::from(other.octets);
                let size = if matches!(
                    other.transfer_encoding,
                    imap_proto::types::ContentEncoding::Base64
                ) {
                    (wire * 3).div_ceil(4)
                } else {
                    wire
                };
                files.push(imap_metadata_attachment(
                    account_id,
                    remote_id,
                    &part_id,
                    filename,
                    &format!("{}/{}", common.ty.ty, common.ty.subtype),
                    size,
                ));
            }
            if let imap_proto::types::BodyStructure::Message { body, .. } = part {
                path.push(1);
                collect_imap_attachments(
                    account_id,
                    remote_id,
                    body,
                    path,
                    depth + 1,
                    nodes,
                    files,
                )?;
                path.pop();
            }
        }
    }
    Ok(())
}

fn lossy_header(value: Option<&[u8]>) -> String {
    value
        .map(|value| String::from_utf8_lossy(value).trim().to_string())
        .unwrap_or_default()
}

fn envelope_addresses(values: Option<&[imap_proto::types::Address<'_>]>) -> String {
    values
        .unwrap_or(&[])
        .iter()
        .filter_map(|address| {
            let mailbox = lossy_header(address.mailbox);
            let host = lossy_header(address.host);
            if mailbox.is_empty() || host.is_empty() {
                return None;
            }
            let email = format!("{mailbox}@{host}");
            let name = lossy_header(address.name);
            Some(if name.is_empty() {
                email
            } else {
                format!("{name} <{email}>")
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImapQuotedPrintableState {
    None,
    Equals,
    Hex(u8),
}

#[derive(Debug)]
enum ImapTransferDecoder {
    Binary,
    Base64 {
        value: u32,
        bits: u8,
        symbols: u8,
    },
    QuotedPrintable {
        state: ImapQuotedPrintableState,
        pending_whitespace: Vec<u8>,
        crlf: bool,
    },
}

impl ImapTransferDecoder {
    fn new(encoding: &imap_proto::types::ContentEncoding<'_>) -> MailResult<Self> {
        Ok(match encoding {
            imap_proto::types::ContentEncoding::Base64 => Self::Base64 {
                value: 0,
                bits: 0,
                symbols: 0,
            },
            imap_proto::types::ContentEncoding::QuotedPrintable => Self::QuotedPrintable {
                state: ImapQuotedPrintableState::None,
                pending_whitespace: Vec::new(),
                crlf: false,
            },
            imap_proto::types::ContentEncoding::SevenBit
            | imap_proto::types::ContentEncoding::EightBit
            | imap_proto::types::ContentEncoding::Binary => Self::Binary,
            imap_proto::types::ContentEncoding::Other(_) => {
                return Err(MailError::Unavailable(
                    "This attachment encoding is unsupported.".into(),
                ));
            }
        })
    }

    fn push(&mut self, input: &[u8], finish: bool) -> MailResult<Vec<u8>> {
        match self {
            Self::Binary => {
                if input.len() > 25 * 1024 * 1024 {
                    return Err(MailError::ParseLimit);
                }
                Ok(input.to_vec())
            }
            Self::Base64 {
                value,
                bits,
                symbols,
            } => {
                let mut output = Vec::new();
                for byte in input.iter().copied() {
                    if byte.is_ascii_whitespace() {
                        continue;
                    }
                    if byte == b'=' {
                        match symbols {
                            0 => {}
                            2 | 3 => {
                                *value = 0;
                                *bits = 0;
                                *symbols = 0;
                            }
                            _ => return Err(MailError::Parse),
                        }
                        continue;
                    }
                    let digit = match byte {
                        b'A'..=b'Z' => u32::from(byte - b'A'),
                        b'a'..=b'z' => u32::from(byte - b'a' + 26),
                        b'0'..=b'9' => u32::from(byte - b'0' + 52),
                        b'+' => 62,
                        b'/' => 63,
                        _ => return Err(MailError::Parse),
                    };
                    *value = (*value << 6) | digit;
                    *bits += 6;
                    *symbols = (*symbols + 1) & 3;
                    while *bits >= 8 {
                        *bits -= 8;
                        output.push(((*value >> *bits) & 0xff) as u8);
                        if *bits == 0 {
                            *value = 0;
                        } else {
                            *value &= (1 << *bits) - 1;
                        }
                    }
                }
                let _ = finish;
                Ok(output)
            }
            Self::QuotedPrintable {
                state,
                pending_whitespace,
                crlf,
            } => {
                fn hex(byte: u8) -> Option<u8> {
                    match byte {
                        b'0'..=b'9' => Some(byte - b'0'),
                        b'a'..=b'f' => Some(byte - b'a' + 10),
                        b'A'..=b'F' => Some(byte - b'A' + 10),
                        _ => None,
                    }
                }
                let mut output = Vec::new();
                for byte in input.iter().copied() {
                    match byte {
                        b'=' => {
                            output.append(pending_whitespace);
                            if *state != ImapQuotedPrintableState::None {
                                return Err(MailError::Parse);
                            }
                            *state = ImapQuotedPrintableState::Equals;
                        }
                        b'\r' => {
                            *crlf = true;
                        }
                        b'\n' => {
                            if *state == ImapQuotedPrintableState::Equals {
                                *state = ImapQuotedPrintableState::None;
                            } else {
                                pending_whitespace.clear();
                                output.extend_from_slice(if *crlf { b"\r\n" } else { b"\n" });
                            }
                        }
                        _ => match *state {
                            ImapQuotedPrintableState::None => {
                                if byte.is_ascii_whitespace() {
                                    pending_whitespace.push(byte);
                                } else {
                                    output.append(pending_whitespace);
                                    output.push(byte);
                                }
                            }
                            ImapQuotedPrintableState::Equals => {
                                if let Some(high) = hex(byte) {
                                    *state = ImapQuotedPrintableState::Hex(high);
                                } else if !byte.is_ascii_whitespace() {
                                    return Err(MailError::Parse);
                                }
                            }
                            ImapQuotedPrintableState::Hex(high) => {
                                let Some(low) = hex(byte) else {
                                    return Err(MailError::Parse);
                                };
                                *state = ImapQuotedPrintableState::None;
                                output.append(pending_whitespace);
                                output.push((high << 4) | low);
                            }
                        },
                    }
                }
                if finish {
                    output.append(pending_whitespace);
                }
                Ok(output)
            }
        }
    }
}

struct ManualImap<S> {
    stream: S,
    tag: u32,
}

impl ManualImap<native_tls::TlsStream<TcpStream>> {
    fn connect(
        account: &StoredAccount,
        cancel: Arc<AtomicBool>,
        finished: Arc<AtomicBool>,
    ) -> MailResult<(Self, TcpStream)> {
        let (host, port, _, _) = ProviderPresets::account_settings(account)?;
        let username = account
            .credentials
            .username
            .clone()
            .unwrap_or_else(|| account.account.email.clone());
        let password = account
            .credentials
            .password
            .clone()
            .ok_or_else(|| MailError::InvalidInput("missing IMAP password".into()))?;
        let addresses = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(MailError::transport)?;
        let mut last_error = None;
        for address in addresses {
            let tcp = match TcpStream::connect_timeout(&address, Duration::from_secs(15)) {
                Ok(tcp) => tcp,
                Err(error) => {
                    last_error = Some(error);
                    continue;
                }
            };
            tcp.set_read_timeout(Some(Duration::from_secs(60)))
                .map_err(MailError::transport)?;
            tcp.set_write_timeout(Some(Duration::from_secs(60)))
                .map_err(MailError::transport)?;
            let cancel_tcp = tcp.try_clone().map_err(MailError::transport)?;
            spawn_imap_cancel_watcher(
                cancel.clone(),
                cancel_tcp.try_clone().map_err(MailError::transport)?,
                finished.clone(),
            );
            let tls = TlsConnector::builder()
                .build()
                .map_err(MailError::transport)?;
            let stream = tls.connect(&host, tcp).map_err(MailError::transport)?;
            let mut this = Self { stream, tag: 0 };
            this.read_line()?;
            this.command(&format!(
                "LOGIN {} {}",
                imap_quote(&username),
                imap_quote(&password)
            ))?;
            return Ok((this, cancel_tcp));
        }
        Err(MailError::transport(last_error.map_or_else(
            || "no IMAP server address resolved".to_string(),
            |error| error.to_string(),
        )))
    }
}

impl<S: Read + Write> ManualImap<S> {
    fn read_line(&mut self) -> MailResult<String> {
        let mut bytes = Vec::new();
        loop {
            let mut byte = [0u8; 1];
            let count = self.stream.read(&mut byte).map_err(MailError::transport)?;
            if count == 0 {
                return Err(MailError::transport("IMAP connection closed"));
            }
            bytes.push(byte[0]);
            if byte[0] == b'\n' {
                break;
            }
            if bytes.len() > 65_536 {
                return Err(MailError::ParseLimit);
            }
        }
        String::from_utf8(bytes).map_err(|_| MailError::Parse)
    }

    fn command(&mut self, command: &str) -> MailResult<Vec<String>> {
        self.tag += 1;
        let tag = format!("mc{:04x}", self.tag);
        self.stream
            .write_all(format!("{tag} {command}\r\n").as_bytes())
            .and_then(|_| self.stream.flush())
            .map_err(MailError::transport)?;
        let mut lines = Vec::new();
        loop {
            let line = self.read_line()?;
            if line.starts_with(&(tag.clone() + " ")) {
                if line.contains(" OK") {
                    return Ok(lines);
                }
                return Err(MailError::transport(line.trim().to_string()));
            }
            lines.push(line);
        }
    }

    fn examine(&mut self, mailbox: &str, expected_validity: u32) -> MailResult<()> {
        let lines = self.command(&format!("EXAMINE {}", imap_quote(mailbox)))?;
        let found = lines.iter().any(|line| {
            line.contains("[UIDVALIDITY ")
                && line
                    .split("[UIDVALIDITY ")
                    .nth(1)
                    .and_then(|rest| rest.split([' ', ']']).next())
                    .and_then(|value| value.parse::<u32>().ok())
                    == Some(expected_validity)
        });
        if !found {
            return Err(MailError::Conflict(
                "Mailbox identifiers changed. Sync before downloading.".into(),
            ));
        }
        Ok(())
    }

    fn stream_part(
        &mut self,
        uid: u32,
        part_id: &str,
        decoder: &mut ImapTransferDecoder,
        cancel: &AtomicBool,
        tx: &tokio::sync::mpsc::UnboundedSender<MailResult<Vec<u8>>>,
    ) -> MailResult<u64> {
        self.tag += 1;
        let tag = format!("mc{:04x}", self.tag);
        self.stream
            .write_all(format!("{tag} UID FETCH {uid} (UID BODY.PEEK[{part_id}])\r\n").as_bytes())
            .and_then(|_| self.stream.flush())
            .map_err(MailError::transport)?;
        let header = loop {
            let line = self.read_line()?;
            if line.starts_with(&(tag.clone() + " ")) {
                return Err(MailError::rejected(
                    "Attachment part is no longer available. Sync before downloading.",
                ));
            }
            if line.starts_with("* ") && line.contains(" FETCH ") && line.contains('{') {
                break line;
            }
        };
        if !header.contains(&format!("UID {uid}"))
            || !header
                .to_ascii_uppercase()
                .contains(&format!("BODY[{part_id}]").to_ascii_uppercase())
        {
            return Err(MailError::rejected("Email identity changed."));
        }
        let literal = header
            .rsplit('{')
            .next()
            .and_then(|rest| rest.split('}').next())
            .and_then(|value| value.trim_end_matches('+').parse::<u64>().ok())
            .ok_or(MailError::Parse)?;
        let mut remaining = literal;
        let mut decoded_total = 0u64;
        let mut buffer = [0u8; 65_536];
        while remaining > 0 {
            if cancel.load(Ordering::SeqCst) {
                return Err(MailError::Cancelled);
            }
            let wanted = remaining.min(buffer.len() as u64) as usize;
            let count = self
                .stream
                .read(&mut buffer[..wanted])
                .map_err(MailError::transport)?;
            if count == 0 {
                return Err(MailError::transport("IMAP connection closed"));
            }
            remaining -= count as u64;
            let decoded = decoder.push(&buffer[..count], remaining == 0)?;
            decoded_total += decoded.len() as u64;
            if decoded_total > 25 * 1024 * 1024 {
                return Err(MailError::ParseLimit);
            }
            if !decoded.is_empty() && tx.send(Ok(decoded)).is_err() {
                return Err(MailError::Cancelled);
            }
        }
        if literal == 0 {
            let decoded = decoder.push(&[], true)?;
            decoded_total += decoded.len() as u64;
            if !decoded.is_empty() && tx.send(Ok(decoded)).is_err() {
                return Err(MailError::Cancelled);
            }
        }
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(MailError::Cancelled);
            }
            let line = self.read_line()?;
            if line.starts_with(&(tag.clone() + " ")) {
                if line.contains(" OK") {
                    return Ok(decoded_total);
                }
                return Err(MailError::transport(line.trim().to_string()));
            }
        }
    }
}

fn validate_imap_attachment_part(
    account: &StoredAccount,
    mail: &Mail,
    file: &MailAttachment,
    cancel: Arc<AtomicBool>,
) -> MailResult<(
    u32,
    u32,
    String,
    String,
    imap_proto::types::ContentEncoding<'static>,
)> {
    let (validity, uid) = imap_download_ids(mail)?;
    let mailbox_name = mail
        .mailbox
        .as_ref()
        .map(|mailbox| mailbox.path.clone())
        .unwrap_or_else(|| "INBOX".into());
    let validation_finished = Arc::new(AtomicBool::new(false));
    let session_result = imap_session_parts_cancellable(
        account,
        Some(cancel.clone()),
        Arc::clone(&validation_finished),
    );
    let (mut session, _cancel_tcp, _capture) = match session_result {
        Ok(parts) => parts,
        Err(error) => {
            validation_finished.store(true, Ordering::SeqCst);
            return Err(error);
        }
    };
    let result = (|| {
        let selected = select_mailbox(&mut session, &mailbox_name)?;
        if selected.uid_validity != Some(validity) {
            return Err(MailError::Conflict(
                "Mailbox identifiers changed. Sync before downloading.".into(),
            ));
        }
        let fetched = session
            .uid_fetch(uid.to_string(), "(UID ENVELOPE BODYSTRUCTURE)")
            .map_err(MailError::transport)?;
        let Some(metadata) = fetched.iter().find(|fetch| fetch.uid == Some(uid)) else {
            return Err(MailError::rejected("Email identity changed."));
        };
        if let Some(expected) = &mail.message_id {
            let actual = metadata
                .envelope()
                .and_then(|envelope| envelope.message_id)
                .map(|value| {
                    String::from_utf8_lossy(value)
                        .trim()
                        .trim_matches(['<', '>'])
                        .to_string()
                });
            if actual.as_deref() != Some(expected.as_str()) {
                return Err(MailError::rejected("Email identity changed."));
            }
        }
        let mut files = Vec::new();
        let mut nodes = 0usize;
        let structure = metadata.bodystructure().ok_or(MailError::Parse)?;
        collect_imap_attachments(
            &account.account.id,
            &mail.remote_id,
            structure,
            &mut Vec::new(),
            0,
            &mut nodes,
            &mut files,
        )?;
        let matches: Vec<_> = files
            .iter()
            .filter(|part| {
                part.filename == file.filename
                    && file
                        .remote_part
                        .as_ref()
                        .is_none_or(|remote| Some(remote) == part.remote_part.as_ref())
            })
            .collect();
        if matches.len() != 1 {
            return Err(MailError::rejected(
                "Attachment part identity is ambiguous. Sync before downloading.",
            ));
        }
        let part_id = matches[0]
            .remote_part
            .clone()
            .ok_or_else(|| MailError::rejected("Attachment part is unavailable."))?;
        let encoding =
            imap_part_encoding(structure, &mut Vec::new(), &part_id).ok_or(MailError::Parse)?;
        Ok((validity, uid, mailbox_name, part_id, encoding))
    })();
    let _ = session.logout();
    validation_finished.store(true, Ordering::SeqCst);
    if cancel.load(Ordering::SeqCst) {
        return Err(MailError::Cancelled);
    }
    result
}

fn imap_part_encoding(
    part: &imap_proto::types::BodyStructure<'_>,
    path: &mut Vec<u32>,
    wanted: &str,
) -> Option<imap_proto::types::ContentEncoding<'static>> {
    match part {
        imap_proto::types::BodyStructure::Multipart { bodies, .. } => {
            for (index, child) in bodies.iter().enumerate() {
                path.push(index as u32 + 1);
                if let Some(found) = imap_part_encoding(child, path, wanted) {
                    return Some(found);
                }
                path.pop();
            }
            None
        }
        imap_proto::types::BodyStructure::Basic { other, .. }
        | imap_proto::types::BodyStructure::Text { other, .. }
        | imap_proto::types::BodyStructure::Message { other, .. } => {
            if path.is_empty() {
                path.push(1);
            }
            let part_id = path
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(".");
            if part_id == wanted {
                let encoding = match other.transfer_encoding {
                    imap_proto::types::ContentEncoding::SevenBit => {
                        imap_proto::types::ContentEncoding::SevenBit
                    }
                    imap_proto::types::ContentEncoding::EightBit => {
                        imap_proto::types::ContentEncoding::EightBit
                    }
                    imap_proto::types::ContentEncoding::Binary => {
                        imap_proto::types::ContentEncoding::Binary
                    }
                    imap_proto::types::ContentEncoding::Base64 => {
                        imap_proto::types::ContentEncoding::Base64
                    }
                    imap_proto::types::ContentEncoding::QuotedPrintable => {
                        imap_proto::types::ContentEncoding::QuotedPrintable
                    }
                    imap_proto::types::ContentEncoding::Other(_) => {
                        imap_proto::types::ContentEncoding::Other("other")
                    }
                };
                return Some(encoding);
            }
            if let imap_proto::types::BodyStructure::Message { body, .. } = part {
                path.push(1);
                let found = imap_part_encoding(body, path, wanted);
                path.pop();
                return found;
            }
            None
        }
    }
}

fn decode_imap_part(
    bytes: &[u8],
    encoding: &imap_proto::types::ContentEncoding<'_>,
) -> MailResult<Vec<u8>> {
    const ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;
    let decoded = match encoding {
        imap_proto::types::ContentEncoding::Base64 => {
            mail_parser::decoders::base64::base64_decode(bytes).ok_or(MailError::Parse)?
        }
        imap_proto::types::ContentEncoding::QuotedPrintable => {
            mail_parser::decoders::quoted_printable::quoted_printable_decode(bytes)
                .ok_or(MailError::Parse)?
        }
        imap_proto::types::ContentEncoding::SevenBit
        | imap_proto::types::ContentEncoding::EightBit
        | imap_proto::types::ContentEncoding::Binary => bytes.to_vec(),
        imap_proto::types::ContentEncoding::Other(_) => {
            return Err(MailError::Unavailable(
                "This attachment encoding is unsupported.".into(),
            ));
        }
    };
    if decoded.len() > ATTACHMENT_BYTES {
        return Err(MailError::ParseLimit);
    }
    Ok(decoded)
}

fn imap_download_ids(mail: &Mail) -> MailResult<(u32, u32)> {
    if let Some(mailbox) = &mail.mailbox {
        let validity = mailbox
            .uid_validity
            .parse::<u32>()
            .map_err(|_| MailError::InvalidInput("invalid IMAP UIDVALIDITY".into()))?;
        let uid = u32::try_from(mailbox.uid)
            .map_err(|_| MailError::InvalidInput("invalid IMAP UID".into()))?;
        Ok((validity, uid))
    } else if mail.archived {
        Err(MailError::InvalidInput(
            "Mailbox identity unavailable. Sync before downloading.".into(),
        ))
    } else {
        remote_parts(mail)
    }
}

fn recover_imap_metadata(
    account: &StoredAccount,
    remote_id: &str,
    fetch: &imap::types::Fetch,
) -> MailResult<Mail> {
    let mut files = Vec::new();
    let mut nodes = 0usize;
    if let Some(structure) = fetch.bodystructure() {
        collect_imap_attachments(
            &account.account.id,
            remote_id,
            structure,
            &mut Vec::new(),
            0,
            &mut nodes,
            &mut files,
        )?;
    }
    let envelope = fetch.envelope().ok_or(MailError::Parse)?;
    let headers = vec![
        (
            "From".to_string(),
            envelope_addresses(envelope.from.as_deref()),
        ),
        ("To".to_string(), envelope_addresses(envelope.to.as_deref())),
        ("Cc".to_string(), envelope_addresses(envelope.cc.as_deref())),
        (
            "Reply-To".to_string(),
            envelope_addresses(envelope.reply_to.as_deref()),
        ),
        ("Subject".to_string(), lossy_header(envelope.subject)),
        ("Date".to_string(), lossy_header(envelope.date)),
        ("Message-ID".to_string(), lossy_header(envelope.message_id)),
        (
            "In-Reply-To".to_string(),
            lossy_header(envelope.in_reply_to),
        ),
    ];
    let mut mail = parse_raw_message(
        metadata_body_source_pairs(&headers).as_bytes(),
        &account.account.id,
        remote_id,
        Some("received"),
    )?;
    mail.unread = !fetch
        .flags()
        .iter()
        .any(|flag| matches!(flag, imap::types::Flag::Seen));
    mail.body_unavailable = Some(true);
    mail.attachments = Some(files);
    mail.html = None;
    mail.images = Some(Vec::new());
    Ok(mail)
}

#[derive(Deserialize)]
struct GmailAttachmentResponse {
    size: u64,
    data: String,
}

fn decode_gmail_attachment_data(encoded: &str) -> MailResult<Vec<u8>> {
    const ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;
    if encoded.len() > ATTACHMENT_BYTES.div_ceil(3) * 4 + 65_536
        || !encoded
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'='))
        || encoded.len() % 4 == 1
    {
        return Err(MailError::Parse);
    }
    let normalized: String = encoded
        .chars()
        .map(|ch| match ch {
            '-' => '+',
            '_' => '/',
            _ => ch,
        })
        .collect();
    let padding = (4 - normalized.len() % 4) % 4;
    let padded = format!("{normalized}{}", "=".repeat(padding));
    if canonical_base64_size(&padded).is_none_or(|size| size > ATTACHMENT_BYTES) {
        return Err(MailError::ParseLimit);
    }
    base64::engine::general_purpose::STANDARD
        .decode(padded)
        .map_err(|_| MailError::Parse)
}

#[derive(Default)]
struct GmailJsonScan {
    depth: i32,
    in_string: bool,
    escaped: bool,
}

impl GmailJsonScan {
    fn byte(&mut self, byte: u8) -> MailResult<()> {
        if self.in_string {
            if self.escaped {
                self.escaped = false;
            } else if byte == b'\\' {
                self.escaped = true;
            } else if byte == b'"' {
                self.in_string = false;
            }
            return Ok(());
        }
        match byte {
            b'"' => self.in_string = true,
            b'{' | b'[' => self.depth += 1,
            b'}' | b']' => {
                self.depth -= 1;
                if self.depth < 0 {
                    return Err(MailError::Parse);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn bytes(&mut self, bytes: &[u8]) -> MailResult<()> {
        for byte in bytes {
            self.byte(*byte)?;
        }
        Ok(())
    }

    fn finish(&self) -> MailResult<()> {
        if self.in_string || self.depth != 0 {
            return Err(MailError::Parse);
        }
        Ok(())
    }
}

fn gmail_data_value_start(text: &str) -> Option<usize> {
    let key = text.find("\"data\"")?;
    let bytes = text.as_bytes();
    let mut index = key + "\"data\"".len();
    while matches!(bytes.get(index), Some(b' ' | b'\r' | b'\n' | b'\t')) {
        index += 1;
    }
    if bytes.get(index) != Some(&b':') {
        return None;
    }
    index += 1;
    while matches!(bytes.get(index), Some(b' ' | b'\r' | b'\n' | b'\t')) {
        index += 1;
    }
    if bytes.get(index) != Some(&b'"') {
        return None;
    }
    Some(index + 1)
}

fn gmail_json_u64_field(text: &str, key: &str) -> Option<u64> {
    let key = format!("\"{key}\"");
    let start = text.find(&key)? + key.len();
    let bytes = text.as_bytes();
    let mut index = start;
    while matches!(bytes.get(index), Some(b' ' | b'\r' | b'\n' | b'\t')) {
        index += 1;
    }
    if bytes.get(index) != Some(&b':') {
        return None;
    }
    index += 1;
    while matches!(bytes.get(index), Some(b' ' | b'\r' | b'\n' | b'\t')) {
        index += 1;
    }
    let start = index;
    while matches!(bytes.get(index), Some(byte) if byte.is_ascii_digit()) {
        index += 1;
    }
    if index == start {
        return None;
    }
    text[start..index].parse().ok()
}

fn decode_gmail_stream_segment(encoded: &str, final_segment: bool) -> MailResult<Vec<u8>> {
    const ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;
    if encoded.is_empty() {
        return Ok(Vec::new());
    }
    if !encoded
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'='))
    {
        return Err(MailError::Parse);
    }
    if !final_segment {
        if !encoded.len().is_multiple_of(4) || encoded.contains('=') {
            return Err(MailError::Parse);
        }
    } else if encoded.len() % 4 == 1 {
        return Err(MailError::Parse);
    }
    let normalized: String = encoded
        .chars()
        .map(|ch| match ch {
            '-' => '+',
            '_' => '/',
            _ => ch,
        })
        .collect();
    let padding = if final_segment {
        (4 - normalized.len() % 4) % 4
    } else {
        0
    };
    let padded = format!("{normalized}{}", "=".repeat(padding));
    match canonical_base64_size(&padded) {
        None => return Err(MailError::Parse),
        Some(size) if size > ATTACHMENT_BYTES => return Err(MailError::ParseLimit),
        _ => {}
    }
    base64::engine::general_purpose::STANDARD
        .decode(padded)
        .map_err(|_| MailError::Parse)
}

fn gmail_attachment_byte_stream<S, C, E>(source: S, cancel: Arc<AtomicBool>) -> AttachmentByteStream
where
    S: Stream<Item = Result<C, E>> + Send + 'static,
    C: AsRef<[u8]> + Send,
    E: std::fmt::Display + Send,
{
    Box::pin(async_stream::try_stream! {
        const ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;
        const ATTACHMENT_WIRE_BYTES: usize = ATTACHMENT_BYTES.div_ceil(3) * 4 + 65_536;
        let mut source = Box::pin(source);
        let mut scan = GmailJsonScan::default();
        let mut before_data = String::new();
        let mut after_data = String::new();
        let mut encoded = String::new();
        let mut in_data = false;
        let mut data_done = false;
        let mut wire_bytes = 0usize;
        let mut decoded_bytes = 0usize;
        while let Some(chunk) = source.next().await {
            if cancel.load(Ordering::SeqCst) {
                Err(MailError::Cancelled)?;
            }
            let chunk = chunk.map_err(MailError::transport)?;
            wire_bytes += chunk.as_ref().len();
            if wire_bytes > ATTACHMENT_WIRE_BYTES {
                Err(MailError::ParseLimit)?;
            }
            let text = std::str::from_utf8(chunk.as_ref()).map_err(|_| MailError::Parse)?;
            if data_done {
                scan.bytes(text.as_bytes())?;
                after_data.push_str(text);
                continue;
            }
            if !in_data {
                before_data.push_str(text);
                if before_data.len() > 65_536 {
                    Err(MailError::ParseLimit)?;
                }
                let Some(start) = gmail_data_value_start(&before_data) else {
                    continue;
                };
                let prefix = before_data[..start].to_string();
                scan.bytes(prefix.as_bytes())?;
                let rest = before_data[start..].to_string();
                before_data = prefix;
                in_data = true;
                encoded.push_str(&rest);
            } else {
                encoded.push_str(text);
            }
            if !in_data {
                continue;
            }
            if let Some(end) = encoded.find('"') {
                let final_segment = encoded[..end].to_string();
                let decoded = decode_gmail_stream_segment(&final_segment, true)?;
                decoded_bytes += decoded.len();
                if decoded_bytes > ATTACHMENT_BYTES {
                    Err(MailError::ParseLimit)?;
                }
                if !decoded.is_empty() {
                    yield decoded;
                }
                scan.byte(b'"')?;
                let rest = encoded[end + 1..].to_string();
                scan.bytes(rest.as_bytes())?;
                after_data.push_str(&rest);
                encoded.clear();
                in_data = false;
                data_done = true;
            } else {
                let complete = encoded.len() / 4 * 4;
                let take = complete.saturating_sub(4);
                if take > 0 {
                    let segment = encoded[..take].to_string();
                    encoded.drain(..take);
                    let decoded = decode_gmail_stream_segment(&segment, false)?;
                    decoded_bytes += decoded.len();
                    if decoded_bytes > ATTACHMENT_BYTES {
                        Err(MailError::ParseLimit)?;
                    }
                    if !decoded.is_empty() {
                        yield decoded;
                    }
                }
            }
        }
        if cancel.load(Ordering::SeqCst) {
            Err(MailError::Cancelled)?;
        }
        scan.finish()?;
        if !data_done || !encoded.is_empty() {
            Err(MailError::Parse)?;
        }
        let metadata = format!("{before_data}{after_data}");
        let declared = gmail_json_u64_field(&metadata, "size").ok_or(MailError::Parse)?;
        if declared != decoded_bytes as u64 {
            Err(MailError::rejected("Invalid attachment response."))?;
        }
    })
}

fn gmail_send_body(draft: &DraftContent, raw: &[u8]) -> serde_json::Value {
    let mut body = serde_json::Map::new();
    body.insert(
        "raw".into(),
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(raw)
            .into(),
    );
    if let Some(thread_id) = &draft.thread_id {
        body.insert("threadId".into(), thread_id.clone().into());
    }
    serde_json::Value::Object(body)
}

pub struct GmailTransport {
    client: reqwest::Client,
    oauth_config: Option<GoogleOAuthConfig>,
    endpoints: GoogleEndpoints,
}
impl GmailTransport {
    pub fn new() -> Self {
        Self::with_endpoints(None, GoogleEndpoints::default())
    }

    pub fn with_config(oauth_config: GoogleOAuthConfig) -> Self {
        Self::with_endpoints(Some(oauth_config), GoogleEndpoints::default())
    }

    pub fn with_endpoints(
        oauth_config: Option<GoogleOAuthConfig>,
        endpoints: GoogleEndpoints,
    ) -> Self {
        Self {
            client: reqwest::Client::new(),
            oauth_config,
            endpoints,
        }
    }

    fn gmail_url(&self, path: &str) -> String {
        self.endpoints.gmail_url(path)
    }
    fn api_error(status: reqwest::StatusCode, action: &str) -> MailError {
        if matches!(status.as_u16(), 400 | 401 | 403 | 404 | 413 | 429) {
            MailError::rejected(format!("Gmail {action} rejected with HTTP {status}"))
        } else {
            MailError::Transport(format!("Gmail {action} failed with HTTP {status}"))
        }
    }
    async fn access_token(&self, account: &StoredAccount) -> MailResult<String> {
        let refresh = account
            .credentials
            .refresh_token
            .clone()
            .ok_or_else(|| MailError::InvalidInput("missing Gmail refresh token".into()))?;
        let oauth_config = self
            .oauth_config
            .clone()
            .or_else(GoogleOAuthConfig::from_env)
            .ok_or_else(|| MailError::InvalidInput("missing Gmail OAuth client id".into()))?;
        oauth_config.validate().map_err(MailError::InvalidInput)?;
        let mut form = vec![
            ("client_id", oauth_config.client_id.clone()),
            ("refresh_token", refresh),
            ("grant_type", "refresh_token".into()),
        ];
        if let Some(secret) = oauth_config.client_secret {
            form.push(("client_secret", secret));
        }
        let response = self
            .client
            .post(self.endpoints.token_url())
            .form(&form)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            return Err(Self::api_error(response.status(), "token exchange"));
        }
        Ok(response
            .json::<TokenResponse>()
            .await
            .map_err(MailError::transport)?
            .access_token)
    }
    async fn get_json_limited<T: for<'de> Deserialize<'de>>(
        &self,
        token: &str,
        url: String,
        limit: usize,
    ) -> MailResult<T> {
        let response = self
            .client
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            return Err(Self::api_error(response.status(), "read"));
        }
        let mut bytes = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(MailError::transport)?;
            if bytes.len() + chunk.len() > limit {
                return Err(MailError::ParseLimit);
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(MailError::transport)
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(
        &self,
        token: &str,
        url: String,
    ) -> MailResult<T> {
        self.get_json_limited(token, url, GMAIL_RESPONSE_LIMIT)
            .await
    }
    async fn recover_metadata(&self, account: &StoredAccount, remote_id: &str) -> MailResult<Mail> {
        let token = self.access_token(account).await?;
        self.recover_metadata_with_token(&token, account, remote_id)
            .await
    }

    async fn recover_metadata_with_token(
        &self,
        token: &str,
        account: &StoredAccount,
        remote_id: &str,
    ) -> MailResult<Mail> {
        let metadata: GmailMetadata = self
            .get_json_limited(
                token,
                self.gmail_url(&format!(
                    "gmail/v1/users/me/messages/{}?format=full&fields={}",
                    remote_id,
                    gmail_metadata_fields()
                )),
                2 * 1024 * 1024,
            )
            .await?;
        if metadata.id != remote_id {
            return Err(MailError::rejected("Email identity changed."));
        }
        let mut files = Vec::new();
        if let Some(payload) = &metadata.payload {
            collect_gmail_attachments(&account.account.id, remote_id, payload, 0, &mut files)?;
        }
        let headers = metadata
            .payload
            .as_ref()
            .and_then(|payload| payload.headers.as_deref())
            .unwrap_or(&[]);
        let unread = metadata
            .label_ids
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|label| label == "UNREAD");
        let mut mail = crate::mime::parse_raw_message(
            metadata_body_source(headers).as_bytes(),
            &account.account.id,
            remote_id,
            Some("received"),
        )?;
        mail.unread = unread;
        mail.thread_id = metadata.thread_id;
        mail.label_ids = metadata.label_ids;
        if let Some(date) = metadata
            .internal_date
            .as_deref()
            .and_then(|value| value.parse::<i64>().ok())
        {
            mail.date = date;
        }
        mail.body_unavailable = Some(true);
        mail.attachments = Some(files);
        mail.html = None;
        mail.images = Some(Vec::new());
        Ok(mail)
    }

    async fn modify(
        &self,
        account: &StoredAccount,
        mail: &Mail,
        add: &[&str],
        remove: &[&str],
    ) -> MailResult<()> {
        if mail.account_id != account.account.id {
            return Err(MailError::InvalidInput(
                "mail does not belong to account".into(),
            ));
        }
        let token = self.access_token(account).await?;
        let response = self
            .client
            .post(self.gmail_url(&format!(
                "gmail/v1/users/me/messages/{}/modify",
                mail.remote_id
            )))
            .bearer_auth(token)
            .json(&serde_json::json!({"addLabelIds":add,"removeLabelIds":remove}))
            .send()
            .await
            .map_err(MailError::transport)?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(Self::api_error(response.status(), "modify"))
        }
    }

    async fn batch_modify_unread(
        &self,
        account: &StoredAccount,
        mails: &[Mail],
        unread: bool,
    ) -> UnreadBatchResult {
        let untouched = || mails.iter().map(|mail| mail.id.clone()).collect::<Vec<_>>();
        if mails
            .iter()
            .any(|mail| mail.account_id != account.account.id || mail.remote_id.is_empty())
        {
            return Err(UnreadBatchFailure {
                error: MailError::InvalidInput("mail does not belong to account".into()),
                untouched_mail_ids: untouched(),
                unknown_mail_ids: Vec::new(),
            });
        }
        let token = match self.access_token(account).await {
            Ok(token) => token,
            Err(error) => {
                return Err(UnreadBatchFailure {
                    error,
                    untouched_mail_ids: Vec::new(),
                    unknown_mail_ids: untouched(),
                });
            }
        };
        let ids: Vec<&str> = mails.iter().map(|mail| mail.remote_id.as_str()).collect();
        let body = if unread {
            serde_json::json!({"ids":ids,"addLabelIds":["UNREAD"]})
        } else {
            serde_json::json!({"ids":ids,"removeLabelIds":["UNREAD"]})
        };
        let response = match self
            .client
            .post(self.gmail_url("gmail/v1/users/me/messages/batchModify"))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
        {
            Ok(response) => response,
            Err(error) => {
                return Err(UnreadBatchFailure {
                    error: MailError::transport(error),
                    untouched_mail_ids: Vec::new(),
                    unknown_mail_ids: untouched(),
                });
            }
        };
        if response.status().is_success() {
            Ok(UnreadBatchOutcome {
                untouched_mail_ids: Vec::new(),
            })
        } else {
            Err(UnreadBatchFailure {
                error: Self::api_error(response.status(), "batch modify"),
                untouched_mail_ids: Vec::new(),
                unknown_mail_ids: untouched(),
            })
        }
    }
}
impl GmailTransport {
    /// Read the cheap Gmail mailbox revision marker used by the installed-app
    /// watcher. Full sync only runs when this value changes.
    pub async fn gmail_history_id(&self, account: &StoredAccount) -> MailResult<String> {
        #[derive(Deserialize)]
        struct GmailProfileRevision {
            #[serde(rename = "historyId")]
            history_id: Option<String>,
        }
        let token = self.access_token(account).await?;
        let response = self
            .client
            .get(
                self.endpoints
                    .gmail_url("gmail/v1/users/me/profile?fields=historyId"),
            )
            .bearer_auth(token)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            return Err(Self::api_error(response.status(), "revision read"));
        }
        let profile: GmailProfileRevision = response.json().await.map_err(MailError::transport)?;
        let id = profile.history_id.ok_or_else(|| {
            MailError::Unavailable("Gmail did not return a mailbox revision.".into())
        })?;
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(MailError::Unavailable(
                "Gmail did not return a mailbox revision.".into(),
            ));
        }
        Ok(id)
    }

    async fn fetch_thread_with_token(
        &self,
        token: &str,
        account: &StoredAccount,
        thread_id: &str,
    ) -> MailResult<Vec<Mail>> {
        let valid = !thread_id.is_empty()
            && thread_id.len() <= 100
            && thread_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
        if !valid {
            return Err(MailError::rejected("Conversation identity is unavailable."));
        }
        #[derive(Deserialize)]
        struct GmailThread {
            messages: Option<Vec<GmailId>>,
        }
        let thread: GmailThread = self
            .get_json(
                token,
                self.gmail_url(&format!(
                    "gmail/v1/users/me/threads/{thread_id}?format=minimal"
                )),
            )
            .await?;
        let items = thread.messages.unwrap_or_default();
        if items.len() > 100 {
            return Err(MailError::rejected(
                "This conversation exceeds the 100 message retrieval bound.",
            ));
        }
        let mut messages = Vec::new();
        for item in items {
            if item.id.is_empty() {
                return Err(MailError::rejected(
                    "Conversation email identity is unavailable.",
                ));
            }
            let detail: GmailMessage = self
                .get_json(
                    token,
                    self.gmail_url(&format!(
                        "gmail/v1/users/me/messages/{}?format=raw",
                        item.id
                    )),
                )
                .await?;
            let Some(raw) = detail.raw else {
                return Err(MailError::rejected(
                    "Conversation email source is unavailable.",
                ));
            };
            if detail.thread_id.as_deref() != Some(thread_id) {
                return Err(MailError::rejected(
                    "Conversation identity changed. Sync before opening it.",
                ));
            }
            let bytes = decode_gmail_source(&raw)?;
            let mut mail =
                parse_raw_message(&bytes, &account.account.id, &item.id, Some("received"))?;
            if let Some(date) = detail
                .internal_date
                .as_deref()
                .and_then(|value| value.parse::<i64>().ok())
                .filter(|value| *value != 0)
            {
                mail.date = date;
            }
            let labels = detail.label_ids.unwrap_or_default();
            mail.unread = labels.iter().any(|label| label == "UNREAD");
            mail.direction = Some(
                if labels.iter().any(|label| label == "SENT")
                    && !labels.iter().any(|label| label == "INBOX")
                {
                    MailDirection::Sent
                } else {
                    MailDirection::Received
                },
            );
            mail.thread_id = Some(thread_id.to_string());
            mail.label_ids = Some(labels);
            messages.push(mail);
        }
        Ok(messages)
    }
}

impl Default for GmailTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl MailTransport for GmailTransport {
    fn validate_account<'a>(&'a self, account: &'a StoredAccount) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            self.access_token(account).await?;
            Ok(())
        })
    }

    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            let token = self.access_token(account).await?;
            let list: GmailList = self
                .get_json(
                    &token,
                    self.gmail_url(&format!(
                        "gmail/v1/users/me/messages?labelIds=INBOX&maxResults={}",
                        limit.max(1)
                    )),
                )
                .await?;
            let mut output = Vec::new();
            for item in list.messages.unwrap_or_default() {
                let detail: GmailMessage = match self
                    .get_json(
                        &token,
                        self.gmail_url(&format!(
                            "gmail/v1/users/me/messages/{}?format=raw",
                            item.id
                        )),
                    )
                    .await
                {
                    Ok(detail) => detail,
                    Err(MailError::ParseLimit) => {
                        output.push(self.recover_metadata(account, &item.id).await?);
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                let Some(raw) = detail.raw else { continue };
                let parsed = decode_gmail_source(&raw).and_then(|bytes| {
                    parse_raw_message(&bytes, &account.account.id, &detail.id, Some("received"))
                });
                let mut mail = match parsed {
                    Ok(mail) => mail,
                    Err(MailError::ParseLimit) => {
                        self.recover_metadata(account, &detail.id).await?
                    }
                    Err(error) => return Err(error),
                };
                let labels = detail.label_ids.unwrap_or_default();
                mail.unread = labels.iter().any(|label| label == "UNREAD");
                mail.thread_id = detail.thread_id.or(item.thread_id).or(mail.thread_id);
                mail.label_ids = Some(labels);
                output.push(mail);
            }
            Ok(output)
        })
    }
    fn sync_sent<'a>(
        &'a self,
        account: &'a StoredAccount,
        bound: usize,
    ) -> BoxFuture<'a, MailResult<SentImport>> {
        Box::pin(async move {
            if !(1..=100).contains(&bound) {
                return Err(MailError::InvalidInput(
                    "Sent import bound must be between 1 and 100.".into(),
                ));
            }
            let token = self.access_token(account).await?;
            let mut messages = Vec::new();
            let mut pages = HashSet::<Option<String>>::new();
            let mut page_token: Option<String> = None;
            loop {
                if pages.contains(&page_token) || pages.len() >= 100 {
                    return Err(MailError::rejected(
                        "Sent listing exceeded its retrieval bound.",
                    ));
                }
                pages.insert(page_token.clone());
                let mut url = Url::parse(&self.gmail_url("gmail/v1/users/me/messages"))
                    .map_err(MailError::transport)?;
                {
                    let mut query = url.query_pairs_mut();
                    query.append_pair("labelIds", "SENT");
                    query.append_pair("maxResults", &(bound - messages.len()).to_string());
                    if let Some(page) = &page_token {
                        query.append_pair("pageToken", page);
                    }
                }
                let page: GmailList = self.get_json(&token, url.to_string()).await?;
                let items = page.messages.unwrap_or_default();
                if items.len() > bound - messages.len() {
                    return Err(MailError::rejected(
                        "Sent listing exceeded its retrieval bound.",
                    ));
                }
                for item in items {
                    if item.id.is_empty()
                        || messages.iter().any(|mail: &Mail| mail.remote_id == item.id)
                    {
                        return Err(MailError::rejected("Sent email identity is unavailable."));
                    }
                    let detail: GmailSentMessage = self
                        .get_json(
                            &token,
                            self.gmail_url(&format!(
                                "gmail/v1/users/me/messages/{}?format=raw",
                                item.id
                            )),
                        )
                        .await?;
                    let labels = detail.label_ids.unwrap_or_default();
                    if detail.raw.is_none()
                        || detail
                            .id
                            .as_deref()
                            .is_some_and(|id| !id.is_empty() && id != item.id)
                        || !labels.iter().any(|label| label == "SENT")
                    {
                        return Err(MailError::rejected(
                            "Sent email source or identity is unavailable.",
                        ));
                    }
                    let raw = detail.raw.expect("checked raw");
                    let bytes = decode_gmail_source(&raw)?;
                    let mut mail =
                        parse_raw_message(&bytes, &account.account.id, &item.id, Some("sent"))?;
                    if let Some(date) = detail
                        .internal_date
                        .as_deref()
                        .and_then(|value| value.parse::<i64>().ok())
                        .filter(|value| *value != 0)
                    {
                        mail.date = date;
                    }
                    mail.direction = Some(MailDirection::Sent);
                    mail.thread_id = detail.thread_id.or(item.thread_id).or(mail.thread_id);
                    mail.label_ids = Some(labels);
                    messages.push(mail);
                    if messages.len() >= bound {
                        break;
                    }
                }
                page_token = page.next_page_token.filter(|token| !token.is_empty());
                if page_token.is_none() || messages.len() >= bound {
                    break;
                }
            }
            Ok(SentImport {
                truncated: page_token.is_some(),
                messages,
            })
        })
    }

    fn search_provider<'a>(
        &'a self,
        account: &'a StoredAccount,
        plan: ProviderSearchPlan,
        limit: usize,
        known: ProviderSearchKnown,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, MailResult<ProviderSearchFetch>> {
        Box::pin(async move {
            let (q, narrowed) = gmail_search_query(&plan);
            let token = self.access_token(account).await?;
            let mut ids = Vec::<String>::new();
            let mut pages = HashSet::<Option<String>>::new();
            let mut page_token: Option<String> = None;
            loop {
                if pages.contains(&page_token) || pages.len() >= limit {
                    return Err(MailError::rejected(
                        "Gmail search exceeded its retrieval bound.",
                    ));
                }
                pages.insert(page_token.clone());
                provider_search_cancelled(&cancel)?;
                let mut url = Url::parse(&self.gmail_url("gmail/v1/users/me/messages"))
                    .map_err(MailError::transport)?;
                {
                    let mut query = url.query_pairs_mut();
                    query.append_pair("q", &q);
                    query.append_pair("maxResults", &(limit - ids.len()).max(1).to_string());
                    if let Some(page) = &page_token {
                        query.append_pair("pageToken", page);
                    }
                }
                let page: GmailList = self.get_json(&token, url.to_string()).await?;
                let items = page.messages.unwrap_or_default();
                if items.len() > limit - ids.len() {
                    return Err(MailError::rejected(
                        "Gmail search exceeded its retrieval bound.",
                    ));
                }
                for item in items {
                    if item.id.is_empty() || ids.contains(&item.id) {
                        return Err(MailError::rejected(
                            "Gmail search returned an unavailable email identity.",
                        ));
                    }
                    ids.push(item.id);
                }
                page_token = page.next_page_token;
                if page_token.is_none() || ids.len() >= limit {
                    break;
                }
            }
            let complete = page_token.is_none();
            let missing: Vec<String> = ids
                .iter()
                .filter(|id| !known(&format!("{}:{id}", account.account.id), None))
                .cloned()
                .collect();
            let mut messages = Vec::new();
            for offset in (0..missing.len()).step_by(2) {
                provider_search_cancelled(&cancel)?;
                let batch = &missing[offset..missing.len().min(offset + 2)];
                let reads = batch.iter().map(|id| {
                    let token = token.clone();
                    async move {
                        let detail: GmailMessage = self
                            .get_json(
                                &token,
                                self.gmail_url(&format!(
                                    "gmail/v1/users/me/messages/{id}?format=raw"
                                )),
                            )
                            .await?;
                        if detail.id != *id {
                            return Err(MailError::rejected(
                                "Gmail search returned an unavailable email identity.",
                            ));
                        }
                        let labels = detail.label_ids.unwrap_or_default();
                        let raw = detail.raw.ok_or(MailError::Parse)?;
                        let bytes = decode_gmail_source(&raw)?;
                        let mut mail =
                            parse_raw_message(&bytes, &account.account.id, id, Some("received"))?;
                        mail.unread = labels.iter().any(|label| label == "UNREAD");
                        mail.thread_id = detail.thread_id.or(mail.thread_id);
                        mail.direction = Some(
                            if labels.iter().any(|label| label == "SENT")
                                && !labels.iter().any(|label| label == "INBOX")
                            {
                                MailDirection::Sent
                            } else {
                                MailDirection::Received
                            },
                        );
                        mail.label_ids = Some(labels);
                        Ok::<Mail, MailError>(mail)
                    }
                });
                for read in futures_util::future::join_all(reads).await {
                    messages.push(read?);
                }
            }
            Ok(ProviderSearchFetch {
                messages,
                examined: ids.len(),
                complete,
                narrowed,
                mailboxes: Vec::new(),
            })
        })
    }

    fn sync_labels<'a>(
        &'a self,
        account: &'a StoredAccount,
    ) -> BoxFuture<'a, MailResult<Vec<GmailLabel>>> {
        Box::pin(async move {
            #[derive(Deserialize)]
            struct LabelList {
                labels: Option<Vec<GmailApiLabel>>,
            }
            #[derive(Deserialize)]
            struct GmailApiLabel {
                id: Option<String>,
                name: Option<String>,
                #[serde(rename = "type")]
                label_type: Option<String>,
            }
            let token = self.access_token(account).await?;
            let list: LabelList = self
                .get_json(&token, self.gmail_url("gmail/v1/users/me/labels"))
                .await?;
            Ok(list
                .labels
                .unwrap_or_default()
                .into_iter()
                .filter_map(|label| {
                    let label_type = match label.label_type.as_deref() {
                        Some("user") => GmailLabelType::User,
                        Some("system") => GmailLabelType::System,
                        _ => return None,
                    };
                    Some(GmailLabel {
                        id: label.id?,
                        account_id: account.account.id.clone(),
                        name: label.name?,
                        label_type,
                    })
                })
                .collect())
        })
    }

    fn fetch_thread<'a>(
        &'a self,
        account: &'a StoredAccount,
        thread_id: &'a str,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            let token = self.access_token(account).await?;
            self.fetch_thread_with_token(&token, account, thread_id)
                .await
        })
    }

    fn retrieve_attachment<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        file: &'a MailAttachment,
    ) -> BoxFuture<'a, MailResult<Vec<u8>>> {
        Box::pin(async move {
            const ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
            if file.size_is_estimate != Some(true) && file.size > ATTACHMENT_BYTES {
                return Err(MailError::InvalidInput(
                    "Download supports attachments up to 25 MiB.".into(),
                ));
            }
            let token = self.access_token(account).await?;
            let current = self
                .recover_metadata_with_token(&token, account, &mail.remote_id)
                .await?;
            if mail.message_id.is_some() && current.message_id != mail.message_id {
                return Err(MailError::rejected("Email identity changed."));
            }
            let matches: Vec<_> = current
                .attachments
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter(|part| {
                    part.filename == file.filename
                        && part.size == file.size
                        && file
                            .remote_part
                            .as_ref()
                            .is_none_or(|remote| Some(remote) == part.remote_part.as_ref())
                })
                .collect();
            if matches.len() != 1 {
                return Err(MailError::rejected(
                    "Attachment part identity is ambiguous. Sync before downloading.",
                ));
            }
            let attachment_id = matches[0]
                .remote_part
                .clone()
                .ok_or_else(|| MailError::rejected("Attachment part is unavailable."))?;
            let response: GmailAttachmentResponse = self
                .get_json_limited(
                    &token,
                    self.gmail_url(&format!(
                        "gmail/v1/users/me/messages/{}/attachments/{}",
                        mail.remote_id, attachment_id
                    )),
                    (ATTACHMENT_BYTES as usize).div_ceil(3) * 4 + 65_536,
                )
                .await?;
            let bytes = decode_gmail_attachment_data(&response.data)?;
            if response.size != bytes.len() as u64 {
                return Err(MailError::rejected("Invalid attachment response."));
            }
            if file.size_is_estimate != Some(true) && bytes.len() as u64 != file.size {
                return Err(MailError::rejected("Attachment size changed."));
            }
            if let Some(index) = file.source_index {
                let mut digest = Sha256::new();
                digest.update(
                    format!("{}:{}:{index}:", account.account.id, mail.remote_id).as_bytes(),
                );
                digest.update(&bytes);
                if format!("{:x}", digest.finalize()) != file.id {
                    return Err(MailError::rejected("Attachment identity changed."));
                }
            }
            Ok(bytes)
        })
    }

    fn retrieve_attachment_stream<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        file: &'a MailAttachment,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, MailResult<AttachmentByteStream>> {
        Box::pin(async move {
            const ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
            if file.size_is_estimate != Some(true) && file.size > ATTACHMENT_BYTES {
                return Err(MailError::InvalidInput(
                    "Download supports attachments up to 25 MiB.".into(),
                ));
            }
            if cancel.load(Ordering::SeqCst) {
                return Err(MailError::Cancelled);
            }
            let token = self.access_token(account).await?;
            let current = self
                .recover_metadata_with_token(&token, account, &mail.remote_id)
                .await?;
            if cancel.load(Ordering::SeqCst) {
                return Err(MailError::Cancelled);
            }
            if mail.message_id.is_some() && current.message_id != mail.message_id {
                return Err(MailError::rejected("Email identity changed."));
            }
            let matches: Vec<_> = current
                .attachments
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter(|part| {
                    part.filename == file.filename
                        && part.size == file.size
                        && file
                            .remote_part
                            .as_ref()
                            .is_none_or(|remote| Some(remote) == part.remote_part.as_ref())
                })
                .collect();
            if matches.len() != 1 {
                return Err(MailError::rejected(
                    "Attachment part identity is ambiguous. Sync before downloading.",
                ));
            }
            let attachment_id = matches[0]
                .remote_part
                .clone()
                .ok_or_else(|| MailError::rejected("Attachment part is unavailable."))?;
            let response = self
                .client
                .get(self.gmail_url(&format!(
                    "gmail/v1/users/me/messages/{}/attachments/{}",
                    mail.remote_id, attachment_id
                )))
                .bearer_auth(token)
                .timeout(Duration::from_secs(60))
                .send()
                .await
                .map_err(MailError::transport)?;
            if !response.status().is_success() {
                return Err(Self::api_error(response.status(), "attachment read"));
            }
            if cancel.load(Ordering::SeqCst) {
                return Err(MailError::Cancelled);
            }
            Ok(gmail_attachment_byte_stream(
                response.bytes_stream(),
                cancel,
            ))
        })
    }

    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<RemoteMoveIdentity>> {
        Box::pin(async move {
            self.modify(account, mail, &[], &["INBOX"]).await?;
            Ok(RemoteMoveIdentity::default())
        })
    }
    fn set_unread_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            if unread {
                self.modify(account, mail, &["UNREAD"], &[]).await
            } else {
                self.modify(account, mail, &[], &["UNREAD"]).await
            }
        })
    }
    fn set_unread_remote_batch<'a>(
        &'a self,
        account: &'a StoredAccount,
        mails: &'a [Mail],
        unread: bool,
    ) -> BoxFuture<'a, UnreadBatchResult> {
        Box::pin(async move { self.batch_modify_unread(account, mails, unread).await })
    }
    fn restore_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<RemoteMoveIdentity>> {
        Box::pin(async move {
            self.modify(account, mail, &["INBOX"], &[]).await?;
            Ok(RemoteMoveIdentity::default())
        })
    }
    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move { self.modify(account, mail, &["TRASH"], &["INBOX"]).await })
    }
    fn update_labels_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        label_ids: &'a [String],
        custom_ids: &'a [String],
    ) -> BoxFuture<'a, MailResult<Vec<String>>> {
        Box::pin(async move {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct LabelMetadata {
                id: Option<String>,
                label_ids: Option<Vec<String>>,
            }
            let token = self.access_token(account).await?;
            let current: LabelMetadata = self
                .get_json(
                    &token,
                    self.gmail_url(&format!(
                        "gmail/v1/users/me/messages/{}?format=metadata&fields=labelIds",
                        mail.remote_id
                    )),
                )
                .await?;
            let remove: Vec<String> = current
                .label_ids
                .unwrap_or_default()
                .into_iter()
                .filter(|id| {
                    custom_ids.iter().any(|custom| custom == id) && !label_ids.contains(id)
                })
                .collect();
            if remove.len() > 100 {
                return Err(MailError::rejected(
                    "Too many labels to remove at once. Update this message in Gmail.",
                ));
            }
            let response = self
                .client
                .post(self.gmail_url(&format!(
                    "gmail/v1/users/me/messages/{}/modify",
                    mail.remote_id
                )))
                .bearer_auth(token)
                .json(&serde_json::json!({"addLabelIds":label_ids,"removeLabelIds":remove}))
                .send()
                .await
                .map_err(MailError::transport)?;
            if !response.status().is_success() {
                return Err(Self::api_error(response.status(), "modify"));
            }
            let result: LabelMetadata = response.json().await.map_err(MailError::transport)?;
            if result.id.as_deref() != Some(mail.remote_id.as_str()) {
                return Err(MailError::rejected(
                    "Gmail did not confirm the labels. Sync and try again.",
                ));
            }
            Ok(result.label_ids.unwrap_or_default())
        })
    }

    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> BoxFuture<'a, MailResult<SendResult>> {
        Box::pin(async move {
            let prepared = build_message(account, draft)?;
            let token = self.access_token(account).await?;
            let response = self
                .client
                .post(self.gmail_url("gmail/v1/users/me/messages/send"))
                .bearer_auth(token)
                .json(&gmail_send_body(draft, &prepared.gmail_raw))
                .send()
                .await
                .map_err(MailError::transport)?;
            if !response.status().is_success() {
                return Err(Self::api_error(response.status(), "send"));
            }
            let body: serde_json::Value = response.json().await.map_err(MailError::transport)?;
            Ok(SendResult {
                message_id: body.get("id").and_then(|v| v.as_str()).map(str::to_owned),
                sent_copy_warning: None,
            })
        })
    }
}

pub enum LiveTransport {
    Gmail(GmailTransport),
    Imap(ImapSmtpTransport),
}
impl LiveTransport {
    pub fn for_account(account: &StoredAccount) -> Self {
        Self::for_account_with_config(account, None)
    }

    pub fn for_account_with_config(
        account: &StoredAccount,
        oauth_config: Option<GoogleOAuthConfig>,
    ) -> Self {
        if account.account.provider == Provider::Gmail {
            Self::Gmail(oauth_config.map_or_else(GmailTransport::new, GmailTransport::with_config))
        } else {
            Self::Imap(ImapSmtpTransport::new())
        }
    }
}
impl MailTransport for LiveTransport {
    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.sync_inbox(account, limit).await,
                Self::Imap(inner) => inner.sync_inbox(account, limit).await,
            }
        })
    }
    fn sync_sent<'a>(
        &'a self,
        account: &'a StoredAccount,
        bound: usize,
    ) -> BoxFuture<'a, MailResult<SentImport>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.sync_sent(account, bound).await,
                Self::Imap(inner) => inner.sync_sent(account, bound).await,
            }
        })
    }

    fn validate_account<'a>(&'a self, account: &'a StoredAccount) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.validate_account(account).await,
                Self::Imap(inner) => inner.validate_account(account).await,
            }
        })
    }

    fn sync_labels<'a>(
        &'a self,
        account: &'a StoredAccount,
    ) -> BoxFuture<'a, MailResult<Vec<GmailLabel>>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.sync_labels(account).await,
                Self::Imap(inner) => inner.sync_labels(account).await,
            }
        })
    }

    fn fetch_thread<'a>(
        &'a self,
        account: &'a StoredAccount,
        thread_id: &'a str,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.fetch_thread(account, thread_id).await,
                Self::Imap(inner) => inner.fetch_thread(account, thread_id).await,
            }
        })
    }

    fn archive_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<RemoteMoveIdentity>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.archive_remote(account, mail).await,
                Self::Imap(inner) => inner.archive_remote(account, mail).await,
            }
        })
    }
    fn set_unread_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.set_unread_remote(account, mail, unread).await,
                Self::Imap(inner) => inner.set_unread_remote(account, mail, unread).await,
            }
        })
    }
    fn set_unread_remote_batch<'a>(
        &'a self,
        account: &'a StoredAccount,
        mails: &'a [Mail],
        unread: bool,
    ) -> BoxFuture<'a, UnreadBatchResult> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.set_unread_remote_batch(account, mails, unread).await,
                Self::Imap(inner) => inner.set_unread_remote_batch(account, mails, unread).await,
            }
        })
    }
    fn restore_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<RemoteMoveIdentity>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.restore_remote(account, mail).await,
                Self::Imap(inner) => inner.restore_remote(account, mail).await,
            }
        })
    }

    fn trash_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.trash_remote(account, mail).await,
                Self::Imap(inner) => inner.trash_remote(account, mail).await,
            }
        })
    }
    fn update_labels_remote<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        label_ids: &'a [String],
        custom_ids: &'a [String],
    ) -> BoxFuture<'a, MailResult<Vec<String>>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => {
                    inner
                        .update_labels_remote(account, mail, label_ids, custom_ids)
                        .await
                }
                Self::Imap(inner) => {
                    inner
                        .update_labels_remote(account, mail, label_ids, custom_ids)
                        .await
                }
            }
        })
    }

    fn retrieve_attachment<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        file: &'a MailAttachment,
    ) -> BoxFuture<'a, MailResult<Vec<u8>>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.retrieve_attachment(account, mail, file).await,
                Self::Imap(inner) => inner.retrieve_attachment(account, mail, file).await,
            }
        })
    }

    fn retrieve_attachment_stream<'a>(
        &'a self,
        account: &'a StoredAccount,
        mail: &'a Mail,
        file: &'a MailAttachment,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, MailResult<AttachmentByteStream>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => {
                    inner
                        .retrieve_attachment_stream(account, mail, file, cancel)
                        .await
                }
                Self::Imap(inner) => {
                    inner
                        .retrieve_attachment_stream(account, mail, file, cancel)
                        .await
                }
            }
        })
    }

    fn search_provider<'a>(
        &'a self,
        account: &'a StoredAccount,
        plan: ProviderSearchPlan,
        limit: usize,
        known: ProviderSearchKnown,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, MailResult<ProviderSearchFetch>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => {
                    inner
                        .search_provider(account, plan, limit, known, cancel)
                        .await
                }
                Self::Imap(inner) => {
                    inner
                        .search_provider(account, plan, limit, known, cancel)
                        .await
                }
            }
        })
    }

    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> BoxFuture<'a, MailResult<SendResult>> {
        Box::pin(async move {
            match self {
                Self::Gmail(inner) => inner.send_message(account, draft).await,
                Self::Imap(inner) => inner.send_message(account, draft).await,
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockCall {
    Sync {
        account_id: String,
        limit: usize,
    },
    Thread {
        account_id: String,
        thread_id: String,
    },
    Sent {
        account_id: String,
        bound: usize,
    },
    Archive {
        mail_id: String,
    },
    Unread {
        mail_id: String,
        unread: bool,
    },
    UnreadBatch {
        mail_ids: Vec<String>,
        unread: bool,
    },
    Trash {
        mail_id: String,
    },
    Send {
        account_id: String,
        subject: String,
    },
}

pub struct MockTransport {
    inner: Mutex<MockState>,
}
struct MockState {
    inbox: Vec<Mail>,
    thread_messages: Vec<Mail>,
    sent_messages: Vec<Mail>,
    sent_error: Option<String>,
    calls: Vec<MockCall>,
    send_results: Vec<MailResult<SendResult>>,
    sync_error: Option<String>,
    archive_error: Option<String>,
    attachment_bytes: Vec<u8>,
    attachment_cancel_gate: bool,
    move_identity: RemoteMoveIdentity,
    provider_search_fetch: Option<ProviderSearchFetch>,
    unread_batch: MockUnreadBatch,
}

#[derive(Clone, Default)]
enum MockUnreadBatch {
    #[default]
    Success,
    Untouched(Vec<String>),
    Failure {
        error: String,
        untouched: Vec<String>,
        unknown: Vec<String>,
    },
}
impl MockTransport {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(MockState {
                inbox: Vec::new(),
                thread_messages: Vec::new(),
                sent_messages: Vec::new(),
                sent_error: None,
                calls: Vec::new(),
                send_results: Vec::new(),
                sync_error: None,
                archive_error: None,
                attachment_bytes: b"synthetic attachment".to_vec(),
                attachment_cancel_gate: false,
                move_identity: RemoteMoveIdentity::default(),
                provider_search_fetch: None,
                unread_batch: MockUnreadBatch::Success,
            }),
        }
    }
    pub fn with_inbox(messages: Vec<Mail>) -> Self {
        let this = Self::new();
        this.inner.lock().expect("mock transport lock").inbox = messages;
        this
    }
    pub fn set_thread_messages(&self, messages: Vec<Mail>) {
        self.inner
            .lock()
            .expect("mock transport lock")
            .thread_messages = messages;
    }

    pub fn set_sent_messages(&self, messages: Vec<Mail>) {
        self.inner
            .lock()
            .expect("mock transport lock")
            .sent_messages = messages;
    }

    pub fn set_sent_error(&self, error: Option<String>) {
        self.inner.lock().expect("mock transport lock").sent_error = error;
    }

    pub fn push_send_result(&self, result: MailResult<SendResult>) {
        self.inner
            .lock()
            .expect("mock transport lock")
            .send_results
            .push(result);
    }
    pub fn set_sync_error(&self, error: Option<String>) {
        self.inner.lock().expect("mock transport lock").sync_error = error;
    }
    pub fn set_archive_error(&self, error: Option<String>) {
        self.inner
            .lock()
            .expect("mock transport lock")
            .archive_error = error;
    }
    pub fn set_attachment_bytes(&self, bytes: Vec<u8>) {
        self.inner
            .lock()
            .expect("mock transport lock")
            .attachment_bytes = bytes;
    }
    pub fn set_attachment_cancel_gate(&self, enabled: bool) {
        self.inner
            .lock()
            .expect("mock transport lock")
            .attachment_cancel_gate = enabled;
    }
    pub fn set_move_identity(&self, identity: RemoteMoveIdentity) {
        self.inner
            .lock()
            .expect("mock transport lock")
            .move_identity = identity;
    }

    pub fn set_provider_search_fetch(&self, fetch: ProviderSearchFetch) {
        self.inner
            .lock()
            .expect("mock transport lock")
            .provider_search_fetch = Some(fetch);
    }

    pub fn set_unread_batch_untouched(&self, mail_ids: Vec<String>) {
        self.inner.lock().expect("mock transport lock").unread_batch =
            MockUnreadBatch::Untouched(mail_ids);
    }

    pub fn set_unread_batch_failure(
        &self,
        error: &str,
        untouched: Vec<String>,
        unknown: Vec<String>,
    ) {
        self.inner.lock().expect("mock transport lock").unread_batch = MockUnreadBatch::Failure {
            error: error.to_string(),
            untouched,
            unknown,
        };
    }

    pub fn calls(&self) -> Vec<MockCall> {
        self.inner
            .lock()
            .expect("mock transport lock")
            .calls
            .clone()
    }
    fn state(&self) -> std::sync::MutexGuard<'_, MockState> {
        self.inner.lock().expect("mock transport lock")
    }
}
impl Default for MockTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl MailTransport for MockTransport {
    fn sync_sent<'a>(
        &'a self,
        account: &'a StoredAccount,
        bound: usize,
    ) -> BoxFuture<'a, MailResult<SentImport>> {
        Box::pin(async move {
            let mut state = self.state();
            state.calls.push(MockCall::Sent {
                account_id: account.account.id.clone(),
                bound,
            });
            if let Some(error) = state.sent_error.clone() {
                return Err(MailError::transport(error));
            }
            Ok(SentImport {
                truncated: false,
                messages: state
                    .sent_messages
                    .iter()
                    .filter(|mail| mail.account_id == account.account.id)
                    .take(bound)
                    .cloned()
                    .collect(),
            })
        })
    }

    fn fetch_thread<'a>(
        &'a self,
        account: &'a StoredAccount,
        thread_id: &'a str,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            let mut state = self.state();
            state.calls.push(MockCall::Thread {
                account_id: account.account.id.clone(),
                thread_id: thread_id.to_string(),
            });
            Ok(state
                .thread_messages
                .iter()
                .filter(|mail| {
                    mail.account_id == account.account.id
                        && mail.thread_id.as_deref() == Some(thread_id)
                })
                .cloned()
                .collect())
        })
    }

    fn sync_inbox<'a>(
        &'a self,
        account: &'a StoredAccount,
        limit: usize,
    ) -> BoxFuture<'a, MailResult<Vec<Mail>>> {
        Box::pin(async move {
            let mut state = self.state();
            state.calls.push(MockCall::Sync {
                account_id: account.account.id.clone(),
                limit,
            });
            if let Some(error) = state.sync_error.clone() {
                return Err(MailError::transport(error));
            }
            Ok(state
                .inbox
                .iter()
                .filter(|mail| mail.account_id == account.account.id)
                .take(limit.max(1))
                .cloned()
                .collect())
        })
    }
    fn retrieve_attachment<'a>(
        &'a self,
        _account: &'a StoredAccount,
        _mail: &'a Mail,
        _file: &'a MailAttachment,
    ) -> BoxFuture<'a, MailResult<Vec<u8>>> {
        Box::pin(async move { Ok(self.state().attachment_bytes.clone()) })
    }

    fn retrieve_attachment_stream<'a>(
        &'a self,
        _account: &'a StoredAccount,
        _mail: &'a Mail,
        _file: &'a MailAttachment,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, MailResult<AttachmentByteStream>> {
        Box::pin(async move {
            let (bytes, gate) = {
                let state = self.state();
                (state.attachment_bytes.clone(), state.attachment_cancel_gate)
            };
            if !gate {
                return Ok(
                    Box::pin(futures_util::stream::once(async move { Ok(bytes) }))
                        as AttachmentByteStream,
                );
            }
            let first = bytes[..bytes.len().div_ceil(2)].to_vec();
            Ok(Box::pin(async_stream::try_stream! {
                yield first;
                loop {
                    if cancel.load(Ordering::SeqCst) {
                        Err(MailError::Cancelled)?;
                    }
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            }) as AttachmentByteStream)
        })
    }

    fn archive_remote<'a>(
        &'a self,
        _account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<RemoteMoveIdentity>> {
        Box::pin(async move {
            let mut state = self.state();
            state.calls.push(MockCall::Archive {
                mail_id: mail.id.clone(),
            });
            if let Some(error) = state.archive_error.clone() {
                Err(MailError::transport(error))
            } else {
                Ok(state.move_identity.clone())
            }
        })
    }
    fn set_unread_remote<'a>(
        &'a self,
        _account: &'a StoredAccount,
        mail: &'a Mail,
        unread: bool,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            self.state().calls.push(MockCall::Unread {
                mail_id: mail.id.clone(),
                unread,
            });
            Ok(())
        })
    }
    fn set_unread_remote_batch<'a>(
        &'a self,
        _account: &'a StoredAccount,
        mails: &'a [Mail],
        unread: bool,
    ) -> BoxFuture<'a, UnreadBatchResult> {
        Box::pin(async move {
            let behavior = {
                let mut state = self.state();
                state.calls.push(MockCall::UnreadBatch {
                    mail_ids: mails.iter().map(|mail| mail.id.clone()).collect(),
                    unread,
                });
                state.unread_batch.clone()
            };
            match behavior {
                MockUnreadBatch::Success => Ok(UnreadBatchOutcome {
                    untouched_mail_ids: Vec::new(),
                }),
                MockUnreadBatch::Untouched(untouched_mail_ids) => {
                    Ok(UnreadBatchOutcome { untouched_mail_ids })
                }
                MockUnreadBatch::Failure {
                    error,
                    untouched,
                    unknown,
                } => Err(UnreadBatchFailure {
                    error: MailError::transport(error),
                    untouched_mail_ids: untouched,
                    unknown_mail_ids: unknown,
                }),
            }
        })
    }

    fn restore_remote<'a>(
        &'a self,
        _account: &'a StoredAccount,
        _mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<RemoteMoveIdentity>> {
        Box::pin(async move { Ok(self.state().move_identity.clone()) })
    }
    fn trash_remote<'a>(
        &'a self,
        _account: &'a StoredAccount,
        mail: &'a Mail,
    ) -> BoxFuture<'a, MailResult<()>> {
        Box::pin(async move {
            self.state().calls.push(MockCall::Trash {
                mail_id: mail.id.clone(),
            });
            Ok(())
        })
    }
    fn update_labels_remote<'a>(
        &'a self,
        _account: &'a StoredAccount,
        mail: &'a Mail,
        label_ids: &'a [String],
        _custom_ids: &'a [String],
    ) -> BoxFuture<'a, MailResult<Vec<String>>> {
        Box::pin(async move {
            let mut labels = label_ids.to_vec();
            if mail.unread {
                labels.push("UNREAD".into());
            }
            if !mail.archived {
                labels.push("INBOX".into());
            }
            labels.sort();
            labels.dedup();
            Ok(labels)
        })
    }

    fn search_provider<'a>(
        &'a self,
        _account: &'a StoredAccount,
        _plan: ProviderSearchPlan,
        _limit: usize,
        _known: ProviderSearchKnown,
        _cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, MailResult<ProviderSearchFetch>> {
        Box::pin(async move {
            Ok(self
                .state()
                .provider_search_fetch
                .clone()
                .unwrap_or(ProviderSearchFetch {
                    messages: Vec::new(),
                    examined: 0,
                    complete: true,
                    narrowed: Vec::new(),
                    mailboxes: Vec::new(),
                }))
        })
    }

    fn send_message<'a>(
        &'a self,
        account: &'a StoredAccount,
        draft: &'a DraftContent,
    ) -> BoxFuture<'a, MailResult<SendResult>> {
        Box::pin(async move {
            let mut state = self.state();
            state.calls.push(MockCall::Send {
                account_id: account.account.id.clone(),
                subject: draft.subject.clone(),
            });
            if state.send_results.is_empty() {
                Ok(SendResult::default())
            } else {
                state.send_results.remove(0)
            }
        })
    }
}

pub type SharedTransport = Arc<dyn MailTransport>;

#[cfg(test)]
pub(crate) mod test_http {
    pub(crate) fn read_test_request(stream: &mut std::net::TcpStream) -> String {
        use std::io::Read;
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        let content_end = |bytes: &[u8]| {
            let head_end = bytes.windows(4).position(|window| window == b"\r\n\r\n")? + 4;
            let head = std::str::from_utf8(&bytes[..head_end]).ok()?;
            let length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    (name.eq_ignore_ascii_case("content-length"))
                        .then(|| value.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            Some(head_end + length)
        };
        loop {
            if let Some(end) = content_end(&bytes)
                && bytes.len() >= end
            {
                break;
            }
            let read = stream.read(&mut chunk).expect("read test request");
            assert!(read > 0, "test HTTP connection closed early");
            bytes.extend_from_slice(&chunk[..read]);
        }
        String::from_utf8(bytes).expect("test request is utf8")
    }

    pub(crate) fn write_test_response(stream: &mut std::net::TcpStream, body: &str) {
        use std::io::Write;
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream
            .write_all(response.as_bytes())
            .expect("write test response");
    }
}

#[cfg(test)]
pub(crate) mod test_imap {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpStream;
    use std::sync::{Arc, Mutex};

    const HARNESS_RAW_MESSAGE: &[u8] = b"From: Sender <sender@example.org>\r\nTo: owner@example.com\r\nSubject: Harness sync subject\r\nMessage-ID: <harness-sync-1@example.org>\r\nDate: Mon, 1 Jan 2024 00:00:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHarness sync body.\r\n";

    /// Minimal scripted IMAP4rev1 server for the loopback protocol harness.
    /// It speaks just enough of the protocol for the provider's mutation
    /// paths and records every client line for exact-shape assertions.
    pub(crate) struct ImapHarness {
        pub(crate) port: u16,
        commands: Arc<Mutex<Vec<String>>>,
        stop: Arc<std::sync::atomic::AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl ImapHarness {
        pub(crate) fn start(mailboxes: &[(&str, &str)]) -> Self {
            Self::start_with_capability(mailboxes, "IMAP4rev1 UIDPLUS MOVE")
        }

        pub(crate) fn start_with_capability(mailboxes: &[(&str, &str)], capability: &str) -> Self {
            let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                .expect("bind loopback IMAP harness");
            let port = listener.local_addr().expect("harness address").port();
            let commands: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let mailboxes: Vec<(String, String)> = mailboxes
                .iter()
                .map(|(attribute, name)| (attribute.to_string(), name.to_string()))
                .collect();
            let capability = capability.to_string();
            let thread_commands = Arc::clone(&commands);
            let thread_stop = Arc::clone(&stop);
            let thread = std::thread::spawn(move || {
                while !thread_stop.load(std::sync::atomic::Ordering::SeqCst) {
                    let Ok((stream, _)) = listener.accept() else {
                        break;
                    };
                    serve_connection(stream, &mailboxes, &capability, &thread_commands);
                }
            });
            Self {
                port,
                commands,
                stop,
                thread: Some(thread),
            }
        }

        pub(crate) fn commands(&self) -> Vec<String> {
            self.commands.lock().expect("commands lock").clone()
        }
    }

    impl Drop for ImapHarness {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            // Nudge the listener so accept() returns and the thread exits.
            let _ = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, self.port));
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn write_line(stream: &mut TcpStream, line: &str) {
        stream
            .write_all(format!("{line}\r\n").as_bytes())
            .expect("write harness response");
        stream.flush().expect("flush harness response");
    }

    fn serve_connection(
        stream: TcpStream,
        mailboxes: &[(String, String)],
        capability: &str,
        commands: &Arc<Mutex<Vec<String>>>,
    ) {
        let mut writer = stream.try_clone().expect("clone harness stream");
        write_line(&mut writer, "* OK IMAP4rev1 harness ready");
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        loop {
            line.clear();
            let read = reader.read_line(&mut line).unwrap_or(0);
            if read == 0 {
                return;
            }
            let trimmed = line.trim_end().to_string();
            if trimmed.is_empty() {
                continue;
            }
            commands
                .lock()
                .expect("commands lock")
                .push(trimmed.clone());
            let mut parts = trimmed.splitn(3, ' ');
            let tag = parts.next().unwrap_or("a0").to_string();
            let verb = parts.next().unwrap_or_default().to_ascii_uppercase();
            let rest = parts.next().unwrap_or_default().to_string();
            match verb.as_str() {
                "CAPABILITY" => {
                    write_line(&mut writer, &format!("* CAPABILITY {capability}"));
                    write_line(&mut writer, &format!("{tag} OK CAPABILITY completed"));
                }
                "LOGIN" => {
                    write_line(&mut writer, &format!("{tag} OK LOGIN completed"));
                }
                "SELECT" | "EXAMINE" => {
                    for line in [
                        "* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)",
                        "* OK [PERMANENTFLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft \\*)] Flags permitted",
                        "* 1 EXISTS",
                        "* 0 RECENT",
                        "* OK [UIDVALIDITY 4242] UIDs valid",
                        "* OK [UIDNEXT 2] Predicted next UID",
                    ] {
                        write_line(&mut writer, line);
                    }
                    let mode = if verb == "SELECT" {
                        "READ-WRITE"
                    } else {
                        "READ-ONLY"
                    };
                    write_line(&mut writer, &format!("{tag} OK [{mode}] {verb} completed"));
                }
                "IDLE" => {
                    write_line(&mut writer, "+ idling");
                    let mut exists_writer = writer.try_clone().expect("clone");
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(120));
                        let _ = std::io::Write::write_all(&mut exists_writer, b"* 2 EXISTS\r\n");
                        let _ = std::io::Write::flush(&mut exists_writer);
                    });
                    loop {
                        line.clear();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        if line.trim_end().eq_ignore_ascii_case("DONE") {
                            break;
                        }
                    }
                    write_line(&mut writer, &format!("{tag} OK IDLE completed"));
                }
                "LIST" | "LSUB" => {
                    for (attribute, name) in mailboxes {
                        write_line(
                            &mut writer,
                            &format!("* LIST ({attribute}) \"/\" \"{name}\""),
                        );
                    }
                    write_line(&mut writer, &format!("{tag} OK {verb} completed"));
                }
                "CREATE" | "DELETE" | "RENAME" | "SUBSCRIBE" => {
                    write_line(&mut writer, &format!("{tag} OK {verb} completed"));
                }
                "UID" => {
                    let sub = rest
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_ascii_uppercase();
                    match sub.as_str() {
                        "STORE" => {
                            write_line(&mut writer, &format!("{tag} OK STORE completed"));
                        }
                        "COPY" | "MOVE" => {
                            let uid = rest.split_whitespace().nth(1).unwrap_or("0");
                            write_line(
                                &mut writer,
                                &format!("{tag} OK [COPYUID 4242 {uid} 77] {sub} completed"),
                            );
                        }
                        "SEARCH" => {
                            write_line(&mut writer, "* SEARCH 11");
                            write_line(&mut writer, &format!("{tag} OK SEARCH completed"));
                        }
                        "FETCH" => {
                            let requested = rest.split_whitespace().nth(1).unwrap_or("0");
                            // Range/set queries answer with the single canned message.
                            let uid = if requested.chars().all(|ch| ch.is_ascii_digit()) {
                                requested
                            } else {
                                "11"
                            };
                            if rest.to_ascii_uppercase().contains("RFC822.SIZE") {
                                write_line(
                                    &mut writer,
                                    &format!(
                                        "* 1 FETCH (UID {uid} FLAGS (\\Seen) RFC822.SIZE {})",
                                        HARNESS_RAW_MESSAGE.len()
                                    ),
                                );
                            } else if rest.to_ascii_uppercase().contains("BODY.PEEK[]") {
                                use std::io::Write as _;
                                let head = format!(
                                    "* 1 FETCH (UID {uid} FLAGS (\\Seen) BODY[] {{{}}}\r\n",
                                    HARNESS_RAW_MESSAGE.len()
                                );
                                writer
                                    .write_all(head.as_bytes())
                                    .expect("write harness literal head");
                                writer
                                    .write_all(HARNESS_RAW_MESSAGE)
                                    .expect("write harness literal body");
                                writer
                                    .write_all(b")\r\n")
                                    .expect("write harness literal tail");
                                writer.flush().expect("flush harness literal");
                            } else {
                                let envelope = format!(
                                    "* 1 FETCH (UID {uid} ENVELOPE (\"Mon, 1 Jan 2024 00:00:00 +0000\" \"Subject\" ((\"Sender\" NIL \"sender\" \"example.org\")) ((\"Sender\" NIL \"sender\" \"example.org\")) ((\"Sender\" NIL \"sender\" \"example.org\")) ((\"Owner\" NIL \"owner\" \"example.com\")) NIL NIL NIL \"<harness-message-id@example.org>\"))"
                                );
                                write_line(&mut writer, &envelope);
                            }
                            write_line(&mut writer, &format!("{tag} OK FETCH completed"));
                        }
                        _ => {
                            write_line(&mut writer, &format!("{tag} OK UID completed"));
                        }
                    }
                }
                "NOOP" => {
                    write_line(&mut writer, &format!("{tag} OK NOOP completed"));
                }
                "LOGOUT" => {
                    write_line(&mut writer, "* BYE harness logging out");
                    write_line(&mut writer, &format!("{tag} OK LOGOUT completed"));
                    return;
                }
                _ => {
                    write_line(
                        &mut writer,
                        &format!("{tag} BAD unsupported harness command"),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use emc2_core::{Account, AccountCredentials};

    fn account() -> StoredAccount {
        StoredAccount {
            account: Account {
                id: "a".into(),
                email: "owner@example.com".into(),
                name: Some("Owner".into()),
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

    fn draft() -> DraftContent {
        DraftContent {
            html: None,
            invitation: None,
            cc: Some(vec!["cc@example.com".into()]),
            bcc: Some(vec!["hidden@example.com".into()]),
            attachments: None,
            to: vec!["visible@example.com".into()],
            subject: "confidential".into(),
            body: "body".into(),
            in_reply_to: None,
            thread_id: None,
            references: None,
            send_unknown: None,
        }
    }

    #[test]
    fn google_authorization_url_uses_loopback_state_and_pkce() {
        let verifier = "synthetic-verifier";
        let challenge = pkce_challenge(verifier);
        let url = Url::parse(&google_authorization_url(
            "client.apps.googleusercontent.com",
            "http://127.0.0.1:45678/oauth/google/callback",
            "synthetic-state",
            &challenge,
            Some("owner@gmail.com"),
            false,
        ))
        .expect("authorization URL parses");
        assert_eq!(url.host_str(), Some("accounts.google.com"));
        let query: BTreeMap<String, String> = url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        assert_eq!(
            query.get("redirect_uri").map(String::as_str),
            Some("http://127.0.0.1:45678/oauth/google/callback")
        );
        assert_eq!(
            query.get("state").map(String::as_str),
            Some("synthetic-state")
        );
        assert_eq!(
            query.get("code_challenge").map(String::as_str),
            Some(challenge.as_str())
        );
        assert_eq!(
            query.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert_eq!(
            query.get("access_type").map(String::as_str),
            Some("offline")
        );
        assert_eq!(query.get("prompt").map(String::as_str), Some("consent"));
        assert_eq!(
            query.get("scope").map(String::as_str),
            Some("https://www.googleapis.com/auth/gmail.modify")
        );
        assert_eq!(
            query.get("login_hint").map(String::as_str),
            Some("owner@gmail.com")
        );
    }

    #[test]
    fn google_authorization_url_adds_exact_calendar_scopes_when_requested() {
        let challenge = pkce_challenge("synthetic-verifier");
        let url = Url::parse(&google_authorization_url(
            "client.apps.googleusercontent.com",
            "http://127.0.0.1:45678/oauth/google/callback",
            "synthetic-state",
            &challenge,
            Some("owner@gmail.com"),
            true,
        ))
        .expect("authorization URL parses");
        let query: BTreeMap<String, String> = url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        let expected = format!(
            "https://www.googleapis.com/auth/gmail.modify {} {}",
            emc2_core::GOOGLE_CALENDAR_EVENT_SCOPES.join(" "),
            emc2_core::GOOGLE_CALENDAR_FREEBUSY_SCOPE
        );
        assert_eq!(
            query.get("scope").map(String::as_str),
            Some(expected.as_str())
        );
    }

    #[test]
    fn parse_callback_accepts_code_and_rejects_wrong_path_or_missing_state() {
        let accepted = parse_callback_request(
            "GET /oauth/google/callback?state=state-1&code=code-1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        )
        .expect("valid callback");
        assert_eq!(
            accepted,
            OAuthCallback::Code {
                state: "state-1".into(),
                code: "code-1".into(),
            }
        );
        assert_eq!(
            parse_callback_request("GET /not-google?state=state-1&code=code-1 HTTP/1.1\r\n\r\n"),
            Err(CallbackParseError::WrongPath)
        );
        assert_eq!(
            parse_callback_request("GET /oauth/google/callback?code=code-1 HTTP/1.1\r\n\r\n"),
            Err(CallbackParseError::MissingState)
        );
        assert_eq!(
            parse_callback_request(
                "GET /oauth/google/callback?state=state-1&code=one&code=two HTTP/1.1\r\n\r\n"
            ),
            Err(CallbackParseError::Malformed)
        );
        assert_eq!(
            parse_callback_request(
                "POST /oauth/google/callback?state=state-1&code=code-1 HTTP/1.1\r\n\r\n"
            ),
            Err(CallbackParseError::Malformed)
        );
    }

    #[test]
    fn google_oauth_config_debug_redacts_secret() {
        let config = GoogleOAuthConfig {
            client_id: "client-id".into(),
            client_secret: Some("very-secret-value".into()),
        };
        let rendered = format!("{config:?}");
        assert!(rendered.contains("<redacted>"));
        assert!(!rendered.contains("very-secret-value"));
    }

    #[test]
    fn google_oauth_config_from_config_uses_encrypted_values() {
        let mut values = BTreeMap::new();
        values.insert(
            GOOGLE_CLIENT_ID_KEY.to_string(),
            "stored-client".to_string(),
        );
        values.insert(
            GOOGLE_CLIENT_SECRET_KEY.to_string(),
            "stored-secret".to_string(),
        );
        let config = GoogleOAuthConfig::from_config(&values).expect("stored config resolves");
        assert_eq!(config.client_id, "stored-client");
        assert_eq!(config.client_secret.as_deref(), Some("stored-secret"));
    }

    #[test]
    fn smtp_wire_form_hides_bcc_but_envelope_includes_it() {
        let prepared = build_message(&account(), &draft()).unwrap();
        let raw = String::from_utf8(prepared.smtp_raw).unwrap();
        assert!(!raw.to_ascii_lowercase().contains("\nbcc:"), "{raw}");
        assert!(raw.to_ascii_lowercase().contains("\ncc: cc@example.com"));
        let recipients: Vec<_> = prepared
            .envelope
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert!(recipients.contains(&"hidden@example.com".into()));
        assert_eq!(
            prepared.envelope.from().map(ToString::to_string).as_deref(),
            Some("owner@example.com")
        );
    }

    #[test]
    fn invitation_drafts_include_a_parseable_text_calendar_part() {
        let invitation = emc2_core::Invitation {
            uid: "outgoing-1".into(),
            sequence: 2,
            method: emc2_core::InvitationMethod::Reply,
            organizer: "organizer@example.com".into(),
            attendees: vec![emc2_core::InvitationAttendee {
                email: "owner@example.com".into(),
                response: emc2_core::InvitationResponse::Accepted,
            }],
            title: "Planning".into(),
            start: "2026-12-10T10:00:00.000Z".into(),
            end: "2026-12-10T11:00:00.000Z".into(),
            all_day: false,
            location: None,
            notes: None,
            meet_link: None,
        };
        let mut content = draft();
        content.invitation = serde_json::to_value(invitation).ok();
        let prepared = build_message(&account(), &content).unwrap();
        let raw = String::from_utf8_lossy(&prepared.smtp_raw);
        assert!(raw.contains("text/calendar"), "{raw}");
        assert!(raw.contains("invitation.ics"), "{raw}");
        let parsed =
            crate::mime::parse_raw_message(&prepared.smtp_raw, "a", "outgoing-test", Some("sent"))
                .expect("outgoing calendar MIME parses");
        assert!(matches!(
            parsed.invitation,
            Some(emc2_core::MailInvitation::Ok { .. })
        ));
    }

    #[test]
    fn gmail_wire_form_keeps_bcc_only_for_provider_envelope_semantics() {
        let prepared = build_message(&account(), &draft()).unwrap();
        let gmail = String::from_utf8(prepared.gmail_raw).unwrap();
        assert!(
            gmail
                .to_ascii_lowercase()
                .contains("\nbcc: hidden@example.com")
        );
    }

    fn mailbox(name: &str, attributes: &[&str]) -> MailboxInfo {
        MailboxInfo {
            name: name.into(),
            leaf_name: name.into(),
            attributes: attributes
                .iter()
                .map(|attribute| attribute.to_ascii_lowercase())
                .collect(),
        }
    }

    #[test]
    fn mailbox_attributes_are_case_normalized_for_special_use_checks() {
        assert_eq!(
            mailbox_attribute(&imap::types::NameAttribute::from("\\Sent")),
            "\\sent"
        );
        assert_eq!(
            mailbox_attribute(&imap::types::NameAttribute::from("\\NoSelect")),
            "\\noselect"
        );
    }

    #[test]
    fn sent_folder_resolution_prefers_special_use_over_name_heuristics() {
        let folders = vec![mailbox("Sent", &[]), mailbox("Mail/Envoyés", &["\\Sent"])];
        assert_eq!(
            resolve_sent_folder(&folders),
            SentFolderResolution::Existing("Mail/Envoyés".into())
        );
    }

    #[test]
    fn sent_folder_resolution_uses_selectable_name_heuristic() {
        let folders = vec![mailbox("Sent Items", &[])];
        assert_eq!(
            resolve_sent_folder(&folders),
            SentFolderResolution::Existing("Sent Items".into())
        );
    }

    #[test]
    fn sent_folder_resolution_creates_sent_when_no_selectable_folder_matches() {
        let folders = vec![
            mailbox("Archive", &[]),
            mailbox("Sent Items", &["\\NoSelect"]),
        ];
        assert_eq!(
            resolve_sent_folder(&folders),
            SentFolderResolution::Create("Sent".into())
        );
    }

    #[test]
    fn sent_import_requires_one_selectable_declared_folder() {
        let folders = vec![
            mailbox("Sent", &["\\Sent"]),
            mailbox("Gesendet", &["\\Sent"]),
        ];
        assert!(unique_sent_import_folder(&folders, true).is_err());
        let folders = vec![mailbox("Sent", &["\\Sent", "\\NoSelect"])];
        assert!(unique_sent_import_folder(&folders, true).is_err());
        let folders = vec![mailbox("INBOX", &["\\Sent"])];
        assert!(unique_sent_import_folder(&folders, true).is_err());
        let folders = vec![mailbox("Sent", &["\\Sent"])];
        assert_eq!(
            unique_sent_import_folder(&folders, true).expect("unique sent"),
            "Sent"
        );
    }

    #[test]
    fn sent_import_localized_fallback_rejects_ambiguity_and_extension_conflicts() {
        let folders = vec![mailbox("Gesendete Elemente", &[])];
        assert_eq!(
            unique_sent_import_folder(&folders, false).expect("localized sent"),
            "Gesendete Elemente"
        );
        let folders = vec![mailbox("Sent", &[]), mailbox("Éléments envoyés", &[])];
        assert!(unique_sent_import_folder(&folders, false).is_err());
        let folders = vec![mailbox("Sent", &["\\Archive"])];
        assert!(
            unique_sent_import_folder(&folders, true).is_err(),
            "authoritative non-Sent special use must not fall back to the name"
        );
        assert_eq!(
            unique_sent_import_folder(&folders, false).expect("name fallback"),
            "Sent"
        );
    }

    #[test]
    fn gmail_imap_does_not_append_a_duplicate_sent_copy() {
        assert!(!should_append_sent_copy(Provider::GmailImap));
        for provider in [
            Provider::Icloud,
            Provider::Fastmail,
            Provider::Yahoo,
            Provider::Imap,
        ] {
            assert!(should_append_sent_copy(provider));
        }
    }

    #[test]
    fn gmail_send_body_includes_thread_id_only_when_present() {
        let mut threaded = draft();
        threaded.thread_id = Some("thread-1".into());
        let body = gmail_send_body(&threaded, b"raw");
        assert_eq!(
            body.get("threadId").and_then(serde_json::Value::as_str),
            Some("thread-1")
        );
        assert_eq!(
            body.get("raw").and_then(serde_json::Value::as_str),
            Some("cmF3")
        );

        let unthreaded = gmail_send_body(&draft(), b"raw");
        assert!(unthreaded.get("threadId").is_none());
    }

    #[test]
    fn gmail_rejected_statuses_match_the_typescript_send_set() {
        for status in [400, 401, 403, 404, 413, 429] {
            let status = reqwest::StatusCode::from_u16(status).unwrap();
            assert!(
                matches!(
                    GmailTransport::api_error(status, "send"),
                    MailError::Rejected(_)
                ),
                "HTTP {status} must be a definite rejection"
            );
        }
        for status in [402, 408, 422, 451, 500, 503] {
            let status = reqwest::StatusCode::from_u16(status).unwrap();
            assert!(
                matches!(
                    GmailTransport::api_error(status, "send"),
                    MailError::Transport(_)
                ),
                "HTTP {status} must remain uncertain"
            );
        }
    }

    #[test]
    fn gmail_metadata_recovery_builds_remote_attachment_records() {
        let part = GmailPart {
            mime_type: Some("multipart/mixed".into()),
            filename: None,
            headers: None,
            body: None,
            parts: Some(vec![GmailPart {
                mime_type: Some("Application/PDF".into()),
                filename: Some("bad/name\u{0}.pdf".into()),
                headers: None,
                body: Some(GmailPartBody {
                    attachment_id: Some("part-1".into()),
                    size: Some(1234),
                }),
                parts: None,
            }]),
        };
        let mut files = Vec::new();
        collect_gmail_attachments("account-1", "remote-1", &part, 0, &mut files).unwrap();
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(file.filename, "bad_name_.pdf");
        assert_eq!(file.content_type, "application/pdf");
        assert_eq!(file.size, 1234);
        assert_eq!(file.remote_part.as_deref(), Some("part-1"));
        assert_eq!(file.unavailable, Some(true));
        assert_eq!(file.size_is_estimate, None);
        let mut digest = Sha256::new();
        digest.update(b"account-1:remote-1:gmail:part-1");
        assert_eq!(file.id, format!("{:x}", digest.finalize()));
    }

    #[test]
    fn imap_attachment_part_decoding_handles_mime_transfer_encodings() {
        assert_eq!(
            decode_imap_part(b"aGVsbG8=", &imap_proto::types::ContentEncoding::Base64).unwrap(),
            b"hello"
        );
        assert_eq!(
            decode_imap_part(
                b"hello=20world",
                &imap_proto::types::ContentEncoding::QuotedPrintable
            )
            .unwrap(),
            b"hello world"
        );
        assert_eq!(
            decode_imap_part(b"raw", &imap_proto::types::ContentEncoding::Binary).unwrap(),
            b"raw"
        );
    }

    #[test]
    fn imap_metadata_recovery_builds_estimated_remote_part_records() {
        use imap_proto::types::{
            BodyContentCommon, BodyContentSinglePart, BodyStructure, ContentEncoding, ContentType,
        };
        fn common(
            ty: &'static str,
            subtype: &'static str,
            name: Option<&'static str>,
        ) -> BodyContentCommon<'static> {
            BodyContentCommon {
                ty: ContentType {
                    ty,
                    subtype,
                    params: name.map(|name| vec![("name", name)]),
                },
                disposition: None,
                language: None,
                location: None,
            }
        }
        fn other(
            encoding: ContentEncoding<'static>,
            octets: u32,
        ) -> BodyContentSinglePart<'static> {
            BodyContentSinglePart {
                id: None,
                md5: None,
                description: None,
                transfer_encoding: encoding,
                octets,
            }
        }
        let structure = BodyStructure::Multipart {
            common: common("multipart", "mixed", None),
            bodies: vec![
                BodyStructure::Text {
                    common: common("text", "plain", None),
                    other: other(ContentEncoding::SevenBit, 10),
                    lines: 1,
                    extension: None,
                },
                BodyStructure::Basic {
                    common: common("application", "pdf", Some("est.pdf")),
                    other: other(ContentEncoding::Base64, 101),
                    extension: None,
                },
            ],
            extension: None,
        };
        let mut files = Vec::new();
        let mut nodes = 0;
        collect_imap_attachments(
            "account-1",
            "remote-1",
            &structure,
            &mut Vec::new(),
            0,
            &mut nodes,
            &mut files,
        )
        .unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].filename, "est.pdf");
        assert_eq!(files[0].remote_part.as_deref(), Some("2"));
        assert_eq!(files[0].size, 76);
        assert_eq!(files[0].size_is_estimate, Some(true));
        assert_eq!(files[0].unavailable, Some(true));
        let mut digest = Sha256::new();
        digest.update(b"account-1:remote-1:imap:2");
        assert_eq!(files[0].id, format!("{:x}", digest.finalize()));
    }

    #[test]
    fn gmail_metadata_headers_are_bounded_and_inert() {
        let headers = vec![
            GmailHeader {
                name: Some("Subject".into()),
                value: Some("hello\r\nInjected: yes".repeat(600)),
            },
            GmailHeader {
                name: Some("X-Other".into()),
                value: Some("ignored".into()),
            },
        ];
        let source = metadata_body_source(&headers);
        assert!(source.contains("Subject: hello  Injected: yes"));
        assert!(!source.contains("X-Other"));
        assert!(source.contains("Attachments can be downloaded separately."));
        assert!(source.len() < 10240);
    }

    #[test]
    fn gmail_and_imap_provider_search_queries_match_electron_translation() {
        let plan = emc2_core::provider_search_plan(
            "invoice from:person@example.com -subject:spam is:unread is:pinned body:secret after:2024-01-02",
        )
        .unwrap();
        let (gmail, gmail_narrowed) = gmail_search_query(&plan);
        assert!(gmail.contains("invoice"));
        assert!(gmail.contains("from:\"person@example.com\""));
        assert!(gmail.contains("-subject:\"spam\""));
        assert!(gmail.contains("is:unread"));
        assert!(gmail.contains("\"secret\""));
        assert!(gmail.contains("after:"));
        assert_eq!(gmail_narrowed, vec!["is:pinned", "body:"]);

        let (imap, imap_narrowed) = imap_search_query(&plan).unwrap();
        for expected in [
            "TEXT \"invoice\"",
            "FROM \"person@example.com\"",
            "NOT SUBJECT \"spam\"",
            "UNSEEN",
            "BODY \"secret\"",
            "SINCE ",
        ] {
            assert!(imap.contains(expected), "{imap} missing {expected}");
        }
        assert_eq!(imap_narrowed, vec!["is:pinned"]);
    }

    #[test]
    fn imap_batch_eligibility_matches_plain_nonzero_inbox_uids() {
        let mut mail = Mail::new(
            "local",
            "a",
            "777:42",
            "Sender",
            "sender@example.org",
            "owner@example.com",
            "Subject",
            "Preview",
            "Body",
            1,
        );
        assert_eq!(imap_batch_uid(&mail), Some(("777".to_string(), 42)));
        mail.remote_id = "777:042".into();
        assert_eq!(imap_batch_uid(&mail), None);
        mail.remote_id = "777:0".into();
        assert_eq!(imap_batch_uid(&mail), None);
        mail.remote_id = "777:42".into();
        mail.archived = true;
        assert_eq!(imap_batch_uid(&mail), None);
        mail.archived = false;
        mail.mailbox = Some(emc2_core::MailMailbox {
            path: "Archive".into(),
            uid_validity: "777".into(),
            uid: 42,
        });
        assert_eq!(imap_batch_uid(&mail), None);
        mail.mailbox = None;
        mail.direction = Some(MailDirection::Sent);
        assert_eq!(imap_batch_uid(&mail), None);
    }

    #[test]
    fn copyuid_response_requires_the_single_source_and_positive_destination() {
        let response = b"* OK [COPYUID 777 42 108] copy completed
";
        assert_eq!(
            parse_copyuid(response, 42).unwrap(),
            Some(ImapCopyIdentity {
                uid_validity: 777,
                uid: 108,
            })
        );
        assert_eq!(
            parse_copyuid(
                b"* OK copy completed
",
                42
            )
            .unwrap(),
            None
        );
        for invalid in [
            b"* OK [COPYUID 0 42 108]
"
            .as_slice(),
            b"* OK [COPYUID 777 43 108]
"
            .as_slice(),
            b"* OK [COPYUID 777 42 0]
"
            .as_slice(),
            b"* OK [COPYUID 777 42]
"
            .as_slice(),
        ] {
            assert!(parse_copyuid(invalid, 42).is_err());
        }
    }

    struct ScriptedImap {
        input: Vec<u8>,
        offset: usize,
        output: Vec<u8>,
    }

    impl ScriptedImap {
        fn new(input: Vec<u8>) -> Self {
            Self {
                input,
                offset: 0,
                output: Vec::new(),
            }
        }
    }

    impl Read for ScriptedImap {
        fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
            let available = self.input.len().saturating_sub(self.offset);
            let count = available.min(output.len());
            output[..count].copy_from_slice(&self.input[self.offset..self.offset + count]);
            self.offset += count;
            Ok(count)
        }
    }

    impl Write for ScriptedImap {
        fn write(&mut self, input: &[u8]) -> std::io::Result<usize> {
            self.output.extend_from_slice(input);
            Ok(input.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn scripted_fetch_response(uid: u32, part_id: &str, literal: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "* 1 FETCH (UID {uid} BODY[{part_id}] {{{}}}\r\n",
            literal.len()
        )
        .into_bytes();
        response.extend_from_slice(literal);
        response.extend_from_slice(b")\r\nmc0001 OK Fetch completed\r\n");
        response
    }

    #[test]
    fn manual_imap_literal_stream_decodes_base64_in_socket_sized_chunks() {
        let payload: Vec<u8> = (0..=251u8).cycle().take(200_000).collect();
        let encoded = base64::engine::general_purpose::STANDARD.encode(&payload);
        let mut wire = Vec::new();
        for line in encoded.as_bytes().chunks(76) {
            wire.extend_from_slice(line);
            wire.extend_from_slice(b"\r\n");
        }
        let response = scripted_fetch_response(42, "2", &wire);
        let scripted = ScriptedImap::new(response);
        let mut imap = ManualImap {
            stream: scripted,
            tag: 0,
        };
        let mut decoder =
            ImapTransferDecoder::new(&imap_proto::types::ContentEncoding::Base64).expect("decoder");
        let cancel = AtomicBool::new(false);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let total = imap
            .stream_part(42, "2", &mut decoder, &cancel, &tx)
            .expect("literal streams");
        assert_eq!(total, payload.len() as u64);
        assert!(
            String::from_utf8_lossy(&imap.stream.output)
                .contains("mc0001 UID FETCH 42 (UID BODY.PEEK[2])")
        );
        let mut chunks = Vec::new();
        let mut decoded = Vec::new();
        while let Ok(chunk) = rx.try_recv() {
            let chunk = chunk.expect("chunk");
            decoded.extend_from_slice(&chunk);
            chunks.push(chunk.len());
        }
        assert_eq!(decoded, payload);
        assert!(chunks.len() > 1, "expected incremental chunks: {chunks:?}");
    }

    #[test]
    fn manual_imap_literal_stream_rejects_wrong_uid_before_decoding() {
        let response = scripted_fetch_response(43, "2", b"QUJD");
        let scripted = ScriptedImap::new(response);
        let mut imap = ManualImap {
            stream: scripted,
            tag: 0,
        };
        let mut decoder =
            ImapTransferDecoder::new(&imap_proto::types::ContentEncoding::Base64).expect("decoder");
        let cancel = AtomicBool::new(false);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let error = imap
            .stream_part(42, "2", &mut decoder, &cancel, &tx)
            .expect_err("uid mismatch rejects");
        assert!(matches!(error, MailError::Rejected(_)));
    }

    #[test]
    fn imap_streaming_transfer_decoders_match_whole_input_decoding_across_chunks() {
        let payload: Vec<u8> = (0..=255u8).cycle().take(8191).collect();
        let encoded = base64::engine::general_purpose::STANDARD.encode(&payload);
        for width in [1usize, 2, 3, 4, 5, 7, 64, 1024] {
            let mut decoder = ImapTransferDecoder::new(&imap_proto::types::ContentEncoding::Base64)
                .expect("decoder");
            let mut decoded = Vec::new();
            let chunks: Vec<&[u8]> = encoded.as_bytes().chunks(width).collect();
            for (index, chunk) in chunks.iter().enumerate() {
                decoded.extend(
                    decoder
                        .push(chunk, index + 1 == chunks.len())
                        .unwrap_or_else(|error| {
                            panic!("decode width {width} index {index} chunk {chunk:?}: {error}")
                        }),
                );
            }
            assert_eq!(decoded, payload, "base64 width {width}");
        }

        let mut noncanonical =
            ImapTransferDecoder::new(&imap_proto::types::ContentEncoding::Base64).expect("decoder");
        assert_eq!(noncanonical.push(b"MR", false).expect("prefix"), vec![0x31]);
        assert!(noncanonical.push(b"==", true).expect("padding").is_empty());

        let qp_payload = b"hello world\r\nsoftwrap\xff".as_slice();
        let encoded_qp = "hello=20world\r\nsoft=\r\nwrap=FF";
        for width in [1usize, 2, 3, 4, 5, 8, 64] {
            let mut decoder =
                ImapTransferDecoder::new(&imap_proto::types::ContentEncoding::QuotedPrintable)
                    .expect("decoder");
            let mut decoded = Vec::new();
            let chunks: Vec<&[u8]> = encoded_qp.as_bytes().chunks(width).collect();
            for (index, chunk) in chunks.iter().enumerate() {
                decoded.extend(
                    decoder
                        .push(chunk, index + 1 == chunks.len())
                        .expect("decode chunk"),
                );
            }
            assert_eq!(decoded, qp_payload, "quoted-printable width {width}");
        }

        for (encoded, expected) in [
            ("abc  \r\nxyz", b"abc\r\nxyz".as_slice()),
            ("abc  \nxyz", b"abc\nxyz".as_slice()),
            ("abc  =\r\nxyz", b"abc  xyz".as_slice()),
        ] {
            let mut decoder =
                ImapTransferDecoder::new(&imap_proto::types::ContentEncoding::QuotedPrintable)
                    .expect("decoder");
            assert_eq!(
                decoder.push(encoded.as_bytes(), true).expect("decode"),
                expected,
                "{encoded:?}"
            );
        }
    }

    #[tokio::test]
    async fn gmail_attachment_json_stream_decodes_split_base64_without_buffering() {
        let payload = b"streaming synthetic attachment bytes".repeat(997);
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&payload);
        let response = format!("{{\"size\":{},\"data\":\"{}\"}}", payload.len(), encoded);
        let chunks: Vec<Result<Vec<u8>, std::io::Error>> = response
            .as_bytes()
            .chunks(7)
            .map(|chunk| Ok(chunk.to_vec()))
            .collect();
        let mut stream = gmail_attachment_byte_stream(
            futures_util::stream::iter(chunks),
            Arc::new(AtomicBool::new(false)),
        );
        let mut decoded = Vec::new();
        let mut yielded = 0usize;
        while let Some(chunk) = stream.next().await {
            yielded += 1;
            decoded.extend(chunk.expect("stream chunk"));
        }
        assert_eq!(decoded, payload);
        assert!(yielded > 1, "response was not decoded incrementally");
    }

    #[tokio::test]
    async fn gmail_attachment_json_stream_rejects_invalid_encoding_size_and_cancellation() {
        async fn stream_error(response: String) -> MailError {
            let chunks: Vec<Result<Vec<u8>, std::io::Error>> = response
                .as_bytes()
                .chunks(5)
                .map(|chunk| Ok(chunk.to_vec()))
                .collect();
            let mut stream = gmail_attachment_byte_stream(
                futures_util::stream::iter(chunks),
                Arc::new(AtomicBool::new(false)),
            );
            while let Some(chunk) = stream.next().await {
                if let Err(error) = chunk {
                    return error;
                }
            }
            panic!("stream unexpectedly succeeded")
        }
        assert!(matches!(
            stream_error("{\"size\":3,\"data\":\"AAAA====\"}".into()).await,
            MailError::Parse
        ));
        assert!(matches!(
            stream_error("{\"size\":99,\"data\":\"QUJD\"}".into()).await,
            MailError::Rejected(_)
        ));

        let cancelled = Arc::new(AtomicBool::new(true));
        let chunks: Vec<Result<Vec<u8>, std::io::Error>> =
            vec![Ok(b"{\"size\":0,\"data\":\"\"}".to_vec())];
        let mut stream =
            gmail_attachment_byte_stream(futures_util::stream::iter(chunks), cancelled);
        assert!(matches!(
            stream.next().await.expect("cancellation item"),
            Err(MailError::Cancelled)
        ));
    }

    #[tokio::test]
    async fn gmail_read_batch_posts_exact_batch_modify_shape() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("bind loopback test server");
        let address = listener.local_addr().expect("test server address");
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept test request");
                let request = test_http::read_test_request(&mut stream);
                let target = request.split_whitespace().nth(1).unwrap_or_default();
                let body = if target == "/token" {
                    r#"{"access_token":"synthetic-access"}"#
                } else if target == "/gmail/v1/users/me/messages/batchModify" {
                    "{}"
                } else {
                    panic!("unexpected Google test endpoint {target}")
                };
                test_http::write_test_response(&mut stream, body);
                requests.push(request);
            }
            requests
        });
        let base = format!("http://{address}");
        let endpoints = GoogleEndpoints::new(format!("{base}/token"), &base, &base);
        let transport = GmailTransport::with_endpoints(
            Some(GoogleOAuthConfig {
                client_id: "synthetic-client".into(),
                client_secret: None,
            }),
            endpoints,
        );
        let mut account = account();
        account.account.provider = Provider::Gmail;
        account.credentials.refresh_token = Some("synthetic-refresh".into());
        let mail = |id: &str| {
            Mail::new(
                id,
                "a",
                format!("{id}-remote"),
                "Sender",
                "sender@example.org",
                "owner@example.com",
                "Subject",
                "Preview",
                "Body",
                1,
            )
        };
        let mails = vec![mail("one"), mail("two")];
        let outcome = transport
            .set_unread_remote_batch(&account, &mails, false)
            .await
            .expect("loopback Gmail batch succeeds");
        assert!(outcome.untouched_mail_ids.is_empty());
        let requests = server.join().expect("test server completes");
        assert_eq!(requests.len(), 2);
        assert!(
            requests[1].starts_with("POST /gmail/v1/users/me/messages/batchModify "),
            "{}",
            requests[1]
        );
        let body = requests[1]
            .split("\r\n\r\n")
            .nth(1)
            .expect("batch request body");
        let body: serde_json::Value = serde_json::from_str(body).expect("batch JSON");
        assert_eq!(
            body,
            serde_json::json!({
                "ids": ["one-remote", "two-remote"],
                "removeLabelIds": ["UNREAD"],
            })
        );
        assert!(
            !body
                .as_object()
                .expect("object")
                .contains_key("addLabelIds")
        );
    }

    fn imap_loopback_account(port: u16) -> StoredAccount {
        let mut account = account();
        account.account.provider = Provider::Imap;
        account.credentials.imap_host = Some("127.0.0.1".into());
        account.credentials.imap_port = Some(port);
        account.credentials.username = Some("owner@example.com".into());
        account.credentials.password = Some("synthetic-password".into());
        account.credentials.smtp_host = Some("127.0.0.1".into());
        account.credentials.smtp_port = Some(2525);
        account
    }

    fn imap_bound_mail(id: &str, uid: u32) -> Mail {
        let mut mail = Mail::new(
            id,
            "a",
            format!("4242:{uid}"),
            "Sender",
            "sender@example.org",
            "owner@example.com",
            "Subject",
            "Preview",
            "Body",
            1,
        );
        mail.mailbox = Some(emc2_core::MailMailbox {
            path: "INBOX".into(),
            uid_validity: "4242".into(),
            uid: u64::from(uid),
        });
        mail
    }

    // The plaintext opt-in is process-global; the mutex serializes every
    // loopback test so it never leaks into another concurrently running test.
    static IMAP_LOOPBACK_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    struct LoopbackPlaintextGuard;

    impl LoopbackPlaintextGuard {
        fn arm() -> Self {
            IMAP_LOOPBACK_PLAINTEXT_TEST.store(true, Ordering::SeqCst);
            Self
        }
    }

    impl Drop for LoopbackPlaintextGuard {
        fn drop(&mut self) {
            IMAP_LOOPBACK_PLAINTEXT_TEST.store(false, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn imap_read_store_uses_exact_non_silent_shape_over_loopback() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[("\\HasNoChildren", "INBOX")]);
        let account = imap_loopback_account(harness.port);
        let transport = ImapSmtpTransport::new();
        transport
            .set_unread_remote(&account, &imap_bound_mail("one", 11), false)
            .await
            .expect("loopback mark-read succeeds");
        let commands = harness.commands();
        let store = commands
            .iter()
            .find(|line| line.to_ascii_uppercase().contains("UID STORE"))
            .expect("store command reached the server");
        assert!(
            store.contains("UID STORE 11 +FLAGS (\\Seen)"),
            "exact non-silent shape: {store}"
        );
        assert!(
            !store.contains(".SILENT"),
            "store must stay non-silent like Electron: {store}"
        );
        assert!(
            commands.iter().any(|line| line.contains("SELECT")),
            "mailbox was selected first"
        );
        assert!(
            commands.iter().any(|line| line.contains("LOGOUT")),
            "session was closed"
        );
    }

    #[tokio::test]
    async fn imap_unread_batch_joins_uids_in_one_store_over_loopback() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[("\\HasNoChildren", "INBOX")]);
        let account = imap_loopback_account(harness.port);
        let transport = ImapSmtpTransport::new();
        let inbound = |id: &str, uid: u32| {
            let mut mail = imap_bound_mail(id, uid);
            // Inbox batch rows carry validity:uid in the remote id only; a
            // mailbox binding marks already-moved mail, which is ineligible.
            mail.mailbox = None;
            mail
        };
        let mails = vec![inbound("one", 11), inbound("two", 12)];
        let outcome = transport
            .set_unread_remote_batch(&account, &mails, true)
            .await
            .expect("loopback mark-unread batch succeeds");
        assert!(outcome.untouched_mail_ids.is_empty());
        let commands = harness.commands();
        let store = commands
            .iter()
            .find(|line| line.to_ascii_uppercase().contains("UID STORE"))
            .expect("store command reached the server");
        assert!(
            store.contains("UID STORE 11,12 -FLAGS (\\Seen)"),
            "one joined non-silent store: {store}"
        );
    }

    #[tokio::test]
    async fn imap_archive_moves_to_declared_archive_mailbox_over_loopback() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[
            ("\\HasNoChildren", "INBOX"),
            ("\\HasNoChildren \\Archive", "Archive"),
        ]);
        let account = imap_loopback_account(harness.port);
        let transport = ImapSmtpTransport::new();
        let identity = transport
            .archive_remote(&account, &imap_bound_mail("one", 11))
            .await
            .expect("loopback archive succeeds");
        let mailbox = identity.mailbox.expect("rebound mailbox identity");
        assert_eq!(mailbox.path, "Archive");
        assert_eq!(mailbox.uid, 77, "COPYUID target uid rebinds the row");
        assert_eq!(mailbox.uid_validity, "4242");
        let commands = harness.commands();
        let mv = commands
            .iter()
            .find(|line| line.to_ascii_uppercase().contains("UID MOVE"))
            .expect("atomic MOVE reached the server");
        assert!(
            mv.contains("UID MOVE 11"),
            "move targets the validated uid: {mv}"
        );
        assert!(
            mv.contains("Archive"),
            "move targets the declared archive mailbox: {mv}"
        );
    }

    #[tokio::test]
    async fn imap_trash_moves_to_declared_trash_mailbox_over_loopback() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[
            ("\\HasNoChildren", "INBOX"),
            ("\\HasNoChildren \\Trash", "Trash"),
        ]);
        let account = imap_loopback_account(harness.port);
        let transport = ImapSmtpTransport::new();
        transport
            .trash_remote(&account, &imap_bound_mail("one", 11))
            .await
            .expect("loopback trash succeeds");
        let commands = harness.commands();
        let mv = commands
            .iter()
            .find(|line| line.to_ascii_uppercase().contains("UID MOVE"))
            .expect("atomic MOVE reached the server");
        assert!(
            mv.contains("UID MOVE 11") && mv.contains("Trash"),
            "trash targets the declared mailbox: {mv}"
        );
    }

    #[tokio::test]
    async fn imap_mutation_fails_closed_when_server_rejects_store() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .expect("bind rejecting harness");
        let port = listener.local_addr().expect("address").port();
        std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Write};
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let mut writer = stream.try_clone().expect("clone");
            writer
                .write_all(b"* OK IMAP4rev1 harness ready\r\n")
                .expect("greeting");
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let trimmed = line.trim_end().to_string();
                if trimmed.is_empty() {
                    continue;
                }
                let mut parts = trimmed.splitn(3, ' ');
                let tag = parts.next().unwrap_or("a0").to_string();
                let verb = parts.next().unwrap_or_default().to_ascii_uppercase();
                let rest = parts.next().unwrap_or_default().to_ascii_uppercase();
                let respond = |writer: &mut std::net::TcpStream, text: String| {
                    writer
                        .write_all(format!("{text}\r\n").as_bytes())
                        .expect("write");
                    writer.flush().expect("flush");
                };
                match verb.as_str() {
                    "CAPABILITY" => {
                        respond(&mut writer, "* CAPABILITY IMAP4rev1 UIDPLUS MOVE".into());
                        respond(&mut writer, format!("{tag} OK CAPABILITY completed"));
                    }
                    "LOGIN" => respond(&mut writer, format!("{tag} OK LOGIN completed")),
                    "SELECT" => {
                        for line in [
                            "* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)",
                            "* OK [PERMANENTFLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft \\*)] Flags permitted",
                            "* 1 EXISTS",
                            "* 0 RECENT",
                            "* OK [UIDVALIDITY 4242] UIDs valid",
                        ] {
                            respond(&mut writer, line.into());
                        }
                        respond(
                            &mut writer,
                            format!("{tag} OK [READ-WRITE] SELECT completed"),
                        );
                    }
                    "UID" if rest.starts_with("STORE") => {
                        respond(&mut writer, format!("{tag} NO STORE rejected"));
                    }
                    "LOGOUT" => {
                        respond(&mut writer, "* BYE bye".into());
                        respond(&mut writer, format!("{tag} OK LOGOUT completed"));
                        return;
                    }
                    _ => respond(&mut writer, format!("{tag} OK completed")),
                }
            }
        });
        let account = imap_loopback_account(port);
        let transport = ImapSmtpTransport::new();
        let result = transport
            .set_unread_remote(&account, &imap_bound_mail("one", 11), false)
            .await;
        assert!(
            result.is_err(),
            "a rejected STORE must surface as a mutation failure"
        );
    }

    #[tokio::test]
    async fn imap_restore_validates_envelope_and_moves_to_inbox_over_loopback() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[
            ("\\HasNoChildren", "INBOX"),
            ("\\HasNoChildren \\Archive", "Archive"),
        ]);
        let account = imap_loopback_account(harness.port);
        let transport = ImapSmtpTransport::new();
        let mut mail = imap_bound_mail("one", 11);
        mail.archived = true;
        mail.message_id = Some("harness-message-id@example.org".into());
        mail.mailbox = Some(emc2_core::MailMailbox {
            path: "Archive".into(),
            uid_validity: "4242".into(),
            uid: 11,
        });
        let identity = transport
            .restore_remote(&account, &mail)
            .await
            .expect("loopback restore succeeds");
        let commands = harness.commands();
        assert!(
            commands
                .iter()
                .any(|line| line.to_ascii_uppercase().contains("UID FETCH 11")),
            "identity is validated before mutation: {commands:?}"
        );
        let mv = commands
            .iter()
            .find(|line| line.to_ascii_uppercase().contains("UID MOVE"))
            .expect("atomic MOVE reached the server");
        assert!(
            mv.contains("UID MOVE 11") && mv.contains("INBOX"),
            "restore targets the inbox: {mv}"
        );
        let rebound = identity
            .remote_id
            .or_else(|| {
                identity
                    .mailbox
                    .map(|mailbox| format!("{}:{}", mailbox.uid_validity, mailbox.uid))
            })
            .expect("restore rebinds identity");
        assert!(
            rebound.ends_with(":77"),
            "COPYUID target uid rebinds the row: {rebound}"
        );
    }

    #[tokio::test]
    async fn gmail_imap_archive_requires_declared_all_mail_over_loopback() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[("\\HasNoChildren", "INBOX")]);
        let mut account = imap_loopback_account(harness.port);
        account.account.provider = Provider::GmailImap;
        let transport = ImapSmtpTransport::new();
        let result = transport
            .archive_remote(&account, &imap_bound_mail("one", 11))
            .await;
        assert!(
            matches!(result, Err(MailError::Unavailable(_))),
            "Gmail archive without All Mail fails closed: {result:?}"
        );
        let commands = harness.commands();
        assert!(
            !commands
                .iter()
                .any(|line| line.to_ascii_uppercase().contains("UID MOVE")
                    || line.to_ascii_uppercase().contains("UID COPY")),
            "no mutation without a declared target: {commands:?}"
        );
    }

    #[tokio::test]
    async fn gmail_imap_archive_uses_declared_all_mail_over_loopback() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[
            ("\\HasNoChildren", "INBOX"),
            ("\\HasNoChildren \\All", "[Gmail]/All Mail"),
        ]);
        let mut account = imap_loopback_account(harness.port);
        account.account.provider = Provider::GmailImap;
        let transport = ImapSmtpTransport::new();
        transport
            .archive_remote(&account, &imap_bound_mail("one", 11))
            .await
            .expect("loopback Gmail archive succeeds");
        let commands = harness.commands();
        let mv = commands
            .iter()
            .find(|line| line.to_ascii_uppercase().contains("UID MOVE"))
            .expect("atomic MOVE reached the server");
        assert!(
            mv.contains("All Mail"),
            "Gmail archive targets the declared All Mail mailbox: {mv}"
        );
    }

    #[tokio::test]
    async fn imap_inbox_sync_fetches_and_parses_mail_over_loopback() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[("\\HasNoChildren", "INBOX")]);
        let account = imap_loopback_account(harness.port);
        let transport = ImapSmtpTransport::new();
        let mails = transport
            .sync_inbox(&account, 50)
            .await
            .expect("loopback sync succeeds");
        assert_eq!(mails.len(), 1, "one canned message: {}", mails.len());
        let mail = &mails[0];
        assert_eq!(mail.subject, "Harness sync subject");
        assert_eq!(mail.remote_id, "4242:11");
        assert_eq!(mail.address, "sender@example.org");
        assert!(!mail.unread, "the canned message carries \\Seen");
        let binding = mail.mailbox.as_ref().expect("inbox binding");
        assert_eq!(binding.path, "INBOX");
        assert_eq!(binding.uid, 11);
        let commands = harness.commands();
        assert!(
            commands
                .iter()
                .any(|line| line.to_ascii_uppercase().contains("BODY.PEEK[]")),
            "bodies are peeked without setting flags: {commands:?}"
        );
    }

    #[tokio::test]
    async fn imap_provider_search_reaches_archive_mailboxes_over_loopback() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[
            ("\\HasNoChildren", "INBOX"),
            ("\\HasNoChildren \\Archive", "Archive"),
            ("\\HasNoChildren \\Sent", "Sent"),
        ]);
        let account = imap_loopback_account(harness.port);
        let transport = ImapSmtpTransport::new();
        let plan = emc2_core::provider_search_plan("invoice").expect("search plan");
        let outcome = transport
            .search_provider(
                &account,
                plan,
                25,
                Arc::new(|_, _| false),
                Arc::new(AtomicBool::new(false)),
            )
            .await
            .expect("loopback search succeeds");
        let commands = harness.commands();
        let searches: Vec<&String> = commands
            .iter()
            .filter(|line| line.to_ascii_uppercase().contains("UID SEARCH"))
            .collect();
        assert!(
            searches.len() >= 2,
            "both declared roles are searched: {searches:?}"
        );
        assert!(
            searches
                .iter()
                .all(|line| line.contains("TEXT \"invoice\"")),
            "the exact query shape reaches the server: {searches:?}"
        );
        let fetched = commands
            .iter()
            .filter(|line| {
                line.to_ascii_uppercase().contains("UID FETCH") && line.contains("ENVELOPE")
            })
            .count();
        assert!(fetched >= 1, "search hits are read back: {commands:?}");
        let _ = outcome;
    }

    #[tokio::test]
    async fn imap_idle_watch_wakes_on_exists_over_loopback() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[("\\HasNoChildren", "INBOX")]);
        let account = imap_loopback_account(harness.port);
        let started = std::time::Instant::now();
        let result = tokio::task::spawn_blocking(move || imap_inbox_idle_once(&account))
            .await
            .expect("join");
        assert!(result.is_ok(), "idle wakeup succeeds: {result:?}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "the EXISTS wakeup ends the idle promptly"
        );
        let commands = harness.commands();
        assert!(
            commands
                .iter()
                .any(|line| line.to_ascii_uppercase().ends_with(" IDLE")),
            "the watch connection enters IDLE: {commands:?}"
        );
        assert!(
            commands
                .iter()
                .any(|line| line.to_ascii_uppercase().contains("EXAMINE")),
            "the watch connection only examines INBOX: {commands:?}"
        );
    }

    #[tokio::test]
    async fn imap_uidvalidity_mismatch_never_reaches_the_server() {
        let _lock = IMAP_LOOPBACK_ENV_LOCK.lock().await;
        let _guard = LoopbackPlaintextGuard::arm();
        let harness = test_imap::ImapHarness::start(&[("\\HasNoChildren", "INBOX")]);
        let account = imap_loopback_account(harness.port);
        let transport = ImapSmtpTransport::new();
        let mut stale = imap_bound_mail("one", 11);
        stale.remote_id = "9999:11".into();
        let result = transport.set_unread_remote(&account, &stale, false).await;
        assert!(matches!(result, Err(MailError::Conflict(_))));
        let commands = harness.commands();
        assert!(
            !commands
                .iter()
                .any(|line| line.to_ascii_uppercase().contains("UID STORE")),
            "stale rows must never be mutated: {commands:?}"
        );
    }

    #[tokio::test]
    async fn gmail_thread_fetch_uses_thread_listing_and_validates_message_identity() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("bind loopback test server");
        let address = listener.local_addr().expect("test server address");
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().expect("accept test request");
                let request = test_http::read_test_request(&mut stream);
                let target = request.split_whitespace().nth(1).unwrap_or_default();
                let body = if target == "/token" {
                    r#"{"access_token":"synthetic-access"}"#.to_string()
                } else if target == "/gmail/v1/users/me/threads/thread-1?format=minimal" {
                    r#"{"messages":[{"id":"remote-1"}]}"#.to_string()
                } else if target == "/gmail/v1/users/me/messages/remote-1?format=raw" {
                    let raw = b"From: Sender <sender@example.org>\r\nTo: Owner <owner@example.com>\r\nSubject: Thread\r\nDate: Mon, 01 Jan 2024 10:00:00 +0000\r\nMessage-ID: <remote-1@example.org>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nThread body\r\n";
                    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
                    format!(
                        "{{\"id\":\"remote-1\",\"threadId\":\"thread-1\",\"labelIds\":[\"SENT\"],\"internalDate\":\"1700000000000\",\"raw\":\"{encoded}\"}}"
                    )
                } else {
                    panic!("unexpected Google test endpoint {target}")
                };
                test_http::write_test_response(&mut stream, &body);
                requests.push(request);
            }
            requests
        });
        let base = format!("http://{address}");
        let endpoints = GoogleEndpoints::new(format!("{base}/token"), &base, &base);
        let transport = GmailTransport::with_endpoints(
            Some(GoogleOAuthConfig {
                client_id: "synthetic-client".into(),
                client_secret: None,
            }),
            endpoints,
        );
        let mut account = account();
        account.account.provider = Provider::Gmail;
        account.credentials.refresh_token = Some("synthetic-refresh".into());
        let messages = transport
            .fetch_thread(&account, "thread-1")
            .await
            .expect("loopback Gmail thread succeeds");
        assert_eq!(messages.len(), 1);
        let mail = &messages[0];
        assert_eq!(mail.remote_id, "remote-1");
        assert_eq!(mail.thread_id.as_deref(), Some("thread-1"));
        assert_eq!(mail.direction, Some(MailDirection::Sent));
        assert_eq!(mail.date, 1_700_000_000_000);
        assert_eq!(mail.body.trim(), "Thread body");
        assert!(!mail.unread);
        assert_eq!(
            mail.label_ids.as_deref(),
            Some(["SENT".to_string()].as_slice())
        );
        let requests = server.join().expect("test server completes");
        assert_eq!(requests.len(), 3);
        assert!(
            requests[1].starts_with("GET /gmail/v1/users/me/threads/thread-1?format=minimal "),
            "{}",
            requests[1]
        );
        assert!(
            requests[2].starts_with("GET /gmail/v1/users/me/messages/remote-1?format=raw "),
            "{}",
            requests[2]
        );
    }

    #[tokio::test]
    async fn gmail_sent_import_uses_bounded_sent_listing_and_raw_messages() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("bind loopback test server");
        let address = listener.local_addr().expect("test server address");
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().expect("accept test request");
                let request = test_http::read_test_request(&mut stream);
                let target = request.split_whitespace().nth(1).unwrap_or_default();
                let body = if target == "/token" {
                    r#"{"access_token":"synthetic-access"}"#.to_string()
                } else if target == "/gmail/v1/users/me/messages?labelIds=SENT&maxResults=1" {
                    r#"{"messages":[{"id":"sent-remote","threadId":"thread-sent"}],"nextPageToken":"older"}"#.to_string()
                } else if target == "/gmail/v1/users/me/messages/sent-remote?format=raw" {
                    let raw = b"From: Owner <owner@example.com>\r\nTo: Person <person@example.org>\r\nSubject: Sent evidence\r\nDate: Mon, 01 Jan 2024 10:00:00 +0000\r\nMessage-ID: <sent-remote@example.com>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nSent body\r\n";
                    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
                    format!(
                        "{{\"id\":\"sent-remote\",\"threadId\":\"thread-sent\",\"labelIds\":[\"SENT\"],\"internalDate\":\"1700000000000\",\"raw\":\"{encoded}\"}}"
                    )
                } else {
                    panic!("unexpected Google test endpoint {target}")
                };
                test_http::write_test_response(&mut stream, &body);
                requests.push(request);
            }
            requests
        });
        let base = format!("http://{address}");
        let endpoints = GoogleEndpoints::new(format!("{base}/token"), &base, &base);
        let transport = GmailTransport::with_endpoints(
            Some(GoogleOAuthConfig {
                client_id: "synthetic-client".into(),
                client_secret: None,
            }),
            endpoints,
        );
        let mut account = account();
        account.account.provider = Provider::Gmail;
        account.credentials.refresh_token = Some("synthetic-refresh".into());
        let imported = transport
            .sync_sent(&account, 1)
            .await
            .expect("loopback Gmail sent import succeeds");
        assert!(imported.truncated);
        assert_eq!(imported.messages.len(), 1);
        let mail = &imported.messages[0];
        assert_eq!(mail.remote_id, "sent-remote");
        assert_eq!(mail.thread_id.as_deref(), Some("thread-sent"));
        assert_eq!(mail.direction, Some(MailDirection::Sent));
        assert_eq!(mail.date, 1_700_000_000_000);
        assert_eq!(mail.body.trim(), "Sent body");
        assert!(!mail.unread);
        assert_eq!(
            mail.label_ids.as_deref(),
            Some(["SENT".to_string()].as_slice())
        );
        let requests = server.join().expect("test server completes");
        assert_eq!(requests.len(), 3);
        assert!(
            requests[1].starts_with("GET /gmail/v1/users/me/messages?labelIds=SENT&maxResults=1 "),
            "{}",
            requests[1]
        );
        assert!(
            requests[2].starts_with("GET /gmail/v1/users/me/messages/sent-remote?format=raw "),
            "{}",
            requests[2]
        );
    }

    #[test]
    fn imap_seen_store_preflight_matches_imapflow_permanent_flag_rules() {
        let mut mailbox = imap::types::Mailbox::default();
        assert!(seen_store_preflight(&mailbox, false));
        assert!(seen_store_preflight(&mailbox, true));
        mailbox.permanent_flags = vec![imap::types::Flag::Deleted];
        assert!(!seen_store_preflight(&mailbox, false));
        assert!(
            seen_store_preflight(&mailbox, true),
            "removal is always allowed"
        );
        mailbox.permanent_flags = vec![imap::types::Flag::MayCreate];
        assert!(seen_store_preflight(&mailbox, false));
        mailbox.permanent_flags = vec![imap::types::Flag::Seen];
        assert!(seen_store_preflight(&mailbox, false));
        assert_eq!(
            could_not_mark_read_error(false, false).to_string(),
            "Could not mark this email as read. Sync and try again."
        );
        assert_eq!(
            could_not_mark_read_error(true, true).to_string(),
            "Could not mark these emails as unread. Sync and try again."
        );
    }

    #[test]
    fn smtp_rejection_classification_is_limited_to_explicit_4xx_and_5xx_codes() {
        for status in [400, 450, 550, 599] {
            assert!(smtp_response_is_rejection(Some(status)));
        }
        for status in [399, 600] {
            assert!(!smtp_response_is_rejection(Some(status)));
        }
        assert!(!smtp_response_is_rejection(None));
    }

    #[tokio::test]
    async fn gmail_transport_uses_injected_loopback_endpoints() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("bind loopback test server");
        let address = listener.local_addr().expect("test server address");
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept test request");
                let request = test_http::read_test_request(&mut stream);
                let target = request.split_whitespace().nth(1).unwrap_or_default();
                let body = if target == "/token" {
                    "{\"access_token\":\"synthetic-access\"}"
                } else if target.starts_with("/gmail/v1/users/me/messages?") {
                    "{\"messages\":[]}"
                } else {
                    panic!("unexpected Google test endpoint {target}")
                };
                test_http::write_test_response(&mut stream, body);
                requests.push(request);
            }
            requests
        });
        let base = format!("http://{address}");
        let endpoints = GoogleEndpoints::new(format!("{base}/token"), &base, &base);
        let transport = GmailTransport::with_endpoints(
            Some(GoogleOAuthConfig {
                client_id: "synthetic-client".into(),
                client_secret: None,
            }),
            endpoints,
        );
        let mut account = account();
        account.credentials.refresh_token = Some("synthetic-refresh".into());
        let messages = transport
            .sync_inbox(&account, 5)
            .await
            .expect("loopback Gmail sync succeeds");
        assert!(messages.is_empty());
        let requests = server.join().expect("test server completes");
        assert_eq!(requests.len(), 2);
        assert!(requests[0].starts_with("POST /token "));
        assert!(requests[0].contains("refresh_token=synthetic-refresh"));
        assert!(
            requests[1].starts_with("GET /gmail/v1/users/me/messages?labelIds=INBOX&maxResults=5 ")
        );
        assert!(requests[1].contains("authorization: Bearer synthetic-access"));
    }
}
