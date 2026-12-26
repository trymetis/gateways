use std::collections::BTreeSet;

use icalendar::parser::{Component, Property as Line, read_calendar, unfold};
use icalendar::{DatePerhapsTime, Property};
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::calendar::{
    Attendee, AttendeeResponse, Conference, ConferencePhone, DateTimeAt, DateTimeValue,
    EventDetails, EventDraft, EventStatus, EventTime, EventUid, Invitee, PRIMARY_GROUP,
    RecurrenceLine, TimeZoneName,
};

use super::expand::{self, DATE_STAMP, ExpandError, LOCAL_STAMP, UTC_STAMP};
use super::zone;
use crate::lines::{Block, single_line};

pub const MAX_BYTES: usize = 1 << 20;
const MAX_DEPTH: usize = 8;
const DATES_PER_LINE: usize = 50;
const PRODUCT: &str = "-//Metis//Gateway//EN";
const MAILTO: &str = "mailto:";
const MEETING_LINES: [&str; 3] = [
    "CONFERENCE",
    "X-GOOGLE-CONFERENCE",
    "X-MICROSOFT-SKYPETEAMSMEETINGURL",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Request,
    Reply,
    Cancel,
}

impl Method {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Request => "REQUEST",
            Self::Reply => "REPLY",
            Self::Cancel => "CANCEL",
        }
    }

    fn read(name: &str) -> Option<Self> {
        [Self::Request, Self::Reply, Self::Cancel]
            .into_iter()
            .find(|method| method.as_str().eq_ignore_ascii_case(name.trim()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub uid: EventUid,
    pub sequence: u32,
    pub stamped_at: Option<Timestamp>,
    pub occurrence: Option<EventTime>,
    pub details: Option<EventDetails>,
    pub organizer: Option<Attendee>,
    pub attendees: Vec<Attendee>,
}

fn is_shallow(text: &str) -> bool {
    let mut depth = 0_usize;
    text.lines().all(|line| {
        let starts = |word: &str| {
            line.get(..word.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(word))
        };
        if starts("BEGIN:") {
            depth += 1;
        } else if starts("END:") {
            depth = depth.saturating_sub(1);
        }
        depth <= MAX_DEPTH
    })
}

fn line<'a>(lines: &'a [Line<'a>], name: &str) -> Option<&'a Line<'a>> {
    lines
        .iter()
        .find(|line| line.name.as_str().eq_ignore_ascii_case(name))
}

fn parameter<'a>(line: &'a Line<'_>, name: &str) -> Option<&'a str> {
    line.params
        .iter()
        .find(|param| param.key.as_str().eq_ignore_ascii_case(name))
        .and_then(|param| param.val.as_ref())
        .map(|value| value.as_str().trim_matches('"'))
}

fn text(lines: &[Line<'_>], name: &str) -> Option<String> {
    line(lines, name)
        .map(|line| line.val.as_str().trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn is_date(line: &Line<'_>) -> bool {
    parameter(line, "VALUE").is_some_and(|kind| kind.eq_ignore_ascii_case("DATE"))
        || line.val.as_str().len() == 8
}

fn utc(value: &str) -> Option<Timestamp> {
    DateTime::strptime(LOCAL_STAMP, value.strip_suffix('Z')?)
        .ok()?
        .to_zoned_datetime(TimeZone::UTC)
        .map(|zoned| zoned.timestamp())
        .ok()
}

fn time(line: &Line<'_>) -> Option<EventTime> {
    let value = line.val.as_str().trim();
    if is_date(line) {
        return Date::strptime(DATE_STAMP, value)
            .ok()
            .map(|date| EventTime::Date { date });
    }
    let at = if let Some(instant) = utc(value) {
        DateTimeAt::new(DateTimeValue::Instant(instant), None)
    } else {
        let local = DateTime::strptime(LOCAL_STAMP, value).ok()?;
        let zone = zone::named(parameter(line, "TZID")?)?;
        DateTimeAt::new(DateTimeValue::Local(local), Some(zone))
    };
    at.ok().map(EventTime::At)
}

const fn zone_of(time: &EventTime) -> Option<&TimeZoneName> {
    match time {
        EventTime::Date { .. } => None,
        EventTime::At(at) => at.zone(),
    }
}

fn end(lines: &[Line<'_>], start: &EventTime) -> Option<EventTime> {
    if let Some(end) = line(lines, "DTEND") {
        return time(end);
    }
    let length = match text(lines, "DURATION") {
        Some(length) => length.parse().ok()?,
        None if matches!(start, EventTime::Date { .. }) => 1.day(),
        None => return Some(start.clone()),
    };
    match start {
        EventTime::Date { date } => date
            .checked_add(length)
            .ok()
            .map(|date| EventTime::Date { date }),
        EventTime::At(at) => {
            let zone = expand::zone(at.zone()).ok()?;
            let end = expand::instant(start)
                .ok()?
                .to_zoned_datetime(zone)
                .checked_add(length)
                .ok()?;
            DateTimeAt::new(DateTimeValue::Instant(end.timestamp()), at.zone().cloned())
                .ok()
                .map(EventTime::At)
        }
    }
}

fn repeats(line: &Line<'_>, start: &EventTime) -> String {
    let ends = |part: &str| {
        let is_day = part.len() == "UNTIL=".len() + 8 && part.starts_with("UNTIL=");
        if is_day && matches!(start, EventTime::At(_)) {
            format!("{part}T235959Z")
        } else {
            part.to_owned()
        }
    };
    let rule: Vec<String> = line.val.as_str().trim().split(';').map(ends).collect();
    format!("RRULE:{}", rule.join(";"))
}

fn dates(name: &str, line: &Line<'_>, start: &EventTime) -> Option<Vec<String>> {
    let values: Vec<&str> = line
        .val
        .as_str()
        .split(',')
        .filter_map(|value| value.trim().split('/').next())
        .filter(|value| !value.is_empty())
        .collect();
    let zone = match parameter(line, "TZID") {
        Some(tzid) => Some(zone::named(tzid)?),
        None => zone_of(start).cloned(),
    };
    let zone = expand::zone(zone.as_ref()).ok()?;
    values
        .chunks(DATES_PER_LINE)
        .map(|chunk| {
            let joined = chunk.join(",");
            if is_date(line) || chunk.iter().all(|value| value.len() == 8) {
                Some(format!("{name};VALUE=DATE:{joined}"))
            } else {
                expand::moments(name, &zone, &joined).ok()
            }
        })
        .collect()
}

fn recurrence(lines: &[Line<'_>], start: &EventTime) -> Option<Vec<RecurrenceLine>> {
    let mut written = Vec::new();
    for line in lines {
        let name = line.name.as_str().to_ascii_uppercase();
        match name.as_str() {
            "RRULE" => written.push(repeats(line, start)),
            "RDATE" | "EXDATE" => written.extend(dates(&name, line, start)?),
            _ => {}
        }
    }
    written
        .into_iter()
        .map(|line| RecurrenceLine::try_from(line).ok())
        .collect()
}

fn conference(lines: &[Line<'_>]) -> Option<Conference> {
    let found = |line: &&Line<'_>| {
        MEETING_LINES
            .iter()
            .any(|name| line.name.as_str().eq_ignore_ascii_case(name))
    };
    let mut url = None;
    let mut phones = Vec::new();
    for line in lines.iter().filter(found) {
        let value = line.val.as_str().trim();
        if value.starts_with("https://") {
            url.get_or_insert_with(|| value.to_owned());
        } else if let Some(phone) = value.strip_prefix("tel:") {
            let (number, pin) = phone
                .split_once(',')
                .map_or((phone, None), |(number, pin)| (number, Some(pin)));
            phones.push(ConferencePhone {
                number: number.to_owned(),
                label: parameter(line, "LABEL").map(str::to_owned),
                pin: pin
                    .map(|pin| pin.replace(',', ""))
                    .filter(|pin| !pin.is_empty()),
            });
        }
    }
    (url.is_some() || !phones.is_empty()).then_some(Conference {
        url,
        name: None,
        meeting_id: None,
        passcode: None,
        phones,
    })
}

fn details(lines: &[Line<'_>]) -> Option<EventDetails> {
    let start = time(line(lines, "DTSTART")?)?;
    let details = EventDetails {
        series: None,
        group: PRIMARY_GROUP.parse().ok()?,
        title: text(lines, "SUMMARY").unwrap_or_default(),
        description: text(lines, "DESCRIPTION"),
        location: text(lines, "LOCATION"),
        end: end(lines, &start)?,
        status: text(lines, "STATUS")
            .and_then(|status| status.parse().ok())
            .unwrap_or(EventStatus::Confirmed),
        recurrence: recurrence(lines, &start)?,
        conference: conference(lines),
        start,
    };
    super::checked_times(&details).ok()?;
    super::checked_rules(&details).ok()?;
    Some(details)
}

fn person(line: &Line<'_>, organizer: bool) -> Option<Attendee> {
    let value = line.val.as_str().trim();
    let address = value
        .get(..MAILTO.len())
        .filter(|scheme| scheme.eq_ignore_ascii_case(MAILTO))
        .and_then(|scheme| value.get(scheme.len()..))
        .or_else(|| parameter(line, "EMAIL"))?;
    let response = match parameter(line, "PARTSTAT").map(str::to_ascii_uppercase) {
        Some(answer) if answer == "ACCEPTED" => AttendeeResponse::Accepted,
        Some(answer) if answer == "DECLINED" => AttendeeResponse::Declined,
        Some(answer) if answer == "TENTATIVE" => AttendeeResponse::Tentative,
        _ if organizer => AttendeeResponse::Accepted,
        _ => AttendeeResponse::NeedsAction,
    };
    Some(Attendee {
        invitee: Invitee {
            email: address.trim().parse::<EmailAddress>().ok()?,
            name: parameter(line, "CN")
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
            optional: parameter(line, "ROLE")
                .is_some_and(|role| role.eq_ignore_ascii_case("OPT-PARTICIPANT")),
        },
        response,
        response_at: None,
        organizer,
    })
}

fn notice(event: &Component<'_>) -> Option<Notice> {
    let lines = &event.properties;
    let occurrence = match line(lines, "RECURRENCE-ID") {
        Some(line) if parameter(line, "RANGE").is_some() => return None,
        Some(line) => Some(time(line)?),
        None => None,
    };
    Some(Notice {
        uid: text(lines, "UID")?.parse().ok()?,
        sequence: text(lines, "SEQUENCE")
            .and_then(|sequence| sequence.parse().ok())
            .unwrap_or(0),
        stamped_at: text(lines, "DTSTAMP").and_then(|stamp| utc(&stamp)),
        occurrence,
        details: details(lines),
        organizer: line(lines, "ORGANIZER").and_then(|line| person(line, true)),
        attendees: lines
            .iter()
            .filter(|line| line.name.as_str().eq_ignore_ascii_case("ATTENDEE"))
            .filter_map(|line| person(line, false))
            .collect(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub method: Option<String>,
    pub events: Vec<Option<Notice>>,
}

pub fn open(file: &[u8]) -> Option<File> {
    if file.len() > MAX_BYTES {
        return None;
    }
    let content = unfold(String::from_utf8_lossy(file).trim_start_matches('\u{FEFF}'));
    if !is_shallow(&content) {
        return None;
    }
    let document = read_calendar(&content).ok()?;
    Some(File {
        method: text(&document.properties, "METHOD"),
        events: document
            .components
            .iter()
            .filter(|component| component.name.as_str().eq_ignore_ascii_case("VEVENT"))
            .map(notice)
            .collect(),
    })
}

pub fn read(file: &[u8]) -> Option<(Method, Vec<Notice>)> {
    let file = open(file)?;
    let method = Method::read(&file.method?)?;
    Some((method, file.events.into_iter().flatten().collect()))
}

#[derive(Debug, Clone)]
pub struct Part<'a> {
    pub draft: &'a EventDraft,
    pub attendees: Vec<Attendee>,
    pub sequence: u32,
    pub status: EventStatus,
    pub excluded: Vec<EventTime>,
    pub stamped_at: Timestamp,
}

fn printable(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

fn local_zone(time: &EventTime) -> Option<&TimeZoneName> {
    zone_of(time).filter(|zone| !matches!(zone.as_str(), "UTC" | "Etc/UTC"))
}

fn moment(name: &str, time: &EventTime) -> Result<Property, ExpandError> {
    if let EventTime::Date { date } = time {
        return Ok(DatePerhapsTime::Date(*date).to_property(name));
    }
    let instant = expand::instant(time)?;
    Ok(match local_zone(time) {
        None => Property::new(name, instant.strftime(UTC_STAMP).to_string()),
        Some(zone) => {
            let local = expand::zone(Some(zone))?.to_datetime(instant);
            Property::new(name, local.strftime(LOCAL_STAMP).to_string())
                .add_parameter("TZID", zone.as_str())
                .done()
        }
    })
}

fn repeated(line: &str, start: &EventTime) -> Result<Vec<Property>, ExpandError> {
    let placed = expand::placed(line)?;
    let Some((head, value)) = placed.split_once(':') else {
        return Ok(Vec::new());
    };
    let Some((name, _)) = head.split_once(';') else {
        if head == "RRULE" {
            return Ok(vec![Property::new(head, value)]);
        }
        return value
            .split(',')
            .filter_map(utc)
            .map(|instant| moment(head, &beside(start, instant)?))
            .collect();
    };
    Ok(vec![
        Property::new(name, value)
            .add_parameter("VALUE", "DATE")
            .done(),
    ])
}

fn beside(start: &EventTime, instant: Timestamp) -> Result<EventTime, ExpandError> {
    DateTimeAt::new(DateTimeValue::Instant(instant), zone_of(start).cloned())
        .map(EventTime::At)
        .map_err(|_| ExpandError::Time)
}

const fn standing(response: AttendeeResponse) -> &'static str {
    match response {
        AttendeeResponse::NeedsAction => "NEEDS-ACTION",
        AttendeeResponse::Accepted => "ACCEPTED",
        AttendeeResponse::Declined => "DECLINED",
        AttendeeResponse::Tentative => "TENTATIVE",
    }
}

fn address(name: &str, person: &Attendee) -> Property {
    let mut line = Property::new(name, format!("{MAILTO}{}", person.invitee.email));
    if let Some(known) = &person.invitee.name {
        line.add_parameter("CN", &single_line(known));
    }
    line
}

fn guest(person: &Attendee, asked: bool) -> Property {
    let role = if person.invitee.optional {
        "OPT-PARTICIPANT"
    } else {
        "REQ-PARTICIPANT"
    };
    let mut line = address("ATTENDEE", person);
    line.add_parameter("CUTYPE", "INDIVIDUAL")
        .add_parameter("ROLE", role)
        .add_parameter("PARTSTAT", standing(person.response));
    if asked && person.response == AttendeeResponse::NeedsAction {
        line.add_parameter("RSVP", "TRUE");
    }
    line
}

fn original(draft: &EventDraft) -> Option<&EventTime> {
    draft
        .details
        .series
        .as_ref()
        .map(|series| &series.original_start)
        .or(draft.scheduling.occurrence.as_ref())
}

fn event(part: &Part<'_>, asks: bool) -> Result<Block, ExpandError> {
    let details = &part.draft.details;
    let meeting = details
        .conference
        .as_ref()
        .and_then(|conference| conference.url.as_deref())
        .map(single_line);
    let status = match part.status {
        EventStatus::Confirmed => "CONFIRMED",
        EventStatus::Tentative => "TENTATIVE",
        EventStatus::Cancelled => "CANCELLED",
    };
    let mut lines = vec![
        Property::new("UID", part.draft.scheduling.uid.as_str()),
        Property::new("DTSTAMP", part.stamped_at.strftime(UTC_STAMP).to_string()),
        Property::new("SEQUENCE", part.sequence.to_string()),
        moment("DTSTART", &details.start)?,
    ];
    if details.end != details.start {
        lines.push(moment("DTEND", &details.end)?);
    }
    if let Some(original) = original(part.draft) {
        lines.push(moment("RECURRENCE-ID", original)?);
    }
    for line in &details.recurrence {
        lines.extend(repeated(line.as_str(), &details.start)?);
    }
    for excluded in &part.excluded {
        lines.push(moment("EXDATE", excluded)?);
    }
    lines.push(Property::new("SUMMARY", printable(&details.title)));
    lines.push(Property::new("STATUS", status));
    if let Some(description) = &details.description {
        lines.push(Property::new("DESCRIPTION", printable(description)));
    }
    if let Some(location) = details.location.as_ref().or(meeting.as_ref()) {
        lines.push(Property::new("LOCATION", printable(location)));
    }
    if let Some(meeting) = meeting {
        lines.push(
            Property::new("CONFERENCE", meeting)
                .add_parameter("VALUE", "URI")
                .add_parameter("FEATURE", "VIDEO")
                .done(),
        );
    }
    lines.extend(
        part.draft
            .organizer
            .iter()
            .map(|person| address("ORGANIZER", person)),
    );
    lines.extend(part.attendees.iter().map(|person| guest(person, asks)));
    Ok(Block {
        name: "VEVENT",
        lines,
        blocks: Vec::new(),
    })
}

fn times<'a>(part: &'a Part<'_>) -> impl Iterator<Item = &'a EventTime> {
    let details = &part.draft.details;
    [&details.start, &details.end]
        .into_iter()
        .chain(original(part.draft))
}

fn file(
    head: Vec<Property>,
    parts: &[Part<'_>],
    events: Vec<Block>,
) -> Result<String, ExpandError> {
    let times: Vec<&EventTime> = parts.iter().flat_map(times).collect();
    let mut moments = parts.iter().map(|part| part.stamped_at).collect::<Vec<_>>();
    for time in &times {
        moments.push(expand::instant(time)?);
    }
    let earliest = moments.iter().min().copied().unwrap_or_default();
    let latest = moments.iter().max().copied().unwrap_or_default();
    let zones: BTreeSet<_> = times.into_iter().filter_map(local_zone).collect();
    let mut blocks = zones
        .into_iter()
        .map(|name| zone::definition(name, earliest, latest).ok_or(ExpandError::Time))
        .collect::<Result<Vec<_>, _>>()?;
    blocks.extend(events);
    let mut lines = Property::from_array([
        ("VERSION", "2.0"),
        ("PRODID", PRODUCT),
        ("CALSCALE", "GREGORIAN"),
    ]);
    lines.extend(head);
    let calendar = Block {
        name: "VCALENDAR",
        lines,
        blocks,
    };
    let mut file = String::new();
    calendar.write(&mut file).map_err(|_| ExpandError::Write)?;
    Ok(file)
}

pub fn write(method: Method, parts: &[Part<'_>]) -> Result<String, ExpandError> {
    let events = parts
        .iter()
        .map(|part| event(part, method == Method::Request))
        .collect::<Result<_, _>>()?;
    let head = vec![Property::new("METHOD", method.as_str())];
    file(head, parts, events)
}

pub fn publish(name: &str, parts: Vec<Part<'_>>) -> Result<String, ExpandError> {
    let (parts, events): (Vec<_>, Vec<_>) = parts
        .into_iter()
        .filter_map(|part| match event(&part, false) {
            Ok(written) => Some((part, written)),
            Err(error) => {
                tracing::error!(uid = part.draft.scheduling.uid.as_str(), %error, "an event was left out of its calendar's link");
                None
            }
        })
        .unzip();
    let name = single_line(name);
    let head = vec![
        Property::new("NAME", name.clone())
            .add_parameter("VALUE", "TEXT")
            .done(),
        Property::new("X-WR-CALNAME", name),
    ];
    file(head, &parts, events)
}

#[cfg(test)]
mod tests;
