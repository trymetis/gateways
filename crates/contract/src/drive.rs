use async_trait::async_trait;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use strum::{EnumString, IntoStaticStr};

use crate::backend::BackendError;
use crate::body::{Blob, Body, MediaType};
use crate::checked::checked_string;
use crate::edit::Edit;
use crate::id::{AccountId, EntryId, UploadId};
use crate::page::{Cursor, Limit, Page};
use crate::search::{SearchQuery, SearchText, search_rules};

pub const MAX_ENTRY_NAME_BYTES: usize = 255;
const MAX_EXTENSION_BYTES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EntryNameError {
    #[error("a name cannot be empty")]
    Empty,
    #[error("a name is at most {MAX_ENTRY_NAME_BYTES} bytes")]
    TooLong,
    #[error("a name cannot contain a slash or control characters")]
    Character,
    #[error("a name cannot be . or ..")]
    Dots,
}

fn check_entry_name(value: String) -> Result<String, EntryNameError> {
    if value.is_empty() {
        return Err(EntryNameError::Empty);
    }
    if value.len() > MAX_ENTRY_NAME_BYTES {
        return Err(EntryNameError::TooLong);
    }
    if value.chars().any(|c| c == '/' || c.is_control()) {
        return Err(EntryNameError::Character);
    }
    if value == "." || value == ".." {
        return Err(EntryNameError::Dots);
    }
    Ok(value)
}

checked_string!(EntryName, EntryNameError, check_entry_name);

impl EntryName {
    #[must_use]
    pub fn numbered(&self, kind: EntryKind, number: u32) -> Self {
        let name = self.as_str();
        let (stem, extension) = name
            .rfind('.')
            .filter(|_| kind == EntryKind::File)
            .and_then(|dot| name.split_at_checked(dot))
            .filter(|(stem, extension)| !stem.is_empty() && extension.len() <= MAX_EXTENSION_BYTES)
            .unwrap_or((name, ""));
        let ending = format!(" ({number}){extension}");
        let room = MAX_ENTRY_NAME_BYTES.saturating_sub(ending.len());
        let kept: String = stem
            .char_indices()
            .take_while(|(start, c)| start + c.len_utf8() <= room)
            .map(|(_, c)| c)
            .collect();
        Self(kept + &ending)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, IntoStaticStr, EnumString, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case", ascii_case_insensitive)]
pub enum EntryKind {
    File,
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: EntryId,
    pub name: EntryName,
    pub kind: EntryKind,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub parent: Option<EntryId>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub size: Option<u64>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub media_type: Option<MediaType>,
    pub created_at: Timestamp,
    pub modified_at: Timestamp,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub trashed_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatedEntry {
    pub entry: Entry,
    pub previous_parent: Option<EntryId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredEntry {
    pub entry: Entry,
    pub folders: Vec<Entry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoStaticStr, EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum Transfer {
    Links,
    Relay,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DownloadTarget {
    #[serde(rename_all = "camelCase")]
    Link {
        url: String,
        expires_at: Timestamp,
    },
    Relay,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct RequestHeader {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct PresignedPart {
    pub number: u32,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UploadTarget {
    #[serde(rename_all = "camelCase")]
    Single {
        url: String,
        headers: Vec<RequestHeader>,
        expires_at: Timestamp,
    },
    #[serde(rename_all = "camelCase")]
    Parts {
        parts: Vec<PresignedPart>,
        expires_at: Timestamp,
    },
    #[serde(rename_all = "camelCase")]
    Relay { part_count: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct NewUpload {
    pub parent: Option<EntryId>,
    pub name: EntryName,
    pub size: u64,
    #[serde(rename = "contentType")]
    pub media_type: MediaType,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    pub id: UploadId,
    pub part_size: u64,
    pub target: UploadTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct CompletedPart {
    pub number: u32,
    pub etag: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Quota {
    pub used: u64,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub total: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct EntryUpdate {
    pub name: Option<EntryName>,
    #[serde(default)]
    #[cfg_attr(feature = "utoipa", schema(value_type = Option<EntryId>))]
    pub parent: Edit<EntryId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveTerm {
    Name(SearchText),
    Type(EntryKind),
    Media(SearchText),
    In(EntryId),
    After(Date),
    Before(Date),
}

search_rules! {
    DriveTerm;
    defaults: Name;
    "name" => text Name,
    "type" => checked Type,
    "media" => text Media,
    "in" => checked In,
    "after" => date After,
    "before" => date Before,
}

#[derive(Debug, thiserror::Error)]
pub enum DriveError {
    #[error("no entry has that id")]
    NotFound,
    #[error("no upload has that id")]
    UploadNotFound,
    #[error("the folder already holds an entry with that name")]
    NameTaken,
    #[error("the entry or its folder is in the trash")]
    Trashed,
    #[error("the parent is not a folder")]
    NotAFolder,
    #[error("a folder cannot move into itself or its own subfolders")]
    Cycle,
    #[error("the drive has no room for the file; emptying its trash frees space")]
    QuotaExceeded,
    #[error("the upload is missing its file or parts, or they do not match what was declared")]
    UploadIncomplete,
    #[error("the part holds {written} bytes where {expected} were declared")]
    PartSize { expected: u64, written: u64 },
    #[error(transparent)]
    Backend(#[from] BackendError),
}

#[async_trait]
pub trait Drive: Send + Sync {
    fn transfer(&self) -> Transfer;
    async fn list(
        &self,
        account: &AccountId,
        parent: Option<&EntryId>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError>;
    async fn get(&self, account: &AccountId, id: &EntryId) -> Result<Entry, DriveError>;
    async fn quota(&self, account: &AccountId) -> Result<Quota, DriveError>;
    async fn search(
        &self,
        account: &AccountId,
        query: SearchQuery<DriveTerm>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError>;
    async fn create_folder(
        &self,
        account: &AccountId,
        parent: Option<&EntryId>,
        name: EntryName,
    ) -> Result<Entry, DriveError>;
    async fn update(
        &self,
        account: &AccountId,
        id: &EntryId,
        update: EntryUpdate,
    ) -> Result<UpdatedEntry, DriveError>;
    async fn copy(
        &self,
        account: &AccountId,
        id: &EntryId,
        parent: Option<&EntryId>,
        name: Option<EntryName>,
    ) -> Result<Entry, DriveError>;
    async fn delete(&self, account: &AccountId, id: &EntryId) -> Result<Entry, DriveError>;
    async fn trashed(
        &self,
        account: &AccountId,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Entry>, DriveError>;
    async fn trash(&self, account: &AccountId, id: &EntryId) -> Result<Entry, DriveError>;
    async fn restore(
        &self,
        account: &AccountId,
        id: &EntryId,
        place: EntryUpdate,
    ) -> Result<RestoredEntry, DriveError>;
    async fn empty_trash(
        &self,
        account: &AccountId,
        before: Option<Timestamp>,
    ) -> Result<(), DriveError>;
    async fn download(
        &self,
        account: &AccountId,
        id: &EntryId,
    ) -> Result<DownloadTarget, DriveError>;
    async fn read(&self, account: &AccountId, id: &EntryId) -> Result<Blob, DriveError>;
    async fn start_upload(
        &self,
        account: &AccountId,
        upload: NewUpload,
    ) -> Result<Upload, DriveError>;
    async fn write_part(
        &self,
        account: &AccountId,
        upload: &UploadId,
        number: u32,
        body: Body,
    ) -> Result<CompletedPart, DriveError>;
    async fn complete_upload(
        &self,
        account: &AccountId,
        upload: &UploadId,
        parts: Vec<CompletedPart>,
    ) -> Result<Entry, DriveError>;
    async fn purge(&self, account: &AccountId) -> Result<(), DriveError>;
}

#[cfg(test)]
mod tests;
