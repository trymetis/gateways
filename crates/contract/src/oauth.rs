use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use async_trait::async_trait;
use jiff::Timestamp;
use strum::{EnumString, IntoStaticStr};
use url::Host;

use crate::address::{Domain, DomainError};
use crate::backend::BackendError;
use crate::checked::checked_string;
use crate::id::{AccountId, AccountTokenId, ClientId, GrantId};
use crate::meta::Resource;
use crate::web::{HttpsOrLoopbackHttp, WebUrl, is_private};

pub const MAX_LABEL_CHARS: usize = 100;
pub const REFRESH_GRACE_SECONDS: i64 = 60;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0} is not a scope")]
pub struct UnknownScope(pub String);

fn unknown_scope(value: &str) -> UnknownScope {
    UnknownScope(value.to_owned())
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OAuthValueError {
    #[error("a client name holds 1 to {MAX_LABEL_CHARS} characters and no control characters")]
    ClientName,
    #[error("a token name holds 1 to {MAX_LABEL_CHARS} characters and no control characters")]
    AccountTokenName,
    #[error(transparent)]
    ClientDomain(#[from] DomainError),
    #[error("a scope list names at least one scope")]
    ScopeEmpty,
    #[error(transparent)]
    Scope(#[from] UnknownScope),
}

fn is_label(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= MAX_LABEL_CHARS
        && !value.chars().any(char::is_control)
}

fn check_client_name(value: String) -> Result<String, OAuthValueError> {
    if is_label(&value) {
        Ok(value)
    } else {
        Err(OAuthValueError::ClientName)
    }
}

checked_string!(ClientName, OAuthValueError, check_client_name);

fn check_account_token_name(value: String) -> Result<String, OAuthValueError> {
    if is_label(&value) {
        Ok(value)
    } else {
        Err(OAuthValueError::AccountTokenName)
    }
}

checked_string!(AccountTokenName, OAuthValueError, check_account_token_name);

pub type RedirectUri = WebUrl<HttpsOrLoopbackHttp>;

fn private_host(value: &str) -> Option<String> {
    let host = Host::parse(value).ok()?;
    let borrowed = match &host {
        Host::Domain(domain) => Host::Domain(domain.as_str()),
        Host::Ipv4(address) => Host::Ipv4(*address),
        Host::Ipv6(address) => Host::Ipv6(*address),
    };
    is_private(&borrowed).then(|| host.to_string())
}

fn normalize_client_domain(value: String) -> Result<String, OAuthValueError> {
    if let Some(host) = private_host(&value) {
        return Ok(host);
    }
    let domain = Domain::try_from(value)?;
    Ok(domain.into())
}

checked_string!(ClientDomain, OAuthValueError, normalize_client_domain);

impl ClientDomain {
    #[must_use]
    pub fn admits(&self, host: &str) -> bool {
        self.0.eq_ignore_ascii_case(host)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, IntoStaticStr, EnumString)]
#[strum(
    serialize_all = "snake_case",
    parse_err_ty = UnknownScope,
    parse_err_fn = unknown_scope
)]
pub enum Scope {
    Mail,
    Drive,
    Calendar,
    Contacts,
    Subscriptions,
}

impl Scope {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        self.into()
    }

    #[must_use]
    pub const fn resource(self) -> Option<Resource> {
        match self {
            Self::Mail => Some(Resource::Mail),
            Self::Drive => Some(Resource::Drive),
            Self::Calendar => Some(Resource::Calendar),
            Self::Contacts => Some(Resource::Contacts),
            Self::Subscriptions => None,
        }
    }
}

impl From<Resource> for Scope {
    fn from(resource: Resource) -> Self {
        match resource {
            Resource::Mail => Self::Mail,
            Resource::Drive => Self::Drive,
            Resource::Calendar => Self::Calendar,
            Resource::Contacts => Self::Contacts,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeSet(BTreeSet<Scope>);

impl ScopeSet {
    pub fn new(scopes: impl IntoIterator<Item = Scope>) -> Result<Self, OAuthValueError> {
        let set: BTreeSet<Scope> = scopes.into_iter().collect();
        if set.is_empty() {
            return Err(OAuthValueError::ScopeEmpty);
        }
        Ok(Self(set))
    }

    #[must_use]
    pub fn contains(&self, scope: Scope) -> bool {
        self.0.contains(&scope)
    }

    pub fn iter(&self) -> impl Iterator<Item = Scope> + '_ {
        self.0.iter().copied()
    }

    #[must_use]
    pub fn is_subset(&self, other: &Self) -> bool {
        self.0.is_subset(&other.0)
    }
}

impl FromStr for ScopeSet {
    type Err = OAuthValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let scopes = value
            .split(' ')
            .filter(|part| !part.is_empty())
            .map(str::parse)
            .collect::<Result<Vec<Scope>, _>>()?;
        Self::new(scopes)
    }
}

impl fmt::Display for ScopeSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, scope) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }
            f.write_str(scope.as_str())?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TokenHash([u8; 32]);

impl TokenHash {
    #[must_use]
    pub const fn new(digest: [u8; 32]) -> Self {
        Self(digest)
    }

    #[must_use]
    pub const fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    pub id: ClientId,
    pub name: ClientName,
    pub domain: Option<ClientDomain>,
    pub redirect_uri: Option<RedirectUri>,
    pub push: bool,
    pub secret: TokenHash,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorization {
    pub client: ClientId,
    pub account: AccountId,
    pub scopes: ScopeSet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizationCode {
    pub code: TokenHash,
    pub authorization: Authorization,
    pub redirect_uri: RedirectUri,
    pub expires_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountToken {
    pub id: AccountTokenId,
    pub account: AccountId,
    pub name: AccountTokenName,
    pub token: TokenHash,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub id: GrantId,
    pub authorization: Authorization,
    pub account_token: Option<AccountTokenId>,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenPair {
    pub access: TokenHash,
    pub access_expires_at: Timestamp,
    pub refresh: TokenHash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    pub grant: GrantId,
    pub authorization: Authorization,
    pub expires_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientAccess {
    pub client: ClientId,
    pub expires_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientToken {
    pub token: TokenHash,
    pub access: ClientAccess,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refreshed {
    Rotated(Access),
    Repeated(Access),
    Reused { grant: GrantId },
    Unknown,
}

#[derive(Debug, thiserror::Error)]
pub enum OAuthStoreError {
    #[error("no client has that id")]
    ClientNotFound,
    #[error("a client with that id exists")]
    ClientExists,
    #[error("no grant has that id")]
    GrantNotFound,
    #[error("the account has no token with that id")]
    AccountTokenNotFound,
    #[error(transparent)]
    Backend(#[from] BackendError),
}

#[async_trait]
pub trait OAuthStore: Send + Sync {
    async fn create_client(&self, client: Client) -> Result<(), OAuthStoreError>;
    async fn client(&self, id: &ClientId) -> Result<Option<Client>, OAuthStoreError>;
    async fn clients(&self) -> Result<Vec<Client>, OAuthStoreError>;
    async fn update_client(&self, client: Client) -> Result<(), OAuthStoreError>;
    async fn delete_client(&self, id: &ClientId) -> Result<(), OAuthStoreError>;
    async fn save_code(&self, code: AuthorizationCode) -> Result<(), OAuthStoreError>;
    async fn take_code(
        &self,
        code: &TokenHash,
    ) -> Result<Option<AuthorizationCode>, OAuthStoreError>;
    async fn create_grant(&self, grant: Grant, tokens: TokenPair) -> Result<(), OAuthStoreError>;
    async fn extend_grant(
        &self,
        grant: &GrantId,
        scopes: ScopeSet,
        account_token: Option<&AccountTokenId>,
        tokens: TokenPair,
    ) -> Result<(), OAuthStoreError>;
    async fn grant(
        &self,
        client: &ClientId,
        account: &AccountId,
    ) -> Result<Option<Grant>, OAuthStoreError>;
    async fn grant_of_token(&self, token: &TokenHash) -> Result<Option<Grant>, OAuthStoreError>;
    async fn access(&self, token: &TokenHash) -> Result<Option<Access>, OAuthStoreError>;
    async fn refresh(
        &self,
        token: &TokenHash,
        next: TokenPair,
        at: Timestamp,
    ) -> Result<Refreshed, OAuthStoreError>;
    async fn save_client_token(&self, token: ClientToken) -> Result<(), OAuthStoreError>;
    async fn client_access(
        &self,
        token: &TokenHash,
    ) -> Result<Option<ClientAccess>, OAuthStoreError>;
    async fn revoke_client_token(&self, token: &TokenHash) -> Result<(), OAuthStoreError>;
    async fn create_account_token(&self, token: AccountToken) -> Result<(), OAuthStoreError>;
    async fn account_tokens(
        &self,
        account: &AccountId,
    ) -> Result<Vec<AccountToken>, OAuthStoreError>;
    async fn account_token(
        &self,
        token: &TokenHash,
    ) -> Result<Option<AccountToken>, OAuthStoreError>;
    async fn revoke_account_token(
        &self,
        account: &AccountId,
        id: &AccountTokenId,
    ) -> Result<Vec<ClientId>, OAuthStoreError>;
    async fn revoke_grant(&self, grant: &GrantId) -> Result<(), OAuthStoreError>;
    async fn revoke_account(&self, account: &AccountId) -> Result<(), OAuthStoreError>;
}

#[cfg(test)]
mod tests;
