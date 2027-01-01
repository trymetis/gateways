pub mod storage;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::io;
use std::path::{Path as FilePath, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State as Shared};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use metis_gateway_contract::backend::Chain;
use reqwest::Client;
use serde::Deserialize;
use tokio::sync::Mutex;

use super::mime::{self, MimeError, Outgoing};
use crate::control::{self, Accepted, Attachment, Features, Inbound, Verdict};

const SENDING: &str = "/cdn-cgi/local/explorer/api/local/email/sending";
const ROUTING: &str = "/cdn-cgi/local/email";
const SAVE_ATTEMPTS: u32 = 20;
const PAGE_SIZE: &str = "100";
const POLL: Duration = Duration::from_millis(500);
const ROUTING_VERIFIER: &str = "mx.cloudflare.net";
const CUSTOM_HEADER: &str = "x-";
const ALLOWED_HEADERS: [&str; 26] = [
    "in-reply-to",
    "references",
    "thread-index",
    "thread-topic",
    "list-unsubscribe",
    "list-unsubscribe-post",
    "list-id",
    "list-archive",
    "list-help",
    "list-owner",
    "list-post",
    "list-subscribe",
    "precedence",
    "auto-submitted",
    "content-language",
    "keywords",
    "comments",
    "importance",
    "priority",
    "sensitivity",
    "organization",
    "require-recipient-valid-since",
    "expires",
    "reply-by",
    "archived-at",
    "otp-token",
];

#[derive(Debug, thiserror::Error)]
enum ControlError {
    #[error("wrangler's captured sends cannot be read")]
    Explorer(#[source] reqwest::Error),
    #[error("wrangler did not take the received message")]
    Routing(#[source] reqwest::Error),
    #[error("raw is not base64")]
    Raw,
    #[error("no received message has the id {0}")]
    NotFound(String),
    #[error("the Worker gets no delivery events")]
    NoEvents,
    #[error("wrangler's saved attachments cannot be read")]
    Saved(#[source] std::io::Error),
    #[error("wrangler saved no file {0} of {1} bytes")]
    NotSaved(String, u64),
    #[error("Cloudflare refuses the header {0}, so the message is not sent")]
    Header(String),
    #[error(transparent)]
    Mime(#[from] MimeError),
}

impl IntoResponse for ControlError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Raw => StatusCode::UNPROCESSABLE_ENTITY,
            Self::NoEvents => StatusCode::NOT_IMPLEMENTED,
            Self::Explorer(_)
            | Self::Routing(_)
            | Self::Saved(_)
            | Self::NotSaved(..)
            | Self::Header(_)
            | Self::Mime(_) => StatusCode::BAD_GATEWAY,
        };
        (status, Chain(&self).to_string()).into_response()
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub worker_url: String,
    pub domain: String,
    pub saved: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SentFile {
    filename: String,
    content_type: String,
    size: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SentItem {
    from: String,
    subject: String,
    message_id: String,
    to: Vec<String>,
    #[serde(default)]
    cc: Vec<String>,
    #[serde(default)]
    bcc: Vec<String>,
    reply_to: Option<String>,
    sent_at: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    text: Option<String>,
    html: Option<String>,
    #[serde(default)]
    attachments: Vec<SentFile>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct PageInfo {
    cursor: Option<String>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Debug, Deserialize)]
struct ListResponse {
    #[serde(default)]
    result: Vec<SentItem>,
    #[serde(default)]
    result_info: PageInfo,
}

#[derive(Debug, Deserialize)]
struct DetailResponse {
    result: SentItem,
}

#[derive(Debug, Clone)]
struct Delivery {
    raw: Vec<u8>,
    from: String,
    recipients: Vec<String>,
}

#[derive(Debug, Clone)]
struct Local {
    http: Client,
    worker_url: Arc<str>,
    domain: Arc<str>,
    saved: Arc<FilePath>,
    inbound: Arc<Mutex<HashMap<String, Delivery>>>,
}

fn bracketed(id: &str) -> String {
    if id.starts_with('<') {
        id.to_owned()
    } else {
        format!("<{id}>")
    }
}

fn verified(raw: &[u8], verdict: Verdict) -> Vec<u8> {
    let dmarc = match verdict {
        Verdict::Clean => "pass",
        Verdict::Spam => "fail",
    };
    let mut stamped = format!(
        "Authentication-Results: {ROUTING_VERIFIER}; spf=pass; dkim=pass; dmarc={dmarc}\r\n"
    )
    .into_bytes();
    stamped.extend_from_slice(raw);
    stamped
}

fn on_domain(address: &str, domain: &str) -> bool {
    mime::address(address)
        .rsplit_once('@')
        .is_some_and(|(_, host)| host.eq_ignore_ascii_case(domain))
}

fn accepted<'a>(names: impl IntoIterator<Item = &'a String>) -> Result<(), ControlError> {
    let allowed = |name: &str| {
        let name = name.to_ascii_lowercase();
        name.starts_with(CUSTOM_HEADER) || ALLOWED_HEADERS.contains(&name.as_str())
    };
    names
        .into_iter()
        .find(|name| !allowed(name))
        .map_or(Ok(()), |name| Err(ControlError::Header(name.clone())))
}

async fn saved(root: &FilePath, stem: &str) -> Result<Option<Vec<u8>>, std::io::Error> {
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        let mut entries = tokio::fs::read_dir(&folder).await?;
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if entry.file_type().await?.is_dir() {
                folders.push(path);
            } else if path.file_stem() == Some(OsStr::new(stem)) {
                return tokio::fs::read(path).await.map(Some);
            }
        }
    }
    Ok(None)
}

impl SentItem {
    fn sent(&self, attachments: Vec<Attachment>) -> control::Sent {
        control::Sent {
            id: self.message_id.clone(),
            message_id: Some(bracketed(&self.message_id)),
            from: self.from.clone(),
            to: self.to.clone(),
            cc: self.cc.clone(),
            bcc: self.bcc.clone(),
            subject: self.subject.clone(),
            attachments,
        }
    }

    fn raw(&self, files: &[mime::Attachment]) -> Result<Vec<u8>, MimeError> {
        let mut headers: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        headers.push(("Message-ID".to_owned(), bracketed(&self.message_id)));
        let reply_to: Vec<String> = self.reply_to.iter().cloned().collect();
        mime::render(&Outgoing {
            from: &self.from,
            to: &self.to,
            cc: &self.cc,
            reply_to: &reply_to,
            subject: &self.subject,
            headers: &headers,
            text: self.text.as_deref(),
            html: self.html.as_deref(),
            attachments: files,
        })
    }
}

impl Local {
    async fn page(&self, cursor: Option<&str>) -> Result<ListResponse, ControlError> {
        let mut request = self
            .http
            .get(format!("{}{SENDING}", self.worker_url))
            .query(&[("per_page", PAGE_SIZE)]);
        if let Some(cursor) = cursor {
            request = request.query(&[("cursor", cursor)]);
        }
        request
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(ControlError::Explorer)?
            .json()
            .await
            .map_err(ControlError::Explorer)
    }

    async fn sent(&self) -> Result<Vec<SentItem>, ControlError> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let page = self.page(cursor.as_deref()).await?;
            all.extend(page.result);
            match page.result_info.cursor {
                Some(next) if page.result_info.has_more => cursor = Some(next),
                _ => return Ok(all),
            }
        }
    }

    async fn detail(&self, message_id: &str) -> Result<SentItem, ControlError> {
        let response: DetailResponse = self
            .http
            .get(format!("{}{SENDING}", self.worker_url))
            .query(&[("email_id", message_id)])
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(ControlError::Explorer)?
            .json()
            .await
            .map_err(ControlError::Explorer)?;
        Ok(response.result)
    }

    async fn file(&self, stem: &str, size: u64) -> Result<Vec<u8>, ControlError> {
        for _ in 0..SAVE_ATTEMPTS {
            let found = saved(&self.saved, stem)
                .await
                .map_err(ControlError::Saved)?
                .filter(|bytes| u64::try_from(bytes.len()) == Ok(size));
            if let Some(bytes) = found {
                return Ok(bytes);
            }
            tokio::time::sleep(POLL).await;
        }
        Err(ControlError::NotSaved(stem.to_owned(), size))
    }

    async fn attachments(&self, item: &SentItem) -> Result<Vec<mime::Attachment>, ControlError> {
        let id = item.message_id.trim_matches(['<', '>']);
        let mut attachments = Vec::with_capacity(item.attachments.len());
        for (index, file) in item.attachments.iter().enumerate() {
            attachments.push(mime::Attachment {
                content: self.file(&format!("{id}-{}", index + 1), file.size).await?,
                filename: Some(file.filename.clone()),
                content_type: file.content_type.clone(),
                content_id: None,
            });
        }
        Ok(attachments)
    }

    async fn post(&self, delivery: &Delivery) -> Result<(), ControlError> {
        for recipient in &delivery.recipients {
            self.http
                .post(format!("{}{ROUTING}", self.worker_url))
                .query(&[("from", delivery.from.as_str()), ("to", recipient.as_str())])
                .body(delivery.raw.clone())
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(ControlError::Routing)?;
        }
        Ok(())
    }

    async fn deliver(&self, delivery: Delivery) -> Result<String, ControlError> {
        let id = uuid::Uuid::new_v4().to_string();
        self.inbound
            .lock()
            .await
            .insert(id.clone(), delivery.clone());
        self.post(&delivery).await?;
        Ok(id)
    }

    async fn loop_back(&self, item: &SentItem) -> Result<(), ControlError> {
        accepted(item.headers.keys())?;
        let recipients: Vec<String> = item
            .to
            .iter()
            .chain(&item.cc)
            .chain(&item.bcc)
            .filter(|address| on_domain(address, &self.domain))
            .map(|address| mime::address(address).to_ascii_lowercase())
            .collect();
        if recipients.is_empty() {
            return Ok(());
        }
        let detail = self.detail(&item.message_id).await?;
        let files = self.attachments(&detail).await?;
        self.deliver(Delivery {
            raw: verified(&detail.raw(&files)?, Verdict::Clean),
            from: mime::address(&detail.from),
            recipients,
        })
        .await
        .map(|_| ())
    }

    async fn watch(self) {
        let mut seen: HashSet<String> = HashSet::new();
        loop {
            match self.sent().await {
                Ok(items) => {
                    for item in items {
                        if seen.insert(item.message_id.clone())
                            && let Err(error) = self.loop_back(&item).await
                        {
                            tracing::error!(error = %Chain(&error), "a sent message was not looped back");
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(error = %Chain(&error), "the captured sends cannot be read");
                }
            }
            tokio::time::sleep(POLL).await;
        }
    }
}

async fn features() -> Json<Features> {
    Json(Features {
        verdicts: true,
        redelivery: true,
        events: Vec::new(),
    })
}

async fn sent(Shared(local): Shared<Local>) -> Result<Json<Vec<control::Sent>>, ControlError> {
    let mut items = local.sent().await?;
    items.sort_by(|left, right| left.sent_at.cmp(&right.sent_at));
    let mut sent = Vec::with_capacity(items.len());
    for item in &items {
        accepted(item.headers.keys())?;
        let files = local.attachments(item).await?;
        sent.push(item.sent(files.iter().map(mime::Attachment::captured).collect()));
    }
    Ok(Json(sent))
}

async fn inbound(
    Shared(local): Shared<Local>,
    Json(inbound): Json<Inbound>,
) -> Result<Json<Accepted>, ControlError> {
    let raw = STANDARD
        .decode(inbound.raw)
        .map_err(|_| ControlError::Raw)?;
    let id = local
        .deliver(Delivery {
            raw: verified(&raw, inbound.verdict),
            from: inbound.from,
            recipients: inbound.recipients,
        })
        .await?;
    Ok(Json(Accepted { id }))
}

async fn redeliver(
    Shared(local): Shared<Local>,
    Path(id): Path<String>,
) -> Result<StatusCode, ControlError> {
    let found = local.inbound.lock().await.get(&id).cloned();
    let delivery = found.ok_or(ControlError::NotFound(id))?;
    local.post(&delivery).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn event() -> ControlError {
    ControlError::NoEvents
}

pub async fn start(settings: Settings) -> io::Result<String> {
    let local = Local {
        http: Client::new(),
        worker_url: Arc::from(settings.worker_url.trim_end_matches('/')),
        domain: Arc::from(settings.domain),
        saved: Arc::from(settings.saved),
        inbound: Arc::new(Mutex::new(HashMap::new())),
    };
    tokio::spawn(local.clone().watch());
    let router = Router::new()
        .route(control::FEATURES, get(features))
        .route(control::SENT, get(sent))
        .route(control::INBOUND, post(inbound))
        .route("/inbound/{id}/redeliver", post(redeliver))
        .route("/sent/{id}/events", post(event))
        .with_state(local);
    let (listener, url) = super::listen().await?;
    super::serve(listener, router);
    Ok(url)
}

#[cfg(test)]
mod tests;
