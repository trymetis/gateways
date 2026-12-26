mod account;
mod state;
mod webhook;

use std::collections::{BTreeMap, HashSet};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, Request, State as Shared};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use jiff::Timestamp;
use metis_gateway_contract::backend::Chain;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use self::state::{Cursor, PageError, ReceivedEmail, SentEmail, State};
use self::webhook::{Outbound, WebhookError};
use super::mime::{self, Attachment, MimeError, Outgoing};
use crate::control::{self, Accepted, Event, EventKind, Features, Inbound, Verdict};

const BEARER: &str = "Bearer ";
const LOOP_DELAY: Duration = Duration::from_millis(500);
const DEFAULT_LIMIT: usize = 20;
const MESSAGE_ID: &str = "Message-ID";
const AUTHENTICATION_RESULTS: &str = "Authentication-Results";
const RECEIVING_HOST: &str = "inbound-smtp.fake-resend.test";
const MESSAGE_ID_HOST: &str = "fake-resend.test";
const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";

#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("{0} cannot be bound: {1}")]
    Bind(SocketAddr, #[source] std::io::Error),
    #[error("a listener stopped: {0}")]
    Serve(#[source] std::io::Error),
}

#[derive(Debug, thiserror::Error)]
enum ApiError {
    #[error("the API key is missing or wrong")]
    Unauthorized,
    #[error("{0}")]
    Invalid(String),
    #[error("the domain {0} is not verified")]
    Unverified(String),
    #[error("nothing has the id {0}")]
    NotFound(String),
    #[error(transparent)]
    Page(#[from] PageError),
    #[error(transparent)]
    Mime(#[from] MimeError),
    #[error(transparent)]
    Webhook(#[from] WebhookError),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, name) = match &self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "invalid_api_key"),
            Self::Invalid(_) | Self::Page(_) => {
                (StatusCode::UNPROCESSABLE_ENTITY, "validation_error")
            }
            Self::Unverified(_) => (StatusCode::FORBIDDEN, "validation_error"),
            Self::NotFound(_) => (StatusCode::NOT_FOUND, "not_found"),
            Self::Mime(_) | Self::Webhook(_) => {
                (StatusCode::INTERNAL_SERVER_ERROR, "application_error")
            }
        };
        let body = json!({
            "statusCode": status.as_u16(),
            "name": name,
            "message": self.to_string(),
        });
        (status, Json(body)).into_response()
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub api_listen: SocketAddr,
    pub control_listen: SocketAddr,
    pub public_url: String,
    pub api_key: String,
}

#[derive(Debug, Clone)]
struct Fake {
    state: Arc<Mutex<State>>,
    http: Client,
    api_key: Arc<str>,
    public_url: Arc<str>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    fn into_vec(self) -> Vec<String> {
        match self {
            Self::One(value) => vec![value],
            Self::Many(values) => values,
        }
    }
}

fn many(value: Option<OneOrMany>) -> Vec<String> {
    value.map_or_else(Vec::new, OneOrMany::into_vec)
}

#[derive(Debug, Deserialize)]
struct AttachmentIn {
    content: Option<String>,
    filename: Option<String>,
    content_type: Option<String>,
    content_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TagIn {
    name: String,
    value: String,
}

#[derive(Debug, Deserialize)]
struct SendRequest {
    from: String,
    to: OneOrMany,
    subject: String,
    bcc: Option<OneOrMany>,
    cc: Option<OneOrMany>,
    reply_to: Option<OneOrMany>,
    html: Option<String>,
    text: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    attachments: Vec<AttachmentIn>,
    #[serde(default)]
    tags: Vec<TagIn>,
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    limit: Option<usize>,
    after: Option<String>,
    before: Option<String>,
}

fn attachments(given: Vec<AttachmentIn>) -> Result<Vec<Attachment>, ApiError> {
    given
        .into_iter()
        .map(|attachment| {
            let encoded = attachment.content.ok_or_else(|| {
                ApiError::Invalid("an attachment needs content; path is not served".to_owned())
            })?;
            let content = STANDARD
                .decode(encoded)
                .map_err(|_| ApiError::Invalid("attachment content is not base64".to_owned()))?;
            Ok(Attachment {
                content,
                filename: attachment.filename,
                content_type: attachment
                    .content_type
                    .unwrap_or_else(|| DEFAULT_CONTENT_TYPE.to_owned()),
                content_id: attachment.content_id,
            })
        })
        .collect()
}

fn host(address: &str) -> String {
    mime::address(address)
        .rsplit_once('@')
        .map_or_default(|(_, host)| host.to_owned())
}

fn authentication_results(verdict: Verdict) -> String {
    let dmarc = match verdict {
        Verdict::Clean => "pass",
        Verdict::Spam => "fail",
    };
    format!("{RECEIVING_HOST}; spf=pass; dkim=pass; dmarc={dmarc}")
}

fn received_from_raw(raw: Bytes, recipients: Vec<String>, verdict: Verdict) -> ReceivedEmail {
    let find = |name: &str| mime::header(&raw, name);
    let list = |name: &str| find(name).map_or_else(Vec::new, |found| mime::addresses(&found));
    let mut headers: BTreeMap<String, String> = mime::headers(&raw).into_iter().collect();
    headers.insert(
        AUTHENTICATION_RESULTS.to_owned(),
        authentication_results(verdict),
    );
    ReceivedEmail {
        id: uuid::Uuid::new_v4().to_string(),
        from: find("from").unwrap_or_default(),
        to: list("to"),
        cc: list("cc"),
        reply_to: list("reply-to"),
        received_for: recipients,
        subject: find("subject").unwrap_or_default(),
        message_id: find("message-id").unwrap_or_default(),
        headers,
        dmarc: match verdict {
            Verdict::Clean => "pass",
            Verdict::Spam => "fail",
        },
        raw,
        created_at: Timestamp::now().to_string(),
    }
}

fn email_json(email: &SentEmail) -> Value {
    json!({
        "object": "email",
        "id": email.id,
        "message_id": email.message_id,
        "to": email.to,
        "from": email.from,
        "created_at": email.created_at,
        "subject": email.subject,
        "html": email.html,
        "text": email.text,
        "bcc": email.bcc,
        "cc": email.cc,
        "reply_to": email.reply_to,
        "last_event": email.last_event,
        "scheduled_at": null,
        "tags": email
            .tags
            .iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect::<Vec<_>>(),
    })
}

fn listed_json(email: &ReceivedEmail) -> Value {
    json!({
        "id": email.id,
        "to": email.to,
        "from": email.from,
        "subject": email.subject,
        "message_id": email.message_id,
        "bcc": [],
        "cc": email.cc,
        "reply_to": email.reply_to,
        "created_at": email.created_at,
        "attachments": [],
    })
}

fn received_json(email: &ReceivedEmail, public_url: &str) -> Value {
    json!({
        "object": "email",
        "id": email.id,
        "to": email.to,
        "from": email.from,
        "subject": email.subject,
        "message_id": email.message_id,
        "bcc": [],
        "cc": email.cc,
        "reply_to": email.reply_to,
        "received_for": email.received_for,
        "authentication": { "spf": "pass", "dkim": "pass", "dmarc": email.dmarc },
        "raw": {
            "download_url": format!("{public_url}/raw/{}", email.id),
            "expires_at": Timestamp::now()
                .checked_add(jiff::SignedDuration::from_hours(1))
                .unwrap_or_else(|_| Timestamp::now())
                .to_string(),
        },
        "html": null,
        "html_format": "data_uri",
        "text": null,
        "headers": email.headers,
        "created_at": email.created_at,
        "attachments": [],
    })
}

fn delivered(state: &mut State, id: &str) -> Option<(SentEmail, Option<ReceivedEmail>)> {
    let email = state.mark(id, Outbound::Delivered.last_event())?;
    let mut seen = HashSet::new();
    let recipients: Vec<String> = email
        .to
        .iter()
        .chain(&email.cc)
        .chain(&email.bcc)
        .filter(|address| state.account.receives_for(&host(address)))
        .map(|address| mime::address(address).to_ascii_lowercase())
        .filter(|address| seen.insert(address.clone()))
        .collect();
    let inbound = state
        .raw_of(id)
        .filter(|_| !recipients.is_empty())
        .map(|raw| received_from_raw(raw, recipients, Verdict::Clean));
    if let Some(received) = &inbound {
        state.received.push(received.clone());
    }
    Some((email, inbound))
}

fn keep(state: &mut State, email: SentEmail, raw: Bytes, key: Option<String>) {
    let id = email.id.clone();
    state.sent.push(email);
    state.raw.insert(id.clone(), raw);
    if let Some(key) = key {
        state.idempotent.insert(key, id);
    }
}

impl Fake {
    async fn tell(&self, payload: &Value) -> Result<(), WebhookError> {
        let event = payload["type"].as_str().unwrap_or_default();
        let targets = self.state.lock().await.account.listening(event);
        for target in targets {
            target.post(&self.http, payload).await?;
        }
        Ok(())
    }

    async fn post_logged(&self, payload: Value) {
        if let Err(error) = self.tell(&payload).await {
            tracing::error!(error = %Chain(&error), "a webhook was not delivered");
        }
    }

    async fn loop_back(self, id: String) {
        tokio::time::sleep(LOOP_DELAY).await;
        let prepared = delivered(&mut *self.state.lock().await, &id);
        let Some((sent, inbound)) = prepared else {
            return;
        };
        self.post_logged(webhook::outbound(Outbound::Sent, &sent))
            .await;
        self.post_logged(webhook::outbound(Outbound::Delivered, &sent))
            .await;
        if let Some(received) = inbound {
            self.post_logged(webhook::received(&received)).await;
        }
    }
}

async fn authorized(
    Shared(fake): Shared<Fake>,
    headers: HeaderMap,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix(BEARER));
    if given != Some(&*fake.api_key) {
        return Err(ApiError::Unauthorized);
    }
    Ok(next.run(request).await)
}

async fn send(
    Shared(fake): Shared<Fake>,
    headers: HeaderMap,
    Json(request): Json<SendRequest>,
) -> Result<Json<Value>, ApiError> {
    let key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    if let Some(key) = &key
        && let Some(id) = fake.state.lock().await.idempotent.get(key)
    {
        return Ok(Json(json!({ "id": id })));
    }
    let sender = host(&request.from);
    if !fake.state.lock().await.account.sends_from(&sender) {
        return Err(ApiError::Unverified(sender));
    }
    let to = request.to.into_vec();
    let cc = many(request.cc);
    let bcc = many(request.bcc);
    let reply_to = many(request.reply_to);
    let mut custom: Vec<(String, String)> = request.headers.into_iter().collect();
    let given = custom
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(MESSAGE_ID))
        .map(|(_, value)| value.clone());
    let message_id = given.unwrap_or_else(|| {
        let generated = format!("<{}@{MESSAGE_ID_HOST}>", uuid::Uuid::new_v4());
        custom.push((MESSAGE_ID.to_owned(), generated.clone()));
        generated
    });
    let files = attachments(request.attachments)?;
    let raw = mime::render(&Outgoing {
        from: &request.from,
        to: &to,
        cc: &cc,
        reply_to: &reply_to,
        subject: &request.subject,
        headers: &custom,
        text: request.text.as_deref(),
        html: request.html.as_deref(),
        attachments: &files,
    })?;
    let id = uuid::Uuid::new_v4().to_string();
    let email = SentEmail {
        id: id.clone(),
        message_id,
        from: request.from,
        to,
        cc,
        bcc,
        reply_to,
        subject: request.subject,
        html: request.html,
        text: request.text,
        attachments: files,
        tags: request
            .tags
            .into_iter()
            .map(|tag| (tag.name, tag.value))
            .collect(),
        headers: custom,
        created_at: Timestamp::now().to_string(),
        last_event: Outbound::Sent.last_event(),
    };
    keep(&mut *fake.state.lock().await, email, Bytes::from(raw), key);
    tokio::spawn(fake.clone().loop_back(id.clone()));
    Ok(Json(json!({ "id": id })))
}

async fn sent_email(
    Shared(fake): Shared<Fake>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let found = fake.state.lock().await.sent(&id).map(email_json);
    found.map(Json).ok_or(ApiError::NotFound(id))
}

async fn received_list(
    Shared(fake): Shared<Fake>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let cursor = match (query.after, query.before) {
        (Some(_), Some(_)) => {
            return Err(ApiError::Invalid(
                "after and before cannot be used together".to_owned(),
            ));
        }
        (Some(after), None) => Cursor::After(after),
        (None, Some(before)) => Cursor::Before(before),
        (None, None) => Cursor::Start,
    };
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
    let listed = fake
        .state
        .lock()
        .await
        .page(limit, &cursor)
        .map(|(page, has_more)| {
            json!({
                "object": "list",
                "has_more": has_more,
                "data": page.into_iter().map(listed_json).collect::<Vec<_>>(),
            })
        })?;
    Ok(Json(listed))
}

async fn received_email(
    Shared(fake): Shared<Fake>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let found = fake
        .state
        .lock()
        .await
        .received(&id)
        .map(|email| received_json(email, &fake.public_url));
    found.map(Json).ok_or(ApiError::NotFound(id))
}

async fn raw(Shared(fake): Shared<Fake>, Path(id): Path<String>) -> Result<Response, ApiError> {
    let found = fake
        .state
        .lock()
        .await
        .received(&id)
        .map(|email| email.raw.clone());
    let raw = found.ok_or(ApiError::NotFound(id))?;
    Ok(([(header::CONTENT_TYPE, "message/rfc822")], raw).into_response())
}

async fn features() -> Json<Features> {
    Json(Features {
        verdicts: true,
        redelivery: true,
        events: vec![EventKind::Delivered, EventKind::Bounced, EventKind::Failed],
    })
}

async fn sent_list(Shared(fake): Shared<Fake>) -> Json<Vec<control::Sent>> {
    let state = fake.state.lock().await;
    Json(
        state
            .sent
            .iter()
            .map(|email| control::Sent {
                id: email.id.clone(),
                message_id: Some(email.message_id.clone()),
                from: email.from.clone(),
                to: email.to.clone(),
                cc: email.cc.clone(),
                bcc: email.bcc.clone(),
                subject: email.subject.clone(),
                attachments: email.attachments.iter().map(Attachment::captured).collect(),
            })
            .collect(),
    )
}

async fn inbound(
    Shared(fake): Shared<Fake>,
    Json(inbound): Json<Inbound>,
) -> Result<Json<Accepted>, ApiError> {
    let raw = STANDARD
        .decode(inbound.raw)
        .map_err(|_| ApiError::Invalid("raw is not base64".to_owned()))?;
    let received = received_from_raw(Bytes::from(raw), inbound.recipients, inbound.verdict);
    fake.state.lock().await.received.push(received.clone());
    fake.tell(&webhook::received(&received)).await?;
    Ok(Json(Accepted { id: received.id }))
}

async fn redeliver(
    Shared(fake): Shared<Fake>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let received = fake
        .state
        .lock()
        .await
        .received(&id)
        .cloned()
        .ok_or(ApiError::NotFound(id))?;
    fake.tell(&webhook::received(&received)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn event(
    Shared(fake): Shared<Fake>,
    Path(id): Path<String>,
    Json(event): Json<Event>,
) -> Result<StatusCode, ApiError> {
    let kind = match event.kind {
        EventKind::Delivered => Outbound::Delivered,
        EventKind::Bounced => Outbound::Bounced,
        EventKind::Failed => Outbound::Failed,
    };
    let marked = fake.state.lock().await.mark(&id, kind.last_event());
    let email = marked.ok_or(ApiError::NotFound(id))?;
    fake.tell(&webhook::outbound(kind, &email)).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn api(fake: Fake) -> Router {
    Router::new()
        .route("/emails", post(send))
        .route("/emails/receiving", get(received_list))
        .route("/emails/receiving/{id}", get(received_email))
        .route("/emails/{id}", get(sent_email))
        .route("/domains", get(account::domains).post(account::add_domain))
        .route(
            "/domains/{id}",
            get(account::domain).patch(account::change_domain),
        )
        .route("/domains/{id}/verify", post(account::verify_domain))
        .route(
            "/webhooks",
            get(account::webhooks).post(account::add_webhook),
        )
        .route(
            "/webhooks/{id}",
            patch(account::change_webhook).delete(account::delete_webhook),
        )
        .route(
            "/webhooks/{id}/signing-secret/rotate",
            post(account::rotate_secret),
        )
        .route_layer(middleware::from_fn_with_state(fake.clone(), authorized))
        .route("/raw/{id}", get(raw))
        .with_state(fake)
}

fn control(fake: Fake) -> Router {
    Router::new()
        .route(control::FEATURES, get(features))
        .route(control::SENT, get(sent_list))
        .route(control::INBOUND, post(inbound))
        .route("/inbound/{id}/redeliver", post(redeliver))
        .route("/sent/{id}/events", post(event))
        .with_state(fake)
}

async fn bind(address: SocketAddr) -> Result<TcpListener, LocalError> {
    TcpListener::bind(address)
        .await
        .map_err(|error| LocalError::Bind(address, error))
}

pub async fn run(settings: Settings) -> Result<(), LocalError> {
    let fake = Fake {
        state: Arc::new(Mutex::new(State::default())),
        http: Client::new(),
        api_key: Arc::from(settings.api_key),
        public_url: Arc::from(settings.public_url.trim_end_matches('/')),
    };
    let api_listener = bind(settings.api_listen).await?;
    let control_listener = bind(settings.control_listen).await?;
    tracing::info!(
        api = %settings.api_listen,
        control = %settings.control_listen,
        "the Resend local is listening"
    );
    let api = axum::serve(api_listener, api(fake.clone()));
    let control = axum::serve(control_listener, control(fake));
    tokio::try_join!(async { api.await.map_err(LocalError::Serve) }, async {
        control.await.map_err(LocalError::Serve)
    })?;
    Ok(())
}
