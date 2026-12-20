use std::time::Duration;

use async_trait::async_trait;
use futures_util::TryStreamExt;
use jiff::Timestamp;
use metis_gateway_blob::{
    BlobError, BlobKey, BlobStore, Limits, PartsId, Presigned, Stored, lifetime, ordered,
};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::body::{Body, BodyError};
use metis_gateway_contract::drive::CompletedPart;
use reqwest::header::{CONTENT_LENGTH, ETAG};
use reqwest::{Client, Response, StatusCode};
use rusty_s3::actions::{CreateMultipartUpload, DeleteObjectsResponse, ObjectIdentifier};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use url::Url;

const SIGNED_FOR: Duration = Duration::from_mins(15);
const DELETE_BATCH: usize = 1000;
const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum S3Error {
    #[error("the bucket address cannot be used")]
    Bucket(#[source] rusty_s3::BucketError),
    #[error("the storage cannot be reached")]
    Request(#[source] reqwest::Error),
    #[error("the storage answered {status}: {body}")]
    Status { status: u16, body: String },
    #[error("the storage answered a body that cannot be read: {0}")]
    Response(String),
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

fn failure(error: S3Error) -> BlobError {
    BlobError::Backend(BackendError::new(error))
}

fn request(error: reqwest::Error) -> BlobError {
    failure(S3Error::Request(error))
}

fn part_number(number: u32) -> Result<u16, BlobError> {
    u16::try_from(number).map_err(|_| BlobError::PartsIncomplete)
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
    Err(failure(S3Error::Status {
        status: status.as_u16(),
        body,
    }))
}

fn unreadable(error: impl std::fmt::Display) -> BlobError {
    failure(S3Error::Response(error.to_string()))
}

#[async_trait]
impl BlobStore for S3Blobs {
    fn can_presign(&self) -> bool {
        true
    }

    fn limits(&self) -> Limits {
        Limits {
            max_single: 5 * GIB,
            min_part: 5 * MIB,
            max_parts: 10_000,
        }
    }

    async fn put(&self, key: &BlobKey, body: Body, size: u64) -> Result<(), BlobError> {
        let url = self
            .bucket
            .put_object(Some(&self.credentials), key.as_str())
            .sign(SIGNED_FOR);
        let response = self
            .client
            .put(url)
            .header(CONTENT_LENGTH, size)
            .body(reqwest::Body::wrap_stream(body))
            .send()
            .await
            .map_err(request)?;
        checked(response).await.map(drop)
    }

    async fn get(&self, key: &BlobKey) -> Result<Stored, BlobError> {
        let url = self
            .bucket
            .get_object(Some(&self.credentials), key.as_str())
            .sign(SIGNED_FOR);
        let response = checked(self.client.get(url).send().await.map_err(request)?).await?;
        let size = response.content_length().unwrap_or_default();
        let body: Body = Box::pin(response.bytes_stream().map_err(BodyError::new));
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
            let response = self
                .client
                .post(url)
                .header("content-md5", md5)
                .body(body)
                .send()
                .await
                .map_err(request)?;
            let text = checked(response).await?.text().await.map_err(request)?;
            let answer = DeleteObjectsResponse::parse(&text).map_err(unreadable)?;
            if let Some(error) = answer.errors.iter().find(|error| error.code != "NoSuchKey") {
                return Err(failure(S3Error::Delete(format!(
                    "{}: {} {}",
                    error.key, error.code, error.message
                ))));
            }
        }
        Ok(())
    }

    async fn start_parts(&self, key: &BlobKey) -> Result<PartsId, BlobError> {
        let url = self
            .bucket
            .create_multipart_upload(Some(&self.credentials), key.as_str())
            .sign(SIGNED_FOR);
        let response = checked(self.client.post(url).send().await.map_err(request)?).await?;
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
        let response = self
            .client
            .put(url)
            .header(CONTENT_LENGTH, size)
            .body(reqwest::Body::wrap_stream(body))
            .send()
            .await
            .map_err(request)?;
        let response = checked(response).await?;
        response
            .headers()
            .get(ETAG)
            .and_then(|tag| tag.to_str().ok())
            .map(ToOwned::to_owned)
            .ok_or_else(|| failure(S3Error::NoTag))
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
        let response = self
            .client
            .post(url)
            .body(action.body())
            .send()
            .await
            .map_err(request)?;
        let status = response.status();
        let text = response.text().await.map_err(request)?;
        if text.contains("<Code>InvalidPart</Code>")
            || text.contains("<Code>InvalidPartOrder</Code>")
        {
            return Err(BlobError::PartsIncomplete);
        }
        if !status.is_success() || text.contains("<Error>") {
            return Err(failure(S3Error::Status {
                status: status.as_u16(),
                body: text,
            }));
        }
        Ok(())
    }

    async fn abort_parts(&self, key: &BlobKey, parts: &PartsId) -> Result<(), BlobError> {
        let url = self
            .bucket
            .abort_multipart_upload(Some(&self.credentials), key.as_str(), parts.as_str())
            .sign(SIGNED_FOR);
        match checked(self.client.delete(url).send().await.map_err(request)?).await {
            Ok(_) | Err(BlobError::NotFound) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn presign_get(
        &self,
        key: &BlobKey,
        expires_at: Timestamp,
        now: Timestamp,
    ) -> Result<String, BlobError> {
        Ok(self
            .bucket
            .get_object(Some(&self.credentials), key.as_str())
            .sign_with_time(lifetime(expires_at, now)?, &now)
            .into())
    }

    fn presign_put(
        &self,
        key: &BlobKey,
        _size: u64,
        expires_at: Timestamp,
        now: Timestamp,
    ) -> Result<Presigned, BlobError> {
        let url = self
            .bucket
            .put_object(Some(&self.credentials), key.as_str())
            .sign_with_time(lifetime(expires_at, now)?, &now);
        Ok(Presigned {
            url: url.into(),
            headers: Vec::new(),
        })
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
