mod answer;
mod api;
mod args;
mod avatar;
mod cloudflare;
mod commands;
mod database;
mod deployed;
mod env;
mod error;
mod input;
mod keys;
mod output;
mod release;
mod resend;
mod ses;
mod setting;
mod target;

use std::process::ExitCode;

use clap::Parser;

use crate::args::GlobalArgs;
use crate::commands::Command;
use crate::error::CliError;

const FAILED: u8 = 1;
const MISUSED: u8 = 2;

#[doc = "Sets up and manages Metis gateways. The admin key is read from `METIS_GATEWAY_ADMIN_KEY`, the key to a Cloudflare account from `CLOUDFLARE_API_TOKEN`, the key to a Resend account from `RESEND_API_KEY`, and the keys to an AWS account where its own tools find them."]
#[derive(Debug, Parser)]
#[command(name = "metis-gateway", version)]
struct Cli {
    #[command(flatten)]
    global: GlobalArgs,
    #[command(subcommand)]
    command: Command,
}

fn misused(error: &clap::Error) -> ExitCode {
    if !error.use_stderr() {
        let _ = error.print();
        return ExitCode::SUCCESS;
    }
    if std::env::args_os().any(|argument| argument == "--json") {
        CliError::usage(error).print(true);
    } else {
        let _ = error.print();
    }
    ExitCode::from(MISUSED)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return misused(&error),
    };
    match cli.command.run(&cli.global).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            error.print(cli.global.json);
            ExitCode::from(FAILED)
        }
    }
}

#[cfg(test)]
mod tests;
