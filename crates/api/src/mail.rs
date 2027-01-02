mod compose;
mod ingest;
pub mod uploads;

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Body as HttpBody;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use futures_util::TryStreamExt;
use jiff::Timestamp;
use metis_gateway_contract::address::{EmailAddress, HeaderText, Mailbox};
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::body::{Blob, MediaType, collect};
use metis_gateway_contract::calendar::TimeZoneName;
use metis_gateway_contract::change::{Change, ItemChange, LocatedKind};
use metis_gateway_contract::id::{AccountId, AttachmentId, MessageId, ThreadId, UploadId};
use metis_gateway_contract::mail::{
    Flags, Folder, HeaderName, Mail, MailError, MailTerm, Message, MessageFile, MessageFolder,
    MessageIdHeader, MessageIds, MessageSummary, Placement, Sent, Thread, ThreadSummary,
};
use metis_gateway_contract::page::{Cursor, Limit};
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
use crate::wire::list;

#[derive(Debug, Serialize, ToSchema)]
pub struct ThreadView {
    pub id: ThreadId,
    #[serde(flatten)]
    pub thread: Thread,
}

list!(MessageList, MessageSummary);
list!(IdList, MessageId);
list!(ThreadList, ThreadSummary);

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

fn one(id: MessageId) -> Result<MessageIds, ApiError> {
    MessageIds::try_from(vec![id]).map_err(|error| ApiError::invalid("id", error))
}

async fn read(blob: Blob) -> Result<Bytes, ApiError> {
    collect(blob.body, blob.size)
        .await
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
    folder: Folder,
    cursor: Option<Cursor>,
    limit: Option<Limit>,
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
    let limit = params.limit.unwrap_or_default();
    let page = store
        .list(&account, params.folder, params.cursor, limit)
        .await?;
    Ok(Json(MessageList {
        items: page.items,
        next: page.next,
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
    let page = store.ids(&account, params.folder, params.cursor).await?;
    Ok(Json(IdList {
        items: page.items,
        next: page.next,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LookupMessages {
    ids: MessageIds,
}

#[utoipa::path(
    post,
    path = "/v2/mail/messages/lookup",
    operation_id = "mail_lookup",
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
    let found = store.lookup(&account, &body.ids).await?;
    Ok(Json(MessageList {
        items: found,
        next: None,
    }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UnreadParams {
    folder: Folder,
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
    let unread = store.unread(&account, params.folder).await?;
    Ok(Json(UnreadView { unread }))
}

#[utoipa::path(
    get,
    path = "/v2/mail/messages/{id}",
    params(("id" = String, Path, description = "The message's id")),
    responses(
        (status = 200, description = "The message", body = Message),
        (status = 404, description = "No message has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn get_message(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<MessageId>,
) -> Result<Json<Message>, ApiError> {
    let message = store.get(&account, &id).await?;
    Ok(Json(message))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MessagePatch {
    read: Option<bool>,
    starred: Option<bool>,
    folder: Option<Folder>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MissingIds {
    pub missing: Vec<MessageId>,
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
    Segments(id): Segments<MessageId>,
    JsonBody(patch): JsonBody<MessagePatch>,
) -> Result<StatusCode, ApiError> {
    let ids = one(id)?;
    present(&apply(&gateway, store.as_ref(), &account, &ids, &patch).await?)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BatchUpdate {
    ids: MessageIds,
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
    let BatchUpdate { ids, update } = batch;
    let missing = apply(&gateway, store.as_ref(), &account, &ids, &update).await?;
    Ok(Json(MissingIds { missing }))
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
        (status = 204, description = "Moved to Trash, or deleted permanently from Trash"),
        (status = 404, description = "No message has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn delete_message(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<MessageId>,
) -> Result<StatusCode, ApiError> {
    present(&remove(&gateway, store.as_ref(), &account, one(id)?).await?)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeleteMany {
    ids: MessageIds,
}

#[utoipa::path(
    post,
    path = "/v2/mail/messages/delete",
    request_body = DeleteMany,
    responses((status = 200, description = "Each message moved to Trash, or deleted permanently from Trash; the answer lists the ids no message has", body = MissingIds)),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn delete_many(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    JsonBody(body): JsonBody<DeleteMany>,
) -> Result<Json<MissingIds>, ApiError> {
    let missing = remove(&gateway, store.as_ref(), &account, body.ids).await?;
    Ok(Json(MissingIds { missing }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Restored {
    pub folder: Folder,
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
    Segments(id): Segments<MessageId>,
) -> Result<Json<Restored>, ApiError> {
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
    Ok(Json(Restored { folder: target }))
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
    Segments(id): Segments<MessageId>,
) -> Result<Response, ApiError> {
    Ok(streamed(store.raw(&account, &id).await?))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HeaderParams {
    #[serde(default)]
    name: Vec<HeaderName>,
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
    Segments(id): Segments<MessageId>,
    Params(params): Params<HeaderParams>,
) -> Result<Json<HeadersView>, ApiError> {
    let mut headers = BTreeMap::new();
    for header in store.headers(&account, &id, &params.name).await? {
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
        (status = 200, description = "The attachment's bytes, as its own media type", content_type = "*/*"),
        (status = 404, description = "No such message or attachment", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn attachment(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments((id, aid)): Segments<(MessageId, AttachmentId)>,
) -> Result<Response, ApiError> {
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
    let limit = params.limit.unwrap_or_default();
    let page = store
        .threads(&account, params.folder, params.cursor, limit)
        .await?;
    Ok(Json(ThreadList {
        items: page.items,
        next: page.next,
    }))
}

#[utoipa::path(
    get,
    path = "/v2/mail/threads/{id}",
    params(("id" = String, Path, description = "The thread's id")),
    responses(
        (status = 200, description = "The thread's messages, and a marker for each one deleted permanently", body = ThreadView),
        (status = 404, description = "No thread has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn get_thread(
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<ThreadId>,
) -> Result<Json<ThreadView>, ApiError> {
    let thread = store.thread(&account, &id).await?;
    if thread.messages.is_empty() {
        return Err(ApiError::not_found("no thread has that id"));
    }
    Ok(Json(ThreadView { id, thread }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub query: String,
    pub time_zone: TimeZoneName,
    pub cursor: Option<Cursor>,
    pub limit: Option<Limit>,
}

#[utoipa::path(
    post,
    path = "/v2/mail/search",
    operation_id = "mail_search",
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
    let query = parse_search::<MailTerm>(&request.query, request.time_zone)
        .map_err(|error| ApiError::invalid("query", error))?;
    let limit = request.limit.unwrap_or_default();
    let page = store.search(&account, query, request.cursor, limit).await?;
    Ok(Json(MessageList {
        items: page.items,
        next: page.next,
    }))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MailboxInput {
    pub address: EmailAddress,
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
        message: MessageId,
        attachment: AttachmentId,
    },
    Upload {
        upload: UploadId,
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
    pub in_reply_to: Option<MessageIdHeader>,
    pub references: Vec<MessageIdHeader>,
    pub attachments: Vec<AttachmentInput>,
}

fn mailbox_input(field: &str, input: MailboxInput) -> Result<Mailbox, ApiError> {
    Ok(Mailbox {
        address: input.address,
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

async fn stored_attachments(
    store: &dyn Mail,
    account: &AccountId,
    message: &Message,
    wanted: &[AttachmentId],
) -> Result<Vec<Attachment>, ApiError> {
    let id = &message.summary.id;
    let file = if wanted.len() > 1 {
        MessageFile::parse(read(store.raw(account, id).await?).await?).ok()
    } else {
        None
    };
    let mut attachments = Vec::with_capacity(wanted.len());
    for attachment in wanted {
        let (index, listed) = message
            .attachments
            .iter()
            .enumerate()
            .find(|(_, listed)| listed.id == *attachment)
            .ok_or(MailError::AttachmentNotFound)?;
        let held = file
            .as_ref()
            .and_then(|file| file.mail().attachments.get(index))
            .filter(|held| held.filename == listed.filename)
            .filter(|held| u64::try_from(held.bytes.len()) == Ok(listed.size));
        attachments.push(Attachment {
            filename: listed
                .filename
                .clone()
                .map_or_else(|| checked("filename", "attachment".to_owned()), Ok)?,
            media_type: listed.media_type.clone(),
            bytes: match held {
                Some(held) => held.bytes.clone(),
                None => read(store.attachment(account, id, attachment).await?).await?,
            },
        });
    }
    Ok(attachments)
}

async fn attachments_of(
    store: &dyn Mail,
    account: &AccountId,
    inputs: Vec<AttachmentInput>,
) -> Result<Vec<Attachment>, ApiError> {
    let mut wanted: HashMap<MessageId, Vec<AttachmentId>> = HashMap::new();
    for input in &inputs {
        if let AttachmentInput::Reference {
            message,
            attachment,
        } = input
        {
            let from = wanted.entry(message.clone()).or_default();
            from.push(attachment.clone());
        }
    }
    let mut referenced = HashMap::with_capacity(wanted.len());
    for (message, wanted) in wanted {
        let stored = store.get(account, &message).await?;
        let found = stored_attachments(store, account, &stored, &wanted).await?;
        referenced.insert(message, found.into_iter());
    }
    let mut attachments = Vec::with_capacity(inputs.len());
    for input in inputs {
        attachments.push(match input {
            AttachmentInput::File {
                filename,
                media_type,
                content_base64,
            } => Attachment {
                filename: checked("filename", filename)?,
                media_type: checked::<MediaType, _>("mediaType", media_type)?,
                bytes: Bytes::from(
                    STANDARD
                        .decode(content_base64)
                        .map_err(|error| ApiError::invalid("contentBase64", error))?,
                ),
            },
            AttachmentInput::Reference { message, .. } => referenced
                .get_mut(&message)
                .and_then(Iterator::next)
                .ok_or(MailError::AttachmentNotFound)?,
            AttachmentInput::Upload { upload } => {
                let uploaded = store.uploaded(account, &upload).await?;
                Attachment {
                    filename: uploaded.filename,
                    media_type: uploaded.blob.media_type.clone(),
                    bytes: read(uploaded.blob).await?,
                }
            }
        });
    }
    Ok(attachments)
}

async fn outgoing(
    gateway: &Gateway,
    store: &dyn Mail,
    account: &AccountId,
    draft: Draft,
) -> Result<Outgoing, ApiError> {
    let attachments = attachments_of(store, account, draft.attachments).await?;
    Ok(Outgoing {
        from: sender(gateway, account).await?,
        to: mailbox_inputs("to", draft.to)?,
        cc: mailbox_inputs("cc", draft.cc)?,
        bcc: mailbox_inputs("bcc", draft.bcc)?,
        reply_to: mailbox_inputs("replyTo", draft.reply_to)?,
        subject: checked("subject", draft.subject)?,
        html: draft.html,
        text: draft.text,
        in_reply_to: draft.in_reply_to,
        references: draft.references,
        attachments,
        invitation: None,
        message_id: new_message_id(gateway)?,
        date: gateway.platform.now(),
    })
}

fn sendable(outgoing: Outgoing) -> Result<MessageFile, ApiError> {
    if outgoing.to.is_empty() && outgoing.cc.is_empty() && outgoing.bcc.is_empty() {
        return Err(ApiError::bad_request("a message needs a recipient"));
    }
    file_of(outgoing)
}

fn file_of(outgoing: Outgoing) -> Result<MessageFile, ApiError> {
    let raw = compose(&outgoing).map_err(|error| ApiError::unavailable(&error))?;
    drop(outgoing);
    MessageFile::parse(raw).map_err(ApiError::bad_request)
}

pub async fn deliver(
    gateway: &Arc<Gateway>,
    store: &dyn Mail,
    account: &AccountId,
    outgoing: Outgoing,
) -> Result<Sent, ApiError> {
    let file = sendable(outgoing)?;
    let sent = store.send(account, file, sent_placement(), None).await?;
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
    pub id: MessageId,
}

#[utoipa::path(
    post,
    path = "/v2/mail/drafts",
    request_body = Draft,
    responses(
        (status = 201, description = "The draft is saved", body = DraftSaved),
        (status = 400, description = "A value is refused", body = ErrorBody),
        (status = 404, description = "An attachment names a file that is not there", body = ErrorBody),
        (status = 409, description = "An attachment names an upload that is not completed", body = ErrorBody),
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
    let file = file_of(outgoing(&gateway, store.as_ref(), &account, draft).await?)?;
    let id = store
        .store(&account, &file, draft_placement(), None)
        .await?;
    let now = gateway.platform.now();
    notify::record(
        &gateway,
        &account,
        vec![created(id.clone(), Folder::Drafts, now)],
    )
    .await?;
    Ok((StatusCode::CREATED, Json(DraftSaved { id })))
}

async fn is_draft(store: &dyn Mail, account: &AccountId, id: &MessageId) -> Result<(), ApiError> {
    let placed = store.folders(account, &one(id.clone())?).await?;
    if placed
        .iter()
        .any(|placed| &placed.id == id && placed.folder == Folder::Drafts)
    {
        Ok(())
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
        (status = 404, description = "No draft has that id, or an attachment names a file that is not there", body = ErrorBody),
        (status = 409, description = "An attachment names an upload that is not completed", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn replace_draft(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<MessageId>,
    JsonBody(draft): JsonBody<Draft>,
) -> Result<Json<DraftSaved>, ApiError> {
    is_draft(store.as_ref(), &account, &id).await?;
    let file = file_of(outgoing(&gateway, store.as_ref(), &account, draft).await?)?;
    store
        .replace(&account, &id, file, draft_placement())
        .await?;
    let now = gateway.platform.now();
    notify::record(
        &gateway,
        &account,
        vec![moved(id.clone(), Folder::Drafts, Folder::Drafts, now)],
    )
    .await?;
    Ok(Json(DraftSaved { id }))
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
    Segments(id): Segments<MessageId>,
) -> Result<StatusCode, ApiError> {
    is_draft(store.as_ref(), &account, &id).await?;
    remove(&gateway, store.as_ref(), &account, one(id)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stored_draft(
    gateway: &Gateway,
    store: &dyn Mail,
    account: &AccountId,
    id: &MessageId,
) -> Result<Outgoing, ApiError> {
    let message = store.get(account, id).await?;
    let held: Vec<AttachmentId> = message
        .attachments
        .iter()
        .map(|attachment| attachment.id.clone())
        .collect();
    let attachments = stored_attachments(store, account, &message, &held).await?;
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
        (status = 200, description = "Sent; id is null when the Sent copy could not be stored", body = Sent),
        (status = 404, description = "No draft has that id", body = ErrorBody),
        (status = 422, description = "The mail provider refused the message, and would again; the error says why", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn send_draft(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    Segments(id): Segments<MessageId>,
) -> Result<Json<Sent>, ApiError> {
    is_draft(store.as_ref(), &account, &id).await?;
    let file = sendable(stored_draft(&gateway, store.as_ref(), &account, &id).await?)?;
    let sent = store
        .send(&account, file, sent_placement(), Some(&id))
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
    Ok(Json(sent))
}

#[utoipa::path(
    post,
    path = "/v2/mail/send",
    request_body = Draft,
    responses(
        (status = 200, description = "Sent; id is null when the Sent copy could not be stored", body = Sent),
        (status = 400, description = "A value is refused", body = ErrorBody),
        (status = 404, description = "An attachment names a file that is not there", body = ErrorBody),
        (status = 409, description = "An attachment names an upload that is not completed", body = ErrorBody),
        (status = 422, description = "The mail provider refused the message, and would again; the error says why", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn send(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Mail>>,
    Account(account): Account,
    JsonBody(draft): JsonBody<Draft>,
) -> Result<Json<Sent>, ApiError> {
    let outgoing = outgoing(&gateway, store.as_ref(), &account, draft).await?;
    let sent = deliver(&gateway, store.as_ref(), &account, outgoing).await?;
    Ok(Json(sent))
}

#[cfg(test)]
mod tests;
