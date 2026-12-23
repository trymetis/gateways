use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0003_changes",
    Component::Changes,
    &[
        "CREATE TABLE changes (
            seq BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
            resource TEXT NOT NULL,
            item TEXT NOT NULL,
            kind TEXT NOT NULL,
            location TEXT,
            previous TEXT,
            at BIGINT NOT NULL
        )",
        "CREATE INDEX changes_since ON changes (account, resource, seq)",
        "CREATE INDEX changes_item ON changes (account, resource, item, seq)",
    ],
);
