-- name: create
CREATE TABLE IF NOT EXISTS schema_migration (
    id TEXT PRIMARY KEY,
    applied_at BIGINT NOT NULL
)

-- name: applied
SELECT id FROM schema_migration

-- name: record
INSERT INTO schema_migration (id, applied_at) VALUES ($1, $2)
