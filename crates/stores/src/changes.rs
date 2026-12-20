use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_contract::change::{Change, ChangeLog, ChangeLogError, MessageChange};
use metis_gateway_contract::id::{AccountId, MessageId};
use metis_gateway_contract::meta::Resource;
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_db::Sql;

#[derive(Debug, Clone)]
pub struct StoredChanges {
    sql: Sql,
}

impl StoredChanges {
    #[must_use]
    pub const fn new(sql: Sql) -> Self {
        Self { sql }
    }
}

#[async_trait]
impl ChangeLog for StoredChanges {
    async fn record(&self, account: &AccountId, change: Change) -> Result<(), ChangeLogError> {
        self.sql.changes().record(account, change).await
    }

    async fn since(
        &self,
        account: &AccountId,
        resource: Resource,
        since: Timestamp,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Change>, ChangeLogError> {
        self.sql
            .changes()
            .since(account, resource, since, cursor, limit)
            .await
    }

    async fn oldest(
        &self,
        account: &AccountId,
        resource: Resource,
    ) -> Result<Option<Timestamp>, ChangeLogError> {
        self.sql.changes().oldest(account, resource).await
    }

    async fn latest_message(
        &self,
        account: &AccountId,
        id: &MessageId,
    ) -> Result<Option<MessageChange>, ChangeLogError> {
        self.sql.changes().latest_message(account, id).await
    }

    async fn purge(&self, account: &AccountId) -> Result<(), ChangeLogError> {
        self.sql.changes().purge(account).await
    }
}
