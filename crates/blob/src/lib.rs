use metis_gateway_macros::DebugCustom;
use std::fmt;

use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::body::{Body, MediaType};
use metis_gateway_contract::drive::EntryName;
use metis_gateway_contract::id::AccountId;

const MAIL: &str = "mail";
const DRIVE: &str = "drive";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a stored blob key is not an account, a kind and an item")]
pub struct BlobKeyError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlobKey(String);

impl BlobKey {
    #[must_use]
    pub fn message(account: &AccountId, item: &str) -> Self {
        Self::new(account, MAIL, item)
    }

    #[must_use]
    pub fn file(account: &AccountId, file: &str) -> Self {
        Self::new(account, DRIVE, file)
    }

    fn new(account: &AccountId, kind: &str, item: &str) -> Self {
        Self(format!(
            "{}/{kind}/{}",
            segment(account.as_str()),
            segment(item)
        ))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for BlobKey {
    type Error = BlobKeyError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let mut parts = value.split('/');
        let shaped = matches!(
            (parts.next(), parts.next(), parts.next(), parts.next()),
            (Some(account), Some(MAIL | DRIVE), Some(item), None)
                if encoded(account) && encoded(item)
        );
        if shaped {
            Ok(Self(value))
        } else {
            Err(BlobKeyError)
        }
    }
}

impl fmt::Display for BlobKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

const fn plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

fn segment(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        if plain(byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
}

fn encoded(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = |offset: usize| {
                bytes
                    .get(at + offset)
                    .is_some_and(|byte| byte.is_ascii_digit() || (b'A'..=b'F').contains(byte))
            };
            if !(hex(1) && hex(2)) {
                return false;
            }
            at += 3;
        } else if plain(bytes[at]) {
            at += 1;
        } else {
            return false;
        }
    }
    !bytes.is_empty()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PartsId(String);

impl PartsId {
    #[must_use]
    pub const fn new(id: String) -> Self {
        Self(id)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedPart {
    pub number: u32,
    pub etag: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentPart {
    pub part: CompletedPart,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub disposition: String,
    pub media_type: MediaType,
}

impl Saved {
    #[must_use]
    pub fn new(name: &EntryName, media_type: MediaType) -> Self {
        let name = name.as_str();
        let plain: String = name
            .chars()
            .map(|c| match c {
                '"' | '\\' | '%' => '_',
                c if c == ' ' || c.is_ascii_graphic() => c,
                _ => '_',
            })
            .collect();
        Self {
            disposition: format!(
                "attachment; filename=\"{plain}\"; filename*=UTF-8''{}",
                segment(name)
            ),
            media_type,
        }
    }
}

#[derive(DebugCustom)]
pub struct Stored {
    #[debug(skip)]
    pub body: Body,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub min_part: u64,
    pub max_parts: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    #[error("no blob is stored under the key")]
    NotFound,
    #[error("the store cannot hand out links")]
    NoLinks,
    #[error("a link cannot expire before it is made")]
    Expiry,
    #[error("the parts are missing, out of order or their tags do not match")]
    PartsIncomplete,
    #[error("the body held {written} bytes where {expected} were declared")]
    Size { expected: u64, written: u64 },
    #[error(transparent)]
    Backend(#[from] BackendError),
}

pub fn part_number(number: u32) -> Result<u16, BlobError> {
    u16::try_from(number).map_err(|_| BlobError::PartsIncomplete)
}

pub fn logged<T>(
    operation: &'static str,
    key: &BlobKey,
    outcome: Result<T, BlobError>,
) -> Result<T, BlobError> {
    match &outcome {
        Ok(_) => tracing::debug!(operation, key = key.as_str(), "the storage answered"),
        Err(error) => {
            tracing::debug!(operation, key = key.as_str(), error = %Chain(error), "a storage request failed");
        }
    }
    outcome
}

#[async_trait]
pub trait BlobStore: Send + Sync {
    fn can_presign(&self) -> bool;
    fn limits(&self) -> Limits;
    async fn put(&self, key: &BlobKey, body: Body, size: u64) -> Result<(), BlobError>;
    async fn get(&self, key: &BlobKey) -> Result<Stored, BlobError>;
    async fn delete(&self, keys: &[BlobKey]) -> Result<(), BlobError>;
    async fn start_parts(&self, key: &BlobKey) -> Result<PartsId, BlobError>;
    async fn put_part(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        number: u32,
        body: Body,
        size: u64,
    ) -> Result<String, BlobError>;
    async fn sent_parts(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        now: Timestamp,
    ) -> Result<Vec<SentPart>, BlobError>;
    async fn complete_parts(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        completed: &[CompletedPart],
    ) -> Result<(), BlobError>;
    async fn abort_parts(&self, key: &BlobKey, parts: &PartsId) -> Result<(), BlobError>;
    fn presign_get(
        &self,
        key: &BlobKey,
        saved: &Saved,
        expires_at: Timestamp,
        now: Timestamp,
    ) -> Result<String, BlobError>;
    fn presign_part(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        number: u32,
        expires_at: Timestamp,
        now: Timestamp,
    ) -> Result<String, BlobError>;
}

pub fn ordered(completed: &[CompletedPart]) -> Result<Vec<&CompletedPart>, BlobError> {
    let mut parts: Vec<&CompletedPart> = completed.iter().collect();
    parts.sort_by_key(|part| part.number);
    let contiguous = parts
        .iter()
        .zip(1_u32..)
        .all(|(part, expected)| part.number == expected);
    if parts.is_empty() || !contiguous {
        return Err(BlobError::PartsIncomplete);
    }
    Ok(parts)
}

pub fn lifetime(expires_at: Timestamp, now: Timestamp) -> Result<std::time::Duration, BlobError> {
    let span = expires_at.duration_since(now);
    std::time::Duration::try_from(span)
        .ok()
        .filter(|duration| duration.as_secs() > 0)
        .ok_or(BlobError::Expiry)
}

#[cfg(test)]
mod tests;
