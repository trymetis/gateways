-- component: Mail
CREATE TABLE messages (
    seq INTEGER PRIMARY KEY,
    account TEXT NOT NULL REFERENCES accounts (id),
    id TEXT NOT NULL,
    thread TEXT NOT NULL,
    thread_key TEXT,
    folder TEXT NOT NULL,
    filed_at INTEGER NOT NULL,
    sender TEXT NOT NULL,
    recipients TEXT NOT NULL,
    subject TEXT NOT NULL,
    snippet TEXT NOT NULL,
    date INTEGER NOT NULL,
    read INTEGER NOT NULL,
    starred INTEGER NOT NULL,
    has_attachments INTEGER NOT NULL,
    copied TEXT NOT NULL,
    blind TEXT NOT NULL,
    reply_to TEXT NOT NULL,
    html TEXT,
    text TEXT,
    in_reply_to TEXT,
    refs TEXT NOT NULL,
    received_at INTEGER,
    delivered_to TEXT NOT NULL,
    message_id_header TEXT,
    unsubscribe TEXT,
    delivery TEXT,
    delivery_at INTEGER,
    header_block TEXT NOT NULL,
    raw_key TEXT NOT NULL,
    raw_size INTEGER NOT NULL,
    provider_id TEXT,
    search_from TEXT NOT NULL,
    search_to TEXT NOT NULL,
    search_cc TEXT NOT NULL,
    search_body TEXT NOT NULL,
    search_filenames TEXT NOT NULL,
    UNIQUE (account, id)
) STRICT
--
CREATE INDEX messages_folder ON messages (account, folder, date, seq)
--
CREATE INDEX messages_filed ON messages (account, folder, filed_at)
--
CREATE INDEX messages_unread ON messages (account, folder) WHERE read = 0
--
CREATE INDEX messages_thread ON messages (account, thread)
--
CREATE INDEX messages_thread_key ON messages (account, thread_key)
--
CREATE INDEX messages_message_id ON messages (account, message_id_header)
--
CREATE INDEX messages_provider_id ON messages (account, provider_id)
--
CREATE TABLE message_attachments (
    account TEXT NOT NULL,
    message TEXT NOT NULL,
    id TEXT NOT NULL,
    position INTEGER NOT NULL,
    filename TEXT,
    media_type TEXT NOT NULL,
    content_id TEXT,
    inline INTEGER NOT NULL,
    size INTEGER NOT NULL,
    PRIMARY KEY (account, message, id),
    FOREIGN KEY (account, message) REFERENCES messages (account, id) ON DELETE CASCADE
) STRICT
--
CREATE TABLE pending_deliveries (
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    provider_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    delivery TEXT NOT NULL,
    PRIMARY KEY (account, provider_id)
) STRICT
--
CREATE TABLE deleted_messages (
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    thread TEXT NOT NULL,
    date INTEGER NOT NULL,
    deleted_at INTEGER NOT NULL
) STRICT
--
CREATE INDEX deleted_messages_thread ON deleted_messages (account, thread)
