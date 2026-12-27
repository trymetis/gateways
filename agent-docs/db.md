# Database

The `db` crate: the `Database` trait a driver implements, the SQL for three dialects, the views that run it, and migrations. Paths are relative to the repository root.
The traits these views serve are in [architecture.md](architecture.md), and the contract behind them in [contract.md](contract.md).

## Code map

| Concern | Where |
| --- | --- |
| What a driver implements | `crates/db/src/database.rs` → `Database` |
| The SQL | `crates/db/sql/`, one folder per dialect; `crates/db/src/statements.rs` → `Statements` |
| The dialects | `crates/db/src/{sqlite,turso,postgres}.rs` → `STATEMENTS` |
| Queries | `crates/db/src/sql.rs` → `Sql`, and one module per `Sql*` view |
| Search | `crates/db/src/search.rs` → `Search`; each dialect's `search.rs` → `render` |
| Migrations | `crates/db/src/migrate.rs` → `Component`, `Sql::migrate`, `Sql::ready` |
| Drivers | `crates/db-{sqlite,libsql,d1,turso,postgres}` |

## How it works

- **A query.** A view takes a statement from its driver's dialect, binds the arguments in order, and maps the rows to `contract` types by position.
- **A write is one atomic `batch`; there are no interactive transactions**, because D1 has none. A race is settled inside the batch, by a constraint or an `UPDATE … WHERE`.
  - A refresh inserts the new tokens only where its own mark on the old token stands, so of two racing refreshes one rotates and the other answers the pair already stored.
  - Completing an upload holds its row and stores the file only while that row is there, so an upload cancelled at the same moment never leaves a file without its bytes. Trashing a folder ends the uploads into it, and frees the bytes of only those that did not complete meanwhile.
  - A new password sets a fresh credential stamp only when the link or code is valid, and every later statement runs only where that stamp is, so all of it happens or none.
- **A page** starts strictly after its cursor, which is the last row's sort key and `seq`.
- **A thread** is found by its key. Two messages that arrive together each start one, so the batch then moves its message to the thread of the first other message with that key; on Postgres it first locks the account's row, so the second batch sees the first.

## Rules

### What belongs here

- **`db` is queries and nothing else.** It holds no clock, randomness or crypto: every id, time, hash and blob key is an argument, and `stores` supplies them.
- **Raw messages and files live in the blob store, and `db` keeps their keys.** A delete or purge answers the keys no row uses any more, for the caller to remove.
- **A unique or reference violation becomes the component's own error where one fits, and every other failure is `Backend`**, because it is a fault in the gateway.
- **`db` plans around no provider's limits.** Those belong to the driver or the gateway, as moving bodies too large for a D1 row to R2 does.
- **Times are integer microseconds, and a list of ids is one JSON array parameter.** A value no query filters on is stored as the JSON its `contract` type writes, so changing that JSON changes stored data too.
- **A search value is bound as a parameter, never written into the SQL.**

### Foreign keys

- **Every column naming one row of one table is a foreign key, and a row with one parent goes with it by `ON DELETE CASCADE`.** The exceptions each have a reason:
  - Messages and drive rows do not cascade, because their blobs are removed by key and a cascade would lose the keys. An account's purge therefore runs each resource's purge first.
  - `changes` and `subscriptions.location` are plain text, because a change outlives its item and a location names different tables.
  - A series' changed occurrences do not cascade, because Turso refuses a cascade into a table with a full-text index.
- **A drive entry at the root has a `NULL` parent, read and bound as `''`**, because a unique index treats every `NULL` as different.
- **A trashed entry's parent is `NULL` too**, so its old folder can be deleted; `trashed_from` and `trashed_path` say where it was.

### Dialects and SQL files

- **`db` compiles every dialect with no features, and a driver names the one its database speaks**, because a workspace build turns every driver on at once.
- **SQL lives in `crates/db/sql/` and Rust never lists it.** Each `-- name: …` line starts a statement, so a comment inside one is indented. A statement only one of SQLite and Postgres has fails the build.
- **Turso reads SQLite's folder and then its own**, where a file of the same name wins. Only its search differs, because its engine has no FTS5.
- **`crates/db/src/search.rs` plans what a query means, and a dialect only renders it.** A change to search keeps the three matching the same words: Postgres splits text on every non-alphanumeric character, as FTS5 does.
- **A Turso file never switches to MVCC**, because Turso refuses its full-text index there.
- **`db-libsql` goes through `turso_serverless`**, which speaks the same protocol, because the libsql crate pins a TLS stack with open advisories.

### Migrations

- **Each dialect has one ordered list, and a number means the same change in every dialect.** Migrations only go forward.
- **A migration names its `Component`**, so a gateway creates only the tables it serves; a component comes with the ones its tables reference. A component's search is a migration of its own.
- **Statements in a migration are separated by a lone `--` line, never a `;`**, because an FTS5 trigger holds `;` in its body.
- **A migration and its record are one batch.** When two instances race, the loser's batch fails, and it carries on if the record is there.
- **A database holding a migration this release does not ship is refused**, because older code would query a schema it does not know.
- **SQLite's `ALTER TABLE` only adds, renames and drops columns.** Any other change copies the rows into a new table in the same batch.

## Deliberate limits

- **Unit tests run only SQLite's SQL**, through the tests of `crates/stores`.
- **`db-d1`, `db-libsql` and `db-turso` tell violations apart by the error's text**, because their clients report no code.
- **A folder delete that meets a file added to it at the same moment fails whole**, and succeeds when repeated.
- **No driver serves Turso Cloud's Turso-engine databases**, which run under MVCC. Its libSQL databases use `db-libsql`.
- **`db-turso` pins a pre-release of `turso`**, because 0.8.4's full-text search does not compile on stable Rust.
- **`db-d1` refuses an integer more than 2^53 from zero**, because it binds JS numbers; a time stays within that until about 2255.
- **An unreadable cursor answers an empty page**, because no `contract` error names a bad cursor.
- **An all-day event's range check is widened by 14 hours on each side**, because a date has no zone and the range is absolute.
