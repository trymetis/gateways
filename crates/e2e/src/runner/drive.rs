use metis_gateway_contract::drive::Transfer;
use reqwest::{Method, Response, StatusCode};
use serde_json::{Value, json};

use super::check::{Failure, Report, equal, holds};
use super::context::Context;
use super::http::{Answer, Body};
use super::setup::Account;
use super::view;

const CONTENT: &[u8] = b"cone 6 firing log: 1222C reached at 14:05, held 15 minutes\n";
const FILLABLE: u64 = 1_000_000;
const MEDIA_TYPE: &str = "text/plain";
const TIME_ZONE: &str = "UTC";

async fn begin(
    account: &Account,
    name: &str,
    parent: &str,
    bytes: &[u8],
) -> Result<Answer, Failure> {
    account
        .api
        .post(
            "/v2/drive/uploads",
            &json!({
                "name": name,
                "size": bytes.len(),
                "contentType": MEDIA_TYPE,
                "parent": parent,
            }),
        )
        .await
}

async fn started(
    account: &Account,
    name: &str,
    parent: &str,
    bytes: &[u8],
) -> Result<Value, Failure> {
    begin(account, name, parent, bytes)
        .await?
        .expect(StatusCode::CREATED)?
        .json()
}

async fn fill(
    context: &Context,
    account: &Account,
    started: &Value,
    bytes: &[u8],
) -> Result<(), Failure> {
    let id = view::string(started, "/id")?;
    let target = started
        .get("target")
        .cloned()
        .ok_or_else(|| Failure::new("the upload has no target"))?;
    match view::string(&target, "/kind")?.as_str() {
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
                .body(bytes.to_vec())
                .send()
                .await
                .map_err(|error| Failure::new(format!("the part link failed: {error}")))?;
            holds(
                "the part link takes the file",
                response.status().is_success(),
            )
        }
        "relay" => account
            .api
            .send(
                Method::PUT,
                &format!("/v2/drive/uploads/{id}/parts/1"),
                Body::Bytes(bytes.to_vec(), "application/octet-stream".to_owned()),
                &[],
            )
            .await?
            .expect(StatusCode::NO_CONTENT)
            .map(|_| ()),
        other => Err(Failure::new(format!(
            "the upload target {other} is unknown"
        ))),
    }
}

async fn finish(account: &Account, started: &Value) -> Result<Answer, Failure> {
    let id = view::string(started, "/id")?;
    let path = format!("/v2/drive/uploads/{id}/complete");
    account.api.send(Method::POST, &path, Body::None, &[]).await
}

async fn upload(
    context: &Context,
    account: &Account,
    name: &str,
    parent: &str,
) -> Result<Value, Failure> {
    let upload = started(account, name, parent, CONTENT).await?;
    fill(context, account, &upload, CONTENT).await?;
    finish(account, &upload)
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
        saved(account, id, &response).await?;
        let linked = response
            .bytes()
            .await
            .map_err(|error| Failure::new(format!("the download cannot be read: {error}")))?;
        equal("the link's bytes", &linked.to_vec(), &relayed)?;
    }
    Ok(relayed)
}

async fn saved(account: &Account, id: &str, answer: &Response) -> Result<(), Failure> {
    let entry: Value = account
        .api
        .get(&format!("/v2/drive/entries/{id}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let header = |name: &str| answer.headers().get(name)?.to_str().ok();
    let name = format!("filename=\"{}\"", view::string(&entry, "/name")?);
    holds(
        "the link saves the file under its name",
        header("content-disposition").is_some_and(|value| value.contains(&name)),
    )?;
    equal(
        "the type the link answers",
        &header("content-type"),
        &entry["mediaType"].as_str(),
    )
}

async fn transferred(context: &Context, expected: Transfer) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let shelf = folder(ana, &format!("Clay samples {}", context.world.run)).await?;
    let file = upload(context, ana, "clay.txt", &shelf).await?;
    let id = view::string(&file, "/id")?;
    let download: Value = ana
        .api
        .get(&format!("/v2/drive/entries/{id}/download"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let sent = started(ana, "clay.txt", &shelf, CONTENT).await?;
    let (up, down) = match expected {
        Transfer::Links => ("parts", "link"),
        Transfer::Relay => ("relay", "relay"),
    };
    equal(
        "how files are sent and fetched",
        &json!([sent["target"]["kind"], download["kind"]]),
        &json!([up, down]),
    )?;
    ana.api
        .delete(&format!("/v2/drive/entries/{shelf}"))
        .await?
        .expect(StatusCode::NO_CONTENT)
        .map(|_| ())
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

async fn folder(account: &Account, name: &str) -> Result<String, Failure> {
    let folder: Value = account
        .api
        .post(
            "/v2/drive/folders",
            &json!({ "name": name, "parent": null }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    view::string(&folder, "/id")
}

async fn interrupted(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let run = &context.world.run;
    let shelf = folder(ana, &format!("Shelf plans {run}")).await?;
    let first = started(ana, "shelf.txt", &shelf, CONTENT).await?;
    fill(context, ana, &first, CONTENT).await?;
    upload(context, ana, "shelf.txt", &shelf).await?;
    let file: Value = finish(ana, &first)
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    equal(
        "the name of the second upload",
        &view::string(&file, "/name")?,
        &"shelf (1).txt".to_owned(),
    )?;
    equal(
        "the bytes of the second upload",
        &download(context, ana, &view::string(&file, "/id")?).await?,
        &CONTENT.to_vec(),
    )?;
    let before = used(ana).await?;
    let orphan = started(ana, "plan.txt", &shelf, CONTENT).await?;
    fill(context, ana, &orphan, CONTENT).await?;
    ana.api
        .delete(&format!("/v2/drive/entries/{shelf}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    finish(ana, &orphan).await?.expect(StatusCode::NOT_FOUND)?;
    holds(
        "an upload into a deleted folder stores nothing",
        used(ana).await? <= before,
    )
}

async fn is_ended(context: &Context, started: &Value) -> Result<(), Failure> {
    let Some(link) = started
        .pointer("/target/parts/0/url")
        .and_then(Value::as_str)
    else {
        return Ok(());
    };
    let answer = context
        .world
        .api
        .client()
        .put(link)
        .body(CONTENT)
        .send()
        .await
        .map_err(|error| Failure::new(format!("the part link failed: {error}")))?;
    holds(
        "the link of an upload that ended is refused",
        !answer.status().is_success(),
    )
}

async fn cancelled(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let run = &context.world.run;
    let shelf = folder(ana, &format!("Tile tests {run}")).await?;
    let before = used(ana).await?;
    let upload = started(ana, "tile.txt", &shelf, CONTENT).await?;
    fill(context, ana, &upload, CONTENT).await?;
    let path = format!("/v2/drive/uploads/{}", view::string(&upload, "/id")?);
    ana.api
        .delete(&path)
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    finish(ana, &upload).await?.expect(StatusCode::NOT_FOUND)?;
    ana.api.delete(&path).await?.expect(StatusCode::NOT_FOUND)?;
    is_ended(context, &upload).await?;
    equal("the bytes used after a cancel", &used(ana).await?, &before)?;

    let kept = started(ana, "tile.txt", &shelf, CONTENT).await?;
    fill(context, ana, &kept, CONTENT).await?;
    let file: Value = finish(ana, &kept)
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    is_ended(context, &kept).await?;
    let id = view::string(&file, "/id")?;
    equal(
        "the bytes of the completed file",
        &download(context, ana, &id).await?,
        &CONTENT.to_vec(),
    )?;
    ana.api
        .delete(&format!("/v2/drive/entries/{shelf}"))
        .await?
        .expect(StatusCode::NO_CONTENT)
        .map(|_| ())
}

async fn files(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let run = &context.world.run;
    let folder_id = folder(ana, &format!("Firing logs {run}")).await?;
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

async fn trash_names(account: &Account) -> Result<Vec<Value>, Failure> {
    let listed: Value = account
        .api
        .get("/v2/drive/trash?limit=100")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    view::items(&listed)
}

async fn trash(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let kiln = folder(ana, &format!("Kiln {}", context.world.run)).await?;
    let file = upload(context, ana, "glaze.txt", &kiln).await?;
    let file = view::string(&file, "/id")?;
    let after = used(ana).await?;
    let act = async |id: &str, action: &str| {
        let path = format!("/v2/drive/entries/{id}/{action}");
        let answer = ana.api.send(Method::POST, &path, Body::None, &[]).await?;
        answer.expect(StatusCode::OK)?.json::<Value>()
    };
    act(&kiln, "trash").await?;
    holds(
        "the trash lists the folder and not what it holds",
        view::find(&trash_names(ana).await?, "id", &kiln).is_some()
            && view::find(&trash_names(ana).await?, "id", &file).is_none(),
    )?;
    equal(
        "the bytes used with a full trash",
        &used(ana).await?,
        &after,
    )?;
    equal(
        "the bytes of a file in the trash",
        &download(context, ana, &file).await?,
        &CONTENT.to_vec(),
    )?;
    let restored = act(&file, "restore").await?;
    let made = view::string(&restored, "/parent")?;
    holds("the file's folder is made again", made != kiln)?;
    let whole = act(&kiln, "restore").await?;
    equal(
        "the name of the folder restored beside it",
        &view::string(&whole, "/name")?,
        &format!("Kiln {} (1)", context.world.run),
    )?;
    act(&made, "trash").await?;
    ana.api
        .delete("/v2/drive/trash")
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    equal("the emptied trash", &trash_names(ana).await?, &Vec::new())?;
    ana.api
        .get(&format!("/v2/drive/entries/{file}"))
        .await?
        .expect(StatusCode::NOT_FOUND)?;
    ana.api
        .get(&format!("/v2/drive/entries/{kiln}"))
        .await?
        .expect(StatusCode::OK)
        .map(|_| ())
}

async fn limit(account: &Account) -> Result<Option<u64>, Failure> {
    let quota: Value = account
        .api
        .get("/v2/drive/quota")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    Ok(quota["total"].as_u64())
}

async fn full(context: &Context, account: &Account, total: u64) -> Result<(), Failure> {
    let plans = folder(account, &format!("Kiln plans {}", context.world.run)).await?;
    let before = used(account).await?;
    let room = usize::try_from(total.saturating_sub(before))
        .map_err(|error| Failure::new(format!("the free room cannot be filled: {error}")))?;
    let bytes = vec![b'k'; room];
    begin(account, "kiln.txt", &plans, &vec![b'k'; room + 1])
        .await?
        .expect(StatusCode::PAYLOAD_TOO_LARGE)?;
    let late = started(account, "late.txt", &plans, &bytes).await?;
    fill(context, account, &late, &bytes).await?;
    let first = started(account, "kiln.txt", &plans, &bytes).await?;
    fill(context, account, &first, &bytes).await?;
    let file: Value = finish(account, &first)
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    equal(
        "the bytes of the file that fills the drive",
        &download(context, account, &view::string(&file, "/id")?).await?,
        &bytes,
    )?;
    equal("the bytes used when full", &used(account).await?, &total)?;
    finish(account, &late)
        .await?
        .expect(StatusCode::PAYLOAD_TOO_LARGE)?;
    begin(account, "one.txt", &plans, b"k")
        .await?
        .expect(StatusCode::PAYLOAD_TOO_LARGE)?;
    account
        .api
        .delete(&format!("/v2/drive/entries/{plans}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    equal(
        "the bytes used after the file is deleted",
        &used(account).await?,
        &before,
    )
}

pub async fn run(context: &Context, report: &mut Report) {
    report.record(
        "drive: the trash holds a folder, gives it back and is emptied",
        trash(context).await,
    );
    report.record(
        "drive: upload, download, move, copy, search and delete",
        files(context).await,
    );
    report.record(
        "drive: an upload is numbered when its name is taken and ends with its folder",
        interrupted(context).await,
    );
    report.record(
        "drive: an upload that ends, cancelled or completed, ends its links",
        cancelled(context).await,
    );
    if let Some(expected) = context.transfer {
        report.record(
            "drive: files go by link or relay, as the gateway is set up",
            transferred(context, expected).await,
        );
    }
    let ana = &context.world.accounts[0];
    let what = "drive: a file fills the storage limit and nothing goes past it";
    match limit(ana).await {
        Ok(Some(total)) if total > FILLABLE => {
            report.skip(what, "the gateway's limit is too large to fill");
        }
        Ok(Some(total)) => report.record(what, full(context, ana, total).await),
        Ok(None) => report.skip(what, "the gateway sets no limit"),
        Err(failure) => report.record(what, Err(failure)),
    }
}
