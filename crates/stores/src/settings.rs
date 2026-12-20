use jiff::SignedDuration;
use metis_gateway_config::{Base64Key, HexKey, Seconds, Seeds, settings};
use metis_gateway_contract::address::Domain;
use metis_gateway_contract::drive::Transfer;
use metis_gateway_contract::web::{HttpsOrLoopbackHttp, WebUrl};

const DEFAULT_PART_BYTES: u64 = 16 * 1024 * 1024;
const DEFAULT_DRIVE_LINK_LIFETIME: SignedDuration = SignedDuration::from_hours(1);

use crate::policy::{
    DEFAULT_FIRST_WAIT, DEFAULT_FREE_ATTEMPTS, DEFAULT_LINK_LIFETIME, DEFAULT_LONGEST_WAIT, Policy,
    Throttle,
};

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
    pub admin_key_sha256: HexKey,
    pub token_key: Base64Key,
    pub signing_keys: Seeds,
    pub max_body_bytes: Option<usize>,
    #[setting(default = DEFAULT_FREE_ATTEMPTS)]
    pub sign_in_free_attempts: u32,
    #[setting(default = Seconds(DEFAULT_FIRST_WAIT))]
    pub sign_in_first_wait_seconds: Seconds,
    #[setting(default = Seconds(DEFAULT_LONGEST_WAIT))]
    pub sign_in_longest_wait_seconds: Seconds,
    #[setting(default = Seconds(DEFAULT_LINK_LIFETIME))]
    pub link_lifetime_seconds: Seconds,
}

#[settings(prefix = "DRIVE_")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriveSettings {
    pub transfer: Option<Transfer>,
    #[setting(default = DEFAULT_PART_BYTES)]
    pub part_bytes: u64,
    #[setting(default = Seconds(DEFAULT_DRIVE_LINK_LIFETIME))]
    pub link_seconds: Seconds,
}

impl SharedSettings {
    pub fn policy(&self) -> Result<Policy, SharedSettingsError> {
        let (first_wait, longest_wait) = (
            self.sign_in_first_wait_seconds.0,
            self.sign_in_longest_wait_seconds.0,
        );
        if longest_wait < first_wait {
            return Err(SharedSettingsError::LongestWait);
        }
        Ok(Policy {
            throttle: Throttle {
                free_attempts: self.sign_in_free_attempts,
                first_wait,
                longest_wait,
            },
            link_lifetime: self.link_lifetime_seconds.0,
        })
    }
}

#[cfg(test)]
mod tests;
