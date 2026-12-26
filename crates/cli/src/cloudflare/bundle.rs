use std::io::{Cursor, Read};
use std::path::Path;

use serde::Deserialize;
use zip::ZipArchive;
use zip::result::ZipError;

use super::api::Module;

const CONFIGURATION: &str = "wrangler.toml";

#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    #[error("the downloaded gateway cannot be opened")]
    Archive(#[from] ZipError),
    #[error("the downloaded gateway cannot be read")]
    File(#[from] std::io::Error),
    #[error("the downloaded gateway's settings cannot be read")]
    Configuration(#[from] toml::de::Error),
    #[error("the downloaded gateway lacks {0}")]
    Missing(String),
}

#[derive(Debug, Deserialize)]
struct Database {
    binding: String,
}

#[derive(Debug, Deserialize)]
struct Bucket {
    binding: String,
}

#[derive(Debug, Deserialize)]
struct Sender {
    name: String,
}

#[derive(Debug, Deserialize)]
struct Triggers {
    crons: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Configuration {
    main: String,
    compatibility_date: String,
    d1_databases: [Database; 1],
    r2_buckets: [Bucket; 1],
    send_email: [Sender; 1],
    triggers: Triggers,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Bundle {
    pub main_module: String,
    pub modules: Vec<Module>,
    pub compatibility_date: String,
    pub database: String,
    pub bucket: String,
    pub sender: String,
    pub crons: Vec<String>,
}

fn media_type(name: &str) -> Option<&'static str> {
    match Path::new(name).extension()?.to_str()? {
        "js" | "mjs" => Some("application/javascript+module"),
        "wasm" => Some("application/wasm"),
        _ => None,
    }
}

impl Bundle {
    pub fn read(archive: &[u8]) -> Result<Self, BundleError> {
        let mut archive = ZipArchive::new(Cursor::new(archive))?;
        let mut text = String::new();
        archive.by_name(CONFIGURATION)?.read_to_string(&mut text)?;
        let configuration: Configuration = toml::from_str(&text)?;
        let missing = || BundleError::Missing(configuration.main.clone());
        let (folder, main_module) = configuration.main.rsplit_once('/').ok_or_else(missing)?;
        let mut modules = Vec::new();
        for index in 0..archive.len() {
            let mut file = archive.by_index(index)?;
            let path = file.name()?.into_owned();
            let Some(name) = path
                .strip_prefix(folder)
                .and_then(|name| name.strip_prefix('/'))
                .map(str::to_owned)
            else {
                continue;
            };
            if let Some(media_type) = media_type(&name) {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)?;
                modules.push(Module {
                    name,
                    media_type,
                    bytes,
                });
            }
        }
        if modules.iter().all(|module| module.name != main_module) {
            return Err(missing());
        }
        let main_module = main_module.to_owned();
        let [database] = configuration.d1_databases;
        let [bucket] = configuration.r2_buckets;
        let [sender] = configuration.send_email;
        Ok(Self {
            main_module,
            modules,
            compatibility_date: configuration.compatibility_date,
            database: database.binding,
            bucket: bucket.binding,
            sender: sender.name,
            crons: configuration.triggers.crons,
        })
    }
}

#[cfg(test)]
mod tests;
