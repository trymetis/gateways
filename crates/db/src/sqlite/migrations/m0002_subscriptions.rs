use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0002_subscriptions",
    Component::Subscriptions,
    &[
        "CREATE TABLE subscriptions (
            id TEXT PRIMARY KEY,
            client TEXT NOT NULL REFERENCES oauth_clients (id) ON DELETE CASCADE,
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
            resource TEXT NOT NULL,
            location TEXT NOT NULL,
            url TEXT NOT NULL,
            expires_at INTEGER NOT NULL,
            failing_since INTEGER
        ) STRICT",
        "CREATE INDEX subscriptions_client ON subscriptions (client, id)",
        "CREATE INDEX subscriptions_watch ON subscriptions (account, resource, location)",
    ],
);
