use std::error::Error;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::TryStreamExt;
use jiff::Timestamp;
use metis_gateway_blob::{
    BlobError, BlobKey, BlobStore, CompletedPart, Limits, PartsId, Saved, SentPart, Stored,
    lifetime, ordered, part_number,
};
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::body::{Body, BodyError};
use reqwest::header::{CONTENT_LENGTH, ETAG};
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use rusty_s3::actions::{
    CreateMultipartUpload, DeleteObjectsResponse, ListParts, ObjectIdentifier,
};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use url::Url;

const SIGNED_FOR: Duration = Duration::from_mins(15);
const DELETE_BATCH: usize = 1000;
const MIB: u64 = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum S3Error {
    #[error("the bucket address cannot be used")]
    Bucket(#[source] rusty_s3::BucketError),
    #[error("the storage cannot be reached")]
    Request(#[source] reqwest::Error),
    #[error("the storage answered {status}: {body}")]
    Status { status: u16, body: String },
    #[error("the storage answered a body that cannot be read")]
    Response(#[source] BackendError),
    #[error("the storage could not delete {0}")]
    Delete(String),
    #[error("the storage answered no tag for a part")]
    NoTag,
}

#[derive(Debug, Clone)]
pub struct S3Settings {
    pub endpoint: Url,
    pub region: String,
    pub bucket: String,
    pub access_key: String,
    pub secret: String,
    pub session_token: Option<String>,
    pub path_style: bool,
}

#[derive(Debug, Clone)]
pub struct S3Blobs {
    bucket: Bucket,
    credentials: Credentials,
    client: Client,
}

impl S3Blobs {
    pub fn new(settings: S3Settings) -> Result<Self, S3Error> {
        let style = if settings.path_style {
            UrlStyle::Path
        } else {
            UrlStyle::VirtualHost
        };
        let bucket = Bucket::new(settings.endpoint, style, settings.bucket, settings.region)
            .map_err(S3Error::Bucket)?;
        Ok(Self {
            bucket,
            credentials: match settings.session_token {
                Some(token) => {
                    Credentials::new_with_token(settings.access_key, settings.secret, token)
                }
                None => Credentials::new(settings.access_key, settings.secret),
            },
            client: Client::new(),
        })
    }
}

async fn answered(
    operation: &'static str,
    key: &str,
    request: RequestBuilder,
) -> Result<Response, BlobError> {
    let started = Instant::now();
    match request.send().await {
        Ok(response) => {
            tracing::debug!(
                operation,
                key,
                status = response.status().as_u16(),
                seconds = started.elapsed().as_secs_f64(),
                "the storage answered"
            );
            Ok(response)
        }
        Err(error) => {
            let error = S3Error::Request(error.without_url());
            tracing::debug!(operation, key, error = %Chain(&error), "a storage request failed");
            Err(error.into())
        }
    }
}

impl From<S3Error> for BlobError {
    fn from(error: S3Error) -> Self {
        Self::Backend(BackendError::new(error))
    }
}

fn request(error: reqwest::Error) -> BlobError {
    S3Error::Request(error.without_url()).into()
}

async fn checked(response: Response) -> Result<Response, BlobError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    if status == StatusCode::NOT_FOUND {
        return Err(BlobError::NotFound);
    }
    let body = response.text().await.map_err(request)?;
    Err(S3Error::Status {
        status: status.as_u16(),
        body,
    }
    .into())
}

fn unreadable(error: impl Error + Send + Sync + 'static) -> BlobError {
    S3Error::Response(BackendError::new(error)).into()
}

#[async_trait]
impl BlobStore for S3Blobs {
    fn can_presign(&self) -> bool {
        true
    }

    fn limits(&self) -> Limits {
        Limits {
            min_part: 5 * MIB,
            max_parts: 10_000,
        }
    }

    async fn put(&self, key: &BlobKey, body: Body, size: u64) -> Result<(), BlobError> {
        let url = self
            .bucket
            .put_object(Some(&self.credentials), key.as_str())
            .sign(SIGNED_FOR);
        let outbound = self
            .client
            .put(url)
            .header(CONTENT_LENGTH, size)
            .body(reqwest::Body::wrap_stream(body));
        let response = answered("put", key.as_str(), outbound).await?;
        checked(response).await.map(drop)
    }

    async fn get(&self, key: &BlobKey) -> Result<Stored, BlobError> {
        let url = self
            .bucket
            .get_object(Some(&self.credentials), key.as_str())
            .sign(SIGNED_FOR);
        let response = checked(answered("get", key.as_str(), self.client.get(url)).await?).await?;
        let size = response.content_length().unwrap_or_default();
        let body: Body = Box::pin(
            response
                .bytes_stream()
                .map_err(|error| BodyError::new(error.without_url())),
        );
        Ok(Stored { body, size })
    }

    async fn delete(&self, keys: &[BlobKey]) -> Result<(), BlobError> {
        for batch in keys.chunks(DELETE_BATCH) {
            let objects: Vec<ObjectIdentifier> = batch
                .iter()
                .map(|key| ObjectIdentifier::new(key.as_str().to_owned()))
                .collect();
            let mut action = self
                .bucket
                .delete_objects(Some(&self.credentials), objects.iter());
            action.set_quiet(true);
            let url = action.sign(SIGNED_FOR);
            let (body, md5) = action.body_with_md5();
            let outbound = self.client.post(url).header("content-md5", md5).body(body);
            let response = answered("delete", &format!("{} files", batch.len()), outbound).await?;
            let text = checked(response).await?.text().await.map_err(request)?;
            let answer = DeleteObjectsResponse::parse(&text).map_err(unreadable)?;
            if let Some(error) = answer.errors.iter().find(|error| error.code != "NoSuchKey") {
                return Err(S3Error::Delete(format!(
                    "{}: {} {}",
                    error.key, error.code, error.message
                ))
                .into());
            }
        }
        Ok(())
    }

    async fn start_parts(&self, key: &BlobKey) -> Result<PartsId, BlobError> {
        let url = self
            .bucket
            .create_multipart_upload(Some(&self.credentials), key.as_str())
            .sign(SIGNED_FOR);
        let response =
            checked(answered("start parts", key.as_str(), self.client.post(url)).await?).await?;
        let text = response.text().await.map_err(request)?;
        let created = CreateMultipartUpload::parse_response(&text).map_err(unreadable)?;
        Ok(PartsId::new(created.upload_id().to_owned()))
    }

    async fn put_part(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        number: u32,
        body: Body,
        size: u64,
    ) -> Result<String, BlobError> {
        let url = self
            .bucket
            .upload_part(
                Some(&self.credentials),
                key.as_str(),
                part_number(number)?,
                parts.as_str(),
            )
            .sign(SIGNED_FOR);
        let outbound = self
            .client
            .put(url)
            .header(CONTENT_LENGTH, size)
            .body(reqwest::Body::wrap_stream(body));
        let response = answered("put part", key.as_str(), outbound).await?;
        let response = checked(response).await?;
        response
            .headers()
            .get(ETAG)
            .and_then(|tag| tag.to_str().ok())
            .map(ToOwned::to_owned)
            .ok_or_else(|| S3Error::NoTag.into())
    }

    async fn sent_parts(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        now: Timestamp,
    ) -> Result<Vec<SentPart>, BlobError> {
        let mut sent = Vec::new();
        let mut after = None;
        loop {
            let mut action =
                self.bucket
                    .list_parts(Some(&self.credentials), key.as_str(), parts.as_str());
            if let Some(after) = after {
                action.set_part_number_marker(after);
            }
            let listing = self.client.get(action.sign_with_time(SIGNED_FOR, &now));
            let response = checked(answered("list parts", key.as_str(), listing).await?).await?;
            let text = response.text().await.map_err(request)?;
            let page = ListParts::parse_response(&text).map_err(unreadable)?;
            sent.extend(page.parts.into_iter().map(|part| SentPart {
                part: CompletedPart {
                    number: u32::from(part.number),
                    etag: part.etag,
                },
                size: part.size,
            }));
            after = page.next_part_number_marker;
            if after.is_none() {
                return Ok(sent);
            }
        }
    }

    async fn complete_parts(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        completed: &[CompletedPart],
    ) -> Result<(), BlobError> {
        let ordered = ordered(completed)?;
        let action = self.bucket.complete_multipart_upload(
            Some(&self.credentials),
            key.as_str(),
            parts.as_str(),
            ordered.iter().map(|part| part.etag.as_str()),
        );
        let url = action.sign(SIGNED_FOR);
        let outbound = self.client.post(url).body(action.body());
        let response = answered("complete parts", key.as_str(), outbound).await?;
        let status = response.status();
        let text = response.text().await.map_err(request)?;
        if text.contains("<Code>InvalidPart</Code>")
            || text.contains("<Code>InvalidPartOrder</Code>")
        {
            return Err(BlobError::PartsIncomplete);
        }
        if !status.is_success() || text.contains("<Error>") {
            return Err(S3Error::Status {
                status: status.as_u16(),
                body: text,
            }
            .into());
        }
        Ok(())
    }

    async fn abort_parts(&self, key: &BlobKey, parts: &PartsId) -> Result<(), BlobError> {
        let url = self
            .bucket
            .abort_multipart_upload(Some(&self.credentials), key.as_str(), parts.as_str())
            .sign(SIGNED_FOR);
        match checked(answered("abort parts", key.as_str(), self.client.delete(url)).await?).await {
            Ok(_) | Err(BlobError::NotFound) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn presign_get(
        &self,
        key: &BlobKey,
        saved: &Saved,
        expires_at: Timestamp,
        now: Timestamp,
    ) -> Result<String, BlobError> {
        let mut action = self
            .bucket
            .get_object(Some(&self.credentials), key.as_str());
        let answered = action.query_mut();
        answered.insert("response-content-disposition", saved.disposition.as_str());
        answered.insert("response-content-type", saved.media_type.as_str());
        Ok(action
            .sign_with_time(lifetime(expires_at, now)?, &now)
            .into())
    }

    fn presign_part(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        number: u32,
        expires_at: Timestamp,
        now: Timestamp,
    ) -> Result<String, BlobError> {
        Ok(self
            .bucket
            .upload_part(
                Some(&self.credentials),
                key.as_str(),
                part_number(number)?,
                parts.as_str(),
            )
            .sign_with_time(lifetime(expires_at, now)?, &now)
            .into())
    }
}

#[cfg(test)]
mod tests;
