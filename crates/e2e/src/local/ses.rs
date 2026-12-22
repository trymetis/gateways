mod mailbox;
mod provision;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use aws_config::{BehaviorVersion, Region, SdkConfig};
use aws_sdk_lambda::types::InvocationType;
use aws_sdk_s3::primitives::ByteStream;
use axum::extract::{Path, State as Shared};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use metis_gateway_contract::backend::{BackendError, Chain};
use reqwest::Client;
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use self::mailbox::{Captured, Mailbox};
use self::provision::{Plan, ProvisionError, Provisioned};
use super::mime;
use crate::control::{self, Accepted, Event, EventKind, Features, Inbound, Verdict};

const MAILBOX: &str = "/_aws/ses";
const POLL: Duration = Duration::from_millis(500);
const LOOP_DELAY: Duration = Duration::from_millis(500);
const ACCESS_KEY: &str = "test";
const CONFIGURATION_SET: &str = "metis-gateway-ses";

#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("the function package {0} cannot be read: {1}")]
    Zip(PathBuf, #[source] std::io::Error),
    #[error(transparent)]
    Provision(#[from] ProvisionError),
    #[error("the gateway URL cannot be written to {0}: {1}")]
    UrlFile(PathBuf, #[source] std::io::Error),
    #[error("{0} cannot be bound: {1}")]
    Bind(SocketAddr, #[source] std::io::Error),
    #[error("the control API stopped: {0}")]
    Serve(#[source] std::io::Error),
}

#[derive(Debug, thiserror::Error)]
enum ControlError {
    #[error("Floci's mailbox cannot be read")]
    Mailbox(#[source] reqwest::Error),
    #[error("Floci refused to {step}")]
    Aws {
        step: &'static str,
        #[source]
        reason: BackendError,
    },
    #[error("raw is not base64")]
    Raw,
    #[error("no message has the id {0}")]
    NotFound(String),
    #[error("the event cannot be written: {0}")]
    Json(#[from] serde_json::Error),
}

impl IntoResponse for ControlError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Raw => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Mailbox(_) | Self::Aws { .. } | Self::Json(_) => StatusCode::BAD_GATEWAY,
        };
        (status, Chain(&self).to_string()).into_response()
    }
}

fn aws<E: Error + Send + Sync + 'static>(step: &'static str) -> impl FnOnce(E) -> ControlError {
    move |error| ControlError::Aws {
        step,
        reason: BackendError::new(error),
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub floci_url: String,
    pub region: String,
    pub zip: PathBuf,
    pub domain: String,
    pub database_url: String,
    pub bucket: String,
    pub inbound_prefix: String,
    pub control_listen: SocketAddr,
    pub url_file: PathBuf,
    pub ca_file: Option<PathBuf>,
    pub gateway_env: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
struct Delivery {
    from: String,
    recipients: Vec<String>,
    verdict: Verdict,
}

#[derive(Debug, Clone)]
struct Local {
    config: SdkConfig,
    http: Client,
    floci_url: Arc<str>,
    domain: Arc<str>,
    bucket: Arc<str>,
    inbound_prefix: Arc<str>,
    provisioned: Arc<Provisioned>,
    inbound: Arc<Mutex<HashMap<String, Delivery>>>,
}

fn environment(settings: &Settings) -> HashMap<String, String> {
    let mut variables: HashMap<String, String> = settings.gateway_env.iter().cloned().collect();
    for (name, value) in [
        ("DATABASE_URL", settings.database_url.clone()),
        ("S3_BUCKET", settings.bucket.clone()),
        ("S3_ENDPOINT", settings.floci_url.clone()),
        ("S3_PATH_STYLE", "true".to_owned()),
        ("SES_CONFIGURATION_SET", CONFIGURATION_SET.to_owned()),
        ("SES_INBOUND_PREFIX", settings.inbound_prefix.clone()),
    ] {
        variables.insert(name.to_owned(), value);
    }
    if let Some(ca) = &settings.ca_file {
        variables.insert("SSL_CERT_FILE".to_owned(), ca.display().to_string());
    }
    variables
}

fn on_domain(address: &str, domain: &str) -> bool {
    mime::address(address)
        .rsplit_once('@')
        .is_some_and(|(_, host)| host.eq_ignore_ascii_case(domain))
}

impl Local {
    async fn mailbox(&self) -> Result<Vec<Captured>, ControlError> {
        let response = self
            .http
            .get(format!("{}{MAILBOX}", self.floci_url))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(ControlError::Mailbox)?;
        let mailbox: Mailbox = response.json().await.map_err(ControlError::Mailbox)?;
        Ok(mailbox.messages)
    }

    async fn invoke(&self, id: &str, delivery: &Delivery) -> Result<(), ControlError> {
        let event = mailbox::receipt(
            id,
            &delivery.from,
            &delivery.recipients,
            delivery.verdict,
            &self.provisioned.function_arn,
        );
        aws_sdk_lambda::Client::new(&self.config)
            .invoke()
            .function_name(&self.provisioned.function_arn)
            .invocation_type(InvocationType::Event)
            .payload(aws_sdk_lambda::primitives::Blob::new(serde_json::to_vec(
                &event,
            )?))
            .send()
            .await
            .map_err(aws("invoke the function with a receipt"))?;
        Ok(())
    }

    async fn deliver(&self, raw: Vec<u8>, delivery: Delivery) -> Result<String, ControlError> {
        let id = uuid::Uuid::new_v4().simple().to_string();
        aws_sdk_s3::Client::from_conf(
            aws_sdk_s3::config::Builder::from(&self.config)
                .force_path_style(true)
                .build(),
        )
        .put_object()
        .bucket(&*self.bucket)
        .key(format!("{}{id}", self.inbound_prefix))
        .body(ByteStream::from(raw))
        .send()
        .await
        .map_err(aws("store the received message"))?;
        self.inbound
            .lock()
            .await
            .insert(id.clone(), delivery.clone());
        self.invoke(&id, &delivery).await?;
        Ok(id)
    }

    async fn tags(&self, id: &str) -> BTreeMap<String, Vec<String>> {
        let insights = aws_sdk_sesv2::Client::new(&self.config)
            .get_message_insights()
            .message_id(id)
            .send()
            .await;
        match insights {
            Ok(found) => {
                let mut tags: BTreeMap<String, Vec<String>> = BTreeMap::new();
                for tag in found.email_tags() {
                    tags.entry(tag.name().to_owned())
                        .or_default()
                        .push(tag.value().to_owned());
                }
                tags
            }
            Err(error) => {
                tracing::warn!(id, error = %Chain(&error), "the message's tags cannot be read");
                BTreeMap::new()
            }
        }
    }

    async fn publish(&self, kind: EventKind, captured: &Captured) -> Result<(), ControlError> {
        let tags = self.tags(&captured.id).await;
        let event = mailbox::sending_event(kind, &captured.sent(), &tags);
        aws_sdk_sns::Client::new(&self.config)
            .publish()
            .topic_arn(&self.provisioned.topic_arn)
            .message(serde_json::to_string(&event)?)
            .send()
            .await
            .map_err(aws("publish a sending event"))?;
        Ok(())
    }

    async fn loop_back(&self, captured: Captured) -> Result<(), ControlError> {
        let recipients: Vec<String> = captured
            .recipients()
            .iter()
            .filter(|address| on_domain(address, &self.domain))
            .map(|address| mime::address(address).to_ascii_lowercase())
            .collect();
        if let Some(raw) = captured.delivered().filter(|_| !recipients.is_empty()) {
            self.deliver(
                raw,
                Delivery {
                    from: mime::address(&captured.source),
                    recipients,
                    verdict: Verdict::Clean,
                },
            )
            .await?;
        }
        tokio::time::sleep(LOOP_DELAY).await;
        self.publish(EventKind::Delivered, &captured).await
    }

    async fn watch(self) {
        let mut seen: HashSet<String> = HashSet::new();
        loop {
            match self.mailbox().await {
                Ok(messages) => {
                    for captured in messages {
                        if seen.insert(captured.id.clone())
                            && let Err(error) = self.loop_back(captured).await
                        {
                            tracing::error!(error = %Chain(&error), "a sent message was not looped back");
                        }
                    }
                }
                Err(error) => tracing::warn!(error = %Chain(&error), "the mailbox cannot be read"),
            }
            tokio::time::sleep(POLL).await;
        }
    }
}

async fn features() -> Json<Features> {
    Json(Features {
        verdicts: true,
        redelivery: true,
        events: vec![EventKind::Delivered, EventKind::Bounced, EventKind::Failed],
    })
}

async fn sent(Shared(local): Shared<Local>) -> Result<Json<Vec<control::Sent>>, ControlError> {
    let messages = local.mailbox().await?;
    Ok(Json(messages.iter().map(Captured::sent).collect()))
}

async fn inbound(
    Shared(local): Shared<Local>,
    Json(inbound): Json<Inbound>,
) -> Result<Json<Accepted>, ControlError> {
    let raw = STANDARD
        .decode(inbound.raw)
        .map_err(|_| ControlError::Raw)?;
    let id = local
        .deliver(
            raw,
            Delivery {
                from: inbound.from,
                recipients: inbound.recipients,
                verdict: inbound.verdict,
            },
        )
        .await?;
    Ok(Json(Accepted { id }))
}

async fn redeliver(
    Shared(local): Shared<Local>,
    Path(id): Path<String>,
) -> Result<StatusCode, ControlError> {
    let found = local.inbound.lock().await.get(&id).cloned();
    let delivery = found.ok_or_else(|| ControlError::NotFound(id.clone()))?;
    local.invoke(&id, &delivery).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn event(
    Shared(local): Shared<Local>,
    Path(id): Path<String>,
    Json(event): Json<Event>,
) -> Result<StatusCode, ControlError> {
    let messages = local.mailbox().await?;
    let captured = messages
        .into_iter()
        .find(|captured| captured.id == id)
        .ok_or(ControlError::NotFound(id))?;
    local.publish(event.kind, &captured).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn aws_config(settings: &Settings) -> SdkConfig {
    aws_config::defaults(BehaviorVersion::latest())
        .endpoint_url(&settings.floci_url)
        .region(Region::new(settings.region.clone()))
        .credentials_provider(aws_sdk_s3::config::Credentials::new(
            ACCESS_KEY, ACCESS_KEY, None, None, "e2e",
        ))
        .load()
        .await
}

pub async fn run(settings: Settings) -> Result<(), LocalError> {
    let zip = tokio::fs::read(&settings.zip)
        .await
        .map_err(|error| LocalError::Zip(settings.zip.clone(), error))?;
    let config = aws_config(&settings).await;
    let plan = Plan {
        floci_url: settings.floci_url.clone(),
        domain: settings.domain.clone(),
        bucket: settings.bucket.clone(),
        configuration_set: CONFIGURATION_SET.to_owned(),
        zip,
        environment: environment(&settings),
    };
    let provisioned = provision::provision(&config, &plan).await?;
    tokio::fs::write(&settings.url_file, &provisioned.gateway_url)
        .await
        .map_err(|error| LocalError::UrlFile(settings.url_file.clone(), error))?;
    tracing::info!(url = %provisioned.gateway_url, "the SES gateway is deployed in Floci");
    let local = Local {
        config,
        http: Client::new(),
        floci_url: Arc::from(settings.floci_url.trim_end_matches('/')),
        domain: Arc::from(settings.domain),
        bucket: Arc::from(settings.bucket),
        inbound_prefix: Arc::from(settings.inbound_prefix),
        provisioned: Arc::new(provisioned),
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
    let listener = TcpListener::bind(settings.control_listen)
        .await
        .map_err(|error| LocalError::Bind(settings.control_listen, error))?;
    tracing::info!(control = %settings.control_listen, "the SES local is listening");
    axum::serve(listener, router)
        .await
        .map_err(LocalError::Serve)
}

#[must_use]
pub fn parse_env(value: &str) -> Option<(String, String)> {
    value
        .split_once('=')
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .filter(|(name, _)| !name.is_empty())
}
