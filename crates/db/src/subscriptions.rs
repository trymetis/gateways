use jiff::Timestamp;
use metis_gateway_contract::id::{AccountId, ClientId, EntryId, SubscriptionId};
use metis_gateway_contract::meta::Resource;
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::subscription::{
    Subscription, SubscriptionError, SubscriptionTarget, SubscriptionUrl,
};

use crate::cursor::{self, Start};
use crate::database::{DatabaseError, Row, Value};
use crate::encode::{folder_name, folder_of, resource_of};
use crate::sql::{Sql, first, json_list};

#[derive(Debug, Clone, Copy)]
pub struct SqlSubscriptions<'a> {
    pub(crate) sql: &'a Sql,
}

fn target_key(target: &SubscriptionTarget) -> (&'static str, String) {
    match target {
        SubscriptionTarget::Mail(folder) => ("mail", folder_name(*folder).to_owned()),
        SubscriptionTarget::Drive(parent) => (
            "drive",
            parent
                .as_ref()
                .map_or_else(String::new, |id| id.as_str().to_owned()),
        ),
        SubscriptionTarget::Calendar => ("calendar", String::new()),
        SubscriptionTarget::Contacts => ("contacts", String::new()),
    }
}

fn target(resource: &str, location: String) -> Result<SubscriptionTarget, DatabaseError> {
    Ok(match resource_of(resource)? {
        Resource::Mail => SubscriptionTarget::Mail(folder_of(&location)?),
        Resource::Drive => SubscriptionTarget::Drive(if location.is_empty() {
            None
        } else {
            Some(EntryId::try_from(location).map_err(|_| DatabaseError::Stored("an entry id"))?)
        }),
        Resource::Calendar => SubscriptionTarget::Calendar,
        Resource::Contacts => SubscriptionTarget::Contacts,
    })
}

fn subscription(row: &Row) -> Result<Subscription, DatabaseError> {
    Ok(Subscription {
        id: SubscriptionId::try_from(row.text(0)?)
            .map_err(|_| DatabaseError::Stored("a subscription id"))?,
        client: ClientId::try_from(row.text(1)?)
            .map_err(|_| DatabaseError::Stored("a client id"))?,
        account: AccountId::try_from(row.text(2)?)
            .map_err(|_| DatabaseError::Stored("an account id"))?,
        target: target(&row.text(3)?, row.text(4)?)?,
        url: row
            .text(5)?
            .parse::<SubscriptionUrl>()
            .map_err(|_| DatabaseError::Stored("a subscription address"))?,
        expires_at: row.timestamp(6)?,
        failing_since: row.optional_timestamp(7)?,
    })
}

impl SqlSubscriptions<'_> {
    pub async fn create(&self, subscription: Subscription) -> Result<(), SubscriptionError> {
        let (resource, location) = target_key(&subscription.target);
        self.sql
            .execute(
                self.sql.statements().subscriptions.create,
                vec![
                    Value::from(subscription.id.as_str()),
                    Value::from(subscription.client.as_str()),
                    Value::from(subscription.account.as_str()),
                    Value::from(resource),
                    Value::from(location),
                    Value::from(subscription.url.as_str()),
                    Value::from(subscription.expires_at),
                    Value::from(subscription.failing_since),
                ],
            )
            .await?;
        Ok(())
    }

    pub async fn get(
        &self,
        client: &ClientId,
        id: &SubscriptionId,
    ) -> Result<Subscription, SubscriptionError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().subscriptions.get,
                vec![Value::from(client.as_str()), Value::from(id.as_str())],
            )
            .await?;
        let row = first(rows).ok_or(SubscriptionError::NotFound)?;
        Ok(subscription(&row)?)
    }

    pub async fn list(
        &self,
        client: &ClientId,
        after: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Subscription>, SubscriptionError> {
        let last = match cursor::start(after.as_ref(), 1) {
            Start::First => String::new(),
            Start::After(parts) => parts.into_iter().next().unwrap_or_default(),
            Start::Unreadable => return Ok(cursor::empty()),
        };
        let wanted = usize::from(limit.get());
        let rows = self
            .sql
            .query(
                self.sql.statements().subscriptions.list,
                vec![
                    Value::from(client.as_str()),
                    Value::from(last),
                    Value::from(i64::from(limit.get()) + 1),
                ],
            )
            .await?;
        Ok(cursor::page(&rows, wanted, subscription, |row| {
            Ok(vec![row.text(0)?])
        })?)
    }

    pub async fn renew(
        &self,
        client: &ClientId,
        id: &SubscriptionId,
        expires_at: Timestamp,
    ) -> Result<(), SubscriptionError> {
        let changed = self
            .sql
            .execute(
                self.sql.statements().subscriptions.renew,
                vec![
                    Value::from(client.as_str()),
                    Value::from(id.as_str()),
                    Value::from(expires_at),
                ],
            )
            .await?;
        if changed == 0 {
            return Err(SubscriptionError::NotFound);
        }
        Ok(())
    }

    pub async fn delete(
        &self,
        client: &ClientId,
        id: &SubscriptionId,
    ) -> Result<(), SubscriptionError> {
        let changed = self
            .sql
            .execute(
                self.sql.statements().subscriptions.delete,
                vec![Value::from(client.as_str()), Value::from(id.as_str())],
            )
            .await?;
        if changed == 0 {
            return Err(SubscriptionError::NotFound);
        }
        Ok(())
    }

    pub async fn watchers(
        &self,
        account: &AccountId,
        targets: &[SubscriptionTarget],
        at: Timestamp,
    ) -> Result<Vec<Subscription>, SubscriptionError> {
        let keys: Vec<String> = targets
            .iter()
            .map(|target| {
                let (resource, location) = target_key(target);
                format!("{resource}:{location}")
            })
            .collect();
        let rows = self
            .sql
            .query(
                self.sql.statements().subscriptions.watchers,
                vec![
                    Value::from(account.as_str()),
                    Value::from(at),
                    Value::from(json_list(&keys)),
                ],
            )
            .await?;
        Ok(rows.iter().map(subscription).collect::<Result<_, _>>()?)
    }

    pub async fn mark_failing(
        &self,
        id: &SubscriptionId,
        at: Timestamp,
    ) -> Result<(), SubscriptionError> {
        self.sql
            .execute(
                self.sql.statements().subscriptions.mark_failing,
                vec![Value::from(id.as_str()), Value::from(at)],
            )
            .await?;
        Ok(())
    }

    pub async fn clear_failing(
        &self,
        id: &SubscriptionId,
    ) -> Result<Option<Timestamp>, SubscriptionError> {
        let statements = &self.sql.statements().subscriptions;
        let since = first(
            self.sql
                .query(statements.failing_since, vec![Value::from(id.as_str())])
                .await?,
        )
        .map(|row| row.optional_timestamp(0))
        .transpose()?
        .flatten();
        if since.is_some() {
            self.sql
                .execute(statements.clear_failing, vec![Value::from(id.as_str())])
                .await?;
        }
        Ok(since)
    }

    pub async fn end_for_grant(
        &self,
        client: &ClientId,
        account: &AccountId,
    ) -> Result<(), SubscriptionError> {
        self.sql
            .execute(
                self.sql.statements().subscriptions.end_for_grant,
                vec![Value::from(client.as_str()), Value::from(account.as_str())],
            )
            .await?;
        Ok(())
    }

    pub async fn end_for_client(&self, client: &ClientId) -> Result<(), SubscriptionError> {
        self.sql
            .execute(
                self.sql.statements().subscriptions.end_for_client,
                vec![Value::from(client.as_str())],
            )
            .await?;
        Ok(())
    }

    pub async fn end_for_account(&self, account: &AccountId) -> Result<(), SubscriptionError> {
        self.sql
            .execute(
                self.sql.statements().subscriptions.end_for_account,
                vec![Value::from(account.as_str())],
            )
            .await?;
        Ok(())
    }
}
