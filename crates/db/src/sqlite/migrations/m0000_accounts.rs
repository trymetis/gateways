use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0000_accounts",
    Component::Accounts,
    &[
        "CREATE TABLE accounts (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            display_name TEXT,
            password_hash TEXT,
            deleted INTEGER NOT NULL DEFAULT 0,
            failures INTEGER NOT NULL DEFAULT 0,
            refused_until INTEGER,
            stamp BLOB NOT NULL,
            avatar BLOB,
            created_at INTEGER NOT NULL
        ) STRICT",
        "CREATE TABLE account_recovery_codes (
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
            hash BLOB NOT NULL,
            PRIMARY KEY (account, hash)
        ) STRICT",
        "CREATE TABLE account_links (
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
            hash BLOB NOT NULL,
            expires_at INTEGER NOT NULL,
            PRIMARY KEY (account, hash)
        ) STRICT",
    ],
);
