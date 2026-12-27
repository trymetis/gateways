use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Output;

use serde_json::Value;
use tokio::process::Command;

use super::check::Failure;
use super::view;

pub const URL: &str = "METIS_GATEWAY_URL";
pub const ADMIN_KEY: &str = "METIS_GATEWAY_ADMIN_KEY";
pub const PASSWORD: &str = "METIS_ACCOUNT_PASSWORD";

#[derive(Debug, Clone)]
pub struct Cli {
    binary: PathBuf,
    environment: BTreeMap<String, String>,
}

fn shown(line: &[&str]) -> String {
    format!("metis-gateway {}", line.join(" "))
}

impl Cli {
    #[must_use]
    pub const fn new(binary: PathBuf) -> Self {
        Self {
            binary,
            environment: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn with<N: Into<String>, V: Into<String>>(
        &self,
        variables: impl IntoIterator<Item = (N, V)>,
    ) -> Self {
        let mut cli = self.clone();
        cli.environment.extend(
            variables
                .into_iter()
                .map(|(name, value)| (name.into(), value.into())),
        );
        cli
    }

    async fn answer(&self, line: &[&str]) -> Result<(Output, Value), Failure> {
        let output = Command::new(&self.binary)
            .args(line)
            .arg("--json")
            .env_clear()
            .envs(&self.environment)
            .output()
            .await
            .map_err(|error| {
                Failure::new(format!("{} cannot be run: {error}", self.binary.display()))
            })?;
        let answer = serde_json::from_slice(&output.stdout).map_err(|error| {
            Failure::new(format!(
                "{} printed no JSON: {error}: {}",
                shown(line),
                String::from_utf8_lossy(&output.stderr)
            ))
        })?;
        Ok((output, answer))
    }

    pub async fn run(&self, line: &[&str]) -> Result<Value, Failure> {
        let (output, answer) = self.answer(line).await?;
        if output.status.success() {
            Ok(answer)
        } else {
            Err(Failure::new(format!("{} failed: {answer}", shown(line))))
        }
    }

    pub async fn refused(&self, line: &[&str]) -> Result<String, Failure> {
        let (output, answer) = self.answer(line).await?;
        if output.status.success() {
            return Err(Failure::new(format!("{} was not refused", shown(line))));
        }
        view::string(&answer, "/error/code")
    }
}
