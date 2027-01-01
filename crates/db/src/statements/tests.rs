use super::{Migration, Statements};
use crate::migrate::Component;
use crate::{postgres, sqlite, turso};

const LISTED: [(&str, Component); 14] = [
    ("0000_accounts", Component::Accounts),
    ("0001_oauth", Component::OAuth),
    ("0002_subscriptions", Component::Subscriptions),
    ("0003_changes", Component::Changes),
    ("0004_mail", Component::Mail),
    ("0005_drive", Component::Drive),
    ("0006_calendar", Component::Calendar),
    ("0007_contacts", Component::Contacts),
    ("0008_mail_search", Component::Mail),
    ("0009_drive_search", Component::Drive),
    ("0010_calendar_search", Component::Calendar),
    ("0011_contacts_search", Component::Contacts),
    ("0012_account_tokens", Component::OAuth),
    ("0013_mail_uploads", Component::Mail),
];

fn migration(dialect: &Statements, id: &str) -> Migration {
    *dialect
        .migrations
        .iter()
        .find(|migration| migration.id == id)
        .unwrap()
}

#[test]
fn every_dialect_lists_the_same_migrations_in_order_under_their_components() {
    for dialect in [sqlite::STATEMENTS, postgres::STATEMENTS, turso::STATEMENTS] {
        let listed: Vec<(&str, Component)> = dialect
            .migrations
            .iter()
            .map(|migration| (migration.id, migration.component))
            .collect();
        assert_eq!(listed, LISTED);
    }
}

#[test]
fn turso_keeps_the_tables_of_sqlite() {
    for id in [
        "0000_accounts",
        "0001_oauth",
        "0002_subscriptions",
        "0003_changes",
        "0004_mail",
        "0005_drive",
        "0006_calendar",
        "0007_contacts",
    ] {
        assert_eq!(
            migration(&turso::STATEMENTS, id).statements,
            migration(&sqlite::STATEMENTS, id).statements,
            "{id}"
        );
    }
}

#[test]
fn turso_indexes_a_search_its_own_way() {
    assert_eq!(
        migration(&turso::STATEMENTS, "0009_drive_search").statements,
        ["CREATE INDEX drive_search ON drive_entries USING fts (name, media_type)"]
    );
}

#[test]
fn a_search_trigger_stays_one_statement() {
    let statements = migration(&sqlite::STATEMENTS, "0009_drive_search").statements;

    assert_eq!(statements.len(), 4);
    assert_eq!(
        statements[1],
        "CREATE TRIGGER drive_entries_search_insert AFTER INSERT ON drive_entries BEGIN
    INSERT INTO drive_search (rowid, name, media_type)
        VALUES (new.seq, new.name, new.media_type);
END"
    );
}

#[test]
fn each_dialect_holds_its_own_text_of_a_statement() {
    assert_eq!(
        sqlite::STATEMENTS.drive.quota,
        "SELECT coalesce(sum(size), 0) FROM drive_files WHERE account = ?1"
    );
    assert_eq!(
        turso::STATEMENTS.drive.quota,
        "SELECT coalesce(sum(size), 0) FROM drive_files WHERE account = ?1"
    );
    assert_eq!(
        postgres::STATEMENTS.drive.quota,
        "SELECT coalesce(sum(size), 0)::bigint FROM drive_files WHERE account = $1"
    );
}
