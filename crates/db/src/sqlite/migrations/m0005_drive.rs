use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0005_drive",
    Component::Drive,
    &[
        "CREATE TABLE drive_files (
            account TEXT NOT NULL REFERENCES accounts (id),
            id TEXT NOT NULL,
            blob_key TEXT NOT NULL,
            size INTEGER NOT NULL,
            refs INTEGER NOT NULL,
            PRIMARY KEY (account, id)
        ) STRICT",
        "CREATE UNIQUE INDEX drive_files_blob ON drive_files (blob_key)",
        "CREATE TABLE drive_entries (
            seq INTEGER PRIMARY KEY,
            account TEXT NOT NULL REFERENCES accounts (id),
            id TEXT NOT NULL,
            parent TEXT,
            name TEXT NOT NULL,
            kind TEXT NOT NULL,
            file TEXT,
            size INTEGER,
            media_type TEXT,
            created_at INTEGER NOT NULL,
            modified_at INTEGER NOT NULL,
            trashed_at INTEGER,
            trashed_from TEXT,
            trashed_path TEXT,
            UNIQUE (account, id),
            FOREIGN KEY (account, parent) REFERENCES drive_entries (account, id),
            FOREIGN KEY (account, file) REFERENCES drive_files (account, id)
        ) STRICT",
        "CREATE UNIQUE INDEX drive_entries_name
            ON drive_entries (account, coalesce(parent, ''), name) WHERE trashed_at IS NULL",
        "CREATE INDEX drive_entries_trash ON drive_entries (account, trashed_at, seq)
            WHERE parent IS NULL AND trashed_at IS NOT NULL",
        "CREATE INDEX drive_entries_parent ON drive_entries (account, parent)",
        "CREATE INDEX drive_entries_file ON drive_entries (account, file)",
        "CREATE TABLE drive_uploads (
            account TEXT NOT NULL REFERENCES accounts (id),
            id TEXT NOT NULL,
            parent TEXT,
            name TEXT NOT NULL,
            size INTEGER NOT NULL,
            media_type TEXT NOT NULL,
            blob_key TEXT NOT NULL,
            parts_id TEXT,
            part_size INTEGER NOT NULL,
            part_count INTEGER NOT NULL,
            created_at INTEGER NOT NULL,
            PRIMARY KEY (account, id),
            FOREIGN KEY (account, parent) REFERENCES drive_entries (account, id)
        ) STRICT",
        "CREATE INDEX drive_uploads_parent ON drive_uploads (account, parent)",
        "CREATE TABLE drive_upload_parts (
            account TEXT NOT NULL,
            upload TEXT NOT NULL,
            number INTEGER NOT NULL,
            etag TEXT NOT NULL,
            PRIMARY KEY (account, upload, number),
            FOREIGN KEY (account, upload) REFERENCES drive_uploads (account, id) ON DELETE CASCADE
        ) STRICT",
    ],
);
