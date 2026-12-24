use metis_gateway_contract::address::Mailbox;
use metis_gateway_contract::backend::BackendError;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::database::DatabaseError;

pub fn json<T: Serialize + ?Sized>(value: &T) -> Result<String, DatabaseError> {
    serde_json::to_string(value).map_err(|error| BackendError::new(error).into())
}

pub fn from_json<T: DeserializeOwned>(text: &str, what: &'static str) -> Result<T, DatabaseError> {
    serde_json::from_str(text).map_err(|_| DatabaseError::Stored(what))
}

pub fn mailbox_text(mailbox: &Mailbox) -> String {
    mailbox.name.as_ref().map_or_else(
        || mailbox.address.as_str().to_owned(),
        |name| format!("{} {}", name.as_str(), mailbox.address.as_str()),
    )
}

pub fn mailboxes_text(mailboxes: &[Mailbox]) -> String {
    mailboxes
        .iter()
        .map(mailbox_text)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn name<T: Into<&'static str>>(value: T) -> &'static str {
    value.into()
}

pub fn parsed<T: std::str::FromStr>(text: &str, what: &'static str) -> Result<T, DatabaseError> {
    text.parse().map_err(|_| DatabaseError::Stored(what))
}
