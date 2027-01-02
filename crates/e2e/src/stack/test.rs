use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::process::Server;
use super::{HEALTH, STORAGE_LIMIT, STORAGE_LIMIT_BYTES, command, fresh_folder, newer};
use crate::runner::check::{Failure, Report};
use crate::runner::{self, Options, Target};
use metis_gateway_contract::drive::Transfer;

const URL: &str = "http://localhost:8080";
const ADMIN_KEY: &str = "mgk_test";

pub async fn run(
    binary: &Path,
    cli: &Path,
    options: &Options,
    report: &mut Report,
) -> Result<(), Failure> {
    let folder = fresh_folder("test")?;
    let gateway = Server::start(
        "gateway",
        &folder,
        Command::new(binary)
            .env_clear()
            .env("STORAGE_TRANSFER", "links")
            .env(STORAGE_LIMIT, STORAGE_LIMIT_BYTES),
    )?;
    gateway
        .answers(&format!("{URL}{HEALTH}"), Duration::from_secs(30))
        .await?;
    let target = Target {
        cli: command(cli, "test", None, &folder).await?,
        url: URL.to_owned(),
        admin_key: ADMIN_KEY.to_owned(),
        control: Some(format!("{URL}/control")),
        transfer: Some(Transfer::Links),
    };
    runner::run(options, &target, report).await;
    report.record(
        "command: a newer release than the one running is named",
        newer(&target).await,
    );
    Ok(())
}
