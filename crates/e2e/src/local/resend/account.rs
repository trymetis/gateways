use axum::Json;
use axum::extract::{Path, State as Shared};
use axum::http::StatusCode;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::webhook::{Target, WebhookSecret};
use super::{ApiError, Fake};

const ENABLED: &str = "enabled";
const REGION: &str = "us-east-1";

#[derive(Debug, Clone, Default)]
pub struct Account {
    domains: Vec<Domain>,
    webhooks: Vec<Webhook>,
}

#[derive(Debug, Clone)]
struct Domain {
    id: String,
    name: String,
    created_at: String,
    receiving: bool,
    verified: bool,
}

#[derive(Debug, Clone)]
struct Webhook {
    id: String,
    created_at: String,
    enabled: bool,
    events: Vec<String>,
    target: Target,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Capabilities {
    receiving: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct NewDomain {
    name: String,
    #[serde(default)]
    capabilities: Capabilities,
}

#[derive(Debug, Deserialize)]
pub struct DomainPatch {
    #[serde(default)]
    capabilities: Capabilities,
}

#[derive(Debug, Deserialize)]
pub struct NewWebhook {
    endpoint: String,
    events: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct WebhookPatch {
    endpoint: Option<String>,
    events: Option<Vec<String>>,
    status: Option<String>,
}

impl Domain {
    fn json(&self) -> Value {
        let status = if self.verified {
            "verified"
        } else {
            "not_started"
        };
        let record = |record: &str, kind: &str, name: &str, value: &str, priority: Option<u16>| {
            json!({
                "record": record,
                "type": kind,
                "name": name,
                "value": value,
                "priority": priority,
                "ttl": "Auto",
                "status": status,
            })
        };
        let bounces = "feedback-smtp.us-east-1.amazonses.com";
        let mut records = vec![
            record("SPF", "MX", "send", bounces, Some(10)),
            record(
                "SPF",
                "TXT",
                "send",
                "v=spf1 include:amazonses.com ~all",
                None,
            ),
            record("DKIM", "TXT", "resend._domainkey", "p=glaze", None),
        ];
        if self.receiving {
            let mail = "inbound-smtp.us-east-1.amazonaws.com";
            records.push(record("Receiving", "MX", "", mail, Some(10)));
        }
        json!({
            "object": "domain",
            "id": self.id,
            "name": self.name,
            "status": status,
            "created_at": self.created_at,
            "region": REGION,
            "records": records,
            "capabilities": {
                "sending": ENABLED,
                "receiving": if self.receiving { ENABLED } else { "disabled" },
            },
        })
    }
}

impl Webhook {
    fn json(&self) -> Value {
        json!({
            "object": "webhook",
            "id": self.id,
            "created_at": self.created_at,
            "status": if self.enabled { ENABLED } else { "disabled" },
            "endpoint": self.target.url,
            "events": self.events,
        })
    }
}

impl Account {
    pub fn sends_from(&self, host: &str) -> bool {
        self.domains
            .iter()
            .any(|domain| domain.verified && domain.name.eq_ignore_ascii_case(host))
    }

    pub fn receives_for(&self, host: &str) -> bool {
        self.sends_from(host)
            && self
                .domains
                .iter()
                .any(|domain| domain.receiving && domain.name.eq_ignore_ascii_case(host))
    }

    pub fn listening(&self, event: &str) -> Vec<Target> {
        self.webhooks
            .iter()
            .filter(|webhook| webhook.enabled && webhook.events.iter().any(|name| name == event))
            .map(|webhook| webhook.target.clone())
            .collect()
    }

    fn domain(&mut self, id: &str) -> Result<&mut Domain, ApiError> {
        self.domains
            .iter_mut()
            .find(|domain| domain.id == id)
            .ok_or_else(|| ApiError::NotFound(id.to_owned()))
    }

    fn webhook(&mut self, id: &str) -> Result<&mut Webhook, ApiError> {
        self.webhooks
            .iter_mut()
            .find(|webhook| webhook.id == id)
            .ok_or_else(|| ApiError::NotFound(id.to_owned()))
    }
}

fn listed(data: &[Value]) -> Json<Value> {
    Json(json!({ "object": "list", "has_more": false, "data": data }))
}

fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub async fn domains(Shared(fake): Shared<Fake>) -> Json<Value> {
    let domains: Vec<Value> = fake
        .state
        .lock()
        .await
        .account
        .domains
        .iter()
        .map(Domain::json)
        .collect();
    listed(&domains)
}

pub async fn add_domain(
    Shared(fake): Shared<Fake>,
    Json(new): Json<NewDomain>,
) -> (StatusCode, Json<Value>) {
    let domain = Domain {
        id: id(),
        name: new.name,
        created_at: Timestamp::now().to_string(),
        receiving: new.capabilities.receiving.as_deref() == Some(ENABLED),
        verified: false,
    };
    let answer = domain.json();
    fake.state.lock().await.account.domains.push(domain);
    (StatusCode::CREATED, Json(answer))
}

pub async fn domain(
    Shared(fake): Shared<Fake>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let mut state = fake.state.lock().await;
    Ok(Json(state.account.domain(&id)?.json()))
}

pub async fn change_domain(
    Shared(fake): Shared<Fake>,
    Path(id): Path<String>,
    Json(patch): Json<DomainPatch>,
) -> Result<Json<Value>, ApiError> {
    let mut state = fake.state.lock().await;
    if let Some(receiving) = patch.capabilities.receiving {
        state.account.domain(&id)?.receiving = receiving == ENABLED;
    }
    drop(state);
    Ok(Json(json!({ "object": "domain", "id": id })))
}

pub async fn verify_domain(
    Shared(fake): Shared<Fake>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    fake.state.lock().await.account.domain(&id)?.verified = true;
    Ok(Json(json!({ "object": "domain", "id": id })))
}

pub async fn webhooks(Shared(fake): Shared<Fake>) -> Json<Value> {
    let webhooks: Vec<Value> = fake
        .state
        .lock()
        .await
        .account
        .webhooks
        .iter()
        .map(Webhook::json)
        .collect();
    listed(&webhooks)
}

pub async fn add_webhook(
    Shared(fake): Shared<Fake>,
    Json(new): Json<NewWebhook>,
) -> (StatusCode, Json<Value>) {
    let (secret, text) = WebhookSecret::random();
    let webhook = Webhook {
        id: id(),
        created_at: Timestamp::now().to_string(),
        enabled: true,
        events: new.events,
        target: Target {
            url: new.endpoint,
            secret,
        },
    };
    let answer = json!({ "object": "webhook", "id": webhook.id, "signing_secret": text });
    fake.state.lock().await.account.webhooks.push(webhook);
    (StatusCode::CREATED, Json(answer))
}

pub async fn change_webhook(
    Shared(fake): Shared<Fake>,
    Path(id): Path<String>,
    Json(patch): Json<WebhookPatch>,
) -> Result<Json<Value>, ApiError> {
    let mut state = fake.state.lock().await;
    let webhook = state.account.webhook(&id)?;
    if let Some(endpoint) = patch.endpoint {
        webhook.target.url = endpoint;
    }
    if let Some(events) = patch.events {
        webhook.events = events;
    }
    if let Some(status) = patch.status {
        webhook.enabled = status == ENABLED;
    }
    drop(state);
    Ok(Json(json!({ "object": "webhook", "id": id })))
}

pub async fn rotate_secret(
    Shared(fake): Shared<Fake>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (secret, text) = WebhookSecret::random();
    fake.state.lock().await.account.webhook(&id)?.target.secret = secret;
    Ok(Json(
        json!({ "object": "webhook", "id": id, "signing_secret": text }),
    ))
}

pub async fn delete_webhook(
    Shared(fake): Shared<Fake>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let mut state = fake.state.lock().await;
    state.account.webhook(&id)?;
    state.account.webhooks.retain(|webhook| webhook.id != id);
    drop(state);
    Ok(Json(
        json!({ "object": "webhook", "id": id, "deleted": true }),
    ))
}
