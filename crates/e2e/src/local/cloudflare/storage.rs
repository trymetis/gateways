use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::io;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::header::{ETAG, HOST};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use metis_gateway_contract::backend::Chain;
use reqwest::Client;
use serde::Deserialize;
use tokio::sync::Mutex;

const S3_PATH: &str = "/cdn-cgi/local/r2/s3";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Part {
    etag: String,
    size: usize,
}

type Parts = BTreeMap<u32, Part>;

#[derive(Debug, Clone)]
struct Storage {
    http: Client,
    worker_url: Arc<str>,
    sent: Arc<Mutex<HashMap<String, Parts>>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Upload {
    upload_id: Option<String>,
    part_number: Option<u32>,
}

#[derive(Debug, thiserror::Error)]
enum StorageError {
    #[error("wrangler's storage did not answer")]
    Unanswered(#[from] reqwest::Error),
}

impl IntoResponse for StorageError {
    fn into_response(self) -> Response {
        (StatusCode::BAD_GATEWAY, Chain(&self).to_string()).into_response()
    }
}

fn listing(parts: &Parts) -> String {
    let mut listing = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <ListPartsResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">\
         <MaxParts>1000</MaxParts><IsTruncated>false</IsTruncated>",
    );
    for (number, Part { etag, size }) in parts {
        let etag = etag.replace('"', "&quot;");
        let _ = write!(
            listing,
            "<Part><PartNumber>{number}</PartNumber>\
             <LastModified>2026-03-04T12:00:00.000Z</LastModified>\
             <ETag>{etag}</ETag><Size>{size}</Size></Part>"
        );
    }
    listing.push_str("</ListPartsResult>");
    listing
}

async fn pass(
    State(storage): State<Storage>,
    method: Method,
    uri: Uri,
    Query(upload): Query<Upload>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, StorageError> {
    if method == Method::GET
        && let Some(id) = &upload.upload_id
    {
        let sent = storage.sent.lock().await;
        return Ok(listing(sent.get(id).unwrap_or(&Parts::new())).into_response());
    }
    let size = body.len();
    let mut request = storage
        .http
        .request(method, format!("{}{uri}", storage.worker_url))
        .body(body);
    if let Some(host) = headers.get(HOST) {
        request = request.header(HOST, host);
    }
    let answer = request.send().await?;
    let (status, etag) = (answer.status(), answer.headers().get(ETAG).cloned());
    if status.is_success()
        && let (Some(id), Some(number)) = (upload.upload_id, upload.part_number)
        && let Some(etag) = etag.as_ref().and_then(|etag| etag.to_str().ok())
    {
        let etag = etag.to_owned();
        let mut sent = storage.sent.lock().await;
        sent.entry(id)
            .or_default()
            .insert(number, Part { etag, size });
    }
    let headers: HeaderMap = etag.map(|etag| (ETAG, etag)).into_iter().collect();
    Ok((status, headers, answer.bytes().await?).into_response())
}

pub async fn start(worker_url: &str) -> io::Result<String> {
    let storage = Storage {
        http: Client::new(),
        worker_url: Arc::from(worker_url),
        sent: Arc::default(),
    };
    let router = Router::new().fallback(pass).with_state(storage);
    let (listener, url) = super::super::listen().await?;
    super::super::serve(listener, router);
    Ok(format!("{url}{S3_PATH}"))
}

#[cfg(test)]
mod tests;
