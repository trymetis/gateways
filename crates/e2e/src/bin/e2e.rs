use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use metis_gateway_e2e::runner::check::Outcome;
use metis_gateway_e2e::runner::receiver::Settings;
use metis_gateway_e2e::runner::{self, Options};
use tracing_subscriber::EnvFilter;

#[doc = "Tests a running gateway end to end through /v2, given only its address and admin key."]
#[derive(Debug, Parser)]
#[command(name = "e2e")]
struct Arguments {
    #[doc = "Base URL of the gateway."]
    #[arg(long, env = "E2E_URL")]
    url: String,
    #[doc = "The gateway's admin key."]
    #[arg(long, env = "E2E_ADMIN_KEY")]
    admin_key: String,
    #[doc = "The metis-gateway command the runner sets the gateway up with."]
    #[arg(long, env = "E2E_CLI", default_value = "target/debug/metis-gateway")]
    cli: PathBuf,
    #[doc = "Base URL of the provider's control API, for checks only the provider can start."]
    #[arg(long, env = "E2E_CONTROL")]
    control: Option<String>,
    #[doc = "Address the notification receiver listens on; without it, notifications are not checked."]
    #[arg(long, env = "E2E_RECEIVER_LISTEN")]
    receiver_listen: Option<SocketAddr>,
    #[doc = "Host name the gateway reaches the receiver at."]
    #[arg(
        long,
        env = "E2E_RECEIVER_HOST",
        default_value = "hooks.kilnworks.test"
    )]
    receiver_host: String,
    #[doc = "Port the gateway reaches the receiver at; defaults to the listening port."]
    #[arg(long, env = "E2E_RECEIVER_PORT")]
    receiver_port: Option<u16>,
    #[doc = "The receiver's certificate."]
    #[arg(
        long,
        env = "E2E_RECEIVER_CERT",
        default_value = "crates/e2e/tls/receiver/cert.crt"
    )]
    receiver_cert: PathBuf,
    #[doc = "The receiver's private key."]
    #[arg(
        long,
        env = "E2E_RECEIVER_KEY",
        default_value = "crates/e2e/tls/receiver/cert.key"
    )]
    receiver_key: PathBuf,
    #[doc = "Seconds to wait for anything that arrives later, such as mail or a notification."]
    #[arg(long, env = "E2E_WAIT_SECONDS", default_value_t = 60)]
    wait_seconds: u64,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let arguments = Arguments::parse();
    let receiver = arguments.receiver_listen.map(|listen| Settings {
        listen,
        port: arguments.receiver_port.unwrap_or_else(|| listen.port()),
        host: arguments.receiver_host.clone(),
        cert: arguments.receiver_cert.clone(),
        key: arguments.receiver_key.clone(),
    });
    let options = Options {
        url: arguments.url,
        admin_key: arguments.admin_key,
        cli: arguments.cli,
        control: arguments.control,
        receiver,
        wait: Duration::from_secs(arguments.wait_seconds),
    };
    let report = runner::run(&options).await;
    for (name, outcome) in &report.results {
        match outcome {
            Outcome::Passed => println!("ok      {name}"),
            Outcome::Skipped(reason) => println!("skipped {name}: {reason}"),
            Outcome::Failed(reason) => println!("FAILED  {name}: {reason}"),
        }
    }
    if report.failed() == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
