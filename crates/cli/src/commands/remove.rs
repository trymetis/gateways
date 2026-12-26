mod cloudflare;

use clap::Subcommand;

use crate::args::GlobalArgs;
use crate::error::CliError;

#[derive(Debug, Subcommand)]
pub enum RemoveCommand {
    #[doc = "Remove a gateway from Cloudflare"]
    Cloudflare(cloudflare::CloudflareArgs),
}

impl RemoveCommand {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        match self {
            Self::Cloudflare(command) => command.run(global).await,
        }
    }
}
