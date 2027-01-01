-- name: create_client
INSERT INTO oauth_clients (id, name, domain, redirect_uri, push, secret, created_at)
VALUES ($1, $2, $3, $4, $5, $6, $7)

-- name: client
SELECT id, name, domain, redirect_uri, push, secret, created_at
FROM oauth_clients WHERE id = $1

-- name: clients
SELECT id, name, domain, redirect_uri, push, secret, created_at
FROM oauth_clients ORDER BY created_at, id

-- name: update_client
UPDATE oauth_clients
SET name = $2, domain = $3, redirect_uri = $4, push = $5, secret = $6
WHERE id = $1

-- name: delete_client
DELETE FROM oauth_clients WHERE id = $1

-- name: save_code
INSERT INTO oauth_codes (code, client, account, scopes, redirect_uri, expires_at)
VALUES ($1, $2, $3, $4, $5, $6)

-- name: take_code
DELETE FROM oauth_codes WHERE code = $1
RETURNING client, account, scopes, redirect_uri, expires_at

-- name: create_grant
INSERT INTO oauth_grants (id, client, account, scopes, created_at, account_token)
VALUES ($1, $2, $3, $4, $5, $6)

-- name: add_access
INSERT INTO oauth_access_tokens (token, grant_id, expires_at) VALUES ($1, $2, $3)

-- name: add_refresh
INSERT INTO oauth_refresh_tokens (token, grant_id) VALUES ($1, $2)

-- name: widen_grant
UPDATE oauth_grants
SET scopes = $2, account_token = COALESCE($3, account_token)
WHERE id = $1

-- name: add_access_for_grant
INSERT INTO oauth_access_tokens (token, grant_id, expires_at)
SELECT $2::bytea, id, $3::bigint FROM oauth_grants WHERE id = $1

-- name: add_refresh_for_grant
INSERT INTO oauth_refresh_tokens (token, grant_id)
SELECT $2::bytea, id FROM oauth_grants WHERE id = $1

-- name: grant
SELECT id, client, account, scopes, created_at, account_token
FROM oauth_grants WHERE client = $1 AND account = $2

-- name: grant_of_token
SELECT id, client, account, scopes, created_at, account_token
FROM oauth_grants WHERE id IN (
    SELECT grant_id FROM oauth_access_tokens WHERE token = $1
    UNION ALL
    SELECT grant_id FROM oauth_refresh_tokens WHERE token = $1
)

-- name: access
SELECT a.grant_id, g.client, g.account, g.scopes, a.expires_at
FROM oauth_access_tokens a JOIN oauth_grants g ON g.id = a.grant_id
WHERE a.token = $1

-- name: refresh_state
SELECT grant_id, replaced_at, next_access
FROM oauth_refresh_tokens WHERE token = $1

-- name: replace_refresh
UPDATE oauth_refresh_tokens
SET replaced_at = $2, next_access = $3, next_refresh = $4
WHERE token = $1 AND replaced_at IS NULL

-- name: add_access_after_replace
INSERT INTO oauth_access_tokens (token, grant_id, expires_at)
SELECT $2::bytea, grant_id, $3::bigint FROM oauth_refresh_tokens WHERE token = $1 AND next_access = $2

-- name: add_refresh_after_replace
INSERT INTO oauth_refresh_tokens (token, grant_id)
SELECT $3::bytea, grant_id FROM oauth_refresh_tokens WHERE token = $1 AND next_access = $2

-- name: save_client_token
INSERT INTO oauth_client_tokens (token, client, expires_at)
VALUES ($1, $2, $3)

-- name: client_access
SELECT client, expires_at FROM oauth_client_tokens WHERE token = $1

-- name: revoke_client_token
DELETE FROM oauth_client_tokens WHERE token = $1

-- name: create_account_token
INSERT INTO account_tokens (id, account, name, token, created_at)
VALUES ($1, $2, $3, $4, $5)

-- name: account_tokens
SELECT id, account, name, token, created_at
FROM account_tokens WHERE account = $1 ORDER BY created_at, id

-- name: account_token
SELECT id, account, name, token, created_at
FROM account_tokens WHERE token = $1

-- name: account_token_clients
SELECT client FROM oauth_grants WHERE account = $1 AND account_token = $2

-- name: revoke_account_token
DELETE FROM account_tokens WHERE account = $1 AND id = $2

-- name: revoke_grant
DELETE FROM oauth_grants WHERE id = $1

-- name: revoke_account_codes
DELETE FROM oauth_codes WHERE account = $1

-- name: revoke_account_tokens
DELETE FROM account_tokens WHERE account = $1

-- name: revoke_account_grants
DELETE FROM oauth_grants WHERE account = $1
