use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_contract::change::{Change, ChangeLog, ChangeLogError};
use metis_gateway_contract::id::{AccountId, MessageId};
use metis_gateway_contract::mail::Folder;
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

    async fn folder_before_trash(
        &self,
        account: &AccountId,
        id: &MessageId,
    ) -> Result<Option<Folder>, ChangeLogError> {
        self.sql.changes().folder_before_trash(account, id).await
    }

    async fn purge(&self, account: &AccountId) -> Result<(), ChangeLogError> {
        self.sql.changes().purge(account).await
    }
}

#[cfg(test)]
mod tests;
