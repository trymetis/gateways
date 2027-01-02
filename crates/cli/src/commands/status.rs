use std::time::Duration;

use clap::Args;
use metis_gateway_contract::address::Domain;
use semver::Version;
use tokio::time::timeout;

use crate::api::Status;
use crate::args::GlobalArgs;
use crate::deployed::Deployed;
use crate::error::CliError;
use crate::output::{print_json, print_progress, print_record};
use crate::release::{Release, ReleaseError};
use crate::target::{admin_api, admin_api_at};

const LOOK_WITHIN: Duration = Duration::from_secs(5);

#[derive(Debug, Args)]
pub struct StatusArgs {
    #[doc = "The gateway's mail domain, to find it on your Cloudflare or AWS account instead of by address"]
    #[arg(long, conflicts_with = "url")]
    domain: Option<Domain>,
    #[doc = "The AWS region the gateway is in, to look there only"]
    #[arg(long, requires = "domain")]
    region: Option<String>,
}

async fn newer(gateway: &Status) -> Option<Version> {
    let found = timeout(LOOK_WITHIN, Release::find(&gateway.provider, None)).await;
    match found {
        Ok(Ok(release)) => release.newer_than(&gateway.release),
        Ok(Err(ReleaseError::None(_))) => None,
        Ok(Err(_)) | Err(_) => {
            print_progress("GitHub did not say whether a newer release is out");
            None
        }
    }
}

impl StatusArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let api = match &self.domain {
            Some(domain) => {
                let url = Deployed::find(domain, self.region).await?.url();
                let url = url.and_then(|url| url.parse().ok());
                admin_api_at(&url.ok_or(CliError::NoAddress)?)?
            }
            None => admin_api(global)?,
        };
        let mut gateway = api.status().await?;
        gateway.newer_release = newer(&gateway).await;
        if global.json {
            print_json("gateway", &gateway);
            return Ok(());
        }
        print_record(
            &gateway,
            [
                "provider",
                "release",
                "newerRelease",
                "domain",
                "url",
                "resources",
            ],
        );
        Ok(())
    }
}
