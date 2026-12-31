use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use axum::Router;
use axum::body::Body as HttpBody;
use axum::extract::{Path, State};
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::map_response;
use axum::response::{IntoResponse, Response};
use axum::routing;
use futures_util::StreamExt;
use jiff::Timestamp;
use metis_gateway_blob::{
    BlobError, BlobKey, BlobStore, CompletedPart, Limits, PartsId, Saved, SentPart, Stored,
};
use metis_gateway_blob_local::LocalBlobs;
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::body::{Body, BodyError};
use uuid::Uuid;

const STORAGE_PATH: &str = "/storage";

#[derive(Debug, Clone)]
enum Target {
    File {
        key: BlobKey,
        saved: Saved,
    },
    Part {
        key: BlobKey,
        parts: PartsId,
        number: u32,
    },
}

#[derive(Debug, Clone)]
struct Link {
    target: Target,
    expires_at: Timestamp,
}

#[derive(Debug, Clone)]
pub struct LinkedBlobs {
    blobs: LocalBlobs,
    address: Arc<str>,
    links: Arc<Mutex<HashMap<String, Link>>>,
}

#[derive(Debug, thiserror::Error)]
enum StorageError {
    #[error("the link is unknown, expired or for another request")]
    Link,
    #[error("the request does not say how long the part is")]
    Length,
    #[error(transparent)]
    Blob(#[from] BlobError),
}

impl IntoResponse for StorageError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::Link => StatusCode::FORBIDDEN,
            Self::Length => StatusCode::LENGTH_REQUIRED,
            Self::Blob(BlobError::NotFound) => StatusCode::NOT_FOUND,
            Self::Blob(BlobError::Size { .. }) => StatusCode::BAD_REQUEST,
            Self::Blob(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, Chain(&self).to_string()).into_response()
    }
}

impl LinkedBlobs {
    pub fn new(blobs: LocalBlobs, gateway: &str) -> Self {
        Self {
            blobs,
            address: format!("{}{STORAGE_PATH}", gateway.trim_end_matches('/')).into(),
            links: Arc::default(),
        }
    }

    fn sign(&self, target: Target, expires_at: Timestamp) -> String {
        let token = Uuid::new_v4().simple().to_string();
        let url = format!("{}/{token}", self.address);
        let link = Link { target, expires_at };
        let mut links = self.links.lock().unwrap_or_else(PoisonError::into_inner);
        links.insert(token, link);
        drop(links);
        url
    }

    fn target(&self, token: &str) -> Result<Target, StorageError> {
        let links = self.links.lock().unwrap_or_else(PoisonError::into_inner);
        links
            .get(token)
            .filter(|link| Timestamp::now() < link.expires_at)
            .map(|link| link.target.clone())
            .ok_or(StorageError::Link)
    }
}

#[async_trait]
impl BlobStore for LinkedBlobs {
    fn can_presign(&self) -> bool {
        true
    }

    fn limits(&self) -> Limits {
        self.blobs.limits()
    }

    async fn put(&self, key: &BlobKey, body: Body, size: u64) -> Result<(), BlobError> {
        self.blobs.put(key, body, size).await
    }

    async fn get(&self, key: &BlobKey) -> Result<Stored, BlobError> {
        self.blobs.get(key).await
    }

    async fn delete(&self, keys: &[BlobKey]) -> Result<(), BlobError> {
        self.blobs.delete(keys).await
    }

    async fn start_parts(&self, key: &BlobKey) -> Result<PartsId, BlobError> {
        self.blobs.start_parts(key).await
    }

    async fn put_part(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        number: u32,
        body: Body,
        size: u64,
    ) -> Result<String, BlobError> {
        self.blobs.put_part(key, parts, number, body, size).await
    }

    async fn sent_parts(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        now: Timestamp,
    ) -> Result<Vec<SentPart>, BlobError> {
        self.blobs.sent_parts(key, parts, now).await
    }

    async fn complete_parts(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        completed: &[CompletedPart],
    ) -> Result<(), BlobError> {
        self.blobs.complete_parts(key, parts, completed).await
    }

    async fn abort_parts(&self, key: &BlobKey, parts: &PartsId) -> Result<(), BlobError> {
        self.blobs.abort_parts(key, parts).await
    }

    fn presign_get(
        &self,
        key: &BlobKey,
        saved: &Saved,
        expires_at: Timestamp,
        _now: Timestamp,
    ) -> Result<String, BlobError> {
        let target = Target::File {
            key: key.clone(),
            saved: saved.clone(),
        };
        Ok(self.sign(target, expires_at))
    }

    fn presign_part(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        number: u32,
        expires_at: Timestamp,
        _now: Timestamp,
    ) -> Result<String, BlobError> {
        let target = Target::Part {
            key: key.clone(),
            parts: parts.clone(),
            number,
        };
        Ok(self.sign(target, expires_at))
    }
}

async fn download(
    State(blobs): State<LinkedBlobs>,
    Path(token): Path<String>,
) -> Result<Response, StorageError> {
    let Target::File { key, saved } = blobs.target(&token)? else {
        return Err(StorageError::Link);
    };
    let stored = blobs.get(&key).await?;
    let headers = [
        (CONTENT_LENGTH, stored.size.to_string()),
        (CONTENT_DISPOSITION, saved.disposition),
        (CONTENT_TYPE, saved.media_type.into()),
    ];
    Ok((headers, HttpBody::from_stream(stored.body)).into_response())
}

async fn upload(
    State(blobs): State<LinkedBlobs>,
    Path(token): Path<String>,
    headers: HeaderMap,
    body: HttpBody,
) -> Result<StatusCode, StorageError> {
    let Target::Part { key, parts, number } = blobs.target(&token)? else {
        return Err(StorageError::Link);
    };
    let size = headers
        .get(CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok()?.parse().ok())
        .ok_or(StorageError::Length)?;
    let body = body
        .into_data_stream()
        .map(|chunk| chunk.map_err(BodyError::new))
        .boxed();
    blobs.put_part(&key, &parts, number, body, size).await?;
    Ok(StatusCode::OK)
}

async fn from_any_site(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    response
}

async fn allowed() -> impl IntoResponse {
    let headers = [
        (ACCESS_CONTROL_ALLOW_METHODS, "GET, PUT"),
        (ACCESS_CONTROL_ALLOW_HEADERS, "content-type"),
    ];
    (StatusCode::NO_CONTENT, headers)
}

pub fn router(blobs: LinkedBlobs) -> Router {
    let methods = routing::get(download).put(upload).options(allowed);
    Router::new()
        .route(&format!("{STORAGE_PATH}/{{token}}"), methods)
        .layer(map_response(from_any_site))
        .with_state(blobs)
}

#[cfg(test)]
mod tests;
