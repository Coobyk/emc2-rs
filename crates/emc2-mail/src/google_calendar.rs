//! Bounded Google Calendar read synchronization.

use chrono::DateTime;
use emc2_core::{
    BusyPeriod, CalendarEvent, CalendarEventSource, CalendarPerson, CalendarResponse,
    GoogleCalendarConnection, GoogleCalendarError, GoogleCalendarInfo, sha256_hex,
};
use serde::{Deserialize, Serialize};

use crate::provider::{GoogleEndpoints, GoogleOAuthConfig};
use crate::{MailError, MailResult};
use emc2_core::StoredAccount;

const EVENTS_MAX: usize = 5000;
const CALENDARS_MAX: usize = 500;
const SELECTED_MAX: usize = 20;

pub struct GoogleCalendarSyncOutcome {
    pub calendars: Vec<GoogleCalendarInfo>,
    pub selected_ids: Vec<String>,
    pub events: Vec<CalendarEvent>,
    pub synced_at: i64,
}

pub struct GoogleCalendarClient {
    client: reqwest::Client,
    oauth_config: GoogleOAuthConfig,
    endpoints: GoogleEndpoints,
}

impl GoogleCalendarClient {
    pub fn new(oauth_config: GoogleOAuthConfig) -> Self {
        Self::with_endpoints(oauth_config, GoogleEndpoints::default())
    }

    pub fn with_endpoints(oauth_config: GoogleOAuthConfig, endpoints: GoogleEndpoints) -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            oauth_config,
            endpoints,
        }
    }

    fn gmail_url(&self, path: &str) -> String {
        self.endpoints.gmail_url(path)
    }

    fn calendar_url(&self, path: &str) -> String {
        self.endpoints.calendar_url(path)
    }

    async fn access_token(&self, account: &StoredAccount) -> MailResult<String> {
        let refresh = account
            .credentials
            .refresh_token
            .clone()
            .ok_or_else(|| MailError::InvalidInput("missing Gmail refresh token".into()))?;
        self.oauth_config
            .validate()
            .map_err(MailError::InvalidInput)?;
        let mut form = vec![
            ("client_id", self.oauth_config.client_id.clone()),
            ("refresh_token", refresh),
            ("grant_type", "refresh_token".into()),
        ];
        if let Some(secret) = &self.oauth_config.client_secret {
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
            let status = response.status().as_u16();
            let body = response.text().await.unwrap_or_default();
            return Err(calendar_error(status, "token exchange", &body));
        }
        #[derive(Deserialize)]
        struct Token {
            access_token: String,
        }
        Ok(response
            .json::<Token>()
            .await
            .map_err(MailError::transport)?
            .access_token)
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(
        &self,
        token: &str,
        url: &str,
    ) -> MailResult<T> {
        let response = self
            .client
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            let body = response.text().await.unwrap_or_default();
            return Err(calendar_error(status, "calendar read", &body));
        }
        response.json().await.map_err(MailError::transport)
    }

    pub async fn free_busy(
        &self,
        account: &StoredAccount,
        connection: &GoogleCalendarConnection,
        calendar_ids: &[String],
        from: &str,
        to: &str,
        buffer_minutes: u32,
    ) -> MailResult<Vec<BusyPeriod>> {
        if calendar_ids.is_empty() || calendar_ids.len() > SELECTED_MAX {
            return Err(MailError::rejected(
                "An included Google busy read failed. No free times were confirmed.",
            ));
        }
        if !connection.free_busy_access
            || calendar_ids.iter().any(|id| {
                !connection
                    .calendars
                    .iter()
                    .any(|calendar| &calendar.id == id)
            })
        {
            return Err(MailError::rejected(
                "An included Google calendar needs consent or is unavailable. No free times were confirmed. Reconnect explicitly in Calendar, or choose local-only mode.",
            ));
        }
        let token = self.access_token(account).await?;
        #[derive(Deserialize)]
        struct Profile {
            #[serde(rename = "emailAddress")]
            email_address: Option<String>,
        }
        let profile: Profile = self
            .get_json(
                &token,
                &self.gmail_url("gmail/v1/users/me/profile?fields=emailAddress"),
            )
            .await?;
        if !profile
            .email_address
            .is_some_and(|email| email.eq_ignore_ascii_case(&account.account.email))
        {
            return Err(MailError::rejected(
                "Google account identity changed. No free times were confirmed.",
            ));
        }
        let from_ms = DateTime::parse_from_rfc3339(from)
            .map_err(|_| MailError::rejected("Google busy data did not confirm the requested window. No free times were confirmed."))?
            .timestamp_millis();
        let to_ms = DateTime::parse_from_rfc3339(to)
            .map_err(|_| MailError::rejected("Google busy data did not confirm the requested window. No free times were confirmed."))?
            .timestamp_millis();
        let buffer_ms = i64::from(buffer_minutes) * 60_000;
        let time_min = DateTime::from_timestamp_millis(from_ms - buffer_ms)
            .ok_or_else(|| MailError::rejected("Google busy data did not confirm the requested window. No free times were confirmed."))?
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let time_max = DateTime::from_timestamp_millis(to_ms + buffer_ms)
            .ok_or_else(|| MailError::rejected("Google busy data did not confirm the requested window. No free times were confirmed."))?
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let body = serde_json::json!({
            "timeMin": time_min,
            "timeMax": time_max,
            "calendarExpansionMax": 50,
            "groupExpansionMax": 1,
            "items": calendar_ids.iter().map(|id| serde_json::json!({"id": id})).collect::<Vec<_>>(),
        });
        let response = self
            .client
            .post(self.calendar_url("calendar/v3/freeBusy"))
            .bearer_auth(&token)
            .json(&body)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            let body = response.text().await.unwrap_or_default();
            return Err(calendar_error(status, "free/busy read", &body));
        }
        let value: serde_json::Value = response.json().await.map_err(MailError::transport)?;
        let response_min = value.get("timeMin").and_then(serde_json::Value::as_str);
        let response_max = value.get("timeMax").and_then(serde_json::Value::as_str);
        let same_window = response_min
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .is_some_and(|value| value.timestamp_millis() == from_ms - buffer_ms)
            && response_max
                .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
                .is_some_and(|value| value.timestamp_millis() == to_ms + buffer_ms);
        if !same_window
            || value
                .get("groups")
                .and_then(serde_json::Value::as_object)
                .is_some_and(|groups| !groups.is_empty())
        {
            return Err(MailError::rejected(
                "Google busy data did not confirm the requested window. No free times were confirmed.",
            ));
        }
        let calendars = value
            .get("calendars")
            .and_then(serde_json::Value::as_object)
            .ok_or_else(|| {
                MailError::rejected(
                    "An included Google busy read failed. No free times were confirmed.",
                )
            })?;
        let mut periods = Vec::new();
        for id in calendar_ids {
            let calendar = calendars.get(id).ok_or_else(|| {
                MailError::rejected(
                    "An included Google busy read failed. No free times were confirmed.",
                )
            })?;
            if calendar
                .get("errors")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|errors| !errors.is_empty())
            {
                return Err(MailError::rejected(
                    "An included Google busy read failed. No free times were confirmed.",
                ));
            }
            let busy = calendar
                .get("busy")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| {
                    MailError::rejected(
                        "An included Google busy read failed. No free times were confirmed.",
                    )
                })?;
            for period in busy {
                let start = period.get("start").and_then(serde_json::Value::as_str);
                let end = period.get("end").and_then(serde_json::Value::as_str);
                let valid = start
                    .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
                    .zip(end.and_then(|value| DateTime::parse_from_rfc3339(value).ok()))
                    .is_some_and(|(start, end)| end.timestamp_millis() > start.timestamp_millis());
                if !valid || periods.len() >= 10_000 {
                    return Err(MailError::rejected(
                        "Google busy data is incomplete or exceeds the safe limit. No free times were confirmed.",
                    ));
                }
                periods.push(BusyPeriod {
                    start: start.expect("validated start").into(),
                    end: end.expect("validated end").into(),
                });
            }
        }
        Ok(periods)
    }

    pub async fn writer(&self, account: &StoredAccount) -> MailResult<GoogleCalendarWriter> {
        Ok(GoogleCalendarWriter {
            client: self.client.clone(),
            token: self.access_token(account).await?,
            endpoints: self.endpoints.clone(),
        })
    }

    pub async fn sync(
        &self,
        account: &StoredAccount,
        connection: &GoogleCalendarConnection,
        from: &str,
        to: &str,
    ) -> MailResult<GoogleCalendarSyncOutcome> {
        if !connection.access {
            return Err(MailError::InvalidInput(
                "Connect Google Calendar and grant calendar access first.".into(),
            ));
        }
        let token = self.access_token(account).await?;
        let mut calendars = Vec::new();
        let mut page_token: Option<String> = None;
        let mut calendars_complete = false;
        for _ in 0..5 {
            let mut url = self.calendar_url("calendar/v3/users/me/calendarList?maxResults=100");
            if let Some(page) = &page_token {
                url.push_str("&pageToken=");
                url.push_str(&encode_query(page));
            }
            let page: ApiCalendarList = self.get_json(&token, &url).await?;
            for item in page.items.unwrap_or_default() {
                if let Some(id) = opaque_id(item.id)
                    && item.deleted != Some(true)
                    && !calendars
                        .iter()
                        .any(|entry: &GoogleCalendarInfo| entry.id == id)
                {
                    calendars.push(GoogleCalendarInfo {
                        id,
                        name: plain_text(
                            item.summary_override
                                .or(item.summary)
                                .as_deref()
                                .unwrap_or(""),
                            300,
                        )
                        .unwrap_or_else(|| "Calendar".into()),
                        selected: item.selected == Some(true) || item.primary == Some(true),
                    });
                }
            }
            if calendars.len() > CALENDARS_MAX {
                return Err(MailError::rejected("Too many calendars"));
            }
            let next = page
                .next_page_token
                .and_then(|value| opaque_id(Some(value)));
            if next.is_none() {
                calendars_complete = true;
                break;
            }
            if next == page_token {
                return Err(MailError::rejected("Incomplete calendar list"));
            }
            page_token = next;
        }
        if !calendars_complete {
            return Err(MailError::rejected("Incomplete calendar list"));
        }
        let selected_ids = match &connection.selected_ids {
            Some(ids) => ids
                .iter()
                .filter(|id| calendars.iter().any(|calendar| calendar.id == **id))
                .cloned()
                .collect::<Vec<_>>(),
            None => calendars
                .iter()
                .filter(|calendar| calendar.selected)
                .take(SELECTED_MAX)
                .map(|calendar| calendar.id.clone())
                .collect(),
        };
        if selected_ids.len() > SELECTED_MAX {
            return Err(MailError::rejected("Too many calendars"));
        }

        let mut events = Vec::new();
        for calendar in calendars
            .iter()
            .filter(|calendar| selected_ids.contains(&calendar.id))
        {
            let mut page_token: Option<String> = None;
            let mut events_complete = false;
            for _ in 0..10 {
                let mut url = self.calendar_url(&format!(
                    "calendar/v3/calendars/{}/events?timeMin={}&timeMax={}&singleEvents=true&showDeleted=false&maxResults=250&maxAttendees=50",
                    encode_query(&calendar.id),
                    encode_query(from),
                    encode_query(to)
                ));
                if let Some(page) = &page_token {
                    url.push_str("&pageToken=");
                    url.push_str(&encode_query(page));
                }
                let page: ApiEvents = self.get_json(&token, &url).await?;
                for item in page.items.unwrap_or_default() {
                    if events.len() >= EVENTS_MAX {
                        return Err(MailError::rejected("Too many events"));
                    }
                    if let Some(event) = google_event(&item, &account.account.id, calendar)
                        && !events
                            .iter()
                            .any(|existing: &CalendarEvent| existing.id == event.id)
                    {
                        events.push(event);
                    }
                }
                let next = page
                    .next_page_token
                    .and_then(|value| opaque_id(Some(value)));
                if next.is_none() {
                    events_complete = true;
                    break;
                }
                if next == page_token {
                    return Err(MailError::rejected("Incomplete events"));
                }
                page_token = next;
            }
            if !events_complete {
                return Err(MailError::rejected("Incomplete events"));
            }
        }
        events.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.cmp(&b.id)));
        Ok(GoogleCalendarSyncOutcome {
            calendars,
            selected_ids,
            events,
            synced_at: chrono::Utc::now().timestamp_millis(),
        })
    }
}

fn calendar_error(status: u16, action: &str, body: &str) -> MailError {
    let detail = if body.len() <= 1000 { body } else { "" };
    if matches!(status, 400 | 401 | 403 | 404 | 413 | 429) {
        MailError::rejected(format!(
            "Google Calendar {action} rejected with HTTP {status}: {detail}"
        ))
    } else {
        MailError::Transport(format!(
            "Google Calendar {action} failed with HTTP {status}"
        ))
    }
}

pub fn classify_calendar_error(error: &MailError) -> GoogleCalendarError {
    match error {
        MailError::Rejected(message)
            if message.contains("accessNotConfigured") || message.contains("SERVICE_DISABLED") =>
        {
            GoogleCalendarError::ApiDisabled
        }
        MailError::Rejected(message)
            if message.contains("HTTP 401")
                || message.contains("HTTP 403")
                || message.contains("invalid_grant")
                || message.contains("invalid_token")
                || message.contains("PERMISSION_DENIED") =>
        {
            GoogleCalendarError::NeedsConsent
        }
        _ => GoogleCalendarError::SyncFailed,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiCalendarList {
    items: Option<Vec<ApiCalendar>>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiCalendar {
    id: Option<String>,
    summary: Option<String>,
    summary_override: Option<String>,
    selected: Option<bool>,
    primary: Option<bool>,
    deleted: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiEvents {
    items: Option<Vec<ApiEvent>>,
    next_page_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiEvent {
    pub id: Option<String>,
    pub etag: Option<String>,
    pub status: Option<String>,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start: Option<ApiEventDateTime>,
    pub end: Option<ApiEventDateTime>,
    pub attendees: Option<Vec<ApiPerson>>,
    pub attendees_omitted: Option<bool>,
    pub recurrence: Option<Vec<String>>,
    pub recurring_event_id: Option<String>,
    pub organizer: Option<ApiPerson>,
    pub extended_properties: Option<ApiExtendedProperties>,
    pub hangout_link: Option<String>,
    pub html_link: Option<String>,
    pub conference_data: Option<ApiConferenceData>,
    #[serde(rename = "iCalUID")]
    pub i_cal_uid: Option<String>,
    pub sequence: Option<u32>,
    pub updated: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiExtendedProperties {
    pub private: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiEventDateTime {
    pub date: Option<String>,
    pub date_time: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiPerson {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_status: Option<String>,
    #[serde(rename = "self", skip_serializing_if = "Option::is_none")]
    pub self_person: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organizer: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiConferenceData {
    pub entry_points: Option<Vec<ApiEntryPoint>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiEntryPoint {
    pub entry_point_type: Option<String>,
    pub uri: Option<String>,
}

pub struct GoogleCalendarWriter {
    client: reqwest::Client,
    token: String,
    endpoints: GoogleEndpoints,
}

impl GoogleCalendarWriter {
    fn gmail_url(&self, path: &str) -> String {
        self.endpoints.gmail_url(path)
    }

    fn calendar_url(&self, path: &str) -> String {
        self.endpoints.calendar_url(path)
    }

    pub async fn gmail_identity(&self) -> MailResult<String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Profile {
            email_address: Option<String>,
        }
        let profile: Profile = self
            .get_json(&self.gmail_url("gmail/v1/users/me/profile?fields=emailAddress"))
            .await?;
        profile
            .email_address
            .filter(|value| valid_email(value))
            .ok_or_else(|| MailError::rejected("Google identity unavailable"))
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(&self, url: &str) -> MailResult<T> {
        let response = self
            .client
            .get(url)
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            let body = response.text().await.unwrap_or_default();
            return Err(calendar_error(status, "calendar read", &body));
        }
        response.json().await.map_err(MailError::transport)
    }

    pub async fn read_event(&self, calendar_id: &str, remote_id: &str) -> MailResult<ApiEvent> {
        self.get_json(&self.calendar_url(&format!(
            "calendar/v3/calendars/{}/events/{}",
            encode_query(calendar_id),
            encode_query(remote_id)
        )))
        .await
    }

    pub async fn insert_event(&self, body: serde_json::Value) -> MailResult<ApiEvent> {
        let response = self
            .client
            .post(self.calendar_url(
                "calendar/v3/calendars/primary/events?sendUpdates=all&conferenceDataVersion=1",
            ))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            let body = response.text().await.unwrap_or_default();
            return Err(calendar_error(status, "calendar write", &body));
        }
        response.json().await.map_err(MailError::transport)
    }

    pub async fn patch_rsvp(
        &self,
        calendar_id: &str,
        remote_id: &str,
        etag: &str,
        attendees: &[ApiPerson],
    ) -> MailResult<ApiEvent> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Patch {
            attendees: Vec<ApiPerson>,
        }
        let response = self
            .client
            .patch(self.calendar_url(&format!(
                "calendar/v3/calendars/{}/events/{}?sendUpdates=all",
                encode_query(calendar_id),
                encode_query(remote_id)
            )))
            .bearer_auth(&self.token)
            .header("If-Match", etag)
            .json(&Patch {
                attendees: attendees.to_vec(),
            })
            .send()
            .await
            .map_err(MailError::transport)?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            let body = response.text().await.unwrap_or_default();
            return Err(calendar_error(status, "calendar write", &body));
        }
        response.json().await.map_err(MailError::transport)
    }
}

fn encode_query(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

fn opaque_id(value: Option<String>) -> Option<String> {
    let value = value?;
    (value.len() <= 1024
        && !value.is_empty()
        && !value
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '<' | '>')))
    .then_some(value)
}

fn plain_text(value: &str, limit: usize) -> Option<String> {
    let lowered = value.get(..2048).unwrap_or(value).to_lowercase();
    if lowered.contains("<script") || lowered.contains("<style") {
        return None;
    }
    let mut output = String::new();
    let mut tag = false;
    for c in value.chars().take(20000) {
        if tag {
            if c == '>' {
                tag = false;
            }
        } else if c == '<' {
            tag = true;
        } else {
            output.push(c);
        }
    }
    let output: String = output
        .chars()
        .filter(|c| !c.is_control() || c.is_whitespace())
        .take(limit)
        .collect();
    let output = emc2_core::decode_html_entities(output.trim())
        .trim()
        .to_string();
    (!output.is_empty()).then_some(output)
}

fn https(value: Option<&str>) -> Option<String> {
    let value = value?.trim();
    if value.len() > 2000 {
        return None;
    }
    (value.starts_with("https://") && !value.chars().any(char::is_whitespace))
        .then(|| value.to_string())
}

fn valid_email(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && domain.contains('.')
        && !value.chars().any(char::is_whitespace)
        && value.len() <= 320
}

fn person(value: &ApiPerson) -> Option<CalendarPerson> {
    let email = plain_text(value.email.as_deref()?, 320)?;
    if !valid_email(&email) {
        return None;
    }
    let response = match value.response_status.as_deref() {
        Some("accepted") => Some(CalendarResponse::Accepted),
        Some("tentative") => Some(CalendarResponse::Tentative),
        Some("declined") => Some(CalendarResponse::Declined),
        Some("needsAction") => Some(CalendarResponse::NeedsAction),
        _ => None,
    };
    Some(CalendarPerson {
        email,
        name: value
            .display_name
            .as_deref()
            .and_then(|value| plain_text(value, 200)),
        response,
        self_person: value.self_person.filter(|value| *value),
        organizer: value.organizer.filter(|value| *value),
    })
}

pub fn google_event(
    value: &ApiEvent,
    account_id: &str,
    calendar: &GoogleCalendarInfo,
) -> Option<CalendarEvent> {
    let remote_id = opaque_id(value.id.clone())?;
    if value.status.as_deref() == Some("cancelled") {
        return None;
    }
    let start_value = value.start.as_ref()?;
    let end_value = value.end.as_ref()?;
    let all_day = start_value.date.is_some();
    let start = if all_day {
        start_value.date.clone()?
    } else {
        start_value.date_time.clone()?
    };
    let end = if all_day {
        end_value.date.clone()?
    } else {
        end_value.date_time.clone()?
    };
    let valid_start = if all_day {
        chrono::NaiveDate::parse_from_str(&start, "%Y-%m-%d")
            .ok()
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .map(|d| {
                chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(d, chrono::Utc)
                    .timestamp_millis()
            })
    } else {
        DateTime::parse_from_rfc3339(&start)
            .ok()
            .map(|value| value.timestamp_millis())
    };
    let valid_end = if all_day {
        chrono::NaiveDate::parse_from_str(&end, "%Y-%m-%d")
            .ok()
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .map(|d| {
                chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(d, chrono::Utc)
                    .timestamp_millis()
            })
    } else {
        DateTime::parse_from_rfc3339(&end)
            .ok()
            .map(|value| value.timestamp_millis())
    };
    if valid_start
        .zip(valid_end)
        .is_none_or(|(start, end)| end <= start)
    {
        return None;
    }
    let attendees = value
        .attendees
        .as_deref()
        .unwrap_or_default()
        .iter()
        .take(50)
        .filter_map(person)
        .collect::<Vec<_>>();
    let organizer = value.organizer.as_ref().and_then(person).map(|p| p.email);
    let my_response = attendees
        .iter()
        .find(|person| person.self_person == Some(true))
        .and_then(|person| person.response);
    let meet_link = https(value.hangout_link.as_deref()).or_else(|| {
        value
            .conference_data
            .as_ref()?
            .entry_points
            .as_ref()?
            .iter()
            .find(|entry| entry.entry_point_type.as_deref() == Some("video"))
            .and_then(|entry| https(entry.uri.as_deref()))
    });
    let id = format!(
        "google:{}",
        sha256_hex(
            serde_json::to_string(&[account_id, &calendar.id, &remote_id])
                .ok()?
                .as_bytes(),
        )
    );
    Some(CalendarEvent {
        id,
        source: CalendarEventSource::Google,
        title: plain_text(value.summary.as_deref().unwrap_or(""), 300)
            .unwrap_or_else(|| "Untitled event".into()),
        start,
        end,
        all_day,
        account_id: Some(account_id.into()),
        location: value
            .location
            .as_deref()
            .and_then(|value| plain_text(value, 300)),
        description: value
            .description
            .as_deref()
            .and_then(|value| plain_text(value, 5000)),
        meet_link,
        attendees,
        source_mail_id: None,
        remote_id: Some(remote_id),
        calendar_id: Some(calendar.id.clone()),
        calendar_name: Some(calendar.name.clone()),
        color: None,
        html_link: https(value.html_link.as_deref()),
        my_response,
        uid: opaque_id(value.i_cal_uid.clone()),
        sequence: value.sequence,
        organizer,
        cancelled: None,
        revision: 1,
        updated_at: value
            .updated
            .as_deref()
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .map(|value| value.timestamp_millis())
            .unwrap_or(0),
        work_session: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calendar() -> GoogleCalendarInfo {
        GoogleCalendarInfo {
            id: "primary".into(),
            name: "Private calendar".into(),
            selected: true,
        }
    }

    fn event() -> ApiEvent {
        serde_json::from_value(serde_json::json!({
            "id":"remote-1","status":"confirmed","summary":"Planning",
            "start":{"dateTime":"2026-11-10T10:00:00Z"},
            "end":{"dateTime":"2026-11-10T11:00:00Z"},
            "attendees":[{"email":"me@example.com","responseStatus":"accepted","self":true}],
            "organizer":{"email":"boss@example.com"},
            "iCalUID":"uid-1","sequence":2,"updated":"2026-11-01T10:00:00Z",
            "htmlLink":"https://calendar.google.com/event"
        }))
        .expect("event fixture")
    }

    #[test]
    fn google_event_preserves_identity_times_attendees_and_links() {
        let converted = google_event(&event(), "acct", &calendar()).expect("event converts");
        assert_eq!(converted.source, CalendarEventSource::Google);
        assert!(converted.id.starts_with("google:"));
        assert_eq!(converted.remote_id.as_deref(), Some("remote-1"));
        assert_eq!(converted.my_response, Some(CalendarResponse::Accepted));
        assert_eq!(converted.organizer.as_deref(), Some("boss@example.com"));
        assert_eq!(converted.uid.as_deref(), Some("uid-1"));
        assert_eq!(converted.sequence, Some(2));
    }

    #[test]
    fn google_event_rejects_cancelled_bad_times_and_bad_attendees() {
        let mut cancelled = event();
        cancelled.status = Some("cancelled".into());
        assert!(google_event(&cancelled, "acct", &calendar()).is_none());
        let mut bad_end = event();
        bad_end.end = Some(ApiEventDateTime {
            date: None,
            date_time: Some("2026-11-10T10:00:00Z".into()),
        });
        assert!(google_event(&bad_end, "acct", &calendar()).is_none());
        let mut bad_attendee = event();
        bad_attendee.attendees = Some(vec![ApiPerson {
            email: Some("not-an-email".into()),
            display_name: None,
            response_status: Some("accepted".into()),
            self_person: Some(true),
            organizer: None,
        }]);
        let converted = google_event(&bad_attendee, "acct", &calendar()).expect("event converts");
        assert!(converted.attendees.is_empty());
        assert_eq!(converted.my_response, None);
    }

    #[tokio::test]
    async fn google_calendar_uses_injected_loopback_endpoints_for_free_busy() {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .expect("bind loopback test server");
        let address = listener.local_addr().expect("test server address");
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().expect("accept test request");
                let request = crate::provider::test_http::read_test_request(&mut stream);
                let target = request.split_whitespace().nth(1).unwrap_or_default();
                let body = if target == "/token" {
                    "{\"access_token\":\"synthetic-access\"}"
                } else if target == "/gmail/v1/users/me/profile?fields=emailAddress" {
                    "{\"emailAddress\":\"owner@example.com\"}"
                } else if target == "/calendar/v3/freeBusy" {
                    "{\"timeMin\":\"2026-11-10T10:00:00.000Z\",\"timeMax\":\"2026-11-10T11:00:00.000Z\",\"calendars\":{\"primary\":{\"busy\":[]}}}"
                } else {
                    panic!("unexpected Google Calendar test endpoint {target}")
                };
                crate::provider::test_http::write_test_response(&mut stream, body);
                requests.push(request);
            }
            requests
        });
        let base = format!("http://{address}");
        let client = GoogleCalendarClient::with_endpoints(
            GoogleOAuthConfig {
                client_id: "synthetic-client".into(),
                client_secret: None,
            },
            GoogleEndpoints::new(format!("{base}/token"), &base, &base),
        );
        let account = StoredAccount {
            account: emc2_core::Account {
                id: "a".into(),
                email: "owner@example.com".into(),
                name: Some("Owner".into()),
                provider: emc2_core::Provider::Gmail,
                error: None,
                sync_failure: None,
                sync_warning: None,
                sync_status: None,
            },
            has_synced: None,
            credentials: emc2_core::AccountCredentials {
                refresh_token: Some("synthetic-refresh".into()),
                ..Default::default()
            },
        };
        let connection = GoogleCalendarConnection {
            account_id: "a".into(),
            access: true,
            free_busy_access: true,
            generation: "generation".into(),
            calendars: vec![calendar()],
            selected_ids: Some(vec!["primary".into()]),
            error: None,
        };
        let periods = client
            .free_busy(
                &account,
                &connection,
                &["primary".to_string()],
                "2026-11-10T10:00:00Z",
                "2026-11-10T11:00:00Z",
                0,
            )
            .await
            .expect("loopback free/busy read succeeds");
        assert!(periods.is_empty());
        let requests = server.join().expect("test server completes");
        assert_eq!(requests.len(), 3);
        assert!(requests[0].starts_with("POST /token "));
        assert!(requests[1].starts_with("GET /gmail/v1/users/me/profile?fields=emailAddress "));
        assert!(requests[2].starts_with("POST /calendar/v3/freeBusy "));
        assert!(requests[2].contains("authorization: Bearer synthetic-access"));
        assert!(requests[2].contains("\"id\":\"primary\""));
    }
}

#[cfg(test)]
mod error_classification_tests {
    use super::*;

    #[test]
    fn api_disabled_takes_precedence_over_generic_forbidden() {
        let error = MailError::rejected(
            "Google Calendar calendar read rejected with HTTP 403: accessNotConfigured",
        );
        assert_eq!(
            classify_calendar_error(&error),
            GoogleCalendarError::ApiDisabled
        );
        let error = MailError::rejected(
            "Google Calendar calendar read rejected with HTTP 403: PERMISSION_DENIED",
        );
        assert_eq!(
            classify_calendar_error(&error),
            GoogleCalendarError::NeedsConsent
        );
    }
}
