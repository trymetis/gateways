use std::collections::HashSet;

use jiff::Timestamp;
use strum::IntoStaticStr;

use crate::database::{DatabaseError, Statement, Value};
use crate::sql::Sql;
use crate::statements::Migration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Component {
    Accounts,
    #[strum(serialize = "oauth")]
    OAuth,
    Subscriptions,
    Changes,
    Mail,
    Drive,
    Calendar,
    Contacts,
}

#[derive(Debug, thiserror::Error)]
pub enum MigrateError {
    #[error("the database holds migrations this release does not ship: {}", .0.join(", "))]
    Newer(Vec<String>),
    #[error(transparent)]
    Database(#[from] DatabaseError),
}

const NUMBER_DIGITS: usize = 4;

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a remainder of division by ten fits a byte"
)]
pub const fn check(migrations: &[Migration]) {
    let mut index = 0;
    while index < migrations.len() {
        let id = migrations[index].id.as_bytes();
        assert!(
            id.len() > NUMBER_DIGITS + 1 && id[NUMBER_DIGITS] == b'_',
            "a migration id is four digits, an underscore and a name"
        );
        let mut place = 0;
        let mut rest = index;
        while place < NUMBER_DIGITS {
            assert!(
                id[NUMBER_DIGITS - 1 - place] == b'0' + (rest % 10) as u8,
                "a migration id starts with its position in the list as four digits"
            );
            rest /= 10;
            place += 1;
        }
        assert!(rest == 0, "a list holds at most ten thousand migrations");
        let mut at = NUMBER_DIGITS + 1;
        while at < id.len() {
            let byte = id[at];
            assert!(
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_',
                "a migration name is lowercase letters, digits and underscores"
            );
            at += 1;
        }
        index += 1;
    }
}

fn pending<'a>(
    migrations: &'a [Migration],
    components: &[Component],
    applied: &HashSet<String>,
) -> Vec<&'a Migration> {
    migrations
        .iter()
        .filter(|migration| components.contains(&migration.component))
        .filter(|migration| !applied.contains(migration.id))
        .collect()
}

impl Sql {
    async fn applied(&self) -> Result<HashSet<String>, DatabaseError> {
        let schema = &self.statements().schema;
        self.execute(schema.create, Vec::new()).await?;
        self.query(schema.applied, Vec::new())
            .await?
            .iter()
            .map(|row| row.text(0))
            .collect()
    }

    pub async fn migrate(
        &self,
        components: &[Component],
        now: Timestamp,
    ) -> Result<(), MigrateError> {
        let migrations = self.statements().migrations;
        let mut applied = self.applied().await?;
        let mut unknown: Vec<String> = applied
            .iter()
            .filter(|id| {
                !migrations
                    .iter()
                    .any(|migration| migration.id == id.as_str())
            })
            .cloned()
            .collect();
        if !unknown.is_empty() {
            unknown.sort();
            return Err(MigrateError::Newer(unknown));
        }
        let pending = pending(migrations, components, &applied);
        if pending.is_empty() {
            tracing::debug!("the database schema is current");
        }
        for migration in pending {
            let mut statements: Vec<Statement> = migration
                .statements
                .iter()
                .map(|sql| Statement::new(sql, Vec::new()))
                .collect();
            statements.push(Statement::new(
                self.statements().schema.record,
                vec![Value::from(migration.id), Value::from(now)],
            ));
            match self.batch(statements).await {
                Ok(_) => tracing::info!(migration = migration.id, "a migration was applied"),
                Err(error) => {
                    applied = self.applied().await?;
                    if !applied.contains(migration.id) {
                        return Err(error.into());
                    }
                    tracing::debug!(
                        migration = migration.id,
                        "another instance applied a migration first"
                    );
                }
            }
        }
        Ok(())
    }

    pub async fn ready(
        &self,
        components: &[Component],
        now: Timestamp,
    ) -> Result<(), MigrateError> {
        if self.ready.get().is_some() {
            return Ok(());
        }
        self.migrate(components, now).await?;
        let _ = self.ready.set(());
        Ok(())
    }
}
