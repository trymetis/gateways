use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use metis_gateway_contract::calendar::{
    DateTimeAt, DateTimeValue, EventDetails, EventTime, TimeZoneName,
};
use rrule::RRuleSet;

pub const OCCURRENCE_SEPARATOR: char = '~';

pub const DATE_STAMP: &str = "%Y%m%d";
pub const LOCAL_STAMP: &str = "%Y%m%dT%H%M%S";
pub const UTC_STAMP: &str = "%Y%m%dT%H%M%SZ";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExpandError {
    #[error("the time cannot be placed in its time zone")]
    Time,
    #[error("the recurrence cannot be read: {0}")]
    Recurrence(String),
    #[error("the calendar file cannot be written")]
    Write,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Original {
    Date(Date),
    Instant(Timestamp),
}

pub fn zone(name: Option<&TimeZoneName>) -> Result<TimeZone, ExpandError> {
    name.map_or(Ok(TimeZone::UTC), |name| {
        name.zone().map_err(|_| ExpandError::Time)
    })
}

pub fn instant(time: &EventTime) -> Result<Timestamp, ExpandError> {
    match time {
        EventTime::Date { date } => TimeZone::UTC
            .to_zoned_datetime(date.to_datetime(Time::midnight()))
            .map(|zoned| zoned.timestamp())
            .map_err(|_| ExpandError::Time),
        EventTime::At(at) => match at.value() {
            DateTimeValue::Instant(instant) => Ok(instant),
            DateTimeValue::Local(local) => zone(at.zone())?
                .to_zoned_datetime(local)
                .map(|zoned| zoned.timestamp())
                .map_err(|_| ExpandError::Time),
        },
    }
}

pub fn moments(name: &str, zone: &TimeZone, values: &str) -> Result<String, ExpandError> {
    let stamps = values
        .split(',')
        .filter(|value| !value.is_empty())
        .map(|value| {
            if value.ends_with('Z') {
                return Ok(value.to_owned());
            }
            DateTime::strptime(LOCAL_STAMP, value)
                .and_then(|local| local.to_zoned_datetime(zone.clone()))
                .map(|zoned| zoned.timestamp().strftime(UTC_STAMP).to_string())
                .map_err(|_| ExpandError::Time)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(format!("{name}:{}", stamps.join(",")))
}

pub fn placed(line: &str) -> Result<String, ExpandError> {
    let Some((head, values)) = line.split_once(':') else {
        return Ok(line.to_owned());
    };
    let mut parts = head.split(';');
    let name = parts.next().unwrap_or_default();
    let Some(tzid) = parts.find_map(|part| part.strip_prefix("TZID=")) else {
        return Ok(line.to_owned());
    };
    let tzid: TimeZoneName = tzid
        .trim_matches('"')
        .parse()
        .map_err(|_| ExpandError::Time)?;
    moments(name, &zone(Some(&tzid))?, values)
}

pub fn rules(details: &EventDetails) -> Result<RRuleSet, ExpandError> {
    let refused = |error: rrule::RRuleError| ExpandError::Recurrence(error.to_string());
    let lines = details
        .recurrence
        .iter()
        .map(|line| placed(line.as_str()))
        .collect::<Result<Vec<_>, _>>()?
        .join("\n");
    match &details.start {
        EventTime::Date { date } => {
            let start = date.strftime(DATE_STAMP);
            format!("DTSTART;VALUE=DATE:{start}\n{lines}")
                .parse()
                .map_err(refused)
        }
        EventTime::At(at) => {
            let start = ZonedDateTime::new(instant(&details.start)?, zone(at.zone())?);
            RRuleSet::new(start)
                .set_from_string(&lines)
                .map_err(refused)
        }
    }
}

pub fn stamp(original: Original) -> String {
    match original {
        Original::Date(date) => date.strftime(DATE_STAMP).to_string(),
        Original::Instant(instant) => instant.strftime(UTC_STAMP).to_string(),
    }
}

pub fn read_stamp(value: &str) -> Option<Original> {
    if value.len() == 8 {
        Date::strptime(DATE_STAMP, value).ok().map(Original::Date)
    } else {
        DateTime::strptime(LOCAL_STAMP, value.strip_suffix('Z')?)
            .ok()
            .and_then(|local| TimeZone::UTC.to_zoned_datetime(local).ok())
            .map(|zoned| Original::Instant(zoned.timestamp()))
    }
}

pub fn occurrence_id(series: &str, original: Original) -> String {
    format!("{series}{OCCURRENCE_SEPARATOR}{}", stamp(original))
}

pub fn split_occurrence(id: &str) -> Option<(&str, Original)> {
    let (series, stamp) = id.rsplit_once(OCCURRENCE_SEPARATOR)?;
    Some((series, read_stamp(stamp)?))
}

pub fn original_time(details: &EventDetails, original: Original) -> Result<EventTime, ExpandError> {
    match (original, &details.start) {
        (Original::Date(date), EventTime::Date { .. }) => Ok(EventTime::Date { date }),
        (Original::Instant(instant), EventTime::At(at)) => {
            DateTimeAt::new(DateTimeValue::Instant(instant), at.zone().cloned())
                .map(EventTime::At)
                .map_err(|_| ExpandError::Time)
        }
        _ => Err(ExpandError::Time),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    pub original: Original,
    pub start: EventTime,
    pub end: EventTime,
    pub sort: Timestamp,
}

fn occurrence_of(
    details: &EventDetails,
    zoned: &ZonedDateTime,
    length: SignedDuration,
) -> Result<Occurrence, ExpandError> {
    let start_instant = zoned.timestamp();
    let end_instant = start_instant
        .checked_add(length)
        .map_err(|_| ExpandError::Time)?;
    Ok(match &details.start {
        EventTime::Date { .. } => {
            let date = zoned.date();
            let end_date = TimeZone::UTC.to_datetime(end_instant).date();
            Occurrence {
                original: Original::Date(date),
                start: EventTime::Date { date },
                end: EventTime::Date { date: end_date },
                sort: start_instant,
            }
        }
        EventTime::At(at) => {
            let at_time = |instant| {
                DateTimeAt::new(DateTimeValue::Instant(instant), at.zone().cloned())
                    .map(EventTime::At)
                    .map_err(|_| ExpandError::Time)
            };
            Occurrence {
                original: Original::Instant(start_instant),
                start: at_time(start_instant)?,
                end: at_time(end_instant)?,
                sort: start_instant,
            }
        }
    })
}

pub fn length(details: &EventDetails) -> Result<SignedDuration, ExpandError> {
    Ok(instant(&details.end)?.duration_since(instant(&details.start)?))
}

pub fn overlaps(start: Timestamp, end: Timestamp, from: Timestamp, to: Timestamp) -> bool {
    start < to && (end > from || start >= from)
}

pub fn occurrences(
    details: &EventDetails,
    from: Timestamp,
    to: Timestamp,
    at_most: usize,
) -> Result<Vec<Occurrence>, ExpandError> {
    let set = rules(details)?;
    let length = length(details)?;
    let window = from.checked_sub(length).map_err(|_| ExpandError::Time)?;
    let begin = ZonedDateTime::new(window, set.get_dt_start().time_zone().clone());
    let mut found = Vec::new();
    for zoned in set.iter_from(&begin) {
        if found.len() >= at_most || zoned.timestamp() >= to {
            break;
        }
        let occurrence = occurrence_of(details, &zoned, length)?;
        let end = occurrence
            .sort
            .checked_add(length)
            .map_err(|_| ExpandError::Time)?;
        if overlaps(occurrence.sort, end, from, to) {
            found.push(occurrence);
        }
    }
    Ok(found)
}

pub fn occurrence_at(
    details: &EventDetails,
    original: Original,
) -> Result<Option<Occurrence>, ExpandError> {
    let time = original_time(details, original)?;
    let at = instant(&time)?;
    let set = rules(details)?;
    let length = length(details)?;
    let begin = ZonedDateTime::new(at, set.get_dt_start().time_zone().clone());
    let Some(zoned) = set.iter_from(&begin).next() else {
        return Ok(None);
    };
    if zoned.timestamp() == at {
        occurrence_of(details, &zoned, length).map(Some)
    } else {
        Ok(None)
    }
}

pub fn exdate_line(original: Original) -> String {
    match original {
        Original::Date(date) => format!("EXDATE;VALUE=DATE:{}", date.strftime(DATE_STAMP)),
        Original::Instant(instant) => format!("EXDATE:{}", instant.strftime(UTC_STAMP)),
    }
}

#[cfg(test)]
mod tests;
