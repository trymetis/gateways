use async_trait::async_trait;
use jiff::Timestamp;
use strum::{EnumString, IntoStaticStr};

use crate::backend::BackendError;
use crate::id::{AccountId, ContactId, EntryId, EventId, MessageId};
use crate::mail::Folder;
use crate::meta::Resource;
use crate::page::{Cursor, Limit, Page};

pub const MIN_KEPT_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, IntoStaticStr, EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum ChangeKind {
    Created,
    Updated,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LocatedKind<L> {
    Created(L),
    Updated { location: L, previous: L },
    Deleted(L),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemChange<I, K = ChangeKind> {
    pub id: I,
    pub kind: K,
    pub at: Timestamp,
}

pub type MessageChange = ItemChange<MessageId, LocatedKind<Folder>>;
pub type EntryChange = ItemChange<EntryId, LocatedKind<Option<EntryId>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Mail(MessageChange),
    Drive(EntryChange),
    Calendar(ItemChange<EventId>),
    Contacts(ItemChange<ContactId>),
}

impl Change {
    #[must_use]
    pub const fn resource(&self) -> Resource {
        match self {
            Self::Mail(_) => Resource::Mail,
            Self::Drive(_) => Resource::Drive,
            Self::Calendar(_) => Resource::Calendar,
            Self::Contacts(_) => Resource::Contacts,
        }
    }

    #[must_use]
    pub const fn at(&self) -> Timestamp {
        match self {
            Self::Mail(change) => change.at,
            Self::Drive(change) => change.at,
            Self::Calendar(change) => change.at,
            Self::Contacts(change) => change.at,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ChangeLogError {
    #[error(transparent)]
    Backend(#[from] BackendError),
}

#[async_trait]
pub trait ChangeLog: Send + Sync {
    async fn record(&self, account: &AccountId, change: Change) -> Result<(), ChangeLogError>;
    async fn since(
        &self,
        account: &AccountId,
        resource: Resource,
        since: Timestamp,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Change>, ChangeLogError>;
    async fn oldest(
        &self,
        account: &AccountId,
        resource: Resource,
    ) -> Result<Option<Timestamp>, ChangeLogError>;
    async fn latest_message(
        &self,
        account: &AccountId,
        id: &MessageId,
    ) -> Result<Option<MessageChange>, ChangeLogError>;
    async fn purge(&self, account: &AccountId) -> Result<(), ChangeLogError>;
}
