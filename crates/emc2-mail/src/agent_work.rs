use chrono::{NaiveDate, TimeZone};
use emc2_core::{
    AgentGrant, AgentTool, Commitment, CommitmentChange, CommitmentStatus, Mail, Project,
    StoredAccount, sha256_hex,
};
use emc2_store::store::{KIND_ACCOUNT, KIND_AGENT, KIND_COMMITMENT, KIND_MAIL, KIND_PROJECT};
use emc2_store::{MailStore, StoreError, StoreSession};
use serde::{Deserialize, Deserializer, Serialize, de};
use std::marker::PhantomData;
use uuid::Uuid;

use crate::agent::assert_agent;
use crate::error::{MailError, MailResult};

const SOURCE_ERROR: &str = "Choose available source messages from the permitted account.";
const PROJECT_ERROR: &str = "Choose a single-account project with available sources.";
const CREATION_CONFLICT: &str =
    "Creation request conflicts with saved work. Read saved work before continuing.";
const MAX_TEXT_CHARS: usize = 2_000;
const MAX_MAIL_IDS: usize = 200;
const MAX_MAIL_ID_CHARS: usize = 300;
const MAX_TIMESTAMP_MS: i64 = 253_402_300_799_999;

fn strict_optional<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct StrictOptionalVisitor<T>(PhantomData<T>);

    impl<'de, T> de::Visitor<'de> for StrictOptionalVisitor<T>
    where
        T: Deserialize<'de>,
    {
        type Value = Option<T>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("an absent field or a non-null value")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            Err(E::custom("null is not allowed"))
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            Err(E::custom("null is not allowed"))
        }

        fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: Deserializer<'de>,
        {
            T::deserialize(deserializer).map(Some)
        }
    }

    deserializer.deserialize_option(StrictOptionalVisitor(PhantomData))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentProjectInput {
    pub request_id: String,
    pub account_id: String,
    pub name: String,
    pub source_mail_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentCommitmentInput {
    pub request_id: String,
    pub account_id: String,
    pub source_mail_id: String,
    pub text: String,
    pub reason: String,
    pub status: CommitmentStatus,
    #[serde(
        default,
        deserialize_with = "strict_optional",
        skip_serializing_if = "Option::is_none"
    )]
    pub due_at: Option<i64>,
    #[serde(
        default,
        deserialize_with = "strict_optional",
        skip_serializing_if = "Option::is_none"
    )]
    pub due_date: Option<String>,
    #[serde(
        default,
        deserialize_with = "strict_optional",
        skip_serializing_if = "Option::is_none"
    )]
    pub follow_up_at: Option<i64>,
    #[serde(default)]
    pub evidence_mail_ids: Vec<String>,
    #[serde(
        default,
        deserialize_with = "strict_optional",
        skip_serializing_if = "Option::is_none"
    )]
    pub project_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AgentRequestDigest<'a> {
    agent_id: &'a str,
    tool: &'a str,
    request_id: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectDigestInput<'a> {
    name: &'a str,
    source_mail_ids: &'a [String],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CommitmentDigestInput<'a> {
    account_id: &'a str,
    source_mail_id: &'a str,
    text: &'a str,
    reason: &'a str,
    status: CommitmentStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    due_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    due_date: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    follow_up_at: Option<i64>,
    evidence_mail_ids: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    project_id: Option<&'a str>,
}

fn digest_json<T: Serialize>(value: &T) -> String {
    sha256_hex(
        serde_json::to_string(value)
            .expect("digest values are serializable")
            .as_bytes(),
    )
}

fn agent_request_id(agent_id: &str, tool: &str, request_id: &str) -> String {
    format!(
        "agent-{}",
        digest_json(&AgentRequestDigest {
            agent_id,
            tool,
            request_id,
        })
    )
}

fn project_digest(name: &str, source_mail_ids: &[String]) -> String {
    digest_json(&ProjectDigestInput {
        name,
        source_mail_ids,
    })
}

fn commitment_digest(
    account_id: &str,
    source_mail_id: &str,
    text: &str,
    reason: &str,
    status: CommitmentStatus,
    due_at: Option<i64>,
    due_date: Option<&str>,
    follow_up_at: Option<i64>,
    evidence_mail_ids: &[String],
    project_id: Option<&str>,
) -> String {
    digest_json(&CommitmentDigestInput {
        account_id,
        source_mail_id,
        text,
        reason,
        status,
        due_at,
        due_date,
        follow_up_at,
        evidence_mail_ids,
        project_id,
    })
}

fn input_commitment_digest(input: &AgentCommitmentInput) -> String {
    commitment_digest(
        &input.account_id,
        &input.source_mail_id,
        &input.text,
        &input.reason,
        input.status,
        input.due_at,
        input.due_date.as_deref(),
        input.follow_up_at,
        &input.evidence_mail_ids,
        input.project_id.as_deref(),
    )
}

fn stored_commitment_digest(item: &Commitment) -> String {
    commitment_digest(
        &item.account_id,
        &item.source_mail_id,
        &item.text,
        &item.reason,
        item.status,
        item.due_at,
        item.due_date.as_deref(),
        item.follow_up_at,
        &item.evidence_mail_ids,
        item.project_id.as_deref(),
    )
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

fn trimmed_text(value: &str) -> MailResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || utf16_len(trimmed) > MAX_TEXT_CHARS {
        return Err(MailError::InvalidInput(
            "Enter text between 1 and 2000 characters.".into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_request_id(request_id: &str) -> MailResult<()> {
    let bytes = request_id.as_bytes();
    let hyphenated = bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-';
    if !hyphenated || Uuid::parse_str(request_id).is_err() {
        return Err(MailError::InvalidInput("requestId must be a UUID.".into()));
    }
    Ok(())
}

fn validate_mail_ids(ids: &[String], require_non_empty: bool) -> MailResult<()> {
    if require_non_empty && ids.is_empty() {
        return Err(MailError::InvalidInput(
            "Select at least one source message.".into(),
        ));
    }
    if ids.len() > MAX_MAIL_IDS
        || ids
            .iter()
            .any(|id| id.is_empty() || utf16_len(id) > MAX_MAIL_ID_CHARS)
    {
        return Err(MailError::InvalidInput(
            "Supporting email identities are invalid.".into(),
        ));
    }
    Ok(())
}

fn valid_timestamp(at: i64) -> bool {
    (0..=MAX_TIMESTAMP_MS).contains(&at)
}

fn parse_date_parts(value: &str) -> Option<(i32, u32, u32)> {
    let bytes = value.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(index, byte)| matches!(index, 4 | 7) || byte.is_ascii_digit())
    {
        return None;
    }
    let year = value[0..4].parse().ok()?;
    let month = value[5..7].parse().ok()?;
    let day = value[8..10].parse().ok()?;
    Some((year, month, day))
}

fn valid_date_only(value: &str) -> bool {
    if value < "0001-01-01" {
        return false;
    }
    let Some((year, month, day)) = parse_date_parts(value) else {
        return false;
    };
    NaiveDate::from_ymd_opt(year, month, day).is_some()
}

fn noon_utc_ms(value: &str) -> Option<i64> {
    let (year, month, day) = parse_date_parts(value)?;
    Some(
        NaiveDate::from_ymd_opt(year, month, day)?
            .and_hms_opt(12, 0, 0)?
            .and_utc()
            .timestamp_millis(),
    )
}

fn normalize_project_input(mut input: AgentProjectInput) -> MailResult<AgentProjectInput> {
    validate_request_id(&input.request_id)?;
    input.account_id = trimmed_text(&input.account_id)?;
    input.name = trimmed_text(&input.name)?;
    validate_mail_ids(&input.source_mail_ids, true)?;
    Ok(input)
}

fn normalize_commitment_input(mut input: AgentCommitmentInput) -> MailResult<AgentCommitmentInput> {
    validate_request_id(&input.request_id)?;
    input.account_id = trimmed_text(&input.account_id)?;
    input.source_mail_id = trimmed_text(&input.source_mail_id)?;
    input.text = trimmed_text(&input.text)?;
    input.reason = trimmed_text(&input.reason)?;
    if let Some(project_id) = input.project_id.take() {
        input.project_id = Some(trimmed_text(&project_id)?);
    }
    validate_mail_ids(&input.evidence_mail_ids, false)?;
    if !matches!(
        input.status,
        CommitmentStatus::NeedsReply | CommitmentStatus::NeedsWork | CommitmentStatus::Waiting
    ) {
        return Err(MailError::InvalidInput(
            "Choose an open commitment status.".into(),
        ));
    }
    if input.due_at.is_some() && input.due_date.is_some() {
        return Err(MailError::InvalidInput("Use one deadline field.".into()));
    }
    if let Some(at) = input.follow_up_at
        && !valid_timestamp(at)
    {
        return Err(MailError::InvalidInput(
            "Choose a valid reminder time.".into(),
        ));
    }
    if let Some(due_date) = input.due_date.take() {
        if !valid_date_only(&due_date) {
            return Err(MailError::InvalidInput(
                "Choose a valid calendar date.".into(),
            ));
        }
        input.due_at = noon_utc_ms(&due_date);
        input.due_date = Some(due_date);
    } else if let Some(due_at) = input.due_at {
        if !valid_timestamp(due_at) {
            return Err(MailError::InvalidInput(
                "Choose a valid deadline time.".into(),
            ));
        }
        let date = chrono::Utc
            .timestamp_millis_opt(due_at)
            .single()
            .ok_or_else(|| MailError::InvalidInput("Choose a valid deadline time.".into()))?;
        input.due_date = Some(date.format("%Y-%m-%d").to_string());
    }
    Ok(input)
}

fn source_ids_valid_with<FM>(
    ids: &[String],
    account_id: &str,
    mut get_mail: FM,
) -> Result<bool, StoreError>
where
    FM: FnMut(&str) -> Result<Option<Mail>, StoreError>,
{
    for id in ids {
        let valid = get_mail(id)?.is_some_and(|mail| mail.account_id == account_id);
        if !valid {
            return Ok(false);
        }
    }
    Ok(true)
}

fn validate_source_ids(store: &MailStore, ids: &[String], account_id: &str) -> MailResult<()> {
    let valid = source_ids_valid_with(ids, account_id, |id| {
        store.get_record::<Mail>(KIND_MAIL, id)
    })?;
    if !valid {
        return Err(MailError::InvalidInput(SOURCE_ERROR.into()));
    }
    Ok(())
}

fn project_in_account_with<FM>(
    project: &Project,
    account_id: &str,
    mut get_mail: FM,
) -> Result<bool, StoreError>
where
    FM: FnMut(&str) -> Result<Option<Mail>, StoreError>,
{
    if project.account_ids.len() != 1
        || project
            .account_ids
            .first()
            .is_none_or(|id| id != account_id)
        || project.source_mail_ids.is_empty()
    {
        return Ok(false);
    }
    source_ids_valid_with(&project.source_mail_ids, account_id, &mut get_mail)
}

/// Conservative single-account visibility check for projects. Missing or
/// foreign sources make the whole project invisible to that account's agent.
pub fn project_in_account(
    store: &MailStore,
    project: &Project,
    account_id: &str,
) -> MailResult<bool> {
    Ok(project_in_account_with(project, account_id, |id| {
        store.get_record::<Mail>(KIND_MAIL, id)
    })?)
}

fn commitment_in_account_with<FM, FP>(
    item: &Commitment,
    account_id: &str,
    mut get_mail: FM,
    mut get_project: FP,
) -> Result<bool, StoreError>
where
    FM: FnMut(&str) -> Result<Option<Mail>, StoreError>,
    FP: FnMut(&str) -> Result<Option<Project>, StoreError>,
{
    if item.account_id != account_id {
        return Ok(false);
    }
    if !source_ids_valid_with(
        std::slice::from_ref(&item.source_mail_id),
        account_id,
        &mut get_mail,
    )? || !source_ids_valid_with(&item.evidence_mail_ids, account_id, &mut get_mail)?
    {
        return Ok(false);
    }
    for entry in &item.history {
        if !source_ids_valid_with(&entry.evidence_mail_ids, account_id, &mut get_mail)? {
            return Ok(false);
        }
    }
    if let Some(project_id) = &item.project_id {
        let Some(project) = get_project(project_id)? else {
            return Ok(false);
        };
        if !project_in_account_with(&project, account_id, &mut get_mail)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Conservative single-account visibility check for commitments, including
/// current evidence, historical evidence and any linked project.
pub fn commitment_in_account(
    store: &MailStore,
    item: &Commitment,
    account_id: &str,
) -> MailResult<bool> {
    Ok(commitment_in_account_with(
        item,
        account_id,
        |id| store.get_record::<Mail>(KIND_MAIL, id),
        |id| store.get_record::<Project>(KIND_PROJECT, id),
    )?)
}

fn validate_project_reference(
    store: &MailStore,
    project_id: Option<&str>,
    account_id: &str,
) -> MailResult<()> {
    if let Some(project_id) = project_id {
        let valid = match store.get_record::<Project>(KIND_PROJECT, project_id)? {
            Some(project) => project_in_account(store, &project, account_id)?,
            None => false,
        };
        if !valid {
            return Err(MailError::InvalidInput(PROJECT_ERROR.into()));
        }
    }
    Ok(())
}

fn project_reference_valid_in_session(
    session: &StoreSession<'_, '_>,
    project_id: Option<&str>,
    account_id: &str,
) -> Result<bool, StoreError> {
    let Some(project_id) = project_id else {
        return Ok(true);
    };
    let Some(project) = session.get_record::<Project>(KIND_PROJECT, project_id)? else {
        return Ok(false);
    };
    project_in_account_with(&project, account_id, |id| {
        session.get_record::<Mail>(KIND_MAIL, id)
    })
}

fn agent_valid_in_session(
    session: &StoreSession<'_, '_>,
    agent_id: &str,
    tool: AgentTool,
    account_id: &str,
) -> Result<bool, StoreError> {
    let grant = session.get_record::<AgentGrant>(KIND_AGENT, agent_id)?;
    let account_exists = session
        .get_record::<StoredAccount>(KIND_ACCOUNT, account_id)?
        .is_some();
    Ok(account_exists
        && grant.is_some_and(|grant| {
            grant.tools.contains(&tool)
                && grant
                    .account_ids
                    .iter()
                    .any(|account| account == account_id)
        }))
}

fn creation_result<T>(result: Result<T, StoreError>) -> MailResult<T> {
    match result {
        Ok(value) => Ok(value),
        Err(StoreError::Conflict(message)) => Err(MailError::Conflict(message)),
        Err(error) => Err(MailError::Store(error)),
    }
}

/// List projects visible to one explicitly granted account. Mixed-account,
/// foreign-source and missing-source projects are omitted.
pub fn list_agent_projects(
    store: &MailStore,
    agent_id: &str,
    account_id: &str,
) -> MailResult<Vec<Project>> {
    let account_id = trimmed_text(account_id)?;
    assert_agent(store, agent_id, AgentTool::ListProjects, Some(&account_id))?;
    let mut visible = Vec::new();
    for project in store.list_projects()? {
        if project_in_account(store, &project, &account_id)? {
            visible.push(project);
        }
    }
    Ok(visible)
}

/// List commitments visible to one explicitly granted account. Closed work is
/// included when every current and historical evidence link is in account.
pub fn list_agent_commitments(
    store: &MailStore,
    agent_id: &str,
    account_id: &str,
) -> MailResult<Vec<Commitment>> {
    let account_id = trimmed_text(account_id)?;
    assert_agent(
        store,
        agent_id,
        AgentTool::ListCommitments,
        Some(&account_id),
    )?;
    let mut visible = Vec::new();
    for item in store.list_commitments()? {
        if commitment_in_account(store, &item, &account_id)? {
            visible.push(item);
        }
    }
    Ok(visible)
}

/// Create a deterministic local project or exactly replay its unchanged creation.
pub fn create_agent_project(
    store: &MailStore,
    agent_id: &str,
    input: AgentProjectInput,
) -> MailResult<Project> {
    let input = normalize_project_input(input)?;
    assert_agent(
        store,
        agent_id,
        AgentTool::CreateProject,
        Some(&input.account_id),
    )?;
    validate_source_ids(store, &input.source_mail_ids, &input.account_id)?;
    let id = agent_request_id(agent_id, "create_project", &input.request_id);
    let expected_digest = project_digest(&input.name, &input.source_mail_ids);
    let account_id = input.account_id.clone();
    let result = store.with_transaction(|session| {
        if let Some(existing) = session.get_record::<Project>(KIND_PROJECT, &id)? {
            let valid_agent = agent_valid_in_session(
                session,
                agent_id,
                AgentTool::CreateProject,
                &input.account_id,
            )?;
            let in_account = project_in_account_with(&existing, &account_id, |mail_id| {
                session.get_record::<Mail>(KIND_MAIL, mail_id)
            })?;
            if existing.revision != 1
                || !valid_agent
                || !in_account
                || project_digest(&existing.name, &existing.source_mail_ids) != expected_digest
            {
                return Err(StoreError::Conflict(CREATION_CONFLICT.into()));
            }
            return Ok(existing);
        }

        let valid_agent = agent_valid_in_session(
            session,
            agent_id,
            AgentTool::CreateProject,
            &input.account_id,
        )?;
        let valid_sources =
            source_ids_valid_with(&input.source_mail_ids, &input.account_id, |mail_id| {
                session.get_record::<Mail>(KIND_MAIL, mail_id)
            })?;
        if !valid_agent || !valid_sources {
            return Err(StoreError::Conflict(CREATION_CONFLICT.into()));
        }
        let now = chrono::Utc::now().timestamp_millis();
        let project = Project {
            id: id.clone(),
            name: input.name.clone(),
            source_mail_ids: input.source_mail_ids.clone(),
            account_ids: vec![input.account_id.clone()],
            cross_account_confirmed: false,
            revision: 1,
            updated_at: now,
        };
        session.put_record(KIND_PROJECT, &id, &project)?;
        Ok(project)
    });
    creation_result(result)
}

/// Create a deterministic local open commitment or exactly replay its unchanged creation.
pub fn track_agent_commitment(
    store: &MailStore,
    agent_id: &str,
    input: AgentCommitmentInput,
) -> MailResult<Commitment> {
    let input = normalize_commitment_input(input)?;
    assert_agent(
        store,
        agent_id,
        AgentTool::TrackCommitment,
        Some(&input.account_id),
    )?;
    validate_source_ids(
        store,
        std::slice::from_ref(&input.source_mail_id),
        &input.account_id,
    )?;
    validate_source_ids(store, &input.evidence_mail_ids, &input.account_id)?;
    validate_project_reference(store, input.project_id.as_deref(), &input.account_id)?;
    let id = agent_request_id(agent_id, "track_commitment", &input.request_id);
    let expected_digest = input_commitment_digest(&input);
    let account_id = input.account_id.clone();
    let result = store.with_transaction(|session| {
        if let Some(existing) = session.get_record::<Commitment>(KIND_COMMITMENT, &id)? {
            let valid_agent = agent_valid_in_session(
                session,
                agent_id,
                AgentTool::TrackCommitment,
                &input.account_id,
            )?;
            let in_account = commitment_in_account_with(
                &existing,
                &account_id,
                |mail_id| session.get_record::<Mail>(KIND_MAIL, mail_id),
                |project_id| session.get_record::<Project>(KIND_PROJECT, project_id),
            )?;
            if existing.revision != 1
                || !valid_agent
                || !in_account
                || stored_commitment_digest(&existing) != expected_digest
            {
                return Err(StoreError::Conflict(CREATION_CONFLICT.into()));
            }
            return Ok(existing);
        }

        let valid_agent = agent_valid_in_session(
            session,
            agent_id,
            AgentTool::TrackCommitment,
            &input.account_id,
        )?;
        let valid_source = source_ids_valid_with(
            std::slice::from_ref(&input.source_mail_id),
            &input.account_id,
            |mail_id| session.get_record::<Mail>(KIND_MAIL, mail_id),
        )?;
        let valid_evidence =
            source_ids_valid_with(&input.evidence_mail_ids, &input.account_id, |mail_id| {
                session.get_record::<Mail>(KIND_MAIL, mail_id)
            })?;
        let valid_project = project_reference_valid_in_session(
            session,
            input.project_id.as_deref(),
            &input.account_id,
        )?;
        if !valid_agent || !valid_source || !valid_evidence || !valid_project {
            return Err(StoreError::Conflict(CREATION_CONFLICT.into()));
        }

        let now = chrono::Utc::now().timestamp_millis();
        let item = Commitment {
            id: id.clone(),
            account_id: input.account_id.clone(),
            source_mail_id: input.source_mail_id.clone(),
            text: input.text.clone(),
            reason: input.reason.clone(),
            status: input.status,
            due_at: input.due_at,
            due_date: input.due_date.clone(),
            follow_up_at: input.follow_up_at,
            evidence_mail_ids: input.evidence_mail_ids.clone(),
            project_id: input.project_id.clone(),
            revision: 1,
            updated_at: now,
            history: vec![CommitmentChange {
                at: now,
                status: input.status,
                due_at: input.due_at,
                due_date: input.due_date.clone(),
                follow_up_at: input.follow_up_at,
                reason: input.reason.clone(),
                text: input.text.clone(),
                evidence_mail_ids: input.evidence_mail_ids.clone(),
            }],
            source_unavailable: None,
        };
        session.put_record(KIND_COMMITMENT, &id, &item)?;
        Ok(item)
    });
    creation_result(result)
}
