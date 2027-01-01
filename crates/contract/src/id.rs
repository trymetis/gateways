use crate::checked::checked_string;

pub const MAX_ID_BYTES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("an id cannot be empty")]
    Empty,
    #[error("an id is at most {MAX_ID_BYTES} bytes")]
    TooLong,
    #[error("an id cannot contain control characters")]
    Control,
}

fn check(value: String) -> Result<String, IdError> {
    if value.is_empty() {
        return Err(IdError::Empty);
    }
    if value.len() > MAX_ID_BYTES {
        return Err(IdError::TooLong);
    }
    if value.chars().any(char::is_control) {
        return Err(IdError::Control);
    }
    Ok(value)
}

checked_string!(AccountId, IdError, check);
checked_string!(AccountTokenId, IdError, check);
checked_string!(MessageId, IdError, check);
checked_string!(ThreadId, IdError, check);
checked_string!(AttachmentId, IdError, check);
checked_string!(EntryId, IdError, check);
checked_string!(UploadId, IdError, check);
checked_string!(EventId, IdError, check);
checked_string!(ContactId, IdError, check);
checked_string!(GroupId, IdError, check);
checked_string!(ClientId, IdError, check);
checked_string!(GrantId, IdError, check);
checked_string!(SubscriptionId, IdError, check);

#[cfg(test)]
mod tests;
