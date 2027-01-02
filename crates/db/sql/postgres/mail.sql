-- name: list
SELECT seq, id, thread, folder, sender, recipients, subject, snippet, date, read,
    starred, has_attachments
FROM messages
WHERE account = $1 AND folder = $2 AND (date < $3 OR (date = $3 AND seq < $4))
ORDER BY date DESC, seq DESC LIMIT $5

-- name: ids
SELECT seq, id, date FROM messages
WHERE account = $1 AND folder = $2 AND (date < $3 OR (date = $3 AND seq < $4))
ORDER BY date DESC, seq DESC LIMIT $5

-- name: lookup
SELECT seq, id, thread, folder, sender, recipients, subject, snippet, date, read,
    starred, has_attachments
FROM messages
WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))
ORDER BY date DESC, seq DESC

-- name: unread
SELECT count(*) FROM messages
WHERE account = $1 AND folder = $2 AND read = 0

-- name: get
SELECT seq, id, thread, folder, sender, recipients, subject, snippet, date, read,
    starred, has_attachments, copied, blind, reply_to, html, text, in_reply_to, refs,
    received_at, message_id_header, unsubscribe, delivery, delivered_to
FROM messages WHERE account = $1 AND id = $2

-- name: thread_page
SELECT thread, max(date) AS latest, max(seq) AS last FROM messages
WHERE account = $1 AND folder = $2
GROUP BY thread
HAVING max(date) < $3 OR (max(date) = $3 AND max(seq) < $4)
ORDER BY latest DESC, last DESC LIMIT $5

-- name: thread_summaries
SELECT seq, id, thread, folder, sender, recipients, subject, snippet, date,
    read, starred, has_attachments
FROM messages
WHERE account = $1 AND thread IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))
    AND CASE WHEN $3 IN ('trash', 'spam') THEN folder = $3
        ELSE folder NOT IN ('trash', 'spam') END
ORDER BY date, seq

-- name: thread_messages
SELECT seq, id, thread, folder, sender, recipients, subject, snippet, date,
    read, starred, has_attachments, copied, blind, reply_to, html, text, in_reply_to, refs,
    received_at, message_id_header, unsubscribe, delivery, delivered_to
FROM messages WHERE account = $1 AND thread = $2 ORDER BY date, seq

-- name: attachments
SELECT message, id, filename, media_type, content_id, inline, size
FROM message_attachments WHERE account = $1 AND message = $2 ORDER BY position

-- name: attachments_of_many
SELECT message, id, filename, media_type, content_id, inline, size
FROM message_attachments
WHERE account = $1 AND message IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))
ORDER BY message, position

-- name: find_received
SELECT id FROM messages
WHERE account = $1 AND message_id_header = $2 AND received_at IS NOT NULL
ORDER BY seq LIMIT 1

-- name: find_by_provider_id
SELECT id FROM messages WHERE account = $1 AND provider_id = $2
ORDER BY seq LIMIT 1

-- name: header_block
SELECT header_block FROM messages WHERE account = $1 AND id = $2

-- name: insert
INSERT INTO messages (account, id, thread, thread_key, folder, sender, recipients,
    subject, snippet, date, read, starred, has_attachments, copied, blind, reply_to, html,
    text, in_reply_to, refs, received_at, message_id_header, unsubscribe, delivery,
    header_block, raw_key, provider_id, search_from, search_to, search_cc, search_body,
    search_filenames, delivered_to, filed_at, raw_size)
VALUES ((SELECT id FROM accounts WHERE id = $1 FOR NO KEY UPDATE), $2, $3, $4, $5, $6, $7,
    $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, $22, $23, $24, $25,
    $26, $27, $28, $29, $30, $31, $32, $33, $34, $35)

-- name: join_thread
UPDATE messages SET thread = (
    SELECT other.thread FROM messages other
    WHERE other.account = $1 AND other.thread_key = $3 AND other.id <> $2
    ORDER BY other.seq LIMIT 1
)
WHERE account = $1 AND id = $2 AND EXISTS (
    SELECT 1 FROM messages other
    WHERE other.account = $1 AND other.thread_key = $3 AND other.id <> $2
)

-- name: insert_attachment
INSERT INTO message_attachments
    (account, message, id, position, filename, media_type, content_id, inline, size)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)

-- name: raw_key
SELECT raw_key, thread FROM messages WHERE account = $1 AND id = $2

-- name: update
UPDATE messages SET thread = $3, thread_key = $4, folder = $5, sender = $6,
    recipients = $7, subject = $8, snippet = $9, date = $10, read = $11, starred = $12,
    has_attachments = $13, copied = $14, blind = $15, reply_to = $16, html = $17,
    text = $18, in_reply_to = $19, refs = $20, received_at = $21,
    message_id_header = $22, unsubscribe = $23, delivery = $24, delivery_at = NULL,
    header_block = $25, raw_key = $26, raw_size = $35, provider_id = $27,
    search_from = $28, search_to = $29, search_cc = $30, search_body = $31, search_filenames = $32,
    delivered_to = $33,
    filed_at = CASE WHEN folder = $5 THEN filed_at ELSE $34 END
WHERE account = (SELECT id FROM accounts WHERE id = $1 FOR NO KEY UPDATE) AND id = $2

-- name: assign_message_id
UPDATE messages SET message_id_header = $4, thread_key = $5, header_block = $6,
    raw_key = $7, raw_size = $8
WHERE account = $1 AND id = $2 AND raw_key = $3

-- name: delete_attachments
DELETE FROM message_attachments WHERE account = $1 AND message = $2

-- name: set_flags
UPDATE messages SET read = coalesce($3, read), starred = coalesce($4, starred)
WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))

-- name: folders
SELECT id, folder, raw_key, thread FROM messages
WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))

-- name: expired
SELECT id FROM messages
WHERE account = $1 AND folder IN ('trash', 'spam') AND filed_at < $2
ORDER BY filed_at, seq LIMIT $3

-- name: move_to
UPDATE messages SET folder = $3,
    filed_at = CASE WHEN folder = $3 THEN filed_at ELSE $4::bigint END
WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))

-- name: delete_many
DELETE FROM messages
WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))
    AND ($3::bigint IS NULL OR (folder IN ('trash', 'spam') AND filed_at < $3))

-- name: keep_markers
INSERT INTO deleted_messages (account, thread, date, deleted_at)
SELECT account, thread, date, $3 FROM (
    SELECT account, id, thread, date, received_at, provider_id, folder, filed_at
    FROM messages
    WHERE account = $1 AND thread IN (
        SELECT thread FROM messages WHERE account = $1
            AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))
    )
    ORDER BY id FOR UPDATE
) locked
WHERE id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))
    AND (received_at IS NOT NULL OR provider_id IS NOT NULL)
    AND ($4::bigint IS NULL OR (folder IN ('trash', 'spam') AND filed_at < $4))

-- name: markers
SELECT date, deleted_at FROM deleted_messages
WHERE account = $1 AND thread = $2 ORDER BY date, deleted_at

-- name: drop_markers
DELETE FROM deleted_messages
WHERE account = $1 AND thread IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))
    AND NOT EXISTS (
        SELECT 1 FROM messages m
        WHERE m.account = $1 AND m.thread = deleted_messages.thread
    )

-- name: purge_markers
DELETE FROM deleted_messages WHERE account = $1

-- name: attachment
SELECT a.message, a.id, a.filename, a.media_type, a.content_id, a.inline,
    a.size, m.raw_key
FROM message_attachments a
JOIN messages m ON m.account = a.account AND m.id = a.message
WHERE a.account = $1 AND a.message = $2 AND a.id = $3

-- name: add_delivered_to
UPDATE messages SET delivered_to = (delivered_to::jsonb || to_jsonb($3::text))::text
WHERE account = $1 AND id = $2 AND NOT EXISTS (
    SELECT 1 FROM jsonb_array_elements_text(delivered_to::jsonb) known
    WHERE lower(known) = lower($3::text)
)

-- name: keep_delivery
INSERT INTO pending_deliveries (account, provider_id, at, delivery)
SELECT id, $2::text, $3::bigint, $4::text FROM accounts WHERE id = $1
ON CONFLICT (account, provider_id) DO UPDATE SET at = excluded.at, delivery = excluded.delivery
WHERE excluded.at >= pending_deliveries.at

-- name: apply_delivery
UPDATE messages SET delivery = (
    SELECT delivery FROM pending_deliveries WHERE account = $1 AND provider_id = $2
), delivery_at = (
    SELECT at FROM pending_deliveries WHERE account = $1 AND provider_id = $2
)
WHERE account = $1 AND provider_id = $2 AND received_at IS NULL AND EXISTS (
    SELECT 1 FROM pending_deliveries p WHERE p.account = $1 AND p.provider_id = $2
        AND (messages.delivery_at IS NULL OR messages.delivery_at <= p.at)
)

-- name: drop_delivery
DELETE FROM pending_deliveries
WHERE account = $1 AND provider_id = $2 AND EXISTS (
    SELECT 1 FROM messages
    WHERE account = $1 AND provider_id = $2 AND received_at IS NULL
)

-- name: purge_deliveries
DELETE FROM pending_deliveries WHERE account = $1

-- name: used
SELECT coalesce(sum(raw_size), 0)::bigint FROM messages WHERE account = $1

-- name: raw_keys
SELECT raw_key FROM messages WHERE account = $1

-- name: purge
DELETE FROM messages WHERE account = $1

-- name: insert_upload
INSERT INTO mail_uploads (account, id, filename, media_type, size, blob_key, parts_id,
    part_size, part_count, used_at)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)

-- name: upload
SELECT filename, media_type, size, blob_key, parts_id, part_size, part_count, completed
FROM mail_uploads WHERE account = $1 AND id = $2

-- name: record_part
INSERT INTO mail_upload_parts (account, upload, number, etag)
VALUES ($1, $2, $3, $4)
ON CONFLICT (account, upload, number) DO UPDATE SET etag = excluded.etag

-- name: parts
SELECT number, etag FROM mail_upload_parts
WHERE account = $1 AND upload = $2 ORDER BY number

-- name: complete_upload
UPDATE mail_uploads SET completed = 1, used_at = $3 WHERE account = $1 AND id = $2

-- name: use_upload
UPDATE mail_uploads SET used_at = $3 WHERE account = $1 AND id = $2

-- name: delete_upload
DELETE FROM mail_uploads WHERE account = $1 AND id = $2
RETURNING blob_key, parts_id

-- name: delete_uploads_before
DELETE FROM mail_uploads WHERE account = $1 AND used_at < $2
RETURNING blob_key, parts_id

-- name: purge_uploads
DELETE FROM mail_uploads WHERE account = $1
RETURNING blob_key, parts_id
