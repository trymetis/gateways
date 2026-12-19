use std::sync::Arc;

use axum::extract::{FromRequestParts, Request, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum_extra::TypedHeader;
use axum_extra::headers::Authorization;
use axum_extra::headers::authorization::Bearer;
use metis_gateway_contract::id::{AccountId, ClientId};
use metis_gateway_contract::meta::Resource;
use metis_gateway_contract::oauth::{Scope, ScopeSet};

use crate::error::ApiError;
use crate::gateway::Gateway;
use crate::token::{self, ACCESS_PREFIX, ADMIN_KEY_PREFIX, CLIENT_TOKEN_PREFIX};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Admin,
    Account,
    Client,
}

#[derive(Debug)]
enum Credential {
    Admin,
    Account(AccountAccess),
    Client(ClientCaller),
}

#[derive(Debug, Clone, Copy)]
pub struct Admin;

#[derive(Debug, Clone)]
pub struct AccountAccess {
    pub account: AccountId,
    pub scopes: ScopeSet,
}

impl AccountAccess {
    pub fn require(&self, resource: Resource) -> Result<(), ApiError> {
        if self.scopes.contains(Scope::from(resource)) {
            Ok(())
        } else {
            Err(ApiError::forbidden(format!(
                "this token was not granted the {} scope",
                resource.as_str()
            )))
        }
    }
}

#[derive(Debug, Clone)]
pub struct Account(pub AccountId);

#[derive(Debug, Clone)]
pub struct ClientCaller {
    pub client: ClientId,
}

async fn credential(parts: &mut Parts, gateway: &Gateway) -> Result<Credential, ApiError> {
    let TypedHeader(Authorization(bearer)) =
        TypedHeader::<Authorization<Bearer>>::from_request_parts(parts, &())
            .await
            .map_err(|_| ApiError::unauthorized("a bearer token is needed"))?;
    let presented = bearer.token();
    let hashed = token::hash(presented);
    let now = gateway.platform.now();
    if presented.starts_with(ADMIN_KEY_PREFIX) {
        if token::same(hashed.bytes(), gateway.settings.admin_key.bytes()) {
            return Ok(Credential::Admin);
        }
    } else if presented.starts_with(ACCESS_PREFIX) {
        if let Some(access) = gateway.oauth.access(&hashed).await?
            && access.expires_at > now
        {
            return Ok(Credential::Account(AccountAccess {
                account: access.authorization.account,
                scopes: access.authorization.scopes,
            }));
        }
    } else if presented.starts_with(CLIENT_TOKEN_PREFIX)
        && let Some(access) = gateway.oauth.client_access(&hashed).await?
        && access.expires_at > now
    {
        return Ok(Credential::Client(ClientCaller {
            client: access.client,
        }));
    }
    Err(ApiError::unauthorized(
        "the token is unknown or has expired",
    ))
}

fn wrong_kind(wanted: Kind) -> ApiError {
    ApiError::forbidden(match wanted {
        Kind::Admin => "this route takes the admin key",
        Kind::Account => "this route takes an account's access token",
        Kind::Client => "this route takes a client token",
    })
}

impl FromRequestParts<Arc<Gateway>> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        gateway: &Arc<Gateway>,
    ) -> Result<Self, Self::Rejection> {
        match credential(parts, gateway).await? {
            Credential::Admin => Ok(Self),
            _ => Err(wrong_kind(Kind::Admin)),
        }
    }
}

impl FromRequestParts<Arc<Gateway>> for AccountAccess {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        gateway: &Arc<Gateway>,
    ) -> Result<Self, Self::Rejection> {
        match credential(parts, gateway).await? {
            Credential::Account(access) => Ok(access),
            _ => Err(wrong_kind(Kind::Account)),
        }
    }
}

impl FromRequestParts<Arc<Gateway>> for ClientCaller {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        gateway: &Arc<Gateway>,
    ) -> Result<Self, Self::Rejection> {
        match credential(parts, gateway).await? {
            Credential::Client(caller) => Ok(caller),
            _ => Err(wrong_kind(Kind::Client)),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Account {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(parts.extensions.get::<Self>().cloned().ok_or_else(|| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the route did not check the account",
            )
        }))
    }
}

pub async fn scoped(
    State((gateway, resource)): State<(Arc<Gateway>, Resource)>,
    request: Request,
    next: Next,
) -> Response {
    let (mut parts, body) = request.into_parts();
    let access = match AccountAccess::from_request_parts(&mut parts, &gateway).await {
        Ok(access) => access,
        Err(error) => return error.into_response(),
    };
    if let Err(error) = access.require(resource) {
        return error.into_response();
    }
    parts.extensions.insert(Account(access.account));
    next.run(Request::from_parts(parts, body)).await
}
