use std::ops::Range;

use async_trait::async_trait;
use bytes::Bytes;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use strum::{EnumString, IntoStaticStr};

use crate::address::{EmailAddress, HeaderText, Mailbox};
use crate::backend::BackendError;
use crate::body::{Blob, Body, MediaType};
use crate::bounded::Bounded;
use crate::checked::checked_string;
use crate::id::{AccountId, AttachmentId, MessageId, ThreadId, UploadId};
use crate::page::{Cursor, Limit, Page};
use crate::search::{SearchQuery, SearchText, search_rules};
use crate::upload::Upload;

mod parse;

pub use parse::{MAX_BODY_CHARS, ParseError, ParsedAttachment, ParsedMail, parse_mail};

pub const MAX_BATCH_IDS: usize = 1000;
pub const MAX_IDS_PAGE: usize = 1000;
pub const MAX_MESSAGE_ID_BYTES: usize = 998;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, IntoStaticStr, EnumString, Serialize, Deserialize,
)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case", ascii_case_insensitive)]
pub enum Folder {
    Inbox,
    Sent,
    Drafts,
    Archive,
    Spam,
    Trash,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "a Message-ID is <…> with no spaces or control characters, at most {MAX_MESSAGE_ID_BYTES} bytes"
)]
pub struct MessageIdHeaderError;

fn check_message_id_header(value: String) -> Result<String, MessageIdHeaderError> {
    let bytes = value.as_bytes();
    let last = bytes.len().saturating_sub(1);
    let well_formed = value.len() > 2
        && value.len() <= MAX_MESSAGE_ID_BYTES
        && bytes.iter().enumerate().all(|(index, &byte)| match index {
            0 => byte == b'<',
            i if i == last => byte == b'>',
            _ => byte.is_ascii_graphic() && byte != b'<' && byte != b'>',
        });
    if !well_formed {
        return Err(MessageIdHeaderError);
    }
    Ok(value)
}

checked_string!(
    MessageIdHeader,
    MessageIdHeaderError,
    check_message_id_header
);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeaderNameError {
    #[error("a header name cannot be empty")]
    Empty,
    #[error("a header name holds only visible ASCII characters other than a colon")]
    Character,
}

fn normalize_header_name(mut value: String) -> Result<String, HeaderNameError> {
    if value.is_empty() {
        return Err(HeaderNameError::Empty);
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_graphic() && byte != b':')
    {
        return Err(HeaderNameError::Character);
    }
    value.make_ascii_lowercase();
    Ok(value)
}

checked_string!(HeaderName, HeaderNameError, normalize_header_name);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageHeader {
    pub position: u32,
    pub name: HeaderName,
    pub name_range: Range<u32>,
    pub value: String,
    pub raw: Range<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvalidHeader {
    pub position: u32,
    pub name_range: Range<u32>,
    pub raw: Range<u32>,
    pub reason: HeaderNameError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeaderBlock {
    pub range: Range<u32>,
    pub headers: Vec<MessageHeader>,
    pub invalid: Vec<InvalidHeader>,
}

#[must_use]
pub fn offset(position: u32) -> usize {
    usize::try_from(position).unwrap_or(usize::MAX)
}

pub type MessageIds = Bounded<MessageId, 1, MAX_BATCH_IDS>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct StoredAttachment {
    pub id: AttachmentId,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub filename: Option<HeaderText>,
    pub media_type: MediaType,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub content_id: Option<HeaderText>,
    pub inline: bool,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct MessageHead {
    pub from: Mailbox,
    pub to: Vec<Mailbox>,
    pub subject: HeaderText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct MessageBody {
    pub cc: Vec<Mailbox>,
    pub bcc: Vec<Mailbox>,
    pub reply_to: Vec<Mailbox>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub html: Option<String>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub text: Option<String>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub in_reply_to: Option<MessageIdHeader>,
    pub references: Vec<MessageIdHeader>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Unsubscribe {
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub url: Option<String>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub mailto: Option<String>,
    pub one_click: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    Queued,
    Sent,
    Delivered,
    Deferred,
    Bounced,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Delivery {
    pub status: DeliveryStatus,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub detail: Option<String>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct MessageSummary {
    pub id: MessageId,
    pub thread: ThreadId,
    pub folder: Folder,
    #[serde(flatten)]
    pub head: MessageHead,
    pub snippet: String,
    pub date: Timestamp,
    pub read: bool,
    pub starred: bool,
    pub has_attachments: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Message {
    #[serde(flatten)]
    pub summary: MessageSummary,
    #[serde(flatten)]
    pub body: MessageBody,
    pub attachments: Vec<StoredAttachment>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub received_at: Option<Timestamp>,
    pub delivered_to: Vec<EmailAddress>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub message_id_header: Option<MessageIdHeader>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub unsubscribe: Option<Unsubscribe>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub delivery: Option<Delivery>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct DeletedMarker {
    pub date: Timestamp,
    pub deleted_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Thread {
    pub messages: Vec<Message>,
    pub deleted: Vec<DeletedMarker>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub folder: Folder,
    pub read: bool,
    pub starred: bool,
    pub received_at: Option<Timestamp>,
    pub delivered_to: Vec<EmailAddress>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub id: ThreadId,
    pub subject: HeaderText,
    pub snippet: String,
    pub participants: Vec<Mailbox>,
    pub latest_at: Timestamp,
    pub messages: u32,
    pub unread: u32,
    pub starred: bool,
    pub has_attachments: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub message_id_header: MessageIdHeader,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub id: Option<MessageId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageFolder {
    pub id: MessageId,
    pub folder: Folder,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flags {
    pub read: Option<bool>,
    pub starred: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoStaticStr, EnumString)]
#[strum(serialize_all = "snake_case", ascii_case_insensitive)]
pub enum MailState {
    Read,
    Unread,
    Starred,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailTerm {
    From(SearchText),
    To(SearchText),
    Cc(SearchText),
    DeliveredTo(SearchText),
    Subject(SearchText),
    Body(SearchText),
    Filename(SearchText),
    Folder(Folder),
    HasAttachment,
    Is(MailState),
    After(Date),
    Before(Date),
}

search_rules! {
    MailTerm;
    defaults: Subject, Body, From;
    "from" => text From,
    "to" => text To,
    "cc" => text Cc,
    "deliveredto" => text DeliveredTo,
    "subject" => text Subject,
    "body" => text Body,
    "filename" => text Filename,
    "folder" => checked Folder,
    "has" => words { "attachment" => HasAttachment },
    "is" => checked Is,
    "after" => date After,
    "before" => date Before,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct NewAttachmentUpload {
    pub filename: HeaderText,
    pub media_type: MediaType,
    pub size: u64,
}

#[derive(Debug)]
pub struct UploadedAttachment {
    pub filename: HeaderText,
    pub blob: Blob,
}

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error("no message has that id")]
    NotFound,
    #[error("no attachment has that id")]
    AttachmentNotFound,
    #[error("no upload has that id")]
    UploadNotFound,
    #[error("the upload is missing parts, or they do not match what was declared")]
    UploadIncomplete,
    #[error("the part holds {written} bytes where {expected} were declared")]
    PartSize { expected: u64, written: u64 },
    #[error("the file does not fit in a message the mail provider takes")]
    AttachmentTooLarge,
    #[error("the mail provider refused the message: {0}")]
    Rejected(String),
    #[error("the message could not be read: {reason}")]
    Unparsed {
        id: Option<MessageId>,
        reason: ParseError,
    },
    #[error(transparent)]
    Backend(#[from] BackendError),
}

#[async_trait]
pub trait Mail: Send + Sync {
    fn largest_message(&self) -> u64;
    async fn list(
        &self,
        account: &AccountId,
        folder: Folder,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<MessageSummary>, MailError>;
    async fn ids(
        &self,
        account: &AccountId,
        folder: Folder,
        cursor: Option<Cursor>,
    ) -> Result<Page<MessageId>, MailError>;
    async fn lookup(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageSummary>, MailError>;
    async fn unread(&self, account: &AccountId, folder: Folder) -> Result<u64, MailError>;
    async fn get(&self, account: &AccountId, id: &MessageId) -> Result<Message, MailError>;
    async fn threads(
        &self,
        account: &AccountId,
        folder: Folder,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<ThreadSummary>, MailError>;
    async fn thread(&self, account: &AccountId, id: &ThreadId) -> Result<Thread, MailError>;
    async fn search(
        &self,
        account: &AccountId,
        query: SearchQuery<MailTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<MessageSummary>, MailError>;
    async fn find_received(
        &self,
        account: &AccountId,
        header: &MessageIdHeader,
    ) -> Result<Option<MessageId>, MailError>;
    async fn find_by_provider_id(
        &self,
        account: &AccountId,
        provider_id: &str,
    ) -> Result<Option<MessageId>, MailError>;
    async fn headers(
        &self,
        account: &AccountId,
        id: &MessageId,
        names: &[HeaderName],
    ) -> Result<Vec<MessageHeader>, MailError>;
    async fn send(
        &self,
        account: &AccountId,
        raw: Bytes,
        copy: Placement,
        draft: Option<&MessageId>,
    ) -> Result<Sent, MailError>;
    async fn store(
        &self,
        account: &AccountId,
        raw: Bytes,
        placement: Placement,
        provider_id: Option<&str>,
    ) -> Result<MessageId, MailError>;
    async fn replace(
        &self,
        account: &AccountId,
        id: &MessageId,
        raw: Bytes,
        placement: Placement,
    ) -> Result<(), MailError>;
    async fn set_flags(
        &self,
        account: &AccountId,
        ids: &MessageIds,
        flags: Flags,
    ) -> Result<(), MailError>;
    async fn folders(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageFolder>, MailError>;
    async fn move_to(
        &self,
        account: &AccountId,
        ids: &MessageIds,
        folder: Folder,
    ) -> Result<Vec<MessageFolder>, MailError>;
    async fn empty_trash(
        &self,
        account: &AccountId,
        before: Timestamp,
    ) -> Result<Vec<MessageFolder>, MailError>;
    async fn delete(
        &self,
        account: &AccountId,
        ids: &MessageIds,
    ) -> Result<Vec<MessageFolder>, MailError>;
    async fn raw(&self, account: &AccountId, id: &MessageId) -> Result<Blob, MailError>;
    async fn attachment(
        &self,
        account: &AccountId,
        id: &MessageId,
        attachment: &AttachmentId,
    ) -> Result<Blob, MailError>;
    async fn start_upload(
        &self,
        account: &AccountId,
        upload: NewAttachmentUpload,
    ) -> Result<Upload, MailError>;
    async fn write_part(
        &self,
        account: &AccountId,
        upload: &UploadId,
        number: u32,
        body: Body,
    ) -> Result<(), MailError>;
    async fn complete_upload(
        &self,
        account: &AccountId,
        upload: &UploadId,
    ) -> Result<(), MailError>;
    async fn uploaded(
        &self,
        account: &AccountId,
        upload: &UploadId,
    ) -> Result<UploadedAttachment, MailError>;
    async fn delete_upload(&self, account: &AccountId, upload: &UploadId) -> Result<(), MailError>;
    async fn delete_uploads_before(
        &self,
        account: &AccountId,
        before: Timestamp,
    ) -> Result<(), MailError>;
    async fn add_delivered_to(
        &self,
        account: &AccountId,
        id: &MessageId,
        address: &EmailAddress,
    ) -> Result<(), MailError>;
    async fn record_delivery(
        &self,
        account: &AccountId,
        provider_id: &str,
        delivery: Delivery,
    ) -> Result<Option<MessageId>, MailError>;
    async fn assign_message_id(
        &self,
        account: &AccountId,
        id: &MessageId,
        assigned: &MessageIdHeader,
    ) -> Result<(), MailError>;
    async fn used(&self, account: &AccountId) -> Result<u64, MailError>;
    async fn purge(&self, account: &AccountId) -> Result<(), MailError>;
}

#[cfg(test)]
mod tests;
