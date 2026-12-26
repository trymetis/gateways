use clap::Args;
use metis_gateway_contract::oauth::ClientName;
use serde_json::json;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_line, print_record};
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct CreateArgs {
    #[doc = "Name people see when they connect"]
    name: ClientName,
}

impl CreateArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let client = admin_api(global)?
            .create_client(&json!({ "name": self.name }))
            .await?;
        if global.json {
            print_json("client", &client);
            return Ok(());
        }
        print_record(&client, ["id", "secret"]);
        print_line("The secret is shown only once.");
        Ok(())
    }
}
