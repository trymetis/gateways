use clap::Args;
use metis_gateway_contract::account::AccountName;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::print_done;
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct DeleteArgs {
    #[doc = "The account's name, the part of its address before the @"]
    name: AccountName,
}

impl DeleteArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        admin_api(global)?
            .delete_account(self.name.as_str())
            .await?;
        print_done(
            global.json,
            "The account is deleted. Its data stays until it is purged.",
        );
        Ok(())
    }
}
