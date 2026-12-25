-- component: Contacts
CREATE INDEX contact_search ON contacts USING fts (
    search_name, search_email, search_phone, search_organization
)
