use jiff::{SignedDuration, Timestamp};
use metis_gateway_contract::id::{AccountId, AccountTokenId, ClientId, GrantId};
use metis_gateway_contract::oauth::{
    Access, AccountToken, Authorization, AuthorizationCode, Client, ClientAccess, ClientDomain,
    ClientToken, Grant, OAuthStoreError, REFRESH_GRACE_SECONDS, RedirectUri, Refreshed, ScopeSet,
    TokenHash, TokenPair,
};

use crate::database::{DatabaseError, Row, Statement, Value};
use crate::sql::{Sql, one};

#[derive(Debug, Clone, Copy)]
pub struct SqlOAuth<'a> {
    pub(crate) sql: &'a Sql,
}

fn token_hash(row: &Row, index: usize) -> Result<TokenHash, DatabaseError> {
    <[u8; 32]>::try_from(row.blob(index)?)
        .map(TokenHash::new)
        .map_err(|_| DatabaseError::Stored("a token hash"))
}

fn client(row: &Row) -> Result<Client, DatabaseError> {
    Ok(Client {
        id: row.parsed(0)?,
        name: row.parsed(1)?,
        domain: row.optional_parsed(2)?,
        redirect_uri: row.optional_parsed(3)?,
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
        Value::from(&client.secret),
        Value::from(client.created_at),
    ]
}

fn grant(row: &Row) -> Result<Grant, DatabaseError> {
    Ok(Grant {
        id: row.parsed(0)?,
        authorization: Authorization {
            client: row.parsed(1)?,
            account: row.parsed(2)?,
            scopes: row.parsed(3)?,
        },
        created_at: row.timestamp(4)?,
        account_token: row.optional_parsed(5)?,
    })
}

fn account_token(row: &Row) -> Result<AccountToken, DatabaseError> {
    Ok(AccountToken {
        id: row.parsed(0)?,
        account: row.parsed(1)?,
        name: row.parsed(2)?,
        token: token_hash(row, 3)?,
        created_at: row.timestamp(4)?,
    })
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
            Err(DatabaseError::Unique) => Err(OAuthStoreError::ClientExists),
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
        Ok(rows.first().map(client).transpose()?)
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
        let deleted = self
            .sql
            .execute(
                self.sql.statements().oauth.delete_client,
                vec![Value::from(id.as_str())],
            )
            .await?;
        if deleted == 0 {
            return Err(OAuthStoreError::ClientNotFound);
        }
        Ok(())
    }

    pub async fn save_code(&self, code: AuthorizationCode) -> Result<(), OAuthStoreError> {
        self.sql
            .execute(
                self.sql.statements().oauth.save_code,
                vec![
                    Value::from(&code.code),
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
            .query(
                self.sql.statements().oauth.take_code,
                vec![Value::from(code)],
            )
            .await?;
        Ok(rows
            .first()
            .map(|row| {
                Ok::<_, DatabaseError>(AuthorizationCode {
                    code: *code,
                    authorization: Authorization {
                        client: row.parsed(0)?,
                        account: row.parsed(1)?,
                        scopes: row.parsed(2)?,
                    },
                    redirect_uri: row.parsed(3)?,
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
                        Value::from(grant.account_token.as_ref().map(AccountTokenId::as_str)),
                    ],
                ),
                Statement::new(
                    statements.add_access,
                    vec![
                        Value::from(&tokens.access),
                        id.clone(),
                        Value::from(tokens.access_expires_at),
                    ],
                ),
                Statement::new(
                    statements.add_refresh,
                    vec![Value::from(&tokens.refresh), id],
                ),
            ])
            .await?;
        Ok(())
    }

    pub async fn extend_grant(
        &self,
        grant: &GrantId,
        widened: ScopeSet,
        account_token: Option<&AccountTokenId>,
        tokens: TokenPair,
    ) -> Result<(), OAuthStoreError> {
        let statements = &self.sql.statements().oauth;
        let id = Value::from(grant.as_str());
        let changed = self
            .sql
            .batch(vec![
                Statement::new(
                    statements.widen_grant,
                    vec![
                        id.clone(),
                        Value::from(widened.to_string()),
                        Value::from(account_token.map(AccountTokenId::as_str)),
                    ],
                ),
                Statement::new(
                    statements.add_access_for_grant,
                    vec![
                        id.clone(),
                        Value::from(&tokens.access),
                        Value::from(tokens.access_expires_at),
                    ],
                ),
                Statement::new(
                    statements.add_refresh_for_grant,
                    vec![id, Value::from(&tokens.refresh)],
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
        Ok(rows.first().map(grant).transpose()?)
    }

    pub async fn grant_of_token(
        &self,
        token: &TokenHash,
    ) -> Result<Option<Grant>, OAuthStoreError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().oauth.grant_of_token,
                vec![Value::from(token)],
            )
            .await?;
        Ok(rows.first().map(grant).transpose()?)
    }

    pub async fn access(&self, token: &TokenHash) -> Result<Option<Access>, OAuthStoreError> {
        let rows = self
            .sql
            .query(self.sql.statements().oauth.access, vec![Value::from(token)])
            .await?;
        Ok(rows
            .first()
            .map(|row| {
                Ok::<_, DatabaseError>(Access {
                    grant: row.parsed(0)?,
                    authorization: Authorization {
                        client: row.parsed(1)?,
                        account: row.parsed(2)?,
                        scopes: row.parsed(3)?,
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
        let Some(state) = self
            .sql
            .query(statements.refresh_state, vec![Value::from(token)])
            .await?
            .into_iter()
            .next()
        else {
            return Ok(Refreshed::Unknown);
        };
        if state.optional_timestamp(1)?.is_none() {
            let changed = self
                .sql
                .batch(vec![
                    Statement::new(
                        statements.replace_refresh,
                        vec![
                            Value::from(token),
                            Value::from(at),
                            Value::from(&next.access),
                            Value::from(&next.refresh),
                        ],
                    ),
                    Statement::new(
                        statements.add_access_after_replace,
                        vec![
                            Value::from(token),
                            Value::from(&next.access),
                            Value::from(next.access_expires_at),
                        ],
                    ),
                    Statement::new(
                        statements.add_refresh_after_replace,
                        vec![
                            Value::from(token),
                            Value::from(&next.access),
                            Value::from(&next.refresh),
                        ],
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
        let Some(state) = self
            .sql
            .query(statements.refresh_state, vec![Value::from(token)])
            .await?
            .into_iter()
            .next()
        else {
            return Ok(Refreshed::Unknown);
        };
        let grant: GrantId = state.parsed(0)?;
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
                    Value::from(&token.token),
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
            .query(
                self.sql.statements().oauth.client_access,
                vec![Value::from(token)],
            )
            .await?;
        Ok(rows
            .first()
            .map(|row| {
                Ok::<_, DatabaseError>(ClientAccess {
                    client: row.parsed(0)?,
                    expires_at: row.timestamp(1)?,
                })
            })
            .transpose()?)
    }

    pub async fn revoke_client_token(&self, token: &TokenHash) -> Result<(), OAuthStoreError> {
        self.sql
            .execute(
                self.sql.statements().oauth.revoke_client_token,
                vec![Value::from(token)],
            )
            .await?;
        Ok(())
    }

    pub async fn create_account_token(&self, token: AccountToken) -> Result<(), OAuthStoreError> {
        self.sql
            .execute(
                self.sql.statements().oauth.create_account_token,
                vec![
                    Value::from(token.id.as_str()),
                    Value::from(token.account.as_str()),
                    Value::from(token.name.as_str()),
                    Value::from(&token.token),
                    Value::from(token.created_at),
                ],
            )
            .await?;
        Ok(())
    }

    pub async fn account_tokens(
        &self,
        account: &AccountId,
    ) -> Result<Vec<AccountToken>, OAuthStoreError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().oauth.account_tokens,
                vec![Value::from(account.as_str())],
            )
            .await?;
        Ok(rows.iter().map(account_token).collect::<Result<_, _>>()?)
    }

    pub async fn account_token(
        &self,
        token: &TokenHash,
    ) -> Result<Option<AccountToken>, OAuthStoreError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().oauth.account_token,
                vec![Value::from(token)],
            )
            .await?;
        Ok(rows.first().map(account_token).transpose()?)
    }

    pub async fn revoke_account_token(
        &self,
        account: &AccountId,
        id: &AccountTokenId,
    ) -> Result<Vec<ClientId>, OAuthStoreError> {
        let statements = &self.sql.statements().oauth;
        let params = vec![Value::from(account.as_str()), Value::from(id.as_str())];
        let rows = self
            .sql
            .query(statements.account_token_clients, params.clone())
            .await?;
        let deleted = self
            .sql
            .execute(statements.revoke_account_token, params)
            .await?;
        if deleted == 0 {
            return Err(OAuthStoreError::AccountTokenNotFound);
        }
        Ok(rows
            .iter()
            .map(|row| row.parsed(0))
            .collect::<Result<_, _>>()?)
    }

    pub async fn revoke_grant(&self, grant: &GrantId) -> Result<(), OAuthStoreError> {
        self.sql
            .execute(
                self.sql.statements().oauth.revoke_grant,
                vec![Value::from(grant.as_str())],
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
                    statements.revoke_account_codes,
                    statements.revoke_account_tokens,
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
