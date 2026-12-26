use clap::Args;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_table};
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct ListArgs;

impl ListArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let accounts = admin_api(global)?.accounts().await?;
        if global.json {
            print_json("accounts", &accounts);
            return Ok(());
        }
        print_table(&accounts, ["name", "displayName", "deleted", "createdAt"]);
        Ok(())
    }
}
