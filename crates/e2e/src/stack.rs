pub mod cloudflare;
mod process;
pub mod resend;
pub mod ses;
pub mod test;

use std::error::Error;
use std::path::{Path, PathBuf};

use metis_gateway_contract::backend::Chain;
use reqwest::Client;
use serde_json::json;

use crate::local::github::{self, Asset, Release};
use crate::runner::Target;
use crate::runner::check::{Failure, equal};
use crate::runner::cli::Cli;

const FOLDER: &str = "target/e2e";
const DOMAIN: &str = "kilnworks.test";
const HEALTH: &str = "/v2/health";
const STORAGE_LIMIT: &str = "DRIVE_MAX_BYTES";
const STORAGE_LIMIT_BYTES: &str = "1000";

const NEWEST: &str = "9.9.9";

async fn command(
    binary: &Path,
    gateway: &str,
    asset: Option<Asset>,
    folder: &Path,
) -> Result<Cli, Failure> {
    let release = Release {
        tag: format!("gateway-{gateway}-v{NEWEST}"),
        asset,
    };
    let github = github::start(release, folder)
        .await
        .map_err(failed("the release cannot be served"))?;
    Ok(Cli::new(binary.to_owned()).with([
        ("HTTPS_PROXY", github.proxy),
        ("SSL_CERT_FILE", github.certificate.display().to_string()),
    ]))
}

async fn newer(target: &Target) -> Result<(), Failure> {
    let status = target.cli().run(&["status"]).await?;
    equal(
        "the newer release",
        &status["gateway"]["newerRelease"],
        &json!(NEWEST),
    )
}

fn failed<E: Error + 'static>(step: &str) -> impl FnOnce(E) -> Failure {
    move |error| Failure::new(format!("{step}: {}", Chain(&error)))
}

fn fresh_folder(gateway: &str) -> Result<PathBuf, Failure> {
    let folder = Path::new(FOLDER).join(gateway);
    if folder.exists() {
        std::fs::remove_dir_all(&folder).map_err(failed("the last run cannot be cleared"))?;
    }
    std::fs::create_dir_all(&folder).map_err(failed("the run has no folder"))?;
    std::path::absolute(folder).map_err(failed("the run has no folder"))
}

#[must_use]
pub fn released(gateway: &str) -> PathBuf {
    let target = format!("{}-unknown-linux-musl", std::env::consts::ARCH);
    let name = format!("metis-gateway-{gateway}");
    ["target", &target, "release", &name].iter().collect()
}

async fn answers(client: &Client, url: &str) -> bool {
    let answer = client.get(url).send().await;
    answer.is_ok_and(|answer| answer.status().is_success())
}
