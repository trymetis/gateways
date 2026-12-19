use crate::statements::{DriveStatements, Migration};

pub const ENTRY_COLUMNS: &str =
    "seq, id, parent, name, kind, size, media_type, created_at, modified_at";

pub const MIGRATIONS: &[Migration] = &[&[
    "CREATE TABLE drive_entries (
        seq INTEGER PRIMARY KEY,
        account TEXT NOT NULL,
        id TEXT NOT NULL,
        parent TEXT NOT NULL,
        name TEXT NOT NULL,
        kind TEXT NOT NULL,
        file TEXT,
        size INTEGER,
        media_type TEXT,
        created_at INTEGER NOT NULL,
        modified_at INTEGER NOT NULL,
        UNIQUE (account, id),
        UNIQUE (account, parent, name)
    ) STRICT",
    "CREATE INDEX drive_entries_file ON drive_entries (account, file)",
    "CREATE TABLE drive_files (
        account TEXT NOT NULL,
        id TEXT NOT NULL,
        blob_key TEXT NOT NULL,
        size INTEGER NOT NULL,
        refs INTEGER NOT NULL,
        PRIMARY KEY (account, id)
    ) STRICT",
    "CREATE TABLE drive_uploads (
        account TEXT NOT NULL,
        id TEXT NOT NULL,
        parent TEXT NOT NULL,
        name TEXT NOT NULL,
        size INTEGER NOT NULL,
        media_type TEXT NOT NULL,
        blob_key TEXT NOT NULL,
        part_size INTEGER NOT NULL,
        part_count INTEGER NOT NULL,
        created_at INTEGER NOT NULL,
        PRIMARY KEY (account, id)
    ) STRICT",
    "CREATE TABLE drive_upload_parts (
        account TEXT NOT NULL,
        upload TEXT NOT NULL,
        number INTEGER NOT NULL,
        etag TEXT NOT NULL,
        PRIMARY KEY (account, upload, number)
    ) STRICT",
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
]];

pub const STATEMENTS: DriveStatements = DriveStatements {
    list: "SELECT seq, id, parent, name, kind, size, media_type, created_at, modified_at
        FROM drive_entries
        WHERE account = ?1 AND parent = ?2 AND (name > ?3 OR (name = ?3 AND seq > ?4))
        ORDER BY name, seq LIMIT ?5",
    get: "SELECT seq, id, parent, name, kind, size, media_type, created_at, modified_at, file
        FROM drive_entries WHERE account = ?1 AND id = ?2",
    quota: "SELECT coalesce(sum(size), 0) FROM drive_files WHERE account = ?1",
    insert_entry: "INSERT INTO drive_entries
            (account, id, parent, name, kind, file, size, media_type, created_at, modified_at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    ancestors: "WITH RECURSIVE up (id) AS (
            SELECT ?2
            UNION ALL
            SELECT e.parent FROM drive_entries e JOIN up ON e.id = up.id
            WHERE e.account = ?1 AND e.parent <> ''
        )
        SELECT id FROM up",
    update_entry: "UPDATE drive_entries SET name = ?3, parent = ?4, modified_at = ?5
        WHERE account = ?1 AND id = ?2",
    subtree: "WITH RECURSIVE tree (id, depth) AS (
            SELECT ?2, 0
            UNION ALL
            SELECT e.id, tree.depth + 1 FROM drive_entries e JOIN tree ON e.parent = tree.id
            WHERE e.account = ?1
        )
        SELECT e.seq, e.id, e.parent, e.name, e.kind, e.size, e.media_type, e.created_at,
            e.modified_at, e.file
        FROM drive_entries e JOIN tree ON e.id = tree.id
        WHERE e.account = ?1
        ORDER BY tree.depth, e.seq",
    add_reference: "UPDATE drive_files SET refs = refs + ?3 WHERE account = ?1 AND id = ?2",
    file: "SELECT blob_key FROM drive_files WHERE account = ?1 AND id = ?2",
    file_references: "SELECT id, blob_key, refs FROM drive_files
        WHERE account = ?1 AND id IN (SELECT value FROM json_each(?2))",
    delete_entries: "DELETE FROM drive_entries
        WHERE account = ?1 AND id IN (SELECT value FROM json_each(?2))",
    drop_references: "UPDATE drive_files SET refs = refs - ?3 WHERE account = ?1 AND id = ?2",
    delete_file: "DELETE FROM drive_files WHERE account = ?1 AND id = ?2",
    insert_upload: "INSERT INTO drive_uploads (account, id, parent, name, size, media_type,
            blob_key, part_size, part_count, created_at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    upload: "SELECT id, parent, name, size, media_type, blob_key, part_size, part_count,
            created_at
        FROM drive_uploads WHERE account = ?1 AND id = ?2",
    record_part: "INSERT INTO drive_upload_parts (account, upload, number, etag)
        VALUES (?1, ?2, ?3, ?4)
        ON CONFLICT (account, upload, number) DO UPDATE SET etag = excluded.etag",
    parts: "SELECT number, etag FROM drive_upload_parts
        WHERE account = ?1 AND upload = ?2 ORDER BY number",
    insert_file: "INSERT INTO drive_files (account, id, blob_key, size, refs)
        VALUES (?1, ?2, ?3, ?4, 1)",
    delete_parts: "DELETE FROM drive_upload_parts WHERE account = ?1 AND upload = ?2",
    delete_upload: "DELETE FROM drive_uploads WHERE account = ?1 AND id = ?2",
    blob_keys: "SELECT blob_key FROM drive_files WHERE account = ?1
        UNION ALL
        SELECT blob_key FROM drive_uploads WHERE account = ?1",
    purge_parts: "DELETE FROM drive_upload_parts WHERE account = ?1",
    purge_uploads: "DELETE FROM drive_uploads WHERE account = ?1",
    purge_entries: "DELETE FROM drive_entries WHERE account = ?1",
    purge_files: "DELETE FROM drive_files WHERE account = ?1",
};
