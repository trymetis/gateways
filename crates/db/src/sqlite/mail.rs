use crate::statements::{MailStatements, Migration};

pub const SUMMARY_COLUMNS: &str = "seq, id, thread, folder, sender, recipients, subject, snippet, date, read, starred, has_attachments";

pub const MIGRATIONS: &[Migration] = &[&[
    "CREATE TABLE messages (
        seq INTEGER PRIMARY KEY,
        account TEXT NOT NULL,
        id TEXT NOT NULL,
        thread TEXT NOT NULL,
        thread_key TEXT,
        folder TEXT NOT NULL,
        sender TEXT NOT NULL,
        recipients TEXT NOT NULL,
        subject TEXT NOT NULL,
        snippet TEXT NOT NULL,
        date INTEGER NOT NULL,
        read INTEGER NOT NULL,
        starred INTEGER NOT NULL,
        has_attachments INTEGER NOT NULL,
        copied TEXT NOT NULL,
        blind TEXT NOT NULL,
        reply_to TEXT NOT NULL,
        html TEXT,
        text TEXT,
        in_reply_to TEXT,
        refs TEXT NOT NULL,
        received_at INTEGER,
        message_id_header TEXT,
        unsubscribe TEXT,
        delivery TEXT,
        header_block TEXT NOT NULL,
        raw_key TEXT NOT NULL,
        provider_id TEXT,
        search_from TEXT NOT NULL,
        search_to TEXT NOT NULL,
        search_cc TEXT NOT NULL,
        search_body TEXT NOT NULL,
        search_filenames TEXT NOT NULL,
        UNIQUE (account, id)
    ) STRICT",
    "CREATE INDEX messages_folder ON messages (account, folder, date, seq)",
    "CREATE INDEX messages_thread ON messages (account, thread)",
    "CREATE INDEX messages_thread_key ON messages (account, thread_key)",
    "CREATE INDEX messages_message_id ON messages (account, message_id_header)",
    "CREATE INDEX messages_provider_id ON messages (account, provider_id)",
    "CREATE TABLE message_attachments (
        account TEXT NOT NULL,
        message TEXT NOT NULL,
        id TEXT NOT NULL,
        position INTEGER NOT NULL,
        filename TEXT,
        media_type TEXT NOT NULL,
        content_id TEXT,
        inline INTEGER NOT NULL,
        size INTEGER NOT NULL,
        PRIMARY KEY (account, message, id)
    ) STRICT",
    "CREATE VIRTUAL TABLE message_search USING fts5(
        search_from, search_to, search_cc, subject, search_body, search_filenames,
        content = 'messages', content_rowid = 'seq'
    )",
    "CREATE TRIGGER messages_search_insert AFTER INSERT ON messages BEGIN
        INSERT INTO message_search
            (rowid, search_from, search_to, search_cc, subject, search_body, search_filenames)
            VALUES (new.seq, new.search_from, new.search_to, new.search_cc, new.subject,
                new.search_body, new.search_filenames);
    END",
    "CREATE TRIGGER messages_search_delete AFTER DELETE ON messages BEGIN
        INSERT INTO message_search
            (message_search, rowid, search_from, search_to, search_cc, subject, search_body,
                search_filenames)
            VALUES ('delete', old.seq, old.search_from, old.search_to, old.search_cc,
                old.subject, old.search_body, old.search_filenames);
    END",
    "CREATE TRIGGER messages_search_update AFTER UPDATE OF
        search_from, search_to, search_cc, subject, search_body, search_filenames ON messages
    BEGIN
        INSERT INTO message_search
            (message_search, rowid, search_from, search_to, search_cc, subject, search_body,
                search_filenames)
            VALUES ('delete', old.seq, old.search_from, old.search_to, old.search_cc,
                old.subject, old.search_body, old.search_filenames);
        INSERT INTO message_search
            (rowid, search_from, search_to, search_cc, subject, search_body, search_filenames)
            VALUES (new.seq, new.search_from, new.search_to, new.search_cc, new.subject,
                new.search_body, new.search_filenames);
    END",
]];

pub const STATEMENTS: MailStatements = MailStatements {
    list: "SELECT seq, id, thread, folder, sender, recipients, subject, snippet, date, read,
            starred, has_attachments
        FROM messages
        WHERE account = ?1 AND folder = ?2 AND (date < ?3 OR (date = ?3 AND seq < ?4))
        ORDER BY date DESC, seq DESC LIMIT ?5",
    ids: "SELECT seq, id, date FROM messages
        WHERE account = ?1 AND folder = ?2 AND (date < ?3 OR (date = ?3 AND seq < ?4))
        ORDER BY date DESC, seq DESC LIMIT ?5",
    get: "SELECT seq, id, thread, folder, sender, recipients, subject, snippet, date, read,
            starred, has_attachments, copied, blind, reply_to, html, text, in_reply_to, refs,
            received_at, message_id_header, unsubscribe, delivery
        FROM messages WHERE account = ?1 AND id = ?2",
    thread_page: "SELECT thread, max(date) AS latest, max(seq) AS last FROM messages
        WHERE account = ?1 AND folder = ?2
        GROUP BY thread
        HAVING latest < ?3 OR (latest = ?3 AND last < ?4)
        ORDER BY latest DESC, last DESC LIMIT ?5",
    thread_summaries: "SELECT seq, id, thread, folder, sender, recipients, subject, snippet, date,
            read, starred, has_attachments
        FROM messages
        WHERE account = ?1 AND thread IN (SELECT value FROM json_each(?2))
        ORDER BY date, seq",
    thread_messages: "SELECT seq, id, thread, folder, sender, recipients, subject, snippet, date,
            read, starred, has_attachments, copied, blind, reply_to, html, text, in_reply_to, refs,
            received_at, message_id_header, unsubscribe, delivery
        FROM messages WHERE account = ?1 AND thread = ?2 ORDER BY date, seq",
    attachments: "SELECT message, id, filename, media_type, content_id, inline, size
        FROM message_attachments WHERE account = ?1 AND message = ?2 ORDER BY position",
    attachments_of_many: "SELECT message, id, filename, media_type, content_id, inline, size
        FROM message_attachments
        WHERE account = ?1 AND message IN (SELECT value FROM json_each(?2))
        ORDER BY message, position",
    thread_of_key: "SELECT thread FROM messages WHERE account = ?1 AND thread_key = ?2
        ORDER BY seq LIMIT 1",
    find_by_message_id: "SELECT id FROM messages WHERE account = ?1 AND message_id_header = ?2
        ORDER BY seq LIMIT 1",
    find_by_provider_id: "SELECT id FROM messages WHERE account = ?1 AND provider_id = ?2
        ORDER BY seq LIMIT 1",
    header_block: "SELECT header_block FROM messages WHERE account = ?1 AND id = ?2",
    insert: "INSERT INTO messages (account, id, thread, thread_key, folder, sender, recipients,
            subject, snippet, date, read, starred, has_attachments, copied, blind, reply_to, html,
            text, in_reply_to, refs, received_at, message_id_header, unsubscribe, delivery,
            header_block, raw_key, provider_id, search_from, search_to, search_cc, search_body,
            search_filenames)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
            ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32)",
    insert_attachment: "INSERT INTO message_attachments
            (account, message, id, position, filename, media_type, content_id, inline, size)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    raw_key: "SELECT raw_key, thread FROM messages WHERE account = ?1 AND id = ?2",
    update: "UPDATE messages SET thread = ?3, thread_key = ?4, folder = ?5, sender = ?6,
            recipients = ?7, subject = ?8, snippet = ?9, date = ?10, read = ?11, starred = ?12,
            has_attachments = ?13, copied = ?14, blind = ?15, reply_to = ?16, html = ?17,
            text = ?18, in_reply_to = ?19, refs = ?20, received_at = ?21,
            message_id_header = ?22, unsubscribe = ?23, delivery = ?24, header_block = ?25,
            raw_key = ?26, provider_id = ?27, search_from = ?28, search_to = ?29,
            search_cc = ?30, search_body = ?31, search_filenames = ?32
        WHERE account = ?1 AND id = ?2",
    delete_attachments: "DELETE FROM message_attachments WHERE account = ?1 AND message = ?2",
    set_flags: "UPDATE messages SET read = coalesce(?3, read), starred = coalesce(?4, starred)
        WHERE account = ?1 AND id IN (SELECT value FROM json_each(?2))",
    folders: "SELECT id, folder, raw_key FROM messages
        WHERE account = ?1 AND id IN (SELECT value FROM json_each(?2))",
    move_to: "UPDATE messages SET folder = ?3
        WHERE account = ?1 AND id IN (SELECT value FROM json_each(?2))",
    delete_many_attachments: "DELETE FROM message_attachments
        WHERE account = ?1 AND message IN (SELECT value FROM json_each(?2))",
    delete_many: "DELETE FROM messages
        WHERE account = ?1 AND id IN (SELECT value FROM json_each(?2))",
    attachment: "SELECT a.message, a.id, a.filename, a.media_type, a.content_id, a.inline,
            a.size, m.raw_key
        FROM message_attachments a
        JOIN messages m ON m.account = a.account AND m.id = a.message
        WHERE a.account = ?1 AND a.message = ?2 AND a.id = ?3",
    set_delivery: "UPDATE messages SET delivery = ?3 WHERE account = ?1 AND id = ?2",
    raw_keys: "SELECT raw_key FROM messages WHERE account = ?1",
    purge_attachments: "DELETE FROM message_attachments WHERE account = ?1",
    purge: "DELETE FROM messages WHERE account = ?1",
};
