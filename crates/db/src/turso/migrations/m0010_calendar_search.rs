use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0010_calendar_search",
    Component::Calendar,
    &["CREATE INDEX calendar_search ON calendar_events USING fts (
            title, description, location, search_attendees, search_organizer
        )"],
);
