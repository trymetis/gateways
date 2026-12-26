use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use metis_gateway_contract::backend::Chain;
use metis_gateway_e2e::local::ses::{self, Settings};
use tracing_subscriber::EnvFilter;

#[doc = "Plays the parts of SES that Floci lacks for a deployed gateway: DNS records, receipts, sending events and the e2e control API."]
#[derive(Debug, Parser)]
#[command(name = "local-ses")]
struct Arguments {
    #[doc = "Base URL of Floci."]
    #[arg(
        long,
        env = "LOCAL_SES_FLOCI_URL",
        default_value = "http://localhost:4566"
    )]
    floci_url: String,
    #[doc = "Region the gateway runs in."]
    #[arg(long, env = "LOCAL_SES_REGION", default_value = "us-east-1")]
    region: String,
    #[doc = "The gateway's mail domain; sends to it come back as received mail."]
    #[arg(long, env = "LOCAL_SES_DOMAIN")]
    domain: String,
    #[doc = "File holding what `metis-gateway add ses --json` answered."]
    #[arg(long, env = "LOCAL_SES_ADDED")]
    added: PathBuf,
    #[doc = "Address the e2e control API listens on."]
    #[arg(
        long,
        env = "LOCAL_SES_CONTROL_LISTEN",
        default_value = "127.0.0.1:4021"
    )]
    control_listen: SocketAddr,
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
        floci_url: arguments.floci_url,
        region: arguments.region,
        domain: arguments.domain,
        added: arguments.added,
        control_listen: arguments.control_listen,
    };
    match ses::run(settings).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = %Chain(&error), "the SES local stopped");
            ExitCode::FAILURE
        }
    }
}
