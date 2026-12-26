use clap::Args;
use metis_gateway_contract::address::Domain;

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
        let question = if self.purge {
            format!(
                "Remove the gateway of {} and erase all its mail and files for good?",
                self.domain
            )
        } else {
            format!(
                "Remove the gateway of {}, so it no longer sends or receives mail?",
                self.domain
            )
        };
        confirm(&question, global)?;
        site.remove().await?;
        if self.purge {
            site.purge().await?;
        }
        print_done(global.json, "The gateway is removed.");
        Ok(())
    }
}
