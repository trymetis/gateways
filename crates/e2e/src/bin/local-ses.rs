use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use metis_gateway_contract::backend::Chain;
use metis_gateway_e2e::local::ses::{self, Settings};
use tracing_subscriber::EnvFilter;

#[doc = "Deploys metis-gateway-ses into Floci and plays the rest of SES for it: receipts, sending events and the e2e control API."]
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
    #[doc = "The function package: a zip holding the gateway as bootstrap."]
    #[arg(long, env = "LOCAL_SES_ZIP")]
    zip: PathBuf,
    #[doc = "The gateway's mail domain; sends to it come back as received mail."]
    #[arg(long, env = "LOCAL_SES_DOMAIN")]
    domain: String,
    #[doc = "Connection string of the gateway's Postgres database."]
    #[arg(long, env = "LOCAL_SES_DATABASE_URL")]
    database_url: String,
    #[doc = "Bucket holding the gateway's files and its received mail."]
    #[arg(long, env = "LOCAL_SES_BUCKET", default_value = "metis-gateway-ses")]
    bucket: String,
    #[doc = "Prefix of received mail in the bucket."]
    #[arg(long, env = "LOCAL_SES_INBOUND_PREFIX", default_value = "inbound/")]
    inbound_prefix: String,
    #[doc = "Address the e2e control API listens on."]
    #[arg(
        long,
        env = "LOCAL_SES_CONTROL_LISTEN",
        default_value = "127.0.0.1:4021"
    )]
    control_listen: SocketAddr,
    #[doc = "File the deployed gateway's URL is written to."]
    #[arg(long, env = "LOCAL_SES_URL_FILE")]
    url_file: PathBuf,
    #[doc = "Certificate authority the gateway trusts for subscription callbacks."]
    #[arg(long, env = "LOCAL_SES_CA_FILE")]
    ca_file: Option<PathBuf>,
    #[doc = "A NAME=VALUE setting passed to the gateway as is; repeat for each."]
    #[arg(long = "gateway-env", value_parser = parse_env)]
    gateway_env: Vec<(String, String)>,
}

fn parse_env(value: &str) -> Result<(String, String), String> {
    ses::parse_env(value).ok_or_else(|| format!("{value} is not NAME=VALUE"))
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
        zip: arguments.zip,
        domain: arguments.domain,
        database_url: arguments.database_url,
        bucket: arguments.bucket,
        inbound_prefix: arguments.inbound_prefix,
        control_listen: arguments.control_listen,
        url_file: arguments.url_file,
        ca_file: arguments.ca_file,
        gateway_env: arguments.gateway_env,
    };
    match ses::run(settings).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = %Chain(&error), "the SES local stopped");
            ExitCode::FAILURE
        }
    }
}
