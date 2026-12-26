use clap::Args;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_record};
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct StatusArgs;

impl StatusArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let gateway = admin_api(global)?.status().await?;
        if global.json {
            print_json("gateway", &gateway);
            return Ok(());
        }
        print_record(
            &gateway,
            ["provider", "release", "domain", "url", "resources"],
        );
        Ok(())
    }
}
