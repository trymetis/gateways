use clap::Args;
use metis_gateway_contract::account::AccountName;
use metis_gateway_contract::oauth::AccountTokenName;
use serde_json::json;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_line};
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct CreateArgs {
    #[doc = "The account's name, the part of its address before the @"]
    account: AccountName,
    #[doc = "Name to know the token by, such as the app it is for"]
    name: AccountTokenName,
}

impl CreateArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let new = json!({ "name": self.name });
        let token = admin_api(global)?
            .create_account_token(self.account.as_str(), &new)
            .await?;
        if global.json {
            print_json("token", &token);
            return Ok(());
        }
        print_line(&token.token);
        print_line("It is shown only once, and opens the whole account until it is revoked.");
        Ok(())
    }
}
