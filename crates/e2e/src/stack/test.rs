use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::process::Server;
use super::{HEALTH, STORAGE_LIMIT, STORAGE_LIMIT_BYTES, fresh_folder};
use crate::runner::check::{Failure, Report};
use crate::runner::{self, Options, Target};

const URL: &str = "http://localhost:8080";
const ADMIN_KEY: &str = "mgk_test";

pub async fn run(binary: &Path, options: &Options, report: &mut Report) -> Result<(), Failure> {
    let folder = fresh_folder("test")?;
    let gateway = Server::start(
        "gateway",
        &folder,
        Command::new(binary)
            .env_clear()
            .env(STORAGE_LIMIT, STORAGE_LIMIT_BYTES),
    )?;
    gateway
        .answers(&format!("{URL}{HEALTH}"), Duration::from_secs(30))
        .await?;
    let target = Target {
        url: URL.to_owned(),
        admin_key: ADMIN_KEY.to_owned(),
        control: Some(format!("{URL}/control")),
    };
    runner::run(options, &target, report).await;
    Ok(())
}
