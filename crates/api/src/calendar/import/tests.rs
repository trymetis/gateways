use axum::body::Body;
use axum::http::Request;
use futures_executor::block_on;
use metis_gateway_contract::calendar::{AttendeeResponse, EventGroup, Scheduling};
use metis_gateway_contract::change::{Change, LocatedKind};
use metis_gateway_contract::id::AccountId;
use serde_json::json;

use super::*;
use crate::fakes::{ACCOUNT_TOKEN, Answer, Fakes, call, gateway, id, signed_in_account};

const ORGANIZER: &str = "ORGANIZER;CN=Odile Marchetti:mailto:odile@lanternworks.net\r\n";
const MYSELF: &str = "ORGANIZER;CN=Ana Rivas:mailto:ana.rivas+studio@quillfeather.org\r\n";
const GUESTS: &str = "ATTENDEE;PARTSTAT=ACCEPTED:mailto:bo@kilnhouse.example\r\n\
    ATTENDEE;PARTSTAT=TENTATIVE;CN=Ana:mailto:ana.rivas@quillfeather.org\r\n";
const TIMES: &str = "DTSTART;TZID=Europe/Berlin:20260305T160000\r\n\
    DTEND;TZID=Europe/Berlin:20260305T170000\r\n";
const MOVED: &str = "RECURRENCE-ID;TZID=Europe/Berlin:20260312T160000\r\n\
    DTSTART;TZID=Europe/Berlin:20260312T180000\r\n\
    DTEND;TZID=Europe/Berlin:20260312T190000\r\n";

fn event(sequence: u32, title: &str, lines: &[&str]) -> String {
    format!(
        "BEGIN:VEVENT\r\nUID:glaze-review-3@lanternworks.net\r\nSEQUENCE:{sequence}\r\n\
         DTSTAMP:20260301T070000Z\r\nSUMMARY:{title}\r\n{}END:VEVENT\r\n",
        lines.concat()
    )
}

fn file(method: &str, events: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{method}{events}END:VCALENDAR\r\n")
}

struct Desk {
    gateway: Arc<Gateway>,
    fakes: Fakes,
    account: AccountId,
}

impl Desk {
    fn new() -> Self {
        let (gateway, fakes) = gateway();
        let (account, _) = signed_in_account(&fakes);
        Self {
            gateway,
            fakes,
            account,
        }
    }

    fn send(&self, uri: &str, file: impl Into<Body>) -> Answer {
        call(
            &self.gateway,
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("authorization", format!("Bearer {ACCOUNT_TOKEN}"))
                .header("content-type", "text/calendar")
                .body(file.into())
                .unwrap(),
        )
    }

    fn import(&self, events: &str) -> Answer {
        self.send("/v2/calendar/events/import", file("", events))
    }

    fn outcome(&self, events: &str) -> String {
        let answer = self.import(events);
        assert_eq!(answer.status.as_u16(), 200, "{}", answer.text());
        answer.json()["outcome"].as_str().unwrap().to_owned()
    }

    fn refusal(&self, file: &str) -> (u16, String) {
        let answer = self.send("/v2/calendar/events/import", file.to_owned());
        (
            answer.status.as_u16(),
            answer.json()["error"].as_str().unwrap().to_owned(),
        )
    }

    fn events(&self) -> Vec<Event> {
        self.fakes.calendar.all()
    }

    fn one(&self) -> Event {
        let mut events = self.events();
        assert_eq!(events.len(), 1);
        events.remove(0)
    }
}

fn guests(event: &Event) -> Vec<(String, AttendeeResponse)> {
    event
        .attendees
        .iter()
        .map(|guest| (guest.invitee.email.to_string(), guest.response))
        .collect()
}

#[test]
fn a_new_event_keeps_its_organizer_guests_and_uid_and_emails_nobody() {
    let desk = Desk::new();

    let answer = desk.import(&event(4, "Glaze review", &[TIMES, ORGANIZER, GUESTS]));

    let stored = desk.one();
    assert_eq!(
        (
            answer.status.as_u16(),
            answer.json()["outcome"].clone(),
            answer.json()["event"]["id"].clone(),
            answer.json()["event"]["title"].clone(),
        ),
        (
            200,
            json!("added"),
            json!(stored.id.as_str()),
            json!("Glaze review")
        )
    );
    assert_eq!(
        (
            stored.organizer.as_ref().unwrap().invitee.email.to_string(),
            guests(&stored),
            stored.scheduling.clone(),
            stored.details.group.as_str(),
        ),
        (
            "odile@lanternworks.net".to_owned(),
            vec![
                (
                    "bo@kilnhouse.example".to_owned(),
                    AttendeeResponse::Accepted
                ),
                (
                    "ana.rivas@quillfeather.org".to_owned(),
                    AttendeeResponse::Tentative
                ),
            ],
            Scheduling {
                uid: id("glaze-review-3@lanternworks.net"),
                sequence: 4,
                stamped_at: Some("2026-03-01T07:00:00Z".parse().unwrap()),
                occurrence: None,
            },
            "primary",
        )
    );
    assert_eq!(desk.fakes.mail.sent().len(), 0);
    let changes = desk.fakes.changes.all();
    assert_eq!(changes.len(), 1);
    assert!(matches!(
        &changes[0],
        Change::Calendar(change)
            if change.id == stored.id && matches!(change.kind, LocatedKind::Created(_))
    ));
}

#[test]
fn an_invitation_a_published_event_and_a_file_without_a_method_are_imported() {
    for method in ["METHOD:REQUEST\r\n", "METHOD:publish\r\n", ""] {
        let desk = Desk::new();
        let file = file(method, &event(0, "Glaze review", &[TIMES, ORGANIZER]));
        let answer = desk.send("/v2/calendar/events/import", file);
        assert_eq!(answer.json()["outcome"], json!("added"), "{method}");
    }
}

#[test]
fn a_file_that_is_no_invitation_is_refused_and_stores_nothing() {
    let desk = Desk::new();
    let review = event(0, "Glaze review", &[TIMES, ORGANIZER]);
    let another = review.replace("glaze-review-3", "firing-7");
    let cancelled = event(
        1,
        "Glaze review",
        &[TIMES, ORGANIZER, "STATUS:CANCELLED\r\n"],
    );
    let reply = "The file is a reply or a cancellation, not an invitation.";
    let unreadable = "The file holds an event that cannot be read.";
    let cases = [
        (file("METHOD:REPLY\r\n", &review), reply),
        (file("METHOD:CANCEL\r\n", &review), reply),
        (file("METHOD:COUNTER\r\n", &review), reply),
        (file("", &cancelled), "The event is cancelled."),
        (
            "SUMMARY:Glaze review".to_owned(),
            "The file is not a calendar file.",
        ),
        (file("", ""), "The file holds no event."),
        (
            file(
                "",
                &review.replace("UID:glaze-review-3@lanternworks.net\r\n", ""),
            ),
            unreadable,
        ),
        (file("", &review.replace("DTSTART", "X-START")), unreadable),
        (
            file("", &format!("{review}{another}")),
            "The file holds more than one event.",
        ),
        (
            file("", &event(0, "Glaze review", &[TIMES, GUESTS])),
            "The event lists guests but no organizer.",
        ),
    ];

    for (file, refused) in cases {
        assert_eq!(desk.refusal(&file), (400, refused.to_owned()), "{file}");
    }
    assert_eq!(desk.events(), []);
}

#[test]
fn a_file_over_the_limit_is_refused() {
    let desk = Desk::new();
    let padding = format!("DESCRIPTION:{}\r\n", "glaze ".repeat(180_000));
    let large = file("", &event(0, "Glaze review", &[TIMES, ORGANIZER, &padding]));
    assert_eq!(desk.refusal(&large).0, 413);
}

#[test]
fn an_event_nobody_organizes_becomes_the_accounts_own() {
    let desk = Desk::new();

    let outcome = desk.outcome(&event(0, "Kiln opening", &[TIMES]));

    let stored = desk.one();
    let organizer = stored.organizer.clone().unwrap();
    assert_eq!(
        (
            outcome.as_str(),
            organizer.invitee.email.as_str(),
            guests(&stored)
        ),
        ("added", "ana.rivas@quillfeather.org", vec![])
    );
}

#[test]
fn an_event_the_account_organizes_keeps_its_guests_and_emails_none_of_them() {
    let desk = Desk::new();

    let outcome = desk.outcome(&event(2, "Glaze review", &[TIMES, MYSELF, GUESTS]));

    let stored = desk.one();
    let organizer = stored.organizer.clone().unwrap();
    assert_eq!(
        (
            outcome.as_str(),
            organizer.invitee.email.as_str(),
            guests(&stored)
        ),
        (
            "added",
            "ana.rivas@quillfeather.org",
            vec![(
                "bo@kilnhouse.example".to_owned(),
                AttendeeResponse::Accepted
            )]
        )
    );
    assert_eq!(desk.fakes.mail.sent().len(), 0);
}

#[test]
fn only_a_newer_file_from_the_same_organizer_updates_a_known_event() {
    let desk = Desk::new();
    desk.outcome(&event(2, "Glaze review", &[TIMES, ORGANIZER]));

    let same = desk.outcome(&event(2, "Glaze review, again", &[TIMES, ORGANIZER]));
    let older = desk.outcome(&event(1, "Glaze review, first", &[TIMES, ORGANIZER]));
    let kept = desk.one().details.title;
    let newer = desk.outcome(&event(3, "Glaze review, later", &[TIMES, ORGANIZER]));

    assert_eq!(
        (
            same.as_str(),
            older.as_str(),
            kept.as_str(),
            newer.as_str(),
            desk.one().details.title.as_str(),
        ),
        (
            "unchanged",
            "unchanged",
            "Glaze review",
            "updated",
            "Glaze review, later"
        )
    );
}

#[test]
fn a_file_naming_another_organizer_never_changes_a_known_event() {
    let desk = Desk::new();
    desk.outcome(&event(2, "Glaze review", &[TIMES, ORGANIZER]));
    let stored = desk.one();
    let stranger = ORGANIZER.replace("odile", "mallory");
    let refused = "The calendar holds this event from another organizer.".to_owned();

    for lines in [&[TIMES, stranger.as_str()][..], &[TIMES][..]] {
        assert_eq!(
            desk.refusal(&file("", &event(9, "Taken over", lines))),
            (409, refused.clone())
        );
    }
    assert_eq!(
        desk.outcome(&event(1, "Taken over", &[TIMES, &stranger])),
        "unchanged"
    );
    assert_eq!(desk.one(), stored);
}

#[test]
fn a_known_event_of_the_accounts_own_is_never_changed_by_a_file() {
    let desk = Desk::new();
    desk.outcome(&event(0, "Kiln opening", &[TIMES]));
    let stored = desk.one();

    for organizer in [MYSELF, ORGANIZER] {
        assert_eq!(
            desk.outcome(&event(9, "Taken over", &[TIMES, organizer, GUESTS])),
            "unchanged"
        );
    }
    assert_eq!(desk.one(), stored);
}

#[test]
fn a_series_is_imported_with_its_moved_occurrence_and_answers_the_series() {
    let desk = Desk::new();
    let weekly = event(
        0,
        "Glaze review",
        &[TIMES, "RRULE:FREQ=WEEKLY\r\n", ORGANIZER],
    );
    let moved = event(0, "Glaze review, evening", &[MOVED]);

    let answer = desk.import(&format!("{moved}{weekly}")).json();

    let events = desk.events();
    let (series, occurrence): (Vec<_>, Vec<_>) = events.iter().partition(|event| is_master(event));
    assert_eq!((series.len(), occurrence.len()), (1, 1));
    assert_eq!(
        (
            answer["outcome"].clone(),
            answer["event"]["id"].clone(),
            answer["event"]["recurring"].clone(),
            occurrence[0].details.title.as_str(),
            occurrence[0]
                .details
                .series
                .as_ref()
                .unwrap()
                .series
                .clone(),
            occurrence[0].organizer.clone(),
        ),
        (
            json!("added"),
            json!(series[0].id.as_str()),
            json!(true),
            "Glaze review, evening",
            series[0].id.clone(),
            series[0].organizer.clone(),
        )
    );
}

#[test]
fn a_group_places_a_new_event_and_leaves_a_known_one_where_it_is() {
    let desk = Desk::new();
    for (slug, name) in [("studio", "Studio"), ("family", "Family")] {
        block_on(desk.fakes.calendar.create_group(
            &desk.account,
            EventGroup {
                slug: id(slug),
                name: id(name),
                color: None,
            },
        ))
        .unwrap();
    }
    let import = |group: &str, sequence: u32| {
        desk.send(
            &format!("/v2/calendar/events/import?group={group}"),
            file("", &event(sequence, "Glaze review", &[TIMES, ORGANIZER])),
        )
    };

    let missing = import("workshop", 0).status.as_u16();
    let added = import("studio", 0).json();
    let updated = import("family", 1).json();

    assert_eq!(
        (
            missing,
            added["event"]["group"].clone(),
            updated["outcome"].clone(),
            updated["event"]["group"].clone(),
        ),
        (404, json!("studio"), json!("updated"), json!("studio"))
    );
}
