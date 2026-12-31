use metis_gateway_macros::DebugCustom;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::Poll;

use async_trait::async_trait;
use futures_util::{StreamExt, TryStreamExt, stream};
use jiff::Timestamp;
use metis_gateway_blob::{BlobError, BlobKey, BlobStore, CompletedPart, Limits, PartsId, Saved};
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::body::{Blob, Body, MediaType};
use metis_gateway_contract::drive::{
    DownloadTarget, Drive, DriveError, DriveTerm, Entry, EntryName, EntryUpdate, NewUpload,
    PresignedPart, Quota, RestoredEntry, Transfer, UpdatedEntry, Upload, UploadTarget,
};
use metis_gateway_contract::id::{AccountId, EntryId, UploadId};
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::platform::Platform;
use metis_gateway_contract::search::SearchQuery;
use metis_gateway_db::{Freed, NewFile, Sql, StoredUpload, UnfinishedUpload};

use crate::ids;
use crate::settings::DriveSettings;

#[derive(Debug, thiserror::Error)]
pub enum DriveStoreError {
    #[error("an upload of {0} parts is more than a part number can count")]
    PartCount(u64),
    #[error("DRIVE_TRANSFER is links, but the blob store hands out no links")]
    NoLinks,
}

impl From<DriveStoreError> for DriveError {
    fn from(error: DriveStoreError) -> Self {
        Self::Backend(BackendError::new(error))
    }
}

const fn transfer(
    wanted: Option<Transfer>,
    can_presign: bool,
) -> Result<Transfer, DriveStoreError> {
    match (wanted, can_presign) {
        (Some(Transfer::Links), false) => Err(DriveStoreError::NoLinks),
        (Some(wanted), _) => Ok(wanted),
        (None, true) => Ok(Transfer::Links),
        (None, false) => Ok(Transfer::Relay),
    }
}

fn blob(error: BlobError) -> DriveError {
    match error {
        BlobError::PartsIncomplete => DriveError::UploadIncomplete,
        other => DriveError::Backend(BackendError::new(other)),
    }
}

fn key(stored: String) -> Result<BlobKey, BackendError> {
    BlobKey::try_from(stored).map_err(BackendError::new)
}

fn parts(size: u64, wanted: u64, limits: Limits) -> Result<(u64, u32), DriveError> {
    let floor = size.div_ceil(u64::from(limits.max_parts.max(1))).max(1);
    let part_size = wanted.max(limits.min_part).max(floor);
    let count = size.div_ceil(part_size).max(1);
    let count = u32::try_from(count).map_err(|_| DriveStoreError::PartCount(count))?;
    Ok((part_size, count))
}

async fn arrived(blobs: &dyn BlobStore, key: &BlobKey, size: u64) -> Result<(), DriveError> {
    match blobs.get(key).await {
        Ok(found) if found.size == size => Ok(()),
        Ok(_) | Err(BlobError::NotFound) => Err(DriveError::UploadIncomplete),
        Err(error) => Err(blob(error)),
    }
}

#[derive(Debug, Default)]
struct Counted {
    bytes: AtomicU64,
    ended: AtomicBool,
}

impl Counted {
    fn check(&self, expected: u64) -> Result<(), DriveError> {
        let written = self.bytes.load(Ordering::Relaxed);
        if written > expected || (written < expected && self.ended.load(Ordering::Relaxed)) {
            return Err(DriveError::PartSize { expected, written });
        }
        Ok(())
    }
}

fn counted(body: Body) -> (Body, Arc<Counted>) {
    let count = Arc::new(Counted::default());
    let (seen, end) = (Arc::clone(&count), Arc::clone(&count));
    let body = body
        .inspect_ok(move |chunk| {
            let bytes = u64::try_from(chunk.len()).unwrap_or(u64::MAX);
            seen.bytes.fetch_add(bytes, Ordering::Relaxed);
        })
        .chain(stream::poll_fn(move |_| {
            end.ended.store(true, Ordering::Relaxed);
            Poll::Ready(None)
        }));
    (Box::pin(body), count)
}

#[derive(Clone, DebugCustom)]
pub struct StoredDrive {
    #[debug(skip)]
    sql: Sql,
    #[debug(skip)]
    blobs: Arc<dyn BlobStore>,
    #[debug(skip)]
    platform: Arc<dyn Platform>,
    transfer: Transfer,
    settings: DriveSettings,
}

impl StoredDrive {
    pub fn new(
        sql: Sql,
        blobs: Arc<dyn BlobStore>,
        platform: Arc<dyn Platform>,
        settings: DriveSettings,
    ) -> Result<Self, DriveStoreError> {
        Ok(Self {
            transfer: transfer(settings.transfer, blobs.can_presign())?,
            sql,
            blobs,
            platform,
            settings,
        })
    }

    fn expiry(&self, now: Timestamp) -> Timestamp {
        now.saturating_add(self.settings.link_lifetime.0)
            .unwrap_or(Timestamp::MAX)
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

    async fn sent(
        &self,
        account: &AccountId,
        upload: &StoredUpload,
        key: &BlobKey,
    ) -> Result<Vec<CompletedPart>, DriveError> {
        let recorded = self.sql.drive().recorded_parts(account, &upload.id).await?;
        let mut parts: Vec<CompletedPart> = if recorded.is_empty() && self.blobs.can_presign() {
            let parts_id = PartsId::new(upload.parts_id.clone());
            let sent = match self
                .blobs
                .sent_parts(key, &parts_id, self.platform.now())
                .await
            {
                Err(BlobError::NotFound) => Vec::new(),
                sent => sent.map_err(blob)?,
            };
            if sent.iter().map(|sent| sent.size).sum::<u64>() != upload.size {
                return Err(DriveError::UploadIncomplete);
            }
            sent.into_iter().map(|sent| sent.part).collect()
        } else {
            recorded
                .into_iter()
                .map(|(number, etag)| CompletedPart { number, etag })
                .collect()
        };
        parts.sort_by_key(|part| part.number);
        if !parts
            .iter()
            .map(|part| part.number)
            .eq(1..=upload.part_count)
        {
            return Err(DriveError::UploadIncomplete);
        }
        Ok(parts)
    }

    fn target(
        &self,
        key: &BlobKey,
        parts: &PartsId,
        count: u32,
        now: Timestamp,
    ) -> Result<UploadTarget, DriveError> {
        let expires_at = self.expiry(now);
        match self.transfer {
            Transfer::Links => Ok(UploadTarget::Parts {
                parts: (1..=count)
                    .map(|number| {
                        self.blobs
                            .presign_part(key, parts, number, expires_at, now)
                            .map(|url| PresignedPart { number, url })
                            .map_err(blob)
                    })
                    .collect::<Result<_, _>>()?,
                expires_at,
            }),
            Transfer::Relay => Ok(UploadTarget::Relay { part_count: count }),
        }
    }
}

#[async_trait]
impl Drive for StoredDrive {
    fn transfer(&self) -> Transfer {
        self.transfer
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
            total: self.settings.max_bytes,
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
        match self.transfer {
            Transfer::Relay => Ok(DownloadTarget::Relay),
            Transfer::Links => {
                let file = self.sql.drive().file(account, id).await?;
                let now = self.platform.now();
                let expires_at = self.expiry(now);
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
            .room(account, upload.size, self.settings.max_bytes)
            .await?;
        let now = self.platform.now();
        let id =
            UploadId::try_from(ids::uuid(self.platform.as_ref())?).map_err(BackendError::new)?;
        let key = BlobKey::file(account, &ids::uuid(self.platform.as_ref())?);
        let (part_size, part_count) =
            parts(upload.size, self.settings.part_size, self.blobs.limits())?;
        let parts_id = self.blobs.start_parts(&key).await.map_err(blob)?;
        let target = self.target(&key, &parts_id, part_count, now);
        let stored = StoredUpload {
            id: id.clone(),
            parent: upload.parent,
            name: upload.name,
            size: upload.size,
            media_type: upload.media_type,
            blob_key: key.as_str().to_owned(),
            part_size,
            part_count,
            parts_id: parts_id.as_str().to_owned(),
            created_at: now,
        };
        let started = match target {
            Ok(target) => self
                .sql
                .drive()
                .start_upload(account, &stored)
                .await
                .map(|()| target),
            Err(error) => Err(error),
        };
        match started {
            Ok(target) => {
                tracing::debug!(account = %account, upload = %id, bytes = stored.size, parts = part_count, "an upload was started");
                Ok(Upload {
                    id,
                    part_size,
                    target,
                })
            }
            Err(error) => {
                tracing::debug!(key = key.as_str(), error = %Chain(&error), "an upload's parts were aborted, its record refused");
                self.blobs
                    .abort_parts(&key, &parts_id)
                    .await
                    .map_err(blob)?;
                Err(error)
            }
        }
    }

    async fn write_part(
        &self,
        account: &AccountId,
        upload: &UploadId,
        number: u32,
        body: Body,
    ) -> Result<(), DriveError> {
        let stored = self.sql.drive().upload(account, upload).await?;
        let parts = PartsId::new(stored.parts_id);
        if number == 0 || number > stored.part_count {
            return Err(DriveError::UploadIncomplete);
        }
        let size = if number == stored.part_count {
            stored.size.saturating_sub(
                stored
                    .part_size
                    .saturating_mul(u64::from(stored.part_count - 1)),
            )
        } else {
            stored.part_size
        };
        let (body, count) = counted(body);
        let stored = self
            .blobs
            .put_part(&key(stored.blob_key)?, &parts, number, body, size)
            .await;
        count.check(size)?;
        let etag = stored.map_err(blob)?;
        tracing::debug!(account = %account, upload = %upload, part = number, bytes = size, "an upload part was written");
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
        let blob_key = key(stored.blob_key.clone())?;
        match arrived(self.blobs.as_ref(), &blob_key, stored.size).await {
            Err(DriveError::UploadIncomplete) => {
                let parts = self.sent(account, &stored, &blob_key).await?;
                self.blobs
                    .complete_parts(&blob_key, &PartsId::new(stored.parts_id.clone()), &parts)
                    .await
                    .map_err(blob)?;
                arrived(self.blobs.as_ref(), &blob_key, stored.size).await?;
            }
            outcome => outcome?,
        }
        let file = NewFile {
            id: ids::uuid(self.platform.as_ref())?,
            entry: EntryId::try_from(ids::uuid(self.platform.as_ref())?)
                .map_err(BackendError::new)?,
            limit: self.settings.max_bytes,
            now: self.platform.now(),
        };
        let completed = self
            .sql
            .drive()
            .complete_upload(account, upload, &file)
            .await;
        if matches!(completed, Err(DriveError::UploadNotFound)) {
            let ended = UnfinishedUpload {
                blob_key: blob_key.as_str().to_owned(),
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
