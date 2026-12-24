use std::pin::pin;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::{Either, select};
use jiff::Timestamp;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::platform::{
    OutboundRequest, OutboundResponse, Platform, PlatformError, Task,
};
use worker::js_sys::Uint8Array;
use worker::send::{SendFuture, SendWrapper};
use worker::{
    AbortController, Context, Date, Delay, Fetch, Headers, Method, Request, RequestInit,
    ScheduleContext,
};

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("{0}")]
    Worker(String),
}

impl From<worker::Error> for FetchError {
    fn from(error: worker::Error) -> Self {
        Self::Worker(error.to_string())
    }
}

impl From<FetchError> for PlatformError {
    fn from(error: FetchError) -> Self {
        Self::Unreachable(BackendError::new(error))
    }
}

#[derive(Debug)]
pub enum Lifetime {
    Event(Context),
    Schedule(SendWrapper<ScheduleContext>),
}

#[derive(Debug)]
pub struct WorkerPlatform {
    lifetime: Lifetime,
}

impl WorkerPlatform {
    pub const fn new(lifetime: Lifetime) -> Self {
        Self { lifetime }
    }
}

fn post(
    request: OutboundRequest,
) -> SendFuture<impl Future<Output = Result<OutboundResponse, PlatformError>>> {
    SendFuture::new(async move {
        let headers = Headers::new();
        for (name, value) in &request.headers {
            headers.set(name, value).map_err(FetchError::from)?;
        }
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(Uint8Array::from(request.body.as_ref()).into()));
        let outbound =
            Request::new_with_init(request.url.as_str(), &init).map_err(FetchError::from)?;
        let controller = AbortController::default();
        let signal = controller.signal();
        let timeout = Duration::try_from(request.timeout).unwrap_or(Duration::ZERO);
        let fetcher = Fetch::Request(outbound);
        let fetch = pin!(fetcher.send_with_signal(&signal));
        let delay = pin!(Delay::from(timeout));
        match select(fetch, delay).await {
            Either::Left((response, _)) => Ok(OutboundResponse {
                status: response.map_err(FetchError::from)?.status_code(),
            }),
            Either::Right(((), _)) => {
                controller.abort();
                Err(PlatformError::Timeout)
            }
        }
    })
}

#[async_trait]
impl Platform for WorkerPlatform {
    fn now(&self) -> Timestamp {
        i64::try_from(Date::now().as_millis())
            .ok()
            .and_then(|millis| Timestamp::from_millisecond(millis).ok())
            .unwrap_or(Timestamp::UNIX_EPOCH)
    }

    fn fill_random(&self, buffer: &mut [u8]) -> Result<(), PlatformError> {
        getrandom::fill(buffer).map_err(|error| PlatformError::Random(BackendError::new(error)))
    }

    async fn post(&self, request: OutboundRequest) -> Result<OutboundResponse, PlatformError> {
        post(request).await
    }

    fn defer(&self, task: Task) {
        match &self.lifetime {
            Lifetime::Event(context) => context.wait_until(task),
            Lifetime::Schedule(context) => context.0.wait_until(task),
        }
    }
}
