pub mod accounts;
pub mod calendar;
pub mod check;
pub mod cli;
pub mod contacts;
pub mod context;
pub mod drive;
pub mod http;
pub mod mail;
pub mod receiver;
pub mod setup;
pub mod subscriptions;
pub mod upload;
pub mod view;

use std::time::Duration;

use jiff::Timestamp;
use metis_gateway_contract::drive::Transfer;
use reqwest::Client;

use self::check::{Failure, Report};
use self::cli::Cli;
use self::context::{Context, Control};
use self::http::Api;

#[derive(Debug, Clone)]
pub struct Options {
    pub receiver: Option<receiver::Settings>,
    pub wait: Duration,
}

#[derive(Debug, Clone)]
pub struct Target {
    pub cli: Cli,
    pub url: String,
    pub admin_key: String,
    pub control: Option<String>,
    pub transfer: Option<Transfer>,
}

impl Target {
    #[must_use]
    pub fn cli(&self) -> Cli {
        self.cli
            .with([(cli::URL, &self.url), (cli::ADMIN_KEY, &self.admin_key)])
    }
}

async fn prepare(options: &Options, target: &Target) -> Result<Context, Failure> {
    let client = Client::builder()
        .build()
        .map_err(|error| Failure::new(format!("the HTTP client cannot be built: {error}")))?;
    let api = Api::new(client.clone(), &target.url);
    let receiver_host = options.receiver.as_ref().map_or_else(
        || "hooks.kilnworks.test".to_owned(),
        |settings| settings.host.clone(),
    );
    let started = Timestamp::now();
    let cli = target.cli();
    let world = setup::world(api.clone(), cli, &target.admin_key, &receiver_host).await?;
    let control = match &target.control {
        Some(base) => Some(Control::connect(client, base).await?),
        None => None,
    };
    let receiver = match &options.receiver {
        Some(settings) => Some(receiver::start(&api, settings).await?),
        None => None,
    };
    Ok(Context {
        world,
        control,
        receiver,
        started,
        wait: options.wait,
        transfer: target.transfer,
    })
}

pub async fn run(options: &Options, target: &Target, report: &mut Report) {
    let context = match prepare(options, target).await {
        Ok(context) => context,
        Err(failure) => {
            report.record(
                "setup: a client, two accounts and their sign-ins",
                Err(failure),
            );
            return;
        }
    };
    report.record("setup: a client, two accounts and their sign-ins", Ok(()));
    accounts::run(&context, report).await;
    if context.world.serves("mail") {
        mail::run(&context, report).await;
    }
    if context.world.serves("drive") {
        drive::run(&context, report).await;
    }
    if context.world.serves("calendar") {
        calendar::run(&context, report).await;
    }
    if context.world.serves("contacts") {
        contacts::run(&context, report).await;
    }
    subscriptions::run(&context, report).await;
    accounts::clean_up(&context, report).await;
}
