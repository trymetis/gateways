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
            push INTEGER NOT NULL,
            secret BLOB NOT NULL,
            created_at INTEGER NOT NULL
        ) STRICT",
        "CREATE TABLE oauth_codes (
            code BLOB PRIMARY KEY,
            client TEXT NOT NULL,
            account TEXT NOT NULL,
            scopes TEXT NOT NULL,
            redirect_uri TEXT NOT NULL,
            expires_at INTEGER NOT NULL
        ) STRICT",
        "CREATE TABLE oauth_grants (
            id TEXT PRIMARY KEY,
            client TEXT NOT NULL,
            account TEXT NOT NULL,
            scopes TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            UNIQUE (client, account)
        ) STRICT",
        "CREATE INDEX oauth_grants_account ON oauth_grants (account)",
        "CREATE TABLE oauth_access_tokens (
            token BLOB PRIMARY KEY,
            grant_id TEXT NOT NULL,
            expires_at INTEGER NOT NULL
        ) STRICT",
        "CREATE INDEX oauth_access_tokens_grant ON oauth_access_tokens (grant_id)",
        "CREATE TABLE oauth_refresh_tokens (
            token BLOB PRIMARY KEY,
            grant_id TEXT NOT NULL,
            replaced_at INTEGER,
            next_access BLOB,
            next_refresh BLOB
        ) STRICT",
        "CREATE INDEX oauth_refresh_tokens_grant ON oauth_refresh_tokens (grant_id)",
        "CREATE TABLE oauth_client_tokens (
            token BLOB PRIMARY KEY,
            client TEXT NOT NULL,
            expires_at INTEGER NOT NULL
        ) STRICT",
        "CREATE INDEX oauth_client_tokens_client ON oauth_client_tokens (client)",
    ],
);
