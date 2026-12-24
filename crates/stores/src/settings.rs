use std::num::NonZeroU16;

use jiff::SignedDuration;
use metis_gateway_config::{Base64Key, HexKey, Seconds, Seeds, settings};
use metis_gateway_contract::address::Domain;
use metis_gateway_contract::drive::Transfer;
use metis_gateway_contract::web::{HttpsOrLoopbackHttp, WebUrl};
use tracing::level_filters::LevelFilter;

use crate::policy::{
    DEFAULT_FIRST_WAIT, DEFAULT_FREE_ATTEMPTS, DEFAULT_LINK_LIFETIME, DEFAULT_LONGEST_WAIT, Policy,
    Throttle,
};

const DEFAULT_PART_SIZE: u64 = 16 * 1024 * 1024;
const DEFAULT_DRIVE_LINK_LIFETIME: SignedDuration = SignedDuration::from_hours(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SharedSettingsError {
    #[error("GATEWAY_SIGN_IN_LONGEST_WAIT_SECONDS is at least GATEWAY_SIGN_IN_FIRST_WAIT_SECONDS")]
    LongestWait,
}

#[settings(prefix = "GATEWAY_")]
#[derive(Debug, Clone)]
pub struct SharedSettings {
    pub domain: Domain,
    pub url: WebUrl<HttpsOrLoopbackHttp>,
    #[setting(name = "ADMIN_KEY_SHA256")]
    pub admin_key_hash: HexKey,
    pub token_key: Base64Key,
    pub signing_keys: Seeds,
    pub max_body_bytes: Option<usize>,
    #[setting(default = DEFAULT_FREE_ATTEMPTS)]
    pub sign_in_free_attempts: u32,
    #[setting(name = "SIGN_IN_FIRST_WAIT_SECONDS", default = Seconds(DEFAULT_FIRST_WAIT))]
    pub sign_in_first_wait: Seconds,
    #[setting(name = "SIGN_IN_LONGEST_WAIT_SECONDS", default = Seconds(DEFAULT_LONGEST_WAIT))]
    pub sign_in_longest_wait: Seconds,
    #[setting(name = "LINK_LIFETIME_SECONDS", default = Seconds(DEFAULT_LINK_LIFETIME))]
    pub link_lifetime: Seconds,
    pub empty_trash_days: Option<NonZeroU16>,
}

#[settings(prefix = "GATEWAY_")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogSettings {
    #[setting(default = LevelFilter::INFO)]
    pub log_level: LevelFilter,
}

#[settings(prefix = "DRIVE_")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriveSettings {
    pub transfer: Option<Transfer>,
    pub max_bytes: Option<u64>,
    #[setting(name = "PART_BYTES", default = DEFAULT_PART_SIZE)]
    pub part_size: u64,
    #[setting(name = "LINK_SECONDS", default = Seconds(DEFAULT_DRIVE_LINK_LIFETIME))]
    pub link_lifetime: Seconds,
}

impl SharedSettings {
    #[must_use]
    pub fn trash_lifetime(&self) -> Option<SignedDuration> {
        self.empty_trash_days
            .map(|days| SignedDuration::from_hours(24 * i64::from(days.get())))
    }

    pub fn policy(&self) -> Result<Policy, SharedSettingsError> {
        let (first_wait, longest_wait) = (self.sign_in_first_wait.0, self.sign_in_longest_wait.0);
        if longest_wait < first_wait {
            return Err(SharedSettingsError::LongestWait);
        }
        Ok(Policy {
            throttle: Throttle {
                free_attempts: self.sign_in_free_attempts,
                first_wait,
                longest_wait,
            },
            link_lifetime: self.link_lifetime.0,
        })
    }
}

#[cfg(test)]
mod tests;
