use reqwest::StatusCode;
use serde_json::{Value, json};

use super::check::{Failure, Report, equal, holds};
use super::context::Context;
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

pub async fn run(context: &Context, report: &mut Report) {
    report.record(
        "calendar: an event is created, answered, found and deleted",
        events(context).await,
    );
    report.record(
        "calendar: a repeating event lists each occurrence",
        recurring(context).await,
    );
}
