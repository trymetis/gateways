use metis_gateway_macros::DebugCustom;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::platform::{
    OutboundRequest, OutboundResponse, Platform, PlatformError, Task, storable,
};
use reqwest::Client;

#[derive(DebugCustom)]
#[debug(name_only)]
pub struct LambdaPlatform {
    client: Client,
    deferred: Mutex<Vec<Task>>,
}

impl LambdaPlatform {
    pub const fn new(client: Client) -> Self {
        Self {
            client,
            deferred: Mutex::new(Vec::new()),
        }
    }

    fn take(&self) -> Vec<Task> {
        self.deferred.lock().map_or_else(
            |_| Vec::new(),
            |mut deferred| std::mem::take(&mut *deferred),
        )
    }

    pub async fn settle(&self) {
        loop {
            let tasks = self.take();
            if tasks.is_empty() {
                return;
            }
            for task in tasks {
                task.await;
            }
        }
    }
}

#[async_trait]
impl Platform for LambdaPlatform {
    fn now(&self) -> Timestamp {
        storable(Timestamp::now())
    }

    fn fill_random(&self, buffer: &mut [u8]) -> Result<(), PlatformError> {
        getrandom::fill(buffer).map_err(|error| PlatformError::Random(BackendError::new(error)))
    }

    async fn post(&self, request: OutboundRequest) -> Result<OutboundResponse, PlatformError> {
        let timeout = Duration::try_from(request.timeout).unwrap_or(Duration::ZERO);
        let mut outbound = self
            .client
            .post(request.url.as_str())
            .timeout(timeout)
            .body(request.body);
        for (name, value) in request.headers {
            outbound = outbound.header(name, value);
        }
        let response = outbound.send().await.map_err(|error| {
            if error.is_timeout() {
                PlatformError::Timeout
            } else {
                PlatformError::Unreachable(BackendError::new(error.without_url()))
            }
        })?;
        Ok(OutboundResponse {
            status: response.status().as_u16(),
        })
    }

    fn defer(&self, task: Task) {
        if let Ok(mut deferred) = self.deferred.lock() {
            deferred.push(task);
        }
    }
}
