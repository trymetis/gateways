use std::collections::{BTreeMap, HashMap};

use metis_gateway_contract::address::Domain;

use crate::answer::Run;
use crate::database::{self, UnknownDatabase};
use crate::setting;

const IMAGE: &str = "ghcr.io/trymetis/metis-gateway-resend";
const PORT: u16 = 8080;
const DATA: &str = "/data";
pub const BUCKET: &str = "S3_BUCKET";
const OWN: [&str; 8] = [
    "GATEWAY_",
    "MAIL_",
    "DRIVE_",
    "STORAGE_",
    "DATABASE_",
    "BLOB_",
    "S3_",
    "RESEND_",
];
const GIVEN: [&str; 9] = [
    "DATABASE_URL",
    "DATABASE_TOKEN",
    "S3_ENDPOINT",
    "S3_REGION",
    "S3_BUCKET",
    "S3_ACCESS_KEY",
    "S3_SECRET",
    "S3_PATH_STYLE",
    "RESEND_BASE_URL",
];

pub type Environment = BTreeMap<String, String>;

fn picked(vars: &HashMap<String, String>, wanted: impl Fn(&str) -> bool) -> Environment {
    vars.iter()
        .filter(|(name, value)| wanted(name) && !value.trim().is_empty())
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

pub fn current(vars: &HashMap<String, String>, domain: &Domain) -> Option<Environment> {
    let named = vars.get(setting::DOMAIN).map(String::as_str);
    (named == Some(domain.as_str()))
        .then(|| picked(vars, |name| OWN.iter().any(|own| name.starts_with(own))))
}

pub fn given(vars: &HashMap<String, String>) -> Environment {
    picked(vars, |name| GIVEN.contains(&name))
}

pub fn run(environment: Environment, release: Option<&str>) -> Result<Run, UnknownDatabase> {
    let database = environment
        .get(database::URL)
        .map(|url| database::driver(url))
        .transpose()?;
    let files = environment.contains_key(BUCKET).then_some("s3");
    let image = release.map(|release| {
        let (database, files) = (database.unwrap_or("sqlite"), files.unwrap_or("local"));
        format!("{IMAGE}:v{release}-{database}-{files}")
    });
    Ok(Run {
        image,
        port: PORT,
        volume: (database.is_none() || files.is_none()).then_some(DATA),
        environment,
    })
}

#[cfg(test)]
mod tests;
