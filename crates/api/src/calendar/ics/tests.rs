use metis_gateway_contract::calendar::Scheduling;

use super::*;
use crate::fakes::{at, id};

fn local(value: &str, zone: &str) -> EventTime {
    EventTime::At(
        DateTimeAt::new(DateTimeValue::Local(value.parse().unwrap()), Some(id(zone))).unwrap(),
    )
}

fn guest_named(email: &str, name: &str, response: AttendeeResponse) -> Attendee {
    Attendee {
        response,
        ..Attendee::from(Invitee {
            email: id(email),
            name: Some(name.to_owned()),
            optional: response == AttendeeResponse::Tentative,
        })
    }
}

fn firing() -> EventDraft {
    EventDraft {
        details: EventDetails {
            series: None,
            group: id("primary"),
            title: "Kiln firing; cone 6, celadon".to_owned(),
            description: Some("Bring tiles.\nDoors at nine.".to_owned()),
            location: Some("Studio 2, Rua do Forno".to_owned()),
            start: local("2026-03-04T09:30:00", "Europe/Lisbon"),
            end: local("2026-03-04T11:00:00", "Europe/Lisbon"),
            status: EventStatus::Confirmed,
            recurrence: vec![
                id("RRULE:FREQ=WEEKLY;COUNT=9"),
                id("EXDATE:20260311T093000Z"),
            ],
            conference: Some(Conference {
                url: Some("https://meet.lanternworks.net/kiln".to_owned()),
                name: None,
                meeting_id: None,
                passcode: None,
                phones: Vec::new(),
            }),
        },
        organizer: Some(Attendee {
            organizer: true,
            ..guest_named(
                "ana.rivas@quillfeather.org",
                "Ana Rivas",
                AttendeeResponse::Accepted,
            )
        }),
        attendees: vec![
            guest_named(
                "odile@lanternworks.net",
                "Marchetti, Odile",
                AttendeeResponse::NeedsAction,
            ),
            guest_named(
                "bo@kilnhouse.example",
                "Bo Tanaka",
                AttendeeResponse::Tentative,
            ),
        ],
        scheduling: Scheduling {
            uid: id("firing-7@quillfeather.org"),
            sequence: 4,
            stamped_at: None,
            occurrence: None,
        },
    }
}

fn written(draft: &EventDraft) -> String {
    let part = Part {
        draft,
        attendees: draft.attendees.clone(),
        sequence: draft.scheduling.sequence,
        status: draft.details.status,
        excluded: Vec::new(),
        stamped_at: at("2026-03-01T08:15:00Z"),
    };
    write(Method::Request, &[part]).unwrap()
}

fn invitation(lines: &str) -> Vec<u8> {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n\
         UID:glaze-3@lanternworks.net\r\n{lines}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
    .into_bytes()
}

fn read_details(lines: &str) -> Option<EventDetails> {
    let (_, notices) = read(&invitation(lines))?;
    notices.into_iter().next()?.details
}

#[test]
fn what_is_written_is_read_back_whole() {
    let draft = firing();
    let (method, notices) = read(written(&draft).as_bytes()).unwrap();
    let notice = notices.first().unwrap();
    assert_eq!(
        (method, notice),
        (
            Method::Request,
            &Notice {
                uid: id("firing-7@quillfeather.org"),
                sequence: 4,
                stamped_at: Some(at("2026-03-01T08:15:00Z")),
                occurrence: None,
                details: Some(draft.details),
                organizer: draft.organizer,
                attendees: draft.attendees,
            }
        )
    );
}

#[test]
fn an_excluded_date_is_written_in_the_zone_of_the_start() {
    let text = written(&firing());
    assert!(
        text.contains("\r\nEXDATE;TZID=Europe/Lisbon:20260311T093000\r\n"),
        "{text}"
    );
}

#[test]
fn a_name_cannot_add_a_line_or_a_guest() {
    let mut draft = firing();
    draft.attendees = vec![guest_named(
        "odile@lanternworks.net",
        "Odile\"\r\nATTENDEE:mailto:mallory@elsewhere.example",
        AttendeeResponse::NeedsAction,
    )];
    draft.details.title = "Kiln\r\nATTENDEE:mailto:mallory@elsewhere.example".to_owned();
    let (_, notices) = read(written(&draft).as_bytes()).unwrap();
    let guests = &notices.first().unwrap().attendees;
    assert_eq!(
        guests
            .iter()
            .map(|guest| guest.invitee.email.as_str())
            .collect::<Vec<_>>(),
        ["odile@lanternworks.net"]
    );
}

#[test]
fn a_whole_day_and_a_length_are_read() {
    let day = read_details("DTSTART;VALUE=DATE:20260304").unwrap();
    let long =
        read_details("DTSTART;TZID=Romance Standard Time:20260304T093000\r\nDURATION:PT1H30M")
            .unwrap();
    assert_eq!(
        (day.start, day.end),
        (
            EventTime::Date {
                date: "2026-03-04".parse().unwrap()
            },
            EventTime::Date {
                date: "2026-03-05".parse().unwrap()
            }
        )
    );
    assert_eq!(
        (long.start, expand::instant(&long.end).unwrap()),
        (
            local("2026-03-04T09:30:00", "Europe/Paris"),
            at("2026-03-04T10:00:00Z")
        )
    );
}

#[test]
fn a_repeat_that_ends_on_a_day_includes_that_day() {
    let details = read_details(
        "DTSTART;TZID=Europe/Lisbon:20260304T093000\r\nDURATION:PT1H\r\n\
         RRULE:FREQ=DAILY;UNTIL=20260306\r\nEXDATE;TZID=Europe/Lisbon:20260305T093000",
    )
    .unwrap();
    let found = expand::occurrences(
        &details,
        at("2026-03-01T00:00:00Z"),
        at("2026-04-01T00:00:00Z"),
        10,
    )
    .unwrap();
    assert_eq!(
        found
            .iter()
            .map(|occurrence| occurrence.sort)
            .collect::<Vec<_>>(),
        [at("2026-03-04T09:30:00Z"), at("2026-03-06T09:30:00Z")]
    );
}

#[test]
fn a_time_in_no_known_zone_is_not_guessed() {
    for start in [
        "DTSTART:20260304T093000",
        "DTSTART;TZID=Customized Time Zone:20260304T093000",
        "DTSTART:next week",
        "DTSTART:20260304T093000Z\r\nDTEND:20260304T083000Z",
        "DTSTART:20260304T093000Z\r\nRRULE:FREQ=OFTEN",
    ] {
        assert_eq!(read_details(start), None, "{start}");
    }
}

#[test]
fn a_file_that_is_no_invitation_is_left_alone() {
    let nested = format!(
        "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\n{}",
        "BEGIN:VEVENT\r\n".repeat(200_000)
    );
    for file in [
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n",
        "BEGIN:VCALENDAR\r\nMETHOD:PUBLISH\r\nEND:VCALENDAR\r\n",
        "Firing starts at noon.",
        "",
        &nested[..900_000],
        &nested,
    ] {
        assert_eq!(read(file.as_bytes()), None);
    }
}
