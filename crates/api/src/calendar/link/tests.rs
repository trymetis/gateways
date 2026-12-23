use axum::http::StatusCode;
use futures_executor::block_on;
use serde_json::{Value, json};

use crate::calendar::ics;
use crate::fakes::{ACCOUNT_TOKEN, Answer, Fakes, call, gateway, json_request, signed_in_account};
use crate::gateway::Gateway;

use super::*;

const WHOLE: &str = "/v2/calendar/link";
const WORK: &str = "/v2/calendar/groups/work/link";

struct Desk {
    gateway: Arc<Gateway>,
    fakes: Fakes,
    account: AccountId,
}

impl Desk {
    fn new() -> Self {
        let (gateway, fakes) = gateway();
        let (account, _) = signed_in_account(&fakes);
        let desk = Self {
            gateway,
            fakes,
            account,
        };
        let made = desk.call(
            "POST",
            "/v2/calendar/groups",
            Some(&json!({ "name": "Work" })),
        );
        assert_eq!(made.status, StatusCode::CREATED);
        desk
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Answer {
        call(
            &self.gateway,
            json_request(method, path, Some(ACCOUNT_TOKEN), body),
        )
    }

    fn link(&self, method: &str, path: &str) -> (StatusCode, Option<String>) {
        let answer = self.call(method, path, None);
        let link = (!answer.body.is_empty())
            .then(|| answer.json()["link"].as_str().map(str::to_owned))
            .flatten();
        (answer.status, link)
    }

    fn create(&self, path: &str) -> String {
        let (status, link) = self.link("POST", path);
        assert_eq!(status, StatusCode::CREATED);
        link.unwrap()
    }

    fn open(&self, link: &str) -> Answer {
        let path = link.strip_prefix("https://gw.quillfeather.org").unwrap();
        call(&self.gateway, json_request("GET", path, None, None))
    }

    fn event(&self, title: &str, extra: &Value) -> String {
        let mut body = json!({
            "title": title,
            "start": { "dateTime": "2019-03-04T09:30:00", "timeZone": "Europe/Lisbon" },
            "end": { "dateTime": "2019-03-04T10:30:00", "timeZone": "Europe/Lisbon" },
        });
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        let answer = self.call("POST", "/v2/calendar/events", Some(&body));
        assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.text());
        answer.json()["id"].as_str().unwrap().to_owned()
    }
}

#[test]
fn a_link_is_made_once_reset_and_deleted() {
    let desk = Desk::new();
    for path in [WHOLE, WORK, "/v2/calendar/groups/primary/link"] {
        assert_eq!(desk.link("GET", path), (StatusCode::OK, None));
        for method in ["PUT", "DELETE"] {
            assert_eq!(desk.link(method, path).0, StatusCode::NOT_FOUND);
        }
        let first = desk.create(path);
        assert_eq!(desk.link("POST", path).0, StatusCode::CONFLICT);
        assert_eq!(
            desk.link("GET", path),
            (StatusCode::OK, Some(first.clone()))
        );
        let (status, second) = desk.link("PUT", path);
        let second = second.unwrap();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            (desk.open(&first).status, desk.open(&second).status),
            (StatusCode::NOT_FOUND, StatusCode::OK)
        );
        assert_eq!(desk.link("DELETE", path).0, StatusCode::NO_CONTENT);
        assert_eq!(desk.open(&second).status, StatusCode::NOT_FOUND);
        assert_eq!(desk.link("GET", path), (StatusCode::OK, None));
    }
}

#[test]
fn a_group_that_does_not_exist_has_no_link_to_ask_for() {
    let desk = Desk::new();
    for method in ["GET", "POST"] {
        let path = "/v2/calendar/groups/choir/link";
        assert_eq!(desk.link(method, path).0, StatusCode::NOT_FOUND);
    }
}

#[test]
fn a_link_is_shown_with_its_own_group() {
    let desk = Desk::new();
    let whole = desk.create(WHOLE);
    let work = desk.create(WORK);
    let listed = desk.call("GET", "/v2/calendar/groups", None).json();
    let links: Vec<Value> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| json!([group["slug"], group["link"]]))
        .collect();
    assert_ne!(whole, work);
    assert_eq!(links, [json!(["primary", null]), json!(["work", work])]);
}

#[test]
fn a_link_reads_the_whole_calendar_or_one_group_without_a_token() {
    let desk = Desk::new();
    desk.event(
        "Kiln firing",
        &json!({ "recurrence": ["RRULE:FREQ=WEEKLY"] }),
    );
    desk.event("Glaze order", &json!({ "group": "work" }));
    let titles = |link: &str| {
        let answer = desk.open(link);
        assert_eq!(
            answer.header("content-type").as_deref(),
            Some("text/calendar; charset=utf-8")
        );
        let text = answer.text();
        let mut titles: Vec<String> = text
            .lines()
            .filter_map(|line| {
                line.strip_prefix("SUMMARY:")
                    .or_else(|| line.strip_prefix("X-WR-CALNAME:"))
            })
            .map(str::to_owned)
            .collect();
        titles.sort();
        titles
    };
    assert_eq!(
        titles(&desk.create(WHOLE)),
        ["Ana Rivas", "Glaze order", "Kiln firing"]
    );
    assert_eq!(
        titles(&desk.create(WORK)),
        ["Ana Rivas (Work)", "Glaze order"]
    );
    assert_eq!(
        titles(&desk.create("/v2/calendar/groups/primary/link")),
        ["Ana Rivas (Primary)", "Kiln firing"]
    );
}

#[test]
fn a_linked_calendar_shows_guests_and_is_no_invitation() {
    let desk = Desk::new();
    let series = desk.event(
        "Kiln firing",
        &json!({
            "recurrence": ["RRULE:FREQ=WEEKLY;COUNT=4"],
            "attendees": [{ "email": "odile@lanternworks.net", "name": "Odile Marchetti" }],
        }),
    );
    let moved = desk.call(
        "PATCH",
        &format!("/v2/calendar/events/{series}~20190311T093000Z"),
        Some(&json!({ "title": "Kiln repair" })),
    );
    assert_eq!(moved.status, StatusCode::OK);
    let text = desk
        .open(&desk.create(WHOLE))
        .text()
        .replace("\r\n ", "")
        .replace("\r\n", "\n");
    for line in [
        "ORGANIZER;CN=Ana Rivas:mailto:ana.rivas@quillfeather.org",
        "ATTENDEE;CN=Odile Marchetti;CUTYPE=INDIVIDUAL;PARTSTAT=NEEDS-ACTION;\
         ROLE=REQ-PARTICIPANT:mailto:odile@lanternworks.net",
        "RRULE:FREQ=WEEKLY;COUNT=4",
        "RECURRENCE-ID;TZID=Europe/Lisbon:20190311T093000",
        "SUMMARY:Kiln repair",
    ] {
        assert!(
            text.contains(&format!("\n{line}\n")),
            "{line} is not in\n{text}"
        );
    }
    assert!(!text.contains("METHOD") && !text.contains("RSVP"));
    assert_eq!(ics::read(text.as_bytes()), None);
}

#[test]
fn a_link_stops_with_its_account_and_a_wrong_one_never_works() {
    let desk = Desk::new();
    let link = desk.create(WHOLE);
    for wrong in [
        link.replace("mgl_", "mgl_x"),
        link.trim_end_matches(".ics").to_owned(),
        "https://gw.quillfeather.org/calendar/.ics".to_owned(),
        "https://gw.quillfeather.org/calendar/%27%20OR%201.ics".to_owned(),
    ] {
        assert_eq!(desk.open(&wrong).status, StatusCode::NOT_FOUND, "{wrong}");
    }
    desk.fakes.accounts.mark_deleted(&desk.account);
    assert_eq!(desk.open(&link).status, StatusCode::NOT_FOUND);
}

#[test]
fn a_link_needs_the_accounts_token_to_be_managed() {
    let desk = Desk::new();
    for method in ["GET", "POST", "PUT", "DELETE"] {
        for path in [WHOLE, WORK] {
            let answer = call(&desk.gateway, json_request(method, path, None, None));
            assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{method} {path}");
        }
    }
    let links = block_on(desk.fakes.calendar.links(&desk.account)).unwrap();
    assert_eq!(links, []);
}
