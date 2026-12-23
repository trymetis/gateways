use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0008_mail_search",
    Component::Mail,
    &[
        "ALTER TABLE messages
            ADD COLUMN search_from_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_from, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN search_to_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_to, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN search_cc_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_cc, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN subject_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(subject, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN search_body_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_body, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN search_filenames_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_filenames, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN delivered_to_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(delivered_to, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED",
        "CREATE INDEX messages_search_from_search ON messages USING gin (search_from_vector)",
        "CREATE INDEX messages_search_to_search ON messages USING gin (search_to_vector)",
        "CREATE INDEX messages_search_cc_search ON messages USING gin (search_cc_vector)",
        "CREATE INDEX messages_subject_search ON messages USING gin (subject_vector)",
        "CREATE INDEX messages_search_body_search ON messages USING gin (search_body_vector)",
        "CREATE INDEX messages_search_filenames_search ON messages USING gin (search_filenames_vector)",
        "CREATE INDEX messages_delivered_to_search ON messages USING gin (delivered_to_vector)",
    ],
);
