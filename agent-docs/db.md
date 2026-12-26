# Database

The `db` crate: the `Database` trait a driver implements, the statement sets and the SQLite, Turso and Postgres dialects, `Sql` with its eight `Sql*` views, and migrations. Paths are relative to the repository root.
The crates, how a gateway picks them and the traits it implements with these views are in [architecture.md](architecture.md); the contract those traits serve is in [contract.md](contract.md).

## Code map

| Concern                  | Where                                                                                          |
| ------------------------ | ---------------------------------------------------------------------------------------------- |
| The driver seam          | `crates/db/src/database.rs` → `Database`, `Statement`, `Value`, `Row`, `DatabaseError`          |
| The statement sets       | `crates/db/src/statements.rs` → `Statements`; the SQL is in `crates/db/sql/`, one folder per dialect, read by `crates/macros/src/statements.rs` |
| The SQLite dialect       | `crates/db/src/sqlite.rs` → `STATEMENTS`, over `crates/db/sql/sqlite/`                          |
| The Turso dialect        | `crates/db/src/turso.rs` → `STATEMENTS`, over `crates/db/sql/sqlite/` and `crates/db/sql/turso/` |
| The Postgres dialect     | `crates/db/src/postgres.rs` → `STATEMENTS`, over `crates/db/sql/postgres/`                      |
| Search                   | `crates/db/src/search.rs` → `Search`, `Condition`; each dialect's `search.rs` → `render`        |
| Queries                  | `crates/db/src/sql.rs` → `Sql`, and one module per view: `SqlAccounts`, `SqlOAuth`, `SqlSubscriptions`, `SqlChangeLog`, `SqlMail`, `SqlDrive`, `SqlCalendar`, `SqlContacts` |
| Reading a row            | `crates/db/src/database.rs` → `Row::parsed`, `Row::json` and their `optional_` forms           |
| Paging                   | `crates/db/src/cursor.rs`                                                                      |
| Migrations               | `crates/db/src/statements.rs` → `Migration`; `crates/db/src/migrate.rs` → `Component`, `Sql::migrate`, `Sql::ready`, `MigrateError` |
| Drivers                  | `crates/db-sqlite` → `SqliteDatabase`, `crates/db-libsql` → `LibsqlDatabase`, `crates/db-d1` → `D1`, `crates/db-turso` → `TursoDatabase`, `crates/db-postgres` → `PostgresDatabase` |

## Rules

- **`db` is the database and its queries, nothing else.** It depends on `contract` only, holds no clock, randomness or crypto, and takes every id, time, hash, stamp and blob key as an argument.
- **A gateway keeps one `Sql`, and each `Sql*` is a view borrowed from it that holds one component's queries.** No view implements a `contract` trait; `stores` calls them inside its trait implementations.
- **A view returns `contract` types and its component's `contract` error.** A unique or reference violation becomes the component's own variant where one fits, such as `AlreadyExists` or `NameTaken`, and any other database failure becomes `Backend`.
- **A column naming one row of one table is a foreign key, and every driver enforces them.** libSQL, D1 and Postgres enforce by default; `db-sqlite` sets `PRAGMA foreign_keys` on its writer and `db-turso` on each connection.
  - A row that belongs to one parent goes with it by `ON DELETE CASCADE`: an account's codes, links, grants, subscriptions, changes, groups and events, a grant's tokens, a message's attachments, an event's attendees.
  - `messages`, `drive_files`, `drive_entries` and `drive_uploads` do not cascade from the account or a folder, because their blobs are removed by key; a delete that would lose a key is refused.
  - `changes.item` and the columns beside it are plain text, because a change outlives its item; `subscriptions.location` is too, because it holds a mail folder, a drive entry or a calendar group.
  - A series' changed occurrences do not cascade, because Turso refuses a cascade into the FTS-indexed table being deleted from; one statement deletes the series with them.
  - `calendar_links.group_slug` is `NULL` for the whole calendar, and a link for `primary` first writes that group's row, so the reference holds.
  - A calendar event's group does not cascade, because deleting a group returns its events to `primary` first.
  - A root drive entry's `parent` is `NULL`, so its unique name index is on `coalesce(parent, '')`, and the statements read and bind the root as `''`.
  - A trashed entry's `parent` is `NULL` too, so its folder can be deleted without it. `trashed_from` keeps the folder's id without a reference, and `trashed_path` the names above it; what it holds keeps its `parent` and shares its `trashed_at`.
  - Emptying old trash deletes only rows that are still in the trash and old enough inside its own batch, then asks what is left, so an entry or message taken out meanwhile keeps its row and its blob.
  - A blob key belongs to one `drive_files` row, so two requests completing one upload cannot store the file twice.
- **A component is migrated together with the ones its tables reference**: every component needs `Accounts`, and `Subscriptions` needs `OAuth`.
- **An account's purge runs each resource's purge before the account row is deleted**, so its blobs are listed while their rows exist.
- **`DatabaseError::Unique` is a repeated key, and `DatabaseError::Reference` a missing parent or a row still referenced**; any other constraint is `Backend`, because it is a fault in the gateway.
- **`Database` offers `statements`, `query`, `execute` and an atomic `batch` that answers the rows each statement changed, and no interactive transactions.** Every write path is one batch, and a race is settled by a constraint or an `UPDATE … WHERE` inside it.
- **`db` compiles every dialect with no features, and each driver names the dialect its database speaks**, because a workspace build turns on every driver's feature at once.
  - `db-sqlite`, `db-libsql` and `db-d1` speak SQLite, `db-turso` Turso and `db-postgres` Postgres.
  - A driver may replace statements in a copy of its dialect's `STATEMENTS`; a replaced statement binds the same parameters in the same order and returns the same columns, because the views read rows by position.
- **SQL lives in `crates/db/sql/`, and Rust never lists its files or statements.** A file is a field of `Statements`, and each `-- name: …` marker in it a field of that field.
  - `#[statement_fields]` declares the fields and `statements!` fills them for one dialect. A statement, file or migration only one of SQLite and Postgres has fails the build.
  - `statements!` takes folders in order, and a file replaces the one of the same name in an earlier folder, so Turso reads SQLite's folder and then its own.
  - A line starting with `--` is a marker, so a comment inside a statement is indented.
  - `crates/db/build.rs` has Cargo watch `sql/`, because a macro cannot, and an added file would be missed.
- **A search is planned once and rendered by each dialect.** `crates/db/src/search.rs` says what a query means and holds no SQL, so a dialect with other syntax writes only its own renderer.
  - Turso renders through SQLite's renderer with its own text clause, because both speak SQLite and only the full-text search differs.
- **Turso has its own search because its engine has no FTS5**; its other statements and its table migrations are SQLite's.
- **A Turso file never switches to MVCC**, because Turso refuses its FTS index under MVCC.
- **Postgres search splits text on every run of non-alphanumeric characters, on the indexed side and the query side**, so an address matches its parts as it does in FTS5; a change to search keeps the three dialects matching the same words.
- **A Postgres batch runs at `READ COMMITTED`**, which is enough because an `UPDATE … WHERE` re-checks its condition on the row it waited for.
- **`db-libsql` reaches libSQL through `turso_serverless`, which speaks the same protocol, and never through the libsql crate**, whose TLS stack is pinned to releases with open advisories.
- **`db` writes plain SQL for its dialect and plans around no provider's limits.** What a database refuses is its driver's or its gateway's concern: the Cloudflare gateway moves bodies too large for a D1 row to R2.
- **A list of ids or addresses is one JSON array parameter**, so a statement binds the same few parameters however long the list is.
- **In every dialect a search value is bound as a parameter and never written into the SQL text.**
- **Raw messages and file bytes live in the blob store; `db` keeps their keys as text.** A delete or purge answers the keys no row uses any more, and the gateway removes those blobs.
- **Times are integer microseconds since the Unix epoch**, so they sort and compare in SQL; a stored time keeps microsecond precision.
- **A nested value no query filters on is stored as the JSON its `contract` type writes, and read back with `Row::json`**: address lists, the header block, event times, meeting details and the contact card.
  - A change to such a type's JSON changes both the API and what the database holds.
- **Each dialect has one ordered migration list, and each migration names its `Component`**, so a gateway creates only the tables of the components it serves.
- **A migration number means the same change in every dialect.**
- **A component's search is its own migration, after its tables**, so the dialects that share tables share those migrations.
- **A database holding a migration this release does not ship is refused**, because the older code would query a schema it does not know; a release cannot run on a database a newer release migrated.
- **A migration is a file in its dialect's `migrations/`, and the file name is its id**: four digits counting from `0000` without a gap, an underscore and a name.
  - Its first line is `-- component: …` with a `Component` variant, and a lone `--` line separates its statements, never a `;`, because the FTS5 triggers hold `;` inside `BEGIN … END`.
- **A migration runs as one `batch` together with its `schema_migration` insert**, so it applies whole or not at all.
- **Migrations only go forward.**
- **When two instances race the same migration, the loser's batch fails and the runner re-reads `schema_migration`.** It carries on when the id is recorded and returns the error otherwise.
- **The container and Lambda migrate at startup, before the first event; the Worker migrates on an isolate's first event**, because its bindings exist only within one.
- **SQLite's `ALTER TABLE` only adds, renames and drops columns.** Any other change copies the rows into a new table inside the same batch.

## How it works

- **A query.** A view takes its statement from `Database::statements`, binds its arguments in order, calls the `Database`, and maps the rows to `contract` types; a search is planned from the parsed query by `crates/db/src/search.rs` and turned into SQL by the dialect's `render`.
- **Paging.** A cursor is the last row's sort key and `seq`, hex-encoded and joined with dots, and the next page reads strictly after it.
- **A refresh.** Rotating marks the old token replaced and inserts the new pair only where that mark carries this attempt's new access token, so of two racing refreshes one rotates and the other answers the pair already stored.
- **A new password.** The batch sets the hash and a fresh credential stamp only when the link or code is valid, and every later statement in it runs only where the account now holds that stamp, so the codes and the link change together or not at all.
- **A contact's etag** is its version number, raised by every replace; `If-Match: *` matches any version.
- **A thread** is found by the parsed thread key; a message whose key no stored message shares starts the thread id the gateway passes.
  - The batch that writes a message then moves it to the thread of the first other message with its key, so two that arrive together share one.
  - On Postgres the first write also locks the account's row, so the second of two batches reads what the first committed; the other databases run one write at a time.

## Deliberate limits

- **Unit tests run only SQLite's SQL**, through the tests of `crates/stores`.
- **`db-d1`, `db-libsql` and `db-turso` tell `Unique` and `Reference` apart by the error's text** in `DatabaseError::from_sqlite_text`, because their clients report no code for it.
- **A folder delete that meets a file added to it at the same moment fails whole as `Backend`**, and the same request succeeds when repeated.
- **No driver serves Turso Cloud's Turso-engine databases**: they run under MVCC, which refuses FTS indexes, so their search components cannot migrate. Turso Cloud's libSQL databases use `db-libsql`.
- **`db-turso` pins `turso` 0.9.0-pre.10, a pre-release**, because 0.8.4's FTS does not compile on stable Rust, and Turso's FTS index sits behind an experimental flag.
- **`db-d1` binds and reads integers as JS numbers**, so it refuses an integer more than 2^53 from zero; a microsecond time stays within that until about the year 2255.
- **An unreadable cursor answers an empty page**, because no `contract` error names a bad cursor.
- **An all-day event's range check is widened by 14 hours on each side**, because a date has no zone and the range is absolute.
