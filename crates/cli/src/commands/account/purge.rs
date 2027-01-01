use clap::Args;
use metis_gateway_contract::account::AccountName;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::input::confirm;
use crate::output::print_done;
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct PurgeArgs {
    #[doc = "The account's name, the part of its address before the @"]
    name: AccountName,
}

impl PurgeArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let api = admin_api(global)?;
        confirm(
            &format!("Permanently erase the data of the account {}?", self.name),
            global,
        )?;
        api.purge(self.name.as_str()).await?;
        print_done(global.json, "The account's data is erased.");
        Ok(())
    }
}
