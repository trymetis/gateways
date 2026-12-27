pub mod cloudflare;
mod process;
pub mod resend;
pub mod ses;
pub mod test;

use std::error::Error;
use std::path::{Path, PathBuf};

use metis_gateway_contract::backend::Chain;
use reqwest::Client;

use crate::runner::check::Failure;

const FOLDER: &str = "target/e2e";
const DOMAIN: &str = "kilnworks.test";
const HEALTH: &str = "/v2/health";
const STORAGE_LIMIT: &str = "DRIVE_MAX_BYTES";
const STORAGE_LIMIT_BYTES: &str = "1000";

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
