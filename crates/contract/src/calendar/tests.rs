use super::*;

#[test]
fn a_time_with_an_offset_reads_as_an_instant() {
    assert_eq!(
        "2026-09-14T09:30:00+01:00".parse::<DateTimeValue>(),
        Ok(DateTimeValue::Instant(
            "2026-09-14T08:30:00Z".parse().unwrap()
        ))
    );
}

#[test]
fn a_time_without_an_offset_reads_as_a_local_time() {
    assert_eq!(
        "2026-11-02T10:00:00".parse::<DateTimeValue>(),
        Ok(DateTimeValue::Local("2026-11-02T10:00:00".parse().unwrap()))
    );
}

#[test]
fn a_date_time_that_is_not_a_time_is_refused() {
    assert_eq!(
        "next tuesday".parse::<DateTimeValue>(),
        Err(CalendarValueError::DateTime)
    );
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
