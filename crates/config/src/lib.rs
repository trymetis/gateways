use std::collections::HashMap;
use std::fmt::Write;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use metis_gateway_api::{PublicUrl, Settings, SettingsError, SigningKeys, TokenKey, hash_token};
use metis_gateway_contract::address::{Domain, DomainError};
use metis_gateway_contract::drive::Transfer;
use metis_gateway_contract::oauth::TokenHash;
use metis_gateway_contract::web::WebUrlError;
use serde::Deserialize;

pub const DOMAIN: &str = "GATEWAY_DOMAIN";
pub const URL: &str = "GATEWAY_URL";
pub const ADMIN_KEY_SHA256: &str = "GATEWAY_ADMIN_KEY_SHA256";
pub const TOKEN_KEY: &str = "GATEWAY_TOKEN_KEY";
pub const SIGNING_KEYS: &str = "GATEWAY_SIGNING_KEYS";
pub const MAX_BODY_BYTES: &str = "GATEWAY_MAX_BODY_BYTES";
pub const DRIVE_TRANSFER: &str = "DRIVE_TRANSFER";

pub const NAMES: [&str; 7] = [
    DOMAIN,
    URL,
    ADMIN_KEY_SHA256,
    TOKEN_KEY,
    SIGNING_KEYS,
    MAX_BODY_BYTES,
    DRIVE_TRANSFER,
];

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("the settings cannot be read: {0}")]
    Read(#[from] config::ConfigError),
    #[error("{DOMAIN} is not a domain: {0}")]
    Domain(#[from] DomainError),
    #[error("{URL} is not a usable address: {0}")]
    Url(#[from] WebUrlError),
    #[error("{ADMIN_KEY_SHA256} is 64 hexadecimal characters")]
    AdminKey,
    #[error("{TOKEN_KEY} is 32 bytes in base64url")]
    TokenKey,
    #[error("{SIGNING_KEYS} holds 32-byte seeds in base64url, separated by commas")]
    SigningKey,
    #[error(transparent)]
    SigningKeys(#[from] SettingsError),
    #[error("{MAX_BODY_BYTES} is a whole number of bytes")]
    MaxBodyBytes,
    #[error("{DRIVE_TRANSFER} is links or relay")]
    DriveTransfer,
}

#[derive(Debug, Deserialize)]
struct Raw {
    gateway_domain: String,
    gateway_url: String,
    gateway_admin_key_sha256: String,
    gateway_token_key: String,
    gateway_signing_keys: String,
    gateway_max_body_bytes: Option<String>,
    drive_transfer: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub settings: Settings,
    pub drive_transfer: Transfer,
}

fn bytes32(value: &str) -> Option<[u8; 32]> {
    URL_SAFE_NO_PAD
        .decode(value.trim())
        .ok()
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
}

fn hex32(value: &str) -> Option<[u8; 32]> {
    let value = value.trim();
    if value.len() != 64 || !value.is_ascii() {
        return None;
    }
    let mut out = [0_u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        let pair = value.get(index * 2..index * 2 + 2)?;
        *slot = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(out)
}

pub fn load(
    vars: impl IntoIterator<Item = (String, String)>,
    default_max_body_bytes: usize,
) -> Result<GatewayConfig, ConfigError> {
    let vars: HashMap<String, String> = vars.into_iter().collect();
    let raw: Raw = config::Config::builder()
        .add_source(config::Environment::default().source(Some(vars)))
        .build()?
        .try_deserialize()?;
    let seeds = raw
        .gateway_signing_keys
        .split(',')
        .filter(|seed| !seed.trim().is_empty())
        .map(|seed| bytes32(seed).ok_or(ConfigError::SigningKey))
        .collect::<Result<Vec<_>, _>>()?;
    let max_body_bytes = raw
        .gateway_max_body_bytes
        .map(|value| {
            value
                .trim()
                .parse::<usize>()
                .map_err(|_| ConfigError::MaxBodyBytes)
        })
        .transpose()?
        .unwrap_or(default_max_body_bytes);
    let drive_transfer = match raw.drive_transfer.as_deref().map(str::trim) {
        None | Some("relay") => Transfer::Relay,
        Some("links") => Transfer::Links,
        Some(_) => return Err(ConfigError::DriveTransfer),
    };
    Ok(GatewayConfig {
        settings: Settings {
            domain: Domain::try_from(raw.gateway_domain.trim().to_owned())?,
            public_url: raw.gateway_url.trim().parse::<PublicUrl>()?,
            admin_key: TokenHash::new(
                hex32(&raw.gateway_admin_key_sha256).ok_or(ConfigError::AdminKey)?,
            ),
            token_key: TokenKey::new(bytes32(&raw.gateway_token_key).ok_or(ConfigError::TokenKey)?),
            signing_keys: SigningKeys::new(seeds)?,
            max_body_bytes,
        },
        drive_transfer,
    })
}

#[must_use]
pub fn admin_key_sha256(admin_key: &str) -> String {
    hash_token(admin_key)
        .bytes()
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

#[cfg(test)]
mod tests;
