use std::fmt;

use jiff::Timestamp;
use metis_gateway_contract::account::{
    AccountIdentity, AccountName, AccountProfile, AccountSummary, AccountsError, Avatar,
    CREDENTIAL_STAMP_BYTES, CredentialStamp, DisplayName, RECOVERY_CODE_COUNT,
};
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::oauth::TokenHash;

use crate::database::{DatabaseError, Row, Statement, Value};
use crate::sql::{Sql, first, one};

#[derive(Clone, PartialEq, Eq)]
pub struct PasswordHash(String);

impl PasswordHash {
    #[must_use]
    pub const fn new(phc: String) -> Self {
        Self(phc)
    }

    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for PasswordHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PasswordHash(redacted)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPassword {
    pub hash: PasswordHash,
    pub recovery: [TokenHash; RECOVERY_CODE_COUNT],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAccount {
    pub identity: AccountIdentity,
    pub password: Option<NewPassword>,
    pub stamp: CredentialStamp,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    pub account: AccountId,
    pub password: Option<PasswordHash>,
    pub deleted: bool,
    pub failures: u32,
    pub refused_until: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    Link(TokenHash),
    Recovery(TokenHash),
}

#[derive(Debug, Clone, Copy)]
pub struct SqlAccounts<'a> {
    pub(crate) sql: &'a Sql,
}

fn hash(hash: &TokenHash) -> Value {
    Value::Blob(hash.bytes().to_vec())
}

fn stamp(stamp: &CredentialStamp) -> Value {
    Value::Blob(stamp.bytes().to_vec())
}

fn account_id(row: &Row, index: usize) -> Result<AccountId, DatabaseError> {
    AccountId::try_from(row.text(index)?).map_err(|_| DatabaseError::Stored("an account id"))
}

fn identity(row: &Row) -> Result<AccountIdentity, DatabaseError> {
    Ok(AccountIdentity {
        id: account_id(row, 0)?,
        name: AccountName::try_from(row.text(1)?)
            .map_err(|_| DatabaseError::Stored("an account name"))?,
        display_name: row
            .optional_text(2)?
            .map(DisplayName::try_from)
            .transpose()
            .map_err(|_| DatabaseError::Stored("a display name"))?,
    })
}

fn codes(account: &AccountId, recovery: &[TokenHash; RECOVERY_CODE_COUNT]) -> Vec<Value> {
    let mut params = vec![Value::from(account.as_str())];
    params.extend(recovery.iter().map(hash));
    params
}

impl SqlAccounts<'_> {
    pub async fn create(&self, account: NewAccount) -> Result<(), AccountsError> {
        let statements = &self.sql.statements().accounts;
        let identity = &account.identity;
        let mut batch = vec![Statement::new(
            statements.create,
            vec![
                Value::from(identity.id.as_str()),
                Value::from(identity.name.as_str()),
                Value::from(identity.display_name.as_ref().map(DisplayName::as_str)),
                Value::from(
                    account
                        .password
                        .as_ref()
                        .map(|password| password.hash.as_str()),
                ),
                stamp(&account.stamp),
                Value::from(account.created_at),
            ],
        )];
        if let Some(password) = &account.password {
            batch.push(Statement::new(
                statements.add_codes,
                codes(&identity.id, &password.recovery),
            ));
        }
        match self.sql.batch(batch).await {
            Ok(_) => Ok(()),
            Err(DatabaseError::Constraint) => Err(AccountsError::AlreadyExists),
            Err(error) => Err(error.into()),
        }
    }

    pub async fn list(&self) -> Result<Vec<AccountSummary>, AccountsError> {
        let rows = self
            .sql
            .query(self.sql.statements().accounts.list, Vec::new())
            .await?;
        Ok(rows
            .iter()
            .map(|row| {
                Ok(AccountSummary {
                    identity: identity(row)?,
                    deleted: row.boolean(3)?,
                    created_at: row.timestamp(4)?,
                })
            })
            .collect::<Result<_, DatabaseError>>()?)
    }

    pub async fn find(&self, name: &AccountName) -> Result<Option<AccountId>, AccountsError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().accounts.find,
                vec![Value::from(name.as_str())],
            )
            .await?;
        Ok(first(rows).map(|row| account_id(&row, 0)).transpose()?)
    }

    async fn state(&self, name: &AccountName) -> Result<(AccountId, bool), AccountsError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().accounts.state,
                vec![Value::from(name.as_str())],
            )
            .await?;
        let row = first(rows).ok_or(AccountsError::NotFound)?;
        Ok((account_id(&row, 0)?, row.boolean(1)?))
    }

    pub async fn credentials(
        &self,
        name: &AccountName,
    ) -> Result<Option<Credentials>, AccountsError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().accounts.credentials,
                vec![Value::from(name.as_str())],
            )
            .await?;
        Ok(first(rows)
            .map(|row| {
                Ok::<_, DatabaseError>(Credentials {
                    account: account_id(&row, 0)?,
                    password: row.optional_text(1)?.map(PasswordHash::new),
                    deleted: row.boolean(2)?,
                    failures: u32::try_from(row.integer(3)?)
                        .map_err(|_| DatabaseError::Stored("a failure count"))?,
                    refused_until: row.optional_timestamp(4)?,
                })
            })
            .transpose()?)
    }

    pub async fn count_failure(&self, account: &AccountId) -> Result<u32, AccountsError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().accounts.count_failure,
                vec![Value::from(account.as_str())],
            )
            .await?;
        let row = first(rows).ok_or(AccountsError::NotFound)?;
        Ok(u32::try_from(row.integer(0)?).map_err(|_| DatabaseError::Stored("a failure count"))?)
    }

    pub async fn refuse_until(
        &self,
        account: &AccountId,
        until: Timestamp,
    ) -> Result<(), AccountsError> {
        self.changed(
            self.sql.statements().accounts.refuse_until,
            vec![Value::from(account.as_str()), Value::from(until)],
        )
        .await
    }

    pub async fn clear_failures(&self, account: &AccountId) -> Result<(), AccountsError> {
        self.changed(
            self.sql.statements().accounts.clear_failures,
            vec![Value::from(account.as_str())],
        )
        .await
    }

    pub async fn replace_password(
        &self,
        account: &AccountId,
        secret: Secret,
        now: Timestamp,
        password: NewPassword,
        new_stamp: CredentialStamp,
    ) -> Result<bool, AccountsError> {
        let statements = &self.sql.statements().accounts;
        let id = Value::from(account.as_str());
        let (set, secret_hash) = match secret {
            Secret::Link(link) => (statements.set_password_with_link, link),
            Secret::Recovery(code) => (statements.set_password_with_code, code),
        };
        let mut set_params = vec![
            id.clone(),
            Value::from(password.hash.as_str()),
            stamp(&new_stamp),
            hash(&secret_hash),
        ];
        if matches!(secret, Secret::Link(_)) {
            set_params.push(Value::from(now));
        }
        let mut add_params = codes(account, &password.recovery);
        add_params.push(stamp(&new_stamp));
        let mut batch = vec![
            Statement::new(set, set_params),
            Statement::new(
                statements.clear_codes_after,
                vec![id.clone(), stamp(&new_stamp)],
            ),
            Statement::new(statements.add_codes_after, add_params),
        ];
        if matches!(secret, Secret::Link(_)) {
            batch.push(Statement::new(
                statements.consume_link_after,
                vec![id, hash(&secret_hash), stamp(&new_stamp)],
            ));
        }
        let changed = self.sql.batch(batch).await?;
        Ok(one(&changed, 0))
    }

    pub async fn add_link(
        &self,
        name: &AccountName,
        link: TokenHash,
        expires_at: Timestamp,
    ) -> Result<(), AccountsError> {
        let changed = self
            .sql
            .execute(
                self.sql.statements().accounts.add_link,
                vec![
                    Value::from(name.as_str()),
                    hash(&link),
                    Value::from(expires_at),
                ],
            )
            .await?;
        if changed > 0 {
            return Ok(());
        }
        match self.state(name).await? {
            (_, true) => Err(AccountsError::Deleted),
            (_, false) => Err(AccountsError::NotFound),
        }
    }

    pub async fn delete(
        &self,
        name: &AccountName,
        new_stamp: CredentialStamp,
    ) -> Result<AccountId, AccountsError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().accounts.delete,
                vec![Value::from(name.as_str()), stamp(&new_stamp)],
            )
            .await?;
        if let Some(row) = first(rows) {
            return Ok(account_id(&row, 0)?);
        }
        match self.state(name).await? {
            (_, true) => Err(AccountsError::Deleted),
            (_, false) => Err(AccountsError::NotFound),
        }
    }

    pub async fn purge(&self, name: &AccountName) -> Result<AccountId, AccountsError> {
        let statements = &self.sql.statements().accounts;
        let (account, deleted) = self.state(name).await?;
        if !deleted {
            return Err(AccountsError::NotDeleted);
        }
        let id = Value::from(account.as_str());
        self.sql
            .batch(vec![
                Statement::new(statements.purge_codes, vec![id.clone()]),
                Statement::new(statements.purge_links, vec![id.clone()]),
                Statement::new(statements.purge_account, vec![id]),
            ])
            .await?;
        Ok(account)
    }

    pub async fn profile(&self, account: &AccountId) -> Result<AccountProfile, AccountsError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().accounts.profile,
                vec![Value::from(account.as_str())],
            )
            .await?;
        let row = first(rows).ok_or(AccountsError::NotFound)?;
        let stamp = <[u8; CREDENTIAL_STAMP_BYTES]>::try_from(row.blob(4)?)
            .map_err(|_| DatabaseError::Stored("a credential stamp"))?;
        Ok(AccountProfile {
            identity: identity(&row)?,
            avatar: row
                .optional_blob(3)?
                .map(|bytes| Avatar::try_from(bytes::Bytes::from(bytes)))
                .transpose()
                .map_err(|_| DatabaseError::Stored("an avatar"))?,
            credential_stamp: CredentialStamp::new(stamp),
        })
    }

    pub async fn set_display_name(
        &self,
        account: &AccountId,
        display_name: Option<DisplayName>,
    ) -> Result<(), AccountsError> {
        self.changed(
            self.sql.statements().accounts.set_display_name,
            vec![
                Value::from(account.as_str()),
                Value::from(display_name.as_ref().map(DisplayName::as_str)),
            ],
        )
        .await
    }

    pub async fn set_avatar(
        &self,
        account: &AccountId,
        avatar: Avatar,
    ) -> Result<(), AccountsError> {
        self.changed(
            self.sql.statements().accounts.set_avatar,
            vec![
                Value::from(account.as_str()),
                Value::Blob(avatar.bytes().to_vec()),
            ],
        )
        .await
    }

    pub async fn clear_avatar(&self, account: &AccountId) -> Result<(), AccountsError> {
        self.changed(
            self.sql.statements().accounts.set_avatar,
            vec![Value::from(account.as_str()), Value::Null],
        )
        .await
    }

    async fn changed(&self, sql: &'static str, params: Vec<Value>) -> Result<(), AccountsError> {
        if self.sql.execute(sql, params).await? == 0 {
            return Err(AccountsError::NotFound);
        }
        Ok(())
    }
}
