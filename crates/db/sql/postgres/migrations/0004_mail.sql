-- component: Mail
CREATE TABLE messages (
    seq BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account TEXT NOT NULL REFERENCES accounts (id),
    id TEXT NOT NULL,
    thread TEXT NOT NULL,
    thread_key TEXT,
    folder TEXT NOT NULL,
    filed_at BIGINT NOT NULL,
    sender TEXT NOT NULL,
    recipients TEXT NOT NULL,
    subject TEXT NOT NULL,
    snippet TEXT NOT NULL,
    date BIGINT NOT NULL,
    read BIGINT NOT NULL,
    starred BIGINT NOT NULL,
    has_attachments BIGINT NOT NULL,
    copied TEXT NOT NULL,
    blind TEXT NOT NULL,
    reply_to TEXT NOT NULL,
    html TEXT,
    text TEXT,
    in_reply_to TEXT,
    refs TEXT NOT NULL,
    received_at BIGINT,
    delivered_to TEXT NOT NULL,
    message_id_header TEXT,
    unsubscribe TEXT,
    delivery TEXT,
    delivery_at BIGINT,
    header_block TEXT NOT NULL,
    raw_key TEXT NOT NULL,
    raw_size BIGINT NOT NULL,
    provider_id TEXT,
    search_from TEXT NOT NULL,
    search_to TEXT NOT NULL,
    search_cc TEXT NOT NULL,
    search_body TEXT NOT NULL,
    search_filenames TEXT NOT NULL,
    UNIQUE (account, id)
)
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
    position BIGINT NOT NULL,
    filename TEXT,
    media_type TEXT NOT NULL,
    content_id TEXT,
    inline BIGINT NOT NULL,
    size BIGINT NOT NULL,
    PRIMARY KEY (account, message, id),
    FOREIGN KEY (account, message) REFERENCES messages (account, id) ON DELETE CASCADE
)
--
CREATE TABLE pending_deliveries (
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    provider_id TEXT NOT NULL,
    at BIGINT NOT NULL,
    delivery TEXT NOT NULL,
    PRIMARY KEY (account, provider_id)
)
--
CREATE TABLE deleted_messages (
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    thread TEXT NOT NULL,
    date BIGINT NOT NULL,
    deleted_at BIGINT NOT NULL
)
--
CREATE INDEX deleted_messages_thread ON deleted_messages (account, thread)
