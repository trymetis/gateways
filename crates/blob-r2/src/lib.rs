use metis_gateway_macros::DebugCustom;
use std::pin::Pin;
use std::task::{Context, Poll};

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use jiff::Timestamp;
use metis_gateway_blob::{
    BlobError, BlobKey, BlobStore, Limits, PartsId, Presigned, Stored, lifetime, logged, ordered,
};
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::body::{Body, BodyError};
use metis_gateway_contract::drive::CompletedPart;
use rusty_s3::{Credentials, S3Action, UrlStyle};
use url::Url;
use worker::send::{SendFuture, SendWrapper};
use worker::{Bucket, ByteStream, Data, FixedLengthStream, UploadedPart};

const DELETE_BATCH: usize = 1000;
const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum R2Error {
    #[error("the R2 address cannot be used")]
    Address(#[source] url::ParseError),
    #[error("the R2 bucket cannot be used")]
    Bucket(#[source] rusty_s3::BucketError),
    #[error("{0}")]
    R2(String),
}

#[derive(Debug, Clone)]
pub struct R2Signer {
    pub account_id: String,
    pub bucket: String,
    pub access_key: String,
    pub secret: String,
}

#[derive(Debug)]
struct Signer {
    bucket: rusty_s3::Bucket,
    credentials: Credentials,
}

#[derive(DebugCustom)]
pub struct R2Blobs {
    #[debug(skip)]
    bucket: SendWrapper<Bucket>,
    signer: Option<Signer>,
}

impl R2Blobs {
    pub fn new(bucket: Bucket, signer: Option<R2Signer>) -> Result<Self, R2Error> {
        let signer = signer
            .map(|signer| {
                let endpoint = Url::parse(&format!(
                    "https://{}.r2.cloudflarestorage.com",
                    signer.account_id
                ))
                .map_err(R2Error::Address)?;
                let bucket = rusty_s3::Bucket::new(endpoint, UrlStyle::Path, signer.bucket, "auto")
                    .map_err(R2Error::Bucket)?;
                Ok(Signer {
                    bucket,
                    credentials: Credentials::new(signer.access_key, signer.secret),
                })
            })
            .transpose()?;
        Ok(Self {
            bucket: SendWrapper(bucket),
            signer,
        })
    }

    fn signer(&self) -> Result<&Signer, BlobError> {
        self.signer.as_ref().ok_or(BlobError::NoLinks)
    }
}

fn failure(error: &worker::Error) -> BlobError {
    BlobError::Backend(BackendError::new(R2Error::R2(error.to_string())))
}

fn part_number(number: u32) -> Result<u16, BlobError> {
    u16::try_from(number).map_err(|_| BlobError::PartsIncomplete)
}

fn data(body: Body, size: u64) -> Data {
    let chunks = body.map(|chunk| {
        chunk
            .map(|bytes| bytes.to_vec())
            .map_err(|error| worker::Error::RustError(Chain(&error).to_string()))
    });
    Data::Stream(FixedLengthStream::wrap(chunks, size))
}

struct R2Stream(SendWrapper<Pin<Box<ByteStream>>>);

impl Stream for R2Stream {
    type Item = Result<Bytes, BodyError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.0.as_mut().poll_next(cx).map(|item| {
            item.map(|chunk| {
                chunk
                    .map(Bytes::from)
                    .map_err(|error| BodyError::new(error.to_string()))
            })
        })
    }
}

#[async_trait]
impl BlobStore for R2Blobs {
    fn can_presign(&self) -> bool {
        self.signer.is_some()
    }

    fn limits(&self) -> Limits {
        Limits {
            max_single: 5 * GIB,
            min_part: 5 * MIB,
            max_parts: 10_000,
        }
    }

    async fn put(&self, key: &BlobKey, body: Body, size: u64) -> Result<(), BlobError> {
        let data = SendWrapper(data(body, size));
        let answer = SendFuture::new(async move {
            self.bucket
                .0
                .put(key.as_str(), data.0)
                .execute()
                .await
                .map(drop)
                .map_err(|error| failure(&error))
        })
        .await;
        logged("put", key, answer)
    }

    async fn get(&self, key: &BlobKey) -> Result<Stored, BlobError> {
        let answer = SendFuture::new(async move {
            let object = self
                .bucket
                .0
                .get(key.as_str())
                .execute()
                .await
                .map_err(|error| failure(&error))?
                .ok_or(BlobError::NotFound)?;
            let size = object.size();
            let stream = object
                .body()
                .ok_or(BlobError::NotFound)?
                .stream()
                .map_err(|error| failure(&error))?;
            let body: Body = Box::pin(R2Stream(SendWrapper(Box::pin(stream))));
            Ok(Stored { body, size })
        })
        .await;
        logged("get", key, answer)
    }

    async fn delete(&self, keys: &[BlobKey]) -> Result<(), BlobError> {
        for batch in keys.chunks(DELETE_BATCH) {
            let names: Vec<String> = batch.iter().map(|key| key.as_str().to_owned()).collect();
            SendFuture::new(self.bucket.0.delete_multiple(names))
                .await
                .map_err(|error| failure(&error))?;
            tracing::debug!(files = batch.len(), "the storage deleted files");
        }
        Ok(())
    }

    async fn start_parts(&self, key: &BlobKey) -> Result<PartsId, BlobError> {
        let answer = SendFuture::new(async move {
            let upload = self
                .bucket
                .0
                .create_multipart_upload(key.as_str())
                .execute()
                .await
                .map_err(|error| failure(&error))?;
            Ok(PartsId::new(upload.upload_id().await))
        })
        .await;
        logged("start parts", key, answer)
    }

    async fn put_part(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        number: u32,
        body: Body,
        size: u64,
    ) -> Result<String, BlobError> {
        let number = part_number(number)?;
        let data = SendWrapper(data(body, size));
        let answer = SendFuture::new(async move {
            let upload = self
                .bucket
                .0
                .resume_multipart_upload(key.as_str(), parts.as_str())
                .map_err(|error| failure(&error))?;
            let part = upload
                .upload_part(number, data.0)
                .await
                .map_err(|error| failure(&error))?;
            Ok(part.etag())
        })
        .await;
        logged("put part", key, answer)
    }

    async fn complete_parts(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        completed: &[CompletedPart],
    ) -> Result<(), BlobError> {
        let uploaded = ordered(completed)?
            .into_iter()
            .map(|part| Ok((part_number(part.number)?, part.etag.clone())))
            .collect::<Result<Vec<_>, BlobError>>()?;
        let answer = SendFuture::new(async move {
            let upload = self
                .bucket
                .0
                .resume_multipart_upload(key.as_str(), parts.as_str())
                .map_err(|error| failure(&error))?;
            upload
                .complete(
                    uploaded
                        .into_iter()
                        .map(|(number, etag)| UploadedPart::new(number, etag)),
                )
                .await
                .map(drop)
                .map_err(|error| failure(&error))
        })
        .await;
        logged("complete parts", key, answer)
    }

    async fn abort_parts(&self, key: &BlobKey, parts: &PartsId) -> Result<(), BlobError> {
        let answer = SendFuture::new(async move {
            let upload = self
                .bucket
                .0
                .resume_multipart_upload(key.as_str(), parts.as_str())
                .map_err(|error| failure(&error))?;
            upload.abort().await.map_err(|error| failure(&error))
        })
        .await;
        logged("abort parts", key, answer)
    }

    fn presign_get(
        &self,
        key: &BlobKey,
        expires_at: Timestamp,
        now: Timestamp,
    ) -> Result<String, BlobError> {
        let signer = self.signer()?;
        Ok(signer
            .bucket
            .get_object(Some(&signer.credentials), key.as_str())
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
        let signer = self.signer()?;
        let url = signer
            .bucket
            .put_object(Some(&signer.credentials), key.as_str())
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
        let signer = self.signer()?;
        Ok(signer
            .bucket
            .upload_part(
                Some(&signer.credentials),
                key.as_str(),
                part_number(number)?,
                parts.as_str(),
            )
            .sign_with_time(lifetime(expires_at, now)?, &now)
            .into())
    }
}
