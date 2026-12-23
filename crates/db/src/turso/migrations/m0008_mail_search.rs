use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0008_mail_search",
    Component::Mail,
    &["CREATE INDEX message_search ON messages USING fts (
            search_from, search_to, search_cc, subject, search_body, search_filenames,
            delivered_to
        )"],
);
