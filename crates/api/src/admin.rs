use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use jiff::Timestamp;
use metis_gateway_contract::account::{
    AccountName, AccountSummary, AccountsError, Avatar, DisplayName, Password,
};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, AccountTokenId, ClientId};
use metis_gateway_contract::meta::Resource;
use metis_gateway_contract::oauth::{
    AccountToken, AccountTokenName, Client, ClientDomain, ClientName, RedirectUri,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::Admin;
use crate::error::{ApiError, ErrorBody, ErrorCode};
use crate::extract::{JsonBody, RawBody, Segments, parsed};
use crate::gateway::Gateway;
use crate::oauth::sign_out_apps;
use crate::token::{self, ACCOUNT_TOKEN_PREFIX, CLIENT_SECRET_PREFIX};
use crate::wire::list;

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClientView {
    pub id: ClientId,
    pub name: ClientName,
    #[schema(required)]
    pub domain: Option<ClientDomain>,
    #[schema(required)]
    pub redirect_uri: Option<RedirectUri>,
    pub push: bool,
    pub created_at: Timestamp,
}

impl From<Client> for ClientView {
    fn from(client: Client) -> Self {
        Self {
            id: client.id,
            name: client.name,
            domain: client.domain,
            redirect_uri: client.redirect_uri,
            push: client.push,
            created_at: client.created_at,
        }
    }
}

list!(ClientList, ClientView);

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewClient {
    name: ClientName,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedClient {
    pub client_id: ClientId,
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
    let id: ClientId = parsed("client id", &token::new_id(gateway.platform.as_ref())?)?;
    let secret = token::random(gateway.platform.as_ref(), CLIENT_SECRET_PREFIX)?;
    gateway
        .oauth
        .create_client(Client {
            id: id.clone(),
            name: body.name,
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
            client_id: id,
            client_secret: secret,
        }),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClientPatch {
    #[serde(default)]
    #[schema(value_type = Option<ClientDomain>)]
    domain: Edit<ClientDomain>,
    #[serde(default)]
    #[schema(value_type = Option<RedirectUri>)]
    redirect_uri: Edit<RedirectUri>,
    push: Option<bool>,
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
    Segments(id): Segments<ClientId>,
    JsonBody(patch): JsonBody<ClientPatch>,
) -> Result<Json<ClientView>, ApiError> {
    let mut client = gateway
        .oauth
        .client(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("no client has that id"))?;
    patch.domain.apply(&mut client.domain);
    patch.redirect_uri.apply(&mut client.redirect_uri);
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
    Ok(Json(ClientView::from(client)))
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
        items: clients.into_iter().map(ClientView::from).collect(),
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
    Segments(id): Segments<ClientId>,
) -> Result<StatusCode, ApiError> {
    gateway.oauth.delete_client(&id).await?;
    gateway.subscriptions.end_for_client(&id).await?;
    tracing::info!(client = %id, "a client was deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewAccount {
    name: AccountName,
    display_name: Option<DisplayName>,
    password: Option<Password>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedAccount {
    pub id: AccountId,
    pub name: AccountName,
    #[schema(required)]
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
    let created = gateway
        .accounts
        .create(body.name, body.display_name, body.password)
        .await?;
    tracing::info!(account = %created.identity.name, "an account was created");
    Ok((
        StatusCode::CREATED,
        Json(CreatedAccount {
            id: created.identity.id,
            name: created.identity.name,
            recovery_codes: created
                .recovery_codes
                .map(|codes| codes.codes().iter().map(ToString::to_string).collect()),
        }),
    ))
}

list!(AccountList, AccountSummary);

async fn account_id(gateway: &Gateway, name: &AccountName) -> Result<AccountId, ApiError> {
    Ok(gateway
        .accounts
        .find(name)
        .await?
        .ok_or(AccountsError::NotFound)?)
}

async fn summary(gateway: &Gateway, name: &AccountName) -> Result<AccountSummary, ApiError> {
    Ok(gateway
        .accounts
        .list()
        .await?
        .into_iter()
        .find(|summary| &summary.identity.name == name)
        .ok_or(AccountsError::NotFound)?)
}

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
        items: accounts,
        next: None,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasswordLink {
    pub url: String,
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
    Segments(name): Segments<AccountName>,
) -> Result<Json<PasswordLink>, ApiError> {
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
    Segments(name): Segments<AccountName>,
) -> Result<StatusCode, ApiError> {
    let id = gateway.accounts.delete(&name).await?;
    sign_out_apps(&gateway, &id).await?;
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
    Segments(name): Segments<AccountName>,
) -> Result<StatusCode, ApiError> {
    let summary = summary(&gateway, &name).await?;
    if !summary.deleted {
        return Err(ApiError::conflict(
            ErrorCode::NotDeleted,
            "only a deleted account can be purged",
        ));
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

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminAccountPatch {
    #[serde(default)]
    #[schema(value_type = Option<DisplayName>)]
    display_name: Edit<DisplayName>,
}

#[utoipa::path(
    patch,
    path = "/v2/admin/accounts/{name}",
    params(("name" = String, Path, description = "The account name")),
    request_body = AdminAccountPatch,
    responses(
        (status = 200, description = "The account after the change", body = AccountSummary),
        (status = 400, description = "A value is refused", body = ErrorBody),
        (status = 404, description = "No account has that name", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn update_account(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<AccountName>,
    JsonBody(patch): JsonBody<AdminAccountPatch>,
) -> Result<Json<AccountSummary>, ApiError> {
    let id = account_id(&gateway, &name).await?;
    let display_name = match patch.display_name {
        Edit::Keep => None,
        Edit::Clear => Some(None),
        Edit::Set(name) => Some(Some(name)),
    };
    if let Some(display_name) = display_name {
        gateway.accounts.set_display_name(&id, display_name).await?;
        tracing::info!(account = %name, "an account's display name was changed");
    }
    Ok(Json(summary(&gateway, &name).await?))
}

#[utoipa::path(
    put,
    path = "/v2/admin/accounts/{name}/avatar",
    params(("name" = String, Path, description = "The account name")),
    request_body(content = Vec<u8>, content_type = "image/webp"),
    responses(
        (status = 204, description = "The avatar is stored"),
        (status = 400, description = "Not a WebP of the right size", body = ErrorBody),
        (status = 404, description = "No account has that name", body = ErrorBody),
        (status = 413, description = "The image is too large", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn put_account_avatar(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<AccountName>,
    RawBody(body): RawBody,
) -> Result<StatusCode, ApiError> {
    let id = account_id(&gateway, &name).await?;
    gateway
        .accounts
        .set_avatar(&id, Avatar::try_from(body)?)
        .await?;
    tracing::info!(account = %name, "an account's avatar was changed");
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/v2/admin/accounts/{name}/avatar",
    params(("name" = String, Path, description = "The account name")),
    responses(
        (status = 204, description = "The generated avatar is used again"),
        (status = 404, description = "No account has that name", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn delete_account_avatar(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<AccountName>,
) -> Result<StatusCode, ApiError> {
    let id = account_id(&gateway, &name).await?;
    gateway.accounts.clear_avatar(&id).await?;
    tracing::info!(account = %name, "an account's avatar was removed");
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v2/admin/accounts/{name}/sign-out",
    params(("name" = String, Path, description = "The account name")),
    responses(
        (status = 204, description = "Every connected app has lost its access, and the account's tokens and subscriptions are gone"),
        (status = 404, description = "No account has that name", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn sign_out_account(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<AccountName>,
) -> Result<StatusCode, ApiError> {
    let id = account_id(&gateway, &name).await?;
    sign_out_apps(&gateway, &id).await?;
    tracing::info!(account = %name, "an account was signed out of its apps");
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v2/admin/accounts/{name}/unlock",
    params(("name" = String, Path, description = "The account name")),
    responses(
        (status = 204, description = "The failed attempts are forgotten, so the account can sign in at once"),
        (status = 404, description = "No account has that name", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn unlock_account(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<AccountName>,
) -> Result<StatusCode, ApiError> {
    let id = account_id(&gateway, &name).await?;
    gateway.accounts.unlock(&id).await?;
    tracing::info!(account = %name, "an account was unlocked");
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v2/admin/accounts/{name}/restore",
    params(("name" = String, Path, description = "The account name")),
    responses(
        (status = 200, description = "The account is back with its data, password and address; its apps connect again", body = AccountSummary),
        (status = 404, description = "No account has that name", body = ErrorBody),
        (status = 409, description = "The account is not deleted", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn restore_account(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<AccountName>,
) -> Result<Json<AccountSummary>, ApiError> {
    gateway.accounts.restore(&name).await?;
    tracing::info!(account = %name, "a deleted account was restored");
    Ok(Json(summary(&gateway, &name).await?))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountTokenView {
    pub id: AccountTokenId,
    pub name: AccountTokenName,
    pub created_at: Timestamp,
}

impl From<AccountToken> for AccountTokenView {
    fn from(token: AccountToken) -> Self {
        Self {
            id: token.id,
            name: token.name,
            created_at: token.created_at,
        }
    }
}

list!(AccountTokenList, AccountTokenView);

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewAccountToken {
    name: AccountTokenName,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedAccountToken {
    pub id: AccountTokenId,
    pub name: AccountTokenName,
    pub token: String,
}

#[utoipa::path(
    post,
    path = "/v2/admin/accounts/{name}/tokens",
    params(("name" = String, Path, description = "The account name")),
    request_body = NewAccountToken,
    responses(
        (status = 201, description = "The token, shown once; a client exchanges it at the token endpoint for access to the whole account", body = CreatedAccountToken),
        (status = 400, description = "The token's name is refused", body = ErrorBody),
        (status = 404, description = "No account has that name, or it is deleted", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn create_account_token(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<AccountName>,
    JsonBody(body): JsonBody<NewAccountToken>,
) -> Result<(StatusCode, Json<CreatedAccountToken>), ApiError> {
    let summary = summary(&gateway, &name).await?;
    if summary.deleted {
        return Err(AccountsError::NotFound.into());
    }
    let platform = gateway.platform.as_ref();
    let id: AccountTokenId = parsed("token id", &token::new_id(platform)?)?;
    let presented = token::random(platform, ACCOUNT_TOKEN_PREFIX)?;
    gateway
        .oauth
        .create_account_token(AccountToken {
            id: id.clone(),
            account: summary.identity.id,
            name: body.name.clone(),
            token: token::hash(&presented),
            created_at: platform.now(),
        })
        .await?;
    tracing::info!(account = %name, token = %id, "an account token was created");
    Ok((
        StatusCode::CREATED,
        Json(CreatedAccountToken {
            id,
            name: body.name,
            token: presented,
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/v2/admin/accounts/{name}/tokens",
    params(("name" = String, Path, description = "The account name")),
    responses(
        (status = 200, description = "The names of the account's tokens, and never the tokens themselves", body = AccountTokenList),
        (status = 404, description = "No account has that name", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn list_account_tokens(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<AccountName>,
) -> Result<Json<AccountTokenList>, ApiError> {
    let id = account_id(&gateway, &name).await?;
    let tokens = gateway.oauth.account_tokens(&id).await?;
    Ok(Json(AccountTokenList {
        items: tokens.into_iter().map(AccountTokenView::from).collect(),
        next: None,
    }))
}

#[utoipa::path(
    delete,
    path = "/v2/admin/accounts/{name}/tokens/{id}",
    params(
        ("name" = String, Path, description = "The account name"),
        ("id" = String, Path, description = "The token's id"),
    ),
    responses(
        (status = 204, description = "The token is revoked; each app that last used it to sign in has lost its access and its subscriptions"),
        (status = 404, description = "No account has that name, or it has no token with that id", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn revoke_account_token(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments((name, id)): Segments<(AccountName, AccountTokenId)>,
) -> Result<StatusCode, ApiError> {
    let account = account_id(&gateway, &name).await?;
    let clients = gateway.oauth.revoke_account_token(&account, &id).await?;
    for client in &clients {
        gateway
            .subscriptions
            .end_for_grant(client, &account)
            .await?;
    }
    tracing::info!(account = %name, token = %id, apps = clients.len(), "an account token was revoked");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AccountUsage {
    #[schema(required)]
    mail: Option<u64>,
    #[schema(required)]
    drive: Option<u64>,
}

#[utoipa::path(
    get,
    path = "/v2/admin/accounts/{name}/usage",
    params(("name" = String, Path, description = "The account name")),
    responses(
        (status = 200, description = "The bytes the account's messages and drive files take, null for a resource the gateway does not serve", body = AccountUsage),
        (status = 404, description = "No account has that name", body = ErrorBody),
    ),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn account_usage(
    State(gateway): State<Arc<Gateway>>,
    _admin: Admin,
    Segments(name): Segments<AccountName>,
) -> Result<Json<AccountUsage>, ApiError> {
    let id = account_id(&gateway, &name).await?;
    let mail = match &gateway.mail {
        Some(mail) => Some(mail.used(&id).await?),
        None => None,
    };
    let drive = match &gateway.drive {
        Some(drive) => Some(drive.quota(&id).await?.used),
        None => None,
    };
    Ok(Json(AccountUsage { mail, drive }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GatewayStatus {
    gateway: String,
    version: String,
    domain: String,
    resources: Vec<Resource>,
}

#[utoipa::path(
    get,
    path = "/v2/admin/status",
    responses((status = 200, description = "Which gateway answers, its version, and the domain and resources it serves", body = GatewayStatus)),
    security(("admin" = [])),
    tag = "admin"
)]
pub async fn status(State(gateway): State<Arc<Gateway>>, _admin: Admin) -> Json<GatewayStatus> {
    Json(GatewayStatus {
        gateway: gateway.settings.gateway.to_owned(),
        version: gateway.settings.version.to_owned(),
        domain: gateway.settings.domain.to_string(),
        resources: gateway.resources(),
    })
}

#[cfg(test)]
mod tests;
