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
    pub async fn find(domain: &Domain) -> Result<Self, CliError> {
        if let Some(container) = resend::container(domain) {
            return Ok(Self::Resend(container));
        }
        if let Some(site) = cloudflare::Site::find(domain).await?
            && let Some(worker) = site.worker().await?
        {
            return Ok(Self::Cloudflare(site, worker));
        }
        if let Some(site) = ses::Site::find(domain).await?
            && let Some(function) = site.function().await?
        {
            return Ok(Self::Ses(Box::new(site), function));
        }
        Err(CliError::NotDeployed(domain.clone()))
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
            Self::Cloudflare(site, worker) => site.set(worker, change).await?,
            Self::Ses(site, function) => site.set(function, change).await?,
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
