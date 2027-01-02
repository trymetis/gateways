use std::time::Duration;

use metis_gateway_config::Secret;
use reqwest::header::RETRY_AFTER;
use reqwest::multipart::{Form, Part};
use reqwest::{Client, Method, RequestBuilder, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::answer::DnsRecord;
use crate::keys;

const ROOT: &str = "https://api.cloudflare.com/client/v4";
const ANSWER_WITHIN: Duration = Duration::from_mins(2);
const DEFAULT_PAUSE: Duration = Duration::from_secs(10);
const ATTEMPTS: usize = 40;
const RULES_PER_PAGE: usize = 50;

#[derive(Debug, thiserror::Error)]
pub enum CloudflareError {
    #[error("Cloudflare cannot be reached")]
    Unreachable(#[source] reqwest::Error),
    #[error("Cloudflare refused to {step}: {reason}")]
    Refused {
        step: &'static str,
        status: StatusCode,
        reason: String,
    },
    #[error("Cloudflare's answer cannot be read, asked to {0}")]
    Unreadable(&'static str),
}

impl CloudflareError {
    const fn is_missing(&self) -> bool {
        matches!(
            self,
            Self::Refused {
                status: StatusCode::NOT_FOUND,
                ..
            }
        )
    }
}

type Result<T> = std::result::Result<T, CloudflareError>;

trait Missing<T> {
    fn or_missing(self) -> Result<Option<T>>;
}

impl<T> Missing<T> for Result<T> {
    fn or_missing(self) -> Result<Option<T>> {
        match self {
            Ok(found) => Ok(Some(found)),
            Err(error) if error.is_missing() => Ok(None),
            Err(error) => Err(error),
        }
    }
}

#[derive(Debug, Deserialize)]
struct Problem {
    message: String,
}

#[derive(Debug, Deserialize)]
struct Envelope {
    #[serde(default)]
    errors: Vec<Problem>,
    #[serde(default)]
    result: Value,
}

#[derive(Debug, Clone, Deserialize)]
struct Account {
    id: String,
}

#[derive(Debug, Clone, Deserialize)]
struct FoundZone {
    id: String,
    name: String,
    account: Account,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    pub id: String,
    pub account: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Record {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub content: String,
    #[serde(default)]
    pub priority: Option<u16>,
}

#[derive(Debug, Deserialize)]
struct Database {
    uuid: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct Token {
    id: String,
}

#[derive(Debug, Deserialize)]
struct Object {
    key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Binding {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WorkerSettings {
    #[serde(default)]
    bindings: Vec<Binding>,
}

#[derive(Debug, Deserialize)]
struct Subdomain {
    subdomain: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Matcher {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub value: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Rule {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub matchers: Vec<Matcher>,
    #[serde(default)]
    pub actions: Vec<Action>,
}

#[derive(Debug, Deserialize)]
struct RoutingSettings {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
struct SendingDomain {
    name: String,
    tag: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub media_type: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub struct Cloudflare {
    client: Client,
    token: Secret,
}

fn problems(answer: &[u8], status: StatusCode) -> String {
    let messages: Vec<String> = serde_json::from_slice::<Envelope>(answer)
        .map_or_default(|envelope| envelope.errors)
        .into_iter()
        .map(|problem| problem.message)
        .collect();
    if messages.is_empty() {
        format!("it answered {status}")
    } else {
        messages.join("; ")
    }
}

impl Cloudflare {
    pub fn new(token: Secret) -> Result<Self> {
        let client = Client::builder()
            .timeout(ANSWER_WITHIN)
            .build()
            .map_err(CloudflareError::Unreachable)?;
        Ok(Self { client, token })
    }

    fn request(&self, step: &'static str, method: Method, path: &[&str]) -> Result<RequestBuilder> {
        let mut url = Url::parse(ROOT).map_err(|_| CloudflareError::Unreadable(step))?;
        url.path_segments_mut()
            .map_err(|()| CloudflareError::Unreadable(step))?
            .extend(path);
        let request = self.client.request(method, url);
        Ok(request.bearer_auth(self.token.expose()))
    }

    async fn send(&self, step: &'static str, request: RequestBuilder) -> Result<Value> {
        let mut request = request;
        for _ in 0..ATTEMPTS {
            let again = request.try_clone();
            let response = request.send().await.map_err(CloudflareError::Unreachable)?;
            let status = response.status();
            if status == StatusCode::TOO_MANY_REQUESTS
                && let Some(again) = again
            {
                let pause = response
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|seconds| seconds.to_str().ok()?.parse().ok())
                    .map_or(DEFAULT_PAUSE, Duration::from_secs);
                tokio::time::sleep(pause).await;
                request = again;
                continue;
            }
            let answer = response
                .bytes()
                .await
                .map_err(CloudflareError::Unreachable)?;
            if !status.is_success() {
                let reason = problems(&answer, status);
                return Err(CloudflareError::Refused {
                    step,
                    status,
                    reason,
                });
            }
            return serde_json::from_slice::<Envelope>(&answer)
                .map(|envelope| envelope.result)
                .map_err(|_| CloudflareError::Unreadable(step));
        }
        Err(CloudflareError::Refused {
            step,
            status: StatusCode::TOO_MANY_REQUESTS,
            reason: "too many requests were made".to_owned(),
        })
    }

    async fn read<T: DeserializeOwned>(
        &self,
        step: &'static str,
        request: RequestBuilder,
    ) -> Result<T> {
        let result = self.send(step, request).await?;
        serde_json::from_value(result).map_err(|_| CloudflareError::Unreadable(step))
    }

    async fn act(&self, step: &'static str, request: RequestBuilder) -> Result<()> {
        self.send(step, request).await.map(|_| ())
    }

    pub async fn zone(&self, domain: &str) -> Result<Option<Zone>> {
        let step = "find the domain";
        let request = self.request(step, Method::GET, &["zones"])?;
        let zones: Vec<FoundZone> = self.read(step, request.query(&[("name", domain)])).await?;
        Ok(zones
            .into_iter()
            .find(|zone| zone.name == domain)
            .map(|zone| Zone {
                id: zone.id,
                account: zone.account.id,
            }))
    }

    pub async fn records(&self, zone: &str, kind: &str, name: &str) -> Result<Vec<Record>> {
        let step = "list the DNS records";
        let request = self.request(step, Method::GET, &["zones", zone, "dns_records"])?;
        self.read(step, request.query(&[("type", kind), ("name.exact", name)]))
            .await
    }

    pub async fn add_record(&self, zone: &str, record: &DnsRecord) -> Result<()> {
        let step = "add a DNS record";
        let mut body = json!({
            "type": record.kind,
            "name": record.name,
            "content": record.value,
            "ttl": 1,
        });
        if let Some(priority) = record.priority {
            body["priority"] = json!(priority);
        }
        let request = self.request(step, Method::POST, &["zones", zone, "dns_records"])?;
        self.act(step, request.json(&body)).await
    }

    pub async fn database(&self, account: &str, name: &str) -> Result<Option<String>> {
        let step = "list the D1 databases";
        let request = self.request(step, Method::GET, &["accounts", account, "d1", "database"])?;
        let databases: Vec<Database> = self.read(step, request.query(&[("name", name)])).await?;
        Ok(databases
            .into_iter()
            .find(|database| database.name == name)
            .map(|database| database.uuid))
    }

    pub async fn create_database(&self, account: &str, name: &str) -> Result<String> {
        let step = "create the D1 database";
        let request = self.request(step, Method::POST, &["accounts", account, "d1", "database"])?;
        let database: Database = self
            .read(step, request.json(&json!({ "name": name })))
            .await?;
        Ok(database.uuid)
    }

    pub async fn delete_database(&self, account: &str, id: &str) -> Result<()> {
        let step = "delete the D1 database";
        let path = ["accounts", account, "d1", "database", id];
        self.act(step, self.request(step, Method::DELETE, &path)?)
            .await
    }

    pub async fn has_bucket(&self, account: &str, name: &str) -> Result<bool> {
        let step = "find the R2 bucket";
        let path = ["accounts", account, "r2", "buckets", name];
        let request = self.request(step, Method::GET, &path)?;
        Ok(self.act(step, request).await.or_missing()?.is_some())
    }

    pub async fn create_bucket(&self, account: &str, name: &str) -> Result<()> {
        let step = "create the R2 bucket";
        let request = self.request(step, Method::POST, &["accounts", account, "r2", "buckets"])?;
        self.act(step, request.json(&json!({ "name": name }))).await
    }

    pub async fn delete_bucket(&self, account: &str, name: &str) -> Result<()> {
        let step = "delete the R2 bucket";
        let path = ["accounts", account, "r2", "buckets", name];
        self.act(step, self.request(step, Method::DELETE, &path)?)
            .await
    }

    pub async fn objects(&self, account: &str, bucket: &str) -> Result<Vec<String>> {
        let step = "list the files in the R2 bucket";
        let path = ["accounts", account, "r2", "buckets", bucket, "objects"];
        let objects: Vec<Object> = self
            .read(step, self.request(step, Method::GET, &path)?)
            .await?;
        Ok(objects.into_iter().map(|object| object.key).collect())
    }

    pub async fn delete_object(&self, account: &str, bucket: &str, key: &str) -> Result<()> {
        let step = "delete a file from the R2 bucket";
        let mut path = vec!["accounts", account, "r2", "buckets", bucket, "objects"];
        path.extend(key.split('/'));
        self.act(step, self.request(step, Method::DELETE, &path)?)
            .await
    }

    pub async fn storage_keys(&self, account: &str) -> Result<(String, String)> {
        let step = "name the API token";
        let persons = self.request(step, Method::GET, &["user", "tokens", "verify"])?;
        let token: Token = match self.read(step, persons).await {
            Err(CloudflareError::Refused { .. }) => {
                let path = ["accounts", account, "tokens", "verify"];
                self.read(step, self.request(step, Method::GET, &path)?)
                    .await?
            }
            answer => answer?,
        };
        Ok((token.id, keys::hashed(self.token.expose())))
    }

    pub async fn allow_origin(&self, account: &str, bucket: &str, origin: &str) -> Result<()> {
        let step = "let the app use the R2 bucket";
        let path = ["accounts", account, "r2", "buckets", bucket, "cors"];
        let rules = json!({ "rules": [{
            "allowed": {
                "origins": [origin],
                "methods": ["GET", "PUT"],
                "headers": ["content-type"],
            },
        }] });
        self.act(step, self.request(step, Method::PUT, &path)?.json(&rules))
            .await
    }

    pub async fn worker(&self, account: &str, name: &str) -> Result<Option<Vec<Binding>>> {
        let step = "read the Worker's settings";
        let path = ["accounts", account, "workers", "scripts", name, "settings"];
        let settings: Option<WorkerSettings> = self
            .read(step, self.request(step, Method::GET, &path)?)
            .await
            .or_missing()?;
        Ok(settings.map(|settings| settings.bindings))
    }

    pub async fn upload(
        &self,
        account: &str,
        name: &str,
        metadata: &Value,
        modules: &[Module],
    ) -> Result<()> {
        let step = "upload the Worker";
        let json_part = Part::text(metadata.to_string())
            .mime_str("application/json")
            .map_err(CloudflareError::Unreachable)?;
        let mut form = Form::new().part("metadata", json_part);
        for module in modules {
            let part = Part::bytes(module.bytes.clone())
                .file_name(module.name.clone())
                .mime_str(module.media_type)
                .map_err(CloudflareError::Unreachable)?;
            form = form.part(module.name.clone(), part);
        }
        let path = ["accounts", account, "workers", "scripts", name];
        let request = self.request(step, Method::PUT, &path)?;
        self.act(step, request.multipart(form)).await
    }

    pub async fn change_bindings(
        &self,
        account: &str,
        name: &str,
        bindings: &[Value],
    ) -> Result<()> {
        let step = "change the Worker's settings";
        let settings = Part::text(json!({ "bindings": bindings }).to_string())
            .mime_str("application/json")
            .map_err(CloudflareError::Unreachable)?;
        let path = ["accounts", account, "workers", "scripts", name, "settings"];
        let request = self.request(step, Method::PATCH, &path)?;
        self.act(
            step,
            request.multipart(Form::new().part("settings", settings)),
        )
        .await
    }

    pub async fn delete_worker(&self, account: &str, name: &str) -> Result<bool> {
        let step = "delete the Worker";
        let path = ["accounts", account, "workers", "scripts", name];
        let request = self.request(step, Method::DELETE, &path)?;
        Ok(self.act(step, request).await.or_missing()?.is_some())
    }

    pub async fn schedule(&self, account: &str, name: &str, crons: &[String]) -> Result<()> {
        let step = "schedule the Worker's daily job";
        let path = ["accounts", account, "workers", "scripts", name, "schedules"];
        let crons: Vec<Value> = crons.iter().map(|cron| json!({ "cron": cron })).collect();
        let request = self.request(step, Method::PUT, &path)?;
        self.act(step, request.json(&crons)).await
    }

    pub async fn serve_on_workers_dev(&self, account: &str, name: &str) -> Result<()> {
        let step = "give the Worker its address";
        let path = ["accounts", account, "workers", "scripts", name, "subdomain"];
        let request = self.request(step, Method::POST, &path)?;
        let body = json!({ "enabled": true, "previews_enabled": false });
        self.act(step, request.json(&body)).await
    }

    pub async fn workers_dev(&self, account: &str) -> Result<Option<String>> {
        let step = "read the account's workers.dev name";
        let path = ["accounts", account, "workers", "subdomain"];
        let subdomain: Option<Subdomain> = self
            .read(step, self.request(step, Method::GET, &path)?)
            .await
            .or_missing()?;
        Ok(subdomain.map(|found| found.subdomain))
    }

    pub async fn routes_mail(&self, zone: &str) -> Result<bool> {
        let step = "read the Email Routing settings";
        let path = ["zones", zone, "email", "routing"];
        let settings: Option<RoutingSettings> = self
            .read(step, self.request(step, Method::GET, &path)?)
            .await
            .or_missing()?;
        Ok(settings.is_some_and(|settings| settings.enabled))
    }

    pub async fn route_mail(&self, zone: &str) -> Result<()> {
        let step = "turn on Email Routing";
        let path = ["zones", zone, "email", "routing", "dns"];
        let request = self.request(step, Method::POST, &path)?;
        self.act(step, request.json(&json!({}))).await
    }

    pub async fn routing_records(&self, zone: &str) -> Result<Vec<Record>> {
        let step = "read the Email Routing DNS records";
        let path = ["zones", zone, "email", "routing", "dns"];
        self.read(step, self.request(step, Method::GET, &path)?)
            .await
    }

    pub async fn rules(&self, zone: &str) -> Result<Vec<Rule>> {
        let step = "list the Email Routing rules";
        let path = ["zones", zone, "email", "routing", "rules"];
        let mut all = Vec::new();
        for page in 1_usize.. {
            let request = self.request(step, Method::GET, &path)?;
            let query = [("page", page), ("per_page", RULES_PER_PAGE)];
            let rules: Vec<Rule> = self.read(step, request.query(&query)).await?;
            let last = rules.len() < RULES_PER_PAGE;
            all.extend(rules);
            if last {
                break;
            }
        }
        Ok(all)
    }

    pub async fn add_rule(&self, zone: &str, rule: &Value) -> Result<()> {
        let step = "add an Email Routing rule";
        let path = ["zones", zone, "email", "routing", "rules"];
        self.act(step, self.request(step, Method::POST, &path)?.json(rule))
            .await
    }

    pub async fn delete_rule(&self, zone: &str, id: &str) -> Result<()> {
        let step = "delete an Email Routing rule";
        let path = ["zones", zone, "email", "routing", "rules", id];
        self.act(step, self.request(step, Method::DELETE, &path)?)
            .await
    }

    pub async fn catch_all(&self, zone: &str) -> Result<Option<Rule>> {
        let step = "read the catch-all rule";
        let path = ["zones", zone, "email", "routing", "rules", "catch_all"];
        self.read(step, self.request(step, Method::GET, &path)?)
            .await
            .or_missing()
    }

    pub async fn set_catch_all(&self, zone: &str, rule: &Value) -> Result<()> {
        let step = "change the catch-all rule";
        let path = ["zones", zone, "email", "routing", "rules", "catch_all"];
        self.act(step, self.request(step, Method::PUT, &path)?.json(rule))
            .await
    }

    pub async fn sending_domain(&self, zone: &str, domain: &str) -> Result<Option<String>> {
        let step = "list the Email Sending domains";
        let path = ["zones", zone, "email", "sending", "subdomains"];
        let domains: Vec<SendingDomain> = self
            .read(step, self.request(step, Method::GET, &path)?)
            .await?;
        Ok(domains
            .into_iter()
            .find(|found| found.name == domain)
            .map(|found| found.tag))
    }

    pub async fn add_sending_domain(&self, zone: &str, domain: &str) -> Result<String> {
        let step = "turn on Email Sending";
        let path = ["zones", zone, "email", "sending", "subdomains"];
        let request = self.request(step, Method::POST, &path)?;
        let created: SendingDomain = self
            .read(step, request.json(&json!({ "name": domain })))
            .await?;
        Ok(created.tag)
    }

    pub async fn sending_records(&self, zone: &str, tag: &str) -> Result<Vec<Record>> {
        let step = "read the Email Sending DNS records";
        let path = ["zones", zone, "email", "sending", "subdomains", tag, "dns"];
        self.read(step, self.request(step, Method::GET, &path)?)
            .await
    }
}
