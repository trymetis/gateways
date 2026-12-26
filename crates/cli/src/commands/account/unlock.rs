use clap::Args;
use metis_gateway_contract::account::AccountName;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::print_done;
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct UnlockArgs {
    #[doc = "The account's name, the part of its address before the @"]
    name: AccountName,
}

impl UnlockArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        admin_api(global)?.unlock(self.name.as_str()).await?;
        print_done(global.json, "The account can sign in again.");
        Ok(())
    }
}
