use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0010_calendar_search",
    Component::Calendar,
    &[
        "ALTER TABLE calendar_events
            ADD COLUMN title_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(title, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN description_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(description, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN location_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(location, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN search_attendees_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_attendees, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED,
            ADD COLUMN search_organizer_vector tsvector
                GENERATED ALWAYS AS (to_tsvector('simple', regexp_replace(coalesce(search_organizer, ''), '[^[:alnum:]]+', ' ', 'g'))) STORED",
        "CREATE INDEX calendar_events_title_search ON calendar_events USING gin (title_vector)",
        "CREATE INDEX calendar_events_description_search ON calendar_events USING gin (description_vector)",
        "CREATE INDEX calendar_events_location_search ON calendar_events USING gin (location_vector)",
        "CREATE INDEX calendar_events_search_attendees_search ON calendar_events USING gin (search_attendees_vector)",
        "CREATE INDEX calendar_events_search_organizer_search ON calendar_events USING gin (search_organizer_vector)",
    ],
);
