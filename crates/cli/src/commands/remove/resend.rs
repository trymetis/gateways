use clap::Args;
use metis_gateway_contract::address::Domain;
use metis_gateway_contract::web::GatewayUrl;

use super::question;
use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::input::confirm;
use crate::output::print_done;
use crate::resend::{self, Site};
use crate::target::address;

#[derive(Debug, Args)]
pub struct ResendArgs {
    #[doc = "The gateway's mail domain"]
    #[arg(long)]
    domain: Domain,
    #[doc = "Address the webhook was given of its own, when the gateway's settings are not in the environment"]
    #[arg(long)]
    webhook_url: Option<GatewayUrl>,
}

impl ResendArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let endpoint = match (&self.webhook_url, resend::container(&self.domain)) {
            (Some(given), _) => Some(resend::endpoint(given.as_str())),
            (None, Some(container)) if global.url.is_none() => container.webhook(),
            _ => Some(resend::endpoint(address(global)?.as_str())),
        };
        let site = Site::open()?;
        confirm(&question(&self.domain, false), global)?;
        if let Some(endpoint) = endpoint {
            site.stop(&endpoint).await?;
        }
        print_done(
            global.json,
            "Resend no longer tells the gateway about mail. Its container and its data are yours to delete.",
        );
        Ok(())
    }
}
