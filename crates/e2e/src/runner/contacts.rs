use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use super::check::{Failure, Report, equal, holds};
use super::context::Context;
use super::http::Body;
use super::setup::Account;
use super::view;

const TIME_ZONE: &str = "UTC";

fn card(run: &str, organization: &str) -> Value {
    json!({
        "name": { "display": "Odile Marchetti", "given": "Odile", "family": "Marchetti" },
        "emails": [{ "address": format!("odile.{run}@lanternworks.test"), "label": "work", "primary": true }],
        "phones": [{ "value": "+44 20 7946 0412", "label": "studio", "primary": true }],
        "organization": organization,
        "department": "Glaze lab",
        "birthday": "--05-14",
        "notes": "Prefers deliveries before ten.",
    })
}

async fn cards(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let run = &context.world.run;
    let created: Value = ana
        .api
        .post("/v2/contacts/cards", &card(run, "Lantern Works"))
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let id = view::string(&created, "/id")?;
    let etag = view::string(&created, "/etag")?;
    equal(
        "the stored department",
        &view::string(&created, "/department")?,
        &"Glaze lab".to_owned(),
    )?;
    equal(
        "the stored birthday",
        &view::string(&created, "/birthday")?,
        &"--05-14".to_owned(),
    )?;
    let path = format!("/v2/contacts/cards/{id}");
    let fetched = ana.api.get(&path).await?.expect(StatusCode::OK)?;
    equal(
        "the fetched ETag",
        &fetched.header("etag"),
        &Some(etag.clone()),
    )?;
    let listed: Value = ana
        .api
        .get("/v2/contacts/cards?limit=100")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the listing holds the card",
        view::find(&view::items(&listed)?, "id", &id).is_some(),
    )?;
    let updated: Value = ana
        .api
        .send(
            Method::PUT,
            &path,
            Body::Json(card(run, "Lantern Works Ltd")),
            &[("If-Match", etag.as_str())],
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the updated organization",
        &view::string(&updated, "/organization")?,
        &"Lantern Works Ltd".to_owned(),
    )?;
    ana.api
        .send(
            Method::PUT,
            &path,
            Body::Json(card(run, "Stale Works")),
            &[("If-Match", etag.as_str())],
        )
        .await?
        .expect(StatusCode::PRECONDITION_FAILED)?;
    let stored: Value = ana.api.get(&path).await?.expect(StatusCode::OK)?.json()?;
    equal(
        "the stored organization",
        &view::string(&stored, "/organization")?,
        &"Lantern Works Ltd".to_owned(),
    )?;
    let exported = ana
        .api
        .get("/v2/contacts/export")
        .await?
        .expect(StatusCode::OK)?;
    let file = String::from_utf8_lossy(&exported.body).replace("\r\n ", "");
    holds(
        "the export holds the card",
        file.contains(&format!(
            "EMAIL;TYPE=WORK;TYPE=PREF:odile.{run}@lanternworks.test\r\n"
        )) && file.contains("ORG:Lantern Works Ltd;Glaze lab\r\n"),
    )?;
    let looked_up: Value = ana
        .api
        .post(
            "/v2/contacts/lookup",
            &json!({ "emails": [format!("ODILE.{run}@LanternWorks.test")] }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the lookup finds the card in any letter case",
        view::find(&view::items(&looked_up)?, "id", &id).is_some(),
    )?;
    let found: Value = ana
        .api
        .post(
            "/v2/contacts/search",
            &json!({ "query": "Marchetti", "timeZone": TIME_ZONE }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the search finds the card",
        view::find(&view::items(&found)?, "id", &id).is_some(),
    )?;
    let current = view::string(&updated, "/etag")?;
    ana.api
        .send(
            Method::DELETE,
            &path,
            Body::None,
            &[("If-Match", current.as_str())],
        )
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    ana.api.get(&path).await?.expect(StatusCode::NOT_FOUND)?;
    let changes: Value = ana
        .api
        .get(&format!("/v2/contacts/changes?since={}", context.started))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the change log records the deletion",
        view::items(&changes)?.iter().any(|item| {
            item.get("id").and_then(Value::as_str) == Some(id.as_str())
                && item.get("kind").and_then(Value::as_str) == Some("deleted")
        }),
    )
}

async fn listed_groups(account: &Account) -> Result<Vec<Value>, Failure> {
    let listed: Value = account
        .api
        .get("/v2/contacts/groups")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    view::items(&listed)
}

async fn groups(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let run = &context.world.run;
    equal(
        "the groups of a new account",
        &listed_groups(ana).await?,
        &Vec::new(),
    )?;
    let group: Value = ana
        .api
        .post("/v2/contacts/groups", &json!({ "name": "Kiln crew" }))
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let id = view::string(&group, "/id")?;
    let path = format!("/v2/contacts/groups/{id}");
    ana.api
        .post("/v2/contacts/groups", &json!({ "name": "Kiln crew" }))
        .await?
        .expect(StatusCode::CONFLICT)?;
    ana.api
        .patch(&path, &json!({ "name": "Potters" }))
        .await?
        .expect(StatusCode::OK)?;
    equal(
        "the groups after a rename",
        &listed_groups(ana).await?,
        &vec![json!({ "id": id, "name": "Potters" })],
    )?;
    let mut member = card(run, "Lantern Works");
    member["groups"] = json!([id]);
    let member: Value = ana
        .api
        .post("/v2/contacts/cards", &member)
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let contact = view::string(&member, "/id")?;
    let found: Value = ana
        .api
        .post(
            "/v2/contacts/search",
            &json!({ "query": format!("group:{id}"), "timeZone": TIME_ZONE }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let found: Vec<Value> = view::items(&found)?
        .iter()
        .map(|item| item["id"].clone())
        .collect();
    equal("the contacts in the group", &found, &vec![json!(contact)])?;
    ana.api
        .delete(&path)
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    equal(
        "the groups after the only one is deleted",
        &listed_groups(ana).await?,
        &Vec::new(),
    )?;
    let kept: Value = ana
        .api
        .get(&format!("/v2/contacts/cards/{contact}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal("the contact's groups", &kept["groups"], &json!([]))?;
    holds("the contact has a new ETag", kept["etag"] != member["etag"])
}

pub async fn run(context: &Context, report: &mut Report) {
    report.record(
        "contacts: a card is created, updated, found and deleted",
        cards(context).await,
    );
    report.record(
        "contacts: a group is created, renamed, filled and deleted",
        groups(context).await,
    );
}
