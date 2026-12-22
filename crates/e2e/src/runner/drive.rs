use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use super::check::{Failure, Report, equal, holds};
use super::context::Context;
use super::http::Body;
use super::setup::Account;
use super::view;

const CONTENT: &[u8] = b"cone 6 firing log: 1222C reached at 14:05, held 15 minutes\n";
const MEDIA_TYPE: &str = "text/plain";
const TIME_ZONE: &str = "UTC";

async fn upload(
    context: &Context,
    account: &Account,
    name: &str,
    parent: &str,
) -> Result<Value, Failure> {
    let started: Value = account
        .api
        .post(
            "/v2/drive/uploads",
            &json!({
                "name": name,
                "size": CONTENT.len(),
                "contentType": MEDIA_TYPE,
                "parent": parent,
            }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let id = view::string(&started, "/id")?;
    let target = started
        .get("target")
        .cloned()
        .ok_or_else(|| Failure::new("the upload has no target"))?;
    let parts = match view::string(&target, "/kind")?.as_str() {
        "single" => {
            account
                .api
                .send(
                    Method::PUT,
                    &format!("/v2/drive/uploads/{id}/parts/1"),
                    Body::Bytes(CONTENT.to_vec(), "application/octet-stream".to_owned()),
                    &[],
                )
                .await?
                .expect(StatusCode::CONFLICT)?;
            let mut request = context
                .world
                .api
                .client()
                .put(view::string(&target, "/url")?)
                .body(CONTENT.to_vec());
            for header in target
                .get("headers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
            {
                request = request.header(
                    view::string(&header, "/name")?,
                    view::string(&header, "/value")?,
                );
            }
            let response = request
                .send()
                .await
                .map_err(|error| Failure::new(format!("the upload link failed: {error}")))?;
            holds(
                "the upload link takes the file",
                response.status().is_success(),
            )?;
            json!([])
        }
        "parts" => {
            let link = target
                .pointer("/parts/0/url")
                .and_then(Value::as_str)
                .ok_or_else(|| Failure::new("the upload has no part link"))?;
            let response = context
                .world
                .api
                .client()
                .put(link)
                .body(CONTENT.to_vec())
                .send()
                .await
                .map_err(|error| Failure::new(format!("the part link failed: {error}")))?;
            holds(
                "the part link takes the file",
                response.status().is_success(),
            )?;
            let etag = response
                .headers()
                .get("etag")
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| Failure::new("the part link answered no ETag"))?
                .to_owned();
            json!([{ "number": 1, "etag": etag }])
        }
        "relay" => {
            let part: Value = account
                .api
                .send(
                    Method::PUT,
                    &format!("/v2/drive/uploads/{id}/parts/1"),
                    Body::Bytes(CONTENT.to_vec(), "application/octet-stream".to_owned()),
                    &[],
                )
                .await?
                .expect(StatusCode::OK)?
                .json()?;
            json!([part])
        }
        other => {
            return Err(Failure::new(format!(
                "the upload target {other} is unknown"
            )));
        }
    };
    account
        .api
        .post(
            &format!("/v2/drive/uploads/{id}/complete"),
            &json!({ "parts": parts }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()
}

async fn download(context: &Context, account: &Account, id: &str) -> Result<Vec<u8>, Failure> {
    let target: Value = account
        .api
        .get(&format!("/v2/drive/entries/{id}/download"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let relayed = account
        .api
        .get(&format!("/v2/drive/entries/{id}/content"))
        .await?
        .expect(StatusCode::OK)?
        .body
        .to_vec();
    if view::string(&target, "/kind")? == "link" {
        let response = context
            .world
            .api
            .client()
            .get(view::string(&target, "/url")?)
            .send()
            .await
            .map_err(|error| Failure::new(format!("the download link failed: {error}")))?;
        holds("the download link answers", response.status().is_success())?;
        let linked = response
            .bytes()
            .await
            .map_err(|error| Failure::new(format!("the download cannot be read: {error}")))?;
        equal("the link's bytes", &linked.to_vec(), &relayed)?;
    }
    Ok(relayed)
}

async fn used(account: &Account) -> Result<u64, Failure> {
    let quota: Value = account
        .api
        .get("/v2/drive/quota")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    quota["used"]
        .as_u64()
        .ok_or_else(|| Failure::new(format!("the quota names no used bytes: {quota}")))
}

async fn files(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let run = &context.world.run;
    let folder: Value = ana
        .api
        .post(
            "/v2/drive/folders",
            &json!({ "name": format!("Firing logs {run}"), "parent": null }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let folder_id = view::string(&folder, "/id")?;
    let before = used(ana).await?;
    let file = upload(context, ana, &format!("cone6-{run}.txt"), &folder_id).await?;
    let file_id = view::string(&file, "/id")?;
    equal("the stored size", &file["size"], &json!(CONTENT.len()))?;
    let after = before + u64::try_from(CONTENT.len()).unwrap_or(u64::MAX);
    equal("the bytes used after the upload", &used(ana).await?, &after)?;
    equal(
        "the downloaded bytes",
        &download(context, ana, &file_id).await?,
        &CONTENT.to_vec(),
    )?;
    let listed: Value = ana
        .api
        .get(&format!("/v2/drive/entries?parent={folder_id}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the folder lists the file",
        view::find(&view::items(&listed)?, "id", &file_id).is_some(),
    )?;
    let renamed: Value = ana
        .api
        .patch(
            &format!("/v2/drive/entries/{file_id}"),
            &json!({ "name": format!("cone6-final-{run}.txt"), "parent": null }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal("the moved parent", &renamed["parent"], &Value::Null)?;
    let fetched: Value = ana
        .api
        .get(&format!("/v2/drive/entries/{file_id}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal("the fetched name", &fetched["name"], &renamed["name"])?;
    let copy: Value = ana
        .api
        .post(
            &format!("/v2/drive/entries/{file_id}/copy"),
            &json!({ "name": format!("cone6-copy-{run}.txt"), "parent": folder_id }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    equal(
        "the copy's bytes",
        &download(context, ana, &view::string(&copy, "/id")?).await?,
        &CONTENT.to_vec(),
    )?;
    let found: Value = ana
        .api
        .post(
            "/v2/drive/search",
            &json!({ "query": format!("\"cone6-final-{run}\""), "timeZone": TIME_ZONE }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the search finds the renamed file",
        view::find(&view::items(&found)?, "id", &file_id).is_some(),
    )?;
    equal(
        "the bytes used after a copy, which stores none",
        &used(ana).await?,
        &after,
    )?;
    ana.api
        .delete(&format!("/v2/drive/entries/{file_id}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    ana.api
        .get(&format!("/v2/drive/entries/{file_id}"))
        .await?
        .expect(StatusCode::NOT_FOUND)?;
    let changes: Value = ana
        .api
        .get(&format!("/v2/drive/changes?since={}", context.started))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let items = view::items(&changes)?;
    holds(
        "the change log records the deletion",
        items.iter().any(|item| {
            item.get("id").and_then(Value::as_str) == Some(file_id.as_str())
                && item.get("kind").and_then(Value::as_str) == Some("deleted")
        }),
    )
}

pub async fn run(context: &Context, report: &mut Report) {
    report.record(
        "drive: upload, download, move, copy, search and delete",
        files(context).await,
    );
}
