mod account;
mod add;
mod client;
mod remove;
mod rotate;
mod set;
mod status;

use clap::Subcommand;

use crate::args::GlobalArgs;
use crate::error::CliError;

#[derive(Debug, Subcommand)]
pub enum Command {
    #[doc = "Set up a gateway, or update it and keep its data and keys"]
    #[command(subcommand)]
    Add(add::AddCommand),
    #[doc = "Remove a gateway"]
    #[command(subcommand)]
    Remove(remove::RemoveCommand),
    #[doc = "Change one of a gateway's settings"]
    Set(set::SetArgs),
    #[doc = "Replace one of a gateway's keys"]
    Rotate(rotate::RotateArgs),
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
            Self::Add(command) => command.run(global).await,
            Self::Remove(command) => command.run(global).await,
            Self::Set(command) => command.run(global).await,
            Self::Rotate(command) => command.run(global).await,
            Self::Client(command) => command.run(global).await,
            Self::Account(command) => command.run(global).await,
            Self::Status(command) => command.run(global).await,
        }
    }
}
