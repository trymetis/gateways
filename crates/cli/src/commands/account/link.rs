use clap::Args;
use metis_gateway_contract::account::AccountName;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_line};
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct LinkArgs {
    #[doc = "The account's name, the part of its address before the @"]
    name: AccountName,
}

impl LinkArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let link = admin_api(global)?.link(self.name.as_str()).await?;
        if global.json {
            print_json("link", &link);
            return Ok(());
        }
        print_line(&link.url);
        print_line(&format!("It works once, until {}.", link.expires_at));
        Ok(())
    }
}
