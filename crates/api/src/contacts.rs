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
use jiff::civil::Date;
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::calendar::TimeZoneName;
use metis_gateway_contract::change::{Change, ChangeKind, ItemChange};
use metis_gateway_contract::contacts::{
    Contact, ContactCard, ContactTerm, Contacts, Group, LabeledEmail, LabeledValue, LookupEmails,
    Name, PostalAddress,
};
use metis_gateway_contract::id::{AccountId, ContactId, GroupId};
use metis_gateway_contract::name::ShortName;
use metis_gateway_contract::page::{Limit, MAX_LIMIT};
use metis_gateway_contract::search::parse_search;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::Account;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{JsonBody, Params, Segments, parsed};
use crate::gateway::Gateway;
use crate::mail::SearchRequest;
use crate::notify;
use crate::wire::{PageParams, list, next, page_of};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct NameView {
    pub display: String,
    pub given: Option<String>,
    pub middle: Option<String>,
    pub family: Option<String>,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct EmailView {
    pub label: Option<String>,
    pub address: String,
    pub primary: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct ValueView {
    pub label: Option<String>,
    pub value: String,
    pub primary: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct AddressView {
    pub label: Option<String>,
    pub street: Option<String>,
    pub locality: Option<String>,
    pub region: Option<String>,
    pub postal_code: Option<String>,
    pub country: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct CardView {
    pub name: NameView,
    pub nickname: Option<String>,
    pub organization: Option<String>,
    pub department: Option<String>,
    pub title: Option<String>,
    pub emails: Vec<EmailView>,
    pub phones: Vec<ValueView>,
    pub addresses: Vec<AddressView>,
    pub urls: Vec<ValueView>,
    #[schema(value_type = Option<String>, format = Date)]
    pub birthday: Option<Date>,
    pub notes: Option<String>,
    pub groups: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContactView {
    pub id: String,
    pub etag: String,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    #[serde(flatten)]
    pub card: CardView,
}

fn value_view(value: &LabeledValue) -> ValueView {
    ValueView {
        label: value.label.clone(),
        value: value.value.clone(),
        primary: value.primary,
    }
}

impl From<&Contact> for ContactView {
    fn from(contact: &Contact) -> Self {
        let card = &contact.card;
        Self {
            id: contact.id.to_string(),
            etag: quoted(contact),
            updated_at: contact.updated_at,
            card: CardView {
                name: NameView {
                    display: card.name.display.clone(),
                    given: card.name.given.clone(),
                    middle: card.name.middle.clone(),
                    family: card.name.family.clone(),
                    prefix: card.name.prefix.clone(),
                    suffix: card.name.suffix.clone(),
                },
                nickname: card.nickname.clone(),
                organization: card.organization.clone(),
                department: card.department.clone(),
                title: card.title.clone(),
                emails: card
                    .emails
                    .iter()
                    .map(|email| EmailView {
                        label: email.label.clone(),
                        address: email.address.to_string(),
                        primary: email.primary,
                    })
                    .collect(),
                phones: card.phones.iter().map(value_view).collect(),
                addresses: card
                    .addresses
                    .iter()
                    .map(|address| AddressView {
                        label: address.label.clone(),
                        street: address.street.clone(),
                        locality: address.locality.clone(),
                        region: address.region.clone(),
                        postal_code: address.postal_code.clone(),
                        country: address.country.clone(),
                    })
                    .collect(),
                urls: card.urls.iter().map(value_view).collect(),
                birthday: card.birthday,
                notes: card.notes.clone(),
                groups: card.groups.iter().map(ToString::to_string).collect(),
            },
        }
    }
}

fn labeled(values: Vec<ValueView>) -> Vec<LabeledValue> {
    values
        .into_iter()
        .map(|value| LabeledValue {
            label: value.label,
            value: value.value,
            primary: value.primary,
        })
        .collect()
}

fn card_of(view: CardView) -> Result<ContactCard, ApiError> {
    Ok(ContactCard {
        name: Name {
            display: view.name.display,
            given: view.name.given,
            middle: view.name.middle,
            family: view.name.family,
            prefix: view.name.prefix,
            suffix: view.name.suffix,
        },
        nickname: view.nickname,
        organization: view.organization,
        department: view.department,
        title: view.title,
        emails: view
            .emails
            .into_iter()
            .map(|email| {
                Ok(LabeledEmail {
                    label: email.label,
                    address: parsed::<EmailAddress, _>("emails", &email.address)?,
                    primary: email.primary,
                })
            })
            .collect::<Result<_, ApiError>>()?,
        phones: labeled(view.phones),
        addresses: view
            .addresses
            .into_iter()
            .map(|address| PostalAddress {
                label: address.label,
                street: address.street,
                locality: address.locality,
                region: address.region,
                postal_code: address.postal_code,
                country: address.country,
            })
            .collect(),
        urls: labeled(view.urls),
        birthday: view.birthday,
        notes: view.notes,
        groups: view
            .groups
            .iter()
            .map(|group| parsed::<GroupId, _>("groups", group))
            .collect::<Result<_, _>>()?,
    })
}

list!(ContactList, ContactView);

fn quoted(contact: &Contact) -> String {
    format!("\"{}\"", contact.etag)
}

fn entity_tag(contact: &Contact) -> Option<EntityTag> {
    quoted(contact).parse().ok()
}

fn with_etag(status: StatusCode, contact: &Contact) -> Response {
    let mut response = (status, Json(ContactView::from(contact))).into_response();
    if let Ok(value) = quoted(contact).parse() {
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
    let (cursor, limit) = params.read()?;
    let page = store.list(&account, cursor, limit).await?;
    Ok(Json(ContactList {
        items: page.items.iter().map(ContactView::from).collect(),
        next: next(page.next),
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
    request_body = CardView,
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
    JsonBody(card): JsonBody<CardView>,
) -> Result<Response, ApiError> {
    let contact = store.create(&account, card_of(card)?).await?;
    record(&gateway, &account, contact.id.clone(), ChangeKind::Created).await?;
    Ok(with_etag(StatusCode::CREATED, &contact))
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
    Segments(id): Segments<String>,
) -> Result<Response, ApiError> {
    let id: ContactId = parsed("id", &id)?;
    let contact = store.get(&account, &id).await?;
    Ok(with_etag(StatusCode::OK, &contact))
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
    let passes = entity_tag(&current).is_some_and(|tag| condition.precondition_passes(&tag));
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
    request_body = CardView,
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
    Segments(id): Segments<String>,
    headers: HeaderMap,
    condition: Option<TypedHeader<IfMatch>>,
    JsonBody(card): JsonBody<CardView>,
) -> Result<Response, ApiError> {
    let id: ContactId = parsed("id", &id)?;
    let current = matched(store.as_ref(), &account, &id, &headers, condition).await?;
    let contact = store
        .replace(&account, &id, card_of(card)?, &current.etag)
        .await?;
    record(&gateway, &account, id, ChangeKind::Updated).await?;
    Ok(with_etag(StatusCode::OK, &contact))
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
    Segments(id): Segments<String>,
    headers: HeaderMap,
    condition: Option<TypedHeader<IfMatch>>,
) -> Result<StatusCode, ApiError> {
    let id: ContactId = parsed("id", &id)?;
    let current = matched(store.as_ref(), &account, &id, &headers, condition).await?;
    store.delete(&account, &id, &current.etag).await?;
    record(&gateway, &account, id, ChangeKind::Deleted).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LookupRequest {
    emails: Vec<String>,
}

#[utoipa::path(
    post,
    path = "/v2/contacts/lookup",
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
    let emails = body
        .emails
        .iter()
        .map(|email| parsed::<EmailAddress, _>("emails", email))
        .collect::<Result<Vec<_>, _>>()?;
    let emails =
        LookupEmails::try_from(emails).map_err(|error| ApiError::invalid("emails", error))?;
    let found = store.lookup(&account, &emails).await?;
    Ok(Json(ContactList {
        items: found.iter().map(ContactView::from).collect(),
        next: None,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GroupView {
    pub id: String,
    pub name: String,
}

impl From<Group> for GroupView {
    fn from(group: Group) -> Self {
        Self {
            id: group.id.to_string(),
            name: group.name.to_string(),
        }
    }
}

list!(GroupList, GroupView);

#[derive(Debug, Deserialize, ToSchema)]
pub struct GroupBody {
    name: String,
}

#[utoipa::path(
    get,
    path = "/v2/contacts/groups",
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
        items: groups.into_iter().map(GroupView::from).collect(),
        next: None,
    }))
}

#[utoipa::path(
    post,
    path = "/v2/contacts/groups",
    request_body = GroupBody,
    responses(
        (status = 201, description = "The new group", body = GroupView),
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
) -> Result<(StatusCode, Json<GroupView>), ApiError> {
    let name: ShortName = parsed("name", &body.name)?;
    let group = store.create_group(&account, name).await?;
    Ok((StatusCode::CREATED, Json(group.into())))
}

#[utoipa::path(
    patch,
    path = "/v2/contacts/groups/{id}",
    params(("id" = String, Path, description = "The group's id")),
    request_body = GroupBody,
    responses(
        (status = 200, description = "The renamed group", body = GroupView),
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
    Segments(id): Segments<String>,
    JsonBody(body): JsonBody<GroupBody>,
) -> Result<Json<GroupView>, ApiError> {
    let id: GroupId = parsed("id", &id)?;
    let name: ShortName = parsed("name", &body.name)?;
    Ok(Json(store.rename_group(&account, &id, name).await?.into()))
}

#[utoipa::path(
    delete,
    path = "/v2/contacts/groups/{id}",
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
    Segments(id): Segments<String>,
) -> Result<StatusCode, ApiError> {
    let id: GroupId = parsed("id", &id)?;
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
    let zone: TimeZoneName = crate::extract::checked("timeZone", request.time_zone)?;
    let query = parse_search::<ContactTerm>(&request.query, zone)
        .map_err(|error| ApiError::invalid("query", error))?;
    let (cursor, limit) = page_of(request.cursor, request.limit)?;
    let page = store.search(&account, query, cursor, limit).await?;
    Ok(Json(ContactList {
        items: page.items.iter().map(ContactView::from).collect(),
        next: next(page.next),
    }))
}

#[cfg(test)]
mod tests;
