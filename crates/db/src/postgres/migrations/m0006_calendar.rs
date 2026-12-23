use crate::migrate::Component;
use crate::statements::Migration;

pub const MIGRATION: Migration = Migration::new(
    "0006_calendar",
    Component::Calendar,
    &[
        "CREATE TABLE calendar_groups (
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
            slug TEXT NOT NULL,
            name TEXT NOT NULL,
            color TEXT,
            PRIMARY KEY (account, slug)
        )",
        "CREATE TABLE calendar_links (
            secret TEXT PRIMARY KEY,
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
            group_slug TEXT,
            FOREIGN KEY (account, group_slug) REFERENCES calendar_groups (account, slug)
                ON DELETE CASCADE
        )",
        "CREATE UNIQUE INDEX calendar_links_group
            ON calendar_links (account, coalesce(group_slug, ''))",
        "CREATE TABLE calendar_events (
            seq BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
            account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
            id TEXT NOT NULL,
            series TEXT,
            group_slug TEXT,
            original_start TEXT,
            original_key BIGINT,
            title TEXT NOT NULL,
            description TEXT,
            location TEXT,
            starts TEXT NOT NULL,
            ends TEXT NOT NULL,
            start_key BIGINT NOT NULL,
            end_key BIGINT NOT NULL,
            status TEXT NOT NULL,
            recurrence TEXT NOT NULL,
            recurring BIGINT NOT NULL,
            conference TEXT,
            created_at BIGINT NOT NULL,
            updated_at BIGINT NOT NULL,
            search_attendees TEXT NOT NULL,
            search_organizer TEXT NOT NULL,
            uid TEXT NOT NULL,
            sequence BIGINT NOT NULL,
            stamped_at BIGINT,
            UNIQUE (account, id),
            FOREIGN KEY (account, series) REFERENCES calendar_events (account, id),
            FOREIGN KEY (account, group_slug) REFERENCES calendar_groups (account, slug)
        )",
        "CREATE UNIQUE INDEX calendar_events_uid ON calendar_events (account, uid)
            WHERE original_key IS NULL",
        "CREATE UNIQUE INDEX calendar_events_occurrence
            ON calendar_events (account, uid, original_key) WHERE original_key IS NOT NULL",
        "CREATE INDEX calendar_events_start ON calendar_events (account, start_key, seq)",
        "CREATE INDEX calendar_events_series ON calendar_events (account, series, original_key)",
        "CREATE INDEX calendar_events_group ON calendar_events (account, group_slug)",
        "CREATE TABLE calendar_attendees (
            account TEXT NOT NULL,
            event TEXT NOT NULL,
            position BIGINT NOT NULL,
            email TEXT NOT NULL,
            name TEXT,
            optional BIGINT NOT NULL,
            response TEXT NOT NULL,
            organizer BIGINT NOT NULL,
            response_at BIGINT,
            PRIMARY KEY (account, event, position),
            FOREIGN KEY (account, event) REFERENCES calendar_events (account, id) ON DELETE CASCADE
        )",
        "CREATE INDEX calendar_attendees_email ON calendar_attendees (account, event, email)",
    ],
);
