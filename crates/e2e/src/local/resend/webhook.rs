use std::fmt;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use jiff::Timestamp;
use metis_gateway_contract::backend::Chain;
use reqwest::Client;
use serde_json::{Value, json};
use sha2::Sha256;

use super::state::{ReceivedEmail, SentEmail};

const SECRET_PREFIX: &str = "whsec_";
const ATTEMPTS: u32 = 5;
const RETRY_STEP: Duration = Duration::from_millis(200);
const BOUNCE_DIAGNOSTIC: &str = "smtp; 550 5.1.1 user unknown";
const BOUNCE_MESSAGE: &str = "The recipient's mail server permanently rejected the message.";
const FAILED_REASON: &str = "reached_daily_quota";

#[derive(Debug, thiserror::Error)]
pub enum WebhookError {
    #[error("the webhook body cannot be written: {0}")]
    Body(#[source] serde_json::Error),
    #[error("the webhook cannot be signed")]
    Key,
    #[error("the gateway did not take the webhook after {ATTEMPTS} attempts: {0}")]
    Refused(String),
}

#[derive(Clone)]
pub struct WebhookSecret(Vec<u8>);

impl fmt::Debug for WebhookSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WebhookSecret(<redacted>)")
    }
}

impl WebhookSecret {
    pub fn random() -> (Self, String) {
        let bytes = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()]
            .map(uuid::Uuid::into_bytes)
            .concat();
        let text = format!("{SECRET_PREFIX}{}", STANDARD.encode(&bytes));
        (Self(bytes), text)
    }
}

pub fn sign(
    secret: &WebhookSecret,
    id: &str,
    timestamp: i64,
    body: &str,
) -> Result<String, WebhookError> {
    let mut mac = Hmac::<Sha256>::new_from_slice(&secret.0).map_err(|_| WebhookError::Key)?;
    mac.update(format!("{id}.{timestamp}.{body}").as_bytes());
    Ok(format!(
        "v1,{}",
        STANDARD.encode(mac.finalize().into_bytes())
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outbound {
    Sent,
    Delivered,
    Bounced,
    Failed,
}

impl Outbound {
    pub const fn event(self) -> &'static str {
        match self {
            Self::Sent => "email.sent",
            Self::Delivered => "email.delivered",
            Self::Bounced => "email.bounced",
            Self::Failed => "email.failed",
        }
    }

    pub const fn last_event(self) -> &'static str {
        match self {
            Self::Sent => "sent",
            Self::Delivered => "delivered",
            Self::Bounced => "bounced",
            Self::Failed => "failed",
        }
    }
}

pub fn outbound(kind: Outbound, email: &SentEmail) -> Value {
    let mut data = json!({
        "email_id": email.id,
        "created_at": email.created_at,
        "from": email.from,
        "to": email.to,
        "subject": email.subject,
        "tags": email.tags,
        "headers": email
            .headers
            .iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect::<Vec<_>>(),
    });
    if kind != Outbound::Failed {
        data["message_id"] = json!(email.message_id);
    }
    match kind {
        Outbound::Bounced => {
            data["bounce"] = json!({
                "diagnosticCode": [BOUNCE_DIAGNOSTIC],
                "message": BOUNCE_MESSAGE,
                "subType": "General",
                "type": "Permanent",
            });
        }
        Outbound::Failed => data["failed"] = json!({ "reason": FAILED_REASON }),
        Outbound::Sent | Outbound::Delivered => {}
    }
    json!({ "type": kind.event(), "created_at": Timestamp::now().to_string(), "data": data })
}

pub fn received(email: &ReceivedEmail) -> Value {
    json!({
        "type": "email.received",
        "created_at": Timestamp::now().to_string(),
        "data": {
            "email_id": email.id,
            "created_at": email.created_at,
            "from": email.from,
            "to": email.to,
            "subject": email.subject,
            "message_id": email.message_id,
            "bcc": [],
            "cc": email.cc,
            "received_for": email.received_for,
            "attachments": [],
        },
    })
}

#[derive(Debug, Clone)]
pub struct Target {
    pub url: String,
    pub secret: WebhookSecret,
}

impl Target {
    pub async fn post(&self, http: &Client, payload: &Value) -> Result<(), WebhookError> {
        let body = serde_json::to_string(payload).map_err(WebhookError::Body)?;
        let mut last = String::new();
        for attempt in 1..=ATTEMPTS {
            let id = format!("msg_{}", uuid::Uuid::new_v4().simple());
            let timestamp = Timestamp::now().as_second();
            let signature = sign(&self.secret, &id, timestamp, &body)?;
            let answer = http
                .post(&self.url)
                .header("content-type", "application/json")
                .header("svix-id", &id)
                .header("svix-timestamp", timestamp.to_string())
                .header("svix-signature", signature)
                .body(body.clone())
                .send()
                .await;
            match answer {
                Ok(response) if response.status().is_success() => return Ok(()),
                Ok(response) => last = format!("status {}", response.status()),
                Err(error) => last = Chain(&error).to_string(),
            }
            tracing::warn!(attempt, reason = %last, "the gateway did not take a webhook");
            tokio::time::sleep(RETRY_STEP * attempt).await;
        }
        Err(WebhookError::Refused(last))
    }
}

#[cfg(test)]
mod tests;
