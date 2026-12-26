mod vcard;

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, ETAG, IF_MATCH};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum_extra::TypedHeader;
use axum_extra::headers::{ETag as EntityTag, IfMatch};
use jiff::Timestamp;
use metis_gateway_contract::change::{Change, ChangeKind, ItemChange};
use metis_gateway_contract::contacts::{
    Contact, ContactCard, ContactTerm, Contacts, Group, LookupEmails,
};
use metis_gateway_contract::id::{AccountId, ContactId, GroupId};
use metis_gateway_contract::name::ShortName;
use metis_gateway_contract::page::{Limit, MAX_LIMIT};
use metis_gateway_contract::search::parse_search;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::Account;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{JsonBody, Params, Segments};
use crate::gateway::Gateway;
use crate::mail::SearchRequest;
use crate::notify;
use crate::wire::{PageParams, list};

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContactView {
    pub id: ContactId,
    pub etag: String,
    pub updated_at: Timestamp,
    #[serde(flatten)]
    pub card: ContactCard,
}

impl From<Contact> for ContactView {
    fn from(contact: Contact) -> Self {
        Self {
            etag: quoted(&contact),
            id: contact.id,
            updated_at: contact.updated_at,
            card: contact.card,
        }
    }
}

list!(ContactList, ContactView);

fn quoted(contact: &Contact) -> String {
    format!("\"{}\"", contact.etag)
}

fn with_etag(status: StatusCode, contact: Contact) -> Response {
    let etag = quoted(&contact).parse();
    let mut response = (status, Json(ContactView::from(contact))).into_response();
    if let Ok(value) = etag {
        response.headers_mut().insert(ETAG, value);
    }
    response
}

async fn record(
    gateway: &Arc<Gateway>,
    account: &AccountId,
    id: ContactId,
    kind: ChangeKind,
) -> Result<(), ApiError> {
    let at = gateway.platform.now();
    notify::record(
        gateway,
        account,
        vec![Change::Contacts(ItemChange { id, kind, at })],
    )
    .await
}

#[utoipa::path(
    get,
    path = "/v2/contacts/cards",
    params(PageParams),
    responses((status = 200, description = "One page of contacts", body = ContactList)),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn list_cards(
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
    Params(params): Params<PageParams>,
) -> Result<Json<ContactList>, ApiError> {
    let limit = params.limit.unwrap_or_default();
    let page = store.list(&account, params.cursor, limit).await?;
    Ok(Json(ContactList {
        items: page.items.into_iter().map(ContactView::from).collect(),
        next: page.next,
    }))
}

#[utoipa::path(
    get,
    path = "/v2/contacts/export",
    responses((status = 200, description = "Every contact in one vCard 3.0 file", body = String, content_type = "text/vcard")),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn export(
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
) -> Result<Response, ApiError> {
    let groups = store.groups(&account).await?;
    let limit = Limit::try_from(MAX_LIMIT).unwrap_or_default();
    let mut contacts = Vec::new();
    let mut cursor = None;
    loop {
        let page = store.list(&account, cursor, limit).await?;
        contacts.extend(page.items);
        if page.next.is_none() {
            break;
        }
        cursor = page.next;
    }
    let file = vcard::write(&contacts, &groups).map_err(|error| ApiError::unavailable(&error))?;
    Ok((
        [
            (CONTENT_TYPE, "text/vcard; charset=utf-8"),
            (CONTENT_DISPOSITION, "attachment; filename=\"contacts.vcf\""),
        ],
        file,
    )
        .into_response())
}

#[utoipa::path(
    post,
    path = "/v2/contacts/cards",
    request_body = ContactCard,
    responses(
        (status = 201, description = "The new contact, with its etag", body = ContactView),
        (status = 400, description = "A value is refused", body = ErrorBody),
        (status = 404, description = "No group has one of the ids in groups", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn create_card(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
    JsonBody(card): JsonBody<ContactCard>,
) -> Result<Response, ApiError> {
    let contact = store.create(&account, card).await?;
    record(&gateway, &account, contact.id.clone(), ChangeKind::Created).await?;
    Ok(with_etag(StatusCode::CREATED, contact))
}

#[utoipa::path(
    get,
    path = "/v2/contacts/cards/{id}",
    params(("id" = String, Path, description = "The contact's id")),
    responses(
        (status = 200, description = "The contact, with its etag", body = ContactView),
        (status = 404, description = "No contact has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn get_card(
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
    Segments(id): Segments<ContactId>,
) -> Result<Response, ApiError> {
    let contact = store.get(&account, &id).await?;
    Ok(with_etag(StatusCode::OK, contact))
}

async fn matched(
    store: &dyn Contacts,
    account: &AccountId,
    id: &ContactId,
    headers: &HeaderMap,
    condition: Option<TypedHeader<IfMatch>>,
) -> Result<Contact, ApiError> {
    let required = || ApiError::bad_request("If-Match with the contact's etag is required");
    if !headers.contains_key(IF_MATCH) {
        return Err(required());
    }
    let TypedHeader(condition) = condition.ok_or_else(required)?;
    let current = store.get(account, id).await?;
    let passes = quoted(&current)
        .parse::<EntityTag>()
        .is_ok_and(|tag| condition.precondition_passes(&tag));
    if passes {
        Ok(current)
    } else {
        Err(ApiError::precondition_failed(
            "the contact changed since that etag was read",
        ))
    }
}

#[utoipa::path(
    put,
    path = "/v2/contacts/cards/{id}",
    params(
        ("id" = String, Path, description = "The contact's id"),
        ("If-Match" = String, Header, description = "The contact's etag, or *"),
    ),
    request_body = ContactCard,
    responses(
        (status = 200, description = "The contact after the change, with its new etag", body = ContactView),
        (status = 404, description = "No contact has that id, or no group has one of the ids in groups", body = ErrorBody),
        (status = 412, description = "The etag does not match", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn replace_card(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
    Segments(id): Segments<ContactId>,
    headers: HeaderMap,
    condition: Option<TypedHeader<IfMatch>>,
    JsonBody(card): JsonBody<ContactCard>,
) -> Result<Response, ApiError> {
    let current = matched(store.as_ref(), &account, &id, &headers, condition).await?;
    let contact = store.replace(&account, &id, card, &current.etag).await?;
    record(&gateway, &account, id, ChangeKind::Updated).await?;
    Ok(with_etag(StatusCode::OK, contact))
}

#[utoipa::path(
    delete,
    path = "/v2/contacts/cards/{id}",
    params(
        ("id" = String, Path, description = "The contact's id"),
        ("If-Match" = String, Header, description = "The contact's etag, or *"),
    ),
    responses(
        (status = 204, description = "The contact is deleted"),
        (status = 404, description = "No contact has that id", body = ErrorBody),
        (status = 412, description = "The etag does not match", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn delete_card(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
    Segments(id): Segments<ContactId>,
    headers: HeaderMap,
    condition: Option<TypedHeader<IfMatch>>,
) -> Result<StatusCode, ApiError> {
    let current = matched(store.as_ref(), &account, &id, &headers, condition).await?;
    store.delete(&account, &id, &current.etag).await?;
    record(&gateway, &account, id, ChangeKind::Deleted).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LookupRequest {
    emails: LookupEmails,
}

#[utoipa::path(
    post,
    path = "/v2/contacts/lookup",
    operation_id = "contacts_lookup",
    request_body = LookupRequest,
    responses((status = 200, description = "Contacts holding any of the addresses", body = ContactList)),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn lookup(
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
    JsonBody(body): JsonBody<LookupRequest>,
) -> Result<Json<ContactList>, ApiError> {
    let found = store.lookup(&account, &body.emails).await?;
    Ok(Json(ContactList {
        items: found.into_iter().map(ContactView::from).collect(),
        next: None,
    }))
}

list!(GroupList, Group);

#[derive(Debug, Deserialize, ToSchema)]
pub struct GroupBody {
    name: ShortName,
}

#[utoipa::path(
    get,
    path = "/v2/contacts/groups",
    operation_id = "contacts_groups",
    responses((status = 200, description = "Every contact group", body = GroupList)),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn groups(
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
) -> Result<Json<GroupList>, ApiError> {
    let groups = store.groups(&account).await?;
    Ok(Json(GroupList {
        items: groups,
        next: None,
    }))
}

#[utoipa::path(
    post,
    path = "/v2/contacts/groups",
    operation_id = "contacts_create_group",
    request_body = GroupBody,
    responses(
        (status = 201, description = "The new group", body = Group),
        (status = 400, description = "The name is refused", body = ErrorBody),
        (status = 409, description = "A group with that name exists", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn create_group(
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
    JsonBody(body): JsonBody<GroupBody>,
) -> Result<(StatusCode, Json<Group>), ApiError> {
    let group = store.create_group(&account, body.name).await?;
    Ok((StatusCode::CREATED, Json(group)))
}

#[utoipa::path(
    patch,
    path = "/v2/contacts/groups/{id}",
    params(("id" = String, Path, description = "The group's id")),
    request_body = GroupBody,
    responses(
        (status = 200, description = "The renamed group", body = Group),
        (status = 400, description = "The name is refused", body = ErrorBody),
        (status = 404, description = "No group has that id", body = ErrorBody),
        (status = 409, description = "A group with that name exists", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn rename_group(
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
    Segments(id): Segments<GroupId>,
    JsonBody(body): JsonBody<GroupBody>,
) -> Result<Json<Group>, ApiError> {
    Ok(Json(store.rename_group(&account, &id, body.name).await?))
}

#[utoipa::path(
    delete,
    path = "/v2/contacts/groups/{id}",
    operation_id = "contacts_delete_group",
    params(("id" = String, Path, description = "The group's id")),
    responses(
        (status = 204, description = "The group is deleted; its contacts stay"),
        (status = 404, description = "No group has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn delete_group(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
    Segments(id): Segments<GroupId>,
) -> Result<StatusCode, ApiError> {
    let at = gateway.platform.now();
    let left = store
        .delete_group(&account, &id)
        .await?
        .into_iter()
        .map(|id| {
            Change::Contacts(ItemChange {
                id,
                kind: ChangeKind::Updated,
                at,
            })
        })
        .collect();
    notify::record(&gateway, &account, left).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v2/contacts/search",
    operation_id = "contacts_search",
    request_body = SearchRequest,
    responses(
        (status = 200, description = "Matching contacts", body = ContactList),
        (status = 400, description = "The query or time zone is refused", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn search(
    State(store): State<Arc<dyn Contacts>>,
    Account(account): Account,
    JsonBody(request): JsonBody<SearchRequest>,
) -> Result<Json<ContactList>, ApiError> {
    let query = parse_search::<ContactTerm>(&request.query, request.time_zone)
        .map_err(|error| ApiError::invalid("query", error))?;
    let limit = request.limit.unwrap_or_default();
    let page = store.search(&account, query, request.cursor, limit).await?;
    Ok(Json(ContactList {
        items: page.items.into_iter().map(ContactView::from).collect(),
        next: page.next,
    }))
}

#[cfg(test)]
mod tests;
