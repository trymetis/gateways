mod create;
mod delete;
mod list;
mod update;

use clap::Subcommand;

use crate::args::GlobalArgs;
use crate::error::CliError;

#[derive(Debug, Subcommand)]
pub enum ClientCommand {
    #[doc = "Create a client and show its secret once"]
    Create(create::CreateArgs),
    #[doc = "List the clients"]
    #[command(visible_alias = "ls")]
    List(list::ListArgs),
    #[doc = "Change a client's domain, redirect address or notifications"]
    Update(update::UpdateArgs),
    #[doc = "Delete a client and end the access of everyone connected through it"]
    #[command(visible_alias = "rm")]
    Delete(delete::DeleteArgs),
}

impl ClientCommand {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        match self {
            Self::Create(command) => command.run(global).await,
            Self::List(command) => command.run(global).await,
            Self::Update(command) => command.run(global).await,
            Self::Delete(command) => command.run(global).await,
        }
    }
}
