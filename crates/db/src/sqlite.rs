mod accounts;
mod calendar;
mod changes;
mod contacts;
mod drive;
mod mail;
mod oauth;
mod search;
mod subscriptions;

use crate::statements::{Migrations, SchemaStatements, SearchStatements, Statements, VERSIONS};

pub const STATEMENTS: Statements = Statements {
    schema: SchemaStatements {
        create: "CREATE TABLE IF NOT EXISTS schema_migrations (
            component TEXT NOT NULL,
            version INTEGER NOT NULL,
            applied_at INTEGER NOT NULL,
            PRIMARY KEY (component, version)
        ) STRICT",
        versions: "SELECT component, version FROM schema_migrations",
        record: "INSERT INTO schema_migrations (component, version, applied_at)
            VALUES (?1, ?2, ?3)",
    },
    migrations: Migrations {
        accounts: accounts::MIGRATIONS,
        oauth: oauth::MIGRATIONS,
        subscriptions: subscriptions::MIGRATIONS,
        changes: changes::MIGRATIONS,
        mail: mail::MIGRATIONS,
        drive: drive::MIGRATIONS,
        calendar: calendar::MIGRATIONS,
        contacts: contacts::MIGRATIONS,
    },
    accounts: accounts::STATEMENTS,
    oauth: oauth::STATEMENTS,
    subscriptions: subscriptions::STATEMENTS,
    changes: changes::STATEMENTS,
    mail: mail::STATEMENTS,
    drive: drive::STATEMENTS,
    calendar: calendar::STATEMENTS,
    contacts: contacts::STATEMENTS,
    search: SearchStatements {
        mail: search::mail,
        drive: search::drive,
        calendar: search::calendar,
        contacts: search::contacts,
    },
};

const _: () = assert!(STATEMENTS.migrations.accounts.len() == VERSIONS.accounts);
const _: () = assert!(STATEMENTS.migrations.oauth.len() == VERSIONS.oauth);
const _: () = assert!(STATEMENTS.migrations.subscriptions.len() == VERSIONS.subscriptions);
const _: () = assert!(STATEMENTS.migrations.changes.len() == VERSIONS.changes);
const _: () = assert!(STATEMENTS.migrations.mail.len() == VERSIONS.mail);
const _: () = assert!(STATEMENTS.migrations.drive.len() == VERSIONS.drive);
const _: () = assert!(STATEMENTS.migrations.calendar.len() == VERSIONS.calendar);
const _: () = assert!(STATEMENTS.migrations.contacts.len() == VERSIONS.contacts);
