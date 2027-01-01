mod avatar;
mod create;
mod delete;
mod link;
mod list;
mod purge;
mod rename;
mod restore;
mod sign_out;
mod token;
mod unlock;
mod usage;

use clap::Subcommand;

use crate::args::GlobalArgs;
use crate::error::CliError;

#[derive(Debug, Subcommand)]
pub enum AccountCommand {
    #[doc = "Create an account, with the password in `METIS_ACCOUNT_PASSWORD` when it is set"]
    Create(create::CreateArgs),
    #[doc = "List the accounts"]
    #[command(visible_alias = "ls")]
    List(list::ListArgs),
    #[doc = "Make a one-time link to set a password"]
    Link(link::LinkArgs),
    #[doc = "Change or remove an account's display name"]
    Rename(rename::RenameArgs),
    #[doc = "Set an account's picture from an image file, or remove it"]
    Avatar(avatar::AvatarArgs),
    #[doc = "Manage the tokens an app can sign in to an account with, in place of its password"]
    #[command(subcommand)]
    Token(token::TokenCommand),
    #[doc = "Sign an account out of every app and revoke its tokens"]
    SignOut(sign_out::SignOutArgs),
    #[doc = "Forget an account's failed sign-ins, so it can sign in at once"]
    Unlock(unlock::UnlockArgs),
    #[doc = "Show the bytes an account's mail and drive take"]
    Usage(usage::UsageArgs),
    #[doc = "Delete an account; its data stays until it is purged"]
    #[command(visible_alias = "rm")]
    Delete(delete::DeleteArgs),
    #[doc = "Bring a deleted account back"]
    Restore(restore::RestoreArgs),
    #[doc = "Permanently erase a deleted account's data"]
    Purge(purge::PurgeArgs),
}

impl AccountCommand {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        match self {
            Self::Create(command) => command.run(global).await,
            Self::List(command) => command.run(global).await,
            Self::Link(command) => command.run(global).await,
            Self::Rename(command) => command.run(global).await,
            Self::Avatar(command) => command.run(global).await,
            Self::Token(command) => command.run(global).await,
            Self::SignOut(command) => command.run(global).await,
            Self::Unlock(command) => command.run(global).await,
            Self::Usage(command) => command.run(global).await,
            Self::Delete(command) => command.run(global).await,
            Self::Restore(command) => command.run(global).await,
            Self::Purge(command) => command.run(global).await,
        }
    }
}
