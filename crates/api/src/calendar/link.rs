use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use metis_gateway_contract::account::{AccountProfile, AccountsError};
use metis_gateway_contract::calendar::{
    Calendar, CalendarError, CalendarLink, Event, EventDraft, LinkSecret,
};
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::slug::Slug;
use serde::Serialize;
use utoipa::ToSchema;

use super::ics::{self, Part};
use super::{drained, store_limit};
use crate::auth::Account;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{Segments, checked};
use crate::gateway::Gateway;
use crate::token;

const EXTENSION: &str = ".ics";
const CALENDAR_TYPE: &str = "text/calendar; charset=utf-8";
const ALWAYS_ASK: &str = "private, no-cache";

#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarLinkView {
    pub link: Option<String>,
}

pub fn address(gateway: &Gateway, secret: &LinkSecret) -> String {
    let path = format!("/calendar/{}{EXTENSION}", secret.expose());
    gateway.settings.url(&path)
}

fn fresh(gateway: &Gateway, group: Option<Slug>) -> Result<CalendarLink, ApiError> {
    let secret = token::random(gateway.platform.as_ref(), token::CALENDAR_LINK_PREFIX)?;
    Ok(CalendarLink {
        group,
        secret: checked("link", secret)?,
    })
}

fn shown(gateway: &Gateway, link: &CalendarLink) -> Json<CalendarLinkView> {
    Json(CalendarLinkView {
        link: Some(address(gateway, &link.secret)),
    })
}

async fn read(
    gateway: &Gateway,
    store: &dyn Calendar,
    account: &AccountId,
    group: Option<Slug>,
) -> Result<Json<CalendarLinkView>, ApiError> {
    if let Some(slug) = &group
        && !store
            .groups(account)
            .await?
            .iter()
            .any(|known| &known.slug == slug)
    {
        return Err(CalendarError::GroupNotFound.into());
    }
    let links = store.links(account).await?;
    Ok(Json(CalendarLinkView {
        link: links
            .iter()
            .find(|link| link.group == group)
            .map(|link| address(gateway, &link.secret)),
    }))
}

async fn create(
    gateway: &Gateway,
    store: &dyn Calendar,
    account: &AccountId,
    group: Option<Slug>,
) -> Result<(StatusCode, Json<CalendarLinkView>), ApiError> {
    let link = fresh(gateway, group)?;
    store.create_link(account, link.clone()).await?;
    tracing::info!(account = %account, group = ?link.group, "a calendar link was created");
    Ok((StatusCode::CREATED, shown(gateway, &link)))
}

async fn reset(
    gateway: &Gateway,
    store: &dyn Calendar,
    account: &AccountId,
    group: Option<Slug>,
) -> Result<Json<CalendarLinkView>, ApiError> {
    let link = fresh(gateway, group)?;
    store.reset_link(account, link.clone()).await?;
    tracing::info!(account = %account, group = ?link.group, "a calendar link was reset");
    Ok(shown(gateway, &link))
}

async fn delete(
    store: &dyn Calendar,
    account: &AccountId,
    group: Option<&Slug>,
) -> Result<StatusCode, ApiError> {
    store.delete_link(account, group).await?;
    tracing::info!(account = %account, ?group, "a calendar link was deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/v2/calendar/link",
    responses((status = 200, description = "The whole calendar's private link, or null", body = CalendarLinkView)),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn get_link(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
) -> Result<Json<CalendarLinkView>, ApiError> {
    read(&gateway, store.as_ref(), &account, None).await
}

#[utoipa::path(
    post,
    path = "/v2/calendar/link",
    responses(
        (status = 201, description = "The new link, which reads the whole calendar without a token", body = CalendarLinkView),
        (status = 409, description = "The calendar already has a link, which is unchanged", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn create_link(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
) -> Result<(StatusCode, Json<CalendarLinkView>), ApiError> {
    create(&gateway, store.as_ref(), &account, None).await
}

#[utoipa::path(
    put,
    path = "/v2/calendar/link",
    responses(
        (status = 200, description = "The link with a new secret; the old address stops working", body = CalendarLinkView),
        (status = 404, description = "The calendar has no link", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn reset_link(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
) -> Result<Json<CalendarLinkView>, ApiError> {
    reset(&gateway, store.as_ref(), &account, None).await
}

#[utoipa::path(
    delete,
    path = "/v2/calendar/link",
    responses(
        (status = 204, description = "The link is deleted and its address stops working"),
        (status = 404, description = "The calendar has no link", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn delete_link(
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
) -> Result<StatusCode, ApiError> {
    delete(store.as_ref(), &account, None).await
}

#[utoipa::path(
    get,
    path = "/v2/calendar/groups/{slug}/link",
    params(("slug" = String, Path, description = "The group's slug")),
    responses(
        (status = 200, description = "The group's private link, or null", body = CalendarLinkView),
        (status = 404, description = "No group has that slug", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn get_group_link(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(slug): Segments<String>,
) -> Result<Json<CalendarLinkView>, ApiError> {
    let group = Some(checked("slug", slug)?);
    read(&gateway, store.as_ref(), &account, group).await
}

#[utoipa::path(
    post,
    path = "/v2/calendar/groups/{slug}/link",
    params(("slug" = String, Path, description = "The group's slug")),
    responses(
        (status = 201, description = "The new link, which reads the group's events without a token", body = CalendarLinkView),
        (status = 404, description = "No group has that slug", body = ErrorBody),
        (status = 409, description = "The group already has a link, which is unchanged", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn create_group_link(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(slug): Segments<String>,
) -> Result<(StatusCode, Json<CalendarLinkView>), ApiError> {
    let group = Some(checked("slug", slug)?);
    create(&gateway, store.as_ref(), &account, group).await
}

#[utoipa::path(
    put,
    path = "/v2/calendar/groups/{slug}/link",
    params(("slug" = String, Path, description = "The group's slug")),
    responses(
        (status = 200, description = "The link with a new secret; the old address stops working", body = CalendarLinkView),
        (status = 404, description = "No group has that slug, or the group has no link", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn reset_group_link(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(slug): Segments<String>,
) -> Result<Json<CalendarLinkView>, ApiError> {
    let group = Some(checked("slug", slug)?);
    reset(&gateway, store.as_ref(), &account, group).await
}

#[utoipa::path(
    delete,
    path = "/v2/calendar/groups/{slug}/link",
    params(("slug" = String, Path, description = "The group's slug")),
    responses(
        (status = 204, description = "The link is deleted and its address stops working"),
        (status = 404, description = "No group has that slug, or the group has no link", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn delete_group_link(
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(slug): Segments<String>,
) -> Result<StatusCode, ApiError> {
    let group: Slug = checked("slug", slug)?;
    delete(store.as_ref(), &account, Some(&group)).await
}

fn no_link() -> ApiError {
    ApiError::not_found("no calendar has that link")
}

async fn owner(gateway: &Gateway, account: &AccountId) -> Result<AccountProfile, ApiError> {
    match gateway.accounts.profile(account).await {
        Err(AccountsError::NotFound | AccountsError::Deleted) => Err(no_link()),
        found => Ok(found?),
    }
}

async fn title(
    store: &dyn Calendar,
    account: &AccountId,
    owner: &AccountProfile,
    group: Option<&Slug>,
) -> Result<String, ApiError> {
    let identity = &owner.identity;
    let person = identity
        .display_name
        .as_ref()
        .map_or_else(|| identity.name.to_string(), ToString::to_string);
    let Some(slug) = group else {
        return Ok(person);
    };
    let groups = store.groups(account).await?;
    let name = groups
        .iter()
        .find(|known| &known.slug == slug)
        .map_or_else(|| slug.to_string(), |known| known.name.to_string());
    Ok(format!("{person} ({name})"))
}

fn part<'a>(draft: &'a EventDraft, event: &Event) -> Part<'a> {
    Part {
        draft,
        attendees: draft.attendees.clone(),
        sequence: draft.scheduling.sequence,
        status: draft.details.status,
        excluded: Vec::new(),
        stamped_at: event.updated_at,
    }
}

#[utoipa::path(
    get,
    path = "/calendar/{file}",
    params(("file" = String, Path, description = "The link's secret followed by .ics")),
    responses(
        (status = 200, description = "Every event the link covers, with its guests, as a calendar file", body = String, content_type = "text/calendar"),
        (status = 404, description = "No calendar has that link", body = ErrorBody),
    ),
    tag = "calendar"
)]
pub async fn linked_calendar(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Segments(file): Segments<String>,
) -> Result<Response, ApiError> {
    let secret = file
        .strip_suffix(EXTENSION)
        .and_then(|secret| LinkSecret::try_from(secret.to_owned()).ok())
        .ok_or_else(no_link)?;
    let (account, group) = store.linked(&secret).await?.ok_or_else(no_link)?;
    let owner = owner(&gateway, &account).await?;
    let title = title(store.as_ref(), &account, &owner, group.as_ref()).await?;
    let events = drained(|cursor| async {
        store
            .every(&account, group.as_ref(), cursor, store_limit())
            .await
            .map_err(ApiError::from)
    })
    .await?;
    let drafts: Vec<EventDraft> = events.iter().map(Event::draft).collect();
    let parts = drafts
        .iter()
        .zip(&events)
        .map(|(draft, event)| part(draft, event))
        .collect();
    let file = ics::publish(&title, parts).map_err(super::expanded)?;
    Ok((
        [(CONTENT_TYPE, CALENDAR_TYPE), (CACHE_CONTROL, ALWAYS_ASK)],
        file,
    )
        .into_response())
}

#[cfg(test)]
mod tests;
