use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Json;
use axum::body::Body as HttpBody;
use axum::extract::State;
use axum::http::header::CONTENT_LENGTH;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use futures_util::StreamExt;
use jiff::Timestamp;
use metis_gateway_contract::body::{Body, BodyError, MediaType};
use metis_gateway_contract::calendar::TimeZoneName;
use metis_gateway_contract::change::{Change, ItemChange, LocatedKind};
use metis_gateway_contract::drive::{
    CompletedPart, DownloadTarget, Drive, DriveTerm, Entry, EntryKind, EntryName, EntryUpdate,
    NewUpload, UploadTarget,
};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, EntryId, UploadId};
use metis_gateway_contract::search::parse_search;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::Account;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{Field, JsonBody, OptionalBody, Params, Segments, checked, parsed};
use crate::gateway::Gateway;
use crate::mail::{SearchRequest, streamed};
use crate::notify;
use crate::wire::{PageParams, list, next, page_of};

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum EntryKindName {
    File,
    Folder,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EntryView {
    pub id: String,
    pub name: String,
    pub kind: EntryKindName,
    pub parent: Option<String>,
    pub size: Option<u64>,
    pub media_type: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub modified_at: Timestamp,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub trashed_at: Option<Timestamp>,
}

impl From<&Entry> for EntryView {
    fn from(entry: &Entry) -> Self {
        Self {
            id: entry.id.to_string(),
            name: entry.name.to_string(),
            kind: match entry.kind {
                EntryKind::File => EntryKindName::File,
                EntryKind::Folder => EntryKindName::Folder,
            },
            parent: entry.parent.as_ref().map(ToString::to_string),
            size: entry.size,
            media_type: entry.media_type.as_ref().map(ToString::to_string),
            created_at: entry.created_at,
            modified_at: entry.modified_at,
            trashed_at: entry.trashed_at,
        }
    }
}

list!(EntryList, EntryView);

const fn entry_change(id: EntryId, kind: LocatedKind<Option<EntryId>>, at: Timestamp) -> Change {
    Change::Drive(ItemChange { id, kind, at })
}

async fn record(
    gateway: &Arc<Gateway>,
    account: &AccountId,
    change: Change,
) -> Result<(), ApiError> {
    notify::record(gateway, account, vec![change]).await
}

fn update_of(patch: EntryPatch) -> Result<EntryUpdate, ApiError> {
    Ok(EntryUpdate {
        name: patch.name.map(|name| checked("name", name)).transpose()?,
        parent: match patch.parent {
            Field::Missing => Edit::Keep,
            Field::Null => Edit::Clear,
            Field::Value(parent) => Edit::Set(parsed("parent", &parent)?),
        },
    })
}

fn parent_of(value: Option<String>) -> Result<Option<EntryId>, ApiError> {
    value.map(|parent| parsed("parent", &parent)).transpose()
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EntriesParams {
    parent: Option<String>,
    cursor: Option<String>,
    limit: Option<u16>,
}

#[utoipa::path(
    get,
    path = "/v2/drive/entries",
    params(EntriesParams),
    responses((status = 200, description = "One page of a folder; no parent is the root, and a folder in the trash lists what it held", body = EntryList)),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn list_entries(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Params(params): Params<EntriesParams>,
) -> Result<Json<EntryList>, ApiError> {
    let parent = parent_of(params.parent)?;
    let (cursor, limit) = page_of(params.cursor, params.limit)?;
    let page = store.list(&account, parent.as_ref(), cursor, limit).await?;
    Ok(Json(EntryList {
        items: page.items.iter().map(EntryView::from).collect(),
        next: next(page.next),
    }))
}

#[utoipa::path(
    get,
    path = "/v2/drive/entries/{id}",
    params(("id" = String, Path, description = "The entry's id")),
    responses(
        (status = 200, description = "The entry", body = EntryView),
        (status = 404, description = "No entry has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn get_entry(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<Json<EntryView>, ApiError> {
    let id: EntryId = parsed("id", &id)?;
    let entry = store.get(&account, &id).await?;
    Ok(Json(EntryView::from(&entry)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewFolder {
    parent: Option<String>,
    name: String,
}

#[utoipa::path(
    post,
    path = "/v2/drive/folders",
    request_body = NewFolder,
    responses(
        (status = 201, description = "The new folder", body = EntryView),
        (status = 409, description = "The name is taken, or the parent is in the trash or not a folder", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn create_folder(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    JsonBody(body): JsonBody<NewFolder>,
) -> Result<(StatusCode, Json<EntryView>), ApiError> {
    let parent = parent_of(body.parent)?;
    let name: EntryName = checked("name", body.name)?;
    let entry = store.create_folder(&account, parent.as_ref(), name).await?;
    let now = gateway.platform.now();
    record(
        &gateway,
        &account,
        entry_change(
            entry.id.clone(),
            LocatedKind::Created(entry.parent.clone()),
            now,
        ),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(EntryView::from(&entry))))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct EntryPatch {
    name: Option<String>,
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    parent: Field<String>,
}

#[utoipa::path(
    patch,
    path = "/v2/drive/entries/{id}",
    params(("id" = String, Path, description = "The entry's id")),
    request_body = EntryPatch,
    responses(
        (status = 200, description = "The entry after the rename or move", body = EntryView),
        (status = 404, description = "No entry has that id", body = ErrorBody),
        (status = 409, description = "The name is taken, the move would form a cycle, or the entry or its new parent is in the trash", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn patch_entry(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<String>,
    JsonBody(patch): JsonBody<EntryPatch>,
) -> Result<Json<EntryView>, ApiError> {
    let id: EntryId = parsed("id", &id)?;
    let update = update_of(patch)?;
    let updated = store.update(&account, &id, update).await?;
    let now = gateway.platform.now();
    record(
        &gateway,
        &account,
        entry_change(
            updated.entry.id.clone(),
            LocatedKind::Updated {
                location: updated.entry.parent.clone(),
                previous: updated.previous_parent,
            },
            now,
        ),
    )
    .await?;
    Ok(Json(EntryView::from(&updated.entry)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CopyRequest {
    parent: Option<String>,
    name: Option<String>,
}

#[utoipa::path(
    post,
    path = "/v2/drive/entries/{id}/copy",
    params(("id" = String, Path, description = "The entry's id")),
    request_body = CopyRequest,
    responses(
        (status = 201, description = "The copy, pointing at the same stored file", body = EntryView),
        (status = 404, description = "No entry has that id", body = ErrorBody),
        (status = 409, description = "The name is taken, or the entry or the parent is in the trash", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn copy_entry(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<String>,
    JsonBody(body): JsonBody<CopyRequest>,
) -> Result<(StatusCode, Json<EntryView>), ApiError> {
    let id: EntryId = parsed("id", &id)?;
    let parent = parent_of(body.parent)?;
    let name = body.name.map(|name| checked("name", name)).transpose()?;
    let entry = store.copy(&account, &id, parent.as_ref(), name).await?;
    let now = gateway.platform.now();
    record(
        &gateway,
        &account,
        entry_change(
            entry.id.clone(),
            LocatedKind::Created(entry.parent.clone()),
            now,
        ),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(EntryView::from(&entry))))
}

#[utoipa::path(
    delete,
    path = "/v2/drive/entries/{id}",
    params(("id" = String, Path, description = "The entry's id")),
    responses(
        (status = 204, description = "The entry is deleted for good, whether or not it was in the trash"),
        (status = 404, description = "No entry has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn delete_entry(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<StatusCode, ApiError> {
    let id: EntryId = parsed("id", &id)?;
    let entry = store.delete(&account, &id).await?;
    if entry.trashed_at.is_none() {
        let now = gateway.platform.now();
        let change = entry_change(entry.id, LocatedKind::Deleted(entry.parent), now);
        record(&gateway, &account, change).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v2/drive/entries/{id}/trash",
    params(("id" = String, Path, description = "The entry's id")),
    responses(
        (status = 200, description = "The entry, in the trash with all it holds; one already there is unchanged", body = EntryView),
        (status = 404, description = "No entry has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn trash_entry(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<Json<EntryView>, ApiError> {
    let id: EntryId = parsed("id", &id)?;
    let current = store.get(&account, &id).await?;
    if current.trashed_at.is_some() {
        return Ok(Json(EntryView::from(&current)));
    }
    let entry = store.trash(&account, &id).await?;
    let now = gateway.platform.now();
    let change = entry_change(id, LocatedKind::Deleted(current.parent), now);
    record(&gateway, &account, change).await?;
    Ok(Json(EntryView::from(&entry)))
}

#[utoipa::path(
    post,
    path = "/v2/drive/entries/{id}/restore",
    params(("id" = String, Path, description = "The entry's id")),
    request_body(content = Option<EntryPatch>, description = "Another name or parent than it had; without one it goes back to its folder, made again if it is gone"),
    responses(
        (status = 200, description = "The entry where it is now, numbered when its name was taken; one outside the trash is unchanged", body = EntryView),
        (status = 404, description = "No entry has that id", body = ErrorBody),
        (status = 409, description = "The parent is in the trash or not a folder", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn restore_entry(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<String>,
    OptionalBody(place): OptionalBody<EntryPatch>,
) -> Result<Json<EntryView>, ApiError> {
    let id: EntryId = parsed("id", &id)?;
    let place = update_of(place)?;
    let current = store.get(&account, &id).await?;
    if current.trashed_at.is_none() {
        return Ok(Json(EntryView::from(&current)));
    }
    let restored = store.restore(&account, &id, place).await?;
    let now = gateway.platform.now();
    let changes = restored
        .folders
        .iter()
        .chain([&restored.entry])
        .map(|entry| {
            let kind = LocatedKind::Created(entry.parent.clone());
            entry_change(entry.id.clone(), kind, now)
        })
        .collect();
    notify::record(&gateway, &account, changes).await?;
    Ok(Json(EntryView::from(&restored.entry)))
}

#[utoipa::path(
    get,
    path = "/v2/drive/trash",
    params(PageParams),
    responses((status = 200, description = "One page of what was moved to the trash, newest first; a folder is one entry", body = EntryList)),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn list_trash(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Params(params): Params<PageParams>,
) -> Result<Json<EntryList>, ApiError> {
    let (cursor, limit) = params.read()?;
    let page = store.trashed(&account, cursor, limit).await?;
    Ok(Json(EntryList {
        items: page.items.iter().map(EntryView::from).collect(),
        next: next(page.next),
    }))
}

#[utoipa::path(
    delete,
    path = "/v2/drive/trash",
    responses((status = 204, description = "Everything in the trash is deleted for good")),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn empty_trash(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
) -> Result<StatusCode, ApiError> {
    store.empty_trash(&account, None).await?;
    tracing::info!(account = %account, "a drive's trash was emptied");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DownloadView {
    Link {
        url: String,
        #[serde(rename = "expiresAt")]
        #[schema(value_type = String, format = DateTime)]
        expires_at: Timestamp,
    },
    Relay,
}

#[utoipa::path(
    get,
    path = "/v2/drive/entries/{id}/download",
    params(("id" = String, Path, description = "The entry's id")),
    responses(
        (status = 200, description = "A link the browser uses, or relay", body = DownloadView),
        (status = 404, description = "No entry has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn download(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<Json<DownloadView>, ApiError> {
    let id: EntryId = parsed("id", &id)?;
    Ok(Json(match store.download(&account, &id).await? {
        DownloadTarget::Link { url, expires_at } => DownloadView::Link { url, expires_at },
        DownloadTarget::Relay => DownloadView::Relay,
    }))
}

#[utoipa::path(
    get,
    path = "/v2/drive/entries/{id}/content",
    params(("id" = String, Path, description = "The entry's id")),
    responses(
        (status = 200, description = "The file's bytes, streamed through the gateway"),
        (status = 404, description = "No entry has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn content(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<Response, ApiError> {
    let id: EntryId = parsed("id", &id)?;
    Ok(streamed(store.read(&account, &id).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewUploadRequest {
    parent: Option<String>,
    name: String,
    size: u64,
    content_type: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeaderView {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PartLink {
    pub number: u32,
    pub url: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum UploadTargetView {
    Single {
        url: String,
        headers: Vec<HeaderView>,
        #[serde(rename = "expiresAt")]
        #[schema(value_type = String, format = DateTime)]
        expires_at: Timestamp,
    },
    Parts {
        parts: Vec<PartLink>,
        #[serde(rename = "expiresAt")]
        #[schema(value_type = String, format = DateTime)]
        expires_at: Timestamp,
    },
    Relay {
        #[serde(rename = "partCount")]
        part_count: u32,
    },
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UploadView {
    pub id: String,
    pub part_size: u64,
    pub target: UploadTargetView,
}

#[utoipa::path(
    post,
    path = "/v2/drive/uploads",
    request_body = NewUploadRequest,
    responses(
        (status = 201, description = "Where to send the file's bytes", body = UploadView),
        (status = 413, description = "The drive has no room for the file", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn start_upload(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    JsonBody(body): JsonBody<NewUploadRequest>,
) -> Result<(StatusCode, Json<UploadView>), ApiError> {
    let upload = store
        .start_upload(
            &account,
            NewUpload {
                parent: parent_of(body.parent)?,
                name: checked("name", body.name)?,
                size: body.size,
                media_type: checked::<MediaType, _>("contentType", body.content_type)?,
            },
        )
        .await?;
    let target = match upload.target {
        UploadTarget::Single {
            url,
            headers,
            expires_at,
        } => UploadTargetView::Single {
            url,
            headers: headers
                .into_iter()
                .map(|header| HeaderView {
                    name: header.name,
                    value: header.value,
                })
                .collect(),
            expires_at,
        },
        UploadTarget::Parts { parts, expires_at } => UploadTargetView::Parts {
            parts: parts
                .into_iter()
                .map(|part| PartLink {
                    number: part.number,
                    url: part.url,
                })
                .collect(),
            expires_at,
        },
        UploadTarget::Relay { part_count } => UploadTargetView::Relay { part_count },
    };
    Ok((
        StatusCode::CREATED,
        Json(UploadView {
            id: upload.id.to_string(),
            part_size: upload.part_size,
            target,
        }),
    ))
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PartView {
    pub number: u32,
    pub etag: String,
}

#[utoipa::path(
    put,
    path = "/v2/drive/uploads/{id}/parts/{n}",
    params(
        ("id" = String, Path, description = "The upload's id"),
        ("n" = u32, Path, description = "The part's number, from 1"),
    ),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses(
        (status = 200, description = "The stored part", body = PartView),
        (status = 400, description = "The part is not the declared size", body = ErrorBody),
        (status = 404, description = "No upload has that id", body = ErrorBody),
        (status = 413, description = "The part is too large", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn put_part(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments((id, number)): Segments<(String, u32)>,
    headers: HeaderMap,
    body: HttpBody,
) -> Result<Json<PartView>, ApiError> {
    let id: UploadId = parsed("id", &id)?;
    let limit = u64::try_from(gateway.settings.max_body_bytes).unwrap_or(u64::MAX);
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_some_and(|length| length > limit) {
        return Err(ApiError::too_large(
            "the part is larger than the gateway accepts",
        ));
    }
    let mut seen = 0_u64;
    let exceeded = Arc::new(AtomicBool::new(false));
    let over = Arc::clone(&exceeded);
    let stream: Body = Box::pin(
        body.into_data_stream()
            .map(move |chunk| {
                let chunk = chunk.map_err(BodyError::new)?;
                seen = seen.saturating_add(u64::try_from(chunk.len()).unwrap_or(u64::MAX));
                if seen > limit {
                    over.store(true, Ordering::Relaxed);
                    Err(BodyError::new(
                        "the part is larger than the gateway accepts",
                    ))
                } else {
                    Ok(chunk)
                }
            })
            .boxed(),
    );
    let written = store.write_part(&account, &id, number, stream).await;
    if exceeded.load(Ordering::Relaxed) {
        return Err(ApiError::too_large(
            "the part is larger than the gateway accepts",
        ));
    }
    let part = written?;
    Ok(Json(PartView {
        number: part.number,
        etag: part.etag,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CompleteRequest {
    parts: Vec<PartView>,
}

#[utoipa::path(
    post,
    path = "/v2/drive/uploads/{id}/complete",
    params(("id" = String, Path, description = "The upload's id")),
    request_body = CompleteRequest,
    responses(
        (status = 201, description = "The new entry", body = EntryView),
        (status = 404, description = "No upload has that id", body = ErrorBody),
        (status = 413, description = "The drive has no room for the file; the upload stays open", body = ErrorBody),
        (status = 409, description = "The file or its parts are missing or do not match what was declared", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn complete_upload(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<String>,
    JsonBody(body): JsonBody<CompleteRequest>,
) -> Result<(StatusCode, Json<EntryView>), ApiError> {
    let id: UploadId = parsed("id", &id)?;
    let parts = body
        .parts
        .into_iter()
        .map(|part| CompletedPart {
            number: part.number,
            etag: part.etag,
        })
        .collect();
    let entry = store.complete_upload(&account, &id, parts).await?;
    let now = gateway.platform.now();
    record(
        &gateway,
        &account,
        entry_change(
            entry.id.clone(),
            LocatedKind::Created(entry.parent.clone()),
            now,
        ),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(EntryView::from(&entry))))
}

#[utoipa::path(
    post,
    path = "/v2/drive/search",
    request_body = SearchRequest,
    responses(
        (status = 200, description = "Matching entries", body = EntryList),
        (status = 400, description = "The query or time zone is refused", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn search(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    JsonBody(request): JsonBody<SearchRequest>,
) -> Result<Json<EntryList>, ApiError> {
    let zone: TimeZoneName = checked("timeZone", request.time_zone)?;
    let query = parse_search::<DriveTerm>(&request.query, zone)
        .map_err(|error| ApiError::invalid("query", error))?;
    let (cursor, limit) = page_of(request.cursor, request.limit)?;
    let page = store.search(&account, query, cursor, limit).await?;
    Ok(Json(EntryList {
        items: page.items.iter().map(EntryView::from).collect(),
        next: next(page.next),
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct QuotaView {
    pub used: u64,
    pub total: Option<u64>,
}

#[utoipa::path(
    get,
    path = "/v2/drive/quota",
    responses((status = 200, description = "The bytes used, the trash included, and the limit, or null without one", body = QuotaView)),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn quota(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
) -> Result<Json<QuotaView>, ApiError> {
    let quota = store.quota(&account).await?;
    Ok(Json(QuotaView {
        used: quota.used,
        total: quota.total,
    }))
}

#[cfg(test)]
mod tests;
