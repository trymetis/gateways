use std::fs::OpenOptions;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use metis_gateway_contract::backend::Chain;
use reqwest::Client;

use super::{answers, failed};
use crate::runner::check::{Failure, eventually};

#[derive(Debug)]
pub struct Server {
    child: Child,
    log: PathBuf,
}

impl Server {
    pub fn start(name: &str, folder: &Path, command: &mut Command) -> Result<Self, Failure> {
        let log = folder.join(format!("{name}.log"));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .map_err(failed("a log cannot be opened"))?;
        let errors = file.try_clone().map_err(failed("a log cannot be opened"))?;
        let child = command
            .stdin(Stdio::null())
            .stdout(file)
            .stderr(errors)
            .process_group(0)
            .spawn()
            .map_err(failed(&format!("{name} cannot be started")))?;
        Ok(Self { child, log })
    }

    pub async fn answers(&self, url: &str, within: Duration) -> Result<(), Failure> {
        let client = Client::new();
        let what = format!("an answer at {url}, with the log in {}", self.log.display());
        eventually(&what, within, || async {
            Ok(answers(&client, url).await.then_some(()))
        })
        .await
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let group = format!("-{}", self.child.id());
        let stopped = Command::new("kill")
            .args(["-INT", "--", &group])
            .status()
            .and_then(|_| self.child.wait());
        if let Err(error) = stopped {
            tracing::warn!(log = %self.log.display(), error = %Chain(&error), "a server was not stopped");
        }
    }
}

pub fn finish(what: &str, command: &mut Command) -> Result<(), Failure> {
    let output = command
        .output()
        .map_err(failed(&format!("{what} cannot be started")))?;
    if output.status.success() {
        return Ok(());
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    Err(Failure::new(format!("{what} failed: {}", errors.trim())))
}
