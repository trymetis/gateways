use std::collections::{BTreeSet, HashMap, HashSet};

use jiff::Timestamp;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::body::MediaType;
use metis_gateway_contract::drive::{
    CompletedPart, DriveError, DriveTerm, Entry, EntryKind, EntryName, EntryUpdate, RestoredEntry,
    UpdatedEntry,
};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, EntryId, UploadId};
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::search::SearchQuery;

use crate::cursor::{self, Start, name_key};
use crate::database::{DatabaseError, Row, Statement, Value};
use crate::encode::name;
use crate::search;
use crate::sql::{Sql, count, json_list, one, size};

const FILE: usize = 10;
const NAMES_PER_ROUND: u32 = 50;
const NAME_ATTEMPTS: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    pub entry: Entry,
    pub blob_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnfinishedUpload {
    pub blob_key: String,
    pub parts_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Freed {
    pub files: Vec<String>,
    pub uploads: Vec<UnfinishedUpload>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedEntry {
    pub entry: Entry,
    pub freed: Freed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Origin {
    folder: Option<EntryId>,
    path: Vec<EntryName>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredUpload {
    pub id: UploadId,
    pub parent: Option<EntryId>,
    pub name: EntryName,
    pub size: u64,
    pub media_type: MediaType,
    pub blob_key: String,
    pub part_size: u64,
    pub part_count: u32,
    pub parts_id: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFile {
    pub id: String,
    pub entry: EntryId,
    pub limit: Option<u64>,
    pub now: Timestamp,
}

fn complete(
    upload: &StoredUpload,
    parts: &[CompletedPart],
    recorded: &HashMap<u32, String>,
) -> bool {
    let mut numbers: Vec<u32> = parts.iter().map(|part| part.number).collect();
    numbers.sort_unstable();
    numbers.iter().copied().eq(1..=upload.part_count)
        && (recorded.is_empty()
            || parts
                .iter()
                .all(|part| recorded.get(&part.number) == Some(&part.etag)))
}

#[derive(Debug, Clone, Copy)]
pub struct SqlDrive<'a> {
    pub(crate) sql: &'a Sql,
}

fn parent_key(parent: Option<&EntryId>) -> String {
    parent.map_or_else(String::new, |id| id.as_str().to_owned())
}

pub fn parent_of(row: &Row, index: usize) -> Result<Option<EntryId>, DatabaseError> {
    if row.text(index)?.is_empty() {
        Ok(None)
    } else {
        row.parsed(index).map(Some)
    }
}

fn entry(row: &Row) -> Result<Entry, DatabaseError> {
    Ok(Entry {
        id: row.parsed(1)?,
        parent: parent_of(row, 2)?,
        name: row.parsed(3)?,
        kind: row.parsed(4)?,
        size: row.optional_integer(5)?.map(size).transpose()?,
        media_type: row.optional_parsed(6)?,
        created_at: row.timestamp(7)?,
        modified_at: row.timestamp(8)?,
        trashed_at: row.optional_timestamp(9)?,
    })
}

fn after(cursor: Option<&Cursor>) -> Option<(String, i64)> {
    match cursor::start(cursor, 2) {
        Start::First => Some((String::new(), -1)),
        Start::After(parts) => Some((parts.first()?.clone(), cursor::integer(parts.get(1)?)?)),
        Start::Unreadable => None,
    }
}

fn entry_params(
    account: &AccountId,
    entry: &Entry,
    file: Option<&str>,
) -> Result<Vec<Value>, DatabaseError> {
    Ok(vec![
        Value::from(account.as_str()),
        Value::from(entry.id.as_str()),
        Value::from(parent_key(entry.parent.as_ref())),
        Value::from(entry.name.as_str()),
        Value::from(name(entry.kind)),
        Value::from(file),
        Value::from(entry.size.map(count).transpose()?),
        Value::from(entry.media_type.as_ref().map(MediaType::as_str)),
        Value::from(entry.created_at),
        Value::from(entry.modified_at),
    ])
}

const fn new_folder(
    id: EntryId,
    parent: Option<EntryId>,
    name: EntryName,
    now: Timestamp,
) -> Entry {
    Entry {
        id,
        name,
        kind: EntryKind::Folder,
        parent,
        size: None,
        media_type: None,
        created_at: now,
        modified_at: now,
        trashed_at: None,
    }
}

fn unfinished(row: &Row) -> Result<UnfinishedUpload, DatabaseError> {
    Ok(UnfinishedUpload {
        blob_key: row.text(0)?,
        parts_id: row.text(1)?,
    })
}

fn written(error: DatabaseError) -> DriveError {
    match error {
        DatabaseError::Unique => DriveError::NameTaken,
        DatabaseError::Reference => DriveError::NotFound,
        error => error.into(),
    }
}

impl SqlDrive<'_> {
    pub async fn list(
        &self,
        account: &AccountId,
        parent: Option<&EntryId>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError> {
        let Some((name, seq)) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let rows = self
            .sql
            .query(
                self.sql.statements().drive.list,
                vec![
                    Value::from(account.as_str()),
                    Value::from(parent_key(parent)),
                    Value::from(name),
                    Value::from(seq),
                    Value::from(i64::from(limit.get()) + 1),
                ],
            )
            .await?;
        Ok(cursor::page(
            &rows,
            usize::from(limit.get()),
            entry,
            name_key,
        )?)
    }

    async fn row(&self, account: &AccountId, id: &EntryId) -> Result<Row, DriveError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().drive.get,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        rows.into_iter().next().ok_or(DriveError::NotFound)
    }

    pub async fn get(&self, account: &AccountId, id: &EntryId) -> Result<Entry, DriveError> {
        Ok(entry(&self.row(account, id).await?)?)
    }

    pub async fn used(&self, account: &AccountId) -> Result<u64, DriveError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().drive.quota,
                vec![Value::from(account.as_str())],
            )
            .await?;
        let used = rows.first().map_or(Ok(0), |row| row.integer(0))?;
        Ok(size(used)?)
    }

    pub async fn room(
        &self,
        account: &AccountId,
        size: u64,
        limit: Option<u64>,
    ) -> Result<(), DriveError> {
        let Some(limit) = limit else {
            return Ok(());
        };
        if self.used(account).await?.saturating_add(size) > limit {
            return Err(DriveError::QuotaExceeded);
        }
        Ok(())
    }

    pub async fn search(
        &self,
        account: &AccountId,
        query: &SearchQuery<DriveTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError> {
        let Some((name, seq)) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let plan = search::drive(
            query,
            account.as_str(),
            &name,
            seq,
            i64::from(limit.get()) + 1,
        )
        .map_err(BackendError::new)?;
        let statement = (self.sql.statements().search)(&plan);
        let rows = self.sql.query_statement(statement).await?;
        Ok(cursor::page(
            &rows,
            usize::from(limit.get()),
            entry,
            name_key,
        )?)
    }

    async fn folder(
        &self,
        account: &AccountId,
        parent: Option<&EntryId>,
    ) -> Result<(), DriveError> {
        let Some(parent) = parent else {
            return Ok(());
        };
        let found = self.get(account, parent).await?;
        if found.trashed_at.is_some() {
            Err(DriveError::Trashed)
        } else if found.kind == EntryKind::Folder {
            Ok(())
        } else {
            Err(DriveError::NotAFolder)
        }
    }

    pub async fn create_folder(
        &self,
        account: &AccountId,
        id: &EntryId,
        parent: Option<&EntryId>,
        name: EntryName,
        now: Timestamp,
    ) -> Result<Entry, DriveError> {
        self.folder(account, parent).await?;
        let created = new_folder(id.clone(), parent.cloned(), name, now);
        self.sql
            .execute(
                self.sql.statements().drive.insert_entry,
                entry_params(account, &created, None)?,
            )
            .await
            .map_err(written)?;
        Ok(created)
    }

    pub async fn update(
        &self,
        account: &AccountId,
        id: &EntryId,
        update: EntryUpdate,
        now: Timestamp,
    ) -> Result<UpdatedEntry, DriveError> {
        let current = self.get(account, id).await?;
        if current.trashed_at.is_some() {
            return Err(DriveError::Trashed);
        }
        let parent = match update.parent {
            Edit::Keep => current.parent.clone(),
            Edit::Clear => None,
            Edit::Set(parent) => {
                self.folder(account, Some(&parent)).await?;
                let chain = self
                    .sql
                    .query(
                        self.sql.statements().drive.ancestors,
                        vec![Value::from(account.as_str()), Value::from(parent.as_str())],
                    )
                    .await?;
                for row in &chain {
                    if row.text(0)? == id.as_str() {
                        return Err(DriveError::Cycle);
                    }
                }
                Some(parent)
            }
        };
        let name = update.name.unwrap_or_else(|| current.name.clone());
        self.sql
            .execute(
                self.sql.statements().drive.update_entry,
                vec![
                    Value::from(account.as_str()),
                    Value::from(id.as_str()),
                    Value::from(name.as_str()),
                    Value::from(parent_key(parent.as_ref())),
                    Value::from(now),
                ],
            )
            .await
            .map_err(written)?;
        Ok(UpdatedEntry {
            previous_parent: current.parent.clone(),
            entry: Entry {
                name,
                parent,
                modified_at: now,
                ..current
            },
        })
    }

    pub async fn copy(
        &self,
        account: &AccountId,
        id: &EntryId,
        parent: Option<&EntryId>,
        name: Option<EntryName>,
        now: Timestamp,
        mut next_id: impl FnMut() -> Result<EntryId, DriveError>,
    ) -> Result<Entry, DriveError> {
        let statements = &self.sql.statements().drive;
        self.folder(account, parent).await?;
        let rows = self
            .sql
            .query(
                statements.subtree,
                vec![
                    Value::from(account.as_str()),
                    Value::from(json_list(&[id.as_str()])),
                ],
            )
            .await?;
        let source = rows
            .first()
            .map(entry)
            .transpose()?
            .ok_or(DriveError::NotFound)?;
        if source.trashed_at.is_some() {
            return Err(DriveError::Trashed);
        }
        let mut renamed: HashMap<String, EntryId> = HashMap::new();
        let mut references: HashMap<String, i64> = HashMap::new();
        let mut batch = Vec::new();
        let mut copied_root = None;
        for (index, row) in rows.iter().enumerate() {
            let source = entry(row)?;
            let file = row.optional_text(FILE)?;
            let copy_id = next_id()?;
            renamed.insert(source.id.as_str().to_owned(), copy_id.clone());
            let copied = Entry {
                id: copy_id,
                parent: if index == 0 {
                    parent.cloned()
                } else {
                    source
                        .parent
                        .as_ref()
                        .and_then(|old| renamed.get(old.as_str()).cloned())
                },
                name: if index == 0 {
                    name.clone().unwrap_or_else(|| source.name.clone())
                } else {
                    source.name.clone()
                },
                created_at: now,
                modified_at: now,
                ..source
            };
            if let Some(file) = &file {
                *references.entry(file.clone()).or_default() += 1;
            }
            batch.push(Statement::new(
                statements.insert_entry,
                entry_params(account, &copied, file.as_deref())?,
            ));
            if index == 0 {
                copied_root = Some(copied);
            }
        }
        for (file, added) in references {
            batch.push(Statement::new(
                statements.add_reference,
                vec![
                    Value::from(account.as_str()),
                    Value::from(file),
                    Value::from(added),
                ],
            ));
        }
        self.sql.batch(batch).await.map_err(written)?;
        copied_root.ok_or(DriveError::NotFound)
    }

    pub async fn delete(
        &self,
        account: &AccountId,
        id: &EntryId,
    ) -> Result<DeletedEntry, DriveError> {
        let (found, freed) = self.remove(account, &[id.as_str()], None).await?;
        Ok(DeletedEntry {
            entry: found.ok_or(DriveError::NotFound)?,
            freed,
        })
    }

    pub async fn delete_trashed(
        &self,
        account: &AccountId,
        before: Option<Timestamp>,
        limit: Limit,
    ) -> Result<Option<Freed>, DriveError> {
        let before = before.map_or(i64::MAX, Timestamp::as_microsecond);
        let found = self.trashed_after(account, before, -1, limit).await?.items;
        if found.is_empty() {
            return Ok(None);
        }
        let ids: Vec<&str> = found.iter().map(|entry| entry.id.as_str()).collect();
        let (_, freed) = self.remove(account, &ids, Some(before)).await?;
        Ok(Some(freed))
    }

    async fn remove(
        &self,
        account: &AccountId,
        roots: &[&str],
        trashed_before: Option<i64>,
    ) -> Result<(Option<Entry>, Freed), DriveError> {
        let statements = &self.sql.statements().drive;
        let rows = self
            .sql
            .query(
                statements.subtree,
                vec![Value::from(account.as_str()), Value::from(json_list(roots))],
            )
            .await?;
        let first = rows.first().map(entry).transpose()?;
        let ids = rows
            .iter()
            .map(|row| row.text(1))
            .collect::<Result<Vec<_>, _>>()?;
        let held = rows
            .iter()
            .filter_map(|row| row.optional_text(FILE).transpose())
            .collect::<Result<BTreeSet<_>, _>>()?;
        let held: Vec<String> = held.into_iter().collect();
        let entries = || vec![Value::from(account.as_str()), Value::from(json_list(&ids))];
        let files = || vec![Value::from(account.as_str()), Value::from(json_list(&held))];
        let keys = self.sql.query(statements.file_keys_of, files()).await?;
        let uploads = self
            .sql
            .query(statements.folder_uploads, entries())
            .await?
            .iter()
            .map(unfinished)
            .collect::<Result<_, _>>()?;
        let mut deleted = entries();
        deleted.push(Value::from(trashed_before));
        self.sql
            .batch(vec![
                Statement::new(statements.delete_folder_uploads, entries()),
                Statement::new(statements.delete_entries, deleted),
                Statement::new(statements.count_references, files()),
                Statement::new(statements.delete_unused_files, files()),
            ])
            .await?;
        let kept = self
            .sql
            .query(statements.file_keys_of, files())
            .await?
            .iter()
            .map(|row| row.text(0))
            .collect::<Result<HashSet<_>, _>>()?;
        let mut files = Vec::new();
        for row in &keys {
            if !kept.contains(&row.text(0)?) {
                files.push(row.text(1)?);
            }
        }
        Ok((first, Freed { files, uploads }))
    }

    pub async fn trashed(
        &self,
        account: &AccountId,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError> {
        let (at, seq) = match cursor::start(cursor.as_ref(), 2) {
            Start::First => (i64::MAX, i64::MAX),
            Start::After(parts) => {
                let mut parts = parts.iter().map(|part| cursor::integer(part));
                let (Some(Some(at)), Some(Some(seq))) = (parts.next(), parts.next()) else {
                    return Ok(cursor::empty());
                };
                (at, seq)
            }
            Start::Unreadable => return Ok(cursor::empty()),
        };
        self.trashed_after(account, at, seq, limit).await
    }

    async fn trashed_after(
        &self,
        account: &AccountId,
        at: i64,
        seq: i64,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().drive.trashed,
                vec![
                    Value::from(account.as_str()),
                    Value::from(at),
                    Value::from(seq),
                    Value::from(i64::from(limit.get()) + 1),
                ],
            )
            .await?;
        Ok(cursor::page(
            &rows,
            usize::from(limit.get()),
            entry,
            |row| {
                Ok(vec![
                    row.integer(9)?.to_string(),
                    row.integer(0)?.to_string(),
                ])
            },
        )?)
    }

    async fn origin(&self, account: &AccountId, id: &EntryId) -> Result<Origin, DriveError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().drive.lineage,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        let top = rows.last().ok_or(DriveError::NotFound)?;
        let folder = match rows.get(1) {
            Some(parent) => Some(parent.parsed(0)?),
            None => top.optional_parsed(2)?,
        };
        let mut path: Vec<EntryName> = top.optional_json(3)?.unwrap_or_default();
        for row in rows.iter().skip(1).rev() {
            path.push(row.parsed(1)?);
        }
        Ok(Origin { folder, path })
    }

    pub async fn without_file(
        &self,
        account: &AccountId,
        mut uploads: Vec<UnfinishedUpload>,
    ) -> Result<Vec<UnfinishedUpload>, DriveError> {
        let keys: Vec<&str> = uploads
            .iter()
            .map(|upload| upload.blob_key.as_str())
            .collect();
        let completed = self
            .sql
            .query(
                self.sql.statements().drive.stored_keys,
                vec![Value::from(account.as_str()), Value::from(json_list(&keys))],
            )
            .await?
            .iter()
            .map(|row| row.text(0))
            .collect::<Result<HashSet<_>, _>>()?;
        uploads.retain(|upload| !completed.contains(&upload.blob_key));
        Ok(uploads)
    }

    pub async fn trash(
        &self,
        account: &AccountId,
        id: &EntryId,
        now: Timestamp,
    ) -> Result<(Entry, Vec<UnfinishedUpload>), DriveError> {
        let statements = &self.sql.statements().drive;
        let current = self.get(account, id).await?;
        if current.trashed_at.is_some() {
            return Ok((current, Vec::new()));
        }
        let origin = self.origin(account, id).await?;
        let ids = self
            .sql
            .query(
                statements.subtree,
                vec![
                    Value::from(account.as_str()),
                    Value::from(json_list(&[id.as_str()])),
                ],
            )
            .await?
            .iter()
            .map(|row| row.text(1))
            .collect::<Result<Vec<_>, _>>()?;
        let entries = || vec![Value::from(account.as_str()), Value::from(json_list(&ids))];
        let uploads = self
            .sql
            .query(statements.folder_uploads, entries())
            .await?
            .iter()
            .map(unfinished)
            .collect::<Result<Vec<_>, _>>()?;
        let changed = self
            .sql
            .batch(vec![
                Statement::new(statements.delete_folder_uploads, entries()),
                Statement::new(
                    statements.trash_entry,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(id.as_str()),
                        Value::from(now),
                        Value::from(origin.folder.as_ref().map(EntryId::as_str)),
                        Value::from(
                            serde_json::to_string(&origin.path).map_err(BackendError::new)?,
                        ),
                    ],
                ),
                Statement::new(
                    statements.trash_contents,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(id.as_str()),
                        Value::from(now),
                    ],
                ),
            ])
            .await?;
        let uploads = self.without_file(account, uploads).await?;
        if !one(&changed, 1) {
            return Ok((self.get(account, id).await?, uploads));
        }
        let trashed = Entry {
            parent: None,
            trashed_at: Some(now),
            ..current
        };
        Ok((trashed, uploads))
    }

    async fn free_name(
        &self,
        account: &AccountId,
        parent: Option<&EntryId>,
        kind: EntryKind,
        wanted: &EntryName,
    ) -> Result<EntryName, DriveError> {
        let mut start = 0;
        loop {
            let candidates: Vec<EntryName> = (start..start + NAMES_PER_ROUND)
                .map(|number| match number {
                    0 => wanted.clone(),
                    number => wanted.numbered(kind, number),
                })
                .collect();
            let names: Vec<&str> = candidates.iter().map(EntryName::as_str).collect();
            let taken = self
                .sql
                .query(
                    self.sql.statements().drive.taken_names,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(json_list(&names)),
                        Value::from(parent_key(parent)),
                    ],
                )
                .await?
                .iter()
                .map(|row| row.text(0))
                .collect::<Result<HashSet<_>, _>>()?;
            let free = candidates
                .into_iter()
                .find(|name| !taken.contains(name.as_str()));
            if let Some(free) = free {
                return Ok(free);
            }
            start += NAMES_PER_ROUND;
        }
    }

    async fn child(
        &self,
        account: &AccountId,
        parent: Option<&EntryId>,
        name: &EntryName,
    ) -> Result<Option<(EntryId, EntryKind)>, DriveError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().drive.child,
                vec![
                    Value::from(account.as_str()),
                    Value::from(parent_key(parent)),
                    Value::from(name.as_str()),
                ],
            )
            .await?;
        Ok(rows
            .first()
            .map(|row| Ok::<_, DatabaseError>((row.parsed(0)?, row.parsed(1)?)))
            .transpose()?)
    }

    async fn way_back(
        &self,
        account: &AccountId,
        id: &EntryId,
        now: Timestamp,
        next_id: &mut (impl FnMut() -> Result<EntryId, DriveError> + Send),
    ) -> Result<(Option<EntryId>, Vec<Entry>), DriveError> {
        let origin = self.origin(account, id).await?;
        if let Some(folder) = origin.folder {
            match self.get(account, &folder).await {
                Ok(found) if found.trashed_at.is_none() => return Ok((Some(folder), Vec::new())),
                Ok(_) | Err(DriveError::NotFound) => {}
                Err(error) => return Err(error),
            }
        }
        let mut parent = None;
        let mut folders: Vec<Entry> = Vec::new();
        for name in origin.path {
            let known = if folders.is_empty() {
                self.child(account, parent.as_ref(), &name).await?
            } else {
                None
            };
            if let Some((folder, EntryKind::Folder)) = known {
                parent = Some(folder);
                continue;
            }
            let name = if known.is_some() {
                self.free_name(account, parent.as_ref(), EntryKind::Folder, &name)
                    .await?
            } else {
                name
            };
            let made = new_folder(next_id()?, parent, name, now);
            parent = Some(made.id.clone());
            folders.push(made);
        }
        Ok((parent, folders))
    }

    pub async fn restore(
        &self,
        account: &AccountId,
        id: &EntryId,
        place: &EntryUpdate,
        now: Timestamp,
        mut next_id: impl FnMut() -> Result<EntryId, DriveError> + Send,
    ) -> Result<RestoredEntry, DriveError> {
        let statements = &self.sql.statements().drive;
        let mut attempt = 0;
        loop {
            let current = self.get(account, id).await?;
            if current.trashed_at.is_none() {
                return Ok(RestoredEntry {
                    entry: current,
                    folders: Vec::new(),
                });
            }
            let (parent, folders) = match &place.parent {
                Edit::Keep => self.way_back(account, id, now, &mut next_id).await?,
                Edit::Clear => (None, Vec::new()),
                Edit::Set(parent) => {
                    self.folder(account, Some(parent)).await?;
                    (Some(parent.clone()), Vec::new())
                }
            };
            let wanted = place.name.as_ref().unwrap_or(&current.name);
            let name = if folders.is_empty() {
                self.free_name(account, parent.as_ref(), current.kind, wanted)
                    .await?
            } else {
                wanted.clone()
            };
            let mut batch = folders
                .iter()
                .map(|folder| {
                    Ok(Statement::new(
                        statements.insert_entry,
                        entry_params(account, folder, None)?,
                    ))
                })
                .collect::<Result<Vec<_>, DatabaseError>>()?;
            batch.push(Statement::new(
                statements.restore_entry,
                vec![
                    Value::from(account.as_str()),
                    Value::from(id.as_str()),
                    Value::from(name.as_str()),
                    Value::from(parent_key(parent.as_ref())),
                ],
            ));
            batch.push(Statement::new(
                statements.restore_contents,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            ));
            match self.sql.batch(batch).await {
                Err(DatabaseError::Unique) if attempt < NAME_ATTEMPTS => attempt += 1,
                Err(error) => return Err(written(error)),
                Ok(changed) if !one(&changed, folders.len()) && attempt < NAME_ATTEMPTS => {
                    attempt += 1;
                }
                Ok(_) => {
                    return Ok(RestoredEntry {
                        entry: Entry {
                            name,
                            parent,
                            trashed_at: None,
                            ..current
                        },
                        folders,
                    });
                }
            }
        }
    }

    pub async fn file(&self, account: &AccountId, id: &EntryId) -> Result<FileRef, DriveError> {
        let row = self.row(account, id).await?;
        let found = entry(&row)?;
        let file = row.optional_text(FILE)?.ok_or(DriveError::NotFound)?;
        let rows = self
            .sql
            .query(
                self.sql.statements().drive.file,
                vec![Value::from(account.as_str()), Value::from(file)],
            )
            .await?;
        let blob_key = rows.first().ok_or(DriveError::NotFound)?.text(0)?;
        Ok(FileRef {
            entry: found,
            blob_key,
        })
    }

    pub async fn start_upload(
        &self,
        account: &AccountId,
        upload: &StoredUpload,
    ) -> Result<(), DriveError> {
        self.folder(account, upload.parent.as_ref()).await?;
        self.sql
            .execute(
                self.sql.statements().drive.insert_upload,
                vec![
                    Value::from(account.as_str()),
                    Value::from(upload.id.as_str()),
                    Value::from(parent_key(upload.parent.as_ref())),
                    Value::from(upload.name.as_str()),
                    Value::from(count(upload.size)?),
                    Value::from(upload.media_type.as_str()),
                    Value::from(upload.blob_key.as_str()),
                    Value::from(upload.parts_id.as_str()),
                    Value::from(count(upload.part_size)?),
                    Value::from(upload.part_count),
                    Value::from(upload.created_at),
                ],
            )
            .await?;
        Ok(())
    }

    pub async fn upload(
        &self,
        account: &AccountId,
        id: &UploadId,
    ) -> Result<StoredUpload, DriveError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().drive.upload,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        let row = rows.first().ok_or(DriveError::UploadNotFound)?;
        Ok(StoredUpload {
            id: row.parsed(0)?,
            parent: parent_of(row, 1)?,
            name: row.parsed(2)?,
            size: size(row.integer(3)?)?,
            media_type: row.parsed(4)?,
            blob_key: row.text(5)?,
            part_size: size(row.integer(6)?)?,
            part_count: u32::try_from(row.integer(7)?)
                .map_err(|_| DatabaseError::Stored("a part count"))?,
            created_at: row.timestamp(8)?,
            parts_id: row.text(9)?,
        })
    }

    pub async fn record_part(
        &self,
        account: &AccountId,
        upload: &UploadId,
        part: &CompletedPart,
    ) -> Result<(), DriveError> {
        self.upload(account, upload).await?;
        self.sql
            .execute(
                self.sql.statements().drive.record_part,
                vec![
                    Value::from(account.as_str()),
                    Value::from(upload.as_str()),
                    Value::from(part.number),
                    Value::from(part.etag.as_str()),
                ],
            )
            .await
            .map_err(|error| match error {
                DatabaseError::Reference => DriveError::UploadNotFound,
                error => error.into(),
            })?;
        Ok(())
    }

    pub async fn complete_upload(
        &self,
        account: &AccountId,
        upload_id: &UploadId,
        parts: &[CompletedPart],
        file: &NewFile,
    ) -> Result<Entry, DriveError> {
        let statements = &self.sql.statements().drive;
        let recorded: HashMap<u32, String> = self
            .sql
            .query(
                statements.parts,
                vec![
                    Value::from(account.as_str()),
                    Value::from(upload_id.as_str()),
                ],
            )
            .await?
            .iter()
            .map(|row| {
                Ok((
                    u32::try_from(row.integer(0)?)
                        .map_err(|_| DatabaseError::Stored("a part number"))?,
                    row.text(1)?,
                ))
            })
            .collect::<Result<_, DatabaseError>>()?;
        let mut attempt = 0;
        loop {
            let upload = self.upload(account, upload_id).await?;
            if !complete(&upload, parts, &recorded) {
                return Err(DriveError::UploadIncomplete);
            }
            self.folder(account, upload.parent.as_ref()).await?;
            self.room(account, upload.size, file.limit).await?;
            let created = Entry {
                id: file.entry.clone(),
                name: self
                    .free_name(
                        account,
                        upload.parent.as_ref(),
                        EntryKind::File,
                        &upload.name,
                    )
                    .await?,
                kind: EntryKind::File,
                parent: upload.parent.clone(),
                size: Some(upload.size),
                media_type: Some(upload.media_type.clone()),
                created_at: file.now,
                modified_at: file.now,
                trashed_at: None,
            };
            let held = vec![
                Value::from(account.as_str()),
                Value::from(upload_id.as_str()),
            ];
            let mut batch = vec![Statement::new(statements.hold_upload, held)];
            if file.limit.is_some() {
                batch.push(Statement::new(
                    statements.hold_account,
                    vec![Value::from(account.as_str())],
                ));
            }
            batch.extend([
                Statement::new(
                    statements.insert_file,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(file.id.as_str()),
                        Value::from(upload.blob_key.as_str()),
                        Value::from(count(upload.size)?),
                        Value::from(
                            file.limit
                                .map(|limit| i64::try_from(limit).unwrap_or(i64::MAX)),
                        ),
                        Value::from(upload_id.as_str()),
                    ],
                ),
                Statement::new(
                    statements.insert_entry,
                    entry_params(account, &created, Some(&file.id))?,
                ),
                Statement::new(
                    statements.delete_upload,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(upload_id.as_str()),
                    ],
                ),
            ]);
            match self.sql.batch(batch).await {
                Err(DatabaseError::Unique | DatabaseError::Reference)
                    if attempt < NAME_ATTEMPTS =>
                {
                    attempt += 1;
                }
                Err(error) => return Err(written(error)),
                Ok(_) => return Ok(created),
            }
        }
    }

    pub async fn cancel_upload(
        &self,
        account: &AccountId,
        id: &UploadId,
    ) -> Result<UnfinishedUpload, DriveError> {
        let upload = self.upload(account, id).await?;
        let deleted = self
            .sql
            .execute(
                self.sql.statements().drive.delete_upload,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        if deleted == 0 {
            return Err(DriveError::UploadNotFound);
        }
        Ok(UnfinishedUpload {
            blob_key: upload.blob_key,
            parts_id: upload.parts_id,
        })
    }

    pub async fn uploads_before(
        &self,
        account: &AccountId,
        before: Timestamp,
    ) -> Result<Vec<UploadId>, DriveError> {
        Ok(self
            .sql
            .query(
                self.sql.statements().drive.uploads_before,
                vec![Value::from(account.as_str()), Value::from(before)],
            )
            .await?
            .iter()
            .map(|row| row.parsed(0))
            .collect::<Result<_, _>>()?)
    }

    pub async fn purge(&self, account: &AccountId) -> Result<Freed, DriveError> {
        let statements = &self.sql.statements().drive;
        let id = Value::from(account.as_str());
        let files = self
            .sql
            .query(statements.file_keys, vec![id.clone()])
            .await?
            .iter()
            .map(|row| row.text(0))
            .collect::<Result<_, _>>()?;
        let uploads = self
            .sql
            .query(statements.unfinished_uploads, vec![id.clone()])
            .await?
            .iter()
            .map(unfinished)
            .collect::<Result<_, _>>()?;
        self.sql
            .batch(
                [
                    statements.purge_uploads,
                    statements.purge_entries,
                    statements.purge_files,
                ]
                .into_iter()
                .map(|sql| Statement::new(sql, vec![id.clone()]))
                .collect(),
            )
            .await?;
        Ok(Freed { files, uploads })
    }
}

#[cfg(test)]
mod tests;
