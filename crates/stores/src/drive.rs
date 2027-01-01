use metis_gateway_macros::DebugCustom;
use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_blob::{BlobError, BlobKey, BlobStore, PartsId, Saved};
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::body::{Blob, Body, MediaType};
use metis_gateway_contract::drive::{
    DownloadTarget, Drive, DriveError, DriveTerm, Entry, EntryName, EntryUpdate, NewUpload, Quota,
    RestoredEntry, Transfer, UpdatedEntry,
};
use metis_gateway_contract::id::{AccountId, EntryId, UploadId};
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::platform::Platform;
use metis_gateway_contract::search::SearchQuery;
use metis_gateway_contract::upload::Upload;
use metis_gateway_db::{Freed, NewFile, Sql, StoredUpload, UnfinishedUpload};

use crate::ids;
use crate::uploads::{Parts, PartsError, Uploads};

impl From<PartsError> for DriveError {
    fn from(error: PartsError) -> Self {
        match error {
            PartsError::Incomplete => Self::UploadIncomplete,
            PartsError::Size { expected, written } => Self::PartSize { expected, written },
            PartsError::Backend(error) => Self::Backend(error),
        }
    }
}

fn blob(error: BlobError) -> DriveError {
    PartsError::from(error).into()
}

fn key(stored: String) -> Result<BlobKey, BackendError> {
    BlobKey::try_from(stored).map_err(BackendError::new)
}

fn parts_of(upload: &StoredUpload) -> Result<Parts, BackendError> {
    Ok(Parts {
        key: key(upload.blob_key.clone())?,
        id: PartsId::new(upload.parts_id.clone()),
        size: upload.size,
        part_size: upload.part_size,
        count: upload.part_count,
    })
}

#[derive(Clone, DebugCustom)]
pub struct StoredDrive {
    #[debug(skip)]
    sql: Sql,
    #[debug(skip)]
    blobs: Arc<dyn BlobStore>,
    uploads: Uploads,
    #[debug(skip)]
    platform: Arc<dyn Platform>,
    max_bytes: Option<u64>,
}

impl StoredDrive {
    #[must_use]
    pub fn new(
        sql: Sql,
        uploads: Uploads,
        platform: Arc<dyn Platform>,
        max_bytes: Option<u64>,
    ) -> Self {
        Self {
            sql,
            blobs: uploads.blobs(),
            uploads,
            platform,
            max_bytes,
        }
    }

    async fn forget(&self, freed: Freed) -> Result<(), DriveError> {
        let mut keys = freed
            .files
            .into_iter()
            .map(key)
            .collect::<Result<Vec<_>, _>>()?;
        for upload in freed.uploads {
            let key = key(upload.blob_key)?;
            self.blobs
                .abort_parts(&key, &PartsId::new(upload.parts_id))
                .await
                .map_err(blob)?;
            keys.push(key);
        }
        self.blobs.delete(&keys).await.map_err(blob)?;
        tracing::debug!(files = keys.len(), "drive files were deleted");
        Ok(())
    }
}

#[async_trait]
impl Drive for StoredDrive {
    fn transfer(&self) -> Transfer {
        self.uploads.transfer()
    }

    async fn list(
        &self,
        account: &AccountId,
        parent: Option<&EntryId>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError> {
        self.sql.drive().list(account, parent, cursor, limit).await
    }

    async fn get(&self, account: &AccountId, id: &EntryId) -> Result<Entry, DriveError> {
        self.sql.drive().get(account, id).await
    }

    async fn quota(&self, account: &AccountId) -> Result<Quota, DriveError> {
        Ok(Quota {
            used: self.sql.drive().used(account).await?,
            total: self.max_bytes,
        })
    }

    async fn search(
        &self,
        account: &AccountId,
        query: SearchQuery<DriveTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError> {
        self.sql
            .drive()
            .search(account, &query, cursor, limit)
            .await
    }

    async fn create_folder(
        &self,
        account: &AccountId,
        parent: Option<&EntryId>,
        name: EntryName,
    ) -> Result<Entry, DriveError> {
        let id =
            EntryId::try_from(ids::uuid(self.platform.as_ref())?).map_err(BackendError::new)?;
        self.sql
            .drive()
            .create_folder(account, &id, parent, name, self.platform.now())
            .await
    }

    async fn update(
        &self,
        account: &AccountId,
        id: &EntryId,
        update: EntryUpdate,
    ) -> Result<UpdatedEntry, DriveError> {
        self.sql
            .drive()
            .update(account, id, update, self.platform.now())
            .await
    }

    async fn copy(
        &self,
        account: &AccountId,
        id: &EntryId,
        parent: Option<&EntryId>,
        name: Option<EntryName>,
    ) -> Result<Entry, DriveError> {
        let mut next = ids::sequence(self.platform.as_ref())?;
        self.sql
            .drive()
            .copy(account, id, parent, name, self.platform.now(), || {
                Ok(EntryId::try_from(next()).map_err(BackendError::new)?)
            })
            .await
    }

    async fn delete(&self, account: &AccountId, id: &EntryId) -> Result<Entry, DriveError> {
        let deleted = self.sql.drive().delete(account, id).await?;
        self.forget(deleted.freed).await?;
        Ok(deleted.entry)
    }

    async fn trashed(
        &self,
        account: &AccountId,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError> {
        self.sql.drive().trashed(account, cursor, limit).await
    }

    async fn trash(&self, account: &AccountId, id: &EntryId) -> Result<Entry, DriveError> {
        let (entry, uploads) = self
            .sql
            .drive()
            .trash(account, id, self.platform.now())
            .await?;
        self.forget(Freed {
            files: Vec::new(),
            uploads,
        })
        .await?;
        Ok(entry)
    }

    async fn restore(
        &self,
        account: &AccountId,
        id: &EntryId,
        place: EntryUpdate,
    ) -> Result<RestoredEntry, DriveError> {
        let mut next = ids::sequence(self.platform.as_ref())?;
        self.sql
            .drive()
            .restore(account, id, &place, self.platform.now(), || {
                Ok(EntryId::try_from(next()).map_err(BackendError::new)?)
            })
            .await
    }

    async fn empty_trash(
        &self,
        account: &AccountId,
        before: Option<Timestamp>,
    ) -> Result<(), DriveError> {
        while let Some(freed) = self
            .sql
            .drive()
            .delete_trashed(account, before, Limit::default())
            .await?
        {
            self.forget(freed).await?;
        }
        Ok(())
    }

    async fn download(
        &self,
        account: &AccountId,
        id: &EntryId,
    ) -> Result<DownloadTarget, DriveError> {
        match self.uploads.transfer() {
            Transfer::Relay => Ok(DownloadTarget::Relay),
            Transfer::Links => {
                let file = self.sql.drive().file(account, id).await?;
                let now = self.platform.now();
                let expires_at = self.uploads.expiry(now);
                let media_type = file.entry.media_type.unwrap_or_else(MediaType::unknown);
                let saved = Saved::new(&file.entry.name, media_type);
                let url = self
                    .blobs
                    .presign_get(&key(file.blob_key)?, &saved, expires_at, now)
                    .map_err(blob)?;
                tracing::debug!(account = %account, entry = %id, %expires_at, "a download link was signed");
                Ok(DownloadTarget::Link { url, expires_at })
            }
        }
    }

    async fn read(&self, account: &AccountId, id: &EntryId) -> Result<Blob, DriveError> {
        let file = self.sql.drive().file(account, id).await?;
        let stored = self.blobs.get(&key(file.blob_key)?).await.map_err(blob)?;
        tracing::debug!(account = %account, entry = %id, bytes = stored.size, "a drive file was read");
        let media_type = file.entry.media_type.unwrap_or_else(MediaType::unknown);
        Ok(Blob {
            media_type,
            size: Some(stored.size),
            body: stored.body,
        })
    }

    async fn start_upload(
        &self,
        account: &AccountId,
        upload: NewUpload,
    ) -> Result<Upload, DriveError> {
        self.sql
            .drive()
            .room(account, upload.size, self.max_bytes)
            .await?;
        let now = self.platform.now();
        let id =
            UploadId::try_from(ids::uuid(self.platform.as_ref())?).map_err(BackendError::new)?;
        let key = BlobKey::file(account, &ids::uuid(self.platform.as_ref())?);
        let (parts, target) = self.uploads.start(key, upload.size, now).await?;
        let stored = StoredUpload {
            id: id.clone(),
            parent: upload.parent,
            name: upload.name,
            size: upload.size,
            media_type: upload.media_type,
            blob_key: parts.key.as_str().to_owned(),
            part_size: parts.part_size,
            part_count: parts.count,
            parts_id: parts.id.as_str().to_owned(),
            created_at: now,
        };
        if let Err(error) = self.sql.drive().start_upload(account, &stored).await {
            tracing::debug!(key = parts.key.as_str(), error = %Chain(&error), "an upload's parts were aborted, its record refused");
            self.blobs
                .abort_parts(&parts.key, &parts.id)
                .await
                .map_err(blob)?;
            return Err(error);
        }
        tracing::debug!(account = %account, upload = %id, bytes = stored.size, parts = parts.count, "an upload was started");
        Ok(Upload {
            id,
            part_size: parts.part_size,
            target,
        })
    }

    async fn write_part(
        &self,
        account: &AccountId,
        upload: &UploadId,
        number: u32,
        body: Body,
    ) -> Result<(), DriveError> {
        let stored = self.sql.drive().upload(account, upload).await?;
        let etag = self
            .uploads
            .write(&parts_of(&stored)?, number, body)
            .await?;
        tracing::debug!(account = %account, upload = %upload, part = number, "an upload part was written");
        self.sql
            .drive()
            .record_part(account, upload, number, &etag)
            .await
    }

    async fn complete_upload(
        &self,
        account: &AccountId,
        upload: &UploadId,
    ) -> Result<Entry, DriveError> {
        let stored = self.sql.drive().upload(account, upload).await?;
        let recorded = self.sql.drive().recorded_parts(account, upload).await?;
        self.uploads
            .finish(&parts_of(&stored)?, recorded, self.platform.now())
            .await?;
        let file = NewFile {
            id: ids::uuid(self.platform.as_ref())?,
            entry: EntryId::try_from(ids::uuid(self.platform.as_ref())?)
                .map_err(BackendError::new)?,
            limit: self.max_bytes,
            now: self.platform.now(),
        };
        let completed = self
            .sql
            .drive()
            .complete_upload(account, upload, &file)
            .await;
        if matches!(completed, Err(DriveError::UploadNotFound)) {
            let ended = UnfinishedUpload {
                blob_key: stored.blob_key,
                parts_id: stored.parts_id,
            };
            self.forget(Freed {
                files: Vec::new(),
                uploads: self.sql.drive().without_file(account, vec![ended]).await?,
            })
            .await?;
        }
        let completed = completed?;
        tracing::info!(account = %account, upload = %upload, entry = %completed.id, "an upload was completed");
        Ok(completed)
    }

    async fn cancel_upload(
        &self,
        account: &AccountId,
        upload: &UploadId,
    ) -> Result<(), DriveError> {
        let cancelled = self.sql.drive().cancel_upload(account, upload).await?;
        self.forget(Freed {
            files: Vec::new(),
            uploads: vec![cancelled],
        })
        .await?;
        tracing::info!(account = %account, upload = %upload, "an upload was cancelled");
        Ok(())
    }

    async fn cancel_uploads_before(
        &self,
        account: &AccountId,
        before: Timestamp,
    ) -> Result<(), DriveError> {
        for upload in self.sql.drive().uploads_before(account, before).await? {
            match self.cancel_upload(account, &upload).await {
                Ok(()) | Err(DriveError::UploadNotFound) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    async fn purge(&self, account: &AccountId) -> Result<(), DriveError> {
        let freed = self.sql.drive().purge(account).await?;
        self.forget(freed).await
    }
}

#[cfg(test)]
mod tests;
