use clap::Args;
use metis_gateway_contract::account::AccountName;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_table};
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct ListArgs {
    #[doc = "The account's name, the part of its address before the @"]
    account: AccountName,
}

impl ListArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let tokens = admin_api(global)?
            .account_tokens(self.account.as_str())
            .await?;
        if global.json {
            print_json("tokens", &tokens);
            return Ok(());
        }
        print_table(&tokens, ["id", "name", "createdAt"]);
        Ok(())
    }
}
