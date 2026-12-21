use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::{Either, select};
use jiff::Timestamp;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::platform::{
    OutboundRequest, OutboundResponse, Platform, PlatformError, Task,
};
use worker::js_sys::Uint8Array;
use worker::send::SendFuture;
use worker::{AbortController, Context, Date, Delay, Fetch, Headers, Method, Request, RequestInit};

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("{0}")]
    Worker(String),
}

fn unreachable(error: &worker::Error) -> PlatformError {
    PlatformError::Unreachable(BackendError::new(FetchError::Worker(error.to_string())))
}

#[derive(Debug, Clone)]
pub struct WorkerPlatform {
    context: Arc<Context>,
}

impl WorkerPlatform {
    pub const fn new(context: Arc<Context>) -> Self {
        Self { context }
    }
}

fn post(
    request: OutboundRequest,
) -> SendFuture<impl Future<Output = Result<OutboundResponse, PlatformError>>> {
    SendFuture::new(async move {
        let headers = Headers::new();
        for (name, value) in &request.headers {
            headers
                .set(name, value)
                .map_err(|error| unreachable(&error))?;
        }
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(Uint8Array::from(request.body.as_ref()).into()));
        let outbound = Request::new_with_init(request.url.as_str(), &init)
            .map_err(|error| unreachable(&error))?;
        let controller = AbortController::default();
        let signal = controller.signal();
        let timeout = Duration::try_from(request.timeout).unwrap_or(Duration::ZERO);
        let fetcher = Fetch::Request(outbound);
        let fetch = pin!(fetcher.send_with_signal(&signal));
        let delay = pin!(Delay::from(timeout));
        match select(fetch, delay).await {
            Either::Left((response, _)) => Ok(OutboundResponse {
                status: response.map_err(|error| unreachable(&error))?.status_code(),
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
        self.context.wait_until(task);
    }
}
