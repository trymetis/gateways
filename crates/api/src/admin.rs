use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use jiff::Timestamp;
use metis_gateway_contract::account::{AccountName, DisplayName, Password};
use metis_gateway_contract::id::ClientId;
use metis_gateway_contract::oauth::{Client, ClientDomain, ClientName, RedirectUri};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::Admin;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{Field, JsonBody, Segments, checked, parsed};
use crate::gateway::Gateway;
use crate::token::{self, CLIENT_SECRET_PREFIX};
use crate::wire::list;

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClientView {
    pub id: String,
    pub name: String,
    pub domain: Option<String>,
    pub redirect_uri: Option<String>,
    pub push: bool,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
}

impl From<&Client> for ClientView {
    fn from(client: &Client) -> Self {
        Self {
            id: client.id.to_string(),
            name: client.name.to_string(),
            domain: client.domain.as_ref().map(ToString::to_string),
            redirect_uri: client.redirect_uri.as_ref().map(ToString::to_string),
            push: client.push,
            created_at: client.created_at,
        }
    }
}

list!(ClientList, ClientView);

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewClient {
    name: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedClient {
    pub client_id: String,
    pub client_secret: String,
}

#[utoipa::path(
    post,
    path = "/v2/admin/clients",
    request_body = NewClient,
    responses(
        (status = 201, description = "The client and its secret, shown once", body = CreatedClient),
        (status = 400, description = "The name is refused", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn create_client(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    JsonBody(body): JsonBody<NewClient>,
) -> Result<(StatusCode, Json<CreatedClient>), ApiError> {
    let name: ClientName = checked("name", body.name)?;
    let id: ClientId = parsed("client id", &token::new_id(gateway.platform.as_ref())?)?;
    let secret = token::random(gateway.platform.as_ref(), CLIENT_SECRET_PREFIX)?;
    gateway
        .oauth
        .create_client(Client {
            id: id.clone(),
            name,
            domain: None,
            redirect_uri: None,
            push: false,
            secret: token::hash(&secret),
            created_at: gateway.platform.now(),
        })
        .await?;
    tracing::info!(client = %id, "a client was created");
    Ok((
        StatusCode::CREATED,
        Json(CreatedClient {
            client_id: id.to_string(),
            client_secret: secret,
        }),
    ))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClientPatch {
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    domain: Field<String>,
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    redirect_uri: Field<String>,
    push: Option<bool>,
}

fn edited<T>(field: Field<String>, current: Option<T>, name: &str) -> Result<Option<T>, ApiError>
where
    T: TryFrom<String>,
    T::Error: std::fmt::Display,
{
    match field {
        Field::Missing => Ok(current),
        Field::Null => Ok(None),
        Field::Value(value) => checked(name, value).map(Some),
    }
}

#[utoipa::path(
    patch,
    path = "/v2/admin/clients/{id}",
    params(("id" = String, Path, description = "The client's id")),
    request_body = ClientPatch,
    responses(
        (status = 200, description = "The client after the change", body = ClientView),
        (status = 400, description = "A value is refused", body = ErrorBody),
        (status = 404, description = "No client has that id", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn patch_client(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(id): Segments<String>,
    JsonBody(patch): JsonBody<ClientPatch>,
) -> Result<Json<ClientView>, ApiError> {
    let id: ClientId = parsed("id", &id)?;
    let mut client = gateway
        .oauth
        .client(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("no client has that id"))?;
    client.domain = edited::<ClientDomain>(patch.domain, client.domain, "domain")?;
    client.redirect_uri =
        edited::<RedirectUri>(patch.redirect_uri, client.redirect_uri, "redirectUri")?;
    if let Some(push) = patch.push {
        client.push = push;
    }
    if let Some(redirect) = &client.redirect_uri
        && !client
            .domain
            .as_ref()
            .is_some_and(|domain| domain.admits(&redirect.host()))
    {
        return Err(ApiError::invalid(
            "redirectUri",
            "the redirect address must be on the client's domain",
        ));
    }
    gateway.oauth.update_client(client.clone()).await?;
    tracing::info!(client = %id, "a client was changed");
    Ok(Json(ClientView::from(&client)))
}

#[utoipa::path(
    get,
    path = "/v2/admin/clients",
    responses((status = 200, description = "Every client, without secrets", body = ClientList)),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn list_clients(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
) -> Result<Json<ClientList>, ApiError> {
    let clients = gateway.oauth.clients().await?;
    Ok(Json(ClientList {
        items: clients.iter().map(ClientView::from).collect(),
        next: None,
    }))
}

#[utoipa::path(
    delete,
    path = "/v2/admin/clients/{id}",
    params(("id" = String, Path, description = "The client's id")),
    responses(
        (status = 204, description = "The client, its grants and its subscriptions are gone"),
        (status = 404, description = "No client has that id", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn delete_client(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(id): Segments<String>,
) -> Result<StatusCode, ApiError> {
    let id: ClientId = parsed("id", &id)?;
    gateway.oauth.delete_client(&id).await?;
    gateway.subscriptions.end_for_client(&id).await?;
    tracing::info!(client = %id, "a client was deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewAccount {
    name: String,
    display_name: Option<String>,
    password: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedAccount {
    pub id: String,
    pub name: String,
    pub recovery_codes: Option<Vec<String>>,
}

#[utoipa::path(
    post,
    path = "/v2/admin/accounts",
    request_body = NewAccount,
    responses(
        (status = 201, description = "The account, with recovery codes when a password was set", body = CreatedAccount),
        (status = 400, description = "A value is refused", body = ErrorBody),
        (status = 409, description = "The name is taken", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn create_account(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    JsonBody(body): JsonBody<NewAccount>,
) -> Result<(StatusCode, Json<CreatedAccount>), ApiError> {
    let name: AccountName = parsed("name", &body.name)?;
    let display_name = body
        .display_name
        .map(|value| checked::<DisplayName, _>("displayName", value))
        .transpose()?;
    let password = body
        .password
        .map(|value| parsed::<Password, _>("password", &value))
        .transpose()?;
    let created = gateway
        .accounts
        .create(name, display_name, password)
        .await?;
    tracing::info!(account = %created.identity.name, "an account was created");
    Ok((
        StatusCode::CREATED,
        Json(CreatedAccount {
            id: created.identity.id.to_string(),
            name: created.identity.name.to_string(),
            recovery_codes: created
                .recovery_codes
                .map(|codes| codes.codes().iter().map(ToString::to_string).collect()),
        }),
    ))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub id: String,
    pub name: String,
    pub display_name: Option<String>,
    pub deleted: bool,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
}

list!(AccountList, AccountView);

#[utoipa::path(
    get,
    path = "/v2/admin/accounts",
    responses((status = 200, description = "Every account", body = AccountList)),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn list_accounts(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
) -> Result<Json<AccountList>, ApiError> {
    let accounts = gateway.accounts.list().await?;
    Ok(Json(AccountList {
        items: accounts
            .into_iter()
            .map(|summary| AccountView {
                id: summary.identity.id.to_string(),
                name: summary.identity.name.to_string(),
                display_name: summary.identity.display_name.map(String::from),
                deleted: summary.deleted,
                created_at: summary.created_at,
            })
            .collect(),
        next: None,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasswordLink {
    pub url: String,
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: Timestamp,
}

#[utoipa::path(
    post,
    path = "/v2/admin/accounts/{name}/link",
    params(("name" = String, Path, description = "The account name")),
    responses(
        (status = 200, description = "A one-time link to set a password", body = PasswordLink),
        (status = 404, description = "No account has that name", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn issue_link(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<String>,
) -> Result<Json<PasswordLink>, ApiError> {
    let name: AccountName = parsed("name", &name)?;
    let link = gateway.accounts.issue_link(&name).await?;
    tracing::info!(account = %name, "a password link was issued");
    let mut url = url::Url::parse(&gateway.settings.url("/account/password"))
        .map_err(|error| ApiError::unavailable(&error))?;
    url.query_pairs_mut()
        .append_pair("token", &link.token.to_string());
    Ok(Json(PasswordLink {
        url: url.to_string(),
        expires_at: link.expires_at,
    }))
}

#[utoipa::path(
    delete,
    path = "/v2/admin/accounts/{name}",
    params(("name" = String, Path, description = "The account name")),
    responses(
        (status = 204, description = "The account is deleted; its data stays until purged"),
        (status = 404, description = "No account has that name", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn delete_account(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<String>,
) -> Result<StatusCode, ApiError> {
    let name: AccountName = parsed("name", &name)?;
    let id = gateway.accounts.delete(&name).await?;
    gateway.oauth.revoke_account(&id).await?;
    gateway.subscriptions.end_for_account(&id).await?;
    tracing::info!(account = %name, "an account was deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v2/admin/accounts/{name}/purge",
    params(("name" = String, Path, description = "The account name")),
    responses(
        (status = 204, description = "The account's data and files are gone"),
        (status = 404, description = "No account has that name", body = ErrorBody),
        (status = 409, description = "Only a deleted account can be purged", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn purge_account(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<String>,
) -> Result<StatusCode, ApiError> {
    let name: AccountName = parsed("name", &name)?;
    let summary = gateway
        .accounts
        .list()
        .await?
        .into_iter()
        .find(|summary| summary.identity.name == name)
        .ok_or_else(|| ApiError::not_found("no account has that name"))?;
    if !summary.deleted {
        return Err(ApiError::conflict("only a deleted account can be purged"));
    }
    let id = summary.identity.id;
    if let Some(mail) = &gateway.mail {
        mail.purge(&id).await?;
    }
    if let Some(drive) = &gateway.drive {
        drive.purge(&id).await?;
    }
    if let Some(calendar) = &gateway.calendar {
        calendar.purge(&id).await?;
    }
    if let Some(contacts) = &gateway.contacts {
        contacts.purge(&id).await?;
    }
    gateway.changes.purge(&id).await?;
    gateway.accounts.purge(&name).await?;
    tracing::info!(account = %name, "an account was purged");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
