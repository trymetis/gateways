use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0011_contacts_search",
    Component::Contacts,
    &["CREATE INDEX contact_search ON contacts USING fts (
            search_name, search_email, search_phone, search_organization
        )"],
);
