mod cloudflare;
mod resend;
mod ses;

use clap::Subcommand;
use metis_gateway_contract::address::Domain;

use crate::args::GlobalArgs;
use crate::error::CliError;

#[derive(Debug, Subcommand)]
pub enum RemoveCommand {
    #[doc = "Remove a gateway from Cloudflare"]
    Cloudflare(cloudflare::CloudflareArgs),
    #[doc = "Remove a gateway from AWS"]
    Ses(ses::SesArgs),
    #[doc = "Disconnect a gateway you run yourself from Resend"]
    Resend(resend::ResendArgs),
}

impl RemoveCommand {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        match self {
            Self::Cloudflare(command) => command.run(global).await,
            Self::Ses(command) => command.run(global).await,
            Self::Resend(command) => command.run(global).await,
        }
    }
}

fn question(domain: &Domain, purge: bool) -> String {
    if purge {
        format!("Remove the gateway of {domain} and permanently erase all its mail and files?")
    } else {
        format!("Remove the gateway of {domain}, so it no longer sends or receives mail?")
    }
}
