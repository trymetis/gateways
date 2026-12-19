use std::collections::HashMap;
use std::fmt::Write;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::SignedDuration;
use metis_gateway_accounts::{Policy, Throttle};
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
pub const SIGN_IN_FREE_ATTEMPTS: &str = "GATEWAY_SIGN_IN_FREE_ATTEMPTS";
pub const SIGN_IN_FIRST_WAIT_SECONDS: &str = "GATEWAY_SIGN_IN_FIRST_WAIT_SECONDS";
pub const SIGN_IN_LONGEST_WAIT_SECONDS: &str = "GATEWAY_SIGN_IN_LONGEST_WAIT_SECONDS";
pub const LINK_LIFETIME_SECONDS: &str = "GATEWAY_LINK_LIFETIME_SECONDS";

pub const NAMES: [&str; 11] = [
    DOMAIN,
    URL,
    ADMIN_KEY_SHA256,
    TOKEN_KEY,
    SIGNING_KEYS,
    MAX_BODY_BYTES,
    DRIVE_TRANSFER,
    SIGN_IN_FREE_ATTEMPTS,
    SIGN_IN_FIRST_WAIT_SECONDS,
    SIGN_IN_LONGEST_WAIT_SECONDS,
    LINK_LIFETIME_SECONDS,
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
    #[error("{SIGN_IN_FREE_ATTEMPTS} is a whole number")]
    FreeAttempts,
    #[error("{SIGN_IN_FIRST_WAIT_SECONDS} is a whole number of seconds above zero")]
    FirstWait,
    #[error("{SIGN_IN_LONGEST_WAIT_SECONDS} is a whole number of seconds, at least the first wait")]
    LongestWait,
    #[error("{LINK_LIFETIME_SECONDS} is a whole number of seconds above zero")]
    LinkLifetime,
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
    gateway_sign_in_free_attempts: Option<String>,
    gateway_sign_in_first_wait_seconds: Option<String>,
    gateway_sign_in_longest_wait_seconds: Option<String>,
    gateway_link_lifetime_seconds: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub settings: Settings,
    pub drive_transfer: Transfer,
    pub accounts: Policy,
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

fn seconds(value: Option<&str>, default: SignedDuration) -> Option<SignedDuration> {
    value.map_or(Some(default), |value| {
        value
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|seconds| *seconds > 0)
            .map(SignedDuration::from_secs)
    })
}

fn policy(raw: &Raw) -> Result<Policy, ConfigError> {
    let defaults = Policy::default();
    let free_attempts = raw
        .gateway_sign_in_free_attempts
        .as_deref()
        .map(|value| {
            value
                .trim()
                .parse::<u32>()
                .map_err(|_| ConfigError::FreeAttempts)
        })
        .transpose()?
        .unwrap_or(defaults.throttle.free_attempts);
    let first_wait = seconds(
        raw.gateway_sign_in_first_wait_seconds.as_deref(),
        defaults.throttle.first_wait,
    )
    .ok_or(ConfigError::FirstWait)?;
    let longest_wait = seconds(
        raw.gateway_sign_in_longest_wait_seconds.as_deref(),
        defaults.throttle.longest_wait,
    )
    .filter(|longest| *longest >= first_wait)
    .ok_or(ConfigError::LongestWait)?;
    let link_lifetime = seconds(
        raw.gateway_link_lifetime_seconds.as_deref(),
        defaults.link_lifetime,
    )
    .ok_or(ConfigError::LinkLifetime)?;
    Ok(Policy {
        throttle: Throttle {
            free_attempts,
            first_wait,
            longest_wait,
        },
        link_lifetime,
    })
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
    let accounts = policy(&raw)?;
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
    let drive_transfer = raw
        .drive_transfer
        .as_deref()
        .map(|value| {
            value
                .trim()
                .parse::<Transfer>()
                .map_err(|_| ConfigError::DriveTransfer)
        })
        .transpose()?
        .unwrap_or(Transfer::Relay);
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
        accounts,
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
