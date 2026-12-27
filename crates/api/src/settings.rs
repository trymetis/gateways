use metis_gateway_macros::DebugCustom;
use std::fmt;
use std::num::NonZeroU16;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::SigningKey;
use metis_gateway_contract::address::Domain;
use metis_gateway_contract::oauth::TokenHash;
use metis_gateway_contract::web::GatewayUrl;
use sha2::{Digest, Sha256};

pub const TOKEN_KEY_BYTES: usize = 32;
pub const SIGNING_SEED_BYTES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error("at least one signing key is needed")]
    NoSigningKey,
}

#[derive(Clone, DebugCustom)]
pub struct TokenKey(#[debug(redact)] [u8; TOKEN_KEY_BYTES]);

impl TokenKey {
    #[must_use]
    pub const fn new(bytes: [u8; TOKEN_KEY_BYTES]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn bytes(&self) -> &[u8; TOKEN_KEY_BYTES] {
        &self.0
    }
}

#[derive(Clone, DebugCustom)]
pub struct KeyPair {
    pub id: String,
    #[debug(skip)]
    pub public: [u8; 32],
    #[debug(skip)]
    pub key: SigningKey,
}

#[derive(Clone)]
pub struct SigningKeys(Vec<KeyPair>);

impl SigningKeys {
    pub fn new(seeds: Vec<[u8; SIGNING_SEED_BYTES]>) -> Result<Self, SettingsError> {
        if seeds.is_empty() {
            return Err(SettingsError::NoSigningKey);
        }
        Ok(Self(
            seeds
                .into_iter()
                .map(|seed| {
                    let key = SigningKey::from_bytes(&seed);
                    let public = key.verifying_key().to_bytes();
                    KeyPair {
                        id: thumbprint(&public),
                        public,
                        key,
                    }
                })
                .collect(),
        ))
    }

    #[must_use]
    pub fn current(&self) -> Option<&KeyPair> {
        self.0.first()
    }

    #[must_use]
    pub fn all(&self) -> &[KeyPair] {
        &self.0
    }
}

impl fmt::Debug for SigningKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|pair| &pair.id))
            .finish()
    }
}

pub fn encode_x(public: &[u8; 32]) -> String {
    URL_SAFE_NO_PAD.encode(public)
}

fn thumbprint(public: &[u8; 32]) -> String {
    let canonical = format!(
        r#"{{"crv":"Ed25519","kty":"OKP","x":"{}"}}"#,
        encode_x(public)
    );
    URL_SAFE_NO_PAD.encode(Sha256::digest(canonical.as_bytes()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EmptyTrashDays {
    pub mail: Option<NonZeroU16>,
    pub drive: Option<NonZeroU16>,
}

impl EmptyTrashDays {
    #[must_use]
    pub const fn is_set(self) -> bool {
        self.mail.is_some() || self.drive.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub gateway: &'static str,
    pub version: &'static str,
    pub domain: Domain,
    pub public_url: GatewayUrl,
    pub admin_key: TokenHash,
    pub token_key: TokenKey,
    pub signing_keys: SigningKeys,
    pub max_body_bytes: usize,
    pub empty_trash_days: EmptyTrashDays,
}

impl Settings {
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.public_url.as_str().trim_end_matches('/'))
    }
}

#[cfg(test)]
mod tests;
