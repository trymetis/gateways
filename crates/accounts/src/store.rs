use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_contract::account::{
    AccountIdentity, AccountName, AccountProfile, AccountSummary, AccountsError, Avatar,
    CredentialStamp, DisplayName, RECOVERY_CODE_COUNT,
};
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::oauth::TokenHash;

use crate::hasher::PasswordHash;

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

#[async_trait]
pub trait AccountStore: Send + Sync {
    async fn create(&self, account: NewAccount) -> Result<(), AccountsError>;
    async fn list(&self) -> Result<Vec<AccountSummary>, AccountsError>;
    async fn find(&self, name: &AccountName) -> Result<Option<AccountId>, AccountsError>;
    async fn credentials(&self, name: &AccountName) -> Result<Option<Credentials>, AccountsError>;
    async fn count_failure(&self, account: &AccountId) -> Result<u32, AccountsError>;
    async fn refuse_until(
        &self,
        account: &AccountId,
        until: Timestamp,
    ) -> Result<(), AccountsError>;
    async fn clear_failures(&self, account: &AccountId) -> Result<(), AccountsError>;
    async fn replace_password(
        &self,
        account: &AccountId,
        secret: Secret,
        now: Timestamp,
        password: NewPassword,
        stamp: CredentialStamp,
    ) -> Result<bool, AccountsError>;
    async fn add_link(
        &self,
        name: &AccountName,
        link: TokenHash,
        expires_at: Timestamp,
    ) -> Result<(), AccountsError>;
    async fn delete(
        &self,
        name: &AccountName,
        stamp: CredentialStamp,
    ) -> Result<AccountId, AccountsError>;
    async fn purge(&self, name: &AccountName) -> Result<AccountId, AccountsError>;
    async fn profile(&self, account: &AccountId) -> Result<AccountProfile, AccountsError>;
    async fn set_display_name(
        &self,
        account: &AccountId,
        display_name: Option<DisplayName>,
    ) -> Result<(), AccountsError>;
    async fn set_avatar(&self, account: &AccountId, avatar: Avatar) -> Result<(), AccountsError>;
    async fn clear_avatar(&self, account: &AccountId) -> Result<(), AccountsError>;
}
