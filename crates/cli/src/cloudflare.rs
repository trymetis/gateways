mod api;
mod bindings;
mod bundle;
mod dns;
mod routing;
mod uploads;

use metis_gateway_config::{Secret, settings};
use metis_gateway_contract::address::{Domain, EmailAddress};
use serde_json::{Value, json};

pub use self::api::CloudflareError;
use self::api::{Binding, Cloudflare, Record, Zone};
pub use self::bundle::{Bundle, BundleError};
use self::dns::Standing;
use self::uploads::Uploads;
pub use self::uploads::UploadsError;
use crate::answer::DnsRecord;
use crate::args::GlobalArgs;
use crate::env;
use crate::error::CliError;
use crate::input::confirm;
use crate::keys::NewKeys;
use crate::output::print_progress;
use crate::setting::{self, Change};

pub const PROVIDER: &str = "cloudflare";
pub const RELEASE_FILE: &str = "metis-gateway-cloudflare.zip";
const R2_ACCOUNT: &str = "R2_ACCOUNT_ID";
const R2_BUCKET: &str = "R2_BUCKET";
const R2_ACCESS_KEY: &str = "R2_ACCESS_KEY";
const R2_SECRET: &str = "R2_SECRET";

#[settings(prefix = "CLOUDFLARE_")]
#[derive(Debug)]
struct CloudflareSettings {
    api_token: Option<Secret>,
}

#[settings(prefix = "R2_")]
#[derive(Debug)]
struct LinkSettings {
    access_key: Option<Secret>,
    secret: Option<Secret>,
}

#[derive(Debug, thiserror::Error)]
pub enum SiteError {
    #[error("the domain {0} is not on this Cloudflare account")]
    NoZone(Domain),
    #[error("the Worker {worker} belongs to another domain, {domain}")]
    Taken { worker: String, domain: String },
    #[error("CLOUDFLARE_API_TOKEN is not set")]
    NoToken,
    #[error("the Cloudflare account has no workers.dev name; choose one under Workers & Pages")]
    NoWorkersDev,
    #[error("drive links need both R2_ACCESS_KEY and R2_SECRET")]
    HalfLinks,
    #[error("STORAGE_TRANSFER is links only with R2_ACCESS_KEY and R2_SECRET, given to `add`")]
    NoLinks,
}

impl SiteError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoZone(_) => "no_domain",
            Self::Taken { .. } => "taken",
            Self::NoWorkersDev => "no_workers_dev",
            Self::NoToken | Self::HalfLinks | Self::NoLinks => "setting",
        }
    }
}

#[derive(Debug)]
pub struct Site {
    api: Cloudflare,
    zone: Zone,
    domain: Domain,
    name: String,
}

#[derive(Debug)]
pub struct Worker {
    bindings: Vec<Binding>,
}

impl Worker {
    pub fn url(&self) -> Option<String> {
        bindings::readable(&self.bindings).remove(setting::URL)
    }

    fn has(&self, name: &str) -> bool {
        self.bindings.iter().any(|binding| binding.name == name)
    }
}

fn connected() -> Result<Option<Cloudflare>, CliError> {
    let token = CloudflareSettings::from_vars(&env::variables())?.api_token;
    Ok(token.map(Cloudflare::new).transpose()?)
}

fn link_bindings(account: &str, bucket: &str) -> Result<Vec<Value>, CliError> {
    let links = LinkSettings::from_vars(&env::variables())?;
    match (links.access_key, links.secret) {
        (None, None) => Ok(Vec::new()),
        (Some(access_key), Some(secret)) => Ok(vec![
            bindings::plain(R2_ACCOUNT, account),
            bindings::plain(R2_BUCKET, bucket),
            bindings::plain(R2_ACCESS_KEY, access_key.expose()),
            bindings::secret(R2_SECRET, secret.expose()),
        ]),
        _ => Err(SiteError::HalfLinks.into()),
    }
}

impl Site {
    pub async fn open(domain: &Domain) -> Result<Self, CliError> {
        let api = connected()?.ok_or(SiteError::NoToken)?;
        let site = Self::of(api, domain).await?;
        Ok(site.ok_or_else(|| SiteError::NoZone(domain.clone()))?)
    }

    pub async fn find(domain: &Domain) -> Result<Option<Self>, CliError> {
        match connected()? {
            Some(api) => Self::of(api, domain).await,
            None => Ok(None),
        }
    }

    async fn of(api: Cloudflare, domain: &Domain) -> Result<Option<Self>, CliError> {
        let zone = api.zone(domain.as_str()).await?;
        Ok(zone.map(|zone| Self {
            api,
            zone,
            name: format!("metis-gateway-{}", domain.as_str().replace('.', "-")),
            domain: domain.clone(),
        }))
    }

    pub async fn worker(&self) -> Result<Option<Worker>, CliError> {
        let Some(bindings) = self.api.worker(&self.zone.account, &self.name).await? else {
            return Ok(None);
        };
        let domain = bindings::readable(&bindings).remove(setting::DOMAIN);
        match domain {
            Some(domain) if domain == self.domain.as_str() => Ok(Some(Worker { bindings })),
            domain => Err(SiteError::Taken {
                worker: self.name.clone(),
                domain: domain.unwrap_or_default(),
            }
            .into()),
        }
    }

    pub async fn route_plan(&self, addresses: &[EmailAddress]) -> Result<RoutePlan, CliError> {
        let on = self.api.routes_mail(&self.zone.id).await?;
        let rules = self.api.rules(&self.zone.id).await?;
        let catch_all = self.api.catch_all(&self.zone.id).await?;
        let plan = routing::plan(&rules, catch_all.as_ref(), &self.name, addresses);
        Ok(RoutePlan { on, plan })
    }

    async fn storage(&self) -> Result<String, CliError> {
        let account = &self.zone.account;
        let database = match self.api.database(account, &self.name).await? {
            Some(database) => database,
            None => self.api.create_database(account, &self.name).await?,
        };
        print_progress("The database is ready");
        if !self.api.has_bucket(account, &self.name).await? {
            self.api.create_bucket(account, &self.name).await?;
        }
        print_progress("The file storage is ready");
        Ok(database)
    }

    pub async fn deploy(
        &self,
        bundle: &Bundle,
        current: Option<&Worker>,
        keys: Option<&NewKeys>,
    ) -> Result<String, CliError> {
        let account = &self.zone.account;
        let mut wanted = link_bindings(account, &self.name)?;
        let subdomain = self
            .api
            .workers_dev(account)
            .await?
            .ok_or(SiteError::NoWorkersDev)?;
        let url = format!("https://{}.{subdomain}.workers.dev", self.name);
        let database = self.storage().await?;
        wanted.extend([
            json!({ "type": "d1", "name": bundle.database, "database_id": database }),
            json!({ "type": "r2_bucket", "name": bundle.bucket, "bucket_name": self.name }),
            json!({ "type": "send_email", "name": bundle.sender }),
            bindings::plain(setting::DOMAIN, self.domain.as_str()),
            bindings::plain(setting::URL, &url),
        ]);
        if let Some(keys) = keys {
            wanted.extend([
                bindings::secret(setting::ADMIN_KEY, &keys.admin_key_hash),
                bindings::secret(setting::TOKEN_KEY, &keys.token_key),
                bindings::secret(setting::SIGNING_KEYS, &keys.signing_key),
            ]);
        }
        let existing = current.map_or(&[][..], |worker| &worker.bindings);
        let metadata = json!({
            "main_module": bundle.main_module,
            "compatibility_date": bundle.compatibility_date,
            "bindings": bindings::over(existing, wanted, None),
        });
        self.api
            .upload(account, &self.name, &metadata, &bundle.modules)
            .await?;
        self.api
            .schedule(account, &self.name, &bundle.crons)
            .await?;
        self.api.serve_on_workers_dev(account, &self.name).await?;
        print_progress(&format!("The gateway is deployed at {url}"));
        Ok(url)
    }

    pub async fn allow_app(&self, origin: &str) -> Result<(), CliError> {
        let account = &self.zone.account;
        self.api.allow_origin(account, &self.name, origin).await?;
        Ok(())
    }

    pub async fn receive(&self, plan: RoutePlan) -> Result<Vec<DnsRecord>, CliError> {
        let zone = &self.zone.id;
        if !plan.on {
            self.api.route_mail(zone).await?;
        }
        self.apply(plan.plan).await?;
        print_progress("Received mail goes to the gateway");
        let wanted = self.api.routing_records(zone).await?;
        put_records(&self.api, zone, wanted.into_iter().map(answered)).await
    }

    async fn apply(&self, plan: routing::Plan) -> Result<(), CliError> {
        let zone = &self.zone.id;
        for id in plan.delete {
            self.api.delete_rule(zone, &id).await?;
        }
        for rule in plan.add {
            self.api.add_rule(zone, &rule).await?;
        }
        if let Some(rule) = plan.catch_all {
            self.api.set_catch_all(zone, &rule).await?;
        }
        Ok(())
    }

    pub async fn send(&self) -> Result<Vec<DnsRecord>, CliError> {
        let zone = &self.zone.id;
        let domain = self.domain.as_str();
        let tag = match self.api.sending_domain(zone, domain).await? {
            Some(tag) => tag,
            None => self.api.add_sending_domain(zone, domain).await?,
        };
        let wanted = self.api.sending_records(zone, &tag).await?;
        let records = put_records(&self.api, zone, wanted.into_iter().map(answered)).await?;
        print_progress("The domain can send mail");
        Ok(records)
    }

    pub async fn set(&self, worker: &Worker, change: &Change) -> Result<(), CliError> {
        change.check(bindings::readable(&worker.bindings))?;
        if change.asks_for_links() && !worker.has(R2_SECRET) {
            return Err(SiteError::NoLinks.into());
        }
        let wanted = change
            .value
            .iter()
            .map(|value| bindings::plain(&change.name, value))
            .collect();
        self.rebind(worker, wanted, Some(&change.name)).await
    }

    pub async fn replace_secret(
        &self,
        worker: &Worker,
        name: &str,
        value: &str,
    ) -> Result<(), CliError> {
        self.rebind(worker, vec![bindings::secret(name, value)], None)
            .await
    }

    async fn rebind(
        &self,
        worker: &Worker,
        wanted: Vec<Value>,
        dropped: Option<&str>,
    ) -> Result<(), CliError> {
        let bindings = bindings::over(&worker.bindings, wanted, dropped);
        self.api
            .change_bindings(&self.zone.account, &self.name, &bindings)
            .await?;
        Ok(())
    }

    pub async fn remove(&self) -> Result<(), CliError> {
        self.worker().await?;
        let rules = self.api.rules(&self.zone.id).await?;
        let catch_all = self.api.catch_all(&self.zone.id).await?;
        self.apply(routing::removal(&rules, catch_all.as_ref(), &self.name))
            .await?;
        print_progress("No more mail goes to the gateway");
        self.api
            .delete_worker(&self.zone.account, &self.name)
            .await?;
        print_progress("The gateway is deleted");
        Ok(())
    }

    pub async fn purge(&self) -> Result<(), CliError> {
        let account = &self.zone.account;
        if let Some(database) = self.api.database(account, &self.name).await? {
            self.api.delete_database(account, &database).await?;
        }
        print_progress("The database is deleted");
        if self.api.has_bucket(account, &self.name).await? {
            let mut deleted = 0_usize;
            loop {
                let objects = self.api.objects(account, &self.name).await?;
                if objects.is_empty() {
                    break;
                }
                for key in &objects {
                    self.api.delete_object(account, &self.name, key).await?;
                }
                deleted += objects.len();
                print_progress(&format!("{deleted} files are deleted"));
            }
            let endpoint = format!("https://{account}.r2.cloudflarestorage.com");
            let (access_key, secret) = self.api.storage_keys(account).await?;
            Uploads::of(&self.name, &endpoint, &access_key, &secret)
                .cancel()
                .await?;
            self.api.delete_bucket(account, &self.name).await?;
        }
        print_progress("The file storage is deleted");
        Ok(())
    }
}

fn answered(record: Record) -> DnsRecord {
    DnsRecord::new(record.kind, record.name, record.content, record.priority)
}

async fn put_records(
    api: &Cloudflare,
    zone: &str,
    wanted: impl IntoIterator<Item = DnsRecord>,
) -> Result<Vec<DnsRecord>, CliError> {
    let mut wanted: Vec<DnsRecord> = wanted.into_iter().collect();
    let mut standings = Vec::new();
    for record in &wanted {
        let found = api.records(zone, &record.kind, &record.name).await?;
        standings.push(dns::standing(record, &found, &wanted));
    }
    for (record, standing) in wanted.iter_mut().zip(standings) {
        if standing == Standing::Absent {
            api.add_record(zone, record).await?;
        }
        record.added = standing != Standing::Clashing;
    }
    Ok(wanted)
}

pub async fn publish(domain: &Domain, records: Vec<DnsRecord>) -> Result<Vec<DnsRecord>, CliError> {
    if let Some(api) = connected()? {
        let mut rest = Some(domain.as_str());
        while let Some(name) = rest.filter(|name| name.contains('.')) {
            if let Some(zone) = api.zone(name).await? {
                return put_records(&api, &zone.id, records).await;
            }
            rest = name.split_once('.').map(|(_, parent)| parent);
        }
    }
    Ok(records
        .into_iter()
        .map(|record| DnsRecord {
            added: false,
            ..record
        })
        .collect())
}

#[derive(Debug)]
pub struct RoutePlan {
    on: bool,
    plan: routing::Plan,
}

impl RoutePlan {
    pub fn confirm(&self, global: &GlobalArgs) -> Result<(), CliError> {
        if self.plan.taken.is_empty() {
            return Ok(());
        }
        let question = format!(
            "Mail to {} goes somewhere else. Send it to the gateway instead?",
            self.plan.taken.join(", ")
        );
        confirm(&question, global)
    }
}
