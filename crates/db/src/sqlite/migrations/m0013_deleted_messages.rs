use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0013_deleted_messages",
    Component::Mail,
    &[
        "CREATE TABLE deleted_messages (
            account TEXT NOT NULL,
            thread TEXT NOT NULL,
            date INTEGER NOT NULL,
            deleted_at INTEGER NOT NULL
        ) STRICT",
        "CREATE INDEX deleted_messages_thread ON deleted_messages (account, thread)",
    ],
);
