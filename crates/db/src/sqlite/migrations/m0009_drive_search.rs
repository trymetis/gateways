use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0009_drive_search",
    Component::Drive,
    &[
        "CREATE VIRTUAL TABLE drive_search USING fts5(
            name, media_type, content = 'drive_entries', content_rowid = 'seq'
        )",
        "CREATE TRIGGER drive_entries_search_insert AFTER INSERT ON drive_entries BEGIN
            INSERT INTO drive_search (rowid, name, media_type)
                VALUES (new.seq, new.name, new.media_type);
        END",
        "CREATE TRIGGER drive_entries_search_delete AFTER DELETE ON drive_entries BEGIN
            INSERT INTO drive_search (drive_search, rowid, name, media_type)
                VALUES ('delete', old.seq, old.name, old.media_type);
        END",
        "CREATE TRIGGER drive_entries_search_update AFTER UPDATE OF name, media_type
            ON drive_entries
        BEGIN
            INSERT INTO drive_search (drive_search, rowid, name, media_type)
                VALUES ('delete', old.seq, old.name, old.media_type);
            INSERT INTO drive_search (rowid, name, media_type)
                VALUES (new.seq, new.name, new.media_type);
        END",
    ],
);
