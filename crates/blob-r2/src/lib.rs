use metis_gateway_macros::DebugCustom;
use std::future::ready;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::{StreamExt, TryStreamExt, stream};
use jiff::Timestamp;
use metis_gateway_blob::{
    BlobError, BlobKey, BlobStore, CompletedPart, Limits, PartsId, Saved, SentPart, Stored,
    lifetime, logged, ordered, part_number,
};
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::body::{Body, BodyError};
use rusty_s3::actions::{ListParts, ListPartsResponse};
use rusty_s3::{Credentials, S3Action, UrlStyle};
use url::Url;
use worker::send::{SendFuture, SendWrapper};
use worker::{Bucket, Data, Fetch, FixedLengthStream, ResponseBody, UploadedPart};

mod chunks;

pub use chunks::Chunks;

const DELETE_BATCH: usize = 1000;
const NO_SUCH_UPLOAD: &str = "(10024)";
const SIGNED_FOR: Duration = Duration::from_mins(5);
const MIB: u64 = 1024 * 1024;
const PIECE_BYTES: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum R2Error {
    #[error("the R2 bucket cannot be used")]
    Bucket(#[source] rusty_s3::BucketError),
    #[error("{0}")]
    R2(String),
    #[error("R2 answered {0} when asked for the parts of an upload")]
    Status(u16),
    #[error("R2's list of parts cannot be read")]
    Parts(#[source] BackendError),
}

#[derive(Debug, Clone)]
pub struct R2Signer {
    pub endpoint: Url,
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
                let bucket =
                    rusty_s3::Bucket::new(signer.endpoint, UrlStyle::Path, signer.bucket, "auto")
                        .map_err(R2Error::Bucket)?;
                Ok::<_, R2Error>(Signer {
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

impl From<worker::Error> for R2Error {
    fn from(error: worker::Error) -> Self {
        Self::R2(error.to_string())
    }
}

impl From<R2Error> for BlobError {
    fn from(error: R2Error) -> Self {
        Self::Backend(BackendError::new(error))
    }
}

fn data(body: Body, size: u64) -> Data {
    let pieces = body.flat_map(|chunk| match chunk {
        Ok(bytes) => {
            let starts = (0..bytes.len()).step_by(PIECE_BYTES);
            stream::iter(starts.map(move |start| {
                let end = bytes.len().min(start + PIECE_BYTES);
                Ok(bytes.slice(start..end))
            }))
            .left_stream()
        }
        Err(error) => stream::once(ready(Err(error))).right_stream(),
    });
    let chunks = pieces.map(|piece| {
        piece
            .map(|bytes| bytes.to_vec())
            .map_err(|error| worker::Error::RustError(Chain(&error).to_string()))
    });
    Data::Stream(FixedLengthStream::wrap(chunks, size))
}

fn listed(url: Url) -> SendFuture<impl Future<Output = Result<ListPartsResponse, BlobError>>> {
    SendFuture::new(async move {
        let mut answer = Fetch::Url(url).send().await.map_err(R2Error::from)?;
        match answer.status_code() {
            200 => {}
            404 => return Err(BlobError::NotFound),
            status => return Err(R2Error::Status(status).into()),
        }
        let text = answer.text().await.map_err(R2Error::from)?;
        let page = ListParts::parse_response(&text)
            .map_err(|error| R2Error::Parts(BackendError::new(error)))?;
        Ok(page)
    })
}

#[async_trait]
impl BlobStore for R2Blobs {
    fn can_presign(&self) -> bool {
        self.signer.is_some()
    }

    fn limits(&self) -> Limits {
        Limits {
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
                .map_err(R2Error::from)?;
            Ok(())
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
                .map_err(R2Error::from)?
                .ok_or(BlobError::NotFound)?;
            let size = object.size();
            let content = object.body().ok_or(BlobError::NotFound)?;
            let body: Body = match content.response_body().map_err(R2Error::from)? {
                ResponseBody::Stream(stream) => {
                    let chunks = Chunks::of(&stream, Some(size)).map_err(R2Error::from)?;
                    Box::pin(chunks.map_err(|error| BodyError::new(error.to_string())))
                }
                ResponseBody::Body(bytes) => Box::pin(stream::once(ready(Ok(Bytes::from(bytes))))),
                ResponseBody::Empty => Box::pin(stream::empty()),
            };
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
                .map_err(R2Error::from)?;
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
                .map_err(R2Error::from)?;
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
                .map_err(R2Error::from)?;
            let part = upload
                .upload_part(number, data.0)
                .await
                .map_err(R2Error::from)?;
            Ok(part.etag())
        })
        .await;
        logged("put part", key, answer)
    }

    async fn sent_parts(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        now: Timestamp,
    ) -> Result<Vec<SentPart>, BlobError> {
        let signer = self.signer()?;
        let answer = SendFuture::new(async move {
            let mut sent = Vec::new();
            let mut after = None;
            loop {
                let mut action = signer.bucket.list_parts(
                    Some(&signer.credentials),
                    key.as_str(),
                    parts.as_str(),
                );
                if let Some(after) = after {
                    action.set_part_number_marker(after);
                }
                let page = listed(action.sign_with_time(SIGNED_FOR, &now)).await?;
                sent.extend(page.parts.into_iter().map(|part| SentPart {
                    part: CompletedPart {
                        number: u32::from(part.number),
                        etag: part.etag.trim_matches('"').to_owned(),
                    },
                    size: part.size,
                }));
                after = page.next_part_number_marker;
                if after.is_none() {
                    return Ok(sent);
                }
            }
        })
        .await;
        logged("list parts", key, answer)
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
                .map_err(R2Error::from)?;
            upload
                .complete(
                    uploaded
                        .into_iter()
                        .map(|(number, etag)| UploadedPart::new(number, etag)),
                )
                .await
                .map_err(R2Error::from)?;
            Ok(())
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
                .map_err(R2Error::from)?;
            match upload.abort().await {
                Err(error) if !error.to_string().contains(NO_SUCH_UPLOAD) => {
                    Err(R2Error::from(error).into())
                }
                _ => Ok(()),
            }
        })
        .await;
        logged("abort parts", key, answer)
    }

    fn presign_get(
        &self,
        key: &BlobKey,
        saved: &Saved,
        expires_at: Timestamp,
        now: Timestamp,
    ) -> Result<String, BlobError> {
        let signer = self.signer()?;
        let mut action = signer
            .bucket
            .get_object(Some(&signer.credentials), key.as_str());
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
