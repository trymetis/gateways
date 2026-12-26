use clap::Args;
use metis_gateway_contract::account::AccountName;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::print_done;
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct SignOutArgs {
    #[doc = "The account's name, the part of its address before the @"]
    name: AccountName,
}

impl SignOutArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        admin_api(global)?.sign_out(self.name.as_str()).await?;
        print_done(global.json, "The account is signed out of every app.");
        Ok(())
    }
}
