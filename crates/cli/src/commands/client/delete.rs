use clap::Args;
use metis_gateway_contract::id::ClientId;

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::input::confirm;
use crate::output::print_done;
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct DeleteArgs {
    #[doc = "The client's id"]
    id: ClientId,
}

impl DeleteArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let api = admin_api(global)?;
        confirm(
            &format!(
                "Delete the client {} and end the access of everyone connected through it?",
                self.id
            ),
            global,
        )?;
        api.delete_client(self.id.as_str()).await?;
        print_done(global.json, "The client is deleted.");
        Ok(())
    }
}
