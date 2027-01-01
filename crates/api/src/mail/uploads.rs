use std::sync::Arc;

use axum::Json;
use axum::body::Body as HttpBody;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use metis_gateway_contract::id::UploadId;
use metis_gateway_contract::mail::{Mail, NewAttachmentUpload};
use metis_gateway_contract::upload::Upload;

use crate::auth::Account;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{JsonBody, Segments};
use crate::gateway::Gateway;
use crate::upload;

#[utoipa::path(
    post,
    path = "/v2/mail/uploads",
    request_body = NewAttachmentUpload,
    responses(
        (status = 201, description = "Where to send the file's bytes; once completed, drafts and sends name it as an attachment until a day after its last use", body = Upload),
        (status = 400, description = "A value is refused", body = ErrorBody),
        (status = 413, description = "The file does not fit in a message the mail provider takes", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn start_attachment_upload(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    JsonBody(upload): JsonBody<NewAttachmentUpload>,
) -> Result<(StatusCode, Json<Upload>), ApiError> {
    let started = store.start_upload(&account, upload).await?;
    Ok((StatusCode::CREATED, Json(started)))
}

#[utoipa::path(
    put,
    path = "/v2/mail/uploads/{id}/parts/{n}",
    params(
        ("id" = String, Path, description = "The upload's id"),
        ("n" = u32, Path, description = "The part's number, from 1"),
    ),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses(
        (status = 204, description = "The part is stored"),
        (status = 400, description = "The part is not the declared size", body = ErrorBody),
        (status = 404, description = "No upload has that id, or it was completed", body = ErrorBody),
        (status = 413, description = "The part is too large", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn put_attachment_part(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments((id, number)): Segments<(UploadId, u32)>,
    headers: HeaderMap,
    body: HttpBody,
) -> Result<StatusCode, ApiError> {
    let part = upload::part(&gateway, &headers, body)?;
    let written = store.write_part(&account, &id, number, part.body).await;
    part.exceeded.check()?;
    written?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v2/mail/uploads/{id}/complete",
    params(("id" = String, Path, description = "The upload's id")),
    responses(
        (status = 204, description = "The file can be attached"),
        (status = 404, description = "No upload has that id", body = ErrorBody),
        (status = 409, description = "A part is missing, or the parts are not the declared size; the upload stays open", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn complete_attachment_upload(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<UploadId>,
) -> Result<StatusCode, ApiError> {
    store.complete_upload(&account, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/v2/mail/uploads/{id}",
    params(("id" = String, Path, description = "The upload's id")),
    responses(
        (status = 204, description = "The upload and what was sent of it are deleted; messages it was attached to keep their copy"),
        (status = 404, description = "No upload has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn delete_attachment_upload(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<UploadId>,
) -> Result<StatusCode, ApiError> {
    store.delete_upload(&account, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}
