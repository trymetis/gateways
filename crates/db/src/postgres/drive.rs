use crate::statements::DriveStatements;

pub const STATEMENTS: DriveStatements = DriveStatements {
    list: "SELECT seq, id, parent, name, kind, size, media_type, created_at, modified_at
        FROM drive_entries
        WHERE account = $1 AND parent = $2 AND (name > $3 OR (name = $3 AND seq > $4))
        ORDER BY name, seq LIMIT $5",
    get: "SELECT seq, id, parent, name, kind, size, media_type, created_at, modified_at, file
        FROM drive_entries WHERE account = $1 AND id = $2",
    quota: "SELECT coalesce(sum(size), 0)::bigint FROM drive_files WHERE account = $1",
    insert_entry: "INSERT INTO drive_entries
            (account, id, parent, name, kind, file, size, media_type, created_at, modified_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    ancestors: "WITH RECURSIVE up (id) AS (
            SELECT $2::text
            UNION ALL
            SELECT e.parent FROM drive_entries e JOIN up ON e.id = up.id
            WHERE e.account = $1 AND e.parent <> ''
        )
        SELECT id FROM up",
    update_entry: "UPDATE drive_entries SET name = $3, parent = $4, modified_at = $5
        WHERE account = $1 AND id = $2",
    subtree: "WITH RECURSIVE tree (id, depth) AS (
            SELECT $2::text, 0
            UNION ALL
            SELECT e.id, tree.depth + 1 FROM drive_entries e JOIN tree ON e.parent = tree.id
            WHERE e.account = $1
        )
        SELECT e.seq, e.id, e.parent, e.name, e.kind, e.size, e.media_type, e.created_at,
            e.modified_at, e.file
        FROM drive_entries e JOIN tree ON e.id = tree.id
        WHERE e.account = $1
        ORDER BY tree.depth, e.seq",
    add_reference: "UPDATE drive_files SET refs = refs + $3 WHERE account = $1 AND id = $2",
    file: "SELECT blob_key FROM drive_files WHERE account = $1 AND id = $2",
    file_references:
        "SELECT id, blob_key, refs FROM drive_files
        WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))",
    delete_entries:
        "DELETE FROM drive_entries
        WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))",
    drop_references: "UPDATE drive_files SET refs = refs - $3 WHERE account = $1 AND id = $2",
    delete_file: "DELETE FROM drive_files WHERE account = $1 AND id = $2",
    insert_upload: "INSERT INTO drive_uploads (account, id, parent, name, size, media_type,
            blob_key, parts_id, part_size, part_count, created_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    upload: "SELECT id, parent, name, size, media_type, blob_key, part_size, part_count,
            created_at, parts_id
        FROM drive_uploads WHERE account = $1 AND id = $2",
    record_part: "INSERT INTO drive_upload_parts (account, upload, number, etag)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (account, upload, number) DO UPDATE SET etag = excluded.etag",
    parts: "SELECT number, etag FROM drive_upload_parts
        WHERE account = $1 AND upload = $2 ORDER BY number",
    insert_file: "INSERT INTO drive_files (account, id, blob_key, size, refs)
        VALUES ($1, $2, $3, $4, 1)",
    delete_parts: "DELETE FROM drive_upload_parts WHERE account = $1 AND upload = $2",
    delete_upload: "DELETE FROM drive_uploads WHERE account = $1 AND id = $2",
    blob_keys: "SELECT blob_key FROM drive_files WHERE account = $1
        UNION ALL
        SELECT blob_key FROM drive_uploads WHERE account = $1",
    purge_parts: "DELETE FROM drive_upload_parts WHERE account = $1",
    purge_uploads: "DELETE FROM drive_uploads WHERE account = $1",
    purge_entries: "DELETE FROM drive_entries WHERE account = $1",
    purge_files: "DELETE FROM drive_files WHERE account = $1",
};
