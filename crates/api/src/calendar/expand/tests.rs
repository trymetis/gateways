use metis_gateway_contract::calendar::{EventStatus, RecurrenceLine};
use proptest::prelude::*;

use super::*;
use crate::fakes::{at, id};

fn lisbon(local: &str) -> EventTime {
    EventTime::At(
        DateTimeAt::new(
            DateTimeValue::Local(local.parse().unwrap()),
            Some(id("Europe/Lisbon")),
        )
        .unwrap(),
    )
}

fn details(start: EventTime, end: EventTime, recurrence: &[&str]) -> EventDetails {
    EventDetails {
        series: None,
        group: id("work"),
        title: "Kiln firing".to_owned(),
        description: None,
        location: None,
        start,
        end,
        status: EventStatus::Confirmed,
        recurrence: recurrence
            .iter()
            .map(|line| id::<RecurrenceLine>(line))
            .collect(),
        conference: None,
    }
}

fn starts(found: &[Occurrence]) -> Vec<Timestamp> {
    found.iter().map(|occurrence| occurrence.sort).collect()
}

#[test]
fn a_weekly_series_keeps_its_local_hour_across_summer_time() {
    let series = details(
        lisbon("2026-03-04T09:30:00"),
        lisbon("2026-03-04T10:30:00"),
        &["RRULE:FREQ=WEEKLY"],
    );
    let found = occurrences(
        &series,
        at("2026-03-20T00:00:00Z"),
        at("2026-04-05T00:00:00Z"),
        10,
    )
    .unwrap();
    assert_eq!(
        starts(&found),
        [at("2026-03-25T09:30:00Z"), at("2026-04-01T08:30:00Z")]
    );
}

#[test]
fn an_excluded_date_is_not_expanded() {
    let series = details(
        lisbon("2026-03-04T09:30:00"),
        lisbon("2026-03-04T10:30:00"),
        &[
            "RRULE:FREQ=WEEKLY;COUNT=3",
            "EXDATE;TZID=Europe/Lisbon:20260311T093000",
        ],
    );
    let found = occurrences(
        &series,
        at("2026-03-01T00:00:00Z"),
        at("2026-04-01T00:00:00Z"),
        10,
    )
    .unwrap();
    assert_eq!(
        starts(&found),
        [at("2026-03-04T09:30:00Z"), at("2026-03-18T09:30:00Z")]
    );
}

#[test]
fn an_occurrence_running_into_the_range_is_included() {
    let series = details(
        lisbon("2026-03-04T23:00:00"),
        lisbon("2026-03-05T01:00:00"),
        &["RRULE:FREQ=DAILY"],
    );
    let found = occurrences(
        &series,
        at("2026-03-06T00:30:00Z"),
        at("2026-03-06T12:00:00Z"),
        10,
    )
    .unwrap();
    assert_eq!(starts(&found), [at("2026-03-05T23:00:00Z")]);
}

#[test]
fn a_whole_day_series_expands_to_dates() {
    let series = details(
        EventTime::Date {
            date: "2026-03-02".parse().unwrap(),
        },
        EventTime::Date {
            date: "2026-03-03".parse().unwrap(),
        },
        &["RRULE:FREQ=DAILY;COUNT=3", "EXDATE;VALUE=DATE:20260303"],
    );
    let found = occurrences(
        &series,
        at("2026-03-01T00:00:00Z"),
        at("2026-03-10T00:00:00Z"),
        10,
    )
    .unwrap();
    assert_eq!(
        found
            .iter()
            .map(|occurrence| occurrence.start.clone())
            .collect::<Vec<_>>(),
        [
            EventTime::Date {
                date: "2026-03-02".parse().unwrap()
            },
            EventTime::Date {
                date: "2026-03-04".parse().unwrap()
            }
        ]
    );
}

#[test]
fn a_time_off_the_series_is_no_occurrence() {
    let series = details(
        lisbon("2026-03-04T09:30:00"),
        lisbon("2026-03-04T10:30:00"),
        &["RRULE:FREQ=WEEKLY"],
    );
    assert_eq!(
        occurrence_at(&series, Original::Instant(at("2026-03-12T09:30:00Z"))),
        Ok(None)
    );
}

#[test]
fn an_unreadable_rule_is_refused() {
    let series = details(
        lisbon("2026-03-04T09:30:00"),
        lisbon("2026-03-04T10:30:00"),
        &["RRULE:FREQ=FORTNIGHTLY"],
    );
    assert!(matches!(rules(&series), Err(ExpandError::Recurrence(_))));
}

#[test]
fn exclusion_lines_name_the_original_start() {
    assert_eq!(
        [
            exdate_line(Original::Instant(at("2026-03-11T09:30:00Z"))),
            exdate_line(Original::Date("2026-03-03".parse().unwrap())),
        ],
        ["EXDATE:20260311T093000Z", "EXDATE;VALUE=DATE:20260303"]
    );
}

proptest! {
    #[test]
    fn an_occurrence_id_splits_back_into_its_series_and_start(
        series in "[A-Za-z0-9-]{1,40}",
        seconds in 0_i64..4_000_000_000,
        whole_day in any::<bool>(),
    ) {
        let instant = Timestamp::from_second(seconds).unwrap();
        let original = if whole_day {
            Original::Date(TimeZone::UTC.to_datetime(instant).date())
        } else {
            Original::Instant(instant)
        };
        let id = occurrence_id(&series, original);
        prop_assert_eq!(split_occurrence(&id), Some((series.as_str(), original)));
    }
}
