mod create;
mod list;
mod revoke;

use clap::Subcommand;

use crate::args::GlobalArgs;
use crate::error::CliError;

#[derive(Debug, Subcommand)]
pub enum TokenCommand {
    #[doc = "Create a token that opens the whole account to an app"]
    Create(create::CreateArgs),
    #[doc = "List an account's tokens"]
    #[command(visible_alias = "ls")]
    List(list::ListArgs),
    #[doc = "Revoke a token and disconnect the apps that signed in with it"]
    #[command(visible_alias = "rm")]
    Revoke(revoke::RevokeArgs),
}

impl TokenCommand {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        match self {
            Self::Create(command) => command.run(global).await,
            Self::List(command) => command.run(global).await,
            Self::Revoke(command) => command.run(global).await,
        }
    }
}
