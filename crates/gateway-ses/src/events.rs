use metis_gateway_macros::DebugCustom;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;

use aws_sdk_s3::Client;
use axum::Router;
use axum::body::BodyDataStream;
use axum::http::header::SET_COOKIE;
use jiff::Timestamp;
use lambda_http::request::LambdaRequest;
use lambda_runtime::{
    FunctionResponse, LambdaEvent, MetadataPrelude, Service as _, StreamResponse,
};
use metis_gateway_api::{
    Gateway, Incoming, IngestError, SweepError, Verdict, ingest, sweep, unstored,
};
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::id::{AccountId, IdError};
use metis_gateway_contract::mail::{Delivery, DeliveryStatus, MailError};
use serde::Deserialize;
use serde_json::Value;

use crate::platform::LambdaPlatform;

const SCHEDULE_TYPE: &str = "Scheduled Event";
const SCHEDULE_SOURCES: [&str; 2] = ["aws.scheduler", "aws.events"];
const SES_SOURCE: &str = "aws:ses";
const SNS_SOURCE: &str = "aws:sns";
const ACCOUNT_TAG: &str = "account";
const FAILED: &str = "FAIL";

#[derive(Debug, thiserror::Error)]
pub enum EventError {
    #[error(transparent)]
    Sweep(SweepError),
    #[error("the event cannot be read: {0}")]
    Shape(#[from] serde_json::Error),
    #[error("the received message cannot be read from S3")]
    Inbound(#[source] BackendError),
    #[error("the received message cannot be deleted from S3")]
    Forget(#[source] BackendError),
    #[error(transparent)]
    Ingest(#[from] IngestError),
    #[error(transparent)]
    Mail(#[from] MailError),
    #[error("the event's account tag is not an id: {0}")]
    Account(#[from] IdError),
    #[error("this gateway does not serve mail")]
    NoMail,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SesEvent {
    records: Vec<SesRecord>,
}

#[derive(Debug, Deserialize)]
struct SesRecord {
    ses: Ses,
}

#[derive(Debug, Deserialize)]
struct Ses {
    mail: SesMail,
    receipt: SesReceipt,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SesMail {
    message_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SesReceipt {
    recipients: Vec<String>,
    spam_verdict: Option<SesVerdict>,
    virus_verdict: Option<SesVerdict>,
    dmarc_verdict: Option<SesVerdict>,
}

#[derive(Debug, Deserialize)]
struct SesVerdict {
    status: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SnsEvent {
    records: Vec<SnsRecord>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SnsRecord {
    sns: SnsMessage,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SnsMessage {
    message: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendingEvent {
    #[serde(alias = "notificationType")]
    event_type: String,
    mail: SentMail,
    bounce: Option<Bounce>,
    delivery: Option<Stamped>,
    delivery_delay: Option<DeliveryDelay>,
    reject: Option<Reject>,
    rendering_failure: Option<RenderingFailure>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SentMail {
    message_id: String,
    timestamp: Option<String>,
    #[serde(default)]
    tags: HashMap<String, Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct Stamped {
    timestamp: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bounce {
    #[serde(rename = "bounceType")]
    kind: Option<String>,
    #[serde(default)]
    bounced_recipients: Vec<BouncedRecipient>,
    timestamp: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BouncedRecipient {
    diagnostic_code: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeliveryDelay {
    delay_type: Option<String>,
    timestamp: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Reject {
    reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenderingFailure {
    error_message: Option<String>,
}

impl SendingEvent {
    fn status(&self) -> Option<DeliveryStatus> {
        match self.event_type.as_str() {
            "Send" => Some(DeliveryStatus::Sent),
            "Delivery" => Some(DeliveryStatus::Delivered),
            "DeliveryDelay" => Some(DeliveryStatus::Deferred),
            "Bounce" => Some(DeliveryStatus::Bounced),
            "Reject" | "Rendering Failure" => Some(DeliveryStatus::Failed),
            _ => None,
        }
    }

    fn detail(&self) -> Option<String> {
        self.bounce
            .as_ref()
            .and_then(|bounce| {
                bounce
                    .bounced_recipients
                    .iter()
                    .find_map(|recipient| recipient.diagnostic_code.clone())
                    .or_else(|| bounce.kind.clone())
            })
            .or_else(|| {
                self.delivery_delay
                    .as_ref()
                    .and_then(|delay| delay.delay_type.clone())
            })
            .or_else(|| {
                self.reject
                    .as_ref()
                    .and_then(|reject| reject.reason.clone())
            })
            .or_else(|| {
                self.rendering_failure
                    .as_ref()
                    .and_then(|failure| failure.error_message.clone())
            })
    }

    fn at(&self) -> Option<Timestamp> {
        [
            self.bounce
                .as_ref()
                .and_then(|bounce| bounce.timestamp.as_ref()),
            self.delivery
                .as_ref()
                .and_then(|delivery| delivery.timestamp.as_ref()),
            self.delivery_delay
                .as_ref()
                .and_then(|delay| delay.timestamp.as_ref()),
            self.mail.timestamp.as_ref(),
        ]
        .into_iter()
        .flatten()
        .find_map(|text| text.parse().ok())
    }
}

fn failed(verdict: Option<&SesVerdict>) -> bool {
    verdict.is_some_and(|verdict| verdict.status.eq_ignore_ascii_case(FAILED))
}

fn source(payload: &Value) -> Option<&str> {
    let record = payload.get("Records")?.get(0)?;
    record
        .get("eventSource")
        .or_else(|| record.get("EventSource"))?
        .as_str()
}

fn is_schedule(payload: &Value) -> bool {
    let text = |name: &str| payload.get(name).and_then(Value::as_str);
    text("detail-type") == Some(SCHEDULE_TYPE)
        && text("source").is_some_and(|source| SCHEDULE_SOURCES.contains(&source))
}

#[derive(Clone, DebugCustom)]
pub struct Events {
    #[debug(skip)]
    gateway: Arc<Gateway>,
    #[debug(skip)]
    platform: Arc<LambdaPlatform>,
    #[debug(skip)]
    router: Router,
    #[debug(skip)]
    s3: Client,
    bucket: String,
    prefix: String,
}

pub type Answer = FunctionResponse<Value, BodyDataStream>;

fn streamed(response: axum::response::Response) -> Answer {
    let (parts, body) = response.into_parts();
    let mut headers = parts.headers;
    let cookies = headers
        .get_all(SET_COOKIE)
        .iter()
        .map(|cookie| String::from_utf8_lossy(cookie.as_bytes()).into_owned())
        .collect();
    headers.remove(SET_COOKIE);
    FunctionResponse::StreamingResponse(StreamResponse {
        metadata_prelude: MetadataPrelude {
            status_code: parts.status,
            headers,
            cookies,
        },
        stream: body.into_data_stream(),
    })
}

impl Events {
    pub const fn new(
        gateway: Arc<Gateway>,
        platform: Arc<LambdaPlatform>,
        router: Router,
        s3: Client,
        bucket: String,
        prefix: String,
    ) -> Self {
        Self {
            gateway,
            platform,
            router,
            s3,
            bucket,
            prefix,
        }
    }

    pub async fn handle(self, event: LambdaEvent<Value>) -> Result<Answer, lambda_runtime::Error> {
        let answer = match source(&event.payload) {
            Some(SES_SOURCE) => self
                .received(event.payload)
                .await
                .map(|()| FunctionResponse::BufferedResponse(Value::Null)),
            Some(SNS_SOURCE) => self
                .delivered(event.payload)
                .await
                .map(|()| FunctionResponse::BufferedResponse(Value::Null)),
            _ if is_schedule(&event.payload) => sweep(&self.gateway)
                .await
                .map(|()| FunctionResponse::BufferedResponse(Value::Null))
                .map_err(EventError::Sweep),
            _ => {
                let request: LambdaRequest = serde_json::from_value(event.payload)?;
                let request: lambda_http::Request = request.into();
                let Ok(response) = self.router.clone().call(request).await;
                Ok(streamed(response))
            }
        };
        self.platform.settle().await;
        if let Err(error) = &answer {
            tracing::error!(error = %Chain(error), "an event could not be handled");
        }
        Ok(answer?)
    }

    async fn forget(&self, key: &str) -> Result<(), EventError> {
        self.s3
            .delete_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map_err(|error| EventError::Forget(BackendError::new(error)))?;
        tracing::debug!(key, "a received email's object was deleted");
        Ok(())
    }

    async fn received(&self, payload: Value) -> Result<(), EventError> {
        let event: SesEvent = serde_json::from_value(payload)?;
        tracing::debug!(records = event.records.len(), "a receipt event arrived");
        for record in event.records {
            let provider_id = record.ses.mail.message_id;
            let key = format!("{}{provider_id}", self.prefix);
            let receipt = &record.ses.receipt;
            let recipients: Vec<EmailAddress> = receipt
                .recipients
                .iter()
                .filter_map(|address| EmailAddress::from_str(address).ok())
                .collect();
            if !unstored(&self.gateway, &recipients, &provider_id).await? {
                tracing::debug!(email = %provider_id, "a received email is already stored");
                self.forget(&key).await?;
                continue;
            }
            let spam = failed(receipt.spam_verdict.as_ref())
                || failed(receipt.virus_verdict.as_ref())
                || failed(receipt.dmarc_verdict.as_ref());
            let object = self
                .s3
                .get_object()
                .bucket(&self.bucket)
                .key(&key)
                .send()
                .await
                .map_err(|error| EventError::Inbound(BackendError::new(error)))?;
            let raw = object
                .body
                .collect()
                .await
                .map_err(|error| EventError::Inbound(BackendError::new(error)))?
                .into_bytes();
            tracing::debug!(email = %provider_id, bytes = raw.len(), spam, "a received email was downloaded");
            ingest(
                &self.gateway,
                Incoming {
                    raw,
                    recipients,
                    verdict: if spam { Verdict::Spam } else { Verdict::Clean },
                    provider_id: Some(provider_id),
                },
            )
            .await?;
            self.forget(&key).await?;
        }
        Ok(())
    }

    async fn delivered(&self, payload: Value) -> Result<(), EventError> {
        let event: SnsEvent = serde_json::from_value(payload)?;
        tracing::debug!(records = event.records.len(), "a sending event arrived");
        for record in event.records {
            let sending: SendingEvent = serde_json::from_str(&record.sns.message)?;
            let Some(status) = sending.status() else {
                tracing::debug!(email = %sending.mail.message_id, "a sending event changes no delivery");
                continue;
            };
            let Some(tag) = sending
                .mail
                .tags
                .get(ACCOUNT_TAG)
                .and_then(|values| values.first())
            else {
                tracing::debug!(email = %sending.mail.message_id, "a sending event names no account");
                continue;
            };
            let account = AccountId::try_from(tag.clone())?;
            let mail = self.gateway.mail.as_ref().ok_or(EventError::NoMail)?;
            let at = sending.at().unwrap_or_else(|| self.gateway.platform.now());
            let delivery = Delivery {
                status,
                detail: sending.detail(),
                at,
            };
            match mail
                .record_delivery(&account, &sending.mail.message_id, delivery)
                .await?
            {
                Some(message) => {
                    tracing::info!(account = %account, mail = %message, ?status, "a delivery status was recorded");
                }
                None => {
                    tracing::debug!(email = %sending.mail.message_id, ?status, "a sending event waits for its message to be stored");
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
