use crate::statements::{CalendarStatements, Migration};

pub const EVENT_COLUMNS: &str = "seq, id, series, original_start, title, description, location,
    starts, ends, status, recurrence, conference, created_at, updated_at, start_key";

pub const IN_RANGE: &str = "((recurring = 0 AND series IS NULL AND start_key < ? AND end_key > ?)
    OR (recurring = 1 AND start_key < ?)
    OR (series IS NOT NULL AND ((original_key < ? + 50400000000 AND original_key >= ? - 50400000000)
        OR (start_key < ? AND end_key > ?))))";

pub const MIGRATIONS: &[Migration] = &[&[
    "CREATE TABLE calendar_events (
        seq INTEGER PRIMARY KEY,
        account TEXT NOT NULL,
        id TEXT NOT NULL,
        series TEXT,
        original_start TEXT,
        original_key INTEGER,
        title TEXT NOT NULL,
        description TEXT,
        location TEXT,
        starts TEXT NOT NULL,
        ends TEXT NOT NULL,
        start_key INTEGER NOT NULL,
        end_key INTEGER NOT NULL,
        status TEXT NOT NULL,
        recurrence TEXT NOT NULL,
        recurring INTEGER NOT NULL,
        conference TEXT,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        search_attendees TEXT NOT NULL,
        search_organizer TEXT NOT NULL,
        UNIQUE (account, id)
    ) STRICT",
    "CREATE INDEX calendar_events_start ON calendar_events (account, start_key, seq)",
    "CREATE INDEX calendar_events_series ON calendar_events (account, series, original_key)",
    "CREATE TABLE calendar_attendees (
        account TEXT NOT NULL,
        event TEXT NOT NULL,
        position INTEGER NOT NULL,
        email TEXT NOT NULL,
        name TEXT,
        optional INTEGER NOT NULL,
        response TEXT NOT NULL,
        organizer INTEGER NOT NULL,
        PRIMARY KEY (account, event, position)
    ) STRICT",
    "CREATE INDEX calendar_attendees_email ON calendar_attendees (account, event, email)",
    "CREATE VIRTUAL TABLE calendar_search USING fts5(
        title, description, location, search_attendees, search_organizer,
        content = 'calendar_events', content_rowid = 'seq'
    )",
    "CREATE TRIGGER calendar_events_search_insert AFTER INSERT ON calendar_events BEGIN
        INSERT INTO calendar_search
            (rowid, title, description, location, search_attendees, search_organizer)
            VALUES (new.seq, new.title, new.description, new.location, new.search_attendees,
                new.search_organizer);
    END",
    "CREATE TRIGGER calendar_events_search_delete AFTER DELETE ON calendar_events BEGIN
        INSERT INTO calendar_search
            (calendar_search, rowid, title, description, location, search_attendees,
                search_organizer)
            VALUES ('delete', old.seq, old.title, old.description, old.location,
                old.search_attendees, old.search_organizer);
    END",
    "CREATE TRIGGER calendar_events_search_update AFTER UPDATE OF
        title, description, location, search_attendees, search_organizer ON calendar_events
    BEGIN
        INSERT INTO calendar_search
            (calendar_search, rowid, title, description, location, search_attendees,
                search_organizer)
            VALUES ('delete', old.seq, old.title, old.description, old.location,
                old.search_attendees, old.search_organizer);
        INSERT INTO calendar_search
            (rowid, title, description, location, search_attendees, search_organizer)
            VALUES (new.seq, new.title, new.description, new.location, new.search_attendees,
                new.search_organizer);
    END",
]];

pub const STATEMENTS: CalendarStatements = CalendarStatements {
    list: "SELECT seq, id, series, original_start, title, description, location, starts, ends,
            status, recurrence, conference, created_at, updated_at, start_key
        FROM calendar_events
        WHERE account = ?1
            AND ((recurring = 0 AND series IS NULL AND start_key < ?3 AND end_key > ?2)
                OR (recurring = 1 AND start_key < ?3)
                OR (series IS NOT NULL
                    AND ((original_key < ?3 + 50400000000 AND original_key >= ?2 - 50400000000)
                        OR (start_key < ?3 AND end_key > ?2))))
            AND (start_key > ?4 OR (start_key = ?4 AND seq > ?5))
        ORDER BY start_key, seq LIMIT ?6",
    get: "SELECT seq, id, series, original_start, title, description, location, starts, ends,
            status, recurrence, conference, created_at, updated_at, start_key
        FROM calendar_events WHERE account = ?1 AND id = ?2",
    attendees: "SELECT event, email, name, optional, response, organizer
        FROM calendar_attendees WHERE account = ?1 AND event = ?2 ORDER BY position",
    attendees_of_many: "SELECT event, email, name, optional, response, organizer
        FROM calendar_attendees
        WHERE account = ?1 AND event IN (SELECT value FROM json_each(?2))
        ORDER BY event, position",
    override_of: "SELECT seq, id, series, original_start, title, description, location, starts,
            ends, status, recurrence, conference, created_at, updated_at, start_key
        FROM calendar_events WHERE account = ?1 AND series = ?2 AND original_start = ?3",
    insert: "INSERT INTO calendar_events (account, id, series, original_start, original_key,
            title, description, location, starts, ends, start_key, end_key, status, recurrence,
            recurring, conference, created_at, updated_at, search_attendees, search_organizer)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
            ?19, ?20)",
    insert_attendee: "INSERT INTO calendar_attendees
            (account, event, position, email, name, optional, response, organizer)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    update: "UPDATE calendar_events SET series = ?3, original_start = ?4, original_key = ?5,
            title = ?6, description = ?7, location = ?8, starts = ?9, ends = ?10,
            start_key = ?11, end_key = ?12, status = ?13, recurrence = ?14, recurring = ?15,
            conference = ?16, created_at = ?17, updated_at = ?18, search_attendees = ?19,
            search_organizer = ?20
        WHERE account = ?1 AND id = ?2",
    delete_attendees: "DELETE FROM calendar_attendees WHERE account = ?1 AND event = ?2",
    delete_series_attendees: "DELETE FROM calendar_attendees
        WHERE account = ?1 AND event IN (
            SELECT id FROM calendar_events WHERE account = ?1 AND (id = ?2 OR series = ?2)
        )",
    delete_series: "DELETE FROM calendar_events
        WHERE account = ?1 AND (id = ?2 OR series = ?2)",
    respond: "UPDATE calendar_attendees SET response = ?4
        WHERE account = ?1 AND event = ?2 AND email = ?3",
    touch: "UPDATE calendar_events SET updated_at = ?3
        WHERE account = ?1 AND id = ?2 AND EXISTS (
            SELECT 1 FROM calendar_attendees WHERE account = ?1 AND event = ?2 AND email = ?4
        )",
    purge_attendees: "DELETE FROM calendar_attendees WHERE account = ?1",
    purge: "DELETE FROM calendar_events WHERE account = ?1",
};
