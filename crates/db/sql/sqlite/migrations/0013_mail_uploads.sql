-- component: Mail
CREATE TABLE mail_uploads (
    account TEXT NOT NULL REFERENCES accounts (id),
    id TEXT NOT NULL,
    filename TEXT NOT NULL,
    media_type TEXT NOT NULL,
    size INTEGER NOT NULL,
    blob_key TEXT NOT NULL,
    parts_id TEXT NOT NULL,
    part_size INTEGER NOT NULL,
    part_count INTEGER NOT NULL,
    completed INTEGER NOT NULL DEFAULT 0,
    used_at INTEGER NOT NULL,
    PRIMARY KEY (account, id)
) STRICT
--
CREATE TABLE mail_upload_parts (
    account TEXT NOT NULL,
    upload TEXT NOT NULL,
    number INTEGER NOT NULL,
    etag TEXT NOT NULL,
    PRIMARY KEY (account, upload, number),
    FOREIGN KEY (account, upload) REFERENCES mail_uploads (account, id) ON DELETE CASCADE
) STRICT
