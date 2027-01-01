use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::body::Body as HttpBody;
use axum::http::HeaderMap;
use axum::http::header::CONTENT_LENGTH;
use futures_util::StreamExt;
use metis_gateway_contract::body::{Body, BodyError};

use crate::error::ApiError;
use crate::gateway::Gateway;

const TOO_LARGE: &str = "the part is larger than the gateway accepts";

pub struct Part {
    pub body: Body,
    pub exceeded: Exceeded,
}

#[derive(Debug, Clone, Default)]
pub struct Exceeded(Arc<AtomicBool>);

impl Exceeded {
    pub fn check(&self) -> Result<(), ApiError> {
        if self.0.load(Ordering::Relaxed) {
            return Err(ApiError::too_large(TOO_LARGE));
        }
        Ok(())
    }
}

pub fn part(gateway: &Gateway, headers: &HeaderMap, body: HttpBody) -> Result<Part, ApiError> {
    let limit = u64::try_from(gateway.settings.max_body_bytes).unwrap_or(u64::MAX);
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_some_and(|length| length > limit) {
        return Err(ApiError::too_large(TOO_LARGE));
    }
    let mut seen = 0_u64;
    let exceeded = Exceeded::default();
    let over = exceeded.clone();
    let body = body
        .into_data_stream()
        .map(move |chunk| {
            let chunk = chunk.map_err(BodyError::new)?;
            seen = seen.saturating_add(u64::try_from(chunk.len()).unwrap_or(u64::MAX));
            if seen > limit {
                over.0.store(true, Ordering::Relaxed);
                Err(BodyError::new(TOO_LARGE))
            } else {
                Ok(chunk)
            }
        })
        .boxed();
    Ok(Part { body, exceeded })
}
