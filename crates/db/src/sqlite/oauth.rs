use crate::statements::{Migration, OAuthStatements};

pub const MIGRATIONS: &[Migration] = &[&[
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
]];

pub const STATEMENTS: OAuthStatements = OAuthStatements {
    create_client:
        "INSERT INTO oauth_clients (id, name, domain, redirect_uri, push, secret, created_at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    client: "SELECT id, name, domain, redirect_uri, push, secret, created_at
        FROM oauth_clients WHERE id = ?1",
    clients: "SELECT id, name, domain, redirect_uri, push, secret, created_at
        FROM oauth_clients ORDER BY created_at, id",
    update_client: "UPDATE oauth_clients
        SET name = ?2, domain = ?3, redirect_uri = ?4, push = ?5, secret = ?6
        WHERE id = ?1",
    delete_client_access: "DELETE FROM oauth_access_tokens
        WHERE grant_id IN (SELECT id FROM oauth_grants WHERE client = ?1)",
    delete_client_refresh: "DELETE FROM oauth_refresh_tokens
        WHERE grant_id IN (SELECT id FROM oauth_grants WHERE client = ?1)",
    delete_client_codes: "DELETE FROM oauth_codes WHERE client = ?1",
    delete_client_tokens: "DELETE FROM oauth_client_tokens WHERE client = ?1",
    delete_client_grants: "DELETE FROM oauth_grants WHERE client = ?1",
    delete_client: "DELETE FROM oauth_clients WHERE id = ?1",
    save_code: "INSERT INTO oauth_codes (code, client, account, scopes, redirect_uri, expires_at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    take_code: "DELETE FROM oauth_codes WHERE code = ?1
        RETURNING client, account, scopes, redirect_uri, expires_at",
    create_grant: "INSERT INTO oauth_grants (id, client, account, scopes, created_at)
        VALUES (?1, ?2, ?3, ?4, ?5)",
    add_access: "INSERT INTO oauth_access_tokens (token, grant_id, expires_at) VALUES (?1, ?2, ?3)",
    add_refresh: "INSERT INTO oauth_refresh_tokens (token, grant_id) VALUES (?1, ?2)",
    widen_grant: "UPDATE oauth_grants SET scopes = ?2 WHERE id = ?1",
    add_access_for_grant: "INSERT INTO oauth_access_tokens (token, grant_id, expires_at)
        SELECT ?2, id, ?3 FROM oauth_grants WHERE id = ?1",
    add_refresh_for_grant: "INSERT INTO oauth_refresh_tokens (token, grant_id)
        SELECT ?2, id FROM oauth_grants WHERE id = ?1",
    grant: "SELECT id, client, account, scopes, created_at
        FROM oauth_grants WHERE client = ?1 AND account = ?2",
    access: "SELECT a.grant_id, g.client, g.account, g.scopes, a.expires_at
        FROM oauth_access_tokens a JOIN oauth_grants g ON g.id = a.grant_id
        WHERE a.token = ?1",
    refresh_state: "SELECT grant_id, replaced_at, next_access
        FROM oauth_refresh_tokens WHERE token = ?1",
    replace_refresh: "UPDATE oauth_refresh_tokens
        SET replaced_at = ?2, next_access = ?3, next_refresh = ?4
        WHERE token = ?1 AND replaced_at IS NULL",
    add_access_after_replace: "INSERT INTO oauth_access_tokens (token, grant_id, expires_at)
        SELECT ?2, grant_id, ?3 FROM oauth_refresh_tokens WHERE token = ?1 AND next_access = ?2",
    add_refresh_after_replace: "INSERT INTO oauth_refresh_tokens (token, grant_id)
        SELECT ?3, grant_id FROM oauth_refresh_tokens WHERE token = ?1 AND next_access = ?2",
    save_client_token: "INSERT INTO oauth_client_tokens (token, client, expires_at)
        VALUES (?1, ?2, ?3)",
    client_access: "SELECT client, expires_at FROM oauth_client_tokens WHERE token = ?1",
    revoke_access: "DELETE FROM oauth_access_tokens WHERE token = ?1",
    revoke_refresh: "DELETE FROM oauth_refresh_tokens WHERE token = ?1",
    revoke_client_token: "DELETE FROM oauth_client_tokens WHERE token = ?1",
    revoke_grant_access: "DELETE FROM oauth_access_tokens WHERE grant_id = ?1",
    revoke_grant_refresh: "DELETE FROM oauth_refresh_tokens WHERE grant_id = ?1",
    revoke_grant: "DELETE FROM oauth_grants WHERE id = ?1",
    revoke_account_access: "DELETE FROM oauth_access_tokens
        WHERE grant_id IN (SELECT id FROM oauth_grants WHERE account = ?1)",
    revoke_account_refresh: "DELETE FROM oauth_refresh_tokens
        WHERE grant_id IN (SELECT id FROM oauth_grants WHERE account = ?1)",
    revoke_account_codes: "DELETE FROM oauth_codes WHERE account = ?1",
    revoke_account_grants: "DELETE FROM oauth_grants WHERE account = ?1",
};
