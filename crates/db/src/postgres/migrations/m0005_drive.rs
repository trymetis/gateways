use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0005_drive",
    Component::Drive,
    &[
        "CREATE TABLE drive_entries (
            seq BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
            account TEXT NOT NULL,
            id TEXT NOT NULL,
            parent TEXT NOT NULL,
            name TEXT NOT NULL,
            kind TEXT NOT NULL,
            file TEXT,
            size BIGINT,
            media_type TEXT,
            created_at BIGINT NOT NULL,
            modified_at BIGINT NOT NULL,
            UNIQUE (account, id),
            UNIQUE (account, parent, name)
        )",
        "CREATE INDEX drive_entries_file ON drive_entries (account, file)",
        "CREATE TABLE drive_files (
            account TEXT NOT NULL,
            id TEXT NOT NULL,
            blob_key TEXT NOT NULL,
            size BIGINT NOT NULL,
            refs BIGINT NOT NULL,
            PRIMARY KEY (account, id)
        )",
        "CREATE TABLE drive_uploads (
            account TEXT NOT NULL,
            id TEXT NOT NULL,
            parent TEXT NOT NULL,
            name TEXT NOT NULL,
            size BIGINT NOT NULL,
            media_type TEXT NOT NULL,
            blob_key TEXT NOT NULL,
            parts_id TEXT,
            part_size BIGINT NOT NULL,
            part_count BIGINT NOT NULL,
            created_at BIGINT NOT NULL,
            PRIMARY KEY (account, id)
        )",
        "CREATE TABLE drive_upload_parts (
            account TEXT NOT NULL,
            upload TEXT NOT NULL,
            number BIGINT NOT NULL,
            etag TEXT NOT NULL,
            PRIMARY KEY (account, upload, number)
        )",
    ],
);
