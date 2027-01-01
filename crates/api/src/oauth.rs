use std::sync::Arc;

use axum::Form;
use axum::Json;
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum_extra::extract::CookieJar;
use axum_extra::extract::cookie::{Cookie, SameSite};
use axum_extra::headers::authorization::Basic;
use axum_extra::headers::{Authorization, HeaderMapExt};
use metis_gateway_contract::account::{
    AccountName, AccountsError, CredentialStamp, LINK_TOKEN_PREFIX, MIN_PASSWORD_CHARS, Password,
    PasswordToken,
};
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::id::{AccountId, AccountTokenId, ClientId};
use metis_gateway_contract::oauth::{
    Access, Authorization as Granted, AuthorizationCode, Client, ClientAccess, ClientToken, Grant,
    RedirectUri, Refreshed, Scope, ScopeSet, TokenPair,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::error::ApiError;
use crate::extract::Params;
use crate::gateway::Gateway;
use crate::metrics;
use crate::pages::{
    self, AccountPage, CodesPage, ConsentPage, Icon, PasswordPage, Permission, SignInPage, Wait,
};
use crate::session::{self, Consent, ConsentClaim, SIGN_IN_COOKIE, SignIn, SignInClaim};
use crate::settings::encode_x;
use crate::token::{
    self, ACCESS_LABEL, ACCESS_LIFETIME, ACCESS_PREFIX, ACCOUNT_TOKEN_PREFIX,
    CLIENT_TOKEN_LIFETIME, CLIENT_TOKEN_PREFIX, CODE_LIFETIME, CODE_PREFIX, CONSENT_LIFETIME,
    REFRESH_LABEL, REFRESH_PREFIX, SIGN_IN_LIFETIME,
};

const WRONG_SIGN_IN: &str = "The account name or password is wrong.";
const SELECT_ACCOUNT: &str = "select_account";
const UNSERVED_SCOPES: &str = "The scopes name resources this gateway does not serve.";
const TOKEN_EXCHANGE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
const ACCESS_TOKEN_TYPE: &str = "urn:ietf:params:oauth:token-type:access_token";
const EXPIRED_CONSENT: &str = "This sign-in has expired. Start again from the app.";

#[derive(Debug, Default, Clone, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuthorizeParams {
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    state: Option<String>,
    scope: Option<String>,
    prompt: Option<String>,
    login_hint: Option<String>,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct AuthorizeForm {
    action: String,
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    state: Option<String>,
    scope: Option<String>,
    name: Option<String>,
    password: Option<String>,
    consent: Option<String>,
}

impl AuthorizeForm {
    fn params(&self) -> AuthorizeParams {
        AuthorizeParams {
            response_type: self.response_type.clone(),
            client_id: self.client_id.clone(),
            redirect_uri: self.redirect_uri.clone(),
            state: self.state.clone(),
            scope: self.scope.clone(),
            prompt: None,
            login_hint: None,
        }
    }
}

#[derive(Debug)]
struct Authorize {
    client: Client,
    redirect_uri: RedirectUri,
    state: String,
    scopes: ScopeSet,
    scope: String,
    choose_account: bool,
}

#[derive(Debug)]
enum Refusal {
    Page(&'static str),
    Redirect(Box<RedirectRefusal>),
    Failed(ApiError),
}

#[derive(Debug)]
struct RedirectRefusal {
    to: RedirectUri,
    state: Option<String>,
    error: &'static str,
    description: &'static str,
}

impl From<ApiError> for Refusal {
    fn from(error: ApiError) -> Self {
        Self::Failed(error)
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        match self {
            Self::Page(text) => {
                tracing::debug!(refusal = text, "an authorization request was refused");
                pages::message(
                    StatusCode::BAD_REQUEST,
                    Icon::Alert,
                    "Sign-in refused",
                    text,
                )
            }
            Self::Redirect(refusal) => {
                tracing::debug!(
                    error = refusal.error,
                    refusal = refusal.description,
                    "an authorization request was refused"
                );
                let mut pairs = vec![
                    ("error", refusal.error),
                    ("error_description", refusal.description),
                ];
                if let Some(state) = refusal.state.as_deref() {
                    pairs.push(("state", state));
                }
                redirect(&refusal.to, &pairs)
            }
            Self::Failed(error) => pages::message(
                error.status(),
                if error.status() == StatusCode::SERVICE_UNAVAILABLE {
                    Icon::Unavailable
                } else {
                    Icon::Alert
                },
                "Something went wrong",
                error.message(),
            ),
        }
    }
}

fn redirect(to: &RedirectUri, pairs: &[(&str, &str)]) -> Response {
    let Ok(mut url) = url::Url::parse(to.as_str()) else {
        return pages::message(
            StatusCode::BAD_REQUEST,
            Icon::Alert,
            "Sign-in refused",
            "The client's redirect address cannot be read.",
        );
    };
    url.query_pairs_mut().extend_pairs(pairs);
    Redirect::to(url.as_str()).into_response()
}

async fn validate(gateway: &Gateway, params: &AuthorizeParams) -> Result<Authorize, Refusal> {
    let client_id = params
        .client_id
        .as_deref()
        .and_then(|id| id.parse::<ClientId>().ok())
        .ok_or(Refusal::Page(
            "The app is not registered with this gateway.",
        ))?;
    let client = gateway
        .oauth
        .client(&client_id)
        .await
        .map_err(ApiError::from)?
        .ok_or(Refusal::Page(
            "The app is not registered with this gateway.",
        ))?;
    let registered = client.redirect_uri.clone().ok_or(Refusal::Page(
        "The app cannot sign in until its redirect address is set.",
    ))?;
    if let Some(given) = params.redirect_uri.as_deref()
        && given != registered.as_str()
    {
        return Err(Refusal::Page(
            "The redirect address does not match the app's registered one.",
        ));
    }
    let refuse = |error, description| {
        Refusal::Redirect(Box::new(RedirectRefusal {
            to: registered.clone(),
            state: params.state.clone(),
            error,
            description,
        }))
    };
    if params.response_type.as_deref() != Some("code") {
        return Err(refuse(
            "unsupported_response_type",
            "Only the code response type is served.",
        ));
    }
    let state = params
        .state
        .clone()
        .filter(|state| !state.is_empty())
        .ok_or_else(|| refuse("invalid_request", "The state parameter is required."))?;
    let scope = params.scope.clone().unwrap_or_default();
    let scopes = served(gateway, &scope).ok_or_else(|| refuse("invalid_scope", UNSERVED_SCOPES))?;
    Ok(Authorize {
        client,
        redirect_uri: registered,
        state,
        scopes,
        scope,
        choose_account: params
            .prompt
            .as_deref()
            .is_some_and(|prompt| prompt.split(' ').any(|value| value == SELECT_ACCOUNT)),
    })
}

async fn current_stamp(
    gateway: &Gateway,
    account: &AccountId,
) -> Result<Option<CredentialStamp>, ApiError> {
    match gateway.accounts.profile(account).await {
        Ok(profile) => Ok(Some(profile.credential_stamp)),
        Err(AccountsError::NotFound | AccountsError::Deleted) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

async fn signed_in(gateway: &Gateway, jar: &CookieJar) -> Result<Option<AccountId>, ApiError> {
    let Some(claim) = jar
        .get(SIGN_IN_COOKIE)
        .and_then(|cookie| SignInClaim::read(cookie.value(), gateway.platform.now()).ok())
    else {
        return Ok(None);
    };
    let stamp = current_stamp(gateway, claim.account()).await?;
    Ok(stamp
        .and_then(|stamp| claim.verify(&gateway.settings.token_key, &stamp).ok())
        .map(|sign_in| sign_in.account))
}

fn hinted(gateway: &Gateway, hint: Option<&str>) -> Option<AccountName> {
    let hint = hint?.trim().to_ascii_lowercase();
    let name = match hint.rsplit_once('@') {
        Some((name, domain)) => gateway
            .settings
            .domain
            .as_str()
            .eq_ignore_ascii_case(domain)
            .then_some(name)?,
        None => hint.as_str(),
    };
    name.parse().ok()
}

async fn is_named(
    gateway: &Gateway,
    account: &AccountId,
    name: Option<&AccountName>,
) -> Result<bool, ApiError> {
    let Some(name) = name else {
        return Ok(true);
    };
    Ok(gateway.accounts.profile(account).await?.identity.name == *name)
}

fn sign_in_cookie(value: &str) -> Cookie<'static> {
    let written = format!(
        "{SIGN_IN_COOKIE}={value}; Max-Age={}; Path=/; HttpOnly; Secure; SameSite=Lax",
        SIGN_IN_LIFETIME.as_secs()
    );
    Cookie::parse(written).unwrap_or_else(|_| {
        Cookie::build((SIGN_IN_COOKIE, value.to_owned()))
            .path("/")
            .http_only(true)
            .secure(true)
            .same_site(SameSite::Lax)
            .build()
    })
}

fn sign_in_page(
    gateway: &Gateway,
    request: &Authorize,
    error: Option<&str>,
    wait: Option<Wait>,
    name: &str,
) -> Response {
    pages::page(
        if wait.is_some() {
            StatusCode::TOO_MANY_REQUESTS
        } else if error.is_some() {
            StatusCode::UNAUTHORIZED
        } else {
            StatusCode::OK
        },
        &SignInPage {
            domain: gateway.settings.domain.as_str(),
            client_name: request.client.name.as_str(),
            error,
            wait,
            name,
            client_id: request.client.id.as_str(),
            redirect_uri: request.redirect_uri.as_str(),
            state: &request.state,
            scope: &request.scope,
        },
    )
}

async fn issue_code(
    gateway: &Gateway,
    client: ClientId,
    account: AccountId,
    redirect_uri: RedirectUri,
    state: &str,
    scopes: ScopeSet,
) -> Result<Response, ApiError> {
    let code = token::random(gateway.platform.as_ref(), CODE_PREFIX)?;
    gateway
        .oauth
        .save_code(AuthorizationCode {
            code: token::hash(&code),
            authorization: Granted {
                client,
                account,
                scopes,
            },
            redirect_uri: redirect_uri.clone(),
            expires_at: token::after(gateway.platform.now(), CODE_LIFETIME),
        })
        .await?;
    Ok(redirect(
        &redirect_uri,
        &[("code", &code), ("state", state)],
    ))
}

async fn continue_as(
    gateway: &Gateway,
    request: Authorize,
    account: AccountId,
) -> Result<Response, ApiError> {
    let granted = gateway
        .oauth
        .grant(&request.client.id, &account)
        .await?
        .map(|grant| grant.authorization.scopes);
    let is_granted = granted
        .as_ref()
        .is_some_and(|granted| request.scopes.is_subset(granted));
    if is_granted && !request.choose_account {
        return issue_code(
            gateway,
            request.client.id,
            account,
            request.redirect_uri,
            &request.state,
            request.scopes,
        )
        .await;
    }
    let profile = gateway.accounts.profile(&account).await?;
    let email = format!(
        "{}@{}",
        profile.identity.name.as_str(),
        gateway.settings.domain.as_str()
    );
    let consent = session::consent_value(
        &gateway.settings.token_key,
        &Consent {
            client: request.client.id.clone(),
            account,
            redirect_uri: request.redirect_uri.clone(),
            state: request.state.clone(),
            scopes: request.scopes.clone(),
            expires_at: token::after(gateway.platform.now(), CONSENT_LIFETIME),
        },
        &profile.credential_stamp,
    );
    if is_granted {
        return Ok(pages::page(
            StatusCode::OK,
            &AccountPage {
                client_name: request.client.name.as_str(),
                email: &email,
                consent: &consent,
                client_id: request.client.id.as_str(),
                redirect_uri: request.redirect_uri.as_str(),
                state: &request.state,
                scope: &request.scope,
            },
        ));
    }
    let access = request
        .scopes
        .iter()
        .filter(|scope| {
            !granted
                .as_ref()
                .is_some_and(|granted| granted.contains(*scope))
        })
        .map(Permission::of)
        .collect();
    let back_to = url::Url::parse(request.redirect_uri.as_str())
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| request.redirect_uri.as_str().to_owned());
    Ok(pages::page(
        StatusCode::OK,
        &ConsentPage {
            client_name: request.client.name.as_str(),
            email: &email,
            access,
            back_to: &back_to,
            consent: &consent,
            client_id: request.client.id.as_str(),
            redirect_uri: request.redirect_uri.as_str(),
            state: &request.state,
            scope: &request.scope,
        },
    ))
}

async fn answer(
    gateway: &Gateway,
    jar: &CookieJar,
    request: Authorize,
    hint: Option<AccountName>,
) -> Result<Response, ApiError> {
    if let Some(account) = signed_in(gateway, jar).await?
        && is_named(gateway, &account, hint.as_ref()).await?
    {
        return continue_as(gateway, request, account).await;
    }
    let name = hint.as_ref().map_or("", AccountName::as_str);
    Ok(sign_in_page(gateway, &request, None, None, name))
}

#[utoipa::path(
    get,
    path = "/oauth/authorize",
    params(AuthorizeParams),
    responses(
        (status = 200, description = "The sign-in, account or consent page; prompt=select_account shows the account page where the gateway would otherwise continue as the signed-in account, and login_hint, an address or name, fills in the sign-in page unless that account is signed in", content_type = "text/html"),
        (status = 303, description = "Back to the client with a code or an error"),
        (status = 400, description = "The client or its redirect address is refused", content_type = "text/html"),
    ),
    tag = "oauth"
)]
pub async fn authorize(
    State(gateway): State<Arc<Gateway>>,
    jar: CookieJar,
    Params(params): Params<AuthorizeParams>,
) -> Response {
    let request = match validate(&gateway, &params).await {
        Ok(request) => request,
        Err(refusal) => return refusal.into_response(),
    };
    let hint = hinted(&gateway, params.login_hint.as_deref());
    answer(&gateway, &jar, request, hint)
        .await
        .unwrap_or_else(|error| Refusal::Failed(error).into_response())
}

#[utoipa::path(
    post,
    path = "/oauth/authorize",
    request_body(content = AuthorizeForm, content_type = "application/x-www-form-urlencoded"),
    responses(
        (status = 200, description = "The consent or sign-in page", content_type = "text/html"),
        (status = 303, description = "Back to the client with a code or an error"),
        (status = 400, description = "The request is refused", content_type = "text/html"),
        (status = 401, description = "The name or password is wrong", content_type = "text/html"),
        (status = 429, description = "Too many failed attempts", content_type = "text/html"),
    ),
    tag = "oauth"
)]
pub async fn authorize_form(
    State(gateway): State<Arc<Gateway>>,
    jar: CookieJar,
    Form(form): Form<AuthorizeForm>,
) -> Response {
    match form.action.as_str() {
        "allow" | "deny" => decide(&gateway, &form)
            .await
            .unwrap_or_else(|error| Refusal::Failed(error).into_response()),
        "sign_in" => sign_in(&gateway, jar, &form).await,
        "switch" => match validate(&gateway, &form.params()).await {
            Ok(request) => (
                jar.remove(
                    Cookie::build(SIGN_IN_COOKIE)
                        .path("/")
                        .secure(true)
                        .http_only(true)
                        .same_site(SameSite::Lax)
                        .build(),
                ),
                sign_in_page(&gateway, &request, None, None, ""),
            )
                .into_response(),
            Err(refusal) => refusal.into_response(),
        },
        _ => pages::message(
            StatusCode::BAD_REQUEST,
            Icon::Alert,
            "Sign-in refused",
            "The form asked for something this page does not do.",
        ),
    }
}

async fn sign_in(gateway: &Gateway, jar: CookieJar, form: &AuthorizeForm) -> Response {
    let request = match validate(gateway, &form.params()).await {
        Ok(request) => request,
        Err(refusal) => return refusal.into_response(),
    };
    let typed = form.name.as_deref().unwrap_or_default();
    let credentials = (
        typed.parse::<AccountName>(),
        form.password
            .as_deref()
            .unwrap_or_default()
            .parse::<Password>(),
    );
    let (Ok(name), Ok(password)) = credentials else {
        return sign_in_page(gateway, &request, Some(WRONG_SIGN_IN), None, typed);
    };
    let account = match gateway.accounts.sign_in(&name, &password).await {
        Ok(account) => account,
        Err(AccountsError::Throttled { until }) => {
            tracing::warn!(account = %name, %until, "a sign-in was throttled");
            let wait = Wait::between(gateway.platform.now(), until);
            return sign_in_page(gateway, &request, None, Some(wait), typed);
        }
        Err(AccountsError::Backend(error)) => {
            return Refusal::Failed(ApiError::unavailable(&error)).into_response();
        }
        Err(error) => {
            tracing::info!(account = %name, error = %Chain(&error), "a sign-in was refused");
            metrics::sign_in_failure();
            return sign_in_page(gateway, &request, Some(WRONG_SIGN_IN), None, typed);
        }
    };
    tracing::info!(account = %name, "an account signed in");
    let stamp = match gateway.accounts.profile(&account).await {
        Ok(profile) => profile.credential_stamp,
        Err(error) => return Refusal::Failed(error.into()).into_response(),
    };
    let value = session::sign_in_value(
        &gateway.settings.token_key,
        &SignIn {
            account: account.clone(),
            expires_at: token::after(gateway.platform.now(), SIGN_IN_LIFETIME),
        },
        &stamp,
    );
    let jar = jar.add(sign_in_cookie(&value));
    match continue_as(gateway, request, account).await {
        Ok(response) => (jar, response).into_response(),
        Err(error) => Refusal::Failed(error).into_response(),
    }
}

async fn consented(gateway: &Gateway, form: &AuthorizeForm) -> Result<Option<Consent>, ApiError> {
    let Some(claim) = form
        .consent
        .as_deref()
        .and_then(|value| ConsentClaim::read(value, gateway.platform.now()).ok())
    else {
        return Ok(None);
    };
    let stamp = current_stamp(gateway, claim.account()).await?;
    Ok(stamp.and_then(|stamp| claim.verify(&gateway.settings.token_key, &stamp).ok()))
}

async fn decide(gateway: &Gateway, form: &AuthorizeForm) -> Result<Response, ApiError> {
    let Some(consent) = consented(gateway, form).await? else {
        return Ok(pages::message(
            StatusCode::BAD_REQUEST,
            Icon::Expired,
            "Sign-in expired",
            EXPIRED_CONSENT,
        ));
    };
    if form.action == "deny" {
        return Ok(redirect(
            &consent.redirect_uri,
            &[
                ("error", "access_denied"),
                ("error_description", "The user denied access."),
                ("state", &consent.state),
            ],
        ));
    }
    issue_code(
        gateway,
        consent.client,
        consent.account,
        consent.redirect_uri,
        &consent.state,
        consent.scopes,
    )
    .await
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct TokenForm {
    grant_type: Option<String>,
    code: Option<String>,
    redirect_uri: Option<String>,
    refresh_token: Option<String>,
    subject_token: Option<String>,
    subject_token_type: Option<String>,
    scope: Option<String>,
    client_id: Option<String>,
    client_secret: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TokenResponse {
    access_token: String,
    token_type: &'static str,
    expires_in: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
    scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    issued_token_type: Option<&'static str>,
}

impl TokenResponse {
    fn bearer(access: String, expires_in: i64, refresh: Option<String>, scopes: &ScopeSet) -> Self {
        Self {
            access_token: access,
            token_type: "Bearer",
            expires_in,
            refresh_token: refresh,
            scope: scopes.to_string(),
            issued_token_type: None,
        }
    }
}

impl IntoResponse for TokenResponse {
    fn into_response(self) -> Response {
        let mut response = Json(self).into_response();
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OAuthErrorBody {
    error: &'static str,
    error_description: String,
}

#[derive(Debug)]
pub struct OAuthError {
    status: StatusCode,
    body: OAuthErrorBody,
}

impl OAuthError {
    fn new(error: &'static str, description: impl Into<String>) -> Self {
        Self {
            status: if error == "invalid_client" {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::BAD_REQUEST
            },
            body: OAuthErrorBody {
                error,
                error_description: description.into(),
            },
        }
    }
}

impl From<ApiError> for OAuthError {
    fn from(error: ApiError) -> Self {
        Self {
            status: error.status(),
            body: OAuthErrorBody {
                error: "server_error",
                error_description: error.message().to_owned(),
            },
        }
    }
}

impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        tracing::debug!(error = self.body.error, refusal = %self.body.error_description, "a token request was refused");
        let mut response = (self.status, Json(self.body)).into_response();
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if self.status == StatusCode::UNAUTHORIZED {
            response
                .headers_mut()
                .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Basic"));
        }
        response
    }
}

fn form_decoded(value: &str) -> String {
    url::form_urlencoded::parse(format!("v={value}").as_bytes())
        .next()
        .map_or_default(|(_, decoded)| decoded.into_owned())
}

async fn authenticate(
    gateway: &Gateway,
    headers: &HeaderMap,
    form: &TokenForm,
) -> Result<Client, OAuthError> {
    let (id, secret) = match headers.typed_get::<Authorization<Basic>>() {
        Some(Authorization(basic)) => (
            form_decoded(basic.username()),
            form_decoded(basic.password()),
        ),
        None => (
            form.client_id.clone().unwrap_or_default(),
            form.client_secret.clone().unwrap_or_default(),
        ),
    };
    let refused = || OAuthError::new("invalid_client", "The client id or secret is wrong.");
    let id = id.parse::<ClientId>().map_err(|_| refused())?;
    let client = gateway
        .oauth
        .client(&id)
        .await
        .map_err(ApiError::from)?
        .ok_or_else(refused)?;
    if token::same(token::hash(&secret).bytes(), client.secret.bytes()) {
        Ok(client)
    } else {
        tracing::warn!(client = %id, "a client presented a wrong secret");
        Err(refused())
    }
}

fn served(gateway: &Gateway, asked: &str) -> Option<ScopeSet> {
    asked.parse::<ScopeSet>().ok().filter(|scopes| {
        scopes.iter().all(|scope| {
            scope
                .resource()
                .is_some_and(|resource| gateway.serves(resource))
        })
    })
}

fn merged(left: &ScopeSet, right: &ScopeSet) -> ScopeSet {
    ScopeSet::new(left.iter().chain(right.iter())).unwrap_or_else(|_| left.clone())
}

#[utoipa::path(
    post,
    path = "/oauth/token",
    request_body(content = TokenForm, content_type = "application/x-www-form-urlencoded"),
    responses(
        (status = 200, description = "Tokens", body = TokenResponse),
        (status = 400, description = "The grant is refused", body = OAuthErrorBody),
        (status = 401, description = "The client id or secret is wrong", body = OAuthErrorBody),
    ),
    security(("client" = [])),
    tag = "oauth"
)]
pub async fn token_endpoint(
    State(gateway): State<Arc<Gateway>>,
    headers: HeaderMap,
    Form(form): Form<TokenForm>,
) -> Result<TokenResponse, OAuthError> {
    let client = authenticate(&gateway, &headers, &form).await?;
    match form.grant_type.as_deref() {
        Some("authorization_code") => exchange_code(&gateway, &client, &form).await,
        Some("refresh_token") => refresh(&gateway, &client, &form).await,
        Some("client_credentials") => client_credentials(&gateway, &client, &form).await,
        Some(TOKEN_EXCHANGE) => exchange_account_token(&gateway, &client, &form).await,
        _ => Err(OAuthError::new(
            "unsupported_grant_type",
            "The grant type is not one this gateway serves.",
        )),
    }
}

async fn exchange_code(
    gateway: &Gateway,
    client: &Client,
    form: &TokenForm,
) -> Result<TokenResponse, OAuthError> {
    let refused = || OAuthError::new("invalid_grant", "The code is wrong, used or expired.");
    let presented = form.code.as_deref().unwrap_or_default();
    let code = gateway
        .oauth
        .take_code(&token::hash(presented))
        .await
        .map_err(ApiError::from)?
        .ok_or_else(refused)?;
    let now = gateway.platform.now();
    if code.expires_at <= now
        || code.authorization.client != client.id
        || form.redirect_uri.as_deref() != Some(code.redirect_uri.as_str())
    {
        return Err(refused());
    }
    let response = connect(gateway, code.authorization, None).await?;
    tracing::debug!(client = %client.id, grant = "authorization_code", "tokens were issued");
    Ok(response)
}

async fn exchange_account_token(
    gateway: &Gateway,
    client: &Client,
    form: &TokenForm,
) -> Result<TokenResponse, OAuthError> {
    if form.subject_token_type.as_deref() != Some(ACCESS_TOKEN_TYPE) {
        return Err(OAuthError::new(
            "invalid_request",
            format!("The subject token type must be {ACCESS_TOKEN_TYPE}."),
        ));
    }
    let refused = || OAuthError::new("invalid_request", "The account token is wrong or revoked.");
    let presented = form
        .subject_token
        .as_deref()
        .filter(|presented| presented.starts_with(ACCOUNT_TOKEN_PREFIX))
        .ok_or_else(refused)?;
    let account_token = gateway
        .oauth
        .account_token(&token::hash(presented))
        .await
        .map_err(ApiError::from)?
        .ok_or_else(refused)?;
    let scopes = form.scope.as_deref().map_or_else(
        || ScopeSet::new(gateway.resources().into_iter().map(Scope::from)).ok(),
        |asked| served(gateway, asked),
    );
    let authorization = Granted {
        client: client.id.clone(),
        account: account_token.account,
        scopes: scopes.ok_or_else(|| OAuthError::new("invalid_scope", UNSERVED_SCOPES))?,
    };
    let mut response = connect(gateway, authorization, Some(account_token.id)).await?;
    response.issued_token_type = Some(ACCESS_TOKEN_TYPE);
    tracing::info!(client = %client.id, grant = "token_exchange", "tokens were issued");
    Ok(response)
}

async fn connect(
    gateway: &Gateway,
    authorization: Granted,
    account_token: Option<AccountTokenId>,
) -> Result<TokenResponse, OAuthError> {
    let platform = gateway.platform.as_ref();
    let now = platform.now();
    let access = token::random(platform, ACCESS_PREFIX).map_err(ApiError::from)?;
    let refresh = token::random(platform, REFRESH_PREFIX).map_err(ApiError::from)?;
    let tokens = TokenPair {
        access: token::hash(&access),
        access_expires_at: token::after(now, ACCESS_LIFETIME),
        refresh: token::hash(&refresh),
    };
    let existing = gateway
        .oauth
        .grant(&authorization.client, &authorization.account)
        .await
        .map_err(ApiError::from)?;
    let scopes = if let Some(grant) = existing {
        let scopes = merged(&grant.authorization.scopes, &authorization.scopes);
        gateway
            .oauth
            .extend_grant(&grant.id, scopes.clone(), account_token.as_ref(), tokens)
            .await
            .map_err(ApiError::from)?;
        scopes
    } else {
        let scopes = authorization.scopes.clone();
        let id = token::new_id(platform)
            .map_err(ApiError::from)?
            .parse()
            .map_err(|error| ApiError::invalid("grant id", error))?;
        gateway
            .oauth
            .create_grant(
                Grant {
                    id,
                    authorization,
                    account_token,
                    created_at: now,
                },
                tokens,
            )
            .await
            .map_err(ApiError::from)?;
        scopes
    };
    Ok(TokenResponse::bearer(
        access,
        ACCESS_LIFETIME.as_secs(),
        Some(refresh),
        &scopes,
    ))
}

async fn refresh(
    gateway: &Gateway,
    client: &Client,
    form: &TokenForm,
) -> Result<TokenResponse, OAuthError> {
    let refused = || OAuthError::new("invalid_grant", "The refresh token is unknown or revoked.");
    let old = form
        .refresh_token
        .as_deref()
        .filter(|old| old.starts_with(REFRESH_PREFIX))
        .ok_or_else(refused)?;
    let key = &gateway.settings.token_key;
    let access = token::derived(key, ACCESS_PREFIX, ACCESS_LABEL, old);
    let refresh = token::derived(key, REFRESH_PREFIX, REFRESH_LABEL, old);
    let now = gateway.platform.now();
    let next = TokenPair {
        access: token::hash(&access),
        access_expires_at: token::after(now, ACCESS_LIFETIME),
        refresh: token::hash(&refresh),
    };
    let granted: Access = match gateway
        .oauth
        .refresh(&token::hash(old), next, now)
        .await
        .map_err(ApiError::from)?
    {
        Refreshed::Rotated(access) | Refreshed::Repeated(access) => access,
        Refreshed::Reused { grant } => {
            gateway
                .oauth
                .revoke_grant(&grant)
                .await
                .map_err(ApiError::from)?;
            return Err(refused());
        }
        Refreshed::Unknown => return Err(refused()),
    };
    if granted.authorization.client != client.id {
        return Err(refused());
    }
    tracing::debug!(client = %client.id, grant = "refresh_token", "tokens were issued");
    Ok(TokenResponse::bearer(
        access,
        granted.expires_at.duration_since(now).as_secs(),
        Some(refresh),
        &granted.authorization.scopes,
    ))
}

async fn client_credentials(
    gateway: &Gateway,
    client: &Client,
    form: &TokenForm,
) -> Result<TokenResponse, OAuthError> {
    if form
        .scope
        .as_deref()
        .is_some_and(|scope| scope.trim() != Scope::Subscriptions.as_str())
    {
        return Err(OAuthError::new(
            "invalid_scope",
            "A client token carries only the subscriptions scope.",
        ));
    }
    let presented =
        token::random(gateway.platform.as_ref(), CLIENT_TOKEN_PREFIX).map_err(ApiError::from)?;
    gateway
        .oauth
        .save_client_token(ClientToken {
            token: token::hash(&presented),
            access: ClientAccess {
                client: client.id.clone(),
                expires_at: token::after(gateway.platform.now(), CLIENT_TOKEN_LIFETIME),
            },
        })
        .await
        .map_err(ApiError::from)?;
    let scopes = ScopeSet::new([Scope::Subscriptions])
        .map_err(|error| OAuthError::from(ApiError::invalid("scope", error)))?;
    tracing::debug!(client = %client.id, grant = "client_credentials", "tokens were issued");
    Ok(TokenResponse::bearer(
        presented,
        CLIENT_TOKEN_LIFETIME.as_secs(),
        None,
        &scopes,
    ))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct RevokeForm {
    token: Option<String>,
    client_id: Option<String>,
    client_secret: Option<String>,
}

#[utoipa::path(
    post,
    path = "/oauth/revoke",
    request_body(content = RevokeForm, content_type = "application/x-www-form-urlencoded"),
    responses(
        (status = 200, description = "The token is revoked, or was never valid; an access or refresh token ends the client's whole access to the account, its other tokens and its subscriptions included"),
        (status = 400, description = "The token belongs to another client", body = OAuthErrorBody),
        (status = 401, description = "The client id or secret is wrong", body = OAuthErrorBody),
    ),
    security(("client" = [])),
    tag = "oauth"
)]
pub async fn revoke(
    State(gateway): State<Arc<Gateway>>,
    headers: HeaderMap,
    Form(form): Form<RevokeForm>,
) -> Result<StatusCode, OAuthError> {
    let as_token_form = TokenForm {
        client_id: form.client_id.clone(),
        client_secret: form.client_secret.clone(),
        ..TokenForm::default()
    };
    let client = authenticate(&gateway, &headers, &as_token_form).await?;
    if let Some(presented) = form.token.as_deref() {
        end_access(&gateway, &client.id, presented).await?;
    }
    Ok(StatusCode::OK)
}

async fn end_access(
    gateway: &Gateway,
    client: &ClientId,
    presented: &str,
) -> Result<(), OAuthError> {
    let refused = || OAuthError::new("invalid_grant", "The token belongs to another client.");
    let token = token::hash(presented);
    if presented.starts_with(CLIENT_TOKEN_PREFIX) {
        let access = gateway
            .oauth
            .client_access(&token)
            .await
            .map_err(ApiError::from)?;
        return match access {
            None => Ok(()),
            Some(access) if &access.client == client => Ok(gateway
                .oauth
                .revoke_client_token(&token)
                .await
                .map_err(ApiError::from)?),
            Some(_) => Err(refused()),
        };
    }
    let Some(grant) = gateway
        .oauth
        .grant_of_token(&token)
        .await
        .map_err(ApiError::from)?
    else {
        return Ok(());
    };
    let Granted {
        client: owner,
        account,
        ..
    } = &grant.authorization;
    if owner != client {
        return Err(refused());
    }
    gateway
        .subscriptions
        .end_for_grant(client, account)
        .await
        .map_err(ApiError::from)?;
    gateway
        .oauth
        .revoke_grant(&grant.id)
        .await
        .map_err(ApiError::from)?;
    tracing::info!(client = %client, account = %account, "a client's access to an account was revoked");
    Ok(())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Metadata {
    issuer: String,
    #[schema(required = false)]
    authorization_endpoint: String,
    token_endpoint: String,
    revocation_endpoint: String,
    jwks_uri: String,
    scopes_supported: Vec<&'static str>,
    response_types_supported: [&'static str; 1],
    grant_types_supported: [&'static str; 4],
    token_endpoint_auth_methods_supported: [&'static str; 2],
    revocation_endpoint_auth_methods_supported: [&'static str; 2],
}

const AUTH_METHODS: [&str; 2] = ["client_secret_basic", "client_secret_post"];

#[utoipa::path(
    get,
    path = "/.well-known/oauth-authorization-server",
    responses((status = 200, description = "OAuth server metadata", body = Metadata)),
    tag = "oauth"
)]
pub async fn metadata(State(gateway): State<Arc<Gateway>>) -> Json<Metadata> {
    let settings = &gateway.settings;
    let mut scopes: Vec<&'static str> = gateway
        .resources()
        .into_iter()
        .map(|resource| Scope::from(resource).as_str())
        .collect();
    scopes.push(Scope::Subscriptions.as_str());
    Json(Metadata {
        issuer: settings.url(""),
        authorization_endpoint: settings.url("/oauth/authorize"),
        token_endpoint: settings.url("/oauth/token"),
        revocation_endpoint: settings.url("/oauth/revoke"),
        jwks_uri: settings.url("/.well-known/jwks.json"),
        scopes_supported: scopes,
        response_types_supported: ["code"],
        grant_types_supported: [
            "authorization_code",
            "refresh_token",
            "client_credentials",
            TOKEN_EXCHANGE,
        ],
        token_endpoint_auth_methods_supported: AUTH_METHODS,
        revocation_endpoint_auth_methods_supported: AUTH_METHODS,
    })
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Jwk {
    kty: &'static str,
    crv: &'static str,
    x: String,
    kid: String,
    #[serde(rename = "use")]
    usage: &'static str,
    alg: &'static str,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Jwks {
    keys: Vec<Jwk>,
}

#[utoipa::path(
    get,
    path = "/.well-known/jwks.json",
    responses((status = 200, description = "The keys notifications are signed with", body = Jwks)),
    tag = "oauth"
)]
pub async fn jwks(State(gateway): State<Arc<Gateway>>) -> Json<Jwks> {
    Json(Jwks {
        keys: gateway
            .settings
            .signing_keys
            .all()
            .iter()
            .map(|pair| Jwk {
                kty: "OKP",
                crv: "Ed25519",
                x: encode_x(&pair.public),
                kid: pair.id.clone(),
                usage: "sig",
                alg: "EdDSA",
            })
            .collect(),
    })
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PasswordParams {
    token: Option<String>,
}

#[utoipa::path(
    get,
    path = "/account/password",
    params(PasswordParams),
    responses((status = 200, description = "The password page", content_type = "text/html")),
    tag = "pages"
)]
pub async fn password_page(
    State(gateway): State<Arc<Gateway>>,
    Params(params): Params<PasswordParams>,
) -> Response {
    pages::page(
        StatusCode::OK,
        &PasswordPage {
            domain: gateway.settings.domain.as_str(),
            error: None,
            wait: None,
            name: "",
            token: params.token.as_deref().unwrap_or_default(),
            from_link: params
                .token
                .as_deref()
                .is_some_and(|token| token.starts_with(LINK_TOKEN_PREFIX)),
            min_chars: MIN_PASSWORD_CHARS,
            sign_out_apps: false,
        },
    )
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct PasswordForm {
    name: Option<String>,
    token: Option<String>,
    password: Option<String>,
    #[serde(default)]
    sign_out_apps: bool,
}

pub async fn sign_out_apps(gateway: &Gateway, account: &AccountId) -> Result<(), ApiError> {
    gateway.oauth.revoke_account(account).await?;
    gateway.subscriptions.end_for_account(account).await?;
    Ok(())
}

async fn sign_out_apps_of(gateway: &Gateway, name: &AccountName) -> Result<(), ApiError> {
    match gateway.accounts.find(name).await? {
        Some(account) => sign_out_apps(gateway, &account).await,
        None => Ok(()),
    }
}

#[utoipa::path(
    post,
    path = "/account/password",
    request_body(content = PasswordForm, content_type = "application/x-www-form-urlencoded"),
    responses(
        (status = 200, description = "The new recovery codes", content_type = "text/html"),
        (status = 400, description = "The name, token or password is refused", content_type = "text/html"),
        (status = 429, description = "Too many failed attempts", content_type = "text/html"),
    ),
    tag = "pages"
)]
pub async fn set_password(
    State(gateway): State<Arc<Gateway>>,
    Form(form): Form<PasswordForm>,
) -> Response {
    let name = form.name.as_deref().unwrap_or_default();
    let presented = form.token.as_deref().unwrap_or_default();
    let domain = gateway.settings.domain.as_str();
    let refuse = |status: StatusCode, error: Option<&str>, wait: Option<Wait>| {
        pages::page(
            status,
            &PasswordPage {
                domain,
                error,
                wait,
                name,
                token: presented,
                from_link: presented.starts_with(LINK_TOKEN_PREFIX),
                min_chars: MIN_PASSWORD_CHARS,
                sign_out_apps: form.sign_out_apps,
            },
        )
    };
    let wrong = Some("The account name, link or recovery code is wrong, used or expired.");
    let (Ok(account), Ok(secret)) = (
        name.parse::<AccountName>(),
        presented.parse::<PasswordToken>(),
    ) else {
        return refuse(StatusCode::BAD_REQUEST, wrong, None);
    };
    let password = match form
        .password
        .as_deref()
        .unwrap_or_default()
        .parse::<Password>()
    {
        Ok(password) => password,
        Err(error) => {
            return refuse(
                StatusCode::BAD_REQUEST,
                Some(&crate::error::sentence(error)),
                None,
            );
        }
    };
    match gateway
        .accounts
        .set_password(&account, &secret, password)
        .await
    {
        Ok(codes) => {
            tracing::info!(account = %account, "a password was set");
            let mut apps_kept = false;
            if form.sign_out_apps {
                match sign_out_apps_of(&gateway, &account).await {
                    Ok(()) => {
                        tracing::info!(account = %account, "every connected app was signed out");
                    }
                    Err(_) => apps_kept = true,
                }
            }
            pages::page(
                StatusCode::OK,
                &CodesPage {
                    account: &format!("{account}@{domain}"),
                    codes: codes.codes().iter().map(ToString::to_string).collect(),
                    apps_kept,
                },
            )
        }
        Err(AccountsError::Throttled { until }) => {
            tracing::warn!(account = %account, %until, "a password change was throttled");
            refuse(
                StatusCode::TOO_MANY_REQUESTS,
                None,
                Some(Wait::between(gateway.platform.now(), until)),
            )
        }
        Err(AccountsError::Backend(error)) => {
            Refusal::Failed(ApiError::unavailable(&error)).into_response()
        }
        Err(error) => {
            tracing::info!(account = %account, error = %Chain(&error), "a password change was refused");
            refuse(StatusCode::BAD_REQUEST, wrong, None)
        }
    }
}

#[cfg(test)]
mod tests;
