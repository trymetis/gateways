-- component: Mail
CREATE TABLE mail_uploads (
    account TEXT NOT NULL REFERENCES accounts (id),
    id TEXT NOT NULL,
    filename TEXT NOT NULL,
    media_type TEXT NOT NULL,
    size BIGINT NOT NULL,
    blob_key TEXT NOT NULL,
    parts_id TEXT NOT NULL,
    part_size BIGINT NOT NULL,
    part_count BIGINT NOT NULL,
    completed BIGINT NOT NULL DEFAULT 0,
    used_at BIGINT NOT NULL,
    PRIMARY KEY (account, id)
)
--
CREATE TABLE mail_upload_parts (
    account TEXT NOT NULL,
    upload TEXT NOT NULL,
    number BIGINT NOT NULL,
    etag TEXT NOT NULL,
    PRIMARY KEY (account, upload, number),
    FOREIGN KEY (account, upload) REFERENCES mail_uploads (account, id) ON DELETE CASCADE
)
