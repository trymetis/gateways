-- component: Calendar
CREATE INDEX calendar_search ON calendar_events USING fts (
    title, description, location, search_attendees, search_organizer
)
