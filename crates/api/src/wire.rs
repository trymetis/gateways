use metis_gateway_contract::change::{Change, ChangeKind, ItemChange, LocatedKind};
use metis_gateway_contract::mail::Folder;
use metis_gateway_contract::meta::Resource;
use metis_gateway_contract::page::{Cursor, Limit};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::error::ApiError;
use crate::extract::checked;

macro_rules! list {
    ($name:ident, $item:ty) => {
        #[derive(Debug, serde::Serialize, utoipa::ToSchema)]
        pub struct $name {
            pub items: Vec<$item>,
            pub next: Option<String>,
        }
    };
}

pub(crate) use list;

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageParams {
    pub cursor: Option<String>,
    pub limit: Option<u16>,
}

pub fn page_of(
    cursor: Option<String>,
    limit: Option<u16>,
) -> Result<(Option<Cursor>, Limit), ApiError> {
    let cursor = cursor.map(|cursor| checked("cursor", cursor)).transpose()?;
    let limit = limit
        .map(|limit| Limit::try_from(limit).map_err(|error| ApiError::invalid("limit", error)))
        .transpose()?
        .unwrap_or_default();
    Ok((cursor, limit))
}

impl PageParams {
    pub fn read(self) -> Result<(Option<Cursor>, Limit), ApiError> {
        page_of(self.cursor, self.limit)
    }
}

pub fn next(cursor: Option<Cursor>) -> Option<String> {
    cursor.map(String::from)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ResourceName {
    Mail,
    Drive,
    Calendar,
    Contacts,
}

impl From<Resource> for ResourceName {
    fn from(resource: Resource) -> Self {
        match resource {
            Resource::Mail => Self::Mail,
            Resource::Drive => Self::Drive,
            Resource::Calendar => Self::Calendar,
            Resource::Contacts => Self::Contacts,
        }
    }
}

impl From<ResourceName> for Resource {
    fn from(name: ResourceName) -> Self {
        match name {
            ResourceName::Mail => Self::Mail,
            ResourceName::Drive => Self::Drive,
            ResourceName::Calendar => Self::Calendar,
            ResourceName::Contacts => Self::Contacts,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FolderName {
    Inbox,
    Sent,
    Drafts,
    Archive,
    Spam,
    Trash,
}

impl From<Folder> for FolderName {
    fn from(folder: Folder) -> Self {
        match folder {
            Folder::Inbox => Self::Inbox,
            Folder::Sent => Self::Sent,
            Folder::Drafts => Self::Drafts,
            Folder::Archive => Self::Archive,
            Folder::Spam => Self::Spam,
            Folder::Trash => Self::Trash,
        }
    }
}

impl From<FolderName> for Folder {
    fn from(name: FolderName) -> Self {
        match name {
            FolderName::Inbox => Self::Inbox,
            FolderName::Sent => Self::Sent,
            FolderName::Drafts => Self::Drafts,
            FolderName::Archive => Self::Archive,
            FolderName::Spam => Self::Spam,
            FolderName::Trash => Self::Trash,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKindName {
    Created,
    Updated,
    Deleted,
}

impl From<ChangeKind> for ChangeKindName {
    fn from(kind: ChangeKind) -> Self {
        match kind {
            ChangeKind::Created => Self::Created,
            ChangeKind::Updated => Self::Updated,
            ChangeKind::Deleted => Self::Deleted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MessageChangeItem {
    pub id: String,
    pub kind: ChangeKindName,
    #[schema(value_type = String, format = DateTime)]
    pub at: jiff::Timestamp,
    pub folder: FolderName,
    pub previous_folder: FolderName,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EntryChangeItem {
    pub id: String,
    pub kind: ChangeKindName,
    #[schema(value_type = String, format = DateTime)]
    pub at: jiff::Timestamp,
    pub parent: Option<String>,
    pub previous_parent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventChangeItem {
    pub id: String,
    pub kind: ChangeKindName,
    #[schema(value_type = String, format = DateTime)]
    pub at: jiff::Timestamp,
    pub group: String,
    pub previous_group: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ItemChangeItem {
    pub id: String,
    pub kind: ChangeKindName,
    #[schema(value_type = String, format = DateTime)]
    pub at: jiff::Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(untagged)]
pub enum ChangeItem {
    Message(MessageChangeItem),
    Entry(EntryChangeItem),
    Event(EventChangeItem),
    Item(ItemChangeItem),
}

impl ChangeItem {
    #[must_use]
    pub const fn at(&self) -> jiff::Timestamp {
        match self {
            Self::Message(item) => item.at,
            Self::Entry(item) => item.at,
            Self::Event(item) => item.at,
            Self::Item(item) => item.at,
        }
    }
}

fn located<L: Clone>(kind: &LocatedKind<L>) -> (ChangeKindName, L, L) {
    match kind {
        LocatedKind::Created(location) => {
            (ChangeKindName::Created, location.clone(), location.clone())
        }
        LocatedKind::Updated { location, previous } => {
            (ChangeKindName::Updated, location.clone(), previous.clone())
        }
        LocatedKind::Deleted(location) => {
            (ChangeKindName::Deleted, location.clone(), location.clone())
        }
    }
}

fn plain<I: ToString>(change: &ItemChange<I>) -> ChangeItem {
    ChangeItem::Item(ItemChangeItem {
        id: change.id.to_string(),
        kind: change.kind.into(),
        at: change.at,
    })
}

impl From<&Change> for ChangeItem {
    fn from(change: &Change) -> Self {
        match change {
            Change::Mail(change) => {
                let (kind, folder, previous) = located(&change.kind);
                Self::Message(MessageChangeItem {
                    id: change.id.to_string(),
                    kind,
                    at: change.at,
                    folder: folder.into(),
                    previous_folder: previous.into(),
                })
            }
            Change::Drive(change) => {
                let (kind, parent, previous) = located(&change.kind);
                Self::Entry(EntryChangeItem {
                    id: change.id.to_string(),
                    kind,
                    at: change.at,
                    parent: parent.map(String::from),
                    previous_parent: previous.map(String::from),
                })
            }
            Change::Calendar(change) => {
                let (kind, group, previous) = located(&change.kind);
                Self::Event(EventChangeItem {
                    id: change.id.to_string(),
                    kind,
                    at: change.at,
                    group: group.into(),
                    previous_group: previous.into(),
                })
            }
            Change::Contacts(change) => plain(change),
        }
    }
}

#[cfg(test)]
mod tests;
