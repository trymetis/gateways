use std::net::SocketAddr;
use std::process::ExitCode;

use clap::Parser;
use metis_gateway_contract::backend::Chain;
use metis_gateway_e2e::local::resend::{self, Settings};
use tracing_subscriber::EnvFilter;

#[doc = "Plays Resend for metis-gateway-resend: a fake of Resend's API, with the domains and webhooks set up in it, and the e2e control API."]
#[derive(Debug, Parser)]
#[command(name = "local-resend")]
struct Arguments {
    #[doc = "Address the fake Resend API listens on, which the gateway's Resend base URL names."]
    #[arg(
        long,
        env = "LOCAL_RESEND_API_LISTEN",
        default_value = "127.0.0.1:4010"
    )]
    api_listen: SocketAddr,
    #[doc = "Address the e2e control API listens on."]
    #[arg(
        long,
        env = "LOCAL_RESEND_CONTROL_LISTEN",
        default_value = "127.0.0.1:4011"
    )]
    control_listen: SocketAddr,
    #[doc = "Base URL raw-message download links use; defaults to the API address."]
    #[arg(long, env = "LOCAL_RESEND_PUBLIC_URL")]
    public_url: Option<String>,
    #[doc = "The API key the gateway sends as its bearer token."]
    #[arg(long, env = "LOCAL_RESEND_API_KEY")]
    api_key: String,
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
        public_url: arguments
            .public_url
            .unwrap_or_else(|| format!("http://{}", arguments.api_listen)),
        api_listen: arguments.api_listen,
        control_listen: arguments.control_listen,
        api_key: arguments.api_key,
    };
    match resend::run(settings).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = %Chain(&error), "the Resend local stopped");
            ExitCode::FAILURE
        }
    }
}
