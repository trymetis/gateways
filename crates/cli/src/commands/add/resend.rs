use clap::Args;
use metis_gateway_contract::address::Domain;
use semver::Version;

use crate::answer::{Added, GatewayAnswer};
use crate::args::GlobalArgs;
use crate::cloudflare;
use crate::error::CliError;
use crate::input::confirm;
use crate::keys::{self, NewKeys};
use crate::output::{print_added, print_progress};
use crate::release::Release;
use crate::resend::{self, PROVIDER, Site};
use crate::target::address;

#[derive(Debug, Args)]
pub struct ResendArgs {
    #[doc = "The mail domain"]
    #[arg(long)]
    domain: Domain,
    #[doc = "The gateway's release, the newest without it"]
    #[arg(long)]
    release: Option<Version>,
}

impl ResendArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let url = address(global)?;
        let site = Site::open(&url)?;
        let current = resend::container(&self.domain);
        let webhook = site.webhook().await?;
        if current.is_none() && webhook.is_some() {
            confirm(
                "A gateway is set up at this address already, and its settings are not in the environment. Give it new keys, which signs everyone out?",
                global,
            )?;
        }
        let release = Release::find(PROVIDER, self.release.as_ref()).await?;
        let domain = site.domain(&self.domain).await?;
        let dns = cloudflare::publish(&self.domain, resend::records(&domain)).await?;
        site.verify(&domain).await?;

        let admin_key = current.is_none().then(keys::admin_key).transpose()?;
        let new_keys = admin_key.as_deref().map(NewKeys::under).transpose()?;
        let listening = site.listen(webhook).await?;
        let environment = site
            .environment(
                &self.domain,
                &url,
                current.as_ref(),
                new_keys.as_ref(),
                listening,
            )
            .await?;
        let release = release.version.to_string();
        let run = resend::run(environment, &release)?;
        print_progress("The gateway is ready to be started");
        print_added(
            global.json,
            &Added {
                gateway: GatewayAnswer {
                    provider: PROVIDER,
                    domain: self.domain.to_string(),
                    url: url.as_str().trim_end_matches('/').to_owned(),
                    release,
                },
                admin_key,
                client: None,
                dns,
                run: Some(run),
            },
        );
        Ok(())
    }
}
