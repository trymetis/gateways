use jiff::Timestamp;
use metis_gateway_contract::change::{
    Change, ChangeKind, ChangeLogError, ItemChange, LocatedKind, MessageChange,
};
use metis_gateway_contract::id::{AccountId, EntryId, MessageId};
use metis_gateway_contract::mail::Folder;
use metis_gateway_contract::meta::Resource;
use metis_gateway_contract::page::{Cursor, Limit, Page};

use crate::cursor::{self, Start};
use crate::database::{DatabaseError, Row, Value};
use crate::encode::{folder_name, folder_of, resource_of};
use crate::sql::{Sql, first};

#[derive(Debug, Clone, Copy)]
pub struct SqlChangeLog<'a> {
    pub(crate) sql: &'a Sql,
}

const fn kind_name(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Created => "created",
        ChangeKind::Updated => "updated",
        ChangeKind::Deleted => "deleted",
    }
}

fn kind_of(name: &str) -> Result<ChangeKind, DatabaseError> {
    Ok(match name {
        "created" => ChangeKind::Created,
        "updated" => ChangeKind::Updated,
        "deleted" => ChangeKind::Deleted,
        _ => return Err(DatabaseError::Stored("a change kind")),
    })
}

fn located<L>(
    kind: &LocatedKind<L>,
    name: impl Fn(&L) -> String,
) -> (&'static str, String, Option<String>) {
    match kind {
        LocatedKind::Created(location) => ("created", name(location), None),
        LocatedKind::Updated { location, previous } => {
            ("updated", name(location), Some(name(previous)))
        }
        LocatedKind::Deleted(location) => ("deleted", name(location), None),
    }
}

fn locate<L>(
    kind: &str,
    location: Option<String>,
    previous: Option<String>,
    read: impl Fn(String) -> Result<L, DatabaseError>,
) -> Result<LocatedKind<L>, DatabaseError> {
    let missing = || DatabaseError::Stored("a change location");
    let location = read(location.ok_or_else(missing)?)?;
    Ok(match kind_of(kind)? {
        ChangeKind::Created => LocatedKind::Created(location),
        ChangeKind::Updated => LocatedKind::Updated {
            location,
            previous: read(previous.ok_or_else(missing)?)?,
        },
        ChangeKind::Deleted => LocatedKind::Deleted(location),
    })
}

fn parent_of(name: String) -> Result<Option<EntryId>, DatabaseError> {
    if name.is_empty() {
        return Ok(None);
    }
    EntryId::try_from(name)
        .map(Some)
        .map_err(|_| DatabaseError::Stored("an entry id"))
}

fn id<T: TryFrom<String>>(value: String) -> Result<T, DatabaseError> {
    T::try_from(value).map_err(|_| DatabaseError::Stored("an item id"))
}

fn change(row: &Row) -> Result<Change, DatabaseError> {
    let item = row.text(2)?;
    let kind = row.text(3)?;
    let location = row.optional_text(4)?;
    let previous = row.optional_text(5)?;
    let at = row.timestamp(6)?;
    Ok(match resource_of(&row.text(1)?)? {
        Resource::Mail => Change::Mail(ItemChange {
            id: id(item)?,
            kind: locate(&kind, location, previous, |name| folder_of(&name))?,
            at,
        }),
        Resource::Drive => Change::Drive(ItemChange {
            id: id(item)?,
            kind: locate(&kind, location, previous, parent_of)?,
            at,
        }),
        Resource::Calendar => Change::Calendar(ItemChange {
            id: id(item)?,
            kind: kind_of(&kind)?,
            at,
        }),
        Resource::Contacts => Change::Contacts(ItemChange {
            id: id(item)?,
            kind: kind_of(&kind)?,
            at,
        }),
    })
}

impl SqlChangeLog<'_> {
    pub async fn record(&self, account: &AccountId, change: Change) -> Result<(), ChangeLogError> {
        let (item, kind, location, previous) = match &change {
            Change::Mail(change) => {
                let (kind, location, previous) = located(&change.kind, |folder: &Folder| {
                    folder_name(*folder).to_owned()
                });
                (
                    change.id.as_str().to_owned(),
                    kind,
                    Some(location),
                    previous,
                )
            }
            Change::Drive(change) => {
                let (kind, location, previous) =
                    located(&change.kind, |parent: &Option<EntryId>| {
                        parent
                            .as_ref()
                            .map_or_else(String::new, |id| id.as_str().to_owned())
                    });
                (
                    change.id.as_str().to_owned(),
                    kind,
                    Some(location),
                    previous,
                )
            }
            Change::Calendar(change) => (
                change.id.as_str().to_owned(),
                kind_name(change.kind),
                None,
                None,
            ),
            Change::Contacts(change) => (
                change.id.as_str().to_owned(),
                kind_name(change.kind),
                None,
                None,
            ),
        };
        self.sql
            .execute(
                self.sql.statements().changes.record,
                vec![
                    Value::from(account.as_str()),
                    Value::from(change.resource().as_str()),
                    Value::from(item),
                    Value::from(kind),
                    Value::from(location),
                    Value::from(previous),
                    Value::from(change.at()),
                ],
            )
            .await?;
        Ok(())
    }

    pub async fn since(
        &self,
        account: &AccountId,
        resource: Resource,
        since: Timestamp,
        after: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Change>, ChangeLogError> {
        let last = match cursor::start(after.as_ref(), 1) {
            Start::First => 0,
            Start::After(parts) => match parts.first().and_then(|part| cursor::integer(part)) {
                Some(seq) => seq,
                None => return Ok(cursor::empty()),
            },
            Start::Unreadable => return Ok(cursor::empty()),
        };
        let rows = self
            .sql
            .query(
                self.sql.statements().changes.since,
                vec![
                    Value::from(account.as_str()),
                    Value::from(resource.as_str()),
                    Value::from(since),
                    Value::from(last),
                    Value::from(i64::from(limit.get()) + 1),
                ],
            )
            .await?;
        Ok(cursor::page(
            &rows,
            usize::from(limit.get()),
            change,
            |row| Ok(vec![row.integer(0)?.to_string()]),
        )?)
    }

    pub async fn oldest(
        &self,
        account: &AccountId,
        resource: Resource,
    ) -> Result<Option<Timestamp>, ChangeLogError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().changes.oldest,
                vec![
                    Value::from(account.as_str()),
                    Value::from(resource.as_str()),
                ],
            )
            .await?;
        Ok(first(rows)
            .map(|row| row.optional_timestamp(0))
            .transpose()?
            .flatten())
    }

    pub async fn latest_message(
        &self,
        account: &AccountId,
        message: &MessageId,
    ) -> Result<Option<MessageChange>, ChangeLogError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().changes.latest_item,
                vec![
                    Value::from(account.as_str()),
                    Value::from(Resource::Mail.as_str()),
                    Value::from(message.as_str()),
                ],
            )
            .await?;
        let Some(row) = first(rows) else {
            return Ok(None);
        };
        match change(&row)? {
            Change::Mail(change) => Ok(Some(change)),
            _ => Ok(None),
        }
    }

    pub async fn purge(&self, account: &AccountId) -> Result<(), ChangeLogError> {
        self.sql
            .execute(
                self.sql.statements().changes.purge,
                vec![Value::from(account.as_str())],
            )
            .await?;
        Ok(())
    }
}
