use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0011_contacts_search",
    Component::Contacts,
    &[
        "ALTER TABLE contacts
            ADD COLUMN search_name_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_name, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN search_email_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_email, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN search_phone_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_phone, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN search_organization_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_organization, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED",
        "CREATE INDEX contacts_search_name_search ON contacts USING gin (search_name_vector)",
        "CREATE INDEX contacts_search_email_search ON contacts USING gin (search_email_vector)",
        "CREATE INDEX contacts_search_phone_search ON contacts USING gin (search_phone_vector)",
        "CREATE INDEX contacts_search_organization_search ON contacts USING gin (search_organization_vector)",
    ],
);
