use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use jiff::{SignedDuration, Timestamp};
use metis_gateway_api::{Gateway, Incoming, IngestError, Verdict, ingest};
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::id::{AccountId, IdError};
use metis_gateway_contract::mail::{Delivery, DeliveryStatus, MailError};
use metis_gateway_db::Sql;
use reqwest::Client;
use resend_rs::Resend;
use resend_rs::events::{EmailBody, EmailEvent, EmailEventType, Event};
use resend_rs::types::{GetInboundEmailOptions, InboundEmail, ListInboundEmailsOptions};
use sha2::Sha256;

use crate::settings::WebhookSecret;

const WEBHOOK_PATH: &str = "/resend/webhook";
const TOLERANCE: SignedDuration = SignedDuration::from_mins(5);
const OVERLAP: SignedDuration = SignedDuration::from_mins(5);
const FIRST_WINDOW: SignedDuration = SignedDuration::from_hours(72);
const SIGNATURE_VERSION: &str = "v1,";
const ACCOUNT_TAG: &str = "account";
const PAGE: u8 = 100;
const DMARC_FAILED: &str = "dmarc=fail";

#[derive(Debug, thiserror::Error)]
pub enum InboundError {
    #[error("Resend answered with an error: {0}")]
    Resend(String),
    #[error("the raw message cannot be downloaded")]
    Download(#[from] reqwest::Error),
    #[error("Resend holds no raw message for received email {0}")]
    NoRaw(String),
    #[error(transparent)]
    Ingest(#[from] IngestError),
    #[error(transparent)]
    Mail(#[from] MailError),
    #[error("the event's account tag is not an id: {0}")]
    Account(#[from] IdError),
    #[error("this gateway does not serve mail")]
    NoMail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum VerifyError {
    #[error("a Svix header is missing or unreadable")]
    Header,
    #[error("the signature is older or newer than five minutes")]
    Stale,
    #[error("no signature matches")]
    Mismatch,
}

#[derive(Clone)]
pub struct Inbound {
    gateway: Arc<Gateway>,
    sql: Sql,
    resend: Arc<Resend>,
    http: Client,
    secret: WebhookSecret,
}

impl std::fmt::Debug for Inbound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inbound").finish_non_exhaustive()
    }
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Result<&'a str, VerifyError> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .ok_or(VerifyError::Header)
}

fn verify(
    secret: &WebhookSecret,
    headers: &HeaderMap,
    body: &[u8],
    now: Timestamp,
) -> Result<(), VerifyError> {
    let id = header(headers, "svix-id")?;
    let sent = header(headers, "svix-timestamp")?;
    let signatures = header(headers, "svix-signature")?;
    let seconds = sent.parse::<i64>().map_err(|_| VerifyError::Header)?;
    let at = Timestamp::from_second(seconds).map_err(|_| VerifyError::Header)?;
    if now.duration_since(at).abs() > TOLERANCE {
        return Err(VerifyError::Stale);
    }
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.bytes()).map_err(|_| VerifyError::Header)?;
    mac.update(id.as_bytes());
    mac.update(b".");
    mac.update(sent.as_bytes());
    mac.update(b".");
    mac.update(body);
    let matches = signatures
        .split_whitespace()
        .filter_map(|signature| signature.strip_prefix(SIGNATURE_VERSION))
        .filter_map(|encoded| STANDARD.decode(encoded).ok())
        .any(|candidate| mac.clone().verify_slice(&candidate).is_ok());
    if matches {
        Ok(())
    } else {
        Err(VerifyError::Mismatch)
    }
}

fn timestamp(text: &str) -> Option<Timestamp> {
    text.parse::<Timestamp>().ok().or_else(|| {
        let iso = text.replacen(' ', "T", 1);
        let iso = if iso.ends_with("+00") {
            format!("{iso}:00")
        } else {
            iso
        };
        iso.parse().ok()
    })
}

fn resend(error: &resend_rs::Error) -> InboundError {
    InboundError::Resend(error.to_string())
}

const fn status(kind: EmailEventType) -> Option<DeliveryStatus> {
    match kind {
        EmailEventType::EmailSent => Some(DeliveryStatus::Sent),
        EmailEventType::EmailDelivered => Some(DeliveryStatus::Delivered),
        EmailEventType::EmailDeliveryDelayed => Some(DeliveryStatus::Deferred),
        EmailEventType::EmailBounced => Some(DeliveryStatus::Bounced),
        EmailEventType::EmailFailed | EmailEventType::EmailSuppressed => {
            Some(DeliveryStatus::Failed)
        }
        _ => None,
    }
}

fn detail(data: &EmailBody) -> Option<String> {
    data.bounce
        .as_ref()
        .map(|bounce| bounce.message.clone())
        .or_else(|| data.failed.as_ref().map(|failed| failed.reason.clone()))
        .or_else(|| {
            data.suppressed
                .as_ref()
                .map(|suppressed| suppressed.message.clone())
        })
}

fn spam(email: &InboundEmail) -> bool {
    email
        .header("Authentication-Results")
        .is_some_and(|results| results.to_ascii_lowercase().contains(DMARC_FAILED))
}

impl Inbound {
    pub const fn new(
        gateway: Arc<Gateway>,
        sql: Sql,
        resend: Arc<Resend>,
        http: Client,
        secret: WebhookSecret,
    ) -> Self {
        Self {
            gateway,
            sql,
            resend,
            http,
            secret,
        }
    }

    pub fn router(self) -> Router {
        Router::new()
            .route(WEBHOOK_PATH, post(webhook))
            .with_state(self)
    }

    fn now(&self) -> Timestamp {
        self.gateway.platform.now()
    }

    async fn handle(&self, event: Event) -> Result<(), InboundError> {
        let Event::EmailEvent(event) = event else {
            return Ok(());
        };
        if matches!(event.r#type, EmailEventType::EmailReceived) {
            return self.receive(&event.data.email_id).await;
        }
        match status(event.r#type) {
            Some(status) => self.delivery(status, &event).await,
            None => Ok(()),
        }
    }

    async fn receive(&self, id: &str) -> Result<(), InboundError> {
        let email = self
            .resend
            .receiving
            .get(id, GetInboundEmailOptions::default())
            .await
            .map_err(|error| resend(&error))?;
        let spam = spam(&email);
        let link = email
            .raw
            .as_ref()
            .ok_or_else(|| InboundError::NoRaw(id.to_owned()))?;
        let raw = self
            .http
            .get(&link.download_url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        let listed = if email.received_for.is_empty() {
            &email.to
        } else {
            &email.received_for
        };
        let recipients = listed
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
        Ok(())
    }

    async fn delivery(
        &self,
        status: DeliveryStatus,
        event: &EmailEvent,
    ) -> Result<(), InboundError> {
        let data = &event.data;
        let Some(tag) = data.tags.get(ACCOUNT_TAG) else {
            return Ok(());
        };
        let account = AccountId::try_from(tag.clone())?;
        let Some(message) = self
            .sql
            .mail()
            .find_by_provider_id(&account, &data.email_id)
            .await?
        else {
            return Ok(());
        };
        let mail = self.gateway.mail.as_ref().ok_or(InboundError::NoMail)?;
        let at = timestamp(&event.created_at).unwrap_or_else(|| self.now());
        mail.set_delivery(
            &account,
            &message,
            Delivery {
                status,
                detail: detail(data),
                at,
            },
        )
        .await?;
        Ok(())
    }

    async fn page(
        &self,
        after: Option<&str>,
    ) -> Result<resend_rs::list_opts::ListResponse<InboundEmail>, InboundError> {
        let options = ListInboundEmailsOptions::new().with_limit(PAGE);
        let listed = match after {
            Some(after) => self.resend.receiving.list(options.list_after(after)).await,
            None => self.resend.receiving.list(options).await,
        };
        listed.map_err(|error| resend(&error))
    }

    async fn catch_up(&self, since: Timestamp) -> Result<(), InboundError> {
        let mut after: Option<String> = None;
        loop {
            let page = self.page(after.as_deref()).await?;
            let mut reached = false;
            for email in &page.data {
                if timestamp(&email.created_at).is_some_and(|at| at < since) {
                    reached = true;
                    break;
                }
                if let Err(error) = self.receive(&email.id).await {
                    tracing::warn!(email = %&*email.id, %error, "a received email could not be stored");
                }
            }
            match page.data.last() {
                Some(last) if page.has_more && !reached => after = Some(last.id.to_string()),
                _ => return Ok(()),
            }
        }
    }

    pub async fn poll(self, every: Duration) {
        let mut since = self
            .now()
            .saturating_sub(FIRST_WINDOW)
            .unwrap_or(Timestamp::MIN);
        loop {
            let started = self.now();
            match self.catch_up(since).await {
                Ok(()) => since = started.saturating_sub(OVERLAP).unwrap_or(started),
                Err(error) => tracing::warn!(%error, "the catch-up poll failed"),
            }
            tokio::time::sleep(every).await;
        }
    }
}

async fn webhook(State(inbound): State<Inbound>, headers: HeaderMap, body: Bytes) -> StatusCode {
    if let Err(error) = verify(&inbound.secret, &headers, &body, inbound.now()) {
        tracing::warn!(%error, "a webhook was refused");
        return StatusCode::UNAUTHORIZED;
    }
    let Ok(event) = serde_json::from_slice::<Event>(&body) else {
        return StatusCode::BAD_REQUEST;
    };
    match inbound.handle(event).await {
        Ok(()) => StatusCode::OK,
        Err(error) => {
            tracing::error!(%error, "a webhook could not be handled");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}
