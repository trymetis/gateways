use crate::statements::ContactStatements;

pub const STATEMENTS: ContactStatements = ContactStatements {
    list: "SELECT seq, id, version, display_name, card, updated_at FROM contacts
        WHERE account = $1 AND (display_name > $2 OR (display_name = $2 AND seq > $3))
        ORDER BY display_name, seq LIMIT $4",
    get: "SELECT seq, id, version, display_name, card, updated_at FROM contacts
        WHERE account = $1 AND id = $2",
    group_exists: "SELECT count(*) FROM contact_groups
        WHERE account = $1 AND id IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))",
    insert: "INSERT INTO contacts (account, id, version, display_name, card, updated_at,
            search_name, search_email, search_phone, search_organization)
        VALUES ($1, $2, 1, $3, $4, $5, $6, $7, $8, $9)",
    insert_email: "INSERT INTO contact_emails (account, contact, address)
        SELECT $1::text, $2::text, $3::text
        WHERE (SELECT version FROM contacts WHERE account = $1 AND id = $2) = $4
        ON CONFLICT DO NOTHING",
    insert_member: "INSERT INTO contact_group_members (account, contact, group_id)
        SELECT $1::text, $2::text, $3::text
        WHERE (SELECT version FROM contacts WHERE account = $1 AND id = $2) = $4
        ON CONFLICT DO NOTHING",
    replace: "UPDATE contacts SET version = version + 1, display_name = $3, card = $4,
            updated_at = $5, search_name = $6, search_email = $7, search_phone = $8,
            search_organization = $9
        WHERE account = $1 AND id = $2 AND version = $10",
    delete_emails: "DELETE FROM contact_emails
        WHERE account = $1 AND contact = $2
            AND coalesce((SELECT version FROM contacts WHERE account = $1 AND id = $2), 0) = $3",
    delete_members: "DELETE FROM contact_group_members
        WHERE account = $1 AND contact = $2
            AND coalesce((SELECT version FROM contacts WHERE account = $1 AND id = $2), 0) = $3",
    delete: "DELETE FROM contacts WHERE account = $1 AND id = $2 AND version = $3",
    lookup: "SELECT seq, id, version, display_name, card, updated_at FROM contacts
        WHERE account = $1 AND id IN (
            SELECT contact FROM contact_emails
            WHERE account = $1 AND address IN (SELECT value FROM jsonb_array_elements_text($2::text::jsonb))
        )
        ORDER BY display_name, seq",
    groups: "SELECT id, name FROM contact_groups WHERE account = $1 ORDER BY name, id",
    insert_group: "INSERT INTO contact_groups (account, id, name) VALUES ($1, $2, $3)",
    rename_group: "UPDATE contact_groups SET name = $3 WHERE account = $1 AND id = $2",
    members: "SELECT contact FROM contact_group_members
        WHERE account = $1 AND group_id = $2 ORDER BY contact",
    leave_group: "UPDATE contacts SET version = version + 1, updated_at = $3,
            card = jsonb_set(card::jsonb, '{groups}', (card::jsonb -> 'groups') - $2::text)::text
        WHERE account = $1 AND id IN (
            SELECT contact FROM contact_group_members WHERE account = $1 AND group_id = $2
        )",
    clear_group: "DELETE FROM contact_group_members WHERE account = $1 AND group_id = $2",
    delete_group: "DELETE FROM contact_groups WHERE account = $1 AND id = $2",
    purge_emails: "DELETE FROM contact_emails WHERE account = $1",
    purge_members: "DELETE FROM contact_group_members WHERE account = $1",
    purge_groups: "DELETE FROM contact_groups WHERE account = $1",
    purge: "DELETE FROM contacts WHERE account = $1",
};
