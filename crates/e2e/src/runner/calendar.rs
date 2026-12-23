use reqwest::StatusCode;
use serde_json::{Value, json};

use super::check::{Failure, Report, equal, eventually, holds};
use super::context::Context;
use super::setup::Account;
use super::view;

const TIME_ZONE: &str = "UTC";
const FROM: &str = "2031-03-01T00:00:00Z";
const TO: &str = "2031-03-31T00:00:00Z";

fn at(value: &str) -> Value {
    json!({ "dateTime": value, "timeZone": TIME_ZONE })
}

async fn events(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let run = &context.world.run;
    let title = format!("Kiln unloading {run}");
    let created: Value = ana
        .api
        .post(
            "/v2/calendar/events",
            &json!({
                "title": title,
                "start": at("2031-03-04T09:00:00"),
                "end": at("2031-03-04T10:30:00"),
                "location": "Studio B",
                "attendees": [{ "email": ana.email, "name": "Ana Rivas" }],
                "conference": { "url": "https://meet.kilnworks.test/unloading", "name": "Studio call" },
            }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let id = view::string(&created, "/id")?;
    let fetched: Value = ana
        .api
        .get(&format!("/v2/calendar/events/{id}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the stored meeting link",
        &view::string(&fetched, "/conference/url")?,
        &"https://meet.kilnworks.test/unloading".to_owned(),
    )?;
    let patched: Value = ana
        .api
        .patch(
            &format!("/v2/calendar/events/{id}"),
            &json!({ "location": "Studio C" }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the patched location",
        &view::string(&patched, "/location")?,
        &"Studio C".to_owned(),
    )?;
    ana.api
        .post(
            &format!("/v2/calendar/events/{id}/respond"),
            &json!({ "response": "accepted" }),
        )
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    let answered: Value = ana
        .api
        .get(&format!("/v2/calendar/events/{id}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the stored location",
        &view::string(&answered, "/location")?,
        &"Studio C".to_owned(),
    )?;
    holds(
        "the attendee's answer is stored",
        answered["attendees"].as_array().is_some_and(|list| {
            list.iter()
                .any(|attendee| attendee["response"] == "accepted")
        }),
    )?;
    let found: Value = ana
        .api
        .post(
            "/v2/calendar/search",
            &json!({ "query": format!("\"{title}\""), "timeZone": TIME_ZONE, "from": FROM, "to": TO }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the search finds the event",
        view::find(&view::items(&found)?, "id", &id).is_some(),
    )?;
    ana.api
        .delete(&format!("/v2/calendar/events/{id}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    ana.api
        .get(&format!("/v2/calendar/events/{id}"))
        .await?
        .expect(StatusCode::NOT_FOUND)
        .map(|_| ())
}

async fn recurring(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let title = format!("Glaze mixing {}", context.world.run);
    let created: Value = ana
        .api
        .post(
            "/v2/calendar/events",
            &json!({
                "title": title,
                "start": at("2031-03-10T14:00:00"),
                "end": at("2031-03-10T15:00:00"),
                "recurrence": ["RRULE:FREQ=DAILY;COUNT=3"],
            }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let id = view::string(&created, "/id")?;
    let listed: Value = ana
        .api
        .get(&format!(
            "/v2/calendar/events?from={FROM}&to={TO}&limit=100"
        ))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let occurrences: Vec<Value> = view::items(&listed)?
        .into_iter()
        .filter(|event| event["title"] == title)
        .collect();
    equal("the listed occurrences", &occurrences.len(), &3)?;
    holds(
        "every occurrence names its series",
        occurrences.iter().all(|event| event["series"]["id"] == id),
    )?;
    let changes: Value = ana
        .api
        .get(&format!("/v2/calendar/changes?since={}", context.started))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the change log records the new event",
        view::items(&changes)?
            .iter()
            .any(|item| item["id"] == id && item["kind"] == "created"),
    )
}

async fn listed(context: &Context, series: &str) -> Result<Vec<Value>, Failure> {
    let listed: Value = context.world.accounts[0]
        .api
        .get(&format!(
            "/v2/calendar/events?from={FROM}&to={TO}&limit=100"
        ))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    Ok(view::items(&listed)?
        .into_iter()
        .filter(|event| event["series"]["id"] == series)
        .collect())
}

fn starts(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| event["start"]["dateTime"].as_str())
        .filter_map(|start| start.get(..16))
        .map(str::to_owned)
        .collect()
}

async fn changed_occurrence(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let title = format!("Shelf washing {}", context.world.run);
    let created: Value = ana
        .api
        .post(
            "/v2/calendar/events",
            &json!({
                "title": title,
                "start": at("2031-03-17T14:00:00"),
                "end": at("2031-03-17T15:00:00"),
                "recurrence": ["RRULE:FREQ=DAILY;COUNT=3"],
                "attendees": [{ "email": ana.email, "name": "Ana Rivas" }],
            }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let series = view::string(&created, "/id")?;
    ana.api
        .post(
            &format!("/v2/calendar/events/{series}/respond"),
            &json!({ "response": "accepted" }),
        )
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    let occurrences = listed(context, &series).await?;
    let second = occurrences
        .get(1)
        .ok_or_else(|| Failure::new("the series lists no second occurrence"))?;
    let path = format!("/v2/calendar/events/{}", view::string(second, "/id")?);
    ana.api
        .patch(&path, &json!({ "end": at("2031-03-18T09:00:00") }))
        .await?
        .expect(StatusCode::BAD_REQUEST)?;
    let changed: Value = ana
        .api
        .patch(
            &path,
            &json!({
                "title": format!("Tile sorting {}", context.world.run),
                "start": at("2031-03-18T16:00:00"),
                "end": at("2031-03-18T17:00:00"),
            }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the answer kept by the changed occurrence",
        &changed["attendees"][0]["response"],
        &json!("accepted"),
    )?;
    equal(
        "the occurrences after one moved",
        &starts(&listed(context, &series).await?),
        &["2031-03-17T14:00", "2031-03-18T16:00", "2031-03-19T14:00"]
            .map(str::to_owned)
            .to_vec(),
    )?;
    let found: Value = ana
        .api
        .post(
            "/v2/calendar/search",
            &json!({ "query": format!("\"{title}\""), "timeZone": TIME_ZONE, "from": FROM, "to": TO }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the occurrences found by the series' title",
        &starts(&view::items(&found)?),
        &["2031-03-17T14:00", "2031-03-19T14:00"]
            .map(str::to_owned)
            .to_vec(),
    )?;
    ana.api
        .delete(&format!(
            "/v2/calendar/events/{}",
            view::string(&changed, "/id")?
        ))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    equal(
        "the occurrences after the changed one is deleted",
        &starts(&listed(context, &series).await?),
        &["2031-03-17T14:00", "2031-03-19T14:00"]
            .map(str::to_owned)
            .to_vec(),
    )
}

async fn groups(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let run = &context.world.run;
    let route = "/v2/calendar/groups";
    let work: Value = ana
        .api
        .post(route, &json!({ "name": "Work" }))
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    equal("the slug made from a name", &work["slug"], &json!("work"))?;
    let path = format!("{route}/work");
    ana.api
        .post(route, &json!({ "name": "WORK" }))
        .await?
        .expect(StatusCode::CONFLICT)?;
    ana.api
        .patch(&path, &json!({ "name": "Studio", "color": "#3f8f6b" }))
        .await?
        .expect(StatusCode::OK)?;
    let found: Value = ana.api.get(route).await?.expect(StatusCode::OK)?.json()?;
    equal(
        "the calendar's groups",
        &view::items(&found)?,
        &vec![
            json!({ "slug": "primary", "name": "Primary", "color": null, "link": null }),
            json!({ "slug": "work", "name": "Studio", "color": "#3f8f6b", "link": null }),
        ],
    )?;
    let mut events = Vec::new();
    for (title, group) in [("Glaze test", json!("work")), ("Kiln rent", Value::Null)] {
        let created: Value = ana
            .api
            .post(
                "/v2/calendar/events",
                &json!({
                    "title": format!("{title} {run}"),
                    "start": at("2031-03-24T09:00:00"),
                    "end": at("2031-03-24T10:00:00"),
                    "recurrence": ["RRULE:FREQ=DAILY;COUNT=2"],
                    "group": group,
                }),
            )
            .await?
            .expect(StatusCode::CREATED)?
            .json()?;
        events.push(view::string(&created, "/id")?);
    }
    for (group, expected) in [("work", &events[0]), ("primary", &events[1])] {
        let found: Value = ana
            .api
            .get(&format!(
                "/v2/calendar/events?from=2031-03-24T00:00:00Z&to=2031-03-26T00:00:00Z&group={group}"
            ))
            .await?
            .expect(StatusCode::OK)?
            .json()?;
        let mut series: Vec<_> = view::items(&found)?
            .iter()
            .map(|event| event["series"]["id"].clone())
            .collect();
        series.dedup();
        equal(
            "the series listed in one group",
            &series,
            &vec![json!(expected)],
        )?;
    }
    ana.api
        .patch(
            &format!("/v2/calendar/events/{}~20310325T090000Z", events[0]),
            &json!({ "title": format!("Glaze recheck {run}") }),
        )
        .await?
        .expect(StatusCode::OK)?;
    for group in ["primary", "work"] {
        ana.api
            .patch(
                &format!("/v2/calendar/events/{}", events[0]),
                &json!({ "group": group }),
            )
            .await?
            .expect(StatusCode::OK)?;
        let groups: Vec<_> = listed(context, &events[0])
            .await?
            .iter()
            .map(|event| event["group"].clone())
            .collect();
        equal(
            "the group of each occurrence after its series moves",
            &groups,
            &vec![json!(group); 2],
        )?;
    }
    ana.api
        .delete(&path)
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    ana.api
        .delete(&format!("{route}/primary"))
        .await?
        .expect(StatusCode::CONFLICT)?;
    let groups: Vec<_> = listed(context, &events[0])
        .await?
        .iter()
        .map(|event| event["group"].clone())
        .collect();
    equal(
        "the group of each occurrence after its group is deleted",
        &groups,
        &vec![json!("primary"); 2],
    )?;
    let log: Value = ana
        .api
        .get(&format!("/v2/calendar/changes?since={}", context.started))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the change log records the event back in primary",
        view::items(&log)?.iter().any(|item| {
            item["id"] == events[0] && item["group"] == "primary" && item["previousGroup"] == "work"
        }),
    )
}

async fn until(
    context: &Context,
    account: &Account,
    title: &str,
    what: &str,
    is_so: impl Fn(&Value) -> bool + Sync,
) -> Result<Value, Failure> {
    let range = "/v2/calendar/events?from=2031-04-01T00:00:00Z&to=2031-04-30T00:00:00Z&limit=100";
    eventually(what, context.wait, || async {
        let listed: Value = account
            .api
            .get(range)
            .await?
            .expect(StatusCode::OK)?
            .json()?;
        Ok(view::find(&view::items(&listed)?, "title", title)
            .filter(|event| is_so(event))
            .cloned())
    })
    .await
}

fn response_of(event: &Value, email: &str) -> Option<String> {
    let guests = event["attendees"].as_array()?;
    view::find(guests, "email", email)?["response"]
        .as_str()
        .map(str::to_owned)
}

async fn invitations(context: &Context) -> Result<(), Failure> {
    let (ana, bo) = (&context.world.accounts[0], &context.world.accounts[1]);
    let title = format!("Glaze review {}", context.world.run);
    let created: Value = ana
        .api
        .post(
            "/v2/calendar/events",
            &json!({
                "title": title,
                "start": { "dateTime": "2031-04-08T09:00:00", "timeZone": "Europe/Lisbon" },
                "end": { "dateTime": "2031-04-08T10:00:00", "timeZone": "Europe/Lisbon" },
                "attendees": [{ "email": bo.email, "name": "Bo Tanaka" }],
            }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let hosted = format!("/v2/calendar/events/{}", view::string(&created, "/id")?);
    let unanswered =
        |event: &Value| response_of(event, &bo.email).as_deref() == Some("needsAction");
    let invited = until(
        context,
        bo,
        &title,
        "the invitation on the guest's calendar",
        unanswered,
    )
    .await?;
    equal(
        "the invitation's organizer",
        &view::string(&invited, "/organizer/email")?,
        &ana.email,
    )?;
    if let Some(control) = &context.control {
        let subject = format!("Invitation: {title}");
        let sent = control.sent().await?;
        let types: Vec<&str> = sent
            .iter()
            .filter(|sent| sent.subject == subject)
            .flat_map(|sent| &sent.attachments)
            .map(|file| file.media_type.as_str())
            .collect();
        equal(
            "the type of the calendar file the provider was given",
            &types,
            &vec!["text/calendar; charset=utf-8; method=REQUEST"],
        )?;
    }
    let guest = format!("/v2/calendar/events/{}", view::string(&invited, "/id")?);
    bo.api
        .post(
            &format!("{guest}/respond"),
            &json!({ "response": "accepted" }),
        )
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    until(
        context,
        ana,
        &title,
        "the guest's answer at the organizer",
        |event| response_of(event, &bo.email).as_deref() == Some("accepted"),
    )
    .await?;
    ana.api
        .patch(
            &hosted,
            &json!({
                "start": { "dateTime": "2031-04-09T14:00:00", "timeZone": "Europe/Lisbon" },
                "end": { "dateTime": "2031-04-09T15:00:00", "timeZone": "Europe/Lisbon" },
            }),
        )
        .await?
        .expect(StatusCode::OK)?;
    until(
        context,
        bo,
        &title,
        "the moved event, unanswered again",
        |event| {
            unanswered(event)
                && event["start"]["dateTime"]
                    .as_str()
                    .is_some_and(|start| start.starts_with("2031-04-09T14:00"))
        },
    )
    .await?;
    ana.api
        .delete(&hosted)
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    until(context, bo, &title, "the event called off", |event| {
        event["status"] == "cancelled"
    })
    .await?;
    bo.api
        .delete(&guest)
        .await?
        .expect(StatusCode::NO_CONTENT)
        .map(|_| ())
}

fn path_of(link: &str) -> Result<String, Failure> {
    url::Url::parse(link)
        .map(|link| link.path().to_owned())
        .map_err(|error| Failure::new(format!("{link} is no address: {error}")))
}

async fn links(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let title = format!("Kiln inspection {}", context.world.run);
    ana.api
        .post(
            "/v2/calendar/events",
            &json!({
                "title": title,
                "start": { "dateTime": "2031-05-08T09:00:00", "timeZone": "Europe/Lisbon" },
                "end": { "dateTime": "2031-05-08T10:00:00", "timeZone": "Europe/Lisbon" },
            }),
        )
        .await?
        .expect(StatusCode::CREATED)?;
    let anyone = ana.api.without_token();
    for route in ["/v2/calendar/link", "/v2/calendar/groups/primary/link"] {
        let made: Value = ana
            .api
            .post(route, &Value::Null)
            .await?
            .expect(StatusCode::CREATED)?
            .json()?;
        let first = path_of(&view::string(&made, "/link")?)?;
        let file = anyone.get(&first).await?.expect(StatusCode::OK)?.body;
        holds(
            "the linked calendar carries the event",
            String::from_utf8_lossy(&file)
                .replace("\r\n ", "")
                .contains(&title),
        )?;
        let reset: Value = ana
            .api
            .put(route, &Value::Null)
            .await?
            .expect(StatusCode::OK)?
            .json()?;
        let second = path_of(&view::string(&reset, "/link")?)?;
        anyone.get(&first).await?.expect(StatusCode::NOT_FOUND)?;
        anyone.get(&second).await?.expect(StatusCode::OK)?;
        ana.api
            .delete(route)
            .await?
            .expect(StatusCode::NO_CONTENT)?;
        anyone.get(&second).await?.expect(StatusCode::NOT_FOUND)?;
    }
    Ok(())
}

pub async fn run(context: &Context, report: &mut Report) {
    report.record(
        "calendar: an event is created, answered, found and deleted",
        events(context).await,
    );
    report.record(
        "calendar: a repeating event lists each occurrence",
        recurring(context).await,
    );
    report.record(
        "calendar: one occurrence is moved, found and deleted alone",
        changed_occurrence(context).await,
    );
    report.record(
        "calendar: a group holds events and gives them back to primary",
        groups(context).await,
    );
    report.record(
        "calendar: a private link reads the calendar until it is reset or deleted",
        links(context).await,
    );
    if context.world.serves("mail") {
        report.record(
            "calendar: a guest is invited, answers, and hears of a move and a cancellation",
            invitations(context).await,
        );
    }
}
