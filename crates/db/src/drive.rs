use std::collections::HashMap;

use jiff::Timestamp;
use metis_gateway_contract::body::MediaType;
use metis_gateway_contract::drive::{
    CompletedPart, DriveError, DriveTerm, Entry, EntryKind, EntryLocation, EntryName, EntryUpdate,
    Quota, UpdatedEntry,
};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, EntryId, UploadId};
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::search::SearchQuery;

use crate::cursor::{self, Start};
use crate::database::{DatabaseError, Row, Statement, Value};
use crate::encode::{name, parsed};
use crate::search;
use crate::sql::{Sql, count, first, json_list, search_failed, size};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    pub entry: Entry,
    pub blob_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnfinishedUpload {
    pub blob_key: String,
    pub parts_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Freed {
    pub files: Vec<String>,
    pub uploads: Vec<UnfinishedUpload>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedEntry {
    pub location: EntryLocation,
    pub freed: Freed,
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
    pub parts_id: Option<String>,
    pub created_at: Timestamp,
}

fn complete(
    upload: &StoredUpload,
    parts: &[CompletedPart],
    recorded: &HashMap<u32, String>,
) -> bool {
    if upload.parts_id.is_none() {
        return parts.is_empty();
    }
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

fn stored<T: TryFrom<String>>(value: String, what: &'static str) -> Result<T, DatabaseError> {
    T::try_from(value).map_err(|_| DatabaseError::Stored(what))
}

fn parent_key(parent: Option<&EntryId>) -> String {
    parent.map_or_else(String::new, |id| id.as_str().to_owned())
}

fn parent_of(key: String) -> Result<Option<EntryId>, DatabaseError> {
    if key.is_empty() {
        Ok(None)
    } else {
        stored(key, "an entry id").map(Some)
    }
}

fn entry(row: &Row) -> Result<Entry, DatabaseError> {
    Ok(Entry {
        id: stored(row.text(1)?, "an entry id")?,
        parent: parent_of(row.text(2)?)?,
        name: stored(row.text(3)?, "an entry name")?,
        kind: parsed(&row.text(4)?, "an entry kind")?,
        size: row.optional_integer(5)?.map(size).transpose()?,
        media_type: row
            .optional_text(6)?
            .map(|media| stored(media, "a media type"))
            .transpose()?,
        created_at: row.timestamp(7)?,
        modified_at: row.timestamp(8)?,
    })
}

fn name_key(row: &Row) -> Result<Vec<String>, DatabaseError> {
    Ok(vec![row.text(3)?, row.integer(0)?.to_string()])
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

fn unfinished(row: &Row) -> Result<UnfinishedUpload, DatabaseError> {
    Ok(UnfinishedUpload {
        blob_key: row.text(0)?,
        parts_id: row.optional_text(1)?,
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
        first(rows).ok_or(DriveError::NotFound)
    }

    pub async fn get(&self, account: &AccountId, id: &EntryId) -> Result<Entry, DriveError> {
        Ok(entry(&self.row(account, id).await?)?)
    }

    pub async fn quota(&self, account: &AccountId) -> Result<Quota, DriveError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().drive.quota,
                vec![Value::from(account.as_str())],
            )
            .await?;
        let used = first(rows).map_or(Ok(0), |row| row.integer(0))?;
        Ok(Quota {
            used: size(used)?,
            total: None,
        })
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
        .map_err(search_failed)?;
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
        if self.get(account, parent).await?.kind == EntryKind::Folder {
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
        let created = Entry {
            id: id.clone(),
            name,
            kind: EntryKind::Folder,
            parent: parent.cloned(),
            size: None,
            media_type: None,
            created_at: now,
            modified_at: now,
        };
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
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        if rows.is_empty() {
            return Err(DriveError::NotFound);
        }
        let mut renamed: HashMap<String, EntryId> = HashMap::new();
        let mut references: HashMap<String, i64> = HashMap::new();
        let mut batch = Vec::new();
        let mut copied_root = None;
        for (index, row) in rows.iter().enumerate() {
            let source = entry(row)?;
            let file = row.optional_text(9)?;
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
        let statements = &self.sql.statements().drive;
        let rows = self
            .sql
            .query(
                statements.subtree,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        let root = rows
            .first()
            .map(entry)
            .transpose()?
            .ok_or(DriveError::NotFound)?;
        let mut ids = Vec::new();
        let mut released: HashMap<String, i64> = HashMap::new();
        for row in &rows {
            ids.push(row.text(1)?);
            if let Some(file) = row.optional_text(9)? {
                *released.entry(file).or_default() += 1;
            }
        }
        let files: Vec<String> = released.keys().cloned().collect();
        let references = self
            .sql
            .query(
                statements.file_references,
                vec![
                    Value::from(account.as_str()),
                    Value::from(json_list(&files)),
                ],
            )
            .await?;
        let entries = || vec![Value::from(account.as_str()), Value::from(json_list(&ids))];
        let uploads = self
            .sql
            .query(statements.folder_uploads, entries())
            .await?
            .iter()
            .map(unfinished)
            .collect::<Result<_, _>>()?;
        let mut batch = vec![
            Statement::new(statements.delete_folder_uploads, entries()),
            Statement::new(statements.delete_entries, entries()),
        ];
        let mut files = Vec::new();
        for row in &references {
            let file = row.text(0)?;
            let dropped = released.get(&file).copied().unwrap_or(0);
            if row.integer(2)? <= dropped {
                files.push(row.text(1)?);
                batch.push(Statement::new(
                    statements.delete_file,
                    vec![Value::from(account.as_str()), Value::from(file)],
                ));
            } else {
                batch.push(Statement::new(
                    statements.drop_references,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(file),
                        Value::from(dropped),
                    ],
                ));
            }
        }
        self.sql.batch(batch).await?;
        Ok(DeletedEntry {
            location: EntryLocation {
                id: root.id,
                parent: root.parent,
            },
            freed: Freed { files, uploads },
        })
    }

    pub async fn file(&self, account: &AccountId, id: &EntryId) -> Result<FileRef, DriveError> {
        let row = self.row(account, id).await?;
        let found = entry(&row)?;
        let file = row.optional_text(9)?.ok_or(DriveError::NotFound)?;
        let rows = self
            .sql
            .query(
                self.sql.statements().drive.file,
                vec![Value::from(account.as_str()), Value::from(file)],
            )
            .await?;
        let blob_key = first(rows).ok_or(DriveError::NotFound)?.text(0)?;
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
                    Value::from(upload.parts_id.as_deref()),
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
        let row = first(rows).ok_or(DriveError::UploadNotFound)?;
        Ok(StoredUpload {
            id: stored(row.text(0)?, "an upload id")?,
            parent: parent_of(row.text(1)?)?,
            name: stored(row.text(2)?, "an entry name")?,
            size: size(row.integer(3)?)?,
            media_type: stored(row.text(4)?, "a media type")?,
            blob_key: row.text(5)?,
            part_size: size(row.integer(6)?)?,
            part_count: u32::try_from(row.integer(7)?)
                .map_err(|_| DatabaseError::Stored("a part count"))?,
            created_at: row.timestamp(8)?,
            parts_id: row.optional_text(9)?,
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
        entry_id: &EntryId,
        file_id: &str,
        now: Timestamp,
    ) -> Result<Entry, DriveError> {
        let statements = &self.sql.statements().drive;
        let upload = self.upload(account, upload_id).await?;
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
        if !complete(&upload, parts, &recorded) {
            return Err(DriveError::UploadIncomplete);
        }
        self.folder(account, upload.parent.as_ref()).await?;
        let created = Entry {
            id: entry_id.clone(),
            name: upload.name.clone(),
            kind: EntryKind::File,
            parent: upload.parent.clone(),
            size: Some(upload.size),
            media_type: Some(upload.media_type.clone()),
            created_at: now,
            modified_at: now,
        };
        self.sql
            .batch(vec![
                Statement::new(
                    statements.insert_file,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(file_id),
                        Value::from(upload.blob_key.as_str()),
                        Value::from(count(upload.size)?),
                    ],
                ),
                Statement::new(
                    statements.insert_entry,
                    entry_params(account, &created, Some(file_id))?,
                ),
                Statement::new(
                    statements.delete_upload,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(upload_id.as_str()),
                    ],
                ),
            ])
            .await
            .map_err(written)?;
        Ok(created)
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
