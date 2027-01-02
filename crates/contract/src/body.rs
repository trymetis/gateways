use metis_gateway_macros::DebugCustom;
use std::error::Error;
use std::future::poll_fn;
use std::pin::Pin;

use bytes::{Bytes, BytesMut};
use futures_core::Stream;

use crate::checked::checked_string;

pub const MAX_MEDIA_TYPE_BYTES: usize = 255;

pub type Body = Pin<Box<dyn Stream<Item = Result<Bytes, BodyError>> + Send>>;

#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct BodyError(Box<dyn Error + Send + Sync>);

impl BodyError {
    pub fn new(error: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self(error.into())
    }
}

pub async fn collect(mut body: Body, size: Option<u64>) -> Result<Bytes, BodyError> {
    let Some(first) = poll_fn(|context| body.as_mut().poll_next(context)).await else {
        return Ok(Bytes::new());
    };
    let first = first?;
    let Some(second) = poll_fn(|context| body.as_mut().poll_next(context)).await else {
        return Ok(first);
    };
    let size = size.and_then(|size| usize::try_from(size).ok());
    let mut all = BytesMut::with_capacity(size.unwrap_or_default());
    all.extend_from_slice(&first);
    all.extend_from_slice(&second?);
    while let Some(chunk) = poll_fn(|context| body.as_mut().poll_next(context)).await {
        all.extend_from_slice(&chunk?);
    }
    Ok(all.freeze())
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "a media type is type/subtype with optional parameters, in at most {MAX_MEDIA_TYPE_BYTES} bytes"
)]
pub struct MediaTypeError;

fn check_media_type(value: String) -> Result<String, MediaTypeError> {
    if value.len() > MAX_MEDIA_TYPE_BYTES {
        return Err(MediaTypeError);
    }
    let media_type: mime::Mime = value.parse().map_err(|_| MediaTypeError)?;
    if media_type.subtype().as_str().is_empty() {
        return Err(MediaTypeError);
    }
    if media_type.as_ref() == value {
        return Ok(value);
    }
    Ok(media_type.as_ref().to_owned())
}

checked_string!(MediaType, MediaTypeError, check_media_type);

impl MediaType {
    #[must_use]
    pub fn unknown() -> Self {
        Self("application/octet-stream".to_owned())
    }
}

#[derive(DebugCustom)]
pub struct Blob {
    pub media_type: MediaType,
    pub size: Option<u64>,
    #[debug(skip)]
    pub body: Body,
}

#[cfg(test)]
mod tests;
