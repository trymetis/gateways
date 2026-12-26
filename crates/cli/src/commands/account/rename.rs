use clap::Args;
use metis_gateway_contract::account::{AccountName, DisplayName};
use serde_json::json;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_record};
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct RenameArgs {
    #[doc = "The account's name, the part of its address before the @"]
    name: AccountName,
    #[doc = "The new display name"]
    #[arg(required_unless_present = "remove", conflicts_with = "remove")]
    display_name: Option<DisplayName>,
    #[doc = "Remove the display name"]
    #[arg(long)]
    remove: bool,
}

impl RenameArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let change = json!({ "displayName": self.display_name });
        let account = admin_api(global)?
            .update_account(self.name.as_str(), &change)
            .await?;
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
