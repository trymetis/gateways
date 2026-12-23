use futures_executor::block_on;
use metis_gateway_contract::calendar::{
    Attendee, Calendar, DateTimeAt, DateTimeValue, EventDetails, EventDraft, EventStatus,
    EventTime, Invitee, Scheduling,
};
use metis_gateway_contract::change::{Change, LocatedKind};
use serde_json::json;

use crate::fakes::{ACCOUNT_TOKEN, Fakes, call, gateway, id, json_request, signed_in_account};

fn lisbon(local: &str) -> EventTime {
    EventTime::At(
        DateTimeAt::new(
            DateTimeValue::Local(local.parse().unwrap()),
            Some(id("Europe/Lisbon")),
        )
        .unwrap(),
    )
}

fn weekly(fakes: &Fakes, account: &metis_gateway_contract::id::AccountId) -> String {
    let event = block_on(fakes.calendar.create(
        account,
        EventDraft {
            details: EventDetails {
                series: None,
                group: id("primary"),
                title: "Kiln firing".to_owned(),
                description: None,
                location: Some("Studio 2".to_owned()),
                start: lisbon("2026-03-04T09:30:00"),
                end: lisbon("2026-03-04T10:30:00"),
                status: EventStatus::Confirmed,
                recurrence: vec![id("RRULE:FREQ=WEEKLY")],
                conference: None,
            },
            attendees: vec![Attendee::from(Invitee {
                email: id("ana.rivas@quillfeather.org"),
                name: Some("Ana Rivas".to_owned()),
                optional: false,
            })],
            organizer: None,
            scheduling: Scheduling {
                uid: id("weekly-firing@quillfeather.org"),
                sequence: 0,
                stamped_at: None,
                occurrence: None,
            },
        },
    ))
    .unwrap();
    event.id.to_string()
}

fn setup() -> (std::sync::Arc<crate::gateway::Gateway>, Fakes, String) {
    let (gateway, fakes) = gateway();
    let (account, _) = signed_in_account(&fakes);
    let series = weekly(&fakes, &account);
    (gateway, fakes, series)
}

fn ids(answer: &crate::fakes::Answer) -> Vec<String> {
    answer.json()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

const RANGE: &str = "/v2/calendar/events?from=2026-03-01T00:00:00Z&to=2026-03-20T00:00:00Z";

#[test]
fn a_series_is_listed_occurrence_by_occurrence() {
    let (gateway, _, series) = setup();
    let answer = call(
        &gateway,
        json_request("GET", RANGE, Some(ACCOUNT_TOKEN), None),
    );
    let first = answer.json()["items"][0].clone();
    assert_eq!(
        (
            ids(&answer),
            first["series"].clone(),
            first["recurring"].clone()
        ),
        (
            vec![
                format!("{series}~20260304T093000Z"),
                format!("{series}~20260311T093000Z"),
                format!("{series}~20260318T093000Z"),
            ],
            json!({"id": series, "originalStart": {"dateTime": "2026-03-04T09:30:00Z", "timeZone": "Europe/Lisbon"}}),
            json!(true),
        )
    );
}

#[test]
fn a_page_continues_from_its_cursor() {
    let (gateway, _, series) = setup();
    let first = call(
        &gateway,
        json_request(
            "GET",
            &format!("{RANGE}&limit=2"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    let next = first.json()["next"].as_str().unwrap().to_owned();
    let second = call(
        &gateway,
        json_request(
            "GET",
            &format!("{RANGE}&limit=2&cursor={next}"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(
        (
            ids(&first).len(),
            ids(&second),
            second.json()["next"].clone()
        ),
        (2, vec![format!("{series}~20260318T093000Z")], json!(null))
    );
}

#[test]
fn changing_one_occurrence_stores_an_override_that_replaces_it() {
    let (gateway, fakes, series) = setup();
    let occurrence = format!("{series}~20260311T093000Z");
    let changed = call(
        &gateway,
        json_request(
            "PATCH",
            &format!("/v2/calendar/events/{occurrence}"),
            Some(ACCOUNT_TOKEN),
            Some(&json!({"location": "Studio 5"})),
        ),
    )
    .json();
    let listed = call(
        &gateway,
        json_request("GET", RANGE, Some(ACCOUNT_TOKEN), None),
    );
    let override_id = changed["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (
            changed["location"].clone(),
            changed["series"]["id"].clone(),
            ids(&listed),
            fakes.calendar.all().len()
        ),
        (
            json!("Studio 5"),
            json!(series),
            vec![
                format!("{series}~20260304T093000Z"),
                override_id,
                format!("{series}~20260318T093000Z"),
            ],
            2,
        )
    );
}

#[test]
fn deleting_one_occurrence_excludes_it_from_the_series() {
    let (gateway, fakes, series) = setup();
    let answer = call(
        &gateway,
        json_request(
            "DELETE",
            &format!("/v2/calendar/events/{series}~20260311T093000Z"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    let listed = call(
        &gateway,
        json_request("GET", RANGE, Some(ACCOUNT_TOKEN), None),
    );
    let stored = fakes.calendar.all();
    assert_eq!(
        (
            answer.status.as_u16(),
            ids(&listed),
            stored
                .first()
                .unwrap()
                .details
                .recurrence
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        ),
        (
            204,
            vec![
                format!("{series}~20260304T093000Z"),
                format!("{series}~20260318T093000Z")
            ],
            vec![
                "RRULE:FREQ=WEEKLY".to_owned(),
                "EXDATE:20260311T093000Z".to_owned()
            ],
        )
    );
}

#[test]
fn answering_one_occurrence_leaves_the_series_unanswered() {
    let (gateway, fakes, series) = setup();
    let answer = call(
        &gateway,
        json_request(
            "POST",
            &format!("/v2/calendar/events/{series}~20260311T093000Z/respond"),
            Some(ACCOUNT_TOKEN),
            Some(&json!({"response": "accepted"})),
        ),
    );
    let responses: Vec<_> = fakes
        .calendar
        .all()
        .iter()
        .map(|event| {
            (
                event.details.series.is_some(),
                event.attendees.first().unwrap().response,
            )
        })
        .collect();
    assert_eq!(
        (answer.status.as_u16(), responses),
        (
            204,
            vec![
                (
                    false,
                    metis_gateway_contract::calendar::AttendeeResponse::NeedsAction
                ),
                (
                    true,
                    metis_gateway_contract::calendar::AttendeeResponse::Accepted
                ),
            ]
        )
    );
}

#[test]
fn an_id_off_the_series_is_not_found() {
    let (gateway, _, series) = setup();
    let answer = call(
        &gateway,
        json_request(
            "GET",
            &format!("/v2/calendar/events/{series}~20260312T093000Z"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(answer.status.as_u16(), 404);
}

#[test]
fn an_event_with_an_unreadable_rule_is_refused() {
    let (gateway, _, _) = setup();
    let event = json!({
        "title": "Glaze day",
        "start": {"date": "2026-03-05"},
        "end": {"date": "2026-03-06"},
        "recurrence": ["RRULE:FREQ=SOMETIMES"],
    });
    let answer = call(
        &gateway,
        json_request(
            "POST",
            "/v2/calendar/events",
            Some(ACCOUNT_TOKEN),
            Some(&event),
        ),
    );
    assert_eq!(answer.status.as_u16(), 400);
}

#[test]
fn a_local_time_without_a_zone_is_refused() {
    let (gateway, _, _) = setup();
    let event = json!({
        "title": "Glaze day",
        "start": {"dateTime": "2026-03-05T10:00:00"},
        "end": {"dateTime": "2026-03-05T11:00:00", "timeZone": "Europe/Lisbon"},
    });
    let answer = call(
        &gateway,
        json_request(
            "POST",
            "/v2/calendar/events",
            Some(ACCOUNT_TOKEN),
            Some(&event),
        ),
    );
    assert_eq!(answer.status.as_u16(), 400);
}

#[test]
fn a_search_needs_a_range() {
    let (gateway, _, _) = setup();
    let answer = call(
        &gateway,
        json_request(
            "POST",
            "/v2/calendar/search",
            Some(ACCOUNT_TOKEN),
            Some(&json!({"query": "kiln", "timeZone": "Europe/Lisbon"})),
        ),
    );
    assert_eq!(answer.status.as_u16(), 400);
}

fn answer(
    gateway: &std::sync::Arc<crate::gateway::Gateway>,
    method: &str,
    uri: &str,
    body: Option<&serde_json::Value>,
) -> crate::fakes::Answer {
    call(
        gateway,
        json_request(method, uri, Some(ACCOUNT_TOKEN), body),
    )
}

fn listed(gateway: &std::sync::Arc<crate::gateway::Gateway>) -> Vec<String> {
    ids(&answer(gateway, "GET", RANGE, None))
}

#[test]
fn deleting_a_changed_occurrence_by_its_own_id_leaves_neither_it_nor_the_original() {
    let (gateway, _, series) = setup();
    let changed = answer(
        &gateway,
        "PATCH",
        &format!("/v2/calendar/events/{series}~20260311T093000Z"),
        Some(&json!({"title": "Glaze firing"})),
    )
    .json();
    let path = format!("/v2/calendar/events/{}", changed["id"].as_str().unwrap());
    answer(&gateway, "DELETE", &path, None);
    assert_eq!(
        listed(&gateway),
        [
            format!("{series}~20260304T093000Z"),
            format!("{series}~20260318T093000Z"),
        ]
    );
}

#[test]
fn a_changed_occurrence_keeps_the_answers_to_its_series() {
    let (gateway, _, series) = setup();
    answer(
        &gateway,
        "POST",
        &format!("/v2/calendar/events/{series}/respond"),
        Some(&json!({"response": "accepted"})),
    );
    let changed = answer(
        &gateway,
        "PATCH",
        &format!("/v2/calendar/events/{series}~20260311T093000Z"),
        Some(&json!({"title": "Glaze firing"})),
    );
    assert_eq!(
        changed.json()["attendees"][0]["response"],
        json!("accepted")
    );
}

#[test]
fn a_refused_change_to_an_occurrence_stores_nothing() {
    let (gateway, fakes, series) = setup();
    let occurrence = format!("/v2/calendar/events/{series}~20260311T093000Z");
    let refused = [
        json!({"recurrence": ["RRULE:FREQ=NONSENSE"]}),
        json!({"end": {"dateTime": "2026-03-11T08:00:00Z"}}),
    ]
    .map(|patch| {
        answer(&gateway, "PATCH", &occurrence, Some(&patch))
            .status
            .as_u16()
    });
    let nobody = json!({"attendees": [{"email": "odile@lanternworks.net"}]});
    answer(
        &gateway,
        "PATCH",
        &format!("/v2/calendar/events/{series}"),
        Some(&nobody),
    );
    let uninvited = answer(
        &gateway,
        "POST",
        &format!("{occurrence}/respond"),
        Some(&json!({"response": "accepted"})),
    );
    assert_eq!(
        (
            refused,
            uninvited.status.as_u16(),
            fakes.calendar.all().len()
        ),
        ([400, 400], 409, 1)
    );
}

#[test]
fn a_search_hides_an_occurrence_changed_so_that_it_no_longer_matches() {
    let (gateway, fakes, series) = setup();
    let changed = answer(
        &gateway,
        "PATCH",
        &format!("/v2/calendar/events/{series}~20260311T093000Z"),
        Some(&json!({"title": "Glaze firing"})),
    )
    .json();
    fakes.calendar.unmatch(&id(changed["id"].as_str().unwrap()));
    let found = answer(
        &gateway,
        "POST",
        "/v2/calendar/search",
        Some(&json!({
            "query": "title:kiln",
            "timeZone": "Europe/Lisbon",
            "from": "2026-03-01T00:00:00Z",
            "to": "2026-03-20T00:00:00Z",
        })),
    );
    assert_eq!(
        ids(&found),
        [
            format!("{series}~20260304T093000Z"),
            format!("{series}~20260318T093000Z"),
        ]
    );
}

#[test]
fn an_event_that_ends_before_it_starts_or_mixes_days_and_times_is_refused() {
    let (gateway, _, series) = setup();
    let day = json!({"date": "2026-03-05"});
    let ten = json!({"dateTime": "2026-03-05T10:00:00Z"});
    let nine = json!({"dateTime": "2026-03-05T09:00:00Z"});
    let created = [(&ten, &nine), (&day, &ten), (&ten, &day), (&ten, &ten)].map(|(start, end)| {
        let event = json!({"title": "Kiln repair", "start": start, "end": end});
        answer(&gateway, "POST", "/v2/calendar/events", Some(&event))
            .status
            .as_u16()
    });
    let patched = answer(
        &gateway,
        "PATCH",
        &format!("/v2/calendar/events/{series}"),
        Some(&json!({"start": day})),
    );
    assert_eq!(
        (created, patched.status.as_u16()),
        ([400, 400, 400, 201], 400)
    );
}

fn group(gateway: &std::sync::Arc<crate::gateway::Gateway>, name: &str) -> String {
    let body = json!({ "name": name });
    let created = answer(gateway, "POST", "/v2/calendar/groups", Some(&body)).json();
    created["slug"].as_str().unwrap().to_owned()
}

#[test]
fn a_group_keeps_its_slug_when_its_name_changes() {
    let (gateway, _, _) = setup();
    let family = group(&gateway, "Family");
    let path = format!("/v2/calendar/groups/{family}");
    let change = json!({"name": "Relatives", "color": "#3F8f6B"});
    let changed = answer(&gateway, "PATCH", &path, Some(&change)).json();
    let relatives =
        json!({"slug": "family", "name": "Relatives", "color": "#3f8f6b", "link": null});
    let primary = json!({"slug": "primary", "name": "Primary", "color": null, "link": null});
    let listed = answer(&gateway, "GET", "/v2/calendar/groups", None).json();
    assert_eq!(
        (changed, listed),
        (
            relatives.clone(),
            json!({"items": [primary, relatives], "next": null})
        )
    );
}

#[test]
fn a_refused_group_says_why() {
    let (gateway, _, _) = setup();
    let created = [
        ("Family", json!(null)),
        ("FAMILY", json!(null)),
        ("Primary", json!(null)),
        ("!!!", json!(null)),
        (" ", json!(null)),
        ("Work", json!("green")),
        ("Work", json!("#3f8")),
    ]
    .map(|(name, color)| {
        let body = json!({ "name": name, "color": color });
        answer(&gateway, "POST", "/v2/calendar/groups", Some(&body))
            .status
            .as_u16()
    });
    let deleted = ["primary", "work"].map(|slug| {
        let path = format!("/v2/calendar/groups/{slug}");
        answer(&gateway, "DELETE", &path, None).status.as_u16()
    });
    assert_eq!(
        (created, deleted),
        ([201, 409, 409, 400, 400, 400, 400], [409, 404])
    );
}

#[test]
fn an_event_is_in_primary_unless_it_names_a_group() {
    let (gateway, _, _) = setup();
    let work = group(&gateway, "Work");
    let groups = [json!(null), json!(work)].map(|group| {
        let event = json!({
            "title": "Kiln repair",
            "start": {"date": "2026-03-05"},
            "end": {"date": "2026-03-06"},
            "group": group,
        });
        let created = answer(&gateway, "POST", "/v2/calendar/events", Some(&event));
        created.json()["group"].clone()
    });
    assert_eq!(groups, ["primary", "work"]);
}

#[test]
fn every_occurrence_moves_with_its_series_and_none_alone() {
    let (gateway, fakes, series) = setup();
    let to_work = json!({"group": group(&gateway, "Work")});
    let alone = format!("/v2/calendar/events/{series}~20260311T093000Z");
    let refused = answer(&gateway, "PATCH", &alone, Some(&to_work));
    let stored = fakes.calendar.all().len();
    let path = format!("/v2/calendar/events/{series}");
    answer(&gateway, "PATCH", &path, Some(&to_work));
    let listed = answer(&gateway, "GET", RANGE, None).json();
    let groups: Vec<_> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["group"].as_str().unwrap())
        .collect();
    assert_eq!(
        (refused.status.as_u16(), stored, groups),
        (400, 1, vec!["work"; 3])
    );
}

#[test]
fn a_listing_and_a_search_cover_only_the_groups_asked_for() {
    let (gateway, _, _) = setup();
    for name in ["Work", "Family"] {
        let event = json!({
            "title": name,
            "start": {"date": "2026-03-05"},
            "end": {"date": "2026-03-06"},
            "group": group(&gateway, name),
        });
        answer(&gateway, "POST", "/v2/calendar/events", Some(&event));
    }
    let titles = |answer: crate::fakes::Answer| {
        let mut titles: Vec<_> = answer.json()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["title"].as_str().unwrap().to_owned())
            .collect();
        titles.sort();
        titles.dedup();
        titles
    };
    let list = |groups: &str| {
        let path = format!("{RANGE}{groups}");
        titles(answer(&gateway, "GET", &path, None))
    };
    let search = json!({
        "query": "kiln",
        "timeZone": "Europe/Lisbon",
        "from": "2026-03-01T00:00:00Z",
        "to": "2026-03-20T00:00:00Z",
        "group": ["primary", "family"],
    });
    let search = answer(&gateway, "POST", "/v2/calendar/search", Some(&search));
    assert_eq!(
        [
            list(""),
            list("&group=primary"),
            list("&group=work&group=family"),
            list("&group=studio"),
            titles(search),
        ],
        [
            vec!["Family", "Kiln firing", "Work"],
            vec!["Kiln firing"],
            vec!["Family", "Work"],
            vec![],
            vec!["Family", "Kiln firing"],
        ]
    );
}

#[test]
fn deleting_a_group_records_its_events_back_in_primary() {
    let (gateway, fakes, series) = setup();
    let work = group(&gateway, "Work");
    let path = format!("/v2/calendar/events/{series}");
    answer(&gateway, "PATCH", &path, Some(&json!({ "group": work })));
    answer(&gateway, "DELETE", "/v2/calendar/groups/work", None);
    let kinds: Vec<_> = fakes
        .changes
        .all()
        .into_iter()
        .map(|change| match change {
            Change::Calendar(change) => (change.id.to_string(), change.kind),
            other => panic!("{other:?}"),
        })
        .collect();
    let moved = |location: &str, previous: &str| {
        let (location, previous) = (id(location), id(previous));
        (series.clone(), LocatedKind::Updated { location, previous })
    };
    assert_eq!(
        (
            kinds,
            answer(&gateway, "GET", &path, None).json()["group"].clone()
        ),
        (
            vec![moved("work", "primary"), moved("primary", "work")],
            json!("primary")
        )
    );
}
