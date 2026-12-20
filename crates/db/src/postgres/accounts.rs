use crate::statements::AccountStatements;

pub const STATEMENTS: AccountStatements = AccountStatements {
    create: "INSERT INTO accounts (id, name, display_name, password_hash, stamp, created_at)
        VALUES ($1, $2, $3, $4, $5, $6)",
    add_codes: "INSERT INTO account_recovery_codes (account, hash)
        SELECT $1::text, column1 FROM (VALUES ($2::bytea), ($3::bytea), ($4::bytea), ($5::bytea), ($6::bytea), ($7::bytea),
            ($8::bytea), ($9::bytea), ($10::bytea), ($11::bytea)) AS codes (column1)",
    list: "SELECT id, name, display_name, deleted, created_at FROM accounts ORDER BY name",
    find: "SELECT id FROM accounts WHERE name = $1",
    state: "SELECT id, deleted FROM accounts WHERE name = $1",
    credentials: "SELECT id, password_hash, deleted, failures, refused_until
        FROM accounts WHERE name = $1",
    count_failure: "UPDATE accounts SET failures = failures + 1 WHERE id = $1 RETURNING failures",
    refuse_until: "UPDATE accounts SET refused_until = $2 WHERE id = $1",
    clear_failures: "UPDATE accounts SET failures = 0, refused_until = NULL WHERE id = $1",
    set_password_with_link: "UPDATE accounts SET password_hash = $2, stamp = $3
        WHERE id = $1 AND EXISTS (
            SELECT 1 FROM account_links WHERE account = $1 AND hash = $4 AND expires_at > $5
        )",
    set_password_with_code: "UPDATE accounts SET password_hash = $2, stamp = $3
        WHERE id = $1 AND EXISTS (
            SELECT 1 FROM account_recovery_codes WHERE account = $1 AND hash = $4
        )",
    clear_codes_after: "DELETE FROM account_recovery_codes
        WHERE account = $1 AND (SELECT stamp FROM accounts WHERE id = $1) = $2",
    add_codes_after: "INSERT INTO account_recovery_codes (account, hash)
        SELECT $1::text, column1 FROM (VALUES ($2::bytea), ($3::bytea), ($4::bytea), ($5::bytea), ($6::bytea), ($7::bytea),
            ($8::bytea), ($9::bytea), ($10::bytea), ($11::bytea)) AS codes (column1)
        WHERE (SELECT stamp FROM accounts WHERE id = $1) = $12",
    consume_link_after: "DELETE FROM account_links
        WHERE account = $1 AND hash = $2 AND (SELECT stamp FROM accounts WHERE id = $1) = $3",
    add_link: "INSERT INTO account_links (account, hash, expires_at)
        SELECT id, $2::bytea, $3::bigint FROM accounts WHERE name = $1 AND deleted = 0",
    delete: "UPDATE accounts SET deleted = 1, stamp = $2
        WHERE name = $1 AND deleted = 0 RETURNING id",
    purge_codes: "DELETE FROM account_recovery_codes WHERE account = $1",
    purge_links: "DELETE FROM account_links WHERE account = $1",
    purge_account: "DELETE FROM accounts WHERE id = $1 AND deleted = 1",
    profile: "SELECT id, name, display_name, avatar, stamp FROM accounts WHERE id = $1",
    set_display_name: "UPDATE accounts SET display_name = $2 WHERE id = $1",
    set_avatar: "UPDATE accounts SET avatar = $2 WHERE id = $1",
};

const _: () = assert!(
    metis_gateway_contract::account::RECOVERY_CODE_COUNT == 10,
    "the recovery code statements bind exactly ten codes"
);
