use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use jiff::{SignedDuration, Timestamp};
use metis_gateway_contract::id::{AccountId, SubscriptionId};
use metis_gateway_contract::meta::Resource;
use metis_gateway_contract::oauth::Scope;
use metis_gateway_contract::subscription::{
    SUBSCRIPTION_DAYS, Subscription, SubscriptionTarget, SubscriptionUrl,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::ClientCaller;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{JsonBody, Params, Segments, checked, parsed};
use crate::gateway::Gateway;
use crate::token;
use crate::wire::{FolderName, PageParams, ResourceName, list, next};

const LIFETIME: SignedDuration = SignedDuration::from_hours(SUBSCRIPTION_DAYS * 24);

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewSubscription {
    account: String,
    resource: ResourceName,
    scope: Option<String>,
    url: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedSubscription {
    pub id: String,
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: Timestamp,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionView {
    pub id: String,
    pub account: String,
    pub resource: ResourceName,
    pub scope: Option<String>,
    pub url: String,
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: Timestamp,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub failing_since: Option<Timestamp>,
}

list!(SubscriptionList, SubscriptionView);

fn scope_of(target: &SubscriptionTarget) -> Option<String> {
    match target {
        SubscriptionTarget::Mail(folder) => serde_json::to_value(FolderName::from(*folder))
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned)),
        SubscriptionTarget::Drive(parent) => parent.as_ref().map(ToString::to_string),
        SubscriptionTarget::Calendar(group) => group.as_ref().map(ToString::to_string),
        SubscriptionTarget::Contacts => None,
    }
}

impl From<&Subscription> for SubscriptionView {
    fn from(subscription: &Subscription) -> Self {
        Self {
            id: subscription.id.to_string(),
            account: subscription.account.to_string(),
            resource: subscription.target.resource().into(),
            scope: scope_of(&subscription.target),
            url: subscription.url.to_string(),
            expires_at: subscription.expires_at,
            failing_since: subscription.failing_since,
        }
    }
}

fn target(resource: Resource, scope: Option<String>) -> Result<SubscriptionTarget, ApiError> {
    match (resource, scope) {
        (Resource::Mail, Some(folder)) => {
            serde_json::from_value::<FolderName>(serde_json::Value::String(folder))
                .map(|folder| SubscriptionTarget::Mail(folder.into()))
                .map_err(|_| ApiError::invalid("scope", "a mail scope is a folder such as inbox"))
        }
        (Resource::Mail, None) => Err(ApiError::invalid("scope", "a mail scope names a folder")),
        (Resource::Drive, parent) => parent
            .map(|parent| parsed("scope", &parent))
            .transpose()
            .map(SubscriptionTarget::Drive),
        (Resource::Calendar, group) => group
            .map(|group| checked("scope", group))
            .transpose()
            .map(SubscriptionTarget::Calendar),
        (Resource::Contacts, None) => Ok(SubscriptionTarget::Contacts),
        (Resource::Contacts, Some(_)) => Err(ApiError::invalid("scope", "contacts take no scope")),
    }
}

#[utoipa::path(
    post,
    path = "/v2/subscriptions",
    request_body = NewSubscription,
    responses(
        (status = 201, description = "The subscription", body = CreatedSubscription),
        (status = 400, description = "A value is refused", body = ErrorBody),
        (status = 403, description = "The client may not subscribe to this account or resource", body = ErrorBody),
    ),
    security(("client" = [])),
    tag = "subscriptions"
)]
pub async fn create(
    State(gateway): State<Arc<Gateway>>,
    caller: ClientCaller,
    JsonBody(body): JsonBody<NewSubscription>,
) -> Result<(StatusCode, Json<CreatedSubscription>), ApiError> {
    let account: AccountId = parsed("account", &body.account)?;
    let resource = Resource::from(body.resource);
    if !gateway.serves(resource) {
        return Err(ApiError::invalid(
            "resource",
            "the gateway does not serve it",
        ));
    }
    let target = target(resource, body.scope)?;
    let url: SubscriptionUrl = parsed("url", &body.url)?;
    let client = gateway
        .oauth
        .client(&caller.client)
        .await?
        .ok_or_else(|| ApiError::forbidden("the client no longer exists"))?;
    if !client.push {
        return Err(ApiError::forbidden(
            "this client may not create subscriptions",
        ));
    }
    if !client
        .domain
        .as_ref()
        .is_some_and(|domain| domain.admits(&url.host()))
    {
        return Err(ApiError::invalid(
            "url",
            "the address must be on the client's domain",
        ));
    }
    let granted = gateway
        .oauth
        .grant(&client.id, &account)
        .await?
        .is_some_and(|grant| grant.authorization.scopes.contains(Scope::from(resource)));
    if !granted {
        return Err(ApiError::forbidden(
            "the client holds no grant for this account and resource",
        ));
    }
    let id: SubscriptionId = parsed("id", &token::new_id(gateway.platform.as_ref())?)?;
    let expires_at = token::after(gateway.platform.now(), LIFETIME);
    tracing::info!(subscription = %id, client = %client.id, resource = resource.as_str(), "a subscription was created");
    gateway
        .subscriptions
        .create(Subscription {
            id: id.clone(),
            client: client.id,
            account,
            target,
            url,
            expires_at,
            failing_since: None,
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedSubscription {
            id: id.to_string(),
            expires_at,
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/v2/subscriptions",
    params(PageParams),
    responses((status = 200, description = "The client's subscriptions", body = SubscriptionList)),
    security(("client" = [])),
    tag = "subscriptions"
)]
pub async fn list(
    State(gateway): State<Arc<Gateway>>,
    caller: ClientCaller,
    Params(params): Params<PageParams>,
) -> Result<Json<SubscriptionList>, ApiError> {
    let (cursor, limit) = params.read()?;
    let page = gateway
        .subscriptions
        .list(&caller.client, cursor, limit)
        .await?;
    Ok(Json(SubscriptionList {
        items: page.items.iter().map(SubscriptionView::from).collect(),
        next: next(page.next),
    }))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Renewed {
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: Timestamp,
}

#[utoipa::path(
    patch,
    path = "/v2/subscriptions/{id}",
    params(("id" = String, Path, description = "The subscription's id")),
    responses(
        (status = 200, description = "The subscription is renewed", body = Renewed),
        (status = 404, description = "No subscription has that id", body = ErrorBody),
    ),
    security(("client" = [])),
    tag = "subscriptions"
)]
pub async fn renew(
    State(gateway): State<Arc<Gateway>>,
    caller: ClientCaller,
    Segments(id): Segments<String>,
) -> Result<Json<Renewed>, ApiError> {
    let id: SubscriptionId = parsed("id", &id)?;
    let expires_at = token::after(gateway.platform.now(), LIFETIME);
    gateway
        .subscriptions
        .renew(&caller.client, &id, expires_at)
        .await?;
    tracing::debug!(subscription = %id, %expires_at, "a subscription was renewed");
    Ok(Json(Renewed { expires_at }))
}

#[utoipa::path(
    delete,
    path = "/v2/subscriptions/{id}",
    params(("id" = String, Path, description = "The subscription's id")),
    responses(
        (status = 204, description = "The subscription has ended"),
        (status = 404, description = "No subscription has that id", body = ErrorBody),
    ),
    security(("client" = [])),
    tag = "subscriptions"
)]
pub async fn end(
    State(gateway): State<Arc<Gateway>>,
    caller: ClientCaller,
    Segments(id): Segments<String>,
) -> Result<StatusCode, ApiError> {
    let id: SubscriptionId = parsed("id", &id)?;
    gateway.subscriptions.delete(&caller.client, &id).await?;
    tracing::info!(subscription = %id, "a subscription was ended");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
