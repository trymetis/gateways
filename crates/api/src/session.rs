use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::Timestamp;
use metis_gateway_contract::account::CredentialStamp;
use metis_gateway_contract::id::{AccountId, ClientId};
use metis_gateway_contract::oauth::{RedirectUri, ScopeSet};
use serde::{Deserialize, Serialize};

use crate::settings::TokenKey;
use crate::token;

pub const SIGN_IN_COOKIE: &str = "__Host-metis-gateway-sign-in";

const SIGN_IN_LABEL: &[u8] = b"sign-in";
const CONSENT_LABEL: &[u8] = b"consent";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    #[error("the value is not in the expected form")]
    Malformed,
    #[error("the signature does not match")]
    Signature,
    #[error("the value has expired")]
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    pub account: AccountId,
    pub expires_at: Timestamp,
}

fn sign_in_mac(
    key: &TokenKey,
    account: &AccountId,
    expires: i64,
    stamp: &CredentialStamp,
) -> [u8; 32] {
    token::mac(
        key,
        &[
            SIGN_IN_LABEL,
            account.as_str().as_bytes(),
            &expires.to_be_bytes(),
            stamp.bytes(),
        ],
    )
}

pub fn sign_in_value(key: &TokenKey, sign_in: &SignIn, stamp: &CredentialStamp) -> String {
    let expires = sign_in.expires_at.as_second();
    format!(
        "{}.{expires}.{}",
        URL_SAFE_NO_PAD.encode(sign_in.account.as_str()),
        URL_SAFE_NO_PAD.encode(sign_in_mac(key, &sign_in.account, expires, stamp))
    )
}

pub struct SignInClaim {
    sign_in: SignIn,
    mac: Vec<u8>,
}

impl std::fmt::Debug for SignInClaim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInClaim")
            .field("sign_in", &self.sign_in)
            .finish_non_exhaustive()
    }
}

impl SignInClaim {
    pub fn read(value: &str, now: Timestamp) -> Result<Self, SessionError> {
        let mut parts = value.split('.');
        let (Some(account), Some(expires), Some(mac), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(SessionError::Malformed);
        };
        let account = URL_SAFE_NO_PAD
            .decode(account)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| AccountId::try_from(text).ok())
            .ok_or(SessionError::Malformed)?;
        let expires_at = expires
            .parse::<i64>()
            .ok()
            .and_then(|seconds| Timestamp::from_second(seconds).ok())
            .ok_or(SessionError::Malformed)?;
        let mac = URL_SAFE_NO_PAD
            .decode(mac)
            .map_err(|_| SessionError::Malformed)?;
        if expires_at <= now {
            return Err(SessionError::Expired);
        }
        Ok(Self {
            sign_in: SignIn {
                account,
                expires_at,
            },
            mac,
        })
    }

    #[must_use]
    pub const fn account(&self) -> &AccountId {
        &self.sign_in.account
    }

    pub fn verify(self, key: &TokenKey, stamp: &CredentialStamp) -> Result<SignIn, SessionError> {
        let expected = sign_in_mac(
            key,
            &self.sign_in.account,
            self.sign_in.expires_at.as_second(),
            stamp,
        );
        if token::same(&expected, &self.mac) {
            Ok(self.sign_in)
        } else {
            Err(SessionError::Signature)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consent {
    pub client: ClientId,
    pub account: AccountId,
    pub redirect_uri: RedirectUri,
    pub state: String,
    pub scopes: ScopeSet,
    pub expires_at: Timestamp,
}

#[derive(Serialize, Deserialize)]
struct ConsentFields {
    client: String,
    account: String,
    redirect_uri: String,
    state: String,
    scopes: String,
    expires: i64,
}

pub fn consent_value(key: &TokenKey, consent: &Consent) -> String {
    let fields = ConsentFields {
        client: consent.client.as_str().to_owned(),
        account: consent.account.as_str().to_owned(),
        redirect_uri: consent.redirect_uri.as_str().to_owned(),
        state: consent.state.clone(),
        scopes: consent.scopes.to_string(),
        expires: consent.expires_at.as_second(),
    };
    let json = serde_json::to_vec(&fields).unwrap_or_default();
    format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(&json),
        URL_SAFE_NO_PAD.encode(token::mac(key, &[CONSENT_LABEL, &json]))
    )
}

pub fn read_consent(key: &TokenKey, value: &str, now: Timestamp) -> Result<Consent, SessionError> {
    let (json, mac) = value.split_once('.').ok_or(SessionError::Malformed)?;
    let json = URL_SAFE_NO_PAD
        .decode(json)
        .map_err(|_| SessionError::Malformed)?;
    let mac = URL_SAFE_NO_PAD
        .decode(mac)
        .map_err(|_| SessionError::Malformed)?;
    if !token::same(&token::mac(key, &[CONSENT_LABEL, &json]), &mac) {
        return Err(SessionError::Signature);
    }
    let fields: ConsentFields =
        serde_json::from_slice(&json).map_err(|_| SessionError::Malformed)?;
    let expires_at = Timestamp::from_second(fields.expires).map_err(|_| SessionError::Malformed)?;
    if expires_at <= now {
        return Err(SessionError::Expired);
    }
    Ok(Consent {
        client: fields.client.parse().map_err(|_| SessionError::Malformed)?,
        account: fields
            .account
            .parse()
            .map_err(|_| SessionError::Malformed)?,
        redirect_uri: fields
            .redirect_uri
            .parse()
            .map_err(|_| SessionError::Malformed)?,
        state: fields.state,
        scopes: fields.scopes.parse().map_err(|_| SessionError::Malformed)?,
        expires_at,
    })
}

#[cfg(test)]
mod tests;
