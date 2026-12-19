use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_contract::account::{
    AccountCreated, AccountIdentity, AccountName, AccountProfile, AccountSummary, Accounts,
    AccountsError, Avatar, CREDENTIAL_STAMP_BYTES, CredentialStamp, DisplayName, IssuedLink,
    LINK_TOKEN_BYTES, LinkToken, Password, PasswordToken, RECOVERY_CODE_BYTES, RECOVERY_CODE_COUNT,
    RecoveryCode, RecoveryCodes,
};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::oauth::TokenHash;
use metis_gateway_contract::platform::{Platform, PlatformError};
use sha2::{Digest, Sha256};
use uuid::Builder;

use crate::hasher::PasswordHasher;
use crate::policy::Policy;
use metis_gateway_db::{Credentials, NewAccount, NewPassword, Secret, Sql};

const UUID_RANDOM_BYTES: usize = 10;

pub struct LocalAccounts {
    sql: Sql,
    hasher: Arc<dyn PasswordHasher>,
    platform: Arc<dyn Platform>,
    policy: Policy,
}

impl fmt::Debug for LocalAccounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalAccounts")
            .field("policy", &self.policy)
            .finish_non_exhaustive()
    }
}

fn backend(error: PlatformError) -> AccountsError {
    AccountsError::Backend(BackendError::new(error))
}

fn digest(bytes: &[u8]) -> TokenHash {
    TokenHash::new(Sha256::digest(bytes).into())
}

fn refused(credentials: &Credentials, now: Timestamp) -> Result<(), AccountsError> {
    match credentials.refused_until {
        Some(until) if until > now => Err(AccountsError::Throttled { until }),
        _ => Ok(()),
    }
}

impl LocalAccounts {
    #[must_use]
    pub fn new(
        sql: Sql,
        hasher: Arc<dyn PasswordHasher>,
        platform: Arc<dyn Platform>,
        policy: Policy,
    ) -> Self {
        Self {
            sql,
            hasher,
            platform,
            policy,
        }
    }

    fn random<const N: usize>(&self) -> Result<[u8; N], AccountsError> {
        let mut bytes = [0_u8; N];
        self.platform.fill_random(&mut bytes).map_err(backend)?;
        Ok(bytes)
    }

    fn new_id(&self) -> Result<AccountId, AccountsError> {
        let random = self.random::<UUID_RANDOM_BYTES>()?;
        let millis = u64::try_from(self.platform.now().as_millisecond()).unwrap_or(0);
        AccountId::try_from(
            Builder::from_unix_timestamp_millis(millis, &random)
                .into_uuid()
                .to_string(),
        )
        .map_err(|error| AccountsError::Backend(BackendError::new(error)))
    }

    fn stamp(&self) -> Result<CredentialStamp, AccountsError> {
        Ok(CredentialStamp::new(
            self.random::<CREDENTIAL_STAMP_BYTES>()?,
        ))
    }

    async fn new_password(
        &self,
        password: &Password,
    ) -> Result<(NewPassword, RecoveryCodes), AccountsError> {
        let hash = self.hasher.hash(password).await?;
        let random = self.random::<{ RECOVERY_CODE_COUNT * RECOVERY_CODE_BYTES }>()?;
        let (chunks, _) = random.as_chunks::<RECOVERY_CODE_BYTES>();
        let codes: [RecoveryCode; RECOVERY_CODE_COUNT] = std::array::from_fn(|index| {
            RecoveryCode::from_random(chunks.get(index).copied().unwrap_or_default())
        });
        let recovery = codes.clone().map(|code| digest(code.bytes()));
        Ok((NewPassword { hash, recovery }, RecoveryCodes::new(codes)))
    }

    async fn failed(&self, account: &AccountId) -> Result<(), AccountsError> {
        let failures = self.sql.accounts().count_failure(account).await?;
        if let Some(wait) = self.policy.throttle.wait(failures) {
            let until = self
                .platform
                .now()
                .saturating_add(wait)
                .unwrap_or(Timestamp::MAX);
            self.sql.accounts().refuse_until(account, until).await?;
        }
        Ok(())
    }

    async fn succeeded(&self, credentials: &Credentials) -> Result<(), AccountsError> {
        if credentials.failures > 0 || credentials.refused_until.is_some() {
            self.sql
                .accounts()
                .clear_failures(&credentials.account)
                .await?;
        }
        Ok(())
    }
}

#[async_trait]
impl Accounts for LocalAccounts {
    async fn create(
        &self,
        name: AccountName,
        display_name: Option<DisplayName>,
        password: Option<Password>,
    ) -> Result<AccountCreated, AccountsError> {
        let identity = AccountIdentity {
            id: self.new_id()?,
            name,
            display_name,
        };
        let (password, recovery_codes) = match password {
            Some(password) => {
                let (password, codes) = self.new_password(&password).await?;
                (Some(password), Some(codes))
            }
            None => (None, None),
        };
        self.sql
            .accounts()
            .create(NewAccount {
                identity: identity.clone(),
                password,
                stamp: self.stamp()?,
                created_at: self.platform.now(),
            })
            .await?;
        Ok(AccountCreated {
            identity,
            recovery_codes,
        })
    }

    async fn list(&self) -> Result<Vec<AccountSummary>, AccountsError> {
        self.sql.accounts().list().await
    }

    async fn find(&self, name: &AccountName) -> Result<Option<AccountId>, AccountsError> {
        self.sql.accounts().find(name).await
    }

    async fn delete(&self, name: &AccountName) -> Result<AccountId, AccountsError> {
        self.sql.accounts().delete(name, self.stamp()?).await
    }

    async fn purge(&self, name: &AccountName) -> Result<AccountId, AccountsError> {
        self.sql.accounts().purge(name).await
    }

    async fn issue_link(&self, name: &AccountName) -> Result<IssuedLink, AccountsError> {
        let token = LinkToken::from_random(self.random::<LINK_TOKEN_BYTES>()?);
        let expires_at = self
            .platform
            .now()
            .saturating_add(self.policy.link_lifetime)
            .unwrap_or(Timestamp::MAX);
        self.sql
            .accounts()
            .add_link(name, digest(token.bytes()), expires_at)
            .await?;
        Ok(IssuedLink { token, expires_at })
    }

    async fn sign_in(
        &self,
        name: &AccountName,
        password: &Password,
    ) -> Result<AccountId, AccountsError> {
        let Some(credentials) = self.sql.accounts().credentials(name).await? else {
            self.hasher.hash(password).await?;
            return Err(AccountsError::WrongPassword);
        };
        refused(&credentials, self.platform.now())?;
        if credentials.deleted {
            return Err(AccountsError::Deleted);
        }
        let verified = if let Some(stored) = &credentials.password {
            self.hasher.verify(password, stored).await?
        } else {
            self.hasher.hash(password).await?;
            false
        };
        if !verified {
            self.failed(&credentials.account).await?;
            return Err(AccountsError::WrongPassword);
        }
        self.succeeded(&credentials).await?;
        Ok(credentials.account)
    }

    async fn set_password(
        &self,
        name: &AccountName,
        token: &PasswordToken,
        password: Password,
    ) -> Result<RecoveryCodes, AccountsError> {
        let Some(credentials) = self.sql.accounts().credentials(name).await? else {
            return Err(AccountsError::InvalidToken);
        };
        let now = self.platform.now();
        refused(&credentials, now)?;
        if credentials.deleted {
            return Err(AccountsError::Deleted);
        }
        let secret = match token {
            PasswordToken::Link(link) => Secret::Link(digest(link.bytes())),
            PasswordToken::Recovery(code) => Secret::Recovery(digest(code.bytes())),
        };
        let (new, codes) = self.new_password(&password).await?;
        let replaced = self
            .sql
            .accounts()
            .replace_password(&credentials.account, secret, now, new, self.stamp()?)
            .await?;
        if !replaced {
            self.failed(&credentials.account).await?;
            return Err(AccountsError::InvalidToken);
        }
        self.succeeded(&credentials).await?;
        Ok(codes)
    }

    async fn profile(&self, account: &AccountId) -> Result<AccountProfile, AccountsError> {
        self.sql.accounts().profile(account).await
    }

    async fn set_display_name(
        &self,
        account: &AccountId,
        display_name: Option<DisplayName>,
    ) -> Result<(), AccountsError> {
        self.sql
            .accounts()
            .set_display_name(account, display_name)
            .await
    }

    async fn set_avatar(&self, account: &AccountId, avatar: Avatar) -> Result<(), AccountsError> {
        self.sql.accounts().set_avatar(account, avatar).await
    }

    async fn clear_avatar(&self, account: &AccountId) -> Result<(), AccountsError> {
        self.sql.accounts().clear_avatar(account).await
    }
}
