use std::fmt::Debug;
use std::future::Future;
use std::time::Duration;

use tokio::time::Instant;

const POLL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Failure(String);

impl Failure {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

pub fn equal<T: PartialEq + Debug>(what: &str, found: &T, expected: &T) -> Result<(), Failure> {
    if found == expected {
        return Ok(());
    }
    Err(Failure::new(format!(
        "{what}: found {found:?}, expected {expected:?}"
    )))
}

pub fn holds(what: &str, condition: bool) -> Result<(), Failure> {
    if condition {
        Ok(())
    } else {
        Err(Failure::new(format!("{what} does not hold")))
    }
}

pub async fn eventually<T, F, Fut>(
    what: &str,
    within: Duration,
    mut attempt: F,
) -> Result<T, Failure>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<Option<T>, Failure>>,
{
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = attempt().await? {
            return Ok(found);
        }
        if Instant::now() >= deadline {
            return Err(Failure::new(format!(
                "{what} did not happen within {} seconds",
                within.as_secs()
            )));
        }
        tokio::time::sleep(POLL).await;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed(String),
    Skipped(String),
}

#[derive(Debug, Default)]
pub struct Report {
    pub results: Vec<(String, Outcome)>,
}

impl Report {
    pub fn record(&mut self, name: &str, result: Result<(), Failure>) {
        let outcome = match result {
            Ok(()) => Outcome::Passed,
            Err(failure) => Outcome::Failed(failure.to_string()),
        };
        match &outcome {
            Outcome::Passed => tracing::info!(check = name, "passed"),
            Outcome::Failed(reason) => tracing::error!(check = name, %reason, "failed"),
            Outcome::Skipped(reason) => tracing::warn!(check = name, %reason, "skipped"),
        }
        self.results.push((name.to_owned(), outcome));
    }

    pub fn skip(&mut self, name: &str, reason: &str) {
        tracing::warn!(check = name, reason, "skipped");
        self.results
            .push((name.to_owned(), Outcome::Skipped(reason.to_owned())));
    }

    #[must_use]
    pub fn failed(&self) -> usize {
        self.results
            .iter()
            .filter(|(_, outcome)| matches!(outcome, Outcome::Failed(_)))
            .count()
    }
}

#[cfg(test)]
mod tests;
