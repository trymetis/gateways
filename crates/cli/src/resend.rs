mod environment;
mod names;

use metis_gateway_config::{Secret, settings};
use metis_gateway_contract::address::Domain;
use metis_gateway_contract::web::GatewayUrl;
use resend_rs::Resend;
use resend_rs::events::EmailEventType;
use resend_rs::list_opts::ListOptions;
use resend_rs::types::{
    CreateDomainOptions, CreateWebhookOptions, Domain as ResendDomain, DomainId, DomainRecord,
    UpdateWebhookOptions, VerifyDomainOptions, Webhook as Registered, WebhookStatus,
};
use serde_json::json;

pub use self::environment::{Environment, OwnSettings};
use crate::answer::{DnsRecord, Run};
use crate::env;
use crate::error::CliError;
use crate::keys::NewKeys;
use crate::output::print_progress;
use crate::setting::{self, Change};

pub const PROVIDER: &str = "resend";
const WEBHOOK_PATH: &str = "/resend/webhook";
const API_KEY: &str = "RESEND_API_KEY";
const WEBHOOK_SECRET: &str = "RESEND_WEBHOOK_SECRET";
const WEBHOOK_URL: &str = "RESEND_WEBHOOK_URL";
const PLAIN_HTTP: &str = "http:";
const HEARD: [EmailEventType; 7] = [
    EmailEventType::EmailReceived,
    EmailEventType::EmailSent,
    EmailEventType::EmailDelivered,
    EmailEventType::EmailDeliveryDelayed,
    EmailEventType::EmailBounced,
    EmailEventType::EmailFailed,
    EmailEventType::EmailSuppressed,
];

#[derive(Debug, thiserror::Error)]
pub enum ResendError {
    #[error("Resend did not {step}")]
    Refused {
        step: &'static str,
        #[source]
        reason: resend_rs::Error,
    },
    #[error("STORAGE_TRANSFER is links only where the files are in a bucket, named by S3_BUCKET")]
    NoLinks,
    #[error(
        "Resend cannot reach {0}; give its webhook another address with --webhook-url, or let the gateway ask for its mail with --no-webhook"
    )]
    Private(String),
}

impl ResendError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Refused { .. } => "resend",
            Self::NoLinks => "setting",
            Self::Private(_) => "usage",
        }
    }
}

fn refused(step: &'static str) -> impl FnOnce(resend_rs::Error) -> ResendError {
    move |reason| ResendError::Refused { step, reason }
}

#[settings(prefix = "RESEND_")]
#[derive(Debug)]
struct ResendSettings {
    api_key: Secret,
    #[setting(default = "https://api.resend.com".to_owned())]
    base_url: String,
}

#[derive(Debug)]
pub struct Site {
    resend: Resend,
    api_key: Secret,
    base_url: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Webhook {
    pub address: Option<String>,
    pub secret: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Container {
    environment: Environment,
}

pub fn container(domain: &Domain) -> Option<Container> {
    environment::current(&env::variables(), domain)
        .filter(|environment| environment.contains_key(API_KEY))
        .map(|environment| Container { environment })
}

fn trimmed(address: &str) -> &str {
    address.trim_end_matches('/')
}

pub fn endpoint(address: &str) -> String {
    format!("{}{WEBHOOK_PATH}", trimmed(address))
}

pub fn heard_at(
    url: &GatewayUrl,
    given: Option<&GatewayUrl>,
    current: Option<&Container>,
) -> Result<Option<String>, ResendError> {
    if let Some(given) = given {
        return Ok(Some(endpoint(given.as_str())));
    }
    if let Some(current) = current {
        if !current.environment.contains_key(WEBHOOK_SECRET) {
            return Ok(None);
        }
        if let Some(kept) = current.environment.get(WEBHOOK_URL) {
            return Ok(Some(endpoint(kept)));
        }
    }
    if url.as_str().starts_with(PLAIN_HTTP) {
        return Err(ResendError::Private(trimmed(url.as_str()).to_owned()));
    }
    Ok(Some(endpoint(url.as_str())))
}

impl Container {
    pub fn webhook(&self) -> Option<String> {
        self.environment.get(WEBHOOK_SECRET)?;
        self.environment
            .get(WEBHOOK_URL)
            .or_else(|| self.environment.get(setting::URL))
            .map(|address| endpoint(address))
    }

    pub fn url(&self) -> Option<String> {
        self.environment.get(setting::URL).cloned()
    }

    fn with(&self, name: &str, value: String) -> Result<Run, CliError> {
        let mut environment = self.environment.clone();
        environment.insert(name.to_owned(), value);
        environment::run(environment, None)
    }

    pub fn set(&self, change: &Change) -> Result<Run, CliError> {
        let mut environment = self.environment.clone();
        change.check(environment.clone().into_iter().collect())?;
        if change.asks_for_links() && !environment.contains_key(environment::BUCKET) {
            return Err(ResendError::NoLinks.into());
        }
        match &change.value {
            Some(value) => environment.insert(change.name.clone(), value.clone()),
            None => environment.remove(&change.name),
        };
        environment::run(environment, None)
    }

    pub fn replace_admin_key(&self, hash: String) -> Result<Run, CliError> {
        self.with(setting::ADMIN_KEY, hash)
    }

    pub fn add_signing_key(&self, key: &str) -> Result<Run, CliError> {
        let keys = self.environment.get(setting::SIGNING_KEYS);
        let keys = setting::signing_keys(key, keys.map(String::as_str));
        self.with(setting::SIGNING_KEYS, keys)
    }
}

impl Site {
    pub fn open() -> Result<Self, CliError> {
        let ResendSettings { api_key, base_url } = ResendSettings::from_vars(&env::variables())?;
        Ok(Self {
            resend: Resend::new(api_key.expose()),
            api_key,
            base_url,
        })
    }

    pub async fn webhook(&self, endpoint: &str) -> Result<Option<Registered>, CliError> {
        let webhooks = self
            .resend
            .webhooks
            .list(ListOptions::default().with_limit(100))
            .await
            .map_err(refused("list the webhooks"))?;
        Ok(webhooks
            .data
            .into_iter()
            .find(|webhook| webhook.endpoint == endpoint))
    }

    pub async fn listen(
        &self,
        endpoint: &str,
        standing: Option<Registered>,
        secret_known: bool,
    ) -> Result<Option<String>, CliError> {
        let secret = if let Some(webhook) = standing {
            let changes = UpdateWebhookOptions::default()
                .with_events(HEARD)
                .with_status(WebhookStatus::Enabled);
            self.resend
                .webhooks
                .update(&webhook.id, changes)
                .await
                .map_err(refused("update the webhook"))?;
            if secret_known {
                None
            } else {
                let rotated = self
                    .resend
                    .webhooks
                    .rotate_signing_secret(&webhook.id)
                    .await
                    .map_err(refused("give the webhook a new secret"))?;
                Some(rotated.signing_secret)
            }
        } else {
            let created = self
                .resend
                .webhooks
                .create(CreateWebhookOptions::new(endpoint, HEARD))
                .await
                .map_err(refused("create the webhook"))?;
            Some(created.signing_secret)
        };
        print_progress("Resend tells the gateway about mail");
        Ok(secret)
    }

    pub fn environment(
        &self,
        domain: &Domain,
        url: &GatewayUrl,
        current: Option<&Container>,
        keys: Option<&NewKeys>,
        webhook: Option<&Webhook>,
    ) -> Environment {
        let mut environment =
            current.map_or_else(Environment::new, |container| container.environment.clone());
        environment.extend(environment::given(&env::variables()));
        if webhook.is_none() {
            environment.remove(WEBHOOK_SECRET);
            environment.remove(WEBHOOK_URL);
        }
        for (name, value) in [
            (setting::DOMAIN, Some(domain.as_str())),
            (setting::URL, Some(trimmed(url.as_str()))),
            (API_KEY, Some(self.api_key.expose())),
            (
                WEBHOOK_SECRET,
                webhook.and_then(|webhook| webhook.secret.as_deref()),
            ),
            (
                WEBHOOK_URL,
                webhook
                    .and_then(|webhook| webhook.address.as_deref())
                    .map(trimmed),
            ),
            (
                setting::ADMIN_KEY,
                keys.map(|keys| keys.admin_key_hash.as_str()),
            ),
            (setting::TOKEN_KEY, keys.map(|keys| keys.token_key.as_str())),
            (
                setting::SIGNING_KEYS,
                keys.map(|keys| keys.signing_key.as_str()),
            ),
        ] {
            if let Some(value) = value {
                environment.insert(name.to_owned(), value.to_owned());
            }
        }
        environment
    }

    async fn receive(&self, domain: &str) -> Result<(), CliError> {
        let step = "turn on receiving";
        let base = self.base_url.trim_end_matches('/');
        let changes = json!({ "capabilities": { "sending": "enabled", "receiving": "enabled" } });
        reqwest::Client::new()
            .patch(format!("{base}/domains/{domain}"))
            .bearer_auth(self.api_key.expose())
            .json(&changes)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| refused(step)(error.into()))?;
        Ok(())
    }

    pub async fn standing_domain(&self, name: &Domain) -> Result<Option<DomainId>, CliError> {
        let domains = self
            .resend
            .domains
            .list(ListOptions::default().with_limit(100))
            .await
            .map_err(refused("list the domains"))?;
        Ok(domains
            .data
            .into_iter()
            .find(|domain| domain.name.eq_ignore_ascii_case(name.as_str()))
            .map(|domain| domain.id))
    }

    pub async fn domain(
        &self,
        name: &Domain,
        standing: Option<DomainId>,
    ) -> Result<ResendDomain, CliError> {
        let id = if let Some(id) = standing {
            self.receive(&id).await?;
            id
        } else {
            let new = CreateDomainOptions::new(name.as_str())
                .with_capabilities(json!({ "sending": "enabled", "receiving": "enabled" }));
            self.resend
                .domains
                .create(new)
                .await
                .map_err(refused("add the domain"))?
                .id
        };
        print_progress("The domain is on Resend");
        let domain = self
            .resend
            .domains
            .get(&id)
            .await
            .map_err(refused("read the domain"))?;
        Ok(domain)
    }

    pub async fn verify(&self, domain: &ResendDomain) -> Result<(), CliError> {
        self.resend
            .domains
            .verify(&domain.id, VerifyDomainOptions::new())
            .await
            .map_err(refused("check the domain's DNS records"))?;
        Ok(())
    }

    pub async fn stop(&self, endpoint: &str) -> Result<(), CliError> {
        if let Some(webhook) = self.webhook(endpoint).await? {
            self.resend
                .webhooks
                .delete(&webhook.id)
                .await
                .map_err(refused("delete the webhook"))?;
        }
        Ok(())
    }
}

pub fn run(environment: Environment, release: &str) -> Result<Run, CliError> {
    environment::run(environment, Some(release))
}

pub fn records(domain: &ResendDomain) -> Vec<DnsRecord> {
    let named = |kind: String, name: &str, value: &str, priority: Option<i32>| {
        DnsRecord::new(
            kind,
            names::whole(name, &domain.name),
            value.to_owned(),
            priority.and_then(|priority| u16::try_from(priority).ok()),
        )
    };
    domain
        .records
        .iter()
        .flatten()
        .filter_map(|record| match record {
            DomainRecord::DomainSpfRecord(spf) => {
                let kind = format!("{:?}", spf.r#type);
                Some(named(kind, &spf.name, &spf.value, spf.priority))
            }
            DomainRecord::DomainDkimRecord(dkim) => {
                let kind = format!("{:?}", dkim.r#type);
                Some(named(kind, &dkim.name, &dkim.value, dkim.priority))
            }
            DomainRecord::ReceivingRecord(mail) => {
                let kind = format!("{:?}", mail.r#type);
                Some(named(kind, &mail.name, &mail.value, Some(mail.priority)))
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests;
