use std::fmt::Write;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

const KEY_BYTES: usize = 32;
const ADMIN_KEY_PREFIX: &str = "mgk_";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewKeys {
    pub admin_key_hash: String,
    pub token_key: String,
    pub signing_key: String,
}

impl NewKeys {
    pub fn under(admin_key: &str) -> Result<Self, getrandom::Error> {
        Ok(Self {
            admin_key_hash: hashed(admin_key),
            token_key: random()?,
            signing_key: random()?,
        })
    }
}

pub fn random() -> Result<String, getrandom::Error> {
    let mut key = [0_u8; KEY_BYTES];
    getrandom::fill(&mut key)?;
    Ok(URL_SAFE_NO_PAD.encode(key))
}

pub fn admin_key() -> Result<String, getrandom::Error> {
    Ok(format!("{ADMIN_KEY_PREFIX}{}", random()?))
}

pub fn hashed(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

#[cfg(test)]
mod tests;
