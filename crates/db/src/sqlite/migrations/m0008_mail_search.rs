use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0008_mail_search",
    Component::Mail,
    &[
        "CREATE VIRTUAL TABLE message_search USING fts5(
            search_from, search_to, search_cc, subject, search_body, search_filenames,
            delivered_to,
            content = 'messages', content_rowid = 'seq'
        )",
        "CREATE TRIGGER messages_search_insert AFTER INSERT ON messages BEGIN
            INSERT INTO message_search
                (rowid, search_from, search_to, search_cc, subject, search_body, search_filenames,
                    delivered_to)
                VALUES (new.seq, new.search_from, new.search_to, new.search_cc, new.subject,
                    new.search_body, new.search_filenames, new.delivered_to);
        END",
        "CREATE TRIGGER messages_search_delete AFTER DELETE ON messages BEGIN
            INSERT INTO message_search
                (message_search, rowid, search_from, search_to, search_cc, subject, search_body,
                    search_filenames, delivered_to)
                VALUES ('delete', old.seq, old.search_from, old.search_to, old.search_cc,
                    old.subject, old.search_body, old.search_filenames, old.delivered_to);
        END",
        "CREATE TRIGGER messages_search_update AFTER UPDATE OF
            search_from, search_to, search_cc, subject, search_body, search_filenames,
            delivered_to ON messages
        BEGIN
            INSERT INTO message_search
                (message_search, rowid, search_from, search_to, search_cc, subject, search_body,
                    search_filenames, delivered_to)
                VALUES ('delete', old.seq, old.search_from, old.search_to, old.search_cc,
                    old.subject, old.search_body, old.search_filenames, old.delivered_to);
            INSERT INTO message_search
                (rowid, search_from, search_to, search_cc, subject, search_body, search_filenames,
                    delivered_to)
                VALUES (new.seq, new.search_from, new.search_to, new.search_cc, new.subject,
                    new.search_body, new.search_filenames, new.delivered_to);
        END",
    ],
);
