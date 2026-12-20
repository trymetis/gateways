use std::fmt;
use std::str::FromStr;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::SignedDuration;

const KEY_BYTES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    #[error("it is not 64 hexadecimal characters")]
    Hex,
    #[error("it is not 32 bytes in base64url")]
    Base64,
    #[error("it is not 32-byte seeds in base64url, separated by commas")]
    Seeds,
    #[error("it is not a whole number of seconds above zero")]
    Seconds,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(redacted)")
    }
}

impl FromStr for Secret {
    type Err = std::convert::Infallible;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(Self(value.to_owned()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HexKey(pub [u8; KEY_BYTES]);

impl FromStr for HexKey {
    type Err = ValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.len() != KEY_BYTES * 2 || !value.is_ascii() {
            return Err(ValueError::Hex);
        }
        let mut out = [0_u8; KEY_BYTES];
        for (index, slot) in out.iter_mut().enumerate() {
            let pair = value.get(index * 2..index * 2 + 2).ok_or(ValueError::Hex)?;
            *slot = u8::from_str_radix(pair, 16).map_err(|_| ValueError::Hex)?;
        }
        Ok(Self(out))
    }
}

fn base64_key(value: &str) -> Option<[u8; KEY_BYTES]> {
    URL_SAFE_NO_PAD
        .decode(value.trim())
        .ok()
        .and_then(|bytes| <[u8; KEY_BYTES]>::try_from(bytes).ok())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Base64Key(pub [u8; KEY_BYTES]);

impl FromStr for Base64Key {
    type Err = ValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        base64_key(value).map(Self).ok_or(ValueError::Base64)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seeds(pub Vec<[u8; KEY_BYTES]>);

impl FromStr for Seeds {
    type Err = ValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value
            .split(',')
            .filter(|seed| !seed.trim().is_empty())
            .map(|seed| base64_key(seed).ok_or(ValueError::Seeds))
            .collect::<Result<Vec<_>, _>>()
            .map(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seconds(pub SignedDuration);

impl FromStr for Seconds {
    type Err = ValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value
            .parse::<i64>()
            .ok()
            .filter(|seconds| *seconds > 0)
            .map(|seconds| Self(SignedDuration::from_secs(seconds)))
            .ok_or(ValueError::Seconds)
    }
}
