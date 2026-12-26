use std::path::PathBuf;
use std::process::Output;

use serde_json::Value;
use tokio::process::Command;

use super::check::Failure;
use super::view;

const ADMIN_KEY: &str = "METIS_GATEWAY_ADMIN_KEY";
const PASSWORD: &str = "METIS_ACCOUNT_PASSWORD";

#[derive(Debug, Clone)]
pub struct Cli {
    binary: PathBuf,
    url: String,
    admin_key: String,
}

fn shown(line: &[&str]) -> String {
    format!("metis-gateway {}", line.join(" "))
}

fn read(line: &[&str], output: &Output) -> Result<Value, Failure> {
    serde_json::from_slice(&output.stdout).map_err(|error| {
        Failure::new(format!(
            "{} printed no JSON: {error}: {}",
            shown(line),
            String::from_utf8_lossy(&output.stderr)
        ))
    })
}

impl Cli {
    #[must_use]
    pub fn new(binary: PathBuf, url: &str, admin_key: &str) -> Self {
        Self {
            binary,
            url: url.to_owned(),
            admin_key: admin_key.to_owned(),
        }
    }

    #[must_use]
    pub fn with_key(&self, admin_key: &str) -> Self {
        Self::new(self.binary.clone(), &self.url, admin_key)
    }

    async fn output(&self, line: &[&str], password: Option<&str>) -> Result<Output, Failure> {
        let mut command = Command::new(&self.binary);
        command
            .args(line)
            .args(["--json", "--yes", "--url", &self.url])
            .env(ADMIN_KEY, &self.admin_key)
            .env_remove(PASSWORD);
        if let Some(password) = password {
            command.env(PASSWORD, password);
        }
        command.output().await.map_err(|error| {
            Failure::new(format!("{} cannot be run: {error}", self.binary.display()))
        })
    }

    async fn answered(&self, line: &[&str], password: Option<&str>) -> Result<Value, Failure> {
        let output = self.output(line, password).await?;
        let answer = read(line, &output)?;
        if output.status.success() {
            Ok(answer)
        } else {
            Err(Failure::new(format!("{} failed: {answer}", shown(line))))
        }
    }

    pub async fn run(&self, line: &[&str]) -> Result<Value, Failure> {
        self.answered(line, None).await
    }

    pub async fn run_with_password(&self, line: &[&str], password: &str) -> Result<Value, Failure> {
        self.answered(line, Some(password)).await
    }

    pub async fn refused(&self, line: &[&str]) -> Result<String, Failure> {
        let output = self.output(line, None).await?;
        let answer = read(line, &output)?;
        if output.status.success() {
            return Err(Failure::new(format!("{} was not refused", shown(line))));
        }
        view::string(&answer, "/error/code")
    }
}
