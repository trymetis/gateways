use jiff::Timestamp;
use metis_gateway_contract::change::{Change, ChangeKind, LocatedKind};
use metis_gateway_contract::id::{ContactId, EntryId, EventId, MessageId};
use metis_gateway_contract::mail::Folder;
use metis_gateway_contract::page::{Cursor, Limit};
use metis_gateway_contract::slug::Slug;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

macro_rules! list {
    ($name:ident, $item:ty) => {
        #[derive(Debug, serde::Serialize, utoipa::ToSchema)]
        pub struct $name {
            pub items: Vec<$item>,
            #[schema(required)]
            pub next: Option<metis_gateway_contract::page::Cursor>,
        }
    };
}

pub(crate) use list;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageParams {
    pub cursor: Option<Cursor>,
    pub limit: Option<Limit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MessageChangeItem {
    pub id: MessageId,
    pub kind: ChangeKind,
    pub at: Timestamp,
    pub folder: Folder,
    pub previous_folder: Folder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EntryChangeItem {
    pub id: EntryId,
    pub kind: ChangeKind,
    pub at: Timestamp,
    #[schema(required)]
    pub parent: Option<EntryId>,
    #[schema(required)]
    pub previous_parent: Option<EntryId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventChangeItem {
    pub id: EventId,
    pub kind: ChangeKind,
    pub at: Timestamp,
    pub group: Slug,
    pub previous_group: Slug,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ItemChangeItem {
    pub id: ContactId,
    pub kind: ChangeKind,
    pub at: Timestamp,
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
    pub const fn at(&self) -> Timestamp {
        match self {
            Self::Message(item) => item.at,
            Self::Entry(item) => item.at,
            Self::Event(item) => item.at,
            Self::Item(item) => item.at,
        }
    }
}

fn located<L: Clone>(kind: LocatedKind<L>) -> (ChangeKind, L, L) {
    match kind {
        LocatedKind::Created(location) => (ChangeKind::Created, location.clone(), location),
        LocatedKind::Updated { location, previous } => (ChangeKind::Updated, location, previous),
        LocatedKind::Deleted(location) => (ChangeKind::Deleted, location.clone(), location),
    }
}

impl From<Change> for ChangeItem {
    fn from(change: Change) -> Self {
        match change {
            Change::Mail(change) => {
                let (kind, folder, previous_folder) = located(change.kind);
                Self::Message(MessageChangeItem {
                    id: change.id,
                    kind,
                    at: change.at,
                    folder,
                    previous_folder,
                })
            }
            Change::Drive(change) => {
                let (kind, parent, previous_parent) = located(change.kind);
                Self::Entry(EntryChangeItem {
                    id: change.id,
                    kind,
                    at: change.at,
                    parent,
                    previous_parent,
                })
            }
            Change::Calendar(change) => {
                let (kind, group, previous_group) = located(change.kind);
                Self::Event(EventChangeItem {
                    id: change.id,
                    kind,
                    at: change.at,
                    group,
                    previous_group,
                })
            }
            Change::Contacts(change) => Self::Item(ItemChangeItem {
                id: change.id,
                kind: change.kind,
                at: change.at,
            }),
        }
    }
}

#[cfg(test)]
mod tests;
