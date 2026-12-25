-- component: Mail
CREATE INDEX message_search ON messages USING fts (
    search_from, search_to, search_cc, subject, search_body, search_filenames,
    delivered_to
)
