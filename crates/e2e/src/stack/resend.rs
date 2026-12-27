use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use reqwest::Client;
use serde_json::{Value, json};

use super::process::{Server, finish};
use super::{DOMAIN, HEALTH, STORAGE_LIMIT, STORAGE_LIMIT_BYTES, failed, fresh_folder};
use crate::local::github::{self, Release};
use crate::local::resend::{self, Local};
use crate::runner::check::{Failure, Report, equal};
use crate::runner::cli::{self, Cli};
use crate::runner::{self, Options, Target, view};

const URL: &str = "http://localhost:8080";
const RELEASE: &str = "gateway-resend-v9.9.9";
const API_KEY: &str = "re_kiln_e2e_key";
const CONTAINER: &str = "metis-gateways-e2e-resend";
const DOCKERFILE: &str = "crates/gateway-resend/Dockerfile";
const CERTIFICATES: &str = "/etc/ssl/certs:/etc/ssl/certs:ro";

struct Leftovers {
    image: String,
}

impl Drop for Leftovers {
    fn drop(&mut self) {
        for (what, line) in [
            ("deleting the volume", ["volume", "rm", CONTAINER]),
            ("deleting the image", ["image", "rm", &self.image]),
        ] {
            if let Err(error) = finish(what, Command::new("docker").args(line)) {
                tracing::warn!(%error, "something of the gateway is left");
            }
        }
    }
}

struct Gateway {
    cli: Cli,
    folder: PathBuf,
    server: Option<Server>,
    leftovers: Leftovers,
}

fn build(image: &str, binary: &Path, folder: &Path) -> Result<(), Failure> {
    let architecture = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => return Err(Failure::new(format!("there is no image for {other}"))),
    };
    let context = folder.join("image");
    let built = context.join("dist").join(architecture);
    std::fs::create_dir_all(&built).map_err(failed("the image has no folder"))?;
    std::fs::copy(binary, built.join("metis-gateway-resend"))
        .map_err(failed("the gateway's build is not there"))?;
    std::fs::copy("NOTICE", context.join("dist/THIRD_PARTY_LICENSES.txt"))
        .map_err(failed("the image has no licences"))?;
    finish(
        "building the image",
        Command::new("docker")
            .args(["build", "--tag", image, "--file", DOCKERFILE])
            .arg(context),
    )
}

impl Gateway {
    async fn start(&mut self, answer: &Value) -> Result<(), Failure> {
        let settings: BTreeMap<String, String> =
            serde_json::from_value(answer["run"]["environment"].clone())
                .map_err(failed("the command answered no settings"))?;
        let folder = view::string(answer, "/run/volume")?;
        self.server = None;
        let mut docker = Command::new("docker");
        docker
            .args(["run", "--rm", "--name", CONTAINER, "--network", "host"])
            .args(["--volume", &format!("{CONTAINER}:{folder}")])
            .args(["--volume", CERTIFICATES])
            .args(settings.keys().flat_map(|name| ["--env", name]))
            .arg(&self.leftovers.image)
            .envs(&settings);
        let server = Server::start("gateway", &self.folder, &mut docker)?;
        server
            .answers(&format!("{URL}{HEALTH}"), Duration::from_secs(30))
            .await?;
        self.server = Some(server);
        self.cli = self.cli.with(settings);
        Ok(())
    }

    async fn updated(&mut self) -> Result<(), Failure> {
        let first = self
            .cli
            .run(&["set", "--domain", DOMAIN, "GATEWAY_LOG_LEVEL=debug"]);
        let kept = first.await?["run"]["environment"].clone();
        let line = ["add", "resend", "--domain", DOMAIN, "--url", URL];
        let answer = self.cli.run(&line).await?;
        equal("a second admin key", &answer["adminKey"], &Value::Null)?;
        for name in ["GATEWAY_TOKEN_KEY", STORAGE_LIMIT] {
            equal(name, &answer["run"]["environment"][name], &kept[name])?;
        }
        self.start(&answer).await?;
        let status = self.cli.run(&["status", "--domain", DOMAIN]).await?;
        equal(
            "the gateway found by its settings",
            &json!([status["gateway"]["provider"], status["gateway"]["url"]]),
            &json!(["resend", URL]),
        )
    }

    async fn admin_key_rotated(&mut self) -> Result<(), Failure> {
        let status = ["status", "--domain", DOMAIN];
        let answer = self
            .cli
            .run(&["rotate", "admin-key", "--domain", DOMAIN])
            .await?;
        self.start(&answer).await?;
        equal(
            "the answer to the old admin key",
            &self.cli.refused(&status).await?,
            &"wrong_admin_key".to_owned(),
        )?;
        self.cli = self
            .cli
            .with([(cli::ADMIN_KEY, view::string(&answer, "/adminKey")?)]);
        self.cli.run(&status).await.map(|_| ())
    }

    async fn signing_key_rotated(&mut self) -> Result<(), Failure> {
        let line = ["rotate", "signing-key", "--domain", DOMAIN];
        let answer = self.cli.run(&line).await?;
        self.start(&answer).await?;
        let published = read(Client::new().get(format!("{URL}/.well-known/jwks.json"))).await?;
        let keys = view::list(&published, "/keys")?;
        equal("the signing keys published", &keys.len(), &2)
    }

    async fn removed(&self, resend: &Local) -> Result<(), Failure> {
        self.cli
            .run(&["remove", "resend", "--domain", DOMAIN, "--yes"])
            .await?;
        let webhooks = Client::new()
            .get(format!("{}/webhooks", resend.api))
            .bearer_auth(API_KEY);
        equal(
            "the webhooks left",
            &read(webhooks).await?["data"],
            &json!([]),
        )
    }
}

async fn read(request: reqwest::RequestBuilder) -> Result<Value, Failure> {
    let unread = || failed("an answer does not read");
    let answer = request.send().await.map_err(unread())?;
    answer.json().await.map_err(unread())
}

async fn unconfirmed(prepared: &Cli) -> Result<(), Failure> {
    let line = ["add", "resend", "--domain", DOMAIN, "--url", URL];
    equal(
        "the answer without the gateway's settings",
        &prepared.refused(&line).await?,
        &"unconfirmed".to_owned(),
    )
}

pub async fn run(binary: &Path, options: &Options, report: &mut Report) -> Result<(), Failure> {
    let folder = fresh_folder("resend")?;
    let resend = resend::start(API_KEY)
        .await
        .map_err(failed("Resend's part cannot be played"))?;
    let release = Release {
        tag: RELEASE.to_owned(),
        asset: None,
    };
    let github = github::start(release, &folder)
        .await
        .map_err(failed("the release cannot be served"))?;
    let prepared = Cli::new(options.cli.clone()).with([
        ("HTTPS_PROXY", github.proxy),
        ("SSL_CERT_FILE", github.certificate.display().to_string()),
        ("RESEND_API_KEY", API_KEY.to_owned()),
        ("RESEND_BASE_URL", resend.api.clone()),
    ]);
    let added = prepared
        .run(&["add", "resend", "--domain", DOMAIN, "--url", URL])
        .await?;
    let admin_key = view::string(&added, "/adminKey")?;
    let image = view::string(&added, "/run/image")?;
    build(&image, binary, &folder)?;
    let mut gateway = Gateway {
        cli: prepared.with([(cli::ADMIN_KEY, &admin_key)]),
        folder,
        server: None,
        leftovers: Leftovers { image },
    };
    gateway.start(&added).await?;
    let limit = format!("{STORAGE_LIMIT}={STORAGE_LIMIT_BYTES}");
    let answer = gateway
        .cli
        .run(&["set", "--domain", DOMAIN, &limit])
        .await?;
    gateway.start(&answer).await?;

    let target = Target {
        url: URL.to_owned(),
        admin_key,
        control: Some(resend.control.clone()),
    };
    runner::run(options, &target, report).await;

    report.record(
        "command: an update keeps the keys and the settings",
        gateway.updated().await,
    );
    report.record(
        "command: a gateway whose settings are lost gets no new keys unasked",
        unconfirmed(&prepared).await,
    );
    report.record(
        "command: a new admin key ends the old one",
        gateway.admin_key_rotated().await,
    );
    report.record(
        "command: a new signing key stands beside the last one",
        gateway.signing_key_rotated().await,
    );
    report.record(
        "command: a removed gateway hears nothing from Resend",
        gateway.removed(&resend).await,
    );
    Ok(())
}
