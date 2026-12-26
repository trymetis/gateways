use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use metis_gateway_contract::backend::Chain;
use metis_gateway_e2e::local::github::{self, Settings};
use tracing_subscriber::EnvFilter;

#[doc = "Serves a file built on this machine as a gateway's release on GitHub, to a command whose `HTTPS_PROXY` names it."]
#[derive(Debug, Parser)]
#[command(name = "local-github")]
struct Arguments {
    #[doc = "Address the proxy listens on."]
    #[arg(long, default_value = "127.0.0.1:4041")]
    listen: SocketAddr,
    #[doc = "A certificate for api.github.com that only the command trusts."]
    #[arg(long)]
    cert: PathBuf,
    #[doc = "The certificate's private key."]
    #[arg(long)]
    key: PathBuf,
    #[doc = "The release's tag, such as gateway-ses-v0.2.0."]
    #[arg(long)]
    tag: String,
    #[doc = "Name of the release's file."]
    #[arg(long)]
    name: String,
    #[doc = "The file served under that name."]
    #[arg(long)]
    file: PathBuf,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let arguments = Arguments::parse();
    let settings = Settings {
        listen: arguments.listen,
        cert: arguments.cert,
        key: arguments.key,
        tag: arguments.tag,
        name: arguments.name,
        file: arguments.file,
    };
    match github::run(settings).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = %Chain(&error), "the release is no longer served");
            ExitCode::FAILURE
        }
    }
}
