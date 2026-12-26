use clap::Args;
use metis_gateway_config::settings;
use metis_gateway_contract::account::{AccountName, DisplayName, Password};
use serde_json::json;

use crate::args::GlobalArgs;
use crate::env;
use crate::error::CliError;
use crate::output::{print_json, print_line};
use crate::target::admin_api;

#[settings(prefix = "METIS_ACCOUNT_")]
#[derive(Debug)]
struct PasswordSettings {
    password: Option<Password>,
}

#[derive(Debug, Args)]
pub struct CreateArgs {
    #[doc = "The account's name, the part of its address before the @"]
    name: AccountName,
    #[doc = "Name people see"]
    #[arg(long)]
    display_name: Option<DisplayName>,
}

impl CreateArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let password = PasswordSettings::from_vars(&env::variables())?.password;
        let new = json!({
            "name": self.name,
            "displayName": self.display_name,
            "password": password.as_ref().map(Password::expose),
        });
        let account = admin_api(global)?.create_account(&new).await?;
        if global.json {
            print_json("account", &account);
            return Ok(());
        }
        print_line(&format!("The account {} is created.", account.name));
        if let Some(codes) = &account.recovery_codes {
            print_line("Its recovery codes are shown only once:");
            print_line(&codes.join("\n"));
        } else {
            print_line("It has no password yet; `account link` makes a link to set one.");
        }
        Ok(())
    }
}
