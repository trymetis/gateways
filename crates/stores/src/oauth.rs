use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_contract::id::{AccountId, AccountTokenId, ClientId, GrantId};
use metis_gateway_contract::oauth::{
    Access, AccountToken, AuthorizationCode, Client, ClientAccess, ClientToken, Grant, OAuthStore,
    OAuthStoreError, Refreshed, ScopeSet, TokenHash, TokenPair,
};
use metis_gateway_db::Sql;

#[derive(Debug, Clone)]
pub struct StoredOAuth {
    sql: Sql,
}

impl StoredOAuth {
    #[must_use]
    pub const fn new(sql: Sql) -> Self {
        Self { sql }
    }
}

#[async_trait]
impl OAuthStore for StoredOAuth {
    async fn create_client(&self, client: Client) -> Result<(), OAuthStoreError> {
        self.sql.oauth().create_client(client).await
    }

    async fn client(&self, id: &ClientId) -> Result<Option<Client>, OAuthStoreError> {
        self.sql.oauth().client(id).await
    }

    async fn clients(&self) -> Result<Vec<Client>, OAuthStoreError> {
        self.sql.oauth().clients().await
    }

    async fn update_client(&self, client: Client) -> Result<(), OAuthStoreError> {
        self.sql.oauth().update_client(client).await
    }

    async fn delete_client(&self, id: &ClientId) -> Result<(), OAuthStoreError> {
        self.sql.oauth().delete_client(id).await
    }

    async fn save_code(&self, code: AuthorizationCode) -> Result<(), OAuthStoreError> {
        self.sql.oauth().save_code(code).await
    }

    async fn take_code(
        &self,
        code: &TokenHash,
    ) -> Result<Option<AuthorizationCode>, OAuthStoreError> {
        self.sql.oauth().take_code(code).await
    }

    async fn create_grant(&self, grant: Grant, tokens: TokenPair) -> Result<(), OAuthStoreError> {
        self.sql.oauth().create_grant(grant, tokens).await
    }

    async fn extend_grant(
        &self,
        grant: &GrantId,
        scopes: ScopeSet,
        account_token: Option<&AccountTokenId>,
        tokens: TokenPair,
    ) -> Result<(), OAuthStoreError> {
        self.sql
            .oauth()
            .extend_grant(grant, scopes, account_token, tokens)
            .await
    }

    async fn grant(
        &self,
        client: &ClientId,
        account: &AccountId,
    ) -> Result<Option<Grant>, OAuthStoreError> {
        self.sql.oauth().grant(client, account).await
    }

    async fn grant_of_token(&self, token: &TokenHash) -> Result<Option<Grant>, OAuthStoreError> {
        self.sql.oauth().grant_of_token(token).await
    }

    async fn access(&self, token: &TokenHash) -> Result<Option<Access>, OAuthStoreError> {
        self.sql.oauth().access(token).await
    }

    async fn refresh(
        &self,
        token: &TokenHash,
        next: TokenPair,
        at: Timestamp,
    ) -> Result<Refreshed, OAuthStoreError> {
        self.sql.oauth().refresh(token, next, at).await
    }

    async fn save_client_token(&self, token: ClientToken) -> Result<(), OAuthStoreError> {
        self.sql.oauth().save_client_token(token).await
    }

    async fn client_access(
        &self,
        token: &TokenHash,
    ) -> Result<Option<ClientAccess>, OAuthStoreError> {
        self.sql.oauth().client_access(token).await
    }

    async fn revoke_client_token(&self, token: &TokenHash) -> Result<(), OAuthStoreError> {
        self.sql.oauth().revoke_client_token(token).await
    }

    async fn create_account_token(&self, token: AccountToken) -> Result<(), OAuthStoreError> {
        self.sql.oauth().create_account_token(token).await
    }

    async fn account_tokens(
        &self,
        account: &AccountId,
    ) -> Result<Vec<AccountToken>, OAuthStoreError> {
        self.sql.oauth().account_tokens(account).await
    }

    async fn account_token(
        &self,
        token: &TokenHash,
    ) -> Result<Option<AccountToken>, OAuthStoreError> {
        self.sql.oauth().account_token(token).await
    }

    async fn revoke_account_token(
        &self,
        account: &AccountId,
        id: &AccountTokenId,
    ) -> Result<Vec<ClientId>, OAuthStoreError> {
        self.sql.oauth().revoke_account_token(account, id).await
    }

    async fn revoke_grant(&self, grant: &GrantId) -> Result<(), OAuthStoreError> {
        self.sql.oauth().revoke_grant(grant).await
    }

    async fn revoke_account(&self, account: &AccountId) -> Result<(), OAuthStoreError> {
        self.sql.oauth().revoke_account(account).await
    }
}

#[cfg(test)]
mod tests;
