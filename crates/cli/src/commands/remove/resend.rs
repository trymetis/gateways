use clap::Args;
use metis_gateway_contract::address::Domain;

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
}

impl ResendArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let running = resend::container(&self.domain).and_then(|container| container.url());
        let url = match running.and_then(|url| url.parse().ok()) {
            Some(url) if global.url.is_none() => url,
            _ => address(global)?,
        };
        let site = Site::open(&url)?;
        confirm(&question(&self.domain, false), global)?;
        site.stop().await?;
        print_done(
            global.json,
            "Resend no longer tells the gateway about mail. Its container and its data are yours to delete.",
        );
        Ok(())
    }
}
