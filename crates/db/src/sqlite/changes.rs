use crate::statements::{ChangeStatements, Migration};

pub const MIGRATIONS: &[Migration] = &[&[
    "CREATE TABLE changes (
        seq INTEGER PRIMARY KEY,
        account TEXT NOT NULL,
        resource TEXT NOT NULL,
        item TEXT NOT NULL,
        kind TEXT NOT NULL,
        location TEXT,
        previous TEXT,
        at INTEGER NOT NULL
    ) STRICT",
    "CREATE INDEX changes_since ON changes (account, resource, seq)",
    "CREATE INDEX changes_item ON changes (account, resource, item, seq)",
]];

pub const STATEMENTS: ChangeStatements = ChangeStatements {
    record: "INSERT INTO changes (account, resource, item, kind, location, previous, at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    since: "SELECT seq, resource, item, kind, location, previous, at FROM changes
        WHERE account = ?1 AND resource = ?2 AND at >= ?3 AND seq > ?4
        ORDER BY seq LIMIT ?5",
    oldest: "SELECT min(at) FROM changes WHERE account = ?1 AND resource = ?2",
    latest_item: "SELECT seq, resource, item, kind, location, previous, at FROM changes
        WHERE account = ?1 AND resource = ?2 AND item = ?3
        ORDER BY seq DESC LIMIT 1",
    purge: "DELETE FROM changes WHERE account = ?1",
};
