use clap::Args;
use metis_gateway_contract::address::Domain;

use super::question;
use crate::args::GlobalArgs;
use crate::cloudflare::Site;
use crate::error::CliError;
use crate::input::confirm;
use crate::output::print_done;

#[derive(Debug, Args)]
pub struct CloudflareArgs {
    #[doc = "The gateway's mail domain"]
    #[arg(long)]
    domain: Domain,
    #[doc = "Also delete the database and every file"]
    #[arg(long)]
    purge: bool,
}

impl CloudflareArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let site = Site::open(&self.domain).await?;
        confirm(&question(&self.domain, self.purge), global)?;
        site.remove().await?;
        if self.purge {
            site.purge().await?;
        }
        print_done(global.json, "The gateway is removed.");
        Ok(())
    }
}
