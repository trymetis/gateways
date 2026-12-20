use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0010_calendar_search",
    Component::Calendar,
    &[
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
    ],
);
