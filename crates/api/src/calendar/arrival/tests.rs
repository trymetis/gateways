use bytes::Bytes;
use futures_executor::block_on;
use metis_gateway_contract::calendar::{EventPatch, Invitee};
use metis_gateway_contract::change::{Change, LocatedKind};

use super::*;
use crate::fakes::{Fakes, at, gateway, id, signed_in_account};
use crate::mail::{Incoming, Verdict, ingest};

struct Desk {
    gateway: Arc<Gateway>,
    fakes: Fakes,
    account: AccountId,
    arrived: std::cell::Cell<u32>,
}

const ORGANIZER: &str = "odile@lanternworks.net";
const GUEST: &str = "ana.rivas@quillfeather.org";

fn invite(sequence: u32, stamp: &str, lines: &str) -> String {
    format!(
        "BEGIN:VEVENT\r\nUID:glaze-review-3@lanternworks.net\r\nSEQUENCE:{sequence}\r\n\
         DTSTAMP:{stamp}\r\n{lines}\r\n\
         ORGANIZER;CN=Odile Marchetti:mailto:{ORGANIZER}\r\n\
         ATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:{GUEST}\r\n\
         ATTENDEE;PARTSTAT=ACCEPTED:mailto:bo@kilnhouse.example\r\nEND:VEVENT\r\n"
    )
}

const REVIEW: &str = "SUMMARY:Glaze review\r\n\
    DTSTART;TZID=W. Europe Standard Time:20260305T160000\r\n\
    DTEND;TZID=W. Europe Standard Time:20260305T170000";
const WEEKLY: &str = "SUMMARY:Glaze review\r\n\
    DTSTART;TZID=Europe/Berlin:20260305T160000\r\n\
    DTEND;TZID=Europe/Berlin:20260305T170000\r\n\
    RRULE:FREQ=WEEKLY";
const MOVED: &str = "SUMMARY:Glaze review, later\r\n\
    RECURRENCE-ID;TZID=Europe/Berlin:20260312T160000\r\n\
    DTSTART;TZID=Europe/Berlin:20260312T180000\r\n\
    DTEND;TZID=Europe/Berlin:20260312T190000";

impl Desk {
    fn new() -> Self {
        let (gateway, fakes) = gateway();
        let (account, _) = signed_in_account(&fakes);
        Self {
            gateway,
            fakes,
            account,
            arrived: std::cell::Cell::new(0),
        }
    }

    fn deliver(&self, from: &str, method: &str, events: &str, verdict: Verdict) {
        self.arrived.set(self.arrived.get() + 1);
        let raw = format!(
            "From: {from}\r\nTo: {GUEST}\r\nSubject: Glaze review\r\n\
             Message-ID: <review-{}@lanternworks.net>\r\nMIME-Version: 1.0\r\n\
             Content-Type: multipart/alternative; boundary=\"kiln\"\r\n\r\n\
             --kiln\r\nContent-Type: text/plain\r\n\r\nGlaze review\r\n\
             --kiln\r\nContent-Type: text/calendar; method={method}\r\n\r\n\
             BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:{method}\r\n{events}END:VCALENDAR\r\n\
             --kiln--\r\n",
            self.arrived.get()
        );
        self.arrive(raw, verdict);
    }

    fn arrive(&self, raw: String, verdict: Verdict) {
        let report = block_on(ingest(
            &self.gateway,
            Incoming {
                raw: Bytes::from(raw),
                recipients: vec![id(GUEST)],
                verdict,
                provider_id: None,
            },
        ))
        .unwrap();
        assert_eq!(report.stored.len() + report.duplicates.len(), 1);
    }

    fn receive(&self, method: &str, events: &str) {
        self.deliver(ORGANIZER, method, events, Verdict::Clean);
    }

    fn events(&self) -> Vec<Event> {
        self.fakes.calendar.all()
    }

    fn one(&self) -> Event {
        let mut events = self.events();
        assert_eq!(events.len(), 1);
        events.remove(0)
    }

    fn answer(&self, event: &Event, reply: Reply) {
        block_on(self.fakes.calendar.respond(
            &self.account,
            &event.id,
            &id(GUEST),
            reply,
            at("2026-03-04T12:00:00Z"),
        ))
        .unwrap();
    }

    fn hosted(&self, recurrence: &[&str]) -> Event {
        let guest = |email: &str| {
            Attendee::from(Invitee {
                email: id(email),
                name: None,
                optional: false,
            })
        };
        let (_, notices) = ics::read(
            format!(
                "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\n{}END:VCALENDAR\r\n",
                invite(2, "20260301T070000Z", REVIEW)
            )
            .as_bytes(),
        )
        .unwrap();
        let mut details = notices[0].details.clone().unwrap();
        details.recurrence = recurrence.iter().map(|line| id(line)).collect();
        let draft = EventDraft {
            details,
            organizer: Some(Attendee {
                organizer: true,
                ..guest(GUEST)
            }),
            attendees: vec![guest(ORGANIZER), guest("bo@kilnhouse.example")],
            scheduling: Scheduling {
                uid: id("firing-7@quillfeather.org"),
                sequence: 2,
                stamped_at: None,
                occurrence: None,
            },
        };
        block_on(self.fakes.calendar.create(&self.account, draft)).unwrap()
    }
}

fn answered(from: &str, stamp: &str, answer: &str, extra: &str) -> String {
    format!(
        "BEGIN:VEVENT\r\nUID:firing-7@quillfeather.org\r\nSEQUENCE:2\r\nDTSTAMP:{stamp}\r\n{extra}\
         ORGANIZER:mailto:{GUEST}\r\nATTENDEE;PARTSTAT={answer}:mailto:{from}\r\nEND:VEVENT\r\n"
    )
}

fn response_of(event: &Event, guest: &str) -> AttendeeResponse {
    event
        .attendees
        .iter()
        .find(|known| known.invitee.email.as_str() == guest)
        .unwrap()
        .response
}

#[test]
fn an_arriving_invitation_is_on_the_calendar_unanswered() {
    let desk = Desk::new();
    desk.receive("REQUEST", &invite(0, "20260301T070000Z", REVIEW));
    let event = desk.one();
    assert_eq!(
        (
            event.details.title.as_str(),
            event.details.group.as_str(),
            expand::instant(&event.details.start).unwrap(),
            event.organizer.as_ref().unwrap().invitee.email.as_str(),
            response_of(&event, GUEST),
            response_of(&event, "bo@kilnhouse.example"),
        ),
        (
            "Glaze review",
            "primary",
            at("2026-03-05T15:00:00Z"),
            ORGANIZER,
            AttendeeResponse::NeedsAction,
            AttendeeResponse::Accepted,
        )
    );
    let recorded = desk.fakes.changes.all();
    assert!(recorded.iter().any(|change| matches!(
        change,
        Change::Calendar(change)
            if change.id == event.id && change.kind == LocatedKind::Created(id("primary"))
    )));
}

#[test]
fn an_invitation_in_spam_or_without_a_method_is_only_mail() {
    let desk = Desk::new();
    let event = invite(0, "20260301T070000Z", REVIEW);
    desk.deliver(ORGANIZER, "REQUEST", &event, Verdict::Spam);
    desk.receive("PUBLISH", &event);
    desk.receive("REQUEST", "BEGIN:VEVENT\r\nUID:\r\nEND:VTODO\r\n");
    assert_eq!(desk.events(), []);
    assert_eq!(desk.fakes.mail.count(&desk.account), 3);
}

#[test]
fn only_a_newer_word_from_the_organizer_changes_the_event() {
    let desk = Desk::new();
    let titled = |title: &str| REVIEW.replace("Glaze review", title);
    desk.receive("REQUEST", &invite(3, "20260301T070000Z", REVIEW));
    desk.receive("REQUEST", &invite(2, "20260302T070000Z", &titled("Older")));
    desk.receive("REQUEST", &invite(3, "20260301T070000Z", &titled("Same")));
    desk.deliver(
        "mallory@elsewhere.example",
        "REQUEST",
        &invite(9, "20260303T070000Z", &titled("Forged")),
        Verdict::Clean,
    );
    desk.deliver(
        "mallory@elsewhere.example",
        "CANCEL",
        &invite(9, "20260303T070000Z", REVIEW),
        Verdict::Clean,
    );
    let before = desk.one();
    desk.receive("REQUEST", &invite(3, "20260302T070000Z", &titled("Newer")));
    let after = desk.one();
    assert_eq!(
        (
            before.details.title.as_str(),
            before.details.status,
            after.details.title.as_str(),
            after.id
        ),
        ("Glaze review", EventStatus::Confirmed, "Newer", before.id)
    );
}

#[test]
fn an_answer_and_a_group_outlive_an_update_that_does_not_move_the_event() {
    let desk = Desk::new();
    desk.receive("REQUEST", &invite(3, "20260301T070000Z", REVIEW));
    let event = desk.one();
    desk.answer(&event, Reply::Accepted);
    let patch = EventPatch {
        group: Some(id("work")),
        ..EventPatch::default()
    };
    block_on(desk.fakes.calendar.update(&desk.account, &event.id, patch)).unwrap();
    desk.receive("REQUEST", &invite(3, "20260302T070000Z", REVIEW));
    let same = desk.one();
    desk.receive("REQUEST", &invite(4, "20260303T070000Z", REVIEW));
    let moved = desk.one();
    assert_eq!(
        [&same, &moved].map(|event| (response_of(event, GUEST), event.details.group.to_string())),
        [
            (AttendeeResponse::Accepted, "work".to_owned()),
            (AttendeeResponse::NeedsAction, "work".to_owned()),
        ]
    );
}

#[test]
fn a_cancelled_event_stays_and_says_so() {
    let desk = Desk::new();
    desk.receive("REQUEST", &invite(0, "20260301T070000Z", REVIEW));
    desk.receive("CANCEL", &invite(1, "20260302T070000Z", REVIEW));
    desk.receive("REQUEST", &invite(0, "20260301T080000Z", REVIEW));
    let cancelled = desk.one().details.status;
    desk.receive("REQUEST", &invite(2, "20260303T070000Z", REVIEW));
    assert_eq!(
        (cancelled, desk.one().details.status),
        (EventStatus::Cancelled, EventStatus::Confirmed)
    );
}

#[test]
fn one_occurrence_is_cancelled_alone() {
    let desk = Desk::new();
    desk.receive("REQUEST", &invite(0, "20260301T070000Z", WEEKLY));
    let gone = "RECURRENCE-ID;TZID=Europe/Berlin:20260312T160000\r\n\
                DTSTART;TZID=Europe/Berlin:20260312T160000";
    let never = "RECURRENCE-ID;TZID=Europe/Berlin:20260313T160000\r\n\
                 DTSTART;TZID=Europe/Berlin:20260313T160000";
    desk.receive("CANCEL", &invite(1, "20260302T070000Z", never));
    desk.receive("CANCEL", &invite(1, "20260302T080000Z", gone));
    let found: Vec<_> = desk
        .events()
        .iter()
        .map(|event| {
            (
                event.details.status,
                original(event).map(|time| expand::instant(time).unwrap()),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (EventStatus::Confirmed, None),
            (EventStatus::Cancelled, Some(at("2026-03-12T15:00:00Z"))),
        ]
    );
}

#[test]
fn a_series_arrives_with_its_moved_occurrence_and_a_later_one_replaces_both() {
    let desk = Desk::new();
    let both = invite(0, "20260301T070000Z", WEEKLY) + &invite(0, "20260301T070000Z", MOVED);
    desk.receive("REQUEST", &both);
    let events = desk.events();
    let series = events.iter().find(|event| is_master(event)).unwrap();
    let moved = events.iter().find(|event| !is_master(event)).unwrap();
    assert_eq!(
        (
            events.len(),
            moved.details.title.as_str(),
            moved.details.series.as_ref().map(|series| &series.series)
        ),
        (2, "Glaze review, later", Some(&series.id))
    );
    desk.receive("REQUEST", &invite(1, "20260302T070000Z", WEEKLY));
    assert_eq!(desk.one().id, series.id);
}

#[test]
fn an_occurrence_invited_alone_joins_its_series_when_that_arrives() {
    let desk = Desk::new();
    desk.receive("REQUEST", &invite(0, "20260301T070000Z", MOVED));
    let lone = desk.one();
    assert_eq!(lone.details.series, None);
    let both = invite(0, "20260302T070000Z", WEEKLY) + &invite(0, "20260302T070000Z", MOVED);
    desk.receive("REQUEST", &both);
    let events = desk.events();
    let series = events.iter().find(|event| is_master(event)).unwrap();
    let joined = events.iter().find(|event| event.id == lone.id).unwrap();
    assert_eq!(
        (
            events.len(),
            joined.details.series.as_ref().map(|series| &series.series),
            joined.scheduling.occurrence.as_ref(),
        ),
        (2, Some(&series.id), None)
    );
}

#[test]
fn a_guest_answers_for_themself_alone() {
    let desk = Desk::new();
    let event = desk.hosted(&[]);
    let forged = answered("bo@kilnhouse.example", "20260302T090000Z", "DECLINED", "");
    desk.receive("REPLY", &forged);
    let stranger = answered(
        "tomas@elsewhere.example",
        "20260302T090000Z",
        "ACCEPTED",
        "",
    );
    desk.deliver(
        "tomas@elsewhere.example",
        "REPLY",
        &stranger,
        Verdict::Clean,
    );
    let untouched = desk.one();
    desk.receive(
        "REPLY",
        &answered(ORGANIZER, "20260302T100000Z", "ACCEPTED", ""),
    );
    desk.receive(
        "REPLY",
        &answered(ORGANIZER, "20260302T090000Z", "DECLINED", ""),
    );
    let answered = desk.one();
    assert_eq!(untouched, event);
    assert_eq!(
        (
            response_of(&answered, ORGANIZER),
            answered.attendees[0].response_at,
            response_of(&answered, "bo@kilnhouse.example"),
        ),
        (
            AttendeeResponse::Accepted,
            Some(at("2026-03-02T10:00:00Z")),
            AttendeeResponse::NeedsAction,
        )
    );
}

#[test]
fn a_guest_answers_one_occurrence_of_a_series() {
    let desk = Desk::new();
    let series = desk.hosted(&["RRULE:FREQ=WEEKLY"]);
    let occurrence = "RECURRENCE-ID:20260312T150000Z\r\n";
    desk.receive(
        "REPLY",
        &answered(ORGANIZER, "20260302T100000Z", "DECLINED", occurrence),
    );
    let found: Vec<_> = desk
        .events()
        .iter()
        .map(|event| (event.id == series.id, response_of(event, ORGANIZER)))
        .collect();
    assert_eq!(
        found,
        [
            (true, AttendeeResponse::NeedsAction),
            (false, AttendeeResponse::Declined)
        ]
    );
}

#[test]
fn no_email_changes_or_cancels_an_event_of_the_accounts_own() {
    let desk = Desk::new();
    let event = desk.hosted(&[]);
    let mine = invite(9, "20260303T070000Z", REVIEW)
        .replace(
            "glaze-review-3@lanternworks.net",
            "firing-7@quillfeather.org",
        )
        .replace(ORGANIZER, GUEST);
    for method in ["REQUEST", "CANCEL"] {
        desk.deliver(GUEST, method, &mine, Verdict::Clean);
        desk.receive(method, &mine);
    }
    assert_eq!(desk.one(), event);
}

#[test]
fn the_same_email_twice_does_not_bring_a_deleted_event_back() {
    let desk = Desk::new();
    let event = invite(0, "20260301T070000Z", REVIEW);
    desk.receive("REQUEST", &event);
    block_on(desk.fakes.calendar.delete(&desk.account, &desk.one().id)).unwrap();
    desk.arrived.set(0);
    desk.receive("REQUEST", &event);
    assert_eq!(desk.events(), []);
}

#[test]
fn a_late_word_about_one_occurrence_does_not_undo_a_newer_series() {
    let desk = Desk::new();
    desk.receive("REQUEST", &invite(2, "20260302T070000Z", WEEKLY));
    desk.receive("REQUEST", &invite(1, "20260301T070000Z", MOVED));
    let late = desk.events().len();
    desk.receive("REQUEST", &invite(1, "20260303T070000Z", MOVED));
    assert_eq!((late, desk.events().len()), (1, 2));
}
