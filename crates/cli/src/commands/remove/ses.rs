use clap::Args;
use metis_gateway_contract::address::Domain;

use super::question;
use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::input::confirm;
use crate::output::print_done;
use crate::ses::Site;

#[derive(Debug, Args)]
pub struct SesArgs {
    #[doc = "The gateway's mail domain"]
    #[arg(long)]
    domain: Domain,
    #[doc = "Also delete every file; the database is yours to delete"]
    #[arg(long)]
    purge: bool,
    #[doc = "The AWS region the gateway is in, the one AWS is set to without it"]
    #[arg(long)]
    region: Option<String>,
}

impl SesArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let site = Site::open(&self.domain, self.region.clone()).await?;
        confirm(&question(&self.domain, self.purge), global)?;
        site.remove().await?;
        if self.purge {
            site.purge().await?;
        }
        print_done(global.json, "The gateway is removed.");
        Ok(())
    }
}
