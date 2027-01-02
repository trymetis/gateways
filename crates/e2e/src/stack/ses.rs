use std::fs::Permissions;
use std::io::{Cursor, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use bytes::Bytes;
use metis_gateway_contract::drive::Transfer;
use reqwest::Client;
use serde_json::{Value, json};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::process::{Server, finish};
use super::{
    DOMAIN, FOLDER, STORAGE_LIMIT, STORAGE_LIMIT_BYTES, command, failed, fresh_folder, newer,
};
use crate::local::github::{Asset, sha256};
use crate::local::ses::{self, Settings};
use crate::runner::check::{Failure, Report, equal, eventually};
use crate::runner::cli::{self, Cli};
use crate::runner::{self, Options, Target, view};

const RELEASE_FILE: &str = "metis-gateway-ses-arm64-postgres-s3.zip";
const REGION: &str = "us-east-1";
const FLOCI: &str = "https://github.com/floci-io/floci/releases/download/2.7.0";
const FLOCI_URL: &str = "http://localhost:4566";
const POSTGRES: &str = "postgres:18.7";
const POSTGRES_CONTAINER: &str = "metis-gateways-e2e-postgres";
const POSTGRES_PORTS: &str = "127.0.0.1:55432:5432";
const DATABASE_URL: &str = "postgres://postgres:kiln-e2e-password@127.0.0.1:55432/postgres";

fn floci_build() -> Result<(&'static str, &'static str), Failure> {
    match std::env::consts::ARCH {
        "x86_64" => Ok((
            "floci-aws-linux-amd64",
            "ce417f693d03c28efb4f12048c3e60d48c14816d413e36a245c6e44624d8ecc1",
        )),
        "aarch64" => Ok((
            "floci-aws-linux-arm64",
            "379c7f9f40c31bb267af87478d85caff659ae1fa77fd1523e83763bbbe5a97fa",
        )),
        other => Err(Failure::new(format!("Floci has no build for {other}"))),
    }
}

async fn floci() -> Result<PathBuf, Failure> {
    let (name, digest) = floci_build()?;
    let file = Path::new(FOLDER).join(name);
    let kept = std::fs::read(&file).is_ok_and(|bytes| sha256(&bytes) == digest);
    if !kept {
        let undelivered = || failed("Floci cannot be downloaded");
        let answer = Client::new()
            .get(format!("{FLOCI}/{name}"))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(undelivered())?;
        let bytes = answer.bytes().await.map_err(undelivered())?;
        equal("Floci's checksum", &sha256(&bytes).as_str(), &digest)?;
        std::fs::write(&file, bytes).map_err(failed("Floci cannot be kept"))?;
    }
    std::fs::set_permissions(&file, Permissions::from_mode(0o755))
        .map_err(failed("Floci cannot be made to run"))?;
    Ok(file)
}

fn zipped(binary: &Path) -> Result<Bytes, Failure> {
    let bytes = std::fs::read(binary).map_err(failed("the gateway's build is not there"))?;
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(
        "bootstrap",
        SimpleFileOptions::default().unix_permissions(0o755),
    )
    .map_err(failed("the release cannot be packed"))?;
    zip.write_all(&bytes)
        .map_err(failed("the release cannot be packed"))?;
    let packed = zip
        .finish()
        .map_err(failed("the release cannot be packed"))?;
    Ok(packed.into_inner().into())
}

async fn postgres(folder: &Path) -> Result<Server, Failure> {
    let server = Server::start(
        "postgres",
        folder,
        Command::new("docker")
            .args(["run", "--rm", "--name", POSTGRES_CONTAINER])
            .args(["--publish", POSTGRES_PORTS])
            .args(["--env", "POSTGRES_PASSWORD=kiln-e2e-password", POSTGRES]),
    )?;
    eventually("Postgres's start", Duration::from_mins(2), || async {
        let ready = finish(
            "asking Postgres",
            Command::new("docker")
                .args(["exec", POSTGRES_CONTAINER])
                .args(["pg_isready", "--host", "127.0.0.1"]),
        );
        Ok(ready.ok())
    })
    .await?;
    Ok(server)
}

async fn found(cli: &Cli, url: &str) -> Result<(), Failure> {
    let status = cli.run(&["status", "--domain", DOMAIN]).await?;
    equal(
        "the gateway found by its domain",
        &json!([status["gateway"]["provider"], status["gateway"]["url"]]),
        &json!(["ses", url]),
    )
}

async fn changed(cli: &Cli, url: &str) -> Result<(), Failure> {
    cli.run(&["set", "--domain", DOMAIN, "GATEWAY_LOG_LEVEL=debug"])
        .await?;
    found(cli, url).await?;
    equal(
        "the answer to a level that does not exist",
        &cli.refused(&["set", "--domain", DOMAIN, "GATEWAY_LOG_LEVEL=loud"])
            .await?,
        &"setting".to_owned(),
    )?;
    equal(
        "the answer to relaying files through Lambda",
        &cli.refused(&["set", "--domain", DOMAIN, "STORAGE_TRANSFER=relay"])
            .await?,
        &"setting".to_owned(),
    )
}

async fn found_in_its_region(cli: &Cli, url: &str) -> Result<(), Failure> {
    let elsewhere = cli.with([("AWS_REGION", "eu-west-1")]);
    let line = ["status", "--domain", DOMAIN, "--region", REGION];
    let status = elsewhere.run(&line).await?;
    equal(
        "the address of the gateway found in its region",
        &status["gateway"]["url"],
        &json!(url),
    )
}

async fn admin_key_rotated(cli: &mut Cli, url: &str) -> Result<(), Failure> {
    let answer = cli
        .run(&["rotate", "admin-key", "--domain", DOMAIN])
        .await?;
    equal(
        "the answer to the old admin key",
        &cli.refused(&["status", "--domain", DOMAIN]).await?,
        &"wrong_admin_key".to_owned(),
    )?;
    *cli = cli.with([(cli::ADMIN_KEY, view::string(&answer, "/adminKey")?)]);
    found(cli, url).await
}

async fn signing_key_rotated(cli: &Cli, url: &str) -> Result<(), Failure> {
    cli.run(&["rotate", "signing-key", "--domain", DOMAIN])
        .await?;
    let unread = || failed("the signing keys do not read");
    let answer = Client::new()
        .get(format!("{url}/.well-known/jwks.json"))
        .send()
        .await
        .map_err(unread())?;
    let published: Value = answer.json().await.map_err(unread())?;
    let keys = view::list(&published, "/keys")?;
    equal("the signing keys published", &keys.len(), &2)
}

async fn removed(cli: &Cli) -> Result<(), Failure> {
    cli.run(&["remove", "ses", "--domain", DOMAIN, "--purge", "--yes"])
        .await?;
    equal(
        "the answer once the gateway is removed",
        &cli.refused(&["status", "--domain", DOMAIN]).await?,
        &"not_deployed".to_owned(),
    )
}

pub async fn run(
    binary: &Path,
    cli: &Path,
    options: &Options,
    report: &mut Report,
) -> Result<(), Failure> {
    let folder = fresh_folder("ses")?;
    let asset = Asset {
        name: RELEASE_FILE.to_owned(),
        bytes: zipped(binary)?,
    };
    let cli = command(cli, "ses", Some(asset), &folder).await?;
    let _postgres = postgres(&folder).await?;
    let aws = Server::start(
        "floci",
        &folder,
        Command::new(floci().await?).env("FLOCI_SERVICES_LAMBDA_EXECUTOR", "process"),
    )?;
    aws.answers(
        &format!("{FLOCI_URL}/_floci/health"),
        Duration::from_mins(1),
    )
    .await?;

    let cli = cli.with([
        ("AWS_ENDPOINT_URL", FLOCI_URL),
        ("AWS_REGION", REGION),
        ("AWS_ACCESS_KEY_ID", "test"),
        ("AWS_SECRET_ACCESS_KEY", "test"),
        ("DATABASE_URL", DATABASE_URL),
    ]);
    let add = ["add", "ses", "--domain", DOMAIN, "--region", REGION];
    let added = cli.run(&add).await?;
    let limit = format!("{STORAGE_LIMIT}={STORAGE_LIMIT_BYTES}");
    cli.run(&["set", "--domain", DOMAIN, &limit]).await?;
    cli.run(&add).await?;

    let control = ses::start(Settings {
        floci_url: FLOCI_URL.to_owned(),
        region: REGION.to_owned(),
        domain: DOMAIN.to_owned(),
        records: serde_json::from_value(added["dns"].clone())
            .map_err(failed("the command answered no DNS records"))?,
    })
    .await
    .map_err(failed("Amazon SES's part cannot be played"))?;
    let target = Target {
        cli: cli.clone(),
        url: view::string(&added, "/gateway/url")?,
        admin_key: view::string(&added, "/adminKey")?,
        control: Some(control),
        transfer: Some(Transfer::Links),
    };
    runner::run(options, &target, report).await;
    report.record(
        "command: a newer release than the one running is named",
        newer(&target).await,
    );

    let mut cli = cli.with([(cli::ADMIN_KEY, &target.admin_key)]);
    let url = target.url.as_str();
    report.record(
        "command: the gateway is found by its domain",
        found(&cli, url).await,
    );
    report.record(
        "command: a gateway in another region than AWS is set to is found with --region",
        found_in_its_region(&cli, url).await,
    );
    report.record(
        "command: a changed setting leaves the gateway running",
        changed(&cli, url).await,
    );
    report.record(
        "command: a new admin key ends the old one",
        admin_key_rotated(&mut cli, url).await,
    );
    report.record(
        "command: a new signing key stands beside the last one",
        signing_key_rotated(&cli, url).await,
    );
    report.record("command: a removed gateway is gone", removed(&cli).await);
    Ok(())
}
