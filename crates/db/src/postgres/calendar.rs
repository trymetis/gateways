use crate::statements::CalendarStatements;

pub const STATEMENTS: CalendarStatements = CalendarStatements {
    list: "SELECT seq, id, series, original_start, title, description, location, starts, ends,
            status, recurrence, conference, created_at, updated_at, start_key, group_slug, uid,
            sequence, stamped_at
        FROM calendar_events
        WHERE account = $1
            AND ((recurring = 0 AND series IS NULL AND start_key < $3 AND end_key > $2)
                OR (recurring = 1 AND start_key < $3)
                OR (series IS NOT NULL
                    AND ((original_key < $3 + 50400000000 AND original_key >= $2 - 50400000000)
                        OR (start_key < $3 AND end_key > $2))))
            AND (start_key > $4 OR (start_key = $4 AND seq > $5))
        ORDER BY start_key, seq LIMIT $6",
    every: "SELECT seq, id, series, original_start, title, description, location, starts, ends,
            status, recurrence, conference, created_at, updated_at, start_key, group_slug, uid,
            sequence, stamped_at
        FROM calendar_events
        WHERE account = $1 AND seq > $2
            AND ($3 = '' OR coalesce(group_slug, 'primary') = $3)
        ORDER BY seq LIMIT $4",
    get: "SELECT seq, id, series, original_start, title, description, location, starts, ends,
            status, recurrence, conference, created_at, updated_at, start_key, group_slug, uid,
            sequence, stamped_at
        FROM calendar_events WHERE account = $1 AND id = $2",
    attendees: "SELECT event, email, name, optional, response, organizer, response_at
        FROM calendar_attendees WHERE account = $1 AND event = $2 ORDER BY position",
    attendees_of_many: "SELECT event, email, name, optional, response, organizer, response_at
        FROM calendar_attendees
        WHERE account = $1 AND event IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))
        ORDER BY event, position",
    override_of: "SELECT seq, id, series, original_start, title, description, location, starts,
            ends, status, recurrence, conference, created_at, updated_at, start_key, group_slug, uid,
            sequence, stamped_at
        FROM calendar_events WHERE account = $1 AND series = $2 AND original_key = $3",
    overrides: "SELECT series, original_start FROM calendar_events
        WHERE account = $1 AND series IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))",
    with_uid: "SELECT seq, id, series, original_start, title, description, location, starts, ends,
            status, recurrence, conference, created_at, updated_at, start_key, group_slug, uid,
            sequence, stamped_at
        FROM calendar_events WHERE account = $1 AND uid = $2 ORDER BY seq",
    insert: "INSERT INTO calendar_events (account, id, series, original_start, original_key,
            title, description, location, starts, ends, start_key, end_key, status, recurrence,
            recurring, conference, created_at, updated_at, search_attendees, search_organizer,
            group_slug, uid, sequence, stamped_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18,
            $19, $20,
            (SELECT slug FROM calendar_groups WHERE account = $1 AND slug = $21),
            $22, $23, $24)",
    insert_attendee: "INSERT INTO calendar_attendees
            (account, event, position, email, name, optional, response, organizer, response_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    update: "UPDATE calendar_events SET series = $3, original_start = $4, original_key = $5,
            title = $6, description = $7, location = $8, starts = $9, ends = $10,
            start_key = $11, end_key = $12, status = $13, recurrence = $14, recurring = $15,
            conference = $16, created_at = $17, updated_at = $18, search_attendees = $19,
            search_organizer = $20,
            group_slug = (SELECT slug FROM calendar_groups WHERE account = $1 AND slug = $21),
            uid = $22, sequence = $23, stamped_at = $24
        WHERE account = $1 AND id = $2",
    delete_attendees: "DELETE FROM calendar_attendees WHERE account = $1 AND event = $2",
    delete_event: "DELETE FROM calendar_events WHERE account = $1 AND (id = $2 OR series = $2)",
    respond: "UPDATE calendar_attendees SET response = $4, response_at = $5
        WHERE account = $1 AND lower(email) = lower($3) AND (event = $2
            OR (response = 'needs_action' AND event IN (
                SELECT id FROM calendar_events WHERE account = $1 AND series = $2
            )))",
    touch: "UPDATE calendar_events SET updated_at = $3
        WHERE account = $1 AND id = $2 AND EXISTS (
            SELECT 1 FROM calendar_attendees WHERE account = $1 AND event = $2 AND lower(email) = lower($4)
        )",
    move_overrides: "UPDATE calendar_events SET group_slug = (
            SELECT group_slug FROM calendar_events WHERE account = $1 AND id = $2
        )
        WHERE account = $1 AND series = $2",
    groups: "SELECT slug, name, color FROM calendar_groups WHERE account = $1 ORDER BY name, slug",
    group: "SELECT slug, name, color FROM calendar_groups WHERE account = $1 AND slug = $2",
    insert_group: "INSERT INTO calendar_groups (account, slug, name, color)
        VALUES ($1, $2, $3, $4)",
    update_group: "UPDATE calendar_groups SET name = $3, color = $4
        WHERE account = $1 AND slug = $2",
    write_primary: "INSERT INTO calendar_groups (account, slug, name, color)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (account, slug) DO UPDATE SET name = excluded.name, color = excluded.color",
    group_events: "SELECT id FROM calendar_events
        WHERE account = $1 AND group_slug = $2 ORDER BY seq",
    clear_group: "UPDATE calendar_events SET group_slug = NULL, updated_at = $3
        WHERE account = $1 AND group_slug = $2",
    delete_group: "DELETE FROM calendar_groups WHERE account = $1 AND slug = $2",
    purge_groups: "DELETE FROM calendar_groups WHERE account = $1",
    links: "SELECT group_slug, secret FROM calendar_links WHERE account = $1",
    linked: "SELECT account, group_slug FROM calendar_links WHERE secret = $1",
    keep_primary: "INSERT INTO calendar_groups (account, slug, name) VALUES ($1, $2, $3)
        ON CONFLICT (account, slug) DO NOTHING",
    insert_link: "INSERT INTO calendar_links (account, group_slug, secret)
        VALUES ($1, nullif($2, ''), $3)",
    reset_link: "UPDATE calendar_links SET secret = $3
        WHERE account = $1 AND coalesce(group_slug, '') = $2",
    delete_link: "DELETE FROM calendar_links
        WHERE account = $1 AND coalesce(group_slug, '') = $2",
    purge_links: "DELETE FROM calendar_links WHERE account = $1",
    purge: "DELETE FROM calendar_events WHERE account = $1",
};
