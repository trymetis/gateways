-- component: Accounts
CREATE TABLE accounts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    display_name TEXT,
    password_hash TEXT,
    deleted BIGINT NOT NULL DEFAULT 0,
    failures BIGINT NOT NULL DEFAULT 0,
    refused_until BIGINT,
    stamp BYTEA NOT NULL,
    avatar BYTEA,
    created_at BIGINT NOT NULL
)
--
CREATE TABLE account_recovery_codes (
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    hash BYTEA NOT NULL,
    PRIMARY KEY (account, hash)
)
--
CREATE TABLE account_links (
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    hash BYTEA NOT NULL,
    expires_at BIGINT NOT NULL,
    PRIMARY KEY (account, hash)
)
