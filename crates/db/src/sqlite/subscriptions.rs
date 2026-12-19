use crate::statements::{Migration, SubscriptionStatements};

pub const MIGRATIONS: &[Migration] = &[&[
    "CREATE TABLE subscriptions (
        id TEXT PRIMARY KEY,
        client TEXT NOT NULL,
        account TEXT NOT NULL,
        resource TEXT NOT NULL,
        location TEXT NOT NULL,
        url TEXT NOT NULL,
        expires_at INTEGER NOT NULL,
        failing_since INTEGER
    ) STRICT",
    "CREATE INDEX subscriptions_client ON subscriptions (client, id)",
    "CREATE INDEX subscriptions_watch ON subscriptions (account, resource, location)",
]];

pub const STATEMENTS: SubscriptionStatements = SubscriptionStatements {
    create: "INSERT INTO subscriptions
        (id, client, account, resource, location, url, expires_at, failing_since)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    get: "SELECT id, client, account, resource, location, url, expires_at, failing_since
        FROM subscriptions WHERE client = ?1 AND id = ?2",
    list: "SELECT id, client, account, resource, location, url, expires_at, failing_since
        FROM subscriptions WHERE client = ?1 AND id > ?2 ORDER BY id LIMIT ?3",
    renew: "UPDATE subscriptions SET expires_at = ?3 WHERE client = ?1 AND id = ?2",
    delete: "DELETE FROM subscriptions WHERE client = ?1 AND id = ?2",
    watchers: "SELECT id, client, account, resource, location, url, expires_at, failing_since
        FROM subscriptions
        WHERE account = ?1 AND expires_at > ?2
            AND resource || ':' || location IN (SELECT value FROM json_each(?3))
        ORDER BY id",
    mark_failing: "UPDATE subscriptions SET failing_since = coalesce(failing_since, ?2)
        WHERE id = ?1",
    failing_since: "SELECT failing_since FROM subscriptions WHERE id = ?1",
    clear_failing: "UPDATE subscriptions SET failing_since = NULL WHERE id = ?1",
    end_for_grant: "DELETE FROM subscriptions WHERE client = ?1 AND account = ?2",
    end_for_client: "DELETE FROM subscriptions WHERE client = ?1",
    end_for_account: "DELETE FROM subscriptions WHERE account = ?1",
};
