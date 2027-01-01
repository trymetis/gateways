use clap::Args;
use metis_gateway_contract::account::AccountName;
use metis_gateway_contract::id::AccountTokenId;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::print_done;
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct RevokeArgs {
    #[doc = "The account's name, the part of its address before the @"]
    account: AccountName,
    #[doc = "The token's id"]
    id: AccountTokenId,
}

impl RevokeArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        admin_api(global)?
            .revoke_account_token(self.account.as_str(), self.id.as_str())
            .await?;
        print_done(
            global.json,
            "The token is revoked, and the apps that signed in with it are disconnected.",
        );
        Ok(())
    }
}
