use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0001_oauth",
    Component::OAuth,
    &[
        "CREATE TABLE oauth_clients (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            domain TEXT,
            redirect_uri TEXT,
            push BIGINT NOT NULL,
            secret BYTEA NOT NULL,
            created_at BIGINT NOT NULL
        )",
        "CREATE TABLE oauth_codes (
            code BYTEA PRIMARY KEY,
            client TEXT NOT NULL REFERENCES oauth_clients (id) ON DELETE CASCADE,
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
            scopes TEXT NOT NULL,
            redirect_uri TEXT NOT NULL,
            expires_at BIGINT NOT NULL
        )",
        "CREATE INDEX oauth_codes_client ON oauth_codes (client)",
        "CREATE INDEX oauth_codes_account ON oauth_codes (account)",
        "CREATE TABLE oauth_grants (
            id TEXT PRIMARY KEY,
            client TEXT NOT NULL REFERENCES oauth_clients (id) ON DELETE CASCADE,
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
            scopes TEXT NOT NULL,
            created_at BIGINT NOT NULL,
            UNIQUE (client, account)
        )",
        "CREATE INDEX oauth_grants_account ON oauth_grants (account)",
        "CREATE TABLE oauth_access_tokens (
            token BYTEA PRIMARY KEY,
            grant_id TEXT NOT NULL REFERENCES oauth_grants (id) ON DELETE CASCADE,
            expires_at BIGINT NOT NULL
        )",
        "CREATE INDEX oauth_access_tokens_grant ON oauth_access_tokens (grant_id)",
        "CREATE TABLE oauth_refresh_tokens (
            token BYTEA PRIMARY KEY,
            grant_id TEXT NOT NULL REFERENCES oauth_grants (id) ON DELETE CASCADE,
            replaced_at BIGINT,
            next_access BYTEA,
            next_refresh BYTEA
        )",
        "CREATE INDEX oauth_refresh_tokens_grant ON oauth_refresh_tokens (grant_id)",
        "CREATE TABLE oauth_client_tokens (
            token BYTEA PRIMARY KEY,
            client TEXT NOT NULL REFERENCES oauth_clients (id) ON DELETE CASCADE,
            expires_at BIGINT NOT NULL
        )",
        "CREATE INDEX oauth_client_tokens_client ON oauth_client_tokens (client)",
    ],
);
