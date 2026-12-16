use std::error::Error;
use std::fmt;
use std::pin::Pin;

use bytes::Bytes;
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

pub struct Blob {
    pub media_type: MediaType,
    pub size: Option<u64>,
    pub body: Body,
}

impl fmt::Debug for Blob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Blob")
            .field("media_type", &self.media_type)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
