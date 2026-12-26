use clap::Args;
use metis_gateway_contract::account::AccountName;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_record};
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct UsageArgs {
    #[doc = "The account's name, the part of its address before the @"]
    name: AccountName,
}

impl UsageArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let usage = admin_api(global)?.usage(self.name.as_str()).await?;
        if global.json {
            print_json("usage", &usage);
            return Ok(());
        }
        print_record(&usage, ["mail", "drive"]);
        Ok(())
    }
}
