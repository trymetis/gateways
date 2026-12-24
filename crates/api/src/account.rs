use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use metis_gateway_contract::account::{AccountIdentity, AccountProfile, Avatar, DisplayName};
use metis_gateway_contract::edit::Edit;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::AccountAccess;
use crate::avatar;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{JsonBody, RawBody};
use crate::gateway::Gateway;

#[derive(Debug, Serialize, ToSchema)]
pub struct Profile {
    #[serde(flatten)]
    pub identity: AccountIdentity,
    pub email: String,
    pub image: String,
}

fn profile(gateway: &Gateway, profile: AccountProfile) -> Profile {
    let name = &profile.identity.name;
    Profile {
        email: format!("{name}@{}", gateway.settings.domain),
        image: profile
            .avatar
            .as_ref()
            .map_or_else(|| avatar::generated(name), avatar::uploaded),
        identity: profile.identity,
    }
}

#[utoipa::path(
    get,
    path = "/v2/account",
    responses((status = 200, description = "The signed-in account", body = Profile)),
    security(("account" = [])),
    tag = "account"
)]
pub async fn get_account(
    State(gateway): State<Arc<Gateway>>,
    access: AccountAccess,
) -> Result<Json<Profile>, ApiError> {
    let found = gateway.accounts.profile(&access.account).await?;
    Ok(Json(profile(&gateway, found)))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountPatch {
    #[serde(default)]
    #[schema(value_type = Option<DisplayName>)]
    display_name: Edit<DisplayName>,
}

#[utoipa::path(
    patch,
    path = "/v2/account",
    request_body = AccountPatch,
    responses(
        (status = 200, description = "The account after the change", body = Profile),
        (status = 400, description = "The display name is refused", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "account"
)]
pub async fn patch_account(
    State(gateway): State<Arc<Gateway>>,
    access: AccountAccess,
    JsonBody(patch): JsonBody<AccountPatch>,
) -> Result<Json<Profile>, ApiError> {
    let display_name = match patch.display_name {
        Edit::Keep => None,
        Edit::Clear => Some(None),
        Edit::Set(name) => Some(Some(name)),
    };
    if let Some(display_name) = display_name {
        gateway
            .accounts
            .set_display_name(&access.account, display_name)
            .await?;
    }
    let found = gateway.accounts.profile(&access.account).await?;
    Ok(Json(profile(&gateway, found)))
}

#[utoipa::path(
    put,
    path = "/v2/account/avatar",
    request_body(content = Vec<u8>, content_type = "image/webp"),
    responses(
        (status = 204, description = "The avatar is stored"),
        (status = 400, description = "Not a WebP of the right size", body = ErrorBody),
        (status = 413, description = "The image is too large", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "account"
)]
pub async fn put_avatar(
    State(gateway): State<Arc<Gateway>>,
    access: AccountAccess,
    RawBody(body): RawBody,
) -> Result<StatusCode, ApiError> {
    let image = Avatar::try_from(body).map_err(|error| match error {
        metis_gateway_contract::account::AvatarError::TooLarge => ApiError::too_large(error),
        other => ApiError::bad_request(other),
    })?;
    gateway.accounts.set_avatar(&access.account, image).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/v2/account/avatar",
    responses((status = 204, description = "The generated avatar is used again")),
    security(("account" = [])),
    tag = "account"
)]
pub async fn delete_avatar(
    State(gateway): State<Arc<Gateway>>,
    access: AccountAccess,
) -> Result<StatusCode, ApiError> {
    gateway.accounts.clear_avatar(&access.account).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
