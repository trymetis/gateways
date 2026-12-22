use std::fmt;
use std::str::FromStr;

use email_address::Options;

use crate::checked::checked_string;

pub const MAX_HEADER_TEXT_BYTES: usize = 998;

const DOMAIN_PROBE_LOCAL_PART: &str = "domain";

fn options() -> Options {
    Options::default()
        .with_required_tld()
        .without_domain_literal()
        .without_display_text()
}

fn check(address: &str) -> Result<(), email_address::Error> {
    email_address::EmailAddress::parse_with_options(address, options()).map(drop)
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error(transparent)]
pub struct DomainError(#[from] email_address::Error);

fn normalize_domain(mut value: String) -> Result<String, DomainError> {
    check(&format!("{DOMAIN_PROBE_LOCAL_PART}@{value}"))?;
    value.make_ascii_lowercase();
    Ok(value)
}

checked_string!(Domain, DomainError, normalize_domain);

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error(transparent)]
pub struct EmailAddressError(#[from] email_address::Error);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EmailAddress {
    value: String,
    at: usize,
}

impl EmailAddress {
    #[must_use]
    pub fn unknown_sender() -> Self {
        let local = "unknown";
        Self {
            value: format!("{local}@sender.invalid"),
            at: local.len(),
        }
    }

    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.value.as_str()
    }

    #[must_use]
    pub fn folded(&self) -> String {
        self.value.to_ascii_lowercase()
    }

    #[must_use]
    pub fn is_same_mailbox(&self, other: &Self) -> bool {
        self.value.eq_ignore_ascii_case(&other.value)
    }

    #[must_use]
    pub fn local(&self) -> &str {
        self.value.get(..self.at).unwrap_or_default()
    }

    #[must_use]
    pub fn domain(&self) -> &str {
        self.value.get(self.at + 1..).unwrap_or_default()
    }
}

impl TryFrom<String> for EmailAddress {
    type Error = EmailAddressError;

    fn try_from(mut value: String) -> Result<Self, Self::Error> {
        check(&value)?;
        let at = value
            .rfind('@')
            .ok_or(email_address::Error::MissingSeparator)?;
        if let Some(domain) = value.get_mut(at + 1..) {
            domain.make_ascii_lowercase();
        }
        Ok(Self { value, at })
    }
}

impl FromStr for EmailAddress {
    type Err = EmailAddressError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value.to_owned())
    }
}

impl From<EmailAddress> for String {
    fn from(value: EmailAddress) -> Self {
        value.value
    }
}

impl fmt::Display for EmailAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HeaderTextError {
    #[error("header text is at most {MAX_HEADER_TEXT_BYTES} bytes")]
    TooLong,
    #[error("header text cannot contain control characters or line breaks")]
    Control,
}

fn check_header_text(value: String) -> Result<String, HeaderTextError> {
    if value.len() > MAX_HEADER_TEXT_BYTES {
        return Err(HeaderTextError::TooLong);
    }
    if value.chars().any(|c| c.is_control() && c != '\t') {
        return Err(HeaderTextError::Control);
    }
    Ok(value)
}

checked_string!(HeaderText, HeaderTextError, check_header_text);

impl HeaderText {
    #[must_use]
    pub fn cleaned(value: &str) -> Self {
        let mut kept = String::with_capacity(value.len().min(MAX_HEADER_TEXT_BYTES));
        for c in value.chars() {
            let c = if c.is_control() && c != '\t' { ' ' } else { c };
            if kept.len() + c.len_utf8() > MAX_HEADER_TEXT_BYTES {
                break;
            }
            kept.push(c);
        }
        Self(kept)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mailbox {
    pub address: EmailAddress,
    pub name: Option<HeaderText>,
}

#[cfg(test)]
mod tests;
