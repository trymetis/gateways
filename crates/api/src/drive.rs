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
use metis_gateway_contract::body::{Body, BodyError};
use metis_gateway_contract::change::{Change, ItemChange, LocatedKind};
use metis_gateway_contract::drive::{
    CompletedPart, DownloadTarget, Drive, DriveTerm, Entry, EntryName, EntryUpdate, NewUpload,
    Quota, Upload,
};
use metis_gateway_contract::id::{AccountId, EntryId, UploadId};
use metis_gateway_contract::page::{Cursor, Limit};
use metis_gateway_contract::search::parse_search;
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use crate::auth::Account;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{JsonBody, OptionalBody, Params, Segments};
use crate::gateway::Gateway;
use crate::mail::{SearchRequest, streamed};
use crate::notify;
use crate::wire::{PageParams, list};

list!(EntryList, Entry);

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

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EntriesParams {
    parent: Option<EntryId>,
    cursor: Option<Cursor>,
    limit: Option<Limit>,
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
    let limit = params.limit.unwrap_or_default();
    let page = store
        .list(&account, params.parent.as_ref(), params.cursor, limit)
        .await?;
    Ok(Json(EntryList {
        items: page.items,
        next: page.next,
    }))
}

#[utoipa::path(
    get,
    path = "/v2/drive/entries/{id}",
    params(("id" = String, Path, description = "The entry's id")),
    responses(
        (status = 200, description = "The entry", body = Entry),
        (status = 404, description = "No entry has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn get_entry(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<EntryId>,
) -> Result<Json<Entry>, ApiError> {
    let entry = store.get(&account, &id).await?;
    Ok(Json(entry))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewFolder {
    parent: Option<EntryId>,
    name: EntryName,
}

#[utoipa::path(
    post,
    path = "/v2/drive/folders",
    request_body = NewFolder,
    responses(
        (status = 201, description = "The new folder", body = Entry),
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
) -> Result<(StatusCode, Json<Entry>), ApiError> {
    let entry = store
        .create_folder(&account, body.parent.as_ref(), body.name)
        .await?;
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
    Ok((StatusCode::CREATED, Json(entry)))
}

#[utoipa::path(
    patch,
    path = "/v2/drive/entries/{id}",
    params(("id" = String, Path, description = "The entry's id")),
    request_body = EntryUpdate,
    responses(
        (status = 200, description = "The entry after the rename or move", body = Entry),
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
    Segments(id): Segments<EntryId>,
    JsonBody(update): JsonBody<EntryUpdate>,
) -> Result<Json<Entry>, ApiError> {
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
    Ok(Json(updated.entry))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CopyRequest {
    parent: Option<EntryId>,
    name: Option<EntryName>,
}

#[utoipa::path(
    post,
    path = "/v2/drive/entries/{id}/copy",
    params(("id" = String, Path, description = "The entry's id")),
    request_body = CopyRequest,
    responses(
        (status = 201, description = "The copy, pointing at the same stored file", body = Entry),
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
    Segments(id): Segments<EntryId>,
    JsonBody(body): JsonBody<CopyRequest>,
) -> Result<(StatusCode, Json<Entry>), ApiError> {
    let entry = store
        .copy(&account, &id, body.parent.as_ref(), body.name)
        .await?;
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
    Ok((StatusCode::CREATED, Json(entry)))
}

#[utoipa::path(
    delete,
    path = "/v2/drive/uploads/{id}",
    params(("id" = String, Path, description = "The upload's id")),
    responses(
        (status = 204, description = "The upload is cancelled, its links stop working and what was sent is deleted"),
        (status = 404, description = "No upload has that id, or it was completed", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn cancel_upload(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<UploadId>,
) -> Result<StatusCode, ApiError> {
    store.cancel_upload(&account, &id).await?;
    Ok(StatusCode::NO_CONTENT)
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
    Segments(id): Segments<EntryId>,
) -> Result<StatusCode, ApiError> {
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
        (status = 200, description = "The entry, in the trash with all it holds; one already there is unchanged", body = Entry),
        (status = 404, description = "No entry has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn trash_entry(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<EntryId>,
) -> Result<Json<Entry>, ApiError> {
    let current = store.get(&account, &id).await?;
    if current.trashed_at.is_some() {
        return Ok(Json(current));
    }
    let entry = store.trash(&account, &id).await?;
    let now = gateway.platform.now();
    let change = entry_change(id, LocatedKind::Deleted(current.parent), now);
    record(&gateway, &account, change).await?;
    Ok(Json(entry))
}

#[utoipa::path(
    post,
    path = "/v2/drive/entries/{id}/restore",
    params(("id" = String, Path, description = "The entry's id")),
    request_body(content = Option<EntryUpdate>, description = "Another name or parent than it had; without one it goes back to its folder, made again if it is gone"),
    responses(
        (status = 200, description = "The entry where it is now, numbered when its name was taken; one outside the trash is unchanged", body = Entry),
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
    Segments(id): Segments<EntryId>,
    OptionalBody(place): OptionalBody<EntryUpdate>,
) -> Result<Json<Entry>, ApiError> {
    let current = store.get(&account, &id).await?;
    if current.trashed_at.is_none() {
        return Ok(Json(current));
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
    Ok(Json(restored.entry))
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
    let limit = params.limit.unwrap_or_default();
    let page = store.trashed(&account, params.cursor, limit).await?;
    Ok(Json(EntryList {
        items: page.items,
        next: page.next,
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

#[utoipa::path(
    get,
    path = "/v2/drive/entries/{id}/download",
    params(("id" = String, Path, description = "The entry's id")),
    responses(
        (status = 200, description = "A link the browser uses, or relay", body = DownloadTarget),
        (status = 404, description = "No entry has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn download(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<EntryId>,
) -> Result<Json<DownloadTarget>, ApiError> {
    Ok(Json(store.download(&account, &id).await?))
}

#[utoipa::path(
    get,
    path = "/v2/drive/entries/{id}/content",
    params(("id" = String, Path, description = "The entry's id")),
    responses(
        (status = 200, description = "The file's bytes, streamed through the gateway as its own media type", content_type = "*/*"),
        (status = 404, description = "No entry has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn content(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    Segments(id): Segments<EntryId>,
) -> Result<Response, ApiError> {
    Ok(streamed(store.read(&account, &id).await?))
}

#[utoipa::path(
    post,
    path = "/v2/drive/uploads",
    request_body = NewUpload,
    responses(
        (status = 201, description = "Where to send the file's bytes", body = Upload),
        (status = 413, description = "The drive has no room for the file", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn start_upload(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
    JsonBody(upload): JsonBody<NewUpload>,
) -> Result<(StatusCode, Json<Upload>), ApiError> {
    let started = store.start_upload(&account, upload).await?;
    Ok((StatusCode::CREATED, Json(started)))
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
        (status = 200, description = "The stored part", body = CompletedPart),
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
    Segments((id, number)): Segments<(UploadId, u32)>,
    headers: HeaderMap,
    body: HttpBody,
) -> Result<Json<CompletedPart>, ApiError> {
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
    Ok(Json(written?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CompleteRequest {
    parts: Vec<CompletedPart>,
}

#[utoipa::path(
    post,
    path = "/v2/drive/uploads/{id}/complete",
    params(("id" = String, Path, description = "The upload's id")),
    request_body = CompleteRequest,
    responses(
        (status = 201, description = "The new entry", body = Entry),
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
    Segments(id): Segments<UploadId>,
    JsonBody(body): JsonBody<CompleteRequest>,
) -> Result<(StatusCode, Json<Entry>), ApiError> {
    let entry = store.complete_upload(&account, &id, body.parts).await?;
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
    Ok((StatusCode::CREATED, Json(entry)))
}

#[utoipa::path(
    post,
    path = "/v2/drive/search",
    operation_id = "drive_search",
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
    let query = parse_search::<DriveTerm>(&request.query, request.time_zone)
        .map_err(|error| ApiError::invalid("query", error))?;
    let limit = request.limit.unwrap_or_default();
    let page = store.search(&account, query, request.cursor, limit).await?;
    Ok(Json(EntryList {
        items: page.items,
        next: page.next,
    }))
}

#[utoipa::path(
    get,
    path = "/v2/drive/quota",
    responses((status = 200, description = "The bytes used, the trash included, and the limit, or null without one", body = Quota)),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn quota(
    State(store): State<Arc<dyn Drive>>,
    Account(account): Account,
) -> Result<Json<Quota>, ApiError> {
    Ok(Json(store.quota(&account).await?))
}

#[cfg(test)]
mod tests;
