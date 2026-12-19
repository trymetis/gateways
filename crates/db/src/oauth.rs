use jiff::{SignedDuration, Timestamp};
use metis_gateway_contract::id::{AccountId, ClientId, GrantId};
use metis_gateway_contract::oauth::{
    Access, Authorization, AuthorizationCode, Client, ClientAccess, ClientDomain, ClientName,
    ClientToken, Grant, OAuthStoreError, REFRESH_GRACE_SECONDS, RedirectUri, Refreshed, ScopeSet,
    TokenHash, TokenPair,
};

use crate::database::{DatabaseError, Row, Statement, Value};
use crate::sql::{Sql, first, one};

#[derive(Debug, Clone, Copy)]
pub struct SqlOAuth<'a> {
    pub(crate) sql: &'a Sql,
}

fn hash(hash: &TokenHash) -> Value {
    Value::Blob(hash.bytes().to_vec())
}

fn token_hash(row: &Row, index: usize) -> Result<TokenHash, DatabaseError> {
    <[u8; 32]>::try_from(row.blob(index)?)
        .map(TokenHash::new)
        .map_err(|_| DatabaseError::Stored("a token hash"))
}

fn stored<T: TryFrom<String>>(value: String, what: &'static str) -> Result<T, DatabaseError> {
    T::try_from(value).map_err(|_| DatabaseError::Stored(what))
}

fn scopes(row: &Row, index: usize) -> Result<ScopeSet, DatabaseError> {
    row.text(index)?
        .parse()
        .map_err(|_| DatabaseError::Stored("a scope list"))
}

fn client(row: &Row) -> Result<Client, DatabaseError> {
    Ok(Client {
        id: stored::<ClientId>(row.text(0)?, "a client id")?,
        name: stored::<ClientName>(row.text(1)?, "a client name")?,
        domain: row
            .optional_text(2)?
            .map(|domain| stored::<ClientDomain>(domain, "a client domain"))
            .transpose()?,
        redirect_uri: row
            .optional_text(3)?
            .map(|uri| {
                uri.parse::<RedirectUri>()
                    .map_err(|_| DatabaseError::Stored("a redirect address"))
            })
            .transpose()?,
        push: row.boolean(4)?,
        secret: token_hash(row, 5)?,
        created_at: row.timestamp(6)?,
    })
}

fn client_params(client: &Client) -> Vec<Value> {
    vec![
        Value::from(client.id.as_str()),
        Value::from(client.name.as_str()),
        Value::from(client.domain.as_ref().map(ClientDomain::as_str)),
        Value::from(client.redirect_uri.as_ref().map(RedirectUri::as_str)),
        Value::from(client.push),
        hash(&client.secret),
        Value::from(client.created_at),
    ]
}

impl SqlOAuth<'_> {
    pub async fn create_client(&self, client: Client) -> Result<(), OAuthStoreError> {
        match self
            .sql
            .execute(
                self.sql.statements().oauth.create_client,
                client_params(&client),
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(DatabaseError::Constraint) => Err(OAuthStoreError::ClientExists),
            Err(error) => Err(error.into()),
        }
    }

    pub async fn client(&self, id: &ClientId) -> Result<Option<Client>, OAuthStoreError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().oauth.client,
                vec![Value::from(id.as_str())],
            )
            .await?;
        Ok(first(rows).map(|row| client(&row)).transpose()?)
    }

    pub async fn clients(&self) -> Result<Vec<Client>, OAuthStoreError> {
        let rows = self
            .sql
            .query(self.sql.statements().oauth.clients, Vec::new())
            .await?;
        Ok(rows.iter().map(client).collect::<Result<_, _>>()?)
    }

    pub async fn update_client(&self, client: Client) -> Result<(), OAuthStoreError> {
        let mut params = client_params(&client);
        params.pop();
        let changed = self
            .sql
            .execute(self.sql.statements().oauth.update_client, params)
            .await?;
        if changed == 0 {
            return Err(OAuthStoreError::ClientNotFound);
        }
        Ok(())
    }

    pub async fn delete_client(&self, id: &ClientId) -> Result<(), OAuthStoreError> {
        let statements = &self.sql.statements().oauth;
        let id = Value::from(id.as_str());
        let changed = self
            .sql
            .batch(
                [
                    statements.delete_client_access,
                    statements.delete_client_refresh,
                    statements.delete_client_codes,
                    statements.delete_client_tokens,
                    statements.delete_client_grants,
                    statements.delete_client,
                ]
                .into_iter()
                .map(|sql| Statement::new(sql, vec![id.clone()]))
                .collect(),
            )
            .await?;
        if !one(&changed, 5) {
            return Err(OAuthStoreError::ClientNotFound);
        }
        Ok(())
    }

    pub async fn save_code(&self, code: AuthorizationCode) -> Result<(), OAuthStoreError> {
        self.sql
            .execute(
                self.sql.statements().oauth.save_code,
                vec![
                    hash(&code.code),
                    Value::from(code.authorization.client.as_str()),
                    Value::from(code.authorization.account.as_str()),
                    Value::from(code.authorization.scopes.to_string()),
                    Value::from(code.redirect_uri.as_str()),
                    Value::from(code.expires_at),
                ],
            )
            .await?;
        Ok(())
    }

    pub async fn take_code(
        &self,
        code: &TokenHash,
    ) -> Result<Option<AuthorizationCode>, OAuthStoreError> {
        let rows = self
            .sql
            .query(self.sql.statements().oauth.take_code, vec![hash(code)])
            .await?;
        Ok(first(rows)
            .map(|row| {
                Ok::<_, DatabaseError>(AuthorizationCode {
                    code: *code,
                    authorization: Authorization {
                        client: stored(row.text(0)?, "a client id")?,
                        account: stored(row.text(1)?, "an account id")?,
                        scopes: scopes(&row, 2)?,
                    },
                    redirect_uri: row
                        .text(3)?
                        .parse()
                        .map_err(|_| DatabaseError::Stored("a redirect address"))?,
                    expires_at: row.timestamp(4)?,
                })
            })
            .transpose()?)
    }

    pub async fn create_grant(
        &self,
        grant: Grant,
        tokens: TokenPair,
    ) -> Result<(), OAuthStoreError> {
        let statements = &self.sql.statements().oauth;
        let id = Value::from(grant.id.as_str());
        self.sql
            .batch(vec![
                Statement::new(
                    statements.create_grant,
                    vec![
                        id.clone(),
                        Value::from(grant.authorization.client.as_str()),
                        Value::from(grant.authorization.account.as_str()),
                        Value::from(grant.authorization.scopes.to_string()),
                        Value::from(grant.created_at),
                    ],
                ),
                Statement::new(
                    statements.add_access,
                    vec![
                        hash(&tokens.access),
                        id.clone(),
                        Value::from(tokens.access_expires_at),
                    ],
                ),
                Statement::new(statements.add_refresh, vec![hash(&tokens.refresh), id]),
            ])
            .await?;
        Ok(())
    }

    pub async fn extend_grant(
        &self,
        grant: &GrantId,
        widened: ScopeSet,
        tokens: TokenPair,
    ) -> Result<(), OAuthStoreError> {
        let statements = &self.sql.statements().oauth;
        let id = Value::from(grant.as_str());
        let changed = self
            .sql
            .batch(vec![
                Statement::new(
                    statements.widen_grant,
                    vec![id.clone(), Value::from(widened.to_string())],
                ),
                Statement::new(
                    statements.add_access_for_grant,
                    vec![
                        id.clone(),
                        hash(&tokens.access),
                        Value::from(tokens.access_expires_at),
                    ],
                ),
                Statement::new(
                    statements.add_refresh_for_grant,
                    vec![id, hash(&tokens.refresh)],
                ),
            ])
            .await?;
        if !one(&changed, 0) {
            return Err(OAuthStoreError::GrantNotFound);
        }
        Ok(())
    }

    pub async fn grant(
        &self,
        client: &ClientId,
        account: &AccountId,
    ) -> Result<Option<Grant>, OAuthStoreError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().oauth.grant,
                vec![Value::from(client.as_str()), Value::from(account.as_str())],
            )
            .await?;
        Ok(first(rows)
            .map(|row| {
                Ok::<_, DatabaseError>(Grant {
                    id: stored(row.text(0)?, "a grant id")?,
                    authorization: Authorization {
                        client: stored(row.text(1)?, "a client id")?,
                        account: stored(row.text(2)?, "an account id")?,
                        scopes: scopes(&row, 3)?,
                    },
                    created_at: row.timestamp(4)?,
                })
            })
            .transpose()?)
    }

    pub async fn access(&self, token: &TokenHash) -> Result<Option<Access>, OAuthStoreError> {
        let rows = self
            .sql
            .query(self.sql.statements().oauth.access, vec![hash(token)])
            .await?;
        Ok(first(rows)
            .map(|row| {
                Ok::<_, DatabaseError>(Access {
                    grant: stored(row.text(0)?, "a grant id")?,
                    authorization: Authorization {
                        client: stored(row.text(1)?, "a client id")?,
                        account: stored(row.text(2)?, "an account id")?,
                        scopes: scopes(&row, 3)?,
                    },
                    expires_at: row.timestamp(4)?,
                })
            })
            .transpose()?)
    }

    pub async fn refresh(
        &self,
        token: &TokenHash,
        next: TokenPair,
        at: Timestamp,
    ) -> Result<Refreshed, OAuthStoreError> {
        let statements = &self.sql.statements().oauth;
        let Some(state) = first(
            self.sql
                .query(statements.refresh_state, vec![hash(token)])
                .await?,
        ) else {
            return Ok(Refreshed::Unknown);
        };
        if state.optional_timestamp(1)?.is_none() {
            let changed = self
                .sql
                .batch(vec![
                    Statement::new(
                        statements.replace_refresh,
                        vec![
                            hash(token),
                            Value::from(at),
                            hash(&next.access),
                            hash(&next.refresh),
                        ],
                    ),
                    Statement::new(
                        statements.add_access_after_replace,
                        vec![
                            hash(token),
                            hash(&next.access),
                            Value::from(next.access_expires_at),
                        ],
                    ),
                    Statement::new(
                        statements.add_refresh_after_replace,
                        vec![hash(token), hash(&next.access), hash(&next.refresh)],
                    ),
                ])
                .await?;
            if one(&changed, 0) {
                return Ok(self
                    .access(&next.access)
                    .await?
                    .map_or(Refreshed::Unknown, Refreshed::Rotated));
            }
        }
        let Some(state) = first(
            self.sql
                .query(statements.refresh_state, vec![hash(token)])
                .await?,
        ) else {
            return Ok(Refreshed::Unknown);
        };
        let grant: GrantId = stored(state.text(0)?, "a grant id")?;
        let (Some(replaced_at), Some(next_access)) =
            (state.optional_timestamp(1)?, state.optional_blob(2)?)
        else {
            return Ok(Refreshed::Unknown);
        };
        if at.duration_since(replaced_at) > SignedDuration::from_secs(REFRESH_GRACE_SECONDS) {
            return Ok(Refreshed::Reused { grant });
        }
        let next_access = <[u8; 32]>::try_from(next_access)
            .map(TokenHash::new)
            .map_err(|_| DatabaseError::Stored("a token hash"))?;
        Ok(self
            .access(&next_access)
            .await?
            .map_or(Refreshed::Unknown, Refreshed::Repeated))
    }

    pub async fn save_client_token(&self, token: ClientToken) -> Result<(), OAuthStoreError> {
        self.sql
            .execute(
                self.sql.statements().oauth.save_client_token,
                vec![
                    hash(&token.token),
                    Value::from(token.access.client.as_str()),
                    Value::from(token.access.expires_at),
                ],
            )
            .await?;
        Ok(())
    }

    pub async fn client_access(
        &self,
        token: &TokenHash,
    ) -> Result<Option<ClientAccess>, OAuthStoreError> {
        let rows = self
            .sql
            .query(self.sql.statements().oauth.client_access, vec![hash(token)])
            .await?;
        Ok(first(rows)
            .map(|row| {
                Ok::<_, DatabaseError>(ClientAccess {
                    client: stored(row.text(0)?, "a client id")?,
                    expires_at: row.timestamp(1)?,
                })
            })
            .transpose()?)
    }

    pub async fn revoke_token(&self, token: &TokenHash) -> Result<(), OAuthStoreError> {
        let statements = &self.sql.statements().oauth;
        self.sql
            .batch(
                [
                    statements.revoke_access,
                    statements.revoke_refresh,
                    statements.revoke_client_token,
                ]
                .into_iter()
                .map(|sql| Statement::new(sql, vec![hash(token)]))
                .collect(),
            )
            .await?;
        Ok(())
    }

    pub async fn revoke_grant(&self, grant: &GrantId) -> Result<(), OAuthStoreError> {
        let statements = &self.sql.statements().oauth;
        let id = Value::from(grant.as_str());
        self.sql
            .batch(
                [
                    statements.revoke_grant_access,
                    statements.revoke_grant_refresh,
                    statements.revoke_grant,
                ]
                .into_iter()
                .map(|sql| Statement::new(sql, vec![id.clone()]))
                .collect(),
            )
            .await?;
        Ok(())
    }

    pub async fn revoke_account(&self, account: &AccountId) -> Result<(), OAuthStoreError> {
        let statements = &self.sql.statements().oauth;
        let id = Value::from(account.as_str());
        self.sql
            .batch(
                [
                    statements.revoke_account_access,
                    statements.revoke_account_refresh,
                    statements.revoke_account_codes,
                    statements.revoke_account_grants,
                ]
                .into_iter()
                .map(|sql| Statement::new(sql, vec![id.clone()]))
                .collect(),
            )
            .await?;
        Ok(())
    }
}
