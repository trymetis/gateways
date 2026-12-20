use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0009_drive_search",
    Component::Drive,
    &[
        "ALTER TABLE drive_entries
            ADD COLUMN name_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(name, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN media_type_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(media_type, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED",
        "CREATE INDEX drive_entries_name_search ON drive_entries USING gin (name_vector)",
        "CREATE INDEX drive_entries_media_type_search ON drive_entries USING gin (media_type_vector)",
    ],
);
