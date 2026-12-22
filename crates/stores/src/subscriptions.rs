use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_contract::id::{AccountId, ClientId, SubscriptionId};
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::subscription::{
    Subscription, SubscriptionError, SubscriptionStore, SubscriptionTarget,
};
use metis_gateway_db::Sql;

#[derive(Debug, Clone)]
pub struct StoredSubscriptions {
    sql: Sql,
}

impl StoredSubscriptions {
    #[must_use]
    pub const fn new(sql: Sql) -> Self {
        Self { sql }
    }
}

#[async_trait]
impl SubscriptionStore for StoredSubscriptions {
    async fn create(&self, subscription: Subscription) -> Result<(), SubscriptionError> {
        self.sql.subscriptions().create(subscription).await
    }

    async fn get(
        &self,
        client: &ClientId,
        id: &SubscriptionId,
    ) -> Result<Subscription, SubscriptionError> {
        self.sql.subscriptions().get(client, id).await
    }

    async fn list(
        &self,
        client: &ClientId,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Subscription>, SubscriptionError> {
        self.sql.subscriptions().list(client, cursor, limit).await
    }

    async fn renew(
        &self,
        client: &ClientId,
        id: &SubscriptionId,
        expires_at: Timestamp,
    ) -> Result<(), SubscriptionError> {
        self.sql.subscriptions().renew(client, id, expires_at).await
    }

    async fn delete(
        &self,
        client: &ClientId,
        id: &SubscriptionId,
    ) -> Result<(), SubscriptionError> {
        self.sql.subscriptions().delete(client, id).await
    }

    async fn watchers(
        &self,
        account: &AccountId,
        targets: &[SubscriptionTarget],
        at: Timestamp,
    ) -> Result<Vec<Subscription>, SubscriptionError> {
        self.sql
            .subscriptions()
            .watchers(account, targets, at)
            .await
    }

    async fn mark_failing(
        &self,
        id: &SubscriptionId,
        at: Timestamp,
    ) -> Result<(), SubscriptionError> {
        self.sql.subscriptions().mark_failing(id, at).await
    }

    async fn clear_failing(
        &self,
        id: &SubscriptionId,
        since: Timestamp,
    ) -> Result<(), SubscriptionError> {
        self.sql.subscriptions().clear_failing(id, since).await
    }

    async fn end_for_grant(
        &self,
        client: &ClientId,
        account: &AccountId,
    ) -> Result<(), SubscriptionError> {
        self.sql
            .subscriptions()
            .end_for_grant(client, account)
            .await
    }

    async fn end_for_client(&self, client: &ClientId) -> Result<(), SubscriptionError> {
        self.sql.subscriptions().end_for_client(client).await
    }

    async fn end_for_account(&self, account: &AccountId) -> Result<(), SubscriptionError> {
        self.sql.subscriptions().end_for_account(account).await
    }
}

#[cfg(test)]
mod tests;
