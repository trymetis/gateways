use clap::Args;
use metis_gateway_contract::address::Domain;

use crate::args::GlobalArgs;
use crate::cloudflare::Site;
use crate::error::CliError;
use crate::output::{print_json, print_record};
use crate::target::{admin_api, admin_api_at};

#[derive(Debug, Args)]
pub struct StatusArgs {
    #[doc = "The gateway's mail domain, to find it on your Cloudflare account instead of by address"]
    #[arg(long, conflicts_with = "url")]
    domain: Option<Domain>,
}

impl StatusArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let api = match &self.domain {
            Some(domain) => {
                let site = Site::open(domain).await?;
                let url = site.deployed().await?.url();
                let url = url.and_then(|url| url.parse().ok());
                admin_api_at(&url.ok_or(CliError::NoAddress)?)?
            }
            None => admin_api(global)?,
        };
        let gateway = api.status().await?;
        if global.json {
            print_json("gateway", &gateway);
            return Ok(());
        }
        print_record(
            &gateway,
            ["provider", "release", "domain", "url", "resources"],
        );
        Ok(())
    }
}
