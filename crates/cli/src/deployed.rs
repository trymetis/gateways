use metis_gateway_contract::address::Domain;

use crate::answer::Run;
use crate::error::CliError;
use crate::setting::{self, Change};
use crate::{cloudflare, keys, resend, ses};

#[derive(Debug)]
pub enum Deployed {
    Cloudflare(cloudflare::Site, cloudflare::Worker),
    Ses(Box<ses::Site>, ses::Function),
    Resend(resend::Container),
}

impl Deployed {
    pub async fn find(domain: &Domain, region: Option<String>) -> Result<Self, CliError> {
        if let Some(region) = region {
            let site = ses::Site::open(domain, Some(region)).await?;
            return Self::on_aws(site, domain).await;
        }
        if let Some(container) = resend::container(domain) {
            return Ok(Self::Resend(container));
        }
        if let Some(site) = cloudflare::Site::find(domain).await?
            && let Some(worker) = site.worker().await?
        {
            return Ok(Self::Cloudflare(site, worker));
        }
        match ses::Site::find(domain).await? {
            Ok(site) => Self::on_aws(site, domain).await,
            Err(searched) => Err(CliError::NotDeployed(domain.clone(), searched)),
        }
    }

    async fn on_aws(site: ses::Site, domain: &Domain) -> Result<Self, CliError> {
        match site.function().await? {
            Some(function) => Ok(Self::Ses(Box::new(site), function)),
            None => Err(CliError::NotDeployed(domain.clone(), site.searched())),
        }
    }

    pub fn url(&self) -> Option<String> {
        match self {
            Self::Cloudflare(_, worker) => worker.url(),
            Self::Ses(_, function) => function.url(),
            Self::Resend(container) => container.url(),
        }
    }

    pub async fn set(&self, change: &Change) -> Result<Option<Run>, CliError> {
        match self {
            Self::Cloudflare(site, worker) => site.set(worker, change.for_any_gateway()?).await?,
            Self::Ses(site, function) => site.set(function, change.for_any_gateway()?).await?,
            Self::Resend(container) => return container.set(change).map(Some),
        }
        Ok(None)
    }

    pub async fn replace_admin_key(&self, key: &str) -> Result<Option<Run>, CliError> {
        let hash = keys::hashed(key);
        match self {
            Self::Cloudflare(site, worker) => {
                site.replace_secret(worker, setting::ADMIN_KEY, &hash)
                    .await?;
            }
            Self::Ses(site, function) => site.replace_admin_key(function, hash).await?,
            Self::Resend(container) => return container.replace_admin_key(hash).map(Some),
        }
        Ok(None)
    }

    pub async fn replace_signing_key(&self, key: &str) -> Result<Option<Run>, CliError> {
        match self {
            Self::Cloudflare(site, worker) => {
                site.replace_secret(worker, setting::SIGNING_KEYS, key)
                    .await?;
            }
            Self::Ses(site, function) => site.add_signing_key(function, key).await?,
            Self::Resend(container) => return container.add_signing_key(key).map(Some),
        }
        Ok(None)
    }
}
