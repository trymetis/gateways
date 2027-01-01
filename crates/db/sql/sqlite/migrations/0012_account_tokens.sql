-- component: OAuth
CREATE TABLE account_tokens (
    id TEXT PRIMARY KEY,
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    token BLOB NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
) STRICT
--
CREATE INDEX account_tokens_account ON account_tokens (account)
--
ALTER TABLE oauth_grants
ADD COLUMN account_token TEXT REFERENCES account_tokens (id) ON DELETE CASCADE
--
CREATE INDEX oauth_grants_account_token ON oauth_grants (account_token)
