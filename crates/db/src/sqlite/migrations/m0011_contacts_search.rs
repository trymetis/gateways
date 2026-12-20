use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0011_contacts_search",
    Component::Contacts,
    &[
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
    ],
);
