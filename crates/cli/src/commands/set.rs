use clap::Args;
use metis_gateway_contract::address::Domain;

use crate::args::GlobalArgs;
use crate::cloudflare::Site;
use crate::error::CliError;
use crate::output::print_done;
use crate::setting::Change;

#[derive(Debug, Args)]
pub struct SetArgs {
    #[doc = "The gateway's mail domain"]
    #[arg(long)]
    domain: Domain,
    #[doc = "The setting and its new value, such as `DRIVE_MAX_BYTES=1000000`; without a value it is cleared"]
    #[arg(value_name = "NAME=VALUE")]
    change: Change,
}

impl SetArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let site = Site::open(&self.domain).await?;
        let worker = site.deployed().await?;
        site.set(&worker, &self.change).await?;
        print_done(global.json, "The setting is changed.");
        Ok(())
    }
}
