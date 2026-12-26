mod cloudflare;

use clap::Subcommand;

use crate::args::GlobalArgs;
use crate::error::CliError;

#[derive(Debug, Subcommand)]
pub enum AddCommand {
    #[doc = "Set up a gateway on Cloudflare, or update it"]
    Cloudflare(cloudflare::CloudflareArgs),
}

impl AddCommand {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        match self {
            Self::Cloudflare(command) => command.run(global).await,
        }
    }
}
