-- name: record
INSERT INTO changes (account, resource, item, kind, location, previous, at)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)

-- name: since
SELECT seq, resource, item, kind, location, previous, at FROM changes
WHERE account = ?1 AND resource = ?2 AND at >= ?3 AND seq > ?4
ORDER BY seq LIMIT ?5

-- name: folder_before_trash
SELECT previous FROM changes
WHERE account = ?1 AND resource = ?2 AND item = ?3 AND location = ?4 AND previous <> ?4
ORDER BY seq DESC LIMIT 1

-- name: purge
DELETE FROM changes WHERE account = ?1
