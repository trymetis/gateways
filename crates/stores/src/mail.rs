use metis_gateway_macros::DebugCustom;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use futures_util::StreamExt;
use jiff::Timestamp;
use metis_gateway_blob::{BlobKey, BlobStore, PartsId};
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::body::{Blob, Body, BodyError, MediaType};
use metis_gateway_contract::id::{AccountId, AttachmentId, MessageId, ThreadId, UploadId};
use metis_gateway_contract::mail::{
    Delivery, Flags, Folder, HeaderName, Mail, MailError, MailTerm, Message, MessageFolder,
    MessageHeader, MessageIdHeader, MessageIds, MessageSummary, NewAttachmentUpload, ParseError,
    ParsedMail, Placement, Sent, Thread, ThreadSummary, UploadedAttachment, offset, parse_mail,
};
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::platform::Platform;
use metis_gateway_contract::search::SearchQuery;
use metis_gateway_contract::upload::Upload;
use metis_gateway_db::{AttachmentUpload, DeletedMessage, NewMail, Sql, UnfinishedUpload};

use crate::ids;
use crate::uploads::{Parts, PartsError, Uploads};

const RAW_MEDIA_TYPE: &str = "message/rfc822";
const MESSAGE_ID: &str = "message-id";
const BLIND_COPY: &str = "bcc";
const ENCODED_LINE_HOLDS: u64 = 57;
const ENCODED_LINE: u64 = 78;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub provider_id: String,
    pub message_id: Option<MessageIdHeader>,
}

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("the mail provider refused the message: {0}")]
    Rejected(String),
    #[error(transparent)]
    Backend(#[from] BackendError),
}

#[async_trait]
pub trait Sender: Send + Sync {
    fn largest_message(&self) -> u64;
    async fn send(&self, account: &AccountId, raw: &Bytes) -> Result<Receipt, SendError>;
}

#[must_use]
pub fn without_blind_copies(raw: &[u8], mail: &ParsedMail) -> Vec<u8> {
    let mut removed: Vec<(usize, usize)> = mail
        .header_block
        .headers
        .iter()
        .filter(|header| header.name.as_str().eq_ignore_ascii_case(BLIND_COPY))
        .map(|header| (offset(header.name_range.start), offset(header.raw.end)))
        .collect();
    removed.sort_unstable();
    let mut kept = Vec::with_capacity(raw.len());
    let mut from = 0;
    for (start, end) in removed {
        kept.extend_from_slice(raw.get(from..start).unwrap_or_default());
        from = end.max(from);
    }
    kept.extend_from_slice(raw.get(from..).unwrap_or_default());
    kept
}

#[derive(Debug, thiserror::Error)]
pub enum MailStoreError {
    #[error("the message carries no Message-ID")]
    NoMessageId,
    #[error("the stored message no longer holds attachment {0}")]
    Attachment(String),
    #[error("the stored message cannot be parsed again")]
    Reparse(#[source] ParseError),
}

impl From<MailStoreError> for MailError {
    fn from(error: MailStoreError) -> Self {
        Self::Backend(BackendError::new(error))
    }
}

impl From<PartsError> for MailError {
    fn from(error: PartsError) -> Self {
        match error {
            PartsError::Incomplete => Self::UploadIncomplete,
            PartsError::Size { expected, written } => Self::PartSize { expected, written },
            PartsError::Backend(error) => Self::Backend(error),
        }
    }
}

const fn encoded(size: u64) -> u64 {
    size.div_ceil(ENCODED_LINE_HOLDS)
        .saturating_mul(ENCODED_LINE)
}

fn parts_of(upload: &AttachmentUpload) -> Result<Parts, BackendError> {
    Ok(Parts {
        key: BlobKey::try_from(upload.blob_key.clone()).map_err(BackendError::new)?,
        id: PartsId::new(upload.parts_id.clone()),
        size: upload.size,
        part_size: upload.part_size,
        count: upload.part_count,
    })
}

fn body(bytes: Bytes) -> Body {
    Box::pin(futures_util::stream::once(std::future::ready(Ok(bytes))))
}

async fn collect(mut body: Body) -> Result<Bytes, BodyError> {
    let mut joined = BytesMut::new();
    while let Some(chunk) = body.next().await {
        joined.extend_from_slice(&chunk?);
    }
    Ok(joined.freeze())
}

fn size(bytes: &Bytes) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

fn with_message_id(raw: &Bytes, mail: &ParsedMail, assigned: &MessageIdHeader) -> Bytes {
    let Some(found) = mail
        .header_block
        .headers
        .iter()
        .find(|header| header.name.as_str().eq_ignore_ascii_case(MESSAGE_ID))
    else {
        return raw.clone();
    };
    let (start, end) = (offset(found.raw.start), offset(found.raw.end));
    let ending: &[u8] = if raw.get(..end).is_some_and(|value| value.ends_with(b"\r\n")) {
        b"\r\n"
    } else {
        b"\n"
    };
    let mut rewritten = BytesMut::with_capacity(raw.len() + assigned.as_str().len());
    rewritten.extend_from_slice(raw.get(..start).unwrap_or_default());
    rewritten.extend_from_slice(b" ");
    rewritten.extend_from_slice(assigned.as_str().as_bytes());
    rewritten.extend_from_slice(ending);
    rewritten.extend_from_slice(raw.get(end..).unwrap_or_default());
    rewritten.freeze()
}

fn parsed(raw: &Bytes) -> Result<ParsedMail, MailError> {
    parse_mail(raw).map_err(|reason| MailError::Unparsed { id: None, reason })
}

#[derive(Clone, DebugCustom)]
#[debug(name_only)]
pub struct StoredMail {
    sql: Sql,
    blobs: Arc<dyn BlobStore>,
    uploads: Uploads,
    platform: Arc<dyn Platform>,
    sender: Arc<dyn Sender>,
}

impl StoredMail {
    #[must_use]
    pub fn new(
        sql: Sql,
        uploads: Uploads,
        platform: Arc<dyn Platform>,
        sender: Arc<dyn Sender>,
    ) -> Self {
        Self {
            sql,
            blobs: uploads.blobs(),
            uploads,
            platform,
            sender,
        }
    }

    async fn end_uploads(&self, ended: Vec<UnfinishedUpload>) -> Result<(), MailError> {
        let mut keys = Vec::with_capacity(ended.len());
        for upload in ended {
            let key = BlobKey::try_from(upload.blob_key).map_err(BackendError::new)?;
            self.blobs
                .abort_parts(&key, &PartsId::new(upload.parts_id))
                .await
                .map_err(BackendError::new)?;
            keys.push(key);
        }
        self.blobs.delete(&keys).await.map_err(BackendError::new)?;
        Ok(())
    }

    async fn put(&self, account: &AccountId, raw: &Bytes) -> Result<BlobKey, MailError> {
        let key = BlobKey::message(account, &ids::uuid(self.platform.as_ref())?);
        self.blobs
            .put(&key, body(raw.clone()), size(raw))
            .await
            .map_err(BackendError::new)?;
        tracing::debug!(
            key = key.as_str(),
            bytes = raw.len(),
            "a message file was written"
        );
        Ok(key)
    }

    async fn keep(
        &self,
        account: &AccountId,
        id: &MessageId,
        raw: &Bytes,
        mail: &ParsedMail,
        placement: &Placement,
        provider_id: Option<&str>,
    ) -> Result<(), MailError> {
        let thread =
            ThreadId::try_from(ids::uuid(self.platform.as_ref())?).map_err(BackendError::new)?;
        let key = self.put(account, raw).await?;
        let stored = self
            .sql
            .mail()
            .store(
                account,
                id,
                &thread,
                NewMail {
                    parsed: mail,
                    placement,
                    raw_key: key.as_str(),
                    raw_size: size(raw),
                    provider_id,
                    filed_at: self.platform.now(),
                },
            )
            .await;
        if let Err(error) = stored {
            tracing::debug!(key = key.as_str(), error = %Chain(&error), "a message file was removed, its record refused");
            self.blobs.delete(&[key]).await.map_err(BackendError::new)?;
            return Err(error);
        }
        Ok(())
    }

    async fn swap(
        &self,
        account: &AccountId,
        id: &MessageId,
        raw: &Bytes,
        mail: &ParsedMail,
        placement: &Placement,
        provider_id: Option<&str>,
    ) -> Result<(), MailError> {
        let key = self.put(account, raw).await?;
        let replaced = self
            .sql
            .mail()
            .replace(
                account,
                id,
                NewMail {
                    parsed: mail,
                    placement,
                    raw_key: key.as_str(),
                    raw_size: size(raw),
                    provider_id,
                    filed_at: self.platform.now(),
                },
            )
            .await;
        match replaced {
            Ok(previous) => self.forget(vec![previous]).await,
            Err(error) => {
                tracing::debug!(key = key.as_str(), error = %Chain(&error), "a message file was removed, its record refused");
                self.blobs.delete(&[key]).await.map_err(BackendError::new)?;
                Err(error)
            }
        }
    }

    async fn keep_sent(
        &self,
        account: &AccountId,
        raw: &Bytes,
        mail: ParsedMail,
        receipt: &Receipt,
        copy: &Placement,
        draft: Option<&MessageId>,
    ) -> Result<MessageId, MailError> {
        let (raw, mail) = match &receipt.message_id {
            Some(assigned) if mail.message_id_header.as_ref() != Some(assigned) => {
                let raw = with_message_id(raw, &mail, assigned);
                let mail = parsed(&raw)?;
                (raw, mail)
            }
            _ => (raw.clone(), mail),
        };
        let provider_id = Some(receipt.provider_id.as_str());
        if let Some(draft) = draft {
            self.swap(account, draft, &raw, &mail, copy, provider_id)
                .await?;
            return Ok(draft.clone());
        }
        let id =
            MessageId::try_from(ids::uuid(self.platform.as_ref())?).map_err(BackendError::new)?;
        self.keep(account, &id, &raw, &mail, copy, provider_id)
            .await?;
        Ok(id)
    }

    async fn forget_deleted(
        &self,
        deleted: Vec<DeletedMessage>,
    ) -> Result<Vec<MessageFolder>, MailError> {
        self.forget(deleted.iter().map(|gone| gone.raw_key.clone()).collect())
            .await?;
        Ok(deleted
            .into_iter()
            .map(|gone| MessageFolder {
                id: gone.id,
                folder: gone.folder,
            })
            .collect())
    }

    async fn forget(&self, keys: Vec<String>) -> Result<(), MailError> {
        let keys = keys
            .into_iter()
            .map(BlobKey::try_from)
            .collect::<Result<Vec<_>, _>>()
            .map_err(BackendError::new)?;
        self.blobs.delete(&keys).await.map_err(BackendError::new)?;
        tracing::debug!(files = keys.len(), "message files were deleted");
        Ok(())
    }

    async fn read(&self, key: String) -> Result<(Body, u64), MailError> {
        let key = BlobKey::try_from(key).map_err(BackendError::new)?;
        let stored = self.blobs.get(&key).await.map_err(BackendError::new)?;
        tracing::debug!(
            key = key.as_str(),
            bytes = stored.size,
            "a message file was read"
        );
        Ok((stored.body, stored.size))
    }
}

#[async_trait]
impl Mail for StoredMail {
    fn largest_message(&self) -> u64 {
        self.sender.largest_message()
    }

    async fn list(
        &self,
        account: &AccountId,
        folder: Folder,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<MessageSummary>, MailError> {
        self.sql.mail().list(account, folder, cursor, limit).await
    }

    async fn ids(
        &self,
        account: &AccountId,
        folder: Folder,
        cursor: Option<Cursor>,
    ) -> Result<Page<MessageId>, MailError> {
        self.sql.mail().ids(account, folder, cursor).await
    }

    async fn lookup(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageSummary>, MailError> {
        self.sql.mail().lookup(account, ids).await
    }

    async fn unread(&self, account: &AccountId, folder: Folder) -> Result<u64, MailError> {
        self.sql.mail().unread(account, folder).await
    }

    async fn get(&self, account: &AccountId, id: &MessageId) -> Result<Message, MailError> {
        self.sql.mail().get(account, id).await
    }

    async fn threads(
        &self,
        account: &AccountId,
        folder: Folder,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<ThreadSummary>, MailError> {
        self.sql
            .mail()
            .threads(account, folder, cursor, limit)
            .await
    }

    async fn thread(&self, account: &AccountId, id: &ThreadId) -> Result<Thread, MailError> {
        self.sql.mail().thread(account, id).await
    }

    async fn search(
        &self,
        account: &AccountId,
        query: SearchQuery<MailTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<MessageSummary>, MailError> {
        self.sql.mail().search(account, &query, cursor, limit).await
    }

    async fn find_received(
        &self,
        account: &AccountId,
        header: &MessageIdHeader,
    ) -> Result<Option<MessageId>, MailError> {
        self.sql.mail().find_received(account, header).await
    }

    async fn find_by_provider_id(
        &self,
        account: &AccountId,
        provider_id: &str,
    ) -> Result<Option<MessageId>, MailError> {
        self.sql
            .mail()
            .find_by_provider_id(account, provider_id)
            .await
    }

    async fn headers(
        &self,
        account: &AccountId,
        id: &MessageId,
        names: &[HeaderName],
    ) -> Result<Vec<MessageHeader>, MailError> {
        self.sql.mail().headers(account, id, names).await
    }

    async fn send(
        &self,
        account: &AccountId,
        raw: Bytes,
        copy: Placement,
        draft: Option<&MessageId>,
    ) -> Result<Sent, MailError> {
        let mail = parsed(&raw)?;
        let header = mail
            .message_id_header
            .clone()
            .ok_or(MailStoreError::NoMessageId)?;
        tracing::debug!(account = %account, bytes = raw.len(), "a message is being sent");
        let receipt = self
            .sender
            .send(account, &raw)
            .await
            .map_err(|error| match error {
                SendError::Rejected(reason) => MailError::Rejected(reason),
                SendError::Backend(error) => MailError::Backend(error),
            })?;
        tracing::info!(account = %account, provider_id = %receipt.provider_id, "a message was sent");
        let header = receipt.message_id.clone().unwrap_or(header);
        let id = match self
            .keep_sent(account, &raw, mail, &receipt, &copy, draft)
            .await
        {
            Ok(id) => Some(id),
            Err(error) => {
                tracing::error!(account = %account, error = %Chain(&error), "a sent message could not be kept");
                None
            }
        };
        Ok(Sent {
            message_id_header: header,
            id,
        })
    }

    async fn store(
        &self,
        account: &AccountId,
        raw: Bytes,
        placement: Placement,
        provider_id: Option<&str>,
    ) -> Result<MessageId, MailError> {
        let mail = parsed(&raw)?;
        let id =
            MessageId::try_from(ids::uuid(self.platform.as_ref())?).map_err(BackendError::new)?;
        self.keep(account, &id, &raw, &mail, &placement, provider_id)
            .await?;
        Ok(id)
    }

    async fn replace(
        &self,
        account: &AccountId,
        id: &MessageId,
        raw: Bytes,
        placement: Placement,
    ) -> Result<(), MailError> {
        let mail = parsed(&raw)?;
        self.swap(account, id, &raw, &mail, &placement, None).await
    }

    async fn set_flags(
        &self,
        account: &AccountId,
        ids: &MessageIds,
        flags: Flags,
    ) -> Result<(), MailError> {
        self.sql.mail().set_flags(account, ids, flags).await
    }

    async fn folders(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageFolder>, MailError> {
        self.sql.mail().folders(account, ids).await
    }

    async fn move_to(
        &self,
        account: &AccountId,
        ids: &MessageIds,
        folder: Folder,
    ) -> Result<Vec<MessageFolder>, MailError> {
        self.sql
            .mail()
            .move_to(account, ids, folder, self.platform.now())
            .await
    }

    async fn empty_trash(
        &self,
        account: &AccountId,
        before: Timestamp,
    ) -> Result<Vec<MessageFolder>, MailError> {
        let deleted = self
            .sql
            .mail()
            .empty_trash(account, before, Limit::default(), self.platform.now())
            .await?;
        self.forget_deleted(deleted).await
    }

    async fn delete(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageFolder>, MailError> {
        let deleted = self
            .sql
            .mail()
            .delete(account, ids, self.platform.now())
            .await?;
        self.forget_deleted(deleted).await
    }

    async fn raw(&self, account: &AccountId, id: &MessageId) -> Result<Blob, MailError> {
        let key = self.sql.mail().raw(account, id).await?;
        let (body, size) = self.read(key).await?;
        Ok(Blob {
            media_type: MediaType::try_from(RAW_MEDIA_TYPE.to_owned())
                .map_err(BackendError::new)?,
            size: Some(size),
            body,
        })
    }

    async fn attachment(
        &self,
        account: &AccountId,
        id: &MessageId,
        attachment: &AttachmentId,
    ) -> Result<Blob, MailError> {
        let (stored, key) = self.sql.mail().attachment(account, id, attachment).await?;
        let (content, _) = self.read(key).await?;
        let raw = collect(content).await.map_err(BackendError::new)?;
        let mail = parse_mail(&raw).map_err(MailStoreError::Reparse)?;
        let bytes = attachment
            .as_str()
            .parse::<usize>()
            .ok()
            .and_then(|position| position.checked_sub(1))
            .and_then(|index| mail.attachments.into_iter().nth(index))
            .map(|found| found.bytes)
            .ok_or_else(|| MailStoreError::Attachment(attachment.to_string()))?;
        Ok(Blob {
            media_type: stored.media_type,
            size: Some(size(&bytes)),
            body: body(bytes),
        })
    }

    async fn start_upload(
        &self,
        account: &AccountId,
        upload: NewAttachmentUpload,
    ) -> Result<Upload, MailError> {
        if encoded(upload.size) > self.sender.largest_message() {
            return Err(MailError::AttachmentTooLarge);
        }
        let platform = self.platform.as_ref();
        let now = platform.now();
        let id = UploadId::try_from(ids::uuid(platform)?).map_err(BackendError::new)?;
        let key = BlobKey::message(account, &ids::uuid(platform)?);
        let (parts, target) = self.uploads.start(key, upload.size, now).await?;
        let stored = AttachmentUpload {
            filename: upload.filename,
            media_type: upload.media_type,
            size: upload.size,
            blob_key: parts.key.as_str().to_owned(),
            parts_id: parts.id.as_str().to_owned(),
            part_size: parts.part_size,
            part_count: parts.count,
            completed: false,
        };
        let started = self
            .sql
            .mail()
            .start_upload(account, &id, &stored, now)
            .await;
        if let Err(error) = started {
            self.blobs
                .abort_parts(&parts.key, &parts.id)
                .await
                .map_err(BackendError::new)?;
            return Err(error);
        }
        tracing::debug!(account = %account, upload = %id, bytes = stored.size, parts = parts.count, "an attachment upload was started");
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
    ) -> Result<(), MailError> {
        let stored = self.sql.mail().upload(account, upload).await?;
        if stored.completed {
            return Err(MailError::UploadNotFound);
        }
        let etag = self
            .uploads
            .write(&parts_of(&stored)?, number, body)
            .await?;
        self.sql
            .mail()
            .record_part(account, upload, number, &etag)
            .await
    }

    async fn complete_upload(
        &self,
        account: &AccountId,
        upload: &UploadId,
    ) -> Result<(), MailError> {
        let stored = self.sql.mail().upload(account, upload).await?;
        let now = self.platform.now();
        let recorded = self.sql.mail().recorded_parts(account, upload).await?;
        self.uploads
            .finish(&parts_of(&stored)?, recorded, now)
            .await?;
        let completed = self.sql.mail().complete_upload(account, upload, now).await;
        if matches!(completed, Err(MailError::UploadNotFound)) {
            self.end_uploads(vec![UnfinishedUpload {
                blob_key: stored.blob_key,
                parts_id: stored.parts_id,
            }])
            .await?;
        }
        completed?;
        tracing::debug!(account = %account, upload = %upload, "an attachment was uploaded");
        Ok(())
    }

    async fn uploaded(
        &self,
        account: &AccountId,
        upload: &UploadId,
    ) -> Result<UploadedAttachment, MailError> {
        let stored = self.sql.mail().upload(account, upload).await?;
        if !stored.completed {
            return Err(MailError::UploadIncomplete);
        }
        let now = self.platform.now();
        self.sql.mail().use_upload(account, upload, now).await?;
        let key = BlobKey::try_from(stored.blob_key).map_err(BackendError::new)?;
        let found = self.blobs.get(&key).await.map_err(BackendError::new)?;
        Ok(UploadedAttachment {
            filename: stored.filename,
            blob: Blob {
                media_type: stored.media_type,
                size: Some(found.size),
                body: found.body,
            },
        })
    }

    async fn delete_upload(&self, account: &AccountId, upload: &UploadId) -> Result<(), MailError> {
        let ended = self.sql.mail().delete_upload(account, upload).await?;
        self.end_uploads(ended).await
    }

    async fn delete_uploads_before(
        &self,
        account: &AccountId,
        before: Timestamp,
    ) -> Result<(), MailError> {
        let ended = self
            .sql
            .mail()
            .delete_uploads_before(account, before)
            .await?;
        self.end_uploads(ended).await
    }

    async fn add_delivered_to(
        &self,
        account: &AccountId,
        id: &MessageId,
        address: &EmailAddress,
    ) -> Result<(), MailError> {
        self.sql.mail().add_delivered_to(account, id, address).await
    }

    async fn record_delivery(
        &self,
        account: &AccountId,
        provider_id: &str,
        delivery: Delivery,
    ) -> Result<Option<MessageId>, MailError> {
        self.sql
            .mail()
            .record_delivery(account, provider_id, &delivery)
            .await
    }

    async fn assign_message_id(
        &self,
        account: &AccountId,
        id: &MessageId,
        assigned: &MessageIdHeader,
    ) -> Result<(), MailError> {
        if self.get(account, id).await?.message_id_header.as_ref() == Some(assigned) {
            return Ok(());
        }
        let previous = self.sql.mail().raw(account, id).await?;
        let (content, _) = self.read(previous.clone()).await?;
        let built = collect(content).await.map_err(BackendError::new)?;
        let raw = with_message_id(&built, &parsed(&built)?, assigned);
        let mail = parsed(&raw)?;
        let key = self.put(account, &raw).await?;
        let written = self
            .sql
            .mail()
            .assign_message_id(account, id, &previous, &mail, key.as_str(), size(&raw))
            .await;
        match written {
            Ok(true) => {
                tracing::info!(account = %account, mail = %id, "a sent message took its provider's Message-ID");
                self.forget(vec![previous]).await
            }
            unwritten => {
                self.blobs.delete(&[key]).await.map_err(BackendError::new)?;
                unwritten.map(|_| ())
            }
        }
    }

    async fn used(&self, account: &AccountId) -> Result<u64, MailError> {
        self.sql.mail().used(account).await
    }

    async fn purge(&self, account: &AccountId) -> Result<(), MailError> {
        let uploads = self.sql.mail().purge_uploads(account).await?;
        self.end_uploads(uploads).await?;
        let keys = self.sql.mail().purge(account).await?;
        self.forget(keys).await
    }
}

#[cfg(test)]
mod tests;
