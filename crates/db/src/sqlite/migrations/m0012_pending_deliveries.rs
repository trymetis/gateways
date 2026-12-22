use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0012_pending_deliveries",
    Component::Mail,
    &["CREATE TABLE pending_deliveries (
            account TEXT NOT NULL,
            provider_id TEXT NOT NULL,
            at INTEGER NOT NULL,
            delivery TEXT NOT NULL,
            PRIMARY KEY (account, provider_id)
        ) STRICT"],
);
