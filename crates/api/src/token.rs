use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use jiff::{SignedDuration, Timestamp};
use metis_gateway_contract::oauth::TokenHash;
use metis_gateway_contract::platform::{Platform, PlatformError};
use sha2::{Digest, Sha256};
use std::fmt::Write;
use subtle::ConstantTimeEq;
use uuid::Builder;

use crate::settings::TokenKey;

pub const ACCESS_PREFIX: &str = "mga_";
pub const REFRESH_PREFIX: &str = "mgr_";
pub const CLIENT_TOKEN_PREFIX: &str = "mgc_";
pub const CODE_PREFIX: &str = "mgo_";
pub const CLIENT_SECRET_PREFIX: &str = "mgs_";
pub const ACCOUNT_TOKEN_PREFIX: &str = "mgt_";
pub const ADMIN_KEY_PREFIX: &str = "mgk_";
pub const CALENDAR_LINK_PREFIX: &str = "mgl_";

pub const ACCESS_LIFETIME: SignedDuration = SignedDuration::from_mins(15);
pub const CODE_LIFETIME: SignedDuration = SignedDuration::from_mins(5);
pub const CLIENT_TOKEN_LIFETIME: SignedDuration = SignedDuration::from_mins(5);
pub const SIGN_IN_LIFETIME: SignedDuration = SignedDuration::from_hours(7 * 24);
pub const CONSENT_LIFETIME: SignedDuration = SignedDuration::from_mins(5);

const TOKEN_BYTES: usize = 32;
const HMAC_BLOCK_BYTES: usize = 64;
const UUID_RANDOM_BYTES: usize = 10;

pub const ACCESS_LABEL: &str = "access";
pub const REFRESH_LABEL: &str = "refresh";

#[must_use]
pub fn hash(token: &str) -> TokenHash {
    TokenHash::new(Sha256::digest(token.as_bytes()).into())
}

#[must_use]
pub fn admin_key_sha256(admin_key: &str) -> String {
    hash(admin_key)
        .bytes()
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

pub fn random(platform: &dyn Platform, prefix: &str) -> Result<String, PlatformError> {
    let mut bytes = [0_u8; TOKEN_BYTES];
    platform.fill_random(&mut bytes)?;
    Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(bytes)))
}

pub fn mac(key: &TokenKey, parts: &[&[u8]]) -> [u8; 32] {
    let mut block = [0_u8; HMAC_BLOCK_BYTES];
    if let Some(head) = block.get_mut(..key.bytes().len()) {
        head.copy_from_slice(key.bytes());
    }
    let mut hmac = <Hmac<Sha256> as KeyInit>::new(&block.into());
    for part in parts {
        hmac.update(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_be_bytes());
        hmac.update(part);
    }
    hmac.finalize().into_bytes().into()
}

pub fn derived(key: &TokenKey, prefix: &str, label: &str, from: &str) -> String {
    format!(
        "{prefix}{}",
        URL_SAFE_NO_PAD.encode(mac(key, &[label.as_bytes(), from.as_bytes()]))
    )
}

pub fn same(left: &[u8], right: &[u8]) -> bool {
    left.ct_eq(right).into()
}

pub fn new_id(platform: &dyn Platform) -> Result<String, PlatformError> {
    let mut random = [0_u8; UUID_RANDOM_BYTES];
    platform.fill_random(&mut random)?;
    let millis = u64::try_from(platform.now().as_millisecond()).unwrap_or(0);
    Ok(Builder::from_unix_timestamp_millis(millis, &random)
        .into_uuid()
        .to_string())
}

pub fn after(now: Timestamp, duration: SignedDuration) -> Timestamp {
    now.saturating_add(duration).unwrap_or(Timestamp::MAX)
}

#[cfg(test)]
mod tests;
