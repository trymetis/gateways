use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0007_contacts",
    Component::Contacts,
    &[
        "CREATE TABLE contacts (
            seq INTEGER PRIMARY KEY,
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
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
            PRIMARY KEY (account, contact, address),
            FOREIGN KEY (account, contact) REFERENCES contacts (account, id) ON DELETE CASCADE
        ) STRICT",
        "CREATE INDEX contact_emails_address ON contact_emails (account, address)",
        "CREATE TABLE contact_groups (
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
            id TEXT NOT NULL,
            name TEXT NOT NULL,
            PRIMARY KEY (account, id),
            UNIQUE (account, name)
        ) STRICT",
        "CREATE TABLE contact_group_members (
            account TEXT NOT NULL,
            contact TEXT NOT NULL,
            group_id TEXT NOT NULL,
            PRIMARY KEY (account, contact, group_id),
            FOREIGN KEY (account, contact) REFERENCES contacts (account, id) ON DELETE CASCADE,
            FOREIGN KEY (account, group_id) REFERENCES contact_groups (account, id) ON DELETE CASCADE
        ) STRICT",
        "CREATE INDEX contact_group_members_group ON contact_group_members (account, group_id)",
    ],
);
