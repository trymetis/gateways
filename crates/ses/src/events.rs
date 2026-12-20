use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;

use aws_sdk_s3::Client;
use axum::Router;
use jiff::Timestamp;
use lambda_http::request::LambdaRequest;
use lambda_http::{Adapter, Service as _};
use lambda_runtime::LambdaEvent;
use metis_gateway_api::{Gateway, Incoming, IngestError, Verdict, ingest};
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::id::{AccountId, IdError};
use metis_gateway_contract::mail::{Delivery, DeliveryStatus, MailError};
use metis_gateway_db::Sql;
use serde::Deserialize;
use serde_json::Value;

use crate::platform::LambdaPlatform;

const SES_SOURCE: &str = "aws:ses";
const SNS_SOURCE: &str = "aws:sns";
const ACCOUNT_TAG: &str = "account";
const FAILED: &str = "FAIL";

#[derive(Debug, thiserror::Error)]
pub enum EventError {
    #[error("the event cannot be read: {0}")]
    Shape(#[from] serde_json::Error),
    #[error("the received message cannot be read from S3: {0}")]
    Inbound(String),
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

#[derive(Clone)]
pub struct Events {
    gateway: Arc<Gateway>,
    platform: Arc<LambdaPlatform>,
    router: Router,
    sql: Sql,
    s3: Client,
    bucket: String,
    prefix: String,
}

impl std::fmt::Debug for Events {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Events")
            .field("bucket", &self.bucket)
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

impl Events {
    pub const fn new(
        gateway: Arc<Gateway>,
        platform: Arc<LambdaPlatform>,
        router: Router,
        sql: Sql,
        s3: Client,
        bucket: String,
        prefix: String,
    ) -> Self {
        Self {
            gateway,
            platform,
            router,
            sql,
            s3,
            bucket,
            prefix,
        }
    }

    pub async fn handle(self, event: LambdaEvent<Value>) -> Result<Value, lambda_runtime::Error> {
        let LambdaEvent { payload, context } = event;
        let answer = match source(&payload) {
            Some(SES_SOURCE) => self.received(payload).await.map(|()| Value::Null),
            Some(SNS_SOURCE) => self.delivered(payload).await.map(|()| Value::Null),
            _ => {
                let request: LambdaRequest = serde_json::from_value(payload)?;
                let pending =
                    Adapter::from(self.router.clone()).call(LambdaEvent::new(request, context));
                let response = pending.await?;
                Ok(serde_json::to_value(response)?)
            }
        };
        self.platform.settle().await;
        Ok(answer?)
    }

    async fn received(&self, payload: Value) -> Result<(), EventError> {
        let event: SesEvent = serde_json::from_value(payload)?;
        for record in event.records {
            let receipt = &record.ses.receipt;
            let spam = failed(receipt.spam_verdict.as_ref())
                || failed(receipt.virus_verdict.as_ref())
                || failed(receipt.dmarc_verdict.as_ref());
            let object = self
                .s3
                .get_object()
                .bucket(&self.bucket)
                .key(format!("{}{}", self.prefix, record.ses.mail.message_id))
                .send()
                .await
                .map_err(|error| EventError::Inbound(error.to_string()))?;
            let raw = object
                .body
                .collect()
                .await
                .map_err(|error| EventError::Inbound(error.to_string()))?
                .into_bytes();
            let recipients = receipt
                .recipients
                .iter()
                .filter_map(|address| EmailAddress::from_str(address).ok())
                .collect();
            ingest(
                &self.gateway,
                Incoming {
                    raw,
                    recipients,
                    verdict: if spam { Verdict::Spam } else { Verdict::Clean },
                },
            )
            .await?;
        }
        Ok(())
    }

    async fn delivered(&self, payload: Value) -> Result<(), EventError> {
        let event: SnsEvent = serde_json::from_value(payload)?;
        for record in event.records {
            let sending: SendingEvent = serde_json::from_str(&record.sns.message)?;
            let Some(status) = sending.status() else {
                continue;
            };
            let Some(tag) = sending
                .mail
                .tags
                .get(ACCOUNT_TAG)
                .and_then(|values| values.first())
            else {
                continue;
            };
            let account = AccountId::try_from(tag.clone())?;
            let Some(message) = self
                .sql
                .mail()
                .find_by_provider_id(&account, &sending.mail.message_id)
                .await?
            else {
                continue;
            };
            let mail = self.gateway.mail.as_ref().ok_or(EventError::NoMail)?;
            let at = sending.at().unwrap_or_else(|| self.gateway.platform.now());
            mail.set_delivery(
                &account,
                &message,
                Delivery {
                    status,
                    detail: sending.detail(),
                    at,
                },
            )
            .await?;
        }
        Ok(())
    }
}
