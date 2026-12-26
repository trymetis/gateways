use metis_gateway_macros::DebugCustom;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use futures_util::StreamExt;
use jiff::Timestamp;
use metis_gateway_blob::{BlobKey, BlobStore};
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::body::{Blob, Body, BodyError, MediaType};
use metis_gateway_contract::id::{AccountId, AttachmentId, MessageId, ThreadId};
use metis_gateway_contract::mail::{
    Delivery, Flags, Folder, HeaderName, Mail, MailError, MailTerm, Message, MessageFolder,
    MessageHeader, MessageIdHeader, MessageIds, MessageSummary, ParseError, ParsedMail, Placement,
    Sent, Thread, ThreadSummary, offset, parse_mail,
};
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::platform::Platform;
use metis_gateway_contract::search::SearchQuery;
use metis_gateway_db::{DeletedMessage, NewMail, Sql};

use crate::ids;

const RAW_MEDIA_TYPE: &str = "message/rfc822";
const MESSAGE_ID: &str = "message-id";
const BLIND_COPY: &str = "bcc";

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
    platform: Arc<dyn Platform>,
    sender: Arc<dyn Sender>,
}

impl StoredMail {
    #[must_use]
    pub fn new(
        sql: Sql,
        blobs: Arc<dyn BlobStore>,
        platform: Arc<dyn Platform>,
        sender: Arc<dyn Sender>,
    ) -> Self {
        Self {
            sql,
            blobs,
            platform,
            sender,
        }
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

    async fn used(&self, account: &AccountId) -> Result<u64, MailError> {
        self.sql.mail().used(account).await
    }

    async fn purge(&self, account: &AccountId) -> Result<(), MailError> {
        let keys = self.sql.mail().purge(account).await?;
        self.forget(keys).await
    }
}

#[cfg(test)]
mod tests;
