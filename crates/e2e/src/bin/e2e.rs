use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use metis_gateway_e2e::runner::check::{Failure, Outcome, Report};
use metis_gateway_e2e::runner::cli::Cli;
use metis_gateway_e2e::runner::receiver::Settings;
use metis_gateway_e2e::runner::{self, Options, Target};
use metis_gateway_e2e::stack::{cloudflare, released, resend, ses, test};
use tracing_subscriber::EnvFilter;

#[doc = "Tests a gateway end to end: starts it with everything it needs, or takes one that runs already."]
#[derive(Debug, Parser)]
#[command(name = "e2e")]
struct Arguments {
    #[command(subcommand)]
    gateway: Gateway,
    #[command(flatten)]
    shared: Shared,
}

#[derive(Debug, Subcommand)]
enum Gateway {
    #[doc = "The test gateway."]
    Test(Built),
    #[doc = "The Resend gateway in its image, with a stand-in for Resend."]
    Resend(Built),
    #[doc = "The Amazon SES gateway in Floci, with Postgres."]
    Ses(Built),
    #[doc = "The Cloudflare gateway under wrangler dev."]
    Cloudflare,
    #[doc = "A gateway that runs already."]
    Running(Running),
}

#[derive(Debug, Args)]
struct Built {
    #[doc = "The gateway's build; the static release build for this machine without it."]
    #[arg(long)]
    binary: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct Running {
    #[doc = "Address of the gateway."]
    #[arg(long, env = "E2E_URL")]
    url: String,
    #[doc = "The gateway's admin key."]
    #[arg(long, env = "E2E_ADMIN_KEY", hide_env_values = true)]
    admin_key: String,
    #[doc = "Address of its provider's control API, for checks only the provider can start."]
    #[arg(long, env = "E2E_CONTROL")]
    control: Option<String>,
}

#[derive(Debug, Args)]
struct Shared {
    #[doc = "The metis-gateway command."]
    #[arg(long, global = true, default_value = "target/debug/metis-gateway")]
    cli: PathBuf,
    #[doc = "Address the notification receiver listens on; without it, notifications are not checked."]
    #[arg(long, global = true)]
    receiver_listen: Option<SocketAddr>,
    #[doc = "Host name the gateway reaches the receiver at."]
    #[arg(long, global = true, default_value = "hooks.kilnworks.test")]
    receiver_host: String,
    #[doc = "Port the gateway reaches the receiver at; the listening port without it."]
    #[arg(long, global = true)]
    receiver_port: Option<u16>,
    #[doc = "The receiver's certificate."]
    #[arg(
        long,
        global = true,
        default_value = "crates/e2e/tls/receiver/cert.crt"
    )]
    receiver_cert: PathBuf,
    #[doc = "The receiver's private key."]
    #[arg(
        long,
        global = true,
        default_value = "crates/e2e/tls/receiver/cert.key"
    )]
    receiver_key: PathBuf,
    #[doc = "Seconds to wait for anything that arrives later, such as mail or a notification."]
    #[arg(long, global = true, default_value_t = 60)]
    wait_seconds: u64,
}

impl Shared {
    fn options(self) -> (PathBuf, Options) {
        let receiver = self.receiver_listen.map(|listen| Settings {
            listen,
            port: self.receiver_port.unwrap_or_else(|| listen.port()),
            host: self.receiver_host,
            cert: self.receiver_cert,
            key: self.receiver_key,
        });
        let options = Options {
            receiver,
            wait: Duration::from_secs(self.wait_seconds),
        };
        (self.cli, options)
    }
}

impl Built {
    fn path(self, gateway: &str) -> PathBuf {
        self.binary.unwrap_or_else(|| released(gateway))
    }
}

async fn run(
    gateway: Gateway,
    cli: &Path,
    options: &Options,
    report: &mut Report,
) -> Result<(), Failure> {
    match gateway {
        Gateway::Test(built) => test::run(&built.path("test"), cli, options, report).await,
        Gateway::Resend(built) => resend::run(&built.path("resend"), cli, options, report).await,
        Gateway::Ses(built) => ses::run(&built.path("ses"), cli, options, report).await,
        Gateway::Cloudflare => cloudflare::run(cli, options, report).await,
        Gateway::Running(running) => {
            let target = Target {
                cli: Cli::new(cli.to_owned()),
                url: running.url,
                admin_key: running.admin_key,
                control: running.control,
                transfer: None,
            };
            runner::run(options, &target, report).await;
            Ok(())
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let arguments = Arguments::parse();
    let (cli, options) = arguments.shared.options();
    let mut report = Report::default();
    let ended = tokio::select! {
        ended = run(arguments.gateway, &cli, &options, &mut report) => ended,
        _ = tokio::signal::ctrl_c() => Err(Failure::new("it was interrupted")),
    };
    if let Err(failure) = ended {
        report.record("the run goes to its end", Err(failure));
    }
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
