use icalendar::Property;
use icu_time::zone::WindowsParser;
use icu_time::zone::iana::IanaParserExtended;
use jiff::civil::{Date, DateTime, Weekday};
use jiff::tz::{Offset, TimeZone};
use jiff::{SignedDuration, Timestamp, ToSpan};
use metis_gateway_contract::calendar::TimeZoneName;

use super::expand::LOCAL_STAMP;
use super::ics::Block;

const HORIZON_YEARS: i64 = 10;
const NAME_SEGMENTS: [usize; 3] = [3, 2, 1];

pub fn named(tzid: &str) -> Option<TimeZoneName> {
    if let Ok(name) = tzid.parse() {
        return Some(name);
    }
    if let Some(zone) = WindowsParser::new().parse(tzid, None) {
        return IanaParserExtended::new()
            .iter()
            .find(|known| known.time_zone == zone)
            .and_then(|known| known.canonical.parse().ok());
    }
    let segments: Vec<&str> = tzid.split('/').collect();
    NAME_SEGMENTS.iter().find_map(|kept| {
        let start = segments
            .len()
            .checked_sub(*kept)
            .filter(|start| *start > 0)?;
        segments.get(start..)?.join("/").parse().ok()
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    at: DateTime,
    before: Offset,
    after: Offset,
    daylight: bool,
    abbreviation: String,
}

impl Change {
    fn part(&self, rule: Option<String>) -> Block {
        let mut lines = vec![
            Property::new("DTSTART", self.at.strftime(LOCAL_STAMP).to_string()),
            Property::new("TZOFFSETFROM", offset(self.before)),
            Property::new("TZOFFSETTO", offset(self.after)),
            Property::new("TZNAME", self.abbreviation.clone()),
        ];
        lines.extend(rule.map(|rule| Property::new("RRULE", rule)));
        Block {
            name: if self.daylight {
                "DAYLIGHT"
            } else {
                "STANDARD"
            },
            lines,
            blocks: Vec::new(),
        }
    }

    fn is_like(&self, other: &Self) -> bool {
        self.at.month() == other.at.month()
            && self.at.time() == other.at.time()
            && self.at.weekday() == other.at.weekday()
            && (self.before, self.after, self.daylight)
                == (other.before, other.after, other.daylight)
    }
}

fn offset(offset: Offset) -> String {
    let seconds = offset.seconds();
    let sign = if seconds < 0 { '-' } else { '+' };
    let seconds = seconds.unsigned_abs();
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if rest == 0 {
        format!("{sign}{hours:02}{minutes:02}")
    } else {
        format!("{sign}{hours:02}{minutes:02}{rest:02}")
    }
}

fn changes(zone: &TimeZone, from: Timestamp) -> Vec<Change> {
    let until = from
        .checked_add(SignedDuration::from_hours(HORIZON_YEARS * 366 * 24))
        .unwrap_or(Timestamp::MAX);
    let mut found: Vec<_> = zone.preceding(from).take(2).collect();
    found.reverse();
    found.extend(
        zone.following(from.saturating_sub(1.nanosecond()).unwrap_or(from))
            .take_while(|change| change.timestamp() < until),
    );
    found
        .into_iter()
        .map(|change| {
            let moment = change.timestamp();
            let before = zone.to_offset(moment.saturating_sub(1.nanosecond()).unwrap_or(moment));
            Change {
                at: before.to_datetime(moment),
                before,
                after: change.offset(),
                daylight: change.dst().is_dst(),
                abbreviation: change.abbreviation().to_owned(),
            }
        })
        .collect()
}

const fn day_code(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "MO",
        Weekday::Tuesday => "TU",
        Weekday::Wednesday => "WE",
        Weekday::Thursday => "TH",
        Weekday::Friday => "FR",
        Weekday::Saturday => "SA",
        Weekday::Sunday => "SU",
    }
}

fn from_start(date: Date) -> i8 {
    (date.day() - 1) / 7 + 1
}

fn from_end(date: Date) -> i8 {
    -((date.days_in_month() - date.day()) / 7 + 1)
}

fn yearly(changes: &[&Change]) -> Option<String> {
    let first = changes.first()?;
    let consecutive = changes
        .windows(2)
        .all(|pair| matches!(pair, [one, next] if next.at.year() == one.at.year() + 1));
    if changes.len() < 2 || !consecutive || !changes.iter().all(|change| change.is_like(first)) {
        return None;
    }
    let weeks: [fn(Date) -> i8; 2] = [from_start, from_end];
    let week = weeks.into_iter().find_map(|week| {
        let wanted = week(first.at.date());
        changes
            .iter()
            .all(|change| week(change.at.date()) == wanted)
            .then_some(wanted)
    })?;
    Some(format!(
        "FREQ=YEARLY;BYMONTH={};BYDAY={week}{}",
        first.at.month(),
        day_code(first.at.weekday())
    ))
}

fn parts(zone: &TimeZone, from: Timestamp) -> Vec<Block> {
    let changes = changes(zone, from);
    let ruled: Option<Vec<_>> = [0, 1]
        .into_iter()
        .map(|first| {
            let half: Vec<&Change> = changes.iter().skip(first).step_by(2).collect();
            Some(half.first()?.part(Some(yearly(&half)?)))
        })
        .collect();
    if let Some(ruled) = ruled {
        return ruled;
    }
    if changes.is_empty() {
        let info = zone.to_offset_info(from);
        return vec![
            Change {
                at: DateTime::constant(1970, 1, 1, 0, 0, 0, 0),
                before: info.offset(),
                after: info.offset(),
                daylight: false,
                abbreviation: info.abbreviation().to_owned(),
            }
            .part(None),
        ];
    }
    changes.iter().map(|change| change.part(None)).collect()
}

pub fn definition(name: &TimeZoneName, from: Timestamp) -> Option<Block> {
    let zone = name.zone().ok()?;
    Some(Block {
        name: "VTIMEZONE",
        lines: vec![Property::new("TZID", name.as_str())],
        blocks: parts(&zone, from),
    })
}

#[cfg(test)]
mod tests;
