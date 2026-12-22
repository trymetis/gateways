use std::future::Future;
use std::pin::Pin;

use async_trait::async_trait;
use bytes::Bytes;
use jiff::{SignedDuration, Timestamp};

use crate::backend::BackendError;
use crate::subscription::SubscriptionUrl;

pub type Task = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundRequest {
    pub url: SubscriptionUrl,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    pub timeout: SignedDuration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutboundResponse {
    pub status: u16,
}

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("the request timed out")]
    Timeout,
    #[error("the request could not be delivered: {0}")]
    Unreachable(#[source] BackendError),
    #[error("no random bytes are available: {0}")]
    Random(#[source] BackendError),
}

#[must_use]
pub fn storable(at: Timestamp) -> Timestamp {
    Timestamp::from_microsecond(at.as_microsecond()).unwrap_or(at)
}

#[async_trait]
pub trait Platform: Send + Sync {
    fn now(&self) -> Timestamp;
    fn fill_random(&self, buffer: &mut [u8]) -> Result<(), PlatformError>;
    async fn post(&self, request: OutboundRequest) -> Result<OutboundResponse, PlatformError>;
    fn defer(&self, task: Task);
}

#[cfg(test)]
mod tests;
