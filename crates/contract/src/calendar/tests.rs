use super::*;

fn read(json: &str) -> Result<EventTime, String> {
    serde_json::from_str(json).map_err(|error| error.to_string())
}

fn at(value: DateTimeValue, zone: Option<&str>) -> EventTime {
    let zone = zone.map(|zone| zone.parse().unwrap());
    EventTime::At(DateTimeAt::new(value, zone).unwrap())
}

#[test]
fn a_time_with_an_offset_reads_as_an_instant() {
    assert_eq!(
        read(r#"{"dateTime":"2026-09-14T09:30:00+01:00"}"#),
        Ok(at(
            DateTimeValue::Instant("2026-09-14T08:30:00Z".parse().unwrap()),
            None
        ))
    );
}

#[test]
fn a_time_without_an_offset_reads_as_a_local_time_in_its_zone() {
    assert_eq!(
        read(r#"{"dateTime":"2026-11-02T10:00:00","timeZone":"America/Toronto"}"#),
        Ok(at(
            DateTimeValue::Local("2026-11-02T10:00:00".parse().unwrap()),
            Some("America/Toronto")
        ))
    );
}

#[test]
fn a_date_reads_as_a_whole_day() {
    assert_eq!(
        read(r#"{"date":"2026-11-02"}"#),
        Ok(EventTime::Date {
            date: "2026-11-02".parse().unwrap()
        })
    );
}

#[test]
fn an_event_time_that_cannot_be_read_says_why() {
    for (json, reason) in [
        (
            r#"{"dateTime":"next tuesday"}"#,
            "a date-time is an instant with an offset, or a local time",
        ),
        (
            r#"{"dateTime":"2026-11-02T10:00:00"}"#,
            "a local time needs a time zone",
        ),
        (
            r#"{"dateTime":"2026-11-02T10:00:00","timeZone":"Kiln/Works"}"#,
            "a time zone is an IANA name such as Europe/Lisbon",
        ),
        (
            "{}",
            "an event time is a date, or a dateTime with the timeZone it is in",
        ),
    ] {
        let error = read(json).unwrap_err();
        assert!(error.starts_with(reason), "{json}: {error}");
    }
}

#[test]
fn an_event_time_is_written_as_it_is_read() {
    for json in [
        r#"{"date":"2026-11-02"}"#,
        r#"{"dateTime":"2026-11-02T15:00:00Z","timeZone":null}"#,
        r#"{"dateTime":"2026-11-02T10:00:00","timeZone":"America/Toronto"}"#,
    ] {
        assert_eq!(serde_json::to_string(&read(json).unwrap()).unwrap(), json);
    }
}

#[test]
fn a_local_time_without_a_zone_is_refused() {
    let local = DateTimeValue::Local("2026-11-02T10:00:00".parse().unwrap());
    assert_eq!(
        DateTimeAt::new(local, None),
        Err(CalendarValueError::LocalTimeNeedsZone)
    );
}

#[test]
fn a_local_time_with_a_zone_is_accepted() {
    let local = DateTimeValue::Local("2026-11-02T10:00:00".parse().unwrap());
    let at = DateTimeAt::new(local, Some("America/Toronto".parse().unwrap())).unwrap();
    assert_eq!(at.zone().map(TimeZoneName::as_str), Some("America/Toronto"));
}

#[test]
fn an_instant_without_a_zone_is_accepted() {
    let instant = DateTimeValue::Instant("2026-11-02T15:00:00Z".parse().unwrap());
    assert!(DateTimeAt::new(instant, None).is_ok());
}

#[test]
fn a_recurrence_line_of_another_property_is_refused() {
    assert_eq!(
        "SUMMARY:Standup".parse::<RecurrenceLine>(),
        Err(CalendarValueError::Recurrence)
    );
}

#[test]
fn a_recurrence_line_spanning_two_lines_is_refused() {
    assert_eq!(
        "RRULE:FREQ=DAILY\r\nATTENDEE:x".parse::<RecurrenceLine>(),
        Err(CalendarValueError::Recurrence)
    );
}

#[test]
fn a_time_zone_is_kept_in_its_database_spelling() {
    assert_eq!(
        "america/toronto".parse::<TimeZoneName>().map(String::from),
        Ok("America/Toronto".to_owned())
    );
}
