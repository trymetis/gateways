mod accounts;
mod calendar;
mod changes;
mod contacts;
mod cursor;
mod database;
mod drive;
mod encode;
mod mail;
mod migrate;
mod oauth;
mod sql;
#[cfg(feature = "dialect-sqlite")]
pub mod sqlite;
mod statements;
mod subscriptions;

macro_rules! dialect_enabled {
    ($feature:literal) => {
        cfg!(feature = $feature) as u8
    };
}

#[expect(
    clippy::as_conversions,
    reason = "a bool converts to 0 or 1 without loss"
)]
const DIALECTS: u8 = dialect_enabled!("dialect-sqlite");
const _: () = assert!(DIALECTS < 2, "db builds with at most one dialect");

#[cfg(feature = "dialect-sqlite")]
pub use sqlite as dialect;

pub use accounts::{Credentials, NewAccount, NewPassword, PasswordHash, Secret, SqlAccounts};
pub use calendar::SqlCalendar;
pub use changes::SqlChangeLog;
pub use contacts::SqlContacts;
pub use database::{Database, DatabaseError, Row, Statement, Value};
pub use drive::{DeletedEntry, FileRef, SqlDrive, StoredUpload};
pub use mail::{DeletedMessage, NewMail, SqlMail};
pub use migrate::Component;
pub use oauth::SqlOAuth;
pub use sql::Sql;
pub use statements::{
    AccountStatements, After, CalendarSearch, CalendarStatements, ChangeStatements, ContactSearch,
    ContactStatements, DriveSearch, DriveStatements, MailSearch, MailStatements, Migration,
    Migrations, OAuthStatements, Range, SchemaStatements, SearchStatements, Statements,
    SubscriptionStatements, VERSIONS, Versions,
};
pub use subscriptions::SqlSubscriptions;
