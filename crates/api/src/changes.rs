use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use jiff::Timestamp;
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::meta::Resource;
use serde::Deserialize;
use utoipa::IntoParams;

use crate::auth::Account;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{Params, parsed};
use crate::gateway::Gateway;
use crate::wire::{ChangeItem, list, next, page_of};

list!(ChangeList, ChangeItem);

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ChangesParams {
    #[param(value_type = String, format = DateTime)]
    since: String,
    cursor: Option<String>,
    limit: Option<u16>,
}

async fn changes(
    gateway: &Gateway,
    account: &AccountId,
    resource: Resource,
    params: ChangesParams,
) -> Result<Json<ChangeList>, ApiError> {
    let since: Timestamp = parsed("since", &params.since)?;
    let (cursor, limit) = page_of(params.cursor, params.limit)?;
    if let Some(oldest) = gateway.changes.oldest(account, resource).await?
        && since < oldest
    {
        return Err(ApiError::gone(
            "the gateway keeps no changes that old; read the whole listing again",
        ));
    }
    let page = gateway
        .changes
        .since(account, resource, since, cursor, limit)
        .await?;
    Ok(Json(ChangeList {
        items: page.items.iter().map(ChangeItem::from).collect(),
        next: next(page.next),
    }))
}

#[utoipa::path(
    get,
    path = "/v2/mail/changes",
    params(ChangesParams),
    responses(
        (status = 200, description = "Changes since the given time", body = ChangeList),
        (status = 410, description = "The time is older than the changes kept", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "mail"
)]
pub async fn mail_changes(
    State(gateway): State<Arc<Gateway>>,
    Account(account): Account,
    Params(params): Params<ChangesParams>,
) -> Result<Json<ChangeList>, ApiError> {
    changes(&gateway, &account, Resource::Mail, params).await
}

#[utoipa::path(
    get,
    path = "/v2/drive/changes",
    params(ChangesParams),
    responses(
        (status = 200, description = "Changes since the given time", body = ChangeList),
        (status = 410, description = "The time is older than the changes kept", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "drive"
)]
pub async fn drive_changes(
    State(gateway): State<Arc<Gateway>>,
    Account(account): Account,
    Params(params): Params<ChangesParams>,
) -> Result<Json<ChangeList>, ApiError> {
    changes(&gateway, &account, Resource::Drive, params).await
}

#[utoipa::path(
    get,
    path = "/v2/calendar/changes",
    params(ChangesParams),
    responses(
        (status = 200, description = "Changes since the given time", body = ChangeList),
        (status = 410, description = "The time is older than the changes kept", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn calendar_changes(
    State(gateway): State<Arc<Gateway>>,
    Account(account): Account,
    Params(params): Params<ChangesParams>,
) -> Result<Json<ChangeList>, ApiError> {
    changes(&gateway, &account, Resource::Calendar, params).await
}

#[utoipa::path(
    get,
    path = "/v2/contacts/changes",
    params(ChangesParams),
    responses(
        (status = 200, description = "Changes since the given time", body = ChangeList),
        (status = 410, description = "The time is older than the changes kept", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "contacts"
)]
pub async fn contacts_changes(
    State(gateway): State<Arc<Gateway>>,
    Account(account): Account,
    Params(params): Params<ChangesParams>,
) -> Result<Json<ChangeList>, ApiError> {
    changes(&gateway, &account, Resource::Contacts, params).await
}

#[cfg(test)]
mod tests;
