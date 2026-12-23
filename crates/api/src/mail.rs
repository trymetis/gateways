mod compose;
mod ingest;

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Body as HttpBody;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::{Bytes, BytesMut};
use futures_util::TryStreamExt;
use jiff::Timestamp;
use metis_gateway_contract::address::{EmailAddress, HeaderText, Mailbox};
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::body::{Blob, Body, MediaType};
use metis_gateway_contract::calendar::TimeZoneName;
use metis_gateway_contract::change::{Change, ItemChange, LocatedKind};
use metis_gateway_contract::id::{AccountId, AttachmentId, MessageId, ThreadId};
use metis_gateway_contract::mail::{
    DeletedMarker, Flags, Folder, HeaderName, Mail, MailError, MailTerm, Message, MessageFolder,
    MessageIdHeader, MessageIds, MessageSummary, Placement, Sent, Thread, ThreadSummary,
};
use metis_gateway_contract::search::parse_search;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

pub use compose::{Attachment, Invitation, Outgoing, compose};
pub use ingest::{Incoming, IngestError, IngestReport, Verdict, ingest, unstored};

use crate::auth::Account;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{JsonBody, Params, Segments, checked, parsed};
use crate::gateway::Gateway;
use crate::notify;
use crate::token;
use crate::wire::{FolderName, list, next, page_of};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MailboxView {
    pub address: String,
    pub name: Option<String>,
}

impl From<&Mailbox> for MailboxView {
    fn from(mailbox: &Mailbox) -> Self {
        Self {
            address: mailbox.address.to_string(),
            name: mailbox.name.as_ref().map(ToString::to_string),
        }
    }
}

fn mailboxes(list: &[Mailbox]) -> Vec<MailboxView> {
    list.iter().map(MailboxView::from).collect()
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MessageSummaryView {
    pub id: String,
    pub thread: String,
    pub folder: FolderName,
    pub from: MailboxView,
    pub to: Vec<MailboxView>,
    pub subject: String,
    pub snippet: String,
    #[schema(value_type = String, format = DateTime)]
    pub date: Timestamp,
    pub read: bool,
    pub starred: bool,
    pub has_attachments: bool,
}

impl From<&MessageSummary> for MessageSummaryView {
    fn from(summary: &MessageSummary) -> Self {
        Self {
            id: summary.id.to_string(),
            thread: summary.thread.to_string(),
            folder: summary.folder.into(),
            from: MailboxView::from(&summary.head.from),
            to: mailboxes(&summary.head.to),
            subject: summary.head.subject.to_string(),
            snippet: summary.snippet.clone(),
            date: summary.date,
            read: summary.read,
            starred: summary.starred,
            has_attachments: summary.has_attachments,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentView {
    pub id: String,
    pub filename: Option<String>,
    pub media_type: String,
    pub content_id: Option<String>,
    pub inline: bool,
    pub size: u64,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnsubscribeView {
    pub url: Option<String>,
    pub mailto: Option<String>,
    pub one_click: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryView {
    pub status: String,
    pub detail: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    #[serde(flatten)]
    pub summary: MessageSummaryView,
    pub cc: Vec<MailboxView>,
    pub bcc: Vec<MailboxView>,
    pub reply_to: Vec<MailboxView>,
    pub html: Option<String>,
    pub text: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub attachments: Vec<AttachmentView>,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub received_at: Option<Timestamp>,
    pub delivered_to: Vec<String>,
    pub message_id_header: Option<String>,
    pub unsubscribe: Option<UnsubscribeView>,
    pub delivery: Option<DeliveryView>,
}

impl From<&Message> for MessageView {
    fn from(message: &Message) -> Self {
        let body = &message.body;
        Self {
            summary: MessageSummaryView::from(&message.summary),
            cc: mailboxes(&body.cc),
            bcc: mailboxes(&body.bcc),
            reply_to: mailboxes(&body.reply_to),
            html: body.html.clone(),
            text: body.text.clone(),
            in_reply_to: body.in_reply_to.as_ref().map(ToString::to_string),
            references: body.references.iter().map(ToString::to_string).collect(),
            attachments: message
                .attachments
                .iter()
                .map(|attachment| AttachmentView {
                    id: attachment.id.to_string(),
                    filename: attachment.filename.as_ref().map(ToString::to_string),
                    media_type: attachment.media_type.to_string(),
                    content_id: attachment.content_id.as_ref().map(ToString::to_string),
                    inline: attachment.inline,
                    size: attachment.size,
                })
                .collect(),
            received_at: message.received_at,
            delivered_to: message
                .delivered_to
                .iter()
                .map(ToString::to_string)
                .collect(),
            message_id_header: message.message_id_header.as_ref().map(ToString::to_string),
            unsubscribe: message
                .unsubscribe
                .as_ref()
                .map(|unsubscribe| UnsubscribeView {
                    url: unsubscribe.url.clone(),
                    mailto: unsubscribe.mailto.clone(),
                    one_click: unsubscribe.one_click,
                }),
            delivery: message.delivery.as_ref().map(|delivery| DeliveryView {
                status: format!("{:?}", delivery.status).to_lowercase(),
                detail: delivery.detail.clone(),
                at: delivery.at,
            }),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummaryView {
    pub id: String,
    pub subject: String,
    pub snippet: String,
    pub participants: Vec<MailboxView>,
    #[schema(value_type = String, format = DateTime)]
    pub latest_at: Timestamp,
    pub messages: u32,
    pub unread: u32,
    pub starred: bool,
    pub has_attachments: bool,
}

impl From<&ThreadSummary> for ThreadSummaryView {
    fn from(thread: &ThreadSummary) -> Self {
        Self {
            id: thread.id.to_string(),
            subject: thread.subject.to_string(),
            snippet: thread.snippet.clone(),
            participants: mailboxes(&thread.participants),
            latest_at: thread.latest_at,
            messages: thread.messages,
            unread: thread.unread,
            starred: thread.starred,
            has_attachments: thread.has_attachments,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ThreadView {
    pub id: String,
    pub messages: Vec<MessageView>,
    pub deleted: Vec<DeletedMarkerView>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeletedMarkerView {
    #[schema(value_type = String, format = DateTime)]
    pub date: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub deleted_at: Timestamp,
}

impl From<&DeletedMarker> for DeletedMarkerView {
    fn from(marker: &DeletedMarker) -> Self {
        Self {
            date: marker.date,
            deleted_at: marker.deleted_at,
        }
    }
}

list!(MessageList, MessageSummaryView);
list!(IdList, String);
list!(ThreadList, ThreadSummaryView);

pub const fn moved(id: MessageId, location: Folder, previous: Folder, at: Timestamp) -> Change {
    Change::Mail(ItemChange {
        id,
        kind: LocatedKind::Updated { location, previous },
        at,
    })
}

pub const fn created(id: MessageId, folder: Folder, at: Timestamp) -> Change {
    Change::Mail(ItemChange {
        id,
        kind: LocatedKind::Created(folder),
        at,
    })
}

fn ids_of(field: &str, ids: Vec<String>) -> Result<MessageIds, ApiError> {
    let ids = ids
        .into_iter()
        .map(|id| parsed::<MessageId, _>(field, &id))
        .collect::<Result<Vec<_>, _>>()?;
    MessageIds::try_from(ids).map_err(|error| ApiError::invalid(field, error))
}

fn one(id: MessageId) -> Result<MessageIds, ApiError> {
    MessageIds::try_from(vec![id]).map_err(|error| ApiError::invalid("id", error))
}

pub async fn collect(body: Body) -> Result<Bytes, ApiError> {
    body.try_fold(BytesMut::new(), |mut all, chunk| async move {
        all.extend_from_slice(&chunk);
        Ok(all)
    })
    .await
    .map(BytesMut::freeze)
    .map_err(|error| ApiError::unavailable(&error))
}

pub fn streamed(blob: Blob) -> Response {
    let mut response = HttpBody::from_stream(blob.body.inspect_err(|error| {
        tracing::error!(error = %Chain(error), "a stored file stopped partway through its download");
    }))
    .into_response();
    if let Ok(value) = blob.media_type.as_str().parse() {
        response.headers_mut().insert(CONTENT_TYPE, value);
    }
    if let Some(size) = blob.size {
        response.headers_mut().insert(CONTENT_LENGTH, size.into());
    }
    response
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FolderParams {
    folder: FolderName,
    cursor: Option<String>,
    limit: Option<u16>,
}

#[utoipa::path(
    get,
    path = "/v2/mail/messages",
    params(FolderParams),
    responses((status = 200, description = "One page of a folder", body = MessageList)),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn list_messages(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Params(params): Params<FolderParams>,
) -> Result<Json<MessageList>, ApiError> {
    let (cursor, limit) = page_of(params.cursor, params.limit)?;
    let page = store
        .list(&account, params.folder.into(), cursor, limit)
        .await?;
    Ok(Json(MessageList {
        items: page.items.iter().map(MessageSummaryView::from).collect(),
        next: next(page.next),
    }))
}

#[utoipa::path(
    get,
    path = "/v2/mail/messages/ids",
    params(FolderParams),
    responses((status = 200, description = "One page of a folder's ids", body = IdList)),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn list_ids(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Params(params): Params<FolderParams>,
) -> Result<Json<IdList>, ApiError> {
    let (cursor, _) = page_of(params.cursor, None)?;
    let page = store.ids(&account, params.folder.into(), cursor).await?;
    Ok(Json(IdList {
        items: page.items.iter().map(ToString::to_string).collect(),
        next: next(page.next),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LookupMessages {
    ids: Vec<String>,
}

#[utoipa::path(
    post,
    path = "/v2/mail/messages/lookup",
    request_body = LookupMessages,
    responses((status = 200, description = "The messages with those ids, newest first, leaving out the ids no message has", body = MessageList)),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn lookup(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    JsonBody(body): JsonBody<LookupMessages>,
) -> Result<Json<MessageList>, ApiError> {
    let ids = ids_of("ids", body.ids)?;
    let found = store.lookup(&account, &ids).await?;
    Ok(Json(MessageList {
        items: found.iter().map(MessageSummaryView::from).collect(),
        next: None,
    }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UnreadParams {
    folder: FolderName,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UnreadView {
    pub unread: u64,
}

#[utoipa::path(
    get,
    path = "/v2/mail/unread",
    params(UnreadParams),
    responses((status = 200, description = "How many messages in a folder are unread", body = UnreadView)),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn unread(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Params(params): Params<UnreadParams>,
) -> Result<Json<UnreadView>, ApiError> {
    let unread = store.unread(&account, params.folder.into()).await?;
    Ok(Json(UnreadView { unread }))
}

#[utoipa::path(
    get,
    path = "/v2/mail/messages/{id}",
    params(("id" = String, Path, description = "The message's id")),
    responses(
        (status = 200, description = "The message", body = MessageView),
        (status = 404, description = "No message has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn get_message(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<Json<MessageView>, ApiError> {
    let id: MessageId = parsed("id", &id)?;
    let message = store.get(&account, &id).await?;
    Ok(Json(MessageView::from(&message)))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct MessagePatch {
    read: Option<bool>,
    starred: Option<bool>,
    folder: Option<FolderName>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MissingIds {
    pub missing: Vec<String>,
}

impl From<Vec<MessageId>> for MissingIds {
    fn from(missing: Vec<MessageId>) -> Self {
        Self {
            missing: missing.into_iter().map(String::from).collect(),
        }
    }
}

struct Found {
    placed: Vec<MessageFolder>,
    missing: Vec<MessageId>,
}

async fn find(store: &dyn Mail, account: &AccountId, ids: &MessageIds) -> Result<Found, ApiError> {
    let placed = store.folders(account, ids).await?;
    let missing = ids
        .as_slice()
        .iter()
        .filter(|id| !placed.iter().any(|placed| &placed.id == *id))
        .cloned()
        .collect();
    Ok(Found { placed, missing })
}

fn present(missing: &[MessageId]) -> Result<(), ApiError> {
    if missing.is_empty() {
        Ok(())
    } else {
        Err(MailError::NotFound.into())
    }
}

async fn apply(
    gateway: &Arc<Gateway>,
    store: &dyn Mail,
    account: &AccountId,
    ids: &MessageIds,
    patch: &MessagePatch,
) -> Result<Vec<MessageId>, ApiError> {
    let now = gateway.platform.now();
    let Found { placed, missing } = find(store, account, ids).await?;
    let mut changes = Vec::new();
    if patch.read.is_some() || patch.starred.is_some() {
        store
            .set_flags(
                account,
                ids,
                Flags {
                    read: patch.read,
                    starred: patch.starred,
                },
            )
            .await?;
        if patch.folder.is_none() {
            for placed in placed {
                changes.push(moved(placed.id, placed.folder, placed.folder, now));
            }
        }
    }
    if let Some(folder) = patch.folder {
        let folder = Folder::from(folder);
        for placed in store.move_to(account, ids, folder).await? {
            changes.push(moved(placed.id, folder, placed.folder, now));
        }
    }
    notify::record(gateway, account, changes).await?;
    Ok(missing)
}

#[utoipa::path(
    patch,
    path = "/v2/mail/messages/{id}",
    params(("id" = String, Path, description = "The message's id")),
    request_body = MessagePatch,
    responses(
        (status = 204, description = "The message is changed"),
        (status = 404, description = "No message has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn patch_message(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<String>,
    JsonBody(patch): JsonBody<MessagePatch>,
) -> Result<StatusCode, ApiError> {
    let ids = one(parsed("id", &id)?)?;
    present(&apply(&gateway, store.as_ref(), &account, &ids, &patch).await?)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BatchUpdate {
    ids: Vec<String>,
    update: MessagePatch,
}

#[utoipa::path(
    post,
    path = "/v2/mail/messages/batch",
    request_body = BatchUpdate,
    responses((status = 200, description = "The messages are changed; the answer lists the ids no message has", body = MissingIds)),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn batch_update(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    JsonBody(batch): JsonBody<BatchUpdate>,
) -> Result<Json<MissingIds>, ApiError> {
    let ids = ids_of("ids", batch.ids)?;
    let missing = apply(&gateway, store.as_ref(), &account, &ids, &batch.update).await?;
    Ok(Json(missing.into()))
}

async fn remove(
    gateway: &Arc<Gateway>,
    store: &dyn Mail,
    account: &AccountId,
    ids: MessageIds,
) -> Result<Vec<MessageId>, ApiError> {
    let now = gateway.platform.now();
    let Found { placed, missing } = find(store, account, &ids).await?;
    let (trashed, kept): (Vec<_>, Vec<_>) = placed
        .into_iter()
        .partition(|placed| placed.folder == Folder::Trash);
    let mut changes = Vec::new();
    if let Ok(trashed) = MessageIds::try_from(
        trashed
            .into_iter()
            .map(|placed| placed.id)
            .collect::<Vec<_>>(),
    ) {
        for gone in store.delete(account, &trashed).await? {
            changes.push(Change::Mail(ItemChange {
                id: gone.id,
                kind: LocatedKind::Deleted(gone.folder),
                at: now,
            }));
        }
    }
    if let Ok(kept) =
        MessageIds::try_from(kept.into_iter().map(|placed| placed.id).collect::<Vec<_>>())
    {
        for placed in store.move_to(account, &kept, Folder::Trash).await? {
            changes.push(moved(placed.id, Folder::Trash, placed.folder, now));
        }
    }
    notify::record(gateway, account, changes).await?;
    Ok(missing)
}

#[utoipa::path(
    delete,
    path = "/v2/mail/messages/{id}",
    params(("id" = String, Path, description = "The message's id")),
    responses(
        (status = 204, description = "Moved to Trash, or deleted for good from Trash"),
        (status = 404, description = "No message has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn delete_message(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<StatusCode, ApiError> {
    present(&remove(&gateway, store.as_ref(), &account, one(parsed("id", &id)?)?).await?)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeleteMany {
    ids: Vec<String>,
}

#[utoipa::path(
    post,
    path = "/v2/mail/messages/delete",
    request_body = DeleteMany,
    responses((status = 200, description = "Each message moved to Trash, or deleted for good from Trash; the answer lists the ids no message has", body = MissingIds)),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn delete_many(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    JsonBody(body): JsonBody<DeleteMany>,
) -> Result<Json<MissingIds>, ApiError> {
    let missing = remove(&gateway, store.as_ref(), &account, ids_of("ids", body.ids)?).await?;
    Ok(Json(missing.into()))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Restored {
    pub folder: FolderName,
}

#[utoipa::path(
    post,
    path = "/v2/mail/messages/{id}/restore",
    params(("id" = String, Path, description = "The message's id")),
    responses(
        (status = 200, description = "The folder the message went back to", body = Restored),
        (status = 404, description = "No message has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn restore(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<Json<Restored>, ApiError> {
    let id: MessageId = parsed("id", &id)?;
    let ids = one(id.clone())?;
    let placed = store
        .folders(&account, &ids)
        .await?
        .into_iter()
        .next()
        .ok_or(MailError::NotFound)?;
    let left = if placed.folder == Folder::Trash {
        gateway.changes.folder_before_trash(&account, &id).await?
    } else {
        None
    };
    let target = left.unwrap_or(Folder::Inbox);
    let now = gateway.platform.now();
    let changes = store
        .move_to(&account, &ids, target)
        .await?
        .into_iter()
        .map(|placed| moved(placed.id, target, placed.folder, now))
        .collect();
    notify::record(&gateway, &account, changes).await?;
    Ok(Json(Restored {
        folder: target.into(),
    }))
}

#[utoipa::path(
    get,
    path = "/v2/mail/messages/{id}/raw",
    params(("id" = String, Path, description = "The message's id")),
    responses(
        (status = 200, description = "The raw message", content_type = "message/rfc822"),
        (status = 404, description = "No message has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn raw(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<Response, ApiError> {
    let id: MessageId = parsed("id", &id)?;
    Ok(streamed(store.raw(&account, &id).await?))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HeaderParams {
    #[serde(default)]
    name: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeadersView {
    pub headers: BTreeMap<String, String>,
}

#[utoipa::path(
    get,
    path = "/v2/mail/messages/{id}/headers",
    params(("id" = String, Path, description = "The message's id"), HeaderParams),
    responses(
        (status = 200, description = "The first value of each named header, by lowercase name", body = HeadersView),
        (status = 404, description = "No message has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn headers(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<String>,
    Params(params): Params<HeaderParams>,
) -> Result<Json<HeadersView>, ApiError> {
    let id: MessageId = parsed("id", &id)?;
    let names = params
        .name
        .iter()
        .map(|name| parsed::<HeaderName, _>("name", name))
        .collect::<Result<Vec<_>, _>>()?;
    let mut headers = BTreeMap::new();
    for header in store.headers(&account, &id, &names).await? {
        headers
            .entry(header.name.to_string())
            .or_insert(header.value);
    }
    Ok(Json(HeadersView { headers }))
}

#[utoipa::path(
    get,
    path = "/v2/mail/messages/{id}/attachments/{aid}",
    params(
        ("id" = String, Path, description = "The message's id"),
        ("aid" = String, Path, description = "The attachment's id"),
    ),
    responses(
        (status = 200, description = "The attachment's bytes"),
        (status = 404, description = "No such message or attachment", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn attachment(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments((id, aid)): Segments<(String, String)>,
) -> Result<Response, ApiError> {
    let id: MessageId = parsed("id", &id)?;
    let aid: AttachmentId = parsed("aid", &aid)?;
    Ok(streamed(store.attachment(&account, &id, &aid).await?))
}

#[utoipa::path(
    get,
    path = "/v2/mail/threads",
    params(FolderParams),
    responses((status = 200, description = "One page of a folder's threads", body = ThreadList)),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn list_threads(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Params(params): Params<FolderParams>,
) -> Result<Json<ThreadList>, ApiError> {
    let (cursor, limit) = page_of(params.cursor, params.limit)?;
    let page = store
        .threads(&account, params.folder.into(), cursor, limit)
        .await?;
    Ok(Json(ThreadList {
        items: page.items.iter().map(ThreadSummaryView::from).collect(),
        next: next(page.next),
    }))
}

#[utoipa::path(
    get,
    path = "/v2/mail/threads/{id}",
    params(("id" = String, Path, description = "The thread's id")),
    responses(
        (status = 200, description = "The thread's messages, and a marker for each one deleted for good", body = ThreadView),
        (status = 404, description = "No thread has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn get_thread(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<Json<ThreadView>, ApiError> {
    let thread: ThreadId = parsed("id", &id)?;
    let Thread { messages, deleted } = store.thread(&account, &thread).await?;
    if messages.is_empty() {
        return Err(ApiError::not_found("no thread has that id"));
    }
    Ok(Json(ThreadView {
        id: thread.to_string(),
        messages: messages.iter().map(MessageView::from).collect(),
        deleted: deleted.iter().map(DeletedMarkerView::from).collect(),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub query: String,
    pub time_zone: String,
    pub cursor: Option<String>,
    pub limit: Option<u16>,
}

#[utoipa::path(
    post,
    path = "/v2/mail/search",
    request_body = SearchRequest,
    responses(
        (status = 200, description = "Matching messages", body = MessageList),
        (status = 400, description = "The query or time zone is refused", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn search(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    JsonBody(request): JsonBody<SearchRequest>,
) -> Result<Json<MessageList>, ApiError> {
    let zone: TimeZoneName = checked("timeZone", request.time_zone)?;
    let query = parse_search::<MailTerm>(&request.query, zone)
        .map_err(|error| ApiError::invalid("query", error))?;
    let (cursor, limit) = page_of(request.cursor, request.limit)?;
    let page = store.search(&account, query, cursor, limit).await?;
    Ok(Json(MessageList {
        items: page.items.iter().map(MessageSummaryView::from).collect(),
        next: next(page.next),
    }))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MailboxInput {
    pub address: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum AttachmentInput {
    #[serde(rename_all = "camelCase")]
    File {
        filename: String,
        media_type: String,
        content_base64: String,
    },
    Reference {
        message: String,
        attachment: String,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Draft {
    pub to: Vec<MailboxInput>,
    pub cc: Vec<MailboxInput>,
    pub bcc: Vec<MailboxInput>,
    pub reply_to: Vec<MailboxInput>,
    pub subject: String,
    pub html: Option<String>,
    pub text: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub attachments: Vec<AttachmentInput>,
}

fn mailbox_input(field: &str, input: MailboxInput) -> Result<Mailbox, ApiError> {
    Ok(Mailbox {
        address: parsed::<EmailAddress, _>(field, &input.address)?,
        name: input
            .name
            .filter(|name| !name.trim().is_empty())
            .map(|name| checked::<HeaderText, _>(field, name))
            .transpose()?,
    })
}

fn mailbox_inputs(field: &str, inputs: Vec<MailboxInput>) -> Result<Vec<Mailbox>, ApiError> {
    inputs
        .into_iter()
        .map(|input| mailbox_input(field, input))
        .collect()
}

pub async fn sender(gateway: &Gateway, account: &AccountId) -> Result<Mailbox, ApiError> {
    let profile = gateway.accounts.profile(account).await?;
    Ok(Mailbox {
        address: parsed(
            "from",
            &format!("{}@{}", profile.identity.name, gateway.settings.domain),
        )?,
        name: profile
            .identity
            .display_name
            .map(|name| checked::<HeaderText, _>("from", String::from(name)))
            .transpose()?,
    })
}

pub fn new_message_id(gateway: &Gateway) -> Result<MessageIdHeader, ApiError> {
    parsed(
        "Message-ID",
        &format!(
            "<{}@{}>",
            token::new_id(gateway.platform.as_ref())?,
            gateway.settings.domain
        ),
    )
}

async fn attachment_of(
    store: &dyn Mail,
    account: &AccountId,
    input: AttachmentInput,
) -> Result<Attachment, ApiError> {
    match input {
        AttachmentInput::File {
            filename,
            media_type,
            content_base64,
        } => Ok(Attachment {
            filename: checked("filename", filename)?,
            media_type: checked::<MediaType, _>("mediaType", media_type)?,
            bytes: Bytes::from(
                STANDARD
                    .decode(content_base64)
                    .map_err(|error| ApiError::invalid("contentBase64", error))?,
            ),
        }),
        AttachmentInput::Reference {
            message,
            attachment,
        } => {
            let message: MessageId = parsed("message", &message)?;
            let id: AttachmentId = parsed("attachment", &attachment)?;
            let stored = store.get(account, &message).await?;
            let found = stored
                .attachments
                .iter()
                .find(|candidate| candidate.id == id)
                .ok_or_else(|| ApiError::not_found("no attachment has that id"))?;
            let blob = store.attachment(account, &message, &id).await?;
            Ok(Attachment {
                filename: found
                    .filename
                    .clone()
                    .map_or_else(|| checked("filename", "attachment".to_owned()), Ok)?,
                media_type: found.media_type.clone(),
                bytes: collect(blob.body).await?,
            })
        }
    }
}

async fn outgoing(
    gateway: &Gateway,
    store: &dyn Mail,
    account: &AccountId,
    draft: Draft,
) -> Result<Outgoing, ApiError> {
    let mut attachments = Vec::with_capacity(draft.attachments.len());
    for input in draft.attachments {
        attachments.push(attachment_of(store, account, input).await?);
    }
    Ok(Outgoing {
        from: sender(gateway, account).await?,
        to: mailbox_inputs("to", draft.to)?,
        cc: mailbox_inputs("cc", draft.cc)?,
        bcc: mailbox_inputs("bcc", draft.bcc)?,
        reply_to: mailbox_inputs("replyTo", draft.reply_to)?,
        subject: checked("subject", draft.subject)?,
        html: draft.html,
        text: draft.text,
        in_reply_to: draft
            .in_reply_to
            .map(|id| parsed("inReplyTo", &id))
            .transpose()?,
        references: draft
            .references
            .iter()
            .map(|id| parsed("references", id))
            .collect::<Result<_, _>>()?,
        attachments,
        invitation: None,
        message_id: new_message_id(gateway)?,
        date: gateway.platform.now(),
    })
}

fn sendable(outgoing: &Outgoing) -> Result<Bytes, ApiError> {
    if outgoing.to.is_empty() && outgoing.cc.is_empty() && outgoing.bcc.is_empty() {
        return Err(ApiError::bad_request("a message needs a recipient"));
    }
    raw_of(outgoing)
}

fn raw_of(outgoing: &Outgoing) -> Result<Bytes, ApiError> {
    compose(outgoing).map_err(|error| ApiError::unavailable(&error))
}

pub async fn deliver(
    gateway: &Arc<Gateway>,
    store: &dyn Mail,
    account: &AccountId,
    outgoing: &Outgoing,
) -> Result<Sent, ApiError> {
    let raw = sendable(outgoing)?;
    let sent = store.send(account, raw, sent_placement(), None).await?;
    if let Some(copy) = &sent.id {
        let now = gateway.platform.now();
        notify::record(
            gateway,
            account,
            vec![created(copy.clone(), Folder::Sent, now)],
        )
        .await?;
    }
    Ok(sent)
}

const fn draft_placement() -> Placement {
    Placement {
        folder: Folder::Drafts,
        read: true,
        starred: false,
        received_at: None,
        delivered_to: Vec::new(),
    }
}

const fn sent_placement() -> Placement {
    Placement {
        folder: Folder::Sent,
        read: true,
        starred: false,
        received_at: None,
        delivered_to: Vec::new(),
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DraftSaved {
    pub id: String,
}

#[utoipa::path(
    post,
    path = "/v2/mail/drafts",
    request_body = Draft,
    responses(
        (status = 201, description = "The draft is saved", body = DraftSaved),
        (status = 400, description = "A value is refused", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn create_draft(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    JsonBody(draft): JsonBody<Draft>,
) -> Result<(StatusCode, Json<DraftSaved>), ApiError> {
    let raw = raw_of(&outgoing(&gateway, store.as_ref(), &account, draft).await?)?;
    let id = store.store(&account, raw, draft_placement(), None).await?;
    let now = gateway.platform.now();
    notify::record(
        &gateway,
        &account,
        vec![created(id.clone(), Folder::Drafts, now)],
    )
    .await?;
    Ok((StatusCode::CREATED, Json(DraftSaved { id: id.to_string() })))
}

async fn draft_id(store: &dyn Mail, account: &AccountId, id: &str) -> Result<MessageId, ApiError> {
    let id: MessageId = parsed("id", id)?;
    let placed = store.folders(account, &one(id.clone())?).await?;
    if placed
        .iter()
        .any(|placed| placed.id == id && placed.folder == Folder::Drafts)
    {
        Ok(id)
    } else {
        Err(ApiError::not_found("no draft has that id"))
    }
}

#[utoipa::path(
    put,
    path = "/v2/mail/drafts/{id}",
    params(("id" = String, Path, description = "The draft's id")),
    request_body = Draft,
    responses(
        (status = 200, description = "The draft is replaced", body = DraftSaved),
        (status = 404, description = "No draft has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn replace_draft(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<String>,
    JsonBody(draft): JsonBody<Draft>,
) -> Result<Json<DraftSaved>, ApiError> {
    let id = draft_id(store.as_ref(), &account, &id).await?;
    let raw = raw_of(&outgoing(&gateway, store.as_ref(), &account, draft).await?)?;
    store.replace(&account, &id, raw, draft_placement()).await?;
    let now = gateway.platform.now();
    notify::record(
        &gateway,
        &account,
        vec![moved(id.clone(), Folder::Drafts, Folder::Drafts, now)],
    )
    .await?;
    Ok(Json(DraftSaved { id: id.to_string() }))
}

#[utoipa::path(
    delete,
    path = "/v2/mail/drafts/{id}",
    params(("id" = String, Path, description = "The draft's id")),
    responses(
        (status = 204, description = "The draft is moved to Trash"),
        (status = 404, description = "No draft has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn delete_draft(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<StatusCode, ApiError> {
    let id = draft_id(store.as_ref(), &account, &id).await?;
    remove(&gateway, store.as_ref(), &account, one(id)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    pub id: Option<String>,
    pub message_id_header: String,
}

async fn stored_draft(
    gateway: &Gateway,
    store: &dyn Mail,
    account: &AccountId,
    id: &MessageId,
) -> Result<Outgoing, ApiError> {
    let message = store.get(account, id).await?;
    let mut attachments = Vec::with_capacity(message.attachments.len());
    for stored in &message.attachments {
        let blob = store.attachment(account, id, &stored.id).await?;
        attachments.push(Attachment {
            filename: stored
                .filename
                .clone()
                .map_or_else(|| checked("filename", "attachment".to_owned()), Ok)?,
            media_type: stored.media_type.clone(),
            bytes: collect(blob.body).await?,
        });
    }
    Ok(Outgoing {
        from: sender(gateway, account).await?,
        to: message.summary.head.to,
        cc: message.body.cc,
        bcc: message.body.bcc,
        reply_to: message.body.reply_to,
        subject: message.summary.head.subject,
        html: message.body.html,
        text: message.body.text,
        in_reply_to: message.body.in_reply_to,
        references: message.body.references,
        attachments,
        invitation: None,
        message_id: new_message_id(gateway)?,
        date: gateway.platform.now(),
    })
}

#[utoipa::path(
    post,
    path = "/v2/mail/drafts/{id}/send",
    params(("id" = String, Path, description = "The draft's id")),
    responses(
        (status = 200, description = "Sent; id is null when the Sent copy could not be stored", body = SendResult),
        (status = 404, description = "No draft has that id", body = ErrorBody),
        (status = 502, description = "The mail provider refused the message", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn send_draft(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<Json<SendResult>, ApiError> {
    let id = draft_id(store.as_ref(), &account, &id).await?;
    let raw = sendable(&stored_draft(&gateway, store.as_ref(), &account, &id).await?)?;
    let sent = store
        .send(&account, raw, sent_placement(), Some(&id))
        .await?;
    if let Some(copy) = &sent.id {
        let now = gateway.platform.now();
        notify::record(
            &gateway,
            &account,
            vec![moved(copy.clone(), Folder::Sent, Folder::Drafts, now)],
        )
        .await?;
    }
    Ok(Json(SendResult {
        id: sent.id.map(String::from),
        message_id_header: sent.message_id_header.to_string(),
    }))
}

#[utoipa::path(
    post,
    path = "/v2/mail/send",
    request_body = Draft,
    responses(
        (status = 200, description = "Sent; id is null when the Sent copy could not be stored", body = SendResult),
        (status = 400, description = "A value is refused", body = ErrorBody),
        (status = 502, description = "The mail provider refused the message", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn send(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    JsonBody(draft): JsonBody<Draft>,
) -> Result<Json<SendResult>, ApiError> {
    let outgoing = outgoing(&gateway, store.as_ref(), &account, draft).await?;
    let sent = deliver(&gateway, store.as_ref(), &account, &outgoing).await?;
    Ok(Json(SendResult {
        id: sent.id.map(String::from),
        message_id_header: sent.message_id_header.to_string(),
    }))
}

#[cfg(test)]
mod tests;
