use metis_gateway_macros::DebugCustom;
use std::fmt;
use std::str::FromStr;

use async_trait::async_trait;
use base32::Alphabet;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::backend::BackendError;
use crate::checked::checked_string;
use crate::id::AccountId;

pub const MAX_ACCOUNT_NAME_BYTES: usize = 64;
pub const MAX_DISPLAY_NAME_CHARS: usize = 100;
pub const MIN_PASSWORD_CHARS: usize = 15;
pub const MAX_PASSWORD_CHARS: usize = 256;
pub const AVATAR_PIXELS: u32 = 128;
pub const MAX_AVATAR_BYTES: usize = 32 * 1024;
pub const RECOVERY_CODE_COUNT: usize = 10;
pub const RECOVERY_CODE_BYTES: usize = 8;
pub const RECOVERY_CODE_SYMBOLS: usize = 13;
pub const LINK_TOKEN_PREFIX: &str = "link_";
pub const LINK_TOKEN_BYTES: usize = 32;
pub const CREDENTIAL_STAMP_BYTES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccountNameError {
    #[error("an account name cannot be empty")]
    Empty,
    #[error("an account name is at most {MAX_ACCOUNT_NAME_BYTES} bytes")]
    TooLong,
    #[error("an account name holds only letters, digits, dots, hyphens and underscores")]
    Character,
    #[error("an account name starts and ends with a letter or digit")]
    Edge,
    #[error("an account name cannot hold two dots in a row")]
    Dots,
}

fn normalize_account_name(mut value: String) -> Result<String, AccountNameError> {
    if value.is_empty() {
        return Err(AccountNameError::Empty);
    }
    if value.len() > MAX_ACCOUNT_NAME_BYTES {
        return Err(AccountNameError::TooLong);
    }
    let mut upper = false;
    let mut previous = 0_u8;
    for byte in value.bytes() {
        match byte {
            b'.' if previous == b'.' => return Err(AccountNameError::Dots),
            b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.' => {}
            b'A'..=b'Z' => upper = true,
            _ => return Err(AccountNameError::Character),
        }
        previous = byte;
    }
    let edge = |byte: Option<u8>| byte.is_some_and(|b| b.is_ascii_alphanumeric());
    if !edge(value.bytes().next()) || !edge(value.bytes().next_back()) {
        return Err(AccountNameError::Edge);
    }
    if upper {
        value.make_ascii_lowercase();
    }
    Ok(value)
}

checked_string!(AccountName, AccountNameError, normalize_account_name);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DisplayNameError {
    #[error("a display name cannot be blank")]
    Blank,
    #[error("a display name is at most {MAX_DISPLAY_NAME_CHARS} characters")]
    TooLong,
    #[error("a display name is one line with no control characters")]
    Control,
}

fn normalize_display_name(value: String) -> Result<String, DisplayNameError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(DisplayNameError::Blank);
    }
    let mut chars = 0_usize;
    for c in trimmed.chars() {
        if c.is_control() {
            return Err(DisplayNameError::Control);
        }
        chars += 1;
    }
    if chars > MAX_DISPLAY_NAME_CHARS {
        return Err(DisplayNameError::TooLong);
    }
    if trimmed.len() == value.len() {
        return Ok(value);
    }
    Ok(trimmed.to_owned())
}

checked_string!(DisplayName, DisplayNameError, normalize_display_name);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PasswordError {
    #[error("a password is at least {MIN_PASSWORD_CHARS} characters")]
    TooShort,
    #[error("a password is at most {MAX_PASSWORD_CHARS} characters")]
    TooLong,
}

#[derive(Clone, PartialEq, Eq, DebugCustom, Deserialize)]
#[serde(try_from = "String")]
pub struct Password(#[debug(redact)] String);

impl Password {
    #[must_use]
    pub const fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl TryFrom<String> for Password {
    type Error = PasswordError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let chars = value.chars().count();
        if chars < MIN_PASSWORD_CHARS {
            return Err(PasswordError::TooShort);
        }
        if chars > MAX_PASSWORD_CHARS {
            return Err(PasswordError::TooLong);
        }
        Ok(Self(value))
    }
}

impl FromStr for Password {
    type Err = PasswordError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AvatarError {
    #[error("an avatar is at most {MAX_AVATAR_BYTES} bytes")]
    TooLarge,
    #[error("an avatar is a WebP image")]
    NotWebp,
    #[error("the image's size cannot be read from it")]
    Unreadable,
    #[error("an avatar is {AVATAR_PIXELS} by {AVATAR_PIXELS} pixels, not {width} by {height}")]
    WrongSize { width: u32, height: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Avatar(Bytes);

impl Avatar {
    #[must_use]
    pub const fn bytes(&self) -> &Bytes {
        &self.0
    }
}

fn webp_size(bytes: &[u8]) -> Result<(u32, u32), AvatarError> {
    if !matches!(imagesize::image_type(bytes), Ok(imagesize::ImageType::Webp)) {
        return Err(AvatarError::NotWebp);
    }
    let size = imagesize::blob_size(bytes).map_err(|_| AvatarError::Unreadable)?;
    let pixels = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
    Ok((pixels(size.width), pixels(size.height)))
}

impl TryFrom<Bytes> for Avatar {
    type Error = AvatarError;

    fn try_from(bytes: Bytes) -> Result<Self, Self::Error> {
        if bytes.len() > MAX_AVATAR_BYTES {
            return Err(AvatarError::TooLarge);
        }
        let (width, height) = webp_size(&bytes)?;
        if width != AVATAR_PIXELS || height != AVATAR_PIXELS {
            return Err(AvatarError::WrongSize { width, height });
        }
        Ok(Self(bytes))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecoveryCodeError {
    #[error("a recovery code is {RECOVERY_CODE_SYMBOLS} letters and digits")]
    Length,
    #[error("a recovery code holds a character it cannot contain")]
    Character,
}

const SPARE_BIT_INTO_NINTH_BYTE: &str = "00";

#[derive(Clone, PartialEq, Eq, Hash, DebugCustom)]
pub struct RecoveryCode(#[debug(redact)] [u8; RECOVERY_CODE_BYTES]);

impl RecoveryCode {
    #[must_use]
    pub const fn from_random(bytes: [u8; RECOVERY_CODE_BYTES]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn bytes(&self) -> &[u8; RECOVERY_CODE_BYTES] {
        &self.0
    }
}

impl FromStr for RecoveryCode {
    type Err = RecoveryCodeError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.chars().count() != RECOVERY_CODE_SYMBOLS {
            return Err(RecoveryCodeError::Length);
        }
        let symbols = format!("{value}{SPARE_BIT_INTO_NINTH_BYTE}");
        let decoded =
            base32::decode(Alphabet::Crockford, &symbols).ok_or(RecoveryCodeError::Character)?;
        match decoded.split_last() {
            Some((0, code)) => code
                .try_into()
                .map(Self)
                .map_err(|_| RecoveryCodeError::Length),
            _ => Err(RecoveryCodeError::Character),
        }
    }
}

impl fmt::Display for RecoveryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&base32::encode(Alphabet::Crockford, &self.0))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryCodes(Vec<RecoveryCode>);

impl RecoveryCodes {
    #[must_use]
    pub fn new(codes: [RecoveryCode; RECOVERY_CODE_COUNT]) -> Self {
        Self(codes.into())
    }

    #[must_use]
    pub fn codes(&self) -> &[RecoveryCode] {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkTokenError {
    #[error("a link token starts with {LINK_TOKEN_PREFIX}")]
    Prefix,
    #[error("a link token is not valid base64url")]
    Encoding,
    #[error("a link token carries {LINK_TOKEN_BYTES} bytes")]
    Length,
}

#[derive(Clone, PartialEq, Eq, Hash, DebugCustom)]
pub struct LinkToken(#[debug(redact)] [u8; LINK_TOKEN_BYTES]);

impl LinkToken {
    #[must_use]
    pub const fn from_random(bytes: [u8; LINK_TOKEN_BYTES]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn bytes(&self) -> &[u8; LINK_TOKEN_BYTES] {
        &self.0
    }
}

impl FromStr for LinkToken {
    type Err = LinkTokenError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let encoded = value
            .strip_prefix(LINK_TOKEN_PREFIX)
            .ok_or(LinkTokenError::Prefix)?;
        let decoded = URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| LinkTokenError::Encoding)?;
        let bytes =
            <[u8; LINK_TOKEN_BYTES]>::try_from(decoded).map_err(|_| LinkTokenError::Length)?;
        Ok(Self(bytes))
    }
}

impl fmt::Display for LinkToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{LINK_TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(self.0))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PasswordTokenError {
    #[error(transparent)]
    Link(#[from] LinkTokenError),
    #[error(transparent)]
    Recovery(#[from] RecoveryCodeError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordToken {
    Link(LinkToken),
    Recovery(RecoveryCode),
}

impl FromStr for PasswordToken {
    type Err = PasswordTokenError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        if value.starts_with(LINK_TOKEN_PREFIX) {
            Ok(Self::Link(value.parse()?))
        } else {
            Ok(Self::Recovery(value.parse()?))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedLink {
    pub token: LinkToken,
    pub expires_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct AccountIdentity {
    pub id: AccountId,
    pub name: AccountName,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub display_name: Option<DisplayName>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountCreated {
    pub identity: AccountIdentity,
    pub recovery_codes: Option<RecoveryCodes>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    #[serde(flatten)]
    pub identity: AccountIdentity,
    pub deleted: bool,
    pub created_at: Timestamp,
}

#[derive(Clone, PartialEq, Eq, DebugCustom)]
pub struct CredentialStamp(#[debug(redact)] [u8; CREDENTIAL_STAMP_BYTES]);

impl CredentialStamp {
    #[must_use]
    pub const fn new(bytes: [u8; CREDENTIAL_STAMP_BYTES]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn bytes(&self) -> &[u8; CREDENTIAL_STAMP_BYTES] {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountProfile {
    pub identity: AccountIdentity,
    pub avatar: Option<Avatar>,
    pub credential_stamp: CredentialStamp,
}

#[derive(Debug, thiserror::Error)]
pub enum AccountsError {
    #[error("no account has that name")]
    NotFound,
    #[error("an account with that name exists")]
    AlreadyExists,
    #[error("the account is deleted")]
    Deleted,
    #[error("the account is not deleted")]
    NotDeleted,
    #[error("the password is wrong")]
    WrongPassword,
    #[error("the link or recovery code is wrong, used or expired")]
    InvalidToken,
    #[error("too many failed attempts; try again after {until}")]
    Throttled { until: Timestamp },
    #[error(transparent)]
    Backend(#[from] BackendError),
}

#[async_trait]
pub trait Accounts: Send + Sync {
    async fn create(
        &self,
        name: AccountName,
        display_name: Option<DisplayName>,
        password: Option<Password>,
    ) -> Result<AccountCreated, AccountsError>;
    async fn list(&self) -> Result<Vec<AccountSummary>, AccountsError>;
    async fn find(&self, name: &AccountName) -> Result<Option<AccountId>, AccountsError>;
    async fn delete(&self, name: &AccountName) -> Result<AccountId, AccountsError>;
    async fn restore(&self, name: &AccountName) -> Result<AccountId, AccountsError>;
    async fn purge(&self, name: &AccountName) -> Result<AccountId, AccountsError>;
    async fn unlock(&self, account: &AccountId) -> Result<(), AccountsError>;
    async fn issue_link(&self, name: &AccountName) -> Result<IssuedLink, AccountsError>;
    async fn sign_in(
        &self,
        name: &AccountName,
        password: &Password,
    ) -> Result<AccountId, AccountsError>;
    async fn set_password(
        &self,
        name: &AccountName,
        token: &PasswordToken,
        password: Password,
    ) -> Result<RecoveryCodes, AccountsError>;
    async fn profile(&self, account: &AccountId) -> Result<AccountProfile, AccountsError>;
    async fn set_display_name(
        &self,
        account: &AccountId,
        display_name: Option<DisplayName>,
    ) -> Result<(), AccountsError>;
    async fn set_avatar(&self, account: &AccountId, avatar: Avatar) -> Result<(), AccountsError>;
    async fn clear_avatar(&self, account: &AccountId) -> Result<(), AccountsError>;
}

#[cfg(test)]
mod tests;
