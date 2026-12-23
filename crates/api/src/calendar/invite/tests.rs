use axum::http::StatusCode;
use futures_executor::block_on;
use metis_gateway_contract::calendar::{Calendar, Reply};
use metis_gateway_contract::mail::{ParsedMail, parse_mail};
use serde_json::{Value, json};

use super::*;
use crate::fakes::{
    ACCOUNT_TOKEN, Answer, Fakes, at, call, gateway, id, json_request, signed_in_account,
};

struct Desk {
    gateway: Arc<Gateway>,
    fakes: Fakes,
    account: AccountId,
}

#[derive(Debug, PartialEq, Eq)]
struct Post {
    subject: String,
    to: Vec<String>,
    file: String,
}

impl Post {
    fn holds(&self, lines: &[&str]) {
        for line in lines {
            assert!(
                self.file.contains(&format!("\n{line}\n")),
                "{line} is not in\n{}",
                self.file
            );
        }
    }
}

fn post(mail: &ParsedMail) -> Post {
    let file = mail.attachments.first().unwrap();
    let text = String::from_utf8(file.bytes.to_vec()).unwrap();
    Post {
        subject: mail.head.subject.as_str().to_owned(),
        to: mail
            .head
            .to
            .iter()
            .map(|mailbox| mailbox.address.to_string())
            .collect(),
        file: text.replace("\r\n ", "").replace("\r\n", "\n"),
    }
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

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Answer {
        let path = format!("/v2/calendar/events{path}");
        call(
            &self.gateway,
            json_request(method, &path, Some(ACCOUNT_TOKEN), body),
        )
    }

    fn create(&self, extra: &Value) -> String {
        let mut body = json!({
            "title": "Kiln firing",
            "start": { "dateTime": "2026-03-04T09:30:00", "timeZone": "Europe/Lisbon" },
            "end": { "dateTime": "2026-03-04T10:30:00", "timeZone": "Europe/Lisbon" },
            "attendees": [
                { "email": "odile@lanternworks.net", "name": "Odile Marchetti" },
                { "email": "bo@kilnhouse.example", "optional": true },
            ],
        });
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        let answer = self.call("POST", "", Some(&body));
        assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.text());
        answer.json()["id"].as_str().unwrap().to_owned()
    }

    fn change(&self, event: &str, body: &Value) {
        let answer = self.call("PATCH", &format!("/{event}"), Some(body));
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.text());
    }

    fn delete(&self, event: &str) {
        let answer = self.call("DELETE", &format!("/{event}"), None);
        assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.text());
    }

    fn respond(&self, event: &str, response: &str) {
        let body = json!({ "response": response });
        let answer = self.call("POST", &format!("/{event}/respond"), Some(&body));
        assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.text());
    }

    fn posts(&self, after: usize) -> Vec<Post> {
        self.fakes
            .mail
            .sent()
            .iter()
            .skip(after)
            .map(|raw| post(&parse_mail(raw).unwrap()))
            .collect()
    }

    fn stored(&self, event: &str) -> Event {
        block_on(self.fakes.calendar.get(&self.account, &id(event))).unwrap()
    }

    fn accept(&self, event: &str, guest: &str) {
        block_on(self.fakes.calendar.respond(
            &self.account,
            &id(event),
            &id(guest),
            Reply::Accepted,
            at("2026-03-02T10:00:00Z"),
        ))
        .unwrap();
    }

    fn invited(&self, recurrence: &[&str], response: AttendeeResponse) -> String {
        let person = |email: &str, name: &str| {
            Attendee::from(Invitee {
                email: id(email),
                name: Some(name.to_owned()),
                optional: false,
            })
        };
        let time = |value: &str| {
            crate::calendar::event_time(
                "start",
                serde_json::from_value(json!({ "dateTime": value, "timeZone": "Europe/Madrid" }))
                    .unwrap(),
            )
            .unwrap()
        };
        let draft = EventDraft {
            details: EventDetails {
                series: None,
                group: id("primary"),
                title: "Glaze review".to_owned(),
                description: None,
                location: None,
                start: time("2026-03-05T16:00:00"),
                end: time("2026-03-05T17:00:00"),
                status: EventStatus::Confirmed,
                recurrence: recurrence.iter().map(|line| id(line)).collect(),
                conference: None,
            },
            organizer: Some(Attendee {
                organizer: true,
                ..person("odile@lanternworks.net", "Odile Marchetti")
            }),
            attendees: vec![
                Attendee {
                    response,
                    ..person("ana.rivas+studio@quillfeather.org", "Ana Rivas")
                },
                person("bo@kilnhouse.example", "Bo Tanaka"),
            ],
            scheduling: Scheduling {
                uid: id("glaze-review-3@lanternworks.net"),
                sequence: 5,
                stamped_at: Some(at("2026-03-01T07:00:00Z")),
                occurrence: None,
            },
        };
        let event = block_on(self.fakes.calendar.create(&self.account, draft)).unwrap();
        event.id.to_string()
    }
}

#[test]
fn a_new_event_with_guests_is_mailed_to_them() {
    let desk = Desk::new();
    let event = desk.create(&json!({}));
    let posts = desk.posts(0);
    let raw = desk.fakes.mail.sent();
    let mail = parse_mail(&raw[0]).unwrap();
    let uid = desk.stored(&event).scheduling.uid;
    assert_eq!(
        (
            posts.len(),
            posts[0].subject.as_str(),
            posts[0].to.clone(),
            mail.attachments[0].sent_type(),
            mail.body.text.map(|text| text.replace("\r\n", "\n")),
        ),
        (
            1,
            "Invitation: Kiln firing",
            vec![
                "bo@kilnhouse.example".to_owned(),
                "odile@lanternworks.net".to_owned()
            ],
            "text/calendar; charset=utf-8; method=REQUEST".to_owned(),
            Some(
                "Kiln firing\n\
                 When: Wed 4 Mar 2026, 09:30 to 10:30 (Europe/Lisbon)\n\
                 Organizer: Ana Rivas <ana.rivas@quillfeather.org>\n\
                 Guests: Odile Marchetti <odile@lanternworks.net>, bo@kilnhouse.example"
                    .to_owned()
            ),
        )
    );
    posts[0].holds(&[
        "METHOD:REQUEST",
        &format!("UID:{uid}"),
        "SEQUENCE:0",
        "DTSTART;TZID=Europe/Lisbon:20260304T093000",
        "ORGANIZER;CN=Ana Rivas:mailto:ana.rivas@quillfeather.org",
        "ATTENDEE;CN=Odile Marchetti;CUTYPE=INDIVIDUAL;PARTSTAT=NEEDS-ACTION;\
         ROLE=REQ-PARTICIPANT;RSVP=TRUE:mailto:odile@lanternworks.net",
        "ATTENDEE;CUTYPE=INDIVIDUAL;PARTSTAT=NEEDS-ACTION;\
         ROLE=OPT-PARTICIPANT;RSVP=TRUE:mailto:bo@kilnhouse.example",
    ]);
}

#[test]
fn nothing_is_mailed_for_an_event_without_other_guests() {
    let desk = Desk::new();
    for guests in [
        json!([]),
        json!([{ "email": "Ana.Rivas+me@quillfeather.org" }]),
    ] {
        let event = desk.create(&json!({ "attendees": guests }));
        desk.change(&event, &json!({ "title": "Kiln check" }));
        desk.delete(&event);
    }
    assert_eq!(desk.posts(0), []);
}

#[test]
fn an_event_whose_invitation_is_refused_is_not_kept() {
    let desk = Desk::new();
    desk.fakes.mail.refuse_sending("the recipient is blocked");
    let body = json!({
        "title": "Kiln firing",
        "start": { "date": "2026-03-04" },
        "end": { "date": "2026-03-05" },
        "attendees": [{ "email": "odile@lanternworks.net" }],
    });
    let answer = desk.call("POST", "", Some(&body));
    assert_eq!(answer.status, StatusCode::BAD_GATEWAY);
    assert_eq!(desk.fakes.calendar.all(), []);
}

#[test]
fn no_one_is_invited_to_an_event_in_a_group_that_does_not_exist() {
    let desk = Desk::new();
    let event = desk.create(&json!({}));
    let mailed = desk.posts(0).len();
    let body = json!({ "title": "Kiln check", "group": "choir" });
    let answer = desk.call("PATCH", &format!("/{event}"), Some(&body));
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    assert_eq!(desk.posts(mailed), []);
}

#[test]
fn a_moved_event_asks_every_guest_again() {
    let desk = Desk::new();
    let event = desk.create(&json!({}));
    desk.accept(&event, "odile@lanternworks.net");
    desk.change(
        &event,
        &json!({
            "start": { "dateTime": "2026-03-04T14:00:00", "timeZone": "Europe/Lisbon" },
            "end": { "dateTime": "2026-03-04T15:00:00", "timeZone": "Europe/Lisbon" },
        }),
    );
    let posts = desk.posts(1);
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].subject, "Updated invitation: Kiln firing");
    posts[0].holds(&[
        "SEQUENCE:1",
        "DTSTART;TZID=Europe/Lisbon:20260304T140000",
        "ATTENDEE;CN=Odile Marchetti;CUTYPE=INDIVIDUAL;PARTSTAT=NEEDS-ACTION;\
         ROLE=REQ-PARTICIPANT;RSVP=TRUE:mailto:odile@lanternworks.net",
    ]);
    let guest = &desk.stored(&event).attendees[0];
    assert_eq!(
        (guest.response, guest.response_at),
        (
            AttendeeResponse::NeedsAction,
            Some(at("2026-03-04T12:00:00Z"))
        )
    );
}

#[test]
fn a_new_title_keeps_the_answers_and_a_new_group_is_no_ones_business() {
    let desk = Desk::new();
    let event = desk.create(&json!({}));
    desk.accept(&event, "odile@lanternworks.net");
    desk.change(&event, &json!({ "title": "Kiln check" }));
    desk.change(
        &event,
        &json!({ "group": "primary", "start": { "dateTime": "2026-03-04T09:30:00Z", "timeZone": "Europe/Lisbon" } }),
    );
    let posts = desk.posts(1);
    assert_eq!(posts.len(), 1);
    posts[0].holds(&["SUMMARY:Kiln check", "SEQUENCE:0"]);
    assert_eq!(
        desk.stored(&event).attendees[0].response,
        AttendeeResponse::Accepted
    );
}

#[test]
fn a_dropped_guest_is_told_and_a_new_one_is_invited() {
    let desk = Desk::new();
    let event = desk.create(&json!({}));
    desk.change(
        &event,
        &json!({ "attendees": [
            { "email": "odile@lanternworks.net", "name": "Odile Marchetti" },
            { "email": "tomas@lanternworks.net" },
        ] }),
    );
    let mut posts: Vec<_> = desk
        .posts(1)
        .into_iter()
        .map(|post| {
            let method = if post.file.contains("METHOD:CANCEL") {
                "CANCEL"
            } else {
                "REQUEST"
            };
            (post.to.join(" "), method, post.subject)
        })
        .collect();
    posts.sort();
    assert_eq!(
        posts,
        [
            (
                "bo@kilnhouse.example".to_owned(),
                "CANCEL",
                "Cancelled: Kiln firing".to_owned()
            ),
            (
                "odile@lanternworks.net".to_owned(),
                "REQUEST",
                "Updated invitation: Kiln firing".to_owned()
            ),
            (
                "tomas@lanternworks.net".to_owned(),
                "REQUEST",
                "Invitation: Kiln firing".to_owned()
            ),
        ]
    );
}

#[test]
fn a_deleted_or_cancelled_event_is_called_off_once() {
    let desk = Desk::new();
    let deleted = desk.create(&json!({}));
    desk.delete(&deleted);
    let cancelled = desk.create(&json!({}));
    desk.change(&cancelled, &json!({ "status": "cancelled" }));
    desk.delete(&cancelled);
    let posts = desk.posts(0);
    assert_eq!(posts.len(), 4);
    for index in [1, 3] {
        assert_eq!(posts[index].subject, "Cancelled: Kiln firing");
        posts[index].holds(&["METHOD:CANCEL", "STATUS:CANCELLED", "SEQUENCE:1"]);
    }
}

#[test]
fn one_occurrence_is_called_off_alone() {
    let desk = Desk::new();
    let series = desk.create(&json!({ "recurrence": ["RRULE:FREQ=WEEKLY"] }));
    desk.delete(&format!("{series}~20260311T093000Z"));
    let posts = desk.posts(1);
    assert_eq!(posts.len(), 1);
    posts[0].holds(&[
        "METHOD:CANCEL",
        "RECURRENCE-ID;TZID=Europe/Lisbon:20260311T093000",
    ]);
    assert!(!posts[0].file.contains("FREQ=WEEKLY"));
}

#[test]
fn a_guest_who_joins_a_series_also_joins_its_moved_occurrence() {
    let desk = Desk::new();
    let series = desk.create(&json!({ "recurrence": ["RRULE:FREQ=WEEKLY"] }));
    desk.change(
        &format!("{series}~20260311T093000Z"),
        &json!({
            "start": { "dateTime": "2026-03-11T12:00:00", "timeZone": "Europe/Lisbon" },
            "end": { "dateTime": "2026-03-11T13:00:00", "timeZone": "Europe/Lisbon" },
        }),
    );
    let moved = desk.posts(1);
    assert_eq!(moved.len(), 1);
    moved[0].holds(&[
        "RECURRENCE-ID;TZID=Europe/Lisbon:20260311T093000",
        "DTSTART;TZID=Europe/Lisbon:20260311T120000",
        "SEQUENCE:1",
    ]);
    desk.change(
        &series,
        &json!({ "attendees": [
            { "email": "odile@lanternworks.net", "name": "Odile Marchetti" },
            { "email": "tomas@lanternworks.net" },
        ] }),
    );
    let lists: Vec<Vec<String>> = desk
        .fakes
        .calendar
        .all()
        .iter()
        .map(|event| {
            event
                .attendees
                .iter()
                .map(|guest| guest.invitee.email.to_string())
                .collect()
        })
        .collect();
    let wanted = vec![
        "odile@lanternworks.net".to_owned(),
        "tomas@lanternworks.net".to_owned(),
    ];
    assert_eq!(lists, [wanted.clone(), wanted]);
    let joined = desk
        .posts(2)
        .into_iter()
        .find(|post| post.to == ["tomas@lanternworks.net"])
        .unwrap();
    joined.holds(&[
        "RRULE:FREQ=WEEKLY",
        "RECURRENCE-ID;TZID=Europe/Lisbon:20260311T093000",
    ]);
}

#[test]
fn an_answer_is_mailed_to_the_organizer_once() {
    let desk = Desk::new();
    let event = desk.invited(&[], AttendeeResponse::NeedsAction);
    desk.respond(&event, "tentative");
    desk.respond(&event, "tentative");
    let posts = desk.posts(0);
    assert_eq!(posts.len(), 1);
    assert_eq!(
        (posts[0].subject.as_str(), posts[0].to.clone()),
        (
            "Tentatively accepted: Glaze review",
            vec!["odile@lanternworks.net".to_owned()]
        )
    );
    posts[0].holds(&[
        "METHOD:REPLY",
        "UID:glaze-review-3@lanternworks.net",
        "SEQUENCE:5",
        "ATTENDEE;CN=Ana Rivas;CUTYPE=INDIVIDUAL;PARTSTAT=TENTATIVE;\
         ROLE=REQ-PARTICIPANT:mailto:ana.rivas+studio@quillfeather.org",
    ]);
    assert!(!posts[0].file.contains("bo@kilnhouse.example"));
    assert_eq!(
        desk.stored(&event).attendees[0].response,
        AttendeeResponse::Tentative
    );
}

#[test]
fn one_occurrence_is_answered_alone() {
    let desk = Desk::new();
    let series = desk.invited(&["RRULE:FREQ=WEEKLY"], AttendeeResponse::Accepted);
    desk.respond(&format!("{series}~20260312T150000Z"), "declined");
    let posts = desk.posts(0);
    assert_eq!(posts.len(), 1);
    posts[0].holds(&[
        "METHOD:REPLY",
        "RECURRENCE-ID;TZID=Europe/Madrid:20260312T160000",
    ]);
}

#[test]
fn deleting_an_invitation_declines_it_unless_that_is_known() {
    let desk = Desk::new();
    let accepted = desk.invited(&[], AttendeeResponse::Accepted);
    desk.change(&accepted, &json!({ "title": "Glaze review (bring notes)" }));
    assert_eq!(desk.posts(0), []);
    desk.delete(&accepted);
    let declined = desk.invited(&[], AttendeeResponse::Declined);
    desk.delete(&declined);
    let cancelled = desk.invited(&[], AttendeeResponse::Accepted);
    desk.change(&cancelled, &json!({ "status": "cancelled" }));
    desk.delete(&cancelled);
    let posts = desk.posts(0);
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].to, ["odile@lanternworks.net"]);
    assert!(posts[0].file.contains("PARTSTAT=DECLINED"));
}

#[test]
fn more_guests_than_one_email_takes_are_mailed_in_turns() {
    let desk = Desk::new();
    let guests: Vec<Value> = (0..120)
        .map(|number| json!({ "email": format!("guest{number:03}@lanternworks.net") }))
        .collect();
    desk.create(&json!({ "attendees": guests }));
    let sizes: Vec<usize> = desk.posts(0).iter().map(|post| post.to.len()).collect();
    assert_eq!(sizes, [50, 50, 20]);
}
