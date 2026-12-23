use async_trait::async_trait;
use jiff::Timestamp;
use jiff::civil::Date;

use crate::address::EmailAddress;
use crate::backend::BackendError;
use crate::bounded::Bounded;
use crate::checked::checked_string;
use crate::id::{AccountId, ContactId, GroupId};
use crate::page::{Cursor, Limit, Page};
use crate::search::{SearchQuery, SearchText, search_rules};

pub const MAX_LOOKUP_EMAILS: usize = 100;
pub const MAX_ETAG_BYTES: usize = 256;
pub const MAX_GROUP_NAME_CHARS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("an etag is 1 to {MAX_ETAG_BYTES} visible ASCII characters")]
pub struct ETagError;

fn check_etag(value: String) -> Result<String, ETagError> {
    if value.is_empty()
        || value.len() > MAX_ETAG_BYTES
        || !value.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(ETagError);
    }
    Ok(value)
}

checked_string!(ETag, ETagError, check_etag);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GroupNameError {
    #[error("a group name cannot be blank")]
    Blank,
    #[error("a group name is at most {MAX_GROUP_NAME_CHARS} characters")]
    TooLong,
    #[error("a group name is one line with no control characters")]
    Control,
}

fn normalize_group_name(value: String) -> Result<String, GroupNameError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(GroupNameError::Blank);
    }
    if trimmed.chars().any(char::is_control) {
        return Err(GroupNameError::Control);
    }
    if trimmed.chars().count() > MAX_GROUP_NAME_CHARS {
        return Err(GroupNameError::TooLong);
    }
    if trimmed.len() == value.len() {
        return Ok(value);
    }
    Ok(trimmed.to_owned())
}

checked_string!(GroupName, GroupNameError, normalize_group_name);

pub type LookupEmails = Bounded<EmailAddress, 1, MAX_LOOKUP_EMAILS>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    pub display: String,
    pub given: Option<String>,
    pub middle: Option<String>,
    pub family: Option<String>,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabeledEmail {
    pub label: Option<String>,
    pub address: EmailAddress,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabeledValue {
    pub label: Option<String>,
    pub value: String,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostalAddress {
    pub label: Option<String>,
    pub street: Option<String>,
    pub locality: Option<String>,
    pub region: Option<String>,
    pub postal_code: Option<String>,
    pub country: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactCard {
    pub name: Name,
    pub nickname: Option<String>,
    pub organization: Option<String>,
    pub department: Option<String>,
    pub title: Option<String>,
    pub emails: Vec<LabeledEmail>,
    pub phones: Vec<LabeledValue>,
    pub addresses: Vec<PostalAddress>,
    pub urls: Vec<LabeledValue>,
    pub birthday: Option<Date>,
    pub notes: Option<String>,
    pub groups: Vec<GroupId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub id: ContactId,
    pub etag: ETag,
    pub card: ContactCard,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: GroupId,
    pub name: GroupName,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContactTerm {
    Name(SearchText),
    Email(SearchText),
    Phone(SearchText),
    Organization(SearchText),
    Group(GroupId),
}

search_rules! {
    ContactTerm;
    defaults: Name, Email, Phone, Organization;
    "name" => text Name,
    "email" => text Email,
    "phone" => text Phone,
    "organization" => text Organization,
    "group" => checked Group,
}

#[derive(Debug, thiserror::Error)]
pub enum ContactsError {
    #[error("no contact has that id")]
    NotFound,
    #[error("no group has that id")]
    GroupNotFound,
    #[error("a group with that name exists")]
    GroupNameTaken,
    #[error("the contact changed since that etag was read")]
    EtagMismatch,
    #[error(transparent)]
    Backend(#[from] BackendError),
}

#[async_trait]
pub trait Contacts: Send + Sync {
    async fn list(
        &self,
        account: &AccountId,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Contact>, ContactsError>;
    async fn get(&self, account: &AccountId, id: &ContactId) -> Result<Contact, ContactsError>;
    async fn create(
        &self,
        account: &AccountId,
        card: ContactCard,
    ) -> Result<Contact, ContactsError>;
    async fn replace(
        &self,
        account: &AccountId,
        id: &ContactId,
        card: ContactCard,
        if_match: &ETag,
    ) -> Result<Contact, ContactsError>;
    async fn delete(
        &self,
        account: &AccountId,
        id: &ContactId,
        if_match: &ETag,
    ) -> Result<(), ContactsError>;
    async fn lookup(
        &self,
        account: &AccountId,
        emails: &LookupEmails,
    ) -> Result<Vec<Contact>, ContactsError>;
    async fn groups(&self, account: &AccountId) -> Result<Vec<Group>, ContactsError>;
    async fn create_group(
        &self,
        account: &AccountId,
        name: GroupName,
    ) -> Result<Group, ContactsError>;
    async fn rename_group(
        &self,
        account: &AccountId,
        id: &GroupId,
        name: GroupName,
    ) -> Result<Group, ContactsError>;
    async fn delete_group(
        &self,
        account: &AccountId,
        id: &GroupId,
    ) -> Result<Vec<ContactId>, ContactsError>;
    async fn search(
        &self,
        account: &AccountId,
        query: SearchQuery<ContactTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Contact>, ContactsError>;
    async fn purge(&self, account: &AccountId) -> Result<(), ContactsError>;
}

#[cfg(test)]
mod tests;
