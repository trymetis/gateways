use clap::Args;
use metis_gateway_contract::account::AccountName;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_record};
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct RestoreArgs {
    #[doc = "The account's name, the part of its address before the @"]
    name: AccountName,
}

impl RestoreArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let account = admin_api(global)?.restore(self.name.as_str()).await?;
        if global.json {
            print_json("account", &account);
            return Ok(());
        }
        print_record(
            &account,
            ["id", "name", "displayName", "deleted", "createdAt"],
        );
        Ok(())
    }
}
