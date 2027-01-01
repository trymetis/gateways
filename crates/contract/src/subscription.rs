use async_trait::async_trait;
use jiff::Timestamp;

use crate::backend::BackendError;
use crate::id::{AccountId, ClientId, EntryId, SubscriptionId};
use crate::mail::Folder;
use crate::meta::Resource;
use crate::page::{Cursor, Limit, Page};
use crate::slug::Slug;
use crate::web::{HttpsOrPrivateHttp, WebUrl};

pub const SUBSCRIPTION_DAYS: i64 = 7;

pub type SubscriptionUrl = WebUrl<HttpsOrPrivateHttp>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SubscriptionTarget {
    Mail(Folder),
    Drive(Option<EntryId>),
    Calendar(Option<Slug>),
    Contacts,
}

impl SubscriptionTarget {
    #[must_use]
    pub const fn resource(&self) -> Resource {
        match self {
            Self::Mail(_) => Resource::Mail,
            Self::Drive(_) => Resource::Drive,
            Self::Calendar(_) => Resource::Calendar,
            Self::Contacts => Resource::Contacts,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    pub id: SubscriptionId,
    pub client: ClientId,
    pub account: AccountId,
    pub target: SubscriptionTarget,
    pub url: SubscriptionUrl,
    pub expires_at: Timestamp,
    pub failing_since: Option<Timestamp>,
}

#[derive(Debug, thiserror::Error)]
pub enum SubscriptionError {
    #[error("no subscription has that id")]
    NotFound,
    #[error(transparent)]
    Backend(#[from] BackendError),
}

#[async_trait]
pub trait SubscriptionStore: Send + Sync {
    async fn create(&self, subscription: Subscription) -> Result<(), SubscriptionError>;
    async fn get(
        &self,
        client: &ClientId,
        id: &SubscriptionId,
    ) -> Result<Subscription, SubscriptionError>;
    async fn list(
        &self,
        client: &ClientId,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Subscription>, SubscriptionError>;
    async fn renew(
        &self,
        client: &ClientId,
        id: &SubscriptionId,
        expires_at: Timestamp,
    ) -> Result<(), SubscriptionError>;
    async fn delete(&self, client: &ClientId, id: &SubscriptionId)
    -> Result<(), SubscriptionError>;
    async fn watchers(
        &self,
        account: &AccountId,
        targets: &[SubscriptionTarget],
        at: Timestamp,
    ) -> Result<Vec<Subscription>, SubscriptionError>;
    async fn mark_failing(
        &self,
        id: &SubscriptionId,
        at: Timestamp,
    ) -> Result<(), SubscriptionError>;
    async fn clear_failing(
        &self,
        id: &SubscriptionId,
        since: Timestamp,
    ) -> Result<(), SubscriptionError>;
    async fn end_for_grant(
        &self,
        client: &ClientId,
        account: &AccountId,
    ) -> Result<(), SubscriptionError>;
    async fn end_for_client(&self, client: &ClientId) -> Result<(), SubscriptionError>;
    async fn end_for_account(&self, account: &AccountId) -> Result<(), SubscriptionError>;
}
