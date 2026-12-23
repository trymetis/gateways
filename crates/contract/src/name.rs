use crate::checked::checked_string;

pub const MAX_SHORT_NAME_CHARS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShortNameError {
    #[error("a name cannot be blank")]
    Blank,
    #[error("a name is at most {MAX_SHORT_NAME_CHARS} characters")]
    TooLong,
    #[error("a name is one line with no control characters")]
    Control,
}

fn normalize(value: String) -> Result<String, ShortNameError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ShortNameError::Blank);
    }
    if trimmed.chars().any(char::is_control) {
        return Err(ShortNameError::Control);
    }
    if trimmed.chars().count() > MAX_SHORT_NAME_CHARS {
        return Err(ShortNameError::TooLong);
    }
    if trimmed.len() == value.len() {
        return Ok(value);
    }
    Ok(trimmed.to_owned())
}

checked_string!(ShortName, ShortNameError, normalize);

#[cfg(test)]
mod tests;
