use crate::statements::{ContactStatements, Migration};

pub const CONTACT_COLUMNS: &str = "seq, id, version, display_name, card, updated_at";

pub const MIGRATIONS: &[Migration] = &[&[
    "CREATE TABLE contacts (
        seq INTEGER PRIMARY KEY,
        account TEXT NOT NULL,
        id TEXT NOT NULL,
        version INTEGER NOT NULL,
        display_name TEXT NOT NULL,
        card TEXT NOT NULL,
        updated_at INTEGER NOT NULL,
        search_name TEXT NOT NULL,
        search_email TEXT NOT NULL,
        search_phone TEXT NOT NULL,
        search_organization TEXT NOT NULL,
        UNIQUE (account, id)
    ) STRICT",
    "CREATE INDEX contacts_name ON contacts (account, display_name, seq)",
    "CREATE TABLE contact_emails (
        account TEXT NOT NULL,
        contact TEXT NOT NULL,
        address TEXT NOT NULL,
        PRIMARY KEY (account, contact, address)
    ) STRICT",
    "CREATE INDEX contact_emails_address ON contact_emails (account, address)",
    "CREATE TABLE contact_groups (
        account TEXT NOT NULL,
        id TEXT NOT NULL,
        name TEXT NOT NULL,
        PRIMARY KEY (account, id)
    ) STRICT",
    "CREATE TABLE contact_group_members (
        account TEXT NOT NULL,
        contact TEXT NOT NULL,
        group_id TEXT NOT NULL,
        PRIMARY KEY (account, contact, group_id)
    ) STRICT",
    "CREATE INDEX contact_group_members_group ON contact_group_members (account, group_id)",
    "CREATE VIRTUAL TABLE contact_search USING fts5(
        search_name, search_email, search_phone, search_organization,
        content = 'contacts', content_rowid = 'seq'
    )",
    "CREATE TRIGGER contacts_search_insert AFTER INSERT ON contacts BEGIN
        INSERT INTO contact_search
            (rowid, search_name, search_email, search_phone, search_organization)
            VALUES (new.seq, new.search_name, new.search_email, new.search_phone,
                new.search_organization);
    END",
    "CREATE TRIGGER contacts_search_delete AFTER DELETE ON contacts BEGIN
        INSERT INTO contact_search
            (contact_search, rowid, search_name, search_email, search_phone, search_organization)
            VALUES ('delete', old.seq, old.search_name, old.search_email, old.search_phone,
                old.search_organization);
    END",
    "CREATE TRIGGER contacts_search_update AFTER UPDATE OF
        search_name, search_email, search_phone, search_organization ON contacts
    BEGIN
        INSERT INTO contact_search
            (contact_search, rowid, search_name, search_email, search_phone, search_organization)
            VALUES ('delete', old.seq, old.search_name, old.search_email, old.search_phone,
                old.search_organization);
        INSERT INTO contact_search
            (rowid, search_name, search_email, search_phone, search_organization)
            VALUES (new.seq, new.search_name, new.search_email, new.search_phone,
                new.search_organization);
    END",
]];

pub const STATEMENTS: ContactStatements = ContactStatements {
    list: "SELECT seq, id, version, display_name, card, updated_at FROM contacts
        WHERE account = ?1 AND (display_name > ?2 OR (display_name = ?2 AND seq > ?3))
        ORDER BY display_name, seq LIMIT ?4",
    get: "SELECT seq, id, version, display_name, card, updated_at FROM contacts
        WHERE account = ?1 AND id = ?2",
    group_exists: "SELECT count(*) FROM contact_groups
        WHERE account = ?1 AND id IN (SELECT value FROM json_each(?2))",
    insert: "INSERT INTO contacts (account, id, version, display_name, card, updated_at,
            search_name, search_email, search_phone, search_organization)
        VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    insert_email: "INSERT OR IGNORE INTO contact_emails (account, contact, address)
        SELECT ?1, ?2, ?3
        WHERE (SELECT version FROM contacts WHERE account = ?1 AND id = ?2) = ?4",
    insert_member: "INSERT OR IGNORE INTO contact_group_members (account, contact, group_id)
        SELECT ?1, ?2, ?3
        WHERE (SELECT version FROM contacts WHERE account = ?1 AND id = ?2) = ?4",
    replace: "UPDATE contacts SET version = version + 1, display_name = ?3, card = ?4,
            updated_at = ?5, search_name = ?6, search_email = ?7, search_phone = ?8,
            search_organization = ?9
        WHERE account = ?1 AND id = ?2 AND version = ?10",
    delete_emails: "DELETE FROM contact_emails
        WHERE account = ?1 AND contact = ?2
            AND coalesce((SELECT version FROM contacts WHERE account = ?1 AND id = ?2), 0) = ?3",
    delete_members: "DELETE FROM contact_group_members
        WHERE account = ?1 AND contact = ?2
            AND coalesce((SELECT version FROM contacts WHERE account = ?1 AND id = ?2), 0) = ?3",
    delete: "DELETE FROM contacts WHERE account = ?1 AND id = ?2 AND version = ?3",
    lookup: "SELECT seq, id, version, display_name, card, updated_at FROM contacts
        WHERE account = ?1 AND id IN (
            SELECT contact FROM contact_emails
            WHERE account = ?1 AND address IN (SELECT value FROM json_each(?2))
        )
        ORDER BY display_name, seq",
    groups: "SELECT id, name FROM contact_groups WHERE account = ?1 ORDER BY name, id",
    purge_emails: "DELETE FROM contact_emails WHERE account = ?1",
    purge_members: "DELETE FROM contact_group_members WHERE account = ?1",
    purge_groups: "DELETE FROM contact_groups WHERE account = ?1",
    purge: "DELETE FROM contacts WHERE account = ?1",
};
