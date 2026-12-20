mod accounts;
mod calendar;
mod changes;
mod contacts;
mod drive;
mod mail;
pub mod migrations;
mod oauth;
pub(crate) mod search;
mod subscriptions;

use crate::statements::{SchemaStatements, Statements};

pub const STATEMENTS: Statements = Statements {
    schema: SchemaStatements {
        create: "CREATE TABLE IF NOT EXISTS schema_migration (
            id TEXT PRIMARY KEY,
            applied_at INTEGER NOT NULL
        ) STRICT",
        applied: "SELECT id FROM schema_migration",
        record: "INSERT INTO schema_migration (id, applied_at) VALUES (?1, ?2)",
    },
    migrations: migrations::MIGRATIONS,
    accounts: accounts::STATEMENTS,
    oauth: oauth::STATEMENTS,
    subscriptions: subscriptions::STATEMENTS,
    changes: changes::STATEMENTS,
    mail: mail::STATEMENTS,
    drive: drive::STATEMENTS,
    calendar: calendar::STATEMENTS,
    contacts: contacts::STATEMENTS,
    search: search::render,
};
