//! Conservative iCalendar invitation codec. It mirrors the Electron client's
//! single-event calendar subset and deliberately rejects active or recurring
//! calendar features instead of interpreting them partially.

use std::collections::{HashMap, HashSet};

use chrono::{Datelike, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use url::Url;

use crate::{Invitation, InvitationAttendee, InvitationMethod, InvitationResponse, MailInvitation};

pub const ICAL_BYTES_LIMIT: usize = 128 * 1024;
pub const ICAL_LINES_LIMIT: usize = 4096;
pub const ICAL_LINE_BYTES_LIMIT: usize = 32768;
pub const ICAL_UNFOLDS_LIMIT: usize = 2048;
pub const ICAL_EVENTS_LIMIT: usize = 1;
pub const ICAL_ATTENDEES_LIMIT: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CalendarError {
    InvalidSyntax,
    InvalidLimit,
    Unsupported(&'static str),
}

type IcalResult<T> = Result<T, CalendarError>;

fn invalid<T>() -> IcalResult<T> {
    Err(CalendarError::InvalidSyntax)
}

fn invalid_limit<T>() -> IcalResult<T> {
    Err(CalendarError::InvalidLimit)
}

fn unsupported<T>(reason: &'static str) -> IcalResult<T> {
    Err(CalendarError::Unsupported(reason))
}

fn valid_utf8_text(value: &str) -> bool {
    !value
        .chars()
        .any(|ch| (ch.is_control() && ch != '\n') || ('\u{7f}'..='\u{9f}').contains(&ch))
}

fn valid_plain(value: &str, max: usize) -> bool {
    value.len() <= max && valid_utf8_text(value) && !value.contains('\n')
}

fn valid_email(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    value.len() <= 320
        && !local.is_empty()
        && !domain.is_empty()
        && local
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '-'))
        && domain
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-'))
}

fn valid_meet_link(value: &str) -> bool {
    value.len() <= 2000
        && !value
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\\'))
        && Url::parse(value).is_ok_and(|url| {
            url.scheme() == "https"
                && !url.host_str().unwrap_or("").is_empty()
                && url.username().is_empty()
                && url.password().is_none()
        })
}

#[derive(Debug, Clone)]
struct Property {
    name: String,
    params: HashMap<String, String>,
    value: String,
}

fn property(line: &str) -> IcalResult<Property> {
    if line.chars().any(|ch| ch.is_control()) {
        return invalid();
    }
    let mut parts = Vec::new();
    let mut quoted = false;
    let mut start = 0usize;
    let mut colon = None;
    for (index, ch) in line.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        }
        if !quoted && matches!(ch, ';' | ':') {
            parts.push(&line[start..index]);
            start = index + ch.len_utf8();
            if ch == ':' {
                colon = Some(index);
                break;
            }
        }
    }
    let Some(colon) = colon.filter(|_| !quoted) else {
        return invalid();
    };
    let mut parts = parts.into_iter();
    let name = parts.next().unwrap_or("").to_ascii_uppercase();
    if name.is_empty()
        || !name
            .chars()
            .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '-')
    {
        return invalid();
    }
    let mut params = HashMap::new();
    for part in parts {
        let Some((key, value)) = part.split_once('=') else {
            return invalid();
        };
        let key = key.to_ascii_uppercase();
        if key.is_empty()
            || !key
                .chars()
                .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '-')
        {
            return invalid();
        }
        let value = if value.starts_with('"') {
            if value.len() < 2
                || !value.ends_with('"')
                || value[1..value.len() - 1].contains(['"', '\r', '\n'])
            {
                return invalid();
            }
            &value[1..value.len() - 1]
        } else {
            if value.is_empty() || value.contains(['"', ':', ';', ',']) {
                return invalid();
            }
            value
        };
        if params.insert(key, value.to_string()).is_some() {
            return invalid();
        }
    }
    Ok(Property {
        name,
        params,
        value: line[colon + 1..].to_string(),
    })
}

fn require_no_unknown_params(item: &Property, allowed: &[&str]) -> IcalResult<()> {
    if item
        .params
        .keys()
        .any(|name| !allowed.iter().any(|allowed| name == allowed))
    {
        unsupported("property")
    } else {
        Ok(())
    }
}

fn unescape_text(value: &str) -> IcalResult<String> {
    let mut output = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            output.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => output.push('\n'),
            Some('\\') => output.push('\\'),
            Some(';') => output.push(';'),
            Some(',') => output.push(','),
            _ => return invalid(),
        }
    }
    Ok(output)
}

fn valid_date(year: i32, month: u32, day: u32) -> IcalResult<NaiveDate> {
    NaiveDate::from_ymd_opt(year, month, day).ok_or(CalendarError::InvalidSyntax)
}

fn parse_basic_date(value: &str) -> IcalResult<NaiveDate> {
    if value.len() != 8 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return invalid();
    }
    valid_date(
        value[0..4]
            .parse()
            .map_err(|_| CalendarError::InvalidSyntax)?,
        value[4..6]
            .parse()
            .map_err(|_| CalendarError::InvalidSyntax)?,
        value[6..8]
            .parse()
            .map_err(|_| CalendarError::InvalidSyntax)?,
    )
}

fn parse_basic_datetime(value: &str) -> IcalResult<NaiveDateTime> {
    if value.len() != 15
        || &value[8..9] != "T"
        || !value
            .bytes()
            .enumerate()
            .all(|(index, byte)| index == 8 || byte.is_ascii_digit())
    {
        return invalid();
    }
    let date = parse_basic_date(&value[..8])?;
    let hour: u32 = value[9..11]
        .parse()
        .map_err(|_| CalendarError::InvalidSyntax)?;
    let minute: u32 = value[11..13]
        .parse()
        .map_err(|_| CalendarError::InvalidSyntax)?;
    let second: u32 = value[13..15]
        .parse()
        .map_err(|_| CalendarError::InvalidSyntax)?;
    let time = NaiveTime::from_hms_opt(hour, minute, second).ok_or(CalendarError::InvalidSyntax)?;
    Ok(date.and_time(time))
}

fn normalize_utc(value: &str) -> IcalResult<String> {
    let zoned = value
        .strip_suffix('Z')
        .ok_or(CalendarError::InvalidSyntax)?;
    let stripped = zoned.strip_suffix(".000").unwrap_or(zoned);
    if stripped.len() != 19
        || stripped
            .bytes()
            .enumerate()
            .any(|(index, byte)| match index {
                4 | 7 => byte != b'-',
                13 | 16 => byte != b':',
                10 => byte != b'T',
                _ => !byte.is_ascii_digit(),
            })
    {
        return invalid();
    }
    let compact = stripped.replace(['-', ':'], "");
    parse_basic_datetime(&compact)?;
    Ok(format!("{stripped}.000Z"))
}

fn normalize_day(value: &str) -> IcalResult<String> {
    if value.len() != 10
        || value.bytes().enumerate().any(|(index, byte)| match index {
            4 | 7 => byte != b'-',
            _ => !byte.is_ascii_digit(),
        })
    {
        return invalid();
    }
    parse_basic_date(&value.replace('-', ""))?;
    Ok(value.to_string())
}

fn zoned_datetime(value: &str, zone: &str) -> IcalResult<String> {
    let local = parse_basic_datetime(value)?;
    if local.date().year() < 1973 {
        return unsupported("timezone");
    }
    let zone: chrono_tz::Tz = zone
        .parse()
        .map_err(|_| CalendarError::Unsupported("timezone"))?;
    match zone.from_local_datetime(&local) {
        LocalResult::Single(value) => Ok(format!(
            "{}.000Z",
            value
                .with_timezone(&chrono::Utc)
                .format("%Y-%m-%dT%H:%M:%S")
        )),
        LocalResult::Ambiguous(_, _) => unsupported("ambiguous-time"),
        LocalResult::None => unsupported("nonexistent-time"),
    }
}

fn calendar_date(item: &Property) -> IcalResult<(String, bool)> {
    require_no_unknown_params(item, &["VALUE", "TZID"])?;
    let kind = item
        .params
        .get("VALUE")
        .map(|value| value.to_ascii_uppercase())
        .unwrap_or_else(|| "DATE-TIME".into());
    if kind == "DATE" {
        if item.params.contains_key("TZID") {
            return invalid();
        }
        return Ok((parse_basic_date(&item.value)?.to_string(), true));
    }
    if kind != "DATE-TIME" {
        return unsupported("property");
    }
    let zone = item.params.get("TZID");
    if let Some(value) = item.value.strip_suffix('Z') {
        if zone.is_some() {
            return invalid();
        }
        let parsed = parse_basic_datetime(value)?;
        return Ok((format!("{}T{}.000Z", parsed.date(), parsed.time()), false));
    }
    parse_basic_datetime(&item.value)?;
    if let Some(zone) = zone {
        return Ok((zoned_datetime(&item.value, zone)?, false));
    }
    unsupported("floating-time")
}

fn method_name(method: InvitationMethod) -> &'static str {
    match method {
        InvitationMethod::Request => "REQUEST",
        InvitationMethod::Reply => "REPLY",
        InvitationMethod::Cancel => "CANCEL",
    }
}

fn response_name(response: InvitationResponse) -> &'static str {
    crate::invitation_response_name(response)
}

fn parse_response(value: &str) -> Option<InvitationResponse> {
    match value {
        "NEEDS-ACTION" => Some(InvitationResponse::NeedsAction),
        "ACCEPTED" => Some(InvitationResponse::Accepted),
        "TENTATIVE" => Some(InvitationResponse::Tentative),
        "DECLINED" => Some(InvitationResponse::Declined),
        _ => None,
    }
}

fn parse_method(value: &str) -> Option<InvitationMethod> {
    match value {
        "REQUEST" => Some(InvitationMethod::Request),
        "REPLY" => Some(InvitationMethod::Reply),
        "CANCEL" => Some(InvitationMethod::Cancel),
        _ => None,
    }
}

fn address(value: &str) -> IcalResult<String> {
    value
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("mailto:"))
        .and_then(|_| value.get(7..))
        .map(str::to_string)
        .ok_or(CalendarError::InvalidSyntax)
}

fn checked(invite: Invitation) -> IcalResult<Invitation> {
    if invite.uid.is_empty()
        || !valid_plain(&invite.uid, 255)
        || !valid_email(&invite.organizer)
        || invite.attendees.is_empty()
        || invite.attendees.len() > ICAL_ATTENDEES_LIMIT
        || invite.title.is_empty()
        || !valid_plain(&invite.title, 300)
        || invite
            .location
            .as_deref()
            .is_some_and(|value| !valid_plain(value, 300))
        || invite
            .notes
            .as_deref()
            .is_some_and(|value| value.len() > 5000 || !valid_utf8_text(value))
        || invite
            .meet_link
            .as_deref()
            .is_some_and(|value| !valid_meet_link(value))
    {
        return invalid();
    }
    let mut identities = HashSet::new();
    for person in &invite.attendees {
        if !valid_email(&person.email) || !identities.insert(person.email.to_ascii_lowercase()) {
            return invalid();
        }
    }
    if invite.method == InvitationMethod::Reply
        && (invite.attendees.len() != 1
            || invite.attendees[0].response == InvitationResponse::NeedsAction)
    {
        return invalid();
    }
    let (start, end) = if invite.all_day {
        (normalize_day(&invite.start)?, normalize_day(&invite.end)?)
    } else {
        (normalize_utc(&invite.start)?, normalize_utc(&invite.end)?)
    };
    if end <= start {
        return invalid();
    }
    Ok(Invitation {
        start,
        end,
        ..invite
    })
}

/// Parse one decoded text/calendar body. Time-zoned local times are currently
/// reported unsupported rather than guessed.
pub fn parse_icalendar(input: &str) -> MailInvitation {
    match parse_icalendar_inner(input) {
        Ok(invitation) => MailInvitation::Ok { invitation },
        Err(CalendarError::InvalidSyntax) => MailInvitation::Invalid {
            reason: "syntax".into(),
        },
        Err(CalendarError::InvalidLimit) => MailInvitation::Invalid {
            reason: "limit".into(),
        },
        Err(CalendarError::Unsupported(reason)) => MailInvitation::Unsupported {
            reason: reason.into(),
        },
    }
}

fn parse_icalendar_inner(input: &str) -> IcalResult<serde_json::Value> {
    if input.len() > ICAL_BYTES_LIMIT {
        return invalid_limit();
    }
    if input.chars().any(
        |ch| matches!(ch, '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\u{7f}'..='\u{9f}'),
    ) {
        return invalid();
    }
    let normalized = input.replace("\r\n", "\n");
    let mut physical: Vec<&str> = normalized.split('\n').collect();
    if physical.len() > ICAL_LINES_LIMIT {
        return invalid_limit();
    }
    if physical.last() == Some(&"") {
        physical.pop();
    }
    let mut lines = Vec::<String>::new();
    let mut unfolds = 0usize;
    for line in physical {
        if line.contains('\r') {
            return invalid();
        }
        if line.starts_with([' ', '\t']) {
            let Some(last) = lines.last_mut() else {
                return invalid();
            };
            unfolds += 1;
            if unfolds > ICAL_UNFOLDS_LIMIT {
                return invalid_limit();
            }
            last.push_str(&line[1..]);
        } else {
            lines.push(line.to_string());
        }
        if lines
            .last()
            .is_some_and(|line| line.len() > ICAL_LINE_BYTES_LIMIT)
        {
            return invalid_limit();
        }
    }

    let mut calendar = HashMap::<String, Property>::new();
    let mut event = HashMap::<String, Property>::new();
    let mut attendees = Vec::<Property>::new();
    #[derive(PartialEq)]
    enum State {
        Start,
        Calendar,
        Event,
        Done,
    }
    let mut state = State::Start;
    let mut events = 0usize;
    for line in lines {
        let item = property(&line)?;
        if item.name == "BEGIN" || item.name == "END" {
            if !item.params.is_empty() {
                return invalid();
            }
            let component = item.value.to_ascii_uppercase();
            if item.name == "BEGIN" {
                if component == "VCALENDAR" && state == State::Start {
                    state = State::Calendar;
                } else if component == "VEVENT" && state == State::Calendar {
                    events += 1;
                    if events > ICAL_EVENTS_LIMIT {
                        return unsupported("event-limit");
                    }
                    state = State::Event;
                } else if component == "VTIMEZONE" {
                    return unsupported("timezone");
                } else if matches!(state, State::Calendar | State::Event) {
                    return unsupported("property");
                } else {
                    return invalid();
                }
            } else if component == "VEVENT" && state == State::Event {
                state = State::Calendar;
            } else if component == "VCALENDAR" && state == State::Calendar {
                state = State::Done;
            } else {
                return invalid();
            }
            continue;
        }
        if !matches!(state, State::Calendar | State::Event) {
            return invalid();
        }
        if matches!(
            item.name.as_str(),
            "RRULE" | "RDATE" | "EXDATE" | "EXRULE" | "RECURRENCE-ID"
        ) {
            return unsupported("recurrence");
        }
        if state == State::Event && item.name == "ATTENDEE" {
            if attendees.len() >= ICAL_ATTENDEES_LIMIT {
                return invalid_limit();
            }
            attendees.push(item);
        } else {
            let target = if state == State::Event {
                &mut event
            } else {
                &mut calendar
            };
            if target.insert(item.name.clone(), item).is_some() {
                return invalid();
            }
        }
    }
    if state != State::Done || events != 1 {
        return invalid();
    }
    for item in calendar.values() {
        if !matches!(
            item.name.as_str(),
            "VERSION" | "PRODID" | "CALSCALE" | "METHOD"
        ) {
            return unsupported("property");
        }
        require_no_unknown_params(item, &[])?;
    }
    if calendar
        .get("VERSION")
        .is_none_or(|item| item.value != "2.0")
    {
        return invalid();
    }
    if calendar
        .get("CALSCALE")
        .is_some_and(|item| !item.value.eq_ignore_ascii_case("GREGORIAN"))
    {
        return unsupported("property");
    }
    let method = calendar
        .get("METHOD")
        .and_then(|item| parse_method(&item.value.to_ascii_uppercase()))
        .ok_or(CalendarError::Unsupported("method"))?;
    for item in event.values() {
        if !matches!(
            item.name.as_str(),
            "UID"
                | "SEQUENCE"
                | "ORGANIZER"
                | "SUMMARY"
                | "DTSTART"
                | "DTEND"
                | "LOCATION"
                | "DESCRIPTION"
                | "URL"
                | "DTSTAMP"
                | "STATUS"
                | "CREATED"
                | "LAST-MODIFIED"
                | "TRANSP"
                | "CLASS"
                | "PRIORITY"
        ) {
            return unsupported("property");
        }
        if !matches!(item.name.as_str(), "DTSTART" | "DTEND" | "ORGANIZER") {
            require_no_unknown_params(item, &[])?;
        }
    }
    let required = |name: &str| -> IcalResult<&Property> {
        event.get(name).ok_or(CalendarError::InvalidSyntax)
    };
    let sequence = event
        .get("SEQUENCE")
        .map_or("0", |item| item.value.as_str());
    if sequence.len() > 10
        || sequence.is_empty()
        || !sequence.bytes().all(|byte| byte.is_ascii_digit())
    {
        return invalid();
    }
    let sequence: u32 = sequence.parse().map_err(|_| CalendarError::InvalidSyntax)?;
    let organizer = required("ORGANIZER")?;
    require_no_unknown_params(organizer, &["CN"])?;
    let mut people = Vec::new();
    for item in attendees {
        require_no_unknown_params(&item, &["CN", "PARTSTAT", "ROLE", "CUTYPE", "RSVP"])?;
        let response = item
            .params
            .get("PARTSTAT")
            .and_then(|value| parse_response(&value.to_ascii_uppercase()))
            .unwrap_or(InvitationResponse::NeedsAction);
        if item
            .params
            .get("PARTSTAT")
            .is_some_and(|value| parse_response(&value.to_ascii_uppercase()).is_none())
        {
            return unsupported("property");
        }
        if method == InvitationMethod::Reply && !item.params.contains_key("PARTSTAT") {
            return invalid();
        }
        people.push(InvitationAttendee {
            email: address(&item.value)?,
            response,
        });
    }
    let (start, start_day) = calendar_date(required("DTSTART")?)?;
    let (end, end_day) = calendar_date(required("DTEND")?)?;
    if start_day != end_day {
        return invalid();
    }
    let status = event
        .get("STATUS")
        .map(|item| item.value.to_ascii_uppercase());
    if status
        .as_deref()
        .is_some_and(|value| !matches!(value, "TENTATIVE" | "CONFIRMED" | "CANCELLED"))
    {
        return unsupported("property");
    }
    if (method == InvitationMethod::Cancel) != (status.as_deref() == Some("CANCELLED")) {
        return invalid();
    }
    let invite = checked(Invitation {
        uid: unescape_text(&required("UID")?.value)?,
        sequence,
        method,
        organizer: address(&organizer.value)?,
        attendees: people,
        title: unescape_text(&required("SUMMARY")?.value)?,
        start,
        end,
        all_day: start_day,
        location: event
            .get("LOCATION")
            .map(|item| unescape_text(&item.value))
            .transpose()?,
        notes: event
            .get("DESCRIPTION")
            .map(|item| unescape_text(&item.value))
            .transpose()?,
        meet_link: event.get("URL").map(|item| item.value.clone()),
    })?;
    serde_json::to_value(invite).map_err(|_| CalendarError::InvalidSyntax)
}

fn escape_text(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace(';', "\\;")
        .replace(',', "\\,")
}

fn fold(line: &str) -> String {
    let mut output = String::new();
    let mut bytes = 0usize;
    for ch in line.chars() {
        let size = ch.len_utf8();
        if bytes + size > 75 {
            output.push_str("\r\n ");
            bytes = 1;
        }
        output.push(ch);
        bytes += size;
    }
    output
}

fn compact_datetime(value: &str) -> String {
    value.replace(['-', ':'], "").replace(".000", "")
}

/// Generate the conservative single-event iCalendar representation used in
/// outbound invitations. Invalid input is rejected rather than serialized.
pub fn generate_icalendar(
    invitation: &Invitation,
    stamp: &str,
    replying_attendee: Option<&str>,
) -> Result<String, String> {
    let mut input = invitation.clone();
    if input.method == InvitationMethod::Reply {
        let Some(replying) = replying_attendee.filter(|value| valid_email(value)) else {
            return Err("Calendar data cannot be represented safely.".into());
        };
        input
            .attendees
            .retain(|person| person.email.eq_ignore_ascii_case(replying));
        if input.attendees.len() != 1 {
            return Err("Calendar data cannot be represented safely.".into());
        }
    } else if replying_attendee.is_some() {
        return Err("Calendar data cannot be represented safely.".into());
    }
    let invite =
        checked(input).map_err(|_| "Calendar data cannot be represented safely.".to_string())?;
    let date = |name: &str, value: &str| {
        format!(
            "{name}{}:{}",
            if invite.all_day { ";VALUE=DATE" } else { "" },
            compact_datetime(value)
        )
    };
    let mut lines = vec![
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        "PRODID:-//Emc2//Calendar//EN".into(),
        format!("METHOD:{}", method_name(invite.method)),
        "BEGIN:VEVENT".into(),
        format!("UID:{}", escape_text(&invite.uid)),
        format!("SEQUENCE:{}", invite.sequence),
        format!(
            "DTSTAMP:{}",
            compact_datetime(
                &normalize_utc(stamp)
                    .map_err(|_| "Calendar data cannot be represented safely.".to_string())?
            )
        ),
        format!("ORGANIZER:mailto:{}", invite.organizer),
    ];
    for person in &invite.attendees {
        lines.push(format!(
            "ATTENDEE;PARTSTAT={}:mailto:{}",
            response_name(person.response),
            person.email
        ));
    }
    lines.push(format!("SUMMARY:{}", escape_text(&invite.title)));
    lines.push(date("DTSTART", &invite.start));
    lines.push(date("DTEND", &invite.end));
    if let Some(location) = &invite.location {
        lines.push(format!("LOCATION:{}", escape_text(location)));
    }
    if let Some(notes) = &invite.notes {
        lines.push(format!("DESCRIPTION:{}", escape_text(notes)));
    }
    if let Some(link) = &invite.meet_link {
        lines.push(format!("URL:{link}"));
    }
    if invite.method == InvitationMethod::Cancel {
        lines.push("STATUS:CANCELLED".into());
    }
    lines.push("END:VEVENT".into());
    lines.push("END:VCALENDAR".into());
    let output = lines
        .iter()
        .map(|line| fold(line))
        .collect::<Vec<_>>()
        .join("\r\n")
        + "\r\n";
    if output.len() > ICAL_BYTES_LIMIT {
        return Err("Calendar data cannot be represented safely.".into());
    }
    Ok(output)
}

pub fn generate_icalendar_now(
    invitation: &Invitation,
    replying_attendee: Option<&str>,
) -> Result<String, String> {
    generate_icalendar(
        invitation,
        &chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S.000Z")
            .to_string(),
        replying_attendee,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meeting() -> Invitation {
        Invitation {
            uid: "meeting-1".into(),
            sequence: 2,
            method: InvitationMethod::Request,
            organizer: "organizer@example.com".into(),
            attendees: vec![
                InvitationAttendee {
                    email: "one@example.com".into(),
                    response: InvitationResponse::NeedsAction,
                },
                InvitationAttendee {
                    email: "two@example.com".into(),
                    response: InvitationResponse::Accepted,
                },
            ],
            title: "Planning, review".into(),
            start: "2026-12-10T10:00:00.000Z".into(),
            end: "2026-12-10T11:00:00.000Z".into(),
            all_day: false,
            location: Some("Room; A".into()),
            notes: Some("First line\nSecond line".into()),
            meet_link: Some("https://meet.example.com/room".into()),
        }
    }

    #[test]
    fn generated_calendar_roundtrips() {
        let input = meeting();
        let output = generate_icalendar(&input, "2026-12-01T12:00:00.000Z", None)
            .expect("generate calendar");
        assert!(output.contains("METHOD:REQUEST\r\n"));
        assert!(output.contains("SUMMARY:Planning\\, review\r\n"));
        assert!(output.contains("LOCATION:Room\\; A\r\n"));
        assert!(output.contains("DESCRIPTION:First line\\nSecond line\r\n"));
        assert!(output.contains("DTSTAMP:20261201T120000Z\r\n"));
        let MailInvitation::Ok { invitation } = parse_icalendar(&output) else {
            panic!("generated calendar parses");
        };
        let roundtrip: Invitation = serde_json::from_value(invitation).expect("typed invitation");
        assert_eq!(roundtrip, input);
    }

    #[test]
    fn reply_requires_the_replying_attendee() {
        let mut input = meeting();
        input.method = InvitationMethod::Reply;
        input.attendees = vec![InvitationAttendee {
            email: "one@example.com".into(),
            response: InvitationResponse::Accepted,
        }];
        let output =
            generate_icalendar(&input, "2026-12-01T12:00:00.000Z", Some("ONE@example.com"))
                .expect("reply calendar");
        assert!(output.contains("ATTENDEE;PARTSTAT=ACCEPTED:mailto:one@example.com"));
        assert!(
            generate_icalendar(
                &input,
                "2026-12-01T12:00:00.000Z",
                Some("missing@example.com")
            )
            .is_err()
        );
    }

    #[test]
    fn recurrence_and_multiple_events_are_unsupported() {
        let output = generate_icalendar(&meeting(), "2026-12-01T12:00:00.000Z", None)
            .expect("generate calendar");
        let recurring = output.replace("END:VEVENT", "RRULE:FREQ=WEEKLY\r\nEND:VEVENT");
        assert!(matches!(
            parse_icalendar(&recurring),
            MailInvitation::Unsupported { ref reason } if reason == "recurrence"
        ));
    }

    #[test]
    fn all_day_calendar_uses_date_values() {
        let mut input = meeting();
        input.all_day = true;
        input.start = "2026-12-10".into();
        input.end = "2026-12-11".into();
        let output = generate_icalendar(&input, "2026-12-01T12:00:00.000Z", None)
            .expect("generate all-day calendar");
        assert!(output.contains("DTSTART;VALUE=DATE:20261210\r\n"));
        let MailInvitation::Ok { invitation } = parse_icalendar(&output) else {
            panic!("all-day calendar parses");
        };
        let roundtrip: Invitation = serde_json::from_value(invitation).expect("typed invitation");
        assert_eq!(roundtrip.start, "2026-12-10");
        assert!(roundtrip.all_day);
    }
    #[test]
    fn modern_timezones_convert_and_transition_errors_are_explicit() {
        let input = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n",
            "UID:tz\r\nSEQUENCE:0\r\nORGANIZER:mailto:organizer@example.com\r\n",
            "ATTENDEE:mailto:me@example.com\r\nSUMMARY:Zone\r\n",
            "DTSTART;TZID=America/New_York:20261210T100000\r\nDTEND;TZID=America/New_York:20261210T110000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let MailInvitation::Ok { invitation } = parse_icalendar(input) else {
            panic!("time-zoned invitation parses");
        };
        assert_eq!(
            invitation.get("start").and_then(serde_json::Value::as_str),
            Some("2026-12-10T15:00:00.000Z")
        );
        let ambiguous = input.replace("20261210T100000", "20261101T013000");
        assert!(matches!(
            parse_icalendar(&ambiguous),
            MailInvitation::Unsupported { ref reason } if reason == "ambiguous-time"
        ));
        let nonexistent = input.replace("20261210T100000", "20260308T023000");
        assert!(matches!(
            parse_icalendar(&nonexistent),
            MailInvitation::Unsupported { ref reason } if reason == "nonexistent-time"
        ));
    }
}
