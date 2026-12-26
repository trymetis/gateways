use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing;
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use metis_gateway_api::{Gateway, Verdict};
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::mail::DeliveryStatus;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::post::{Post, PostError, Sent};

pub const CONTROL_PATH: &str = "/control";
const MAX_INBOUND_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
struct Desk {
    gateway: Arc<Gateway>,
    post: Post,
}

#[derive(Debug, thiserror::Error)]
enum ControlError {
    #[error("raw is not base64")]
    Raw(#[source] base64::DecodeError),
    #[error(transparent)]
    Post(#[from] PostError),
}

impl IntoResponse for ControlError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::Raw(_) => StatusCode::BAD_REQUEST,
            Self::Post(PostError::NotSent(_) | PostError::NotArrived(_)) => StatusCode::NOT_FOUND,
            Self::Post(PostError::Ingest(_) | PostError::Mail(_)) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        let error = Chain(&self).to_string();
        (status, Json(json!({ "error": error }))).into_response()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EventKind {
    Delivered,
    Bounced,
    Failed,
}

#[derive(Debug, Serialize)]
struct Features {
    verdicts: bool,
    redelivery: bool,
    events: [EventKind; 3],
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum InboundVerdict {
    Clean,
    Spam,
}

#[derive(Debug, Deserialize)]
struct Inbound {
    raw: String,
    recipients: Vec<EmailAddress>,
    verdict: InboundVerdict,
}

#[derive(Debug, Serialize)]
struct Accepted {
    id: String,
}

#[derive(Debug, Deserialize)]
struct Event {
    kind: EventKind,
}

async fn features() -> Json<Features> {
    Json(Features {
        verdicts: true,
        redelivery: true,
        events: [EventKind::Delivered, EventKind::Bounced, EventKind::Failed],
    })
}

async fn sent(State(desk): State<Desk>) -> Json<Vec<Sent>> {
    Json(desk.post.sent())
}

async fn inbound(
    State(desk): State<Desk>,
    Json(inbound): Json<Inbound>,
) -> Result<Json<Accepted>, ControlError> {
    let raw = STANDARD.decode(&inbound.raw).map_err(ControlError::Raw)?;
    let verdict = match inbound.verdict {
        InboundVerdict::Clean => Verdict::Clean,
        InboundVerdict::Spam => Verdict::Spam,
    };
    let id = desk
        .post
        .deliver(&desk.gateway, Bytes::from(raw), inbound.recipients, verdict)
        .await?;
    Ok(Json(Accepted { id }))
}

async fn redeliver(
    State(desk): State<Desk>,
    Path(id): Path<String>,
) -> Result<StatusCode, ControlError> {
    desk.post.redeliver(&desk.gateway, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn event(
    State(desk): State<Desk>,
    Path(id): Path<String>,
    Json(event): Json<Event>,
) -> Result<StatusCode, ControlError> {
    let (status, detail) = match event.kind {
        EventKind::Delivered => (DeliveryStatus::Delivered, None),
        EventKind::Bounced => (DeliveryStatus::Bounced, Some("the mailbox does not exist")),
        EventKind::Failed => (DeliveryStatus::Failed, Some("the message was not accepted")),
    };
    desk.post
        .report(&desk.gateway, &id, status, detail.map(str::to_owned))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn router(gateway: Arc<Gateway>, post: Post) -> Router {
    let routes = Router::new()
        .route("/features", routing::get(features))
        .route("/sent", routing::get(sent))
        .route("/sent/{id}/events", routing::post(event))
        .route("/inbound", routing::post(inbound))
        .route("/inbound/{id}/redeliver", routing::post(redeliver))
        .layer(DefaultBodyLimit::max(MAX_INBOUND_BYTES))
        .with_state(Desk { gateway, post });
    Router::new().nest(CONTROL_PATH, routes)
}

#[cfg(test)]
mod tests;
