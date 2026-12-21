pub mod accounts;
pub mod calendar;
pub mod check;
pub mod contacts;
pub mod context;
pub mod drive;
pub mod http;
pub mod mail;
pub mod receiver;
pub mod setup;
pub mod subscriptions;
pub mod view;

use std::time::Duration;

use jiff::Timestamp;
use reqwest::Client;

use self::check::{Failure, Report};
use self::context::{Context, Control};
use self::http::Api;

#[derive(Debug, Clone)]
pub struct Options {
    pub url: String,
    pub admin_key: String,
    pub control: Option<String>,
    pub receiver: Option<receiver::Settings>,
    pub wait: Duration,
}

async fn prepare(options: &Options) -> Result<Context, Failure> {
    let client = Client::builder()
        .build()
        .map_err(|error| Failure::new(format!("the HTTP client cannot be built: {error}")))?;
    let api = Api::new(client.clone(), &options.url);
    let receiver_host = options.receiver.as_ref().map_or_else(
        || "hooks.kilnworks.test".to_owned(),
        |settings| settings.host.clone(),
    );
    let started = Timestamp::now();
    let world = setup::world(api.clone(), &options.admin_key, &receiver_host).await?;
    let control = match &options.control {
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
    })
}

pub async fn run(options: &Options) -> Report {
    let mut report = Report::default();
    let context = match prepare(options).await {
        Ok(context) => context,
        Err(failure) => {
            report.record(
                "setup: a client, two accounts and their sign-ins",
                Err(failure),
            );
            return report;
        }
    };
    report.record("setup: a client, two accounts and their sign-ins", Ok(()));
    accounts::run(&context, &mut report).await;
    if context.world.serves("mail") {
        mail::run(&context, &mut report).await;
    }
    if context.world.serves("drive") {
        drive::run(&context, &mut report).await;
    }
    if context.world.serves("calendar") {
        calendar::run(&context, &mut report).await;
    }
    if context.world.serves("contacts") {
        contacts::run(&context, &mut report).await;
    }
    subscriptions::run(&context, &mut report).await;
    accounts::clean_up(&context, &mut report).await;
    report
}
