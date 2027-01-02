use clap::Args;
use metis_gateway_contract::address::Domain;

use crate::answer::Changed;
use crate::args::GlobalArgs;
use crate::deployed::Deployed;
use crate::error::CliError;
use crate::output::print_changed;
use crate::setting::Change;

#[derive(Debug, Args)]
pub struct SetArgs {
    #[doc = "The gateway's mail domain"]
    #[arg(long)]
    domain: Domain,
    #[doc = "The AWS region the gateway is in, to look there only"]
    #[arg(long)]
    region: Option<String>,
    #[doc = "The setting and its new value, such as `DRIVE_MAX_BYTES=1000000`; without a value it is cleared"]
    #[arg(value_name = "NAME=VALUE")]
    change: Change,
}

impl SetArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let gateway = Deployed::find(&self.domain, self.region).await?;
        let run = gateway.set(&self.change).await?;
        let changed = Changed {
            admin_key: None,
            run,
        };
        print_changed(global.json, "The setting is changed.", &changed);
        Ok(())
    }
}
