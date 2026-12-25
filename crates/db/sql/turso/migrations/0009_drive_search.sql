-- component: Drive
CREATE INDEX drive_search ON drive_entries USING fts (name, media_type)
