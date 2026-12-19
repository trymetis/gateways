use std::collections::HashSet;

use jiff::Timestamp;

use crate::database::{DatabaseError, Statement, Value};
use crate::sql::Sql;
use crate::statements::Migration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Component {
    Accounts,
    OAuth,
    Subscriptions,
    Changes,
    Mail,
    Drive,
    Calendar,
    Contacts,
}

impl Component {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Accounts => "accounts",
            Self::OAuth => "oauth",
            Self::Subscriptions => "subscriptions",
            Self::Changes => "changes",
            Self::Mail => "mail",
            Self::Drive => "drive",
            Self::Calendar => "calendar",
            Self::Contacts => "contacts",
        }
    }
}

impl Sql {
    fn migrations(&self, component: Component) -> &'static [Migration] {
        let migrations = &self.statements().migrations;
        match component {
            Component::Accounts => migrations.accounts,
            Component::OAuth => migrations.oauth,
            Component::Subscriptions => migrations.subscriptions,
            Component::Changes => migrations.changes,
            Component::Mail => migrations.mail,
            Component::Drive => migrations.drive,
            Component::Calendar => migrations.calendar,
            Component::Contacts => migrations.contacts,
        }
    }

    async fn applied(&self) -> Result<HashSet<(String, i64)>, DatabaseError> {
        let schema = &self.statements().schema;
        self.execute(schema.create, Vec::new()).await?;
        self.query(schema.versions, Vec::new())
            .await?
            .iter()
            .map(|row| Ok((row.text(0)?, row.integer(1)?)))
            .collect()
    }

    pub async fn migrate(
        &self,
        components: &[Component],
        now: Timestamp,
    ) -> Result<(), DatabaseError> {
        let mut applied = self.applied().await?;
        for component in components {
            for (index, migration) in self.migrations(*component).iter().enumerate() {
                let version = i64::try_from(index + 1)
                    .map_err(|_| DatabaseError::Stored("a migration number"))?;
                let key = (component.name().to_owned(), version);
                if applied.contains(&key) {
                    continue;
                }
                let mut statements: Vec<Statement> = migration
                    .iter()
                    .map(|sql| Statement::new(sql, Vec::new()))
                    .collect();
                statements.push(Statement::new(
                    self.statements().schema.record,
                    vec![
                        Value::from(component.name()),
                        Value::from(version),
                        Value::from(now),
                    ],
                ));
                if let Err(error) = self.batch(statements).await {
                    applied = self.applied().await?;
                    if !applied.contains(&key) {
                        return Err(error);
                    }
                }
                applied.insert(key);
            }
        }
        Ok(())
    }

    pub async fn ready(
        &self,
        components: &[Component],
        now: Timestamp,
    ) -> Result<(), DatabaseError> {
        if self.ready.get().is_some() {
            return Ok(());
        }
        self.migrate(components, now).await?;
        let _ = self.ready.set(());
        Ok(())
    }
}
