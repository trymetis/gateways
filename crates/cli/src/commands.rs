mod account;
mod client;
mod status;

use clap::Subcommand;

use crate::args::GlobalArgs;
use crate::error::CliError;

#[derive(Debug, Subcommand)]
pub enum Command {
    #[doc = "Manage the apps that connect to a gateway"]
    #[command(subcommand)]
    Client(client::ClientCommand),
    #[doc = "Manage the accounts on a gateway"]
    #[command(subcommand)]
    Account(account::AccountCommand),
    #[doc = "Show which gateway answers, its release, its domain and what it serves"]
    Status(status::StatusArgs),
}

impl Command {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        match self {
            Self::Client(command) => command.run(global).await,
            Self::Account(command) => command.run(global).await,
            Self::Status(command) => command.run(global).await,
        }
    }
}
