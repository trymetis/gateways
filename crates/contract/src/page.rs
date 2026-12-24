use crate::checked::checked_string;
use serde::Deserialize;

pub const DEFAULT_LIMIT: u16 = 50;
pub const MAX_LIMIT: u16 = 100;
pub const MAX_CURSOR_BYTES: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PageError {
    #[error("a cursor cannot be empty")]
    CursorEmpty,
    #[error("a cursor is at most {MAX_CURSOR_BYTES} bytes")]
    CursorTooLong,
    #[error("a cursor holds only visible ASCII characters")]
    CursorCharacter,
    #[error("a limit is at least 1")]
    LimitZero,
    #[error("a limit is at most {MAX_LIMIT}")]
    LimitTooLarge,
}

fn check_cursor(value: String) -> Result<String, PageError> {
    if value.is_empty() {
        return Err(PageError::CursorEmpty);
    }
    if value.len() > MAX_CURSOR_BYTES {
        return Err(PageError::CursorTooLong);
    }
    if !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(PageError::CursorCharacter);
    }
    Ok(value)
}

checked_string!(Cursor, PageError, check_cursor);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "u16")]
pub struct Limit(u16);

impl Limit {
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl Default for Limit {
    fn default() -> Self {
        Self(DEFAULT_LIMIT)
    }
}

impl TryFrom<u16> for Limit {
    type Error = PageError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        match value {
            0 => Err(PageError::LimitZero),
            v if v > MAX_LIMIT => Err(PageError::LimitTooLarge),
            v => Ok(Self(v)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<Cursor>,
}

#[cfg(test)]
mod tests;
