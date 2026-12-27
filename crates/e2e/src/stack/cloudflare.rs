use std::path::Path;
use std::process::Command;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use super::process::Server;
use super::{
    DOMAIN, HEALTH, STORAGE_LIMIT, STORAGE_LIMIT_BYTES, command, failed, fresh_folder, newer,
};
use crate::local::cloudflare::{self, Settings};
use crate::local::github::sha256;
use crate::runner::check::{Failure, Report};
use crate::runner::{self, Options, Target};

const WRANGLER: &str = "wrangler@4.176.2";
const PORT: &str = "8788";
const WORKER: &str = "crates/gateway-cloudflare";
const TRUSTED: &str = "crates/e2e/tls/ca.crt";
const ADMIN_KEY: &str = "mgk_kiln-e2e";
const TOKEN_KEY: [u8; 32] = [7; 32];
const SIGNING_KEY: [u8; 32] = [11; 32];

pub async fn run(cli: &Path, options: &Options, report: &mut Report) -> Result<(), Failure> {
    let folder = fresh_folder("cloudflare")?;
    let url = format!("http://localhost:{PORT}");
    let trusted = std::path::absolute(TRUSTED).map_err(failed("the test CA is not there"))?;
    let mut wrangler = Command::new("npx");
    wrangler
        .args(["--yes", WRANGLER, "dev", "--port", PORT, "--persist-to"])
        .arg(folder.join("wrangler"))
        .current_dir(WORKER)
        .env("NODE_EXTRA_CA_CERTS", trusted);
    for (name, value) in [
        ("GATEWAY_DOMAIN", DOMAIN.to_owned()),
        ("GATEWAY_URL", url.clone()),
        ("GATEWAY_ADMIN_KEY_SHA256", sha256(ADMIN_KEY.as_bytes())),
        ("GATEWAY_TOKEN_KEY", URL_SAFE_NO_PAD.encode(TOKEN_KEY)),
        ("GATEWAY_SIGNING_KEYS", URL_SAFE_NO_PAD.encode(SIGNING_KEY)),
        (STORAGE_LIMIT, STORAGE_LIMIT_BYTES.to_owned()),
    ] {
        wrangler.args(["--var", &format!("{name}:{value}")]);
    }
    let gateway = Server::start("gateway", &folder, &mut wrangler)?;
    gateway
        .answers(&format!("{url}{HEALTH}"), Duration::from_mins(10))
        .await?;
    let control = cloudflare::start(Settings {
        worker_url: url.clone(),
        domain: DOMAIN.to_owned(),
        saved: [WORKER, ".wrangler"].iter().collect(),
    })
    .await
    .map_err(failed("Cloudflare's part cannot be played"))?;
    let target = Target {
        cli: command(cli, "cloudflare", None, &folder).await?,
        url,
        admin_key: ADMIN_KEY.to_owned(),
        control: Some(control),
    };
    runner::run(options, &target, report).await;
    report.record(
        "command: a newer release than the one running is named",
        newer(&target).await,
    );
    Ok(())
}
