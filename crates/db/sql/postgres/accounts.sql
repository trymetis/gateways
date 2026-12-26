-- name: create
INSERT INTO accounts (id, name, display_name, password_hash, stamp, created_at)
VALUES ($1, $2, $3, $4, $5, $6)

-- name: add_codes
INSERT INTO account_recovery_codes (account, hash)
SELECT $1::text, column1 FROM (VALUES ($2::bytea), ($3::bytea), ($4::bytea), ($5::bytea), ($6::bytea), ($7::bytea),
    ($8::bytea), ($9::bytea), ($10::bytea), ($11::bytea)) AS codes (column1)

-- name: list
SELECT id, name, display_name, deleted, created_at FROM accounts ORDER BY name

-- name: find
SELECT id FROM accounts WHERE name = $1

-- name: state
SELECT id, deleted FROM accounts WHERE name = $1

-- name: credentials
SELECT id, password_hash, deleted, failures, refused_until
FROM accounts WHERE name = $1

-- name: count_failure
UPDATE accounts SET failures = failures + 1 WHERE id = $1 RETURNING failures

-- name: refuse_until
UPDATE accounts SET refused_until = $2 WHERE id = $1

-- name: clear_failures
UPDATE accounts SET failures = 0, refused_until = NULL WHERE id = $1

-- name: set_password_with_link
UPDATE accounts SET password_hash = $2, stamp = $3
WHERE id = $1 AND EXISTS (
    SELECT 1 FROM account_links WHERE account = $1 AND hash = $4 AND expires_at > $5
)

-- name: set_password_with_code
UPDATE accounts SET password_hash = $2, stamp = $3
WHERE id = $1 AND EXISTS (
    SELECT 1 FROM account_recovery_codes WHERE account = $1 AND hash = $4
)

-- name: clear_codes_after
DELETE FROM account_recovery_codes
WHERE account = $1 AND (SELECT stamp FROM accounts WHERE id = $1) = $2

-- name: add_codes_after
INSERT INTO account_recovery_codes (account, hash)
SELECT $1::text, column1 FROM (VALUES ($2::bytea), ($3::bytea), ($4::bytea), ($5::bytea), ($6::bytea), ($7::bytea),
    ($8::bytea), ($9::bytea), ($10::bytea), ($11::bytea)) AS codes (column1)
WHERE (SELECT stamp FROM accounts WHERE id = $1) = $12

-- name: clear_links_after
DELETE FROM account_links
WHERE account = $1 AND (SELECT stamp FROM accounts WHERE id = $1) = $2

-- name: add_link
INSERT INTO account_links (account, hash, expires_at)
SELECT id, $2::bytea, $3::bigint FROM accounts WHERE name = $1 AND deleted = 0

-- name: delete
UPDATE accounts SET deleted = 1, stamp = $2
WHERE name = $1 AND deleted = 0 RETURNING id

-- name: restore
UPDATE accounts SET deleted = 0 WHERE name = $1 AND deleted = 1 RETURNING id

-- name: purge_account
DELETE FROM accounts WHERE id = $1 AND deleted = 1

-- name: profile
SELECT id, name, display_name, avatar, stamp FROM accounts WHERE id = $1

-- name: set_display_name
UPDATE accounts SET display_name = $2 WHERE id = $1

-- name: set_avatar
UPDATE accounts SET avatar = $2 WHERE id = $1
