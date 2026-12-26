use clap::Args;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_table};
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct ListArgs;

impl ListArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let clients = admin_api(global)?.clients().await?;
        if global.json {
            print_json("clients", &clients);
            return Ok(());
        }
        print_table(&clients, ["id", "name", "domain", "push"]);
        Ok(())
    }
}
