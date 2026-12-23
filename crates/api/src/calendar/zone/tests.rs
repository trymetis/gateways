use jiff::Span;
use rrule::RRuleSet;

use super::*;
use crate::fakes::{at, id};

fn property(part: &Block, name: &str) -> Option<String> {
    part.lines
        .iter()
        .find(|line| line.key() == name)
        .map(|line| line.value().to_owned())
}

fn seconds(offset: &str) -> SignedDuration {
    let digits: i64 = offset[1..3].parse::<i64>().unwrap() * 3600
        + offset[3..5].parse::<i64>().unwrap() * 60
        + offset.get(5..7).map_or(0, |rest| rest.parse().unwrap());
    SignedDuration::from_secs(if offset.starts_with('-') {
        -digits
    } else {
        digits
    })
}

fn onsets(definition: &Block) -> Vec<(Timestamp, SignedDuration)> {
    let mut onsets = Vec::new();
    for part in &definition.blocks {
        let start = property(part, "DTSTART").unwrap();
        let before = seconds(&property(part, "TZOFFSETFROM").unwrap());
        let after = seconds(&property(part, "TZOFFSETTO").unwrap());
        let locals = property(part, "RRULE").map_or_else(
            || vec![at_utc(&start)],
            |rule| {
                format!("DTSTART:{start}Z\nRRULE:{rule}")
                    .parse::<RRuleSet>()
                    .unwrap()
                    .into_iter()
                    .take(60)
                    .map(|zoned| zoned.timestamp())
                    .collect()
            },
        );
        onsets.extend(locals.into_iter().map(|local| (local - before, after)));
    }
    onsets.sort_unstable();
    onsets
}

fn at_utc(local: &str) -> Timestamp {
    DateTime::strptime(LOCAL_STAMP, local)
        .unwrap()
        .to_zoned_datetime(TimeZone::UTC)
        .unwrap()
        .timestamp()
}

#[test]
fn every_zone_is_defined_as_it_is_kept_from_any_year_until_nine_years_on() {
    let latest = at("2026-03-04T09:30:00Z");
    let mut checked = 0;
    for name in jiff::tz::TimeZoneDatabase::bundled().available() {
        let name: TimeZoneName = id(name.as_str());
        let zone = name.zone().unwrap();
        for from in [
            "1998-01-01T00:00:00Z",
            "2013-07-01T00:00:00Z",
            "2021-05-01T00:00:00Z",
        ] {
            let from = at(from);
            let onsets = onsets(&definition(&name, from, latest).unwrap());
            for month in (0..).step_by(5) {
                let moment = from.to_zoned_datetime(TimeZone::UTC) + Span::new().months(month);
                if moment.timestamp() > latest + SignedDuration::from_hours(9 * 365 * 24) {
                    break;
                }
                let kept = zone.to_offset(moment.timestamp()).seconds();
                let (_, defined) = onsets
                    .iter()
                    .rfind(|(onset, _)| *onset <= moment.timestamp())
                    .unwrap();
                assert_eq!(
                    *defined,
                    SignedDuration::from_secs(kept.into()),
                    "{name} from {from} at {moment}"
                );
            }
            checked += 1;
        }
    }
    assert!(checked > 1200);
}

#[test]
fn a_zone_with_summer_time_is_two_yearly_rules() {
    let definition = definition(
        &id("Europe/Lisbon"),
        at("2026-03-04T09:30:00Z"),
        at("2026-03-04T09:30:00Z"),
    )
    .unwrap();
    let mut file = String::new();
    definition.write(&mut file).unwrap();
    assert_eq!(
        file,
        "BEGIN:VTIMEZONE\r\n\
         TZID:Europe/Lisbon\r\n\
         BEGIN:DAYLIGHT\r\n\
         DTSTART:20250330T010000\r\n\
         TZOFFSETFROM:+0000\r\n\
         TZOFFSETTO:+0100\r\n\
         TZNAME:WEST\r\n\
         RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\n\
         END:DAYLIGHT\r\n\
         BEGIN:STANDARD\r\n\
         DTSTART:20251026T020000\r\n\
         TZOFFSETFROM:+0100\r\n\
         TZOFFSETTO:+0000\r\n\
         TZNAME:WET\r\n\
         RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\n\
         END:STANDARD\r\n\
         END:VTIMEZONE\r\n"
    );
}

#[test]
fn a_zone_is_read_by_any_of_the_names_calendars_write() {
    let names = [
        "Europe/Lisbon",
        "W. Europe Standard Time",
        "Eastern Standard Time",
        "India Standard Time",
        "/freeassociation.sourceforge.net/Europe/Berlin",
        "/softwarestudio.org/Olson_20011030_5/America/Argentina/Buenos_Aires",
        "Customized Time Zone",
    ];
    assert_eq!(
        names.map(|name| named(name).map(String::from)),
        [
            Some("Europe/Lisbon"),
            Some("Europe/Berlin"),
            Some("America/New_York"),
            Some("Asia/Kolkata"),
            Some("Europe/Berlin"),
            Some("America/Argentina/Buenos_Aires"),
            None,
        ]
        .map(|name| name.map(str::to_owned))
    );
}
