use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use metis_gateway_contract::backend::Chain;
use metis_gateway_e2e::local::cloudflare::{self, Settings};
use tracing_subscriber::EnvFilter;

#[doc = "Plays Email Routing and Email Sending for metis-gateway-cloudflare under wrangler dev, behind the e2e control API."]
#[derive(Debug, Parser)]
#[command(name = "local-cloudflare")]
struct Arguments {
    #[doc = "Base URL wrangler dev serves the Worker on."]
    #[arg(
        long,
        env = "LOCAL_CLOUDFLARE_WORKER_URL",
        default_value = "http://localhost:8787"
    )]
    worker_url: String,
    #[doc = "The gateway's mail domain; sends to it come back as received mail."]
    #[arg(long, env = "LOCAL_CLOUDFLARE_DOMAIN")]
    domain: String,
    #[doc = "Folder wrangler dev saves the files of sent mail under."]
    #[arg(long, env = "LOCAL_CLOUDFLARE_SAVED")]
    saved: PathBuf,
    #[doc = "Address the e2e control API listens on."]
    #[arg(
        long,
        env = "LOCAL_CLOUDFLARE_CONTROL_LISTEN",
        default_value = "127.0.0.1:4031"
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
        worker_url: arguments.worker_url,
        domain: arguments.domain,
        saved: arguments.saved,
        control_listen: arguments.control_listen,
    };
    match cloudflare::run(settings).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = %Chain(&error), "the Cloudflare local stopped");
            ExitCode::FAILURE
        }
    }
}
