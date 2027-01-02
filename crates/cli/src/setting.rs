use std::collections::HashMap;
use std::str::FromStr;

use metis_gateway_config::SettingError;
use metis_gateway_stores::{
    DriveSettings, LogSettings, MailSettings, SharedSettings, SharedSettingsError, StorageSettings,
};

pub const DOMAIN: &str = "GATEWAY_DOMAIN";
pub const URL: &str = "GATEWAY_URL";
pub const ADMIN_KEY: &str = "GATEWAY_ADMIN_KEY_SHA256";
pub const TOKEN_KEY: &str = "GATEWAY_TOKEN_KEY";
pub const SIGNING_KEYS: &str = "GATEWAY_SIGNING_KEYS";

const MANAGED: [&str; 5] = [DOMAIN, URL, ADMIN_KEY, TOKEN_KEY, SIGNING_KEYS];
const TRANSFER: &str = "STORAGE_TRANSFER";
const LINKS: &str = "links";
const RELAY: &str = "relay";
const ANY_KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const ANY_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, thiserror::Error)]
pub enum ChangeError {
    #[error("a setting is given as NAME=VALUE")]
    Shape,
    #[error("no setting of a gateway is named {0}")]
    Unknown(String),
    #[error("{0} is kept by `add` and `rotate`")]
    Managed(String),
    #[error(transparent)]
    Value(#[from] SettingError),
    #[error(transparent)]
    Together(#[from] SharedSettingsError),
}

pub fn signing_keys(new: &str, existing: Option<&str>) -> String {
    let previous = existing.and_then(|keys| keys.split(',').next());
    previous.map_or_else(|| new.to_owned(), |previous| format!("{new},{previous}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub name: String,
    pub value: Option<String>,
}

impl FromStr for Change {
    type Err = ChangeError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (name, value) = text.split_once('=').ok_or(ChangeError::Shape)?;
        if MANAGED.contains(&name) {
            return Err(ChangeError::Managed(name.to_owned()));
        }
        let known = [
            LogSettings::names(),
            SharedSettings::names(),
            MailSettings::names(),
            DriveSettings::names(),
            StorageSettings::names(),
        ]
        .concat();
        if !known.contains(&name) {
            return Err(ChangeError::Unknown(name.to_owned()));
        }
        Ok(Self {
            name: name.to_owned(),
            value: Some(value.trim())
                .filter(|value| !value.is_empty())
                .map(str::to_owned),
        })
    }
}

impl Change {
    pub fn asks_for_links(&self) -> bool {
        self.name == TRANSFER && self.value.as_deref() == Some(LINKS)
    }

    pub fn asks_for_relay(&self) -> bool {
        self.name == TRANSFER && self.value.as_deref() == Some(RELAY)
    }

    pub fn check(&self, mut settings: HashMap<String, String>) -> Result<(), ChangeError> {
        for (name, value) in [
            (ADMIN_KEY, ANY_HASH),
            (TOKEN_KEY, ANY_KEY),
            (SIGNING_KEYS, ANY_KEY),
        ] {
            settings.insert(name.to_owned(), value.to_owned());
        }
        match &self.value {
            Some(value) => settings.insert(self.name.clone(), value.clone()),
            None => settings.remove(&self.name),
        };
        LogSettings::from_vars(&settings)?;
        MailSettings::from_vars(&settings)?;
        DriveSettings::from_vars(&settings)?;
        StorageSettings::from_vars(&settings)?;
        SharedSettings::from_vars(&settings)?.policy()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
