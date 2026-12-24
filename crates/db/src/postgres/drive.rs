use crate::statements::DriveStatements;

pub const STATEMENTS: DriveStatements = DriveStatements {
    list: "SELECT seq, id, coalesce(parent, ''), name, kind, size, media_type, created_at, modified_at,
            trashed_at
        FROM drive_entries
        WHERE account = $1 AND coalesce(parent, '') = $2
            AND (parent IS NOT NULL OR trashed_at IS NULL)
            AND (name > $3 OR (name = $3 AND seq > $4))
        ORDER BY name, seq LIMIT $5",
    get: "SELECT seq, id, coalesce(parent, ''), name, kind, size, media_type, created_at, modified_at,
            trashed_at, file
        FROM drive_entries WHERE account = $1 AND id = $2",
    trashed: "SELECT seq, id, '', name, kind, size, media_type, created_at, modified_at, trashed_at
        FROM drive_entries
        WHERE account = $1 AND parent IS NULL AND trashed_at IS NOT NULL
            AND (trashed_at < $2 OR (trashed_at = $2 AND seq < $3))
        ORDER BY trashed_at DESC, seq DESC LIMIT $4",
    lineage: "WITH RECURSIVE up (id, depth) AS (
            SELECT $2::text, 0
            UNION ALL
            SELECT e.parent, up.depth + 1 FROM drive_entries e JOIN up ON e.id = up.id
            WHERE e.account = $1 AND e.parent IS NOT NULL
        )
        SELECT e.id, e.name, e.trashed_from, e.trashed_path
        FROM up JOIN drive_entries e ON e.id = up.id
        WHERE e.account = $1
        ORDER BY up.depth",
    child: "SELECT id, kind FROM drive_entries
        WHERE account = $1 AND coalesce(parent, '') = $2 AND name = $3 AND trashed_at IS NULL",
    taken_names: "SELECT name FROM drive_entries
        WHERE account = $1 AND coalesce(parent, '') = $3 AND trashed_at IS NULL
            AND name IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))",
    trash_entry: "UPDATE drive_entries
        SET parent = NULL, trashed_at = $3, trashed_from = $4, trashed_path = $5
        WHERE account = $1 AND id = $2 AND trashed_at IS NULL",
    trash_contents: "UPDATE drive_entries SET trashed_at = $3
        WHERE account = $1 AND trashed_at IS NULL AND id IN (
            WITH RECURSIVE tree (id) AS (
                SELECT $2::text
                UNION ALL
                SELECT e.id FROM drive_entries e JOIN tree ON e.parent = tree.id
                WHERE e.account = $1
            )
            SELECT id FROM tree
        )",
    restore_entry: "UPDATE drive_entries
        SET name = $3, parent = nullif($4::text, ''), trashed_at = NULL, trashed_from = NULL,
            trashed_path = NULL
        WHERE account = $1 AND id = $2 AND trashed_at IS NOT NULL",
    restore_contents: "UPDATE drive_entries SET trashed_at = NULL
        WHERE account = $1 AND trashed_at IS NOT NULL AND id IN (
            WITH RECURSIVE tree (id) AS (
                SELECT $2::text
                UNION ALL
                SELECT e.id FROM drive_entries e JOIN tree ON e.parent = tree.id
                WHERE e.account = $1
            )
            SELECT id FROM tree
        )",
    quota: "SELECT coalesce(sum(size), 0)::bigint FROM drive_files WHERE account = $1",
    insert_entry: "INSERT INTO drive_entries
            (account, id, parent, name, kind, file, size, media_type, created_at, modified_at,
                trashed_at)
        VALUES ($1, $2, nullif($3::text, ''), $4, $5, $6, $7, $8, $9, $10,
            (SELECT trashed_at FROM drive_entries WHERE account = $1 AND id = $3))",
    ancestors: "WITH RECURSIVE up (id) AS (
            SELECT $2::text
            UNION ALL
            SELECT e.parent FROM drive_entries e JOIN up ON e.id = up.id
            WHERE e.account = $1 AND e.parent IS NOT NULL
        )
        SELECT id FROM up",
    update_entry: "UPDATE drive_entries SET name = $3, parent = nullif($4::text, ''), modified_at = $5
        WHERE account = $1 AND id = $2",
    subtree: "WITH RECURSIVE tree (id, depth) AS (
            SELECT value, 0 FROM jsonb_array_elements_text($2::text::jsonb)
            UNION ALL
            SELECT e.id, tree.depth + 1 FROM drive_entries e JOIN tree ON e.parent = tree.id
            WHERE e.account = $1
        )
        SELECT e.seq, e.id, coalesce(e.parent, ''), e.name, e.kind, e.size, e.media_type, e.created_at,
            e.modified_at, e.trashed_at, e.file
        FROM drive_entries e JOIN tree ON e.id = tree.id
        WHERE e.account = $1
        ORDER BY tree.depth, e.seq",
    add_reference: "UPDATE drive_files SET refs = refs + $3 WHERE account = $1 AND id = $2",
    file: "SELECT blob_key FROM drive_files WHERE account = $1 AND id = $2",
    file_keys_of: "SELECT id, blob_key FROM drive_files
        WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))",
    delete_entries: "DELETE FROM drive_entries
        WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))
            AND ($3::bigint IS NULL OR trashed_at < $3)",
    count_references: "UPDATE drive_files SET refs = (
            SELECT count(*) FROM drive_entries
            WHERE drive_entries.account = $1 AND drive_entries.file = drive_files.id
        )
        WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))",
    delete_unused_files: "DELETE FROM drive_files
        WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb)) AND refs = 0",
    insert_upload: "INSERT INTO drive_uploads (account, id, parent, name, size, media_type,
            blob_key, parts_id, part_size, part_count, created_at)
        VALUES ($1, $2, nullif($3::text, ''), $4, $5, $6, $7, $8, $9, $10, $11)",
    upload: "SELECT id, coalesce(parent, ''), name, size, media_type, blob_key, part_size, part_count,
            created_at, parts_id
        FROM drive_uploads WHERE account = $1 AND id = $2",
    record_part: "INSERT INTO drive_upload_parts (account, upload, number, etag)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (account, upload, number) DO UPDATE SET etag = excluded.etag",
    parts: "SELECT number, etag FROM drive_upload_parts
        WHERE account = $1 AND upload = $2 ORDER BY number",
    hold_account: "UPDATE accounts SET created_at = created_at WHERE id = $1",
    insert_file: "INSERT INTO drive_files (account, id, blob_key, size, refs)
        SELECT $1::text, $2::text, $3::text, $4::bigint, 1
        WHERE $5::bigint IS NULL OR $4::bigint
            + (SELECT coalesce(sum(size), 0) FROM drive_files WHERE account = $1::text) <= $5::bigint",
    delete_upload: "DELETE FROM drive_uploads WHERE account = $1 AND id = $2",
    folder_uploads: "SELECT blob_key, parts_id FROM drive_uploads
        WHERE account = $1 AND parent IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))",
    delete_folder_uploads: "DELETE FROM drive_uploads
        WHERE account = $1 AND parent IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))",
    file_keys: "SELECT blob_key FROM drive_files WHERE account = $1",
    unfinished_uploads: "SELECT blob_key, parts_id FROM drive_uploads WHERE account = $1",
    purge_uploads: "DELETE FROM drive_uploads WHERE account = $1",
    purge_entries: "DELETE FROM drive_entries WHERE account = $1",
    purge_files: "DELETE FROM drive_files WHERE account = $1",
};
