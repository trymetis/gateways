use jiff::Timestamp;
use reqwest::StatusCode;
use serde_json::{Value, json};

use super::check::{Failure, Report, equal, eventually, holds};
use super::context::Context;
use super::receiver::{Notification, Receiver};
use super::view;

async fn notified(
    context: &Context,
    receiver: &Receiver,
    subscription: &str,
) -> Result<Notification, Failure> {
    eventually("a notification", context.wait, || async {
        Ok(receiver
            .received
            .lock()
            .await
            .iter()
            .find(|notification| notification.body["subscription"] == subscription)
            .cloned())
    })
    .await
}

async fn subscribe(
    context: &Context,
    receiver: &Receiver,
    resource: &str,
    scope: &Value,
) -> Result<String, Failure> {
    let ana = &context.world.accounts[0];
    let created: Value = context
        .world
        .client_api
        .post(
            "/v2/subscriptions",
            &json!({ "account": ana.id, "resource": resource, "scope": scope, "url": receiver.url }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    view::string(&created, "/id")
}

async fn check(
    context: &Context,
    receiver: &Receiver,
    id: &str,
    resource: &str,
) -> Result<(), Failure> {
    let notification = notified(context, receiver, id).await?;
    notification.verified.clone().map_err(Failure::new)?;
    equal(
        "the notification's resource",
        &notification.body["resource"],
        &json!(resource),
    )?;
    equal(
        "the notification's account",
        &notification.body["account"],
        &json!(context.world.accounts[0].id),
    )?;
    let api = &context.world.client_api;
    api.patch(&format!("/v2/subscriptions/{id}"), &json!({}))
        .await?
        .expect(StatusCode::OK)?;
    api.delete(&format!("/v2/subscriptions/{id}"))
        .await?
        .expect(StatusCode::NO_CONTENT)
        .map(|_| ())
}

async fn mail(context: &Context, receiver: &Receiver) -> Result<(), Failure> {
    let (ana, bo) = (&context.world.accounts[0], &context.world.accounts[1]);
    let id = subscribe(context, receiver, "mail", &json!("inbox")).await?;
    bo.api
        .post(
            "/v2/mail/send",
            &json!({
                "to": [{ "address": ana.email, "name": "Ana Rivas" }],
                "subject": format!("Push check {}", context.world.run),
                "text": "Watching the inbox.",
            }),
        )
        .await?
        .expect(StatusCode::OK)?;
    check(context, receiver, &id, "mail").await
}

async fn drive(context: &Context, receiver: &Receiver) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let id = subscribe(context, receiver, "drive", &Value::Null).await?;
    ana.api
        .post(
            "/v2/drive/folders",
            &json!({ "name": format!("Push check {}", context.world.run), "parent": null }),
        )
        .await?
        .expect(StatusCode::CREATED)?;
    check(context, receiver, &id, "drive").await
}

async fn calendar(context: &Context, receiver: &Receiver) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let id = subscribe(context, receiver, "calendar", &Value::Null).await?;
    let one = subscribe(context, receiver, "calendar", &json!("primary")).await?;
    let elsewhere = subscribe(context, receiver, "calendar", &json!("elsewhere")).await?;
    ana.api
        .post(
            "/v2/calendar/events",
            &json!({
                "title": format!("Push check {}", context.world.run),
                "start": { "date": "2031-04-01" },
                "end": { "date": "2031-04-02" },
            }),
        )
        .await?
        .expect(StatusCode::CREATED)?;
    check(context, receiver, &id, "calendar").await?;
    check(context, receiver, &one, "calendar").await?;
    holds(
        "a subscription to another group hears nothing",
        !receiver
            .received
            .lock()
            .await
            .iter()
            .any(|notification| notification.body["subscription"] == elsewhere),
    )
}

async fn contacts(context: &Context, receiver: &Receiver) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let id = subscribe(context, receiver, "contacts", &Value::Null).await?;
    ana.api
        .post(
            "/v2/contacts/cards",
            &json!({ "name": { "display": format!("Push check {}", context.world.run) } }),
        )
        .await?
        .expect(StatusCode::CREATED)?;
    check(context, receiver, &id, "contacts").await
}

async fn listed(context: &Context, id: &str) -> Result<Option<Value>, Failure> {
    let listed: Value = context
        .world
        .client_api
        .get("/v2/subscriptions?limit=100")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    Ok(view::find(&view::items(&listed)?, "id", id).cloned())
}

fn expiry(answer: &Value) -> Result<Timestamp, Failure> {
    view::string(answer, "/expiresAt")?
        .parse()
        .map_err(|_| Failure::new(format!("the expiry is not a time: {answer}")))
}

async fn lifecycle(context: &Context, resource: &str) -> Result<(), Failure> {
    let world = &context.world;
    let scope = if resource == "mail" {
        json!("archive")
    } else {
        Value::Null
    };
    let created: Value = world
        .client_api
        .post(
            "/v2/subscriptions",
            &json!({
                "account": world.accounts[1].id,
                "resource": resource,
                "scope": scope,
                "url": world.client.redirect_uri,
            }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let id = view::string(&created, "/id")?;
    let found = listed(context, &id)
        .await?
        .ok_or_else(|| Failure::new("the new subscription is not listed"))?;
    equal(
        "the listed subscription",
        &json!([
            found["account"],
            found["resource"],
            found["scope"],
            found["url"]
        ]),
        &json!([
            world.accounts[1].id,
            resource,
            scope,
            world.client.redirect_uri
        ]),
    )?;
    let path = format!("/v2/subscriptions/{id}");
    let renewed: Value = world
        .client_api
        .patch(&path, &json!({}))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the renewal moves the expiry later",
        expiry(&renewed)? > expiry(&created)?,
    )?;
    equal(
        "the listed expiry after the renewal",
        &listed(context, &id)
            .await?
            .map(|found| found["expiresAt"].clone()),
        &Some(renewed["expiresAt"].clone()),
    )?;
    world
        .client_api
        .delete(&path)
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    holds(
        "the ended subscription is gone",
        listed(context, &id).await?.is_none(),
    )
}

pub async fn run(context: &Context, report: &mut Report) {
    if let Some(resource) = context.world.resources.first() {
        report.record(
            "subscriptions: a subscription is listed, renewed and ended",
            lifecycle(context, resource).await,
        );
    }
    let Some(receiver) = &context.receiver else {
        report.skip("subscriptions", "no notification receiver was given");
        return;
    };
    for resource in ["mail", "drive", "calendar", "contacts"] {
        let name = format!("subscriptions: a signed {resource} notification arrives");
        if !context.world.serves(resource) {
            report.skip(&name, "the gateway does not serve it");
            continue;
        }
        let result = match resource {
            "mail" => mail(context, receiver).await,
            "drive" => drive(context, receiver).await,
            "calendar" => calendar(context, receiver).await,
            _ => contacts(context, receiver).await,
        };
        report.record(&name, result);
    }
}
