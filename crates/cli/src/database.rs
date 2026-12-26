use std::collections::HashMap;

use metis_gateway_config::{Secret, settings};

use crate::error::CliError;

pub const URL: &str = "DATABASE_URL";
const TOKEN: &str = "DATABASE_TOKEN";

#[settings(prefix = "DATABASE_")]
#[derive(Debug)]
pub struct DatabaseSettings {
    url: Option<Secret>,
    token: Option<Secret>,
}

#[derive(Debug, thiserror::Error)]
#[error("DATABASE_URL starts with postgres:// or libsql://")]
pub struct UnknownDatabase;

pub fn driver(url: &str) -> Result<&'static str, UnknownDatabase> {
    match url.split_once("://").map(|(scheme, _)| scheme) {
        Some("postgres" | "postgresql") => Ok("postgres"),
        Some("libsql") => Ok("libsql"),
        _ => Err(UnknownDatabase),
    }
}

pub fn given(vars: &HashMap<String, String>) -> Result<Vec<(String, String)>, CliError> {
    let settings = DatabaseSettings::from_vars(vars)?;
    Ok([(URL, settings.url), (TOKEN, settings.token)]
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), value?.expose().to_owned())))
        .collect())
}

#[cfg(test)]
mod tests;
