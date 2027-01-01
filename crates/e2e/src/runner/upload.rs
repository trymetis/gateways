use reqwest::{Method, StatusCode};
use serde_json::Value;

use super::check::{Failure, holds};
use super::context::Context;
use super::http::{Answer, Body};
use super::setup::Account;
use super::view;

fn path(uploads: &str, started: &Value) -> Result<String, Failure> {
    Ok(format!("{uploads}/{}", view::string(started, "/id")?))
}

pub async fn fill(
    context: &Context,
    account: &Account,
    uploads: &str,
    started: &Value,
    bytes: &[u8],
) -> Result<(), Failure> {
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
                &format!("{}/parts/1", path(uploads, started)?),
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

pub async fn finish(account: &Account, uploads: &str, started: &Value) -> Result<Answer, Failure> {
    let path = format!("{}/complete", path(uploads, started)?);
    account.api.send(Method::POST, &path, Body::None, &[]).await
}
