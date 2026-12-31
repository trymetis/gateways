use std::path::Path;
use std::process::Command;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use metis_gateway_contract::drive::Transfer;

use toml::{Table, Value, toml};

use super::process::Server;
use super::{
    DOMAIN, HEALTH, STORAGE_LIMIT, STORAGE_LIMIT_BYTES, command, failed, fresh_folder, newer,
};
use crate::local::cloudflare::{self, Settings, storage};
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
const BUCKET: &str = "metis-gateway";
const ACCESS_KEY: &str = "kiln-access";
const SECRET: &str = "kiln-secret";

fn section<'a>(config: &'a mut Table, name: &str) -> Result<&'a mut Table, Failure> {
    let section = config.get_mut(name).and_then(|section| match section {
        Value::Array(sections) => sections.first_mut()?.as_table_mut(),
        section => section.as_table_mut(),
    });
    section.ok_or_else(|| Failure::new(format!("wrangler.toml has no {name}")))
}

fn configured(text: &str, worker: &Path) -> Result<String, Failure> {
    let mut config: Table = text
        .parse()
        .map_err(failed("wrangler.toml cannot be read"))?;
    let path = |path: &Path| Value::String(path.display().to_string());
    config.insert("main".to_owned(), path(&worker.join("build/index.js")));
    section(&mut config, "build")?.insert("cwd".to_owned(), path(worker));
    let credentials = toml! {
        [experimental_s3_credentials]
        accessKeyId = ACCESS_KEY
        secretAccessKey = SECRET
    };
    section(&mut config, "r2_buckets")?.insert("local_dev".to_owned(), credentials.into());
    toml::to_string(&config).map_err(failed("wrangler.toml cannot be written"))
}

fn configure(folder: &Path) -> Result<(), Failure> {
    let worker = std::path::absolute(WORKER).map_err(failed("the Worker is not there"))?;
    let text = std::fs::read_to_string(worker.join("wrangler.toml"))
        .map_err(failed("wrangler.toml cannot be read"))?;
    std::fs::write(folder.join("wrangler.toml"), configured(&text, &worker)?)
        .map_err(failed("wrangler.toml cannot be written"))
}

pub async fn run(cli: &Path, options: &Options, report: &mut Report) -> Result<(), Failure> {
    let folder = fresh_folder("cloudflare")?;
    let url = format!("http://localhost:{PORT}");
    let trusted = std::path::absolute(TRUSTED).map_err(failed("the test CA is not there"))?;
    let storage = storage::start(&url)
        .await
        .map_err(failed("R2's part cannot be played"))?;
    configure(&folder)?;
    let mut wrangler = Command::new("npx");
    wrangler
        .args(["--yes", WRANGLER, "dev", "--port", PORT, "--persist-to"])
        .arg(folder.join("wrangler"))
        .current_dir(&folder)
        .env("NODE_EXTRA_CA_CERTS", trusted);
    for (name, value) in [
        ("GATEWAY_DOMAIN", DOMAIN.to_owned()),
        ("GATEWAY_URL", url.clone()),
        ("GATEWAY_ADMIN_KEY_SHA256", sha256(ADMIN_KEY.as_bytes())),
        ("GATEWAY_TOKEN_KEY", URL_SAFE_NO_PAD.encode(TOKEN_KEY)),
        ("GATEWAY_SIGNING_KEYS", URL_SAFE_NO_PAD.encode(SIGNING_KEY)),
        (STORAGE_LIMIT, STORAGE_LIMIT_BYTES.to_owned()),
        ("R2_ENDPOINT", storage),
        ("R2_ACCOUNT_ID", "kiln-account".to_owned()),
        ("R2_BUCKET", BUCKET.to_owned()),
        ("R2_ACCESS_KEY", ACCESS_KEY.to_owned()),
        ("R2_SECRET", SECRET.to_owned()),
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
        saved: folder.join(".wrangler"),
    })
    .await
    .map_err(failed("Cloudflare's part cannot be played"))?;
    let target = Target {
        cli: command(cli, "cloudflare", None, &folder).await?,
        url,
        admin_key: ADMIN_KEY.to_owned(),
        control: Some(control),
        transfer: Some(Transfer::Links),
    };
    runner::run(options, &target, report).await;
    report.record(
        "command: a newer release than the one running is named",
        newer(&target).await,
    );
    Ok(())
}

#[cfg(test)]
mod tests;
