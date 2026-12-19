# Database

The `db` crate: the `Database` trait a driver implements, the statement sets and the SQLite dialect, `Sql` with its eight `Sql*` views, and migrations. Paths are relative to the repository root.
The crates, how a gateway picks them and the traits it implements with these views are in [architecture.md](architecture.md); the contract those traits serve is in [contract.md](contract.md).

## Code map

| Concern                  | Where                                                                                          |
| ------------------------ | ---------------------------------------------------------------------------------------------- |
| The driver seam          | `crates/db/src/database.rs` → `Database`, `Statement`, `Value`, `Row`, `DatabaseError`          |
| The statement sets       | `crates/db/src/statements.rs` → `Statements`, `VERSIONS`                                       |
| The SQLite dialect       | `crates/db/src/sqlite.rs` → `STATEMENTS`, one file per component under `crates/db/src/sqlite/`, and `sqlite/search.rs` |
| The dialect guard        | `crates/db/src/lib.rs` → `dialect_enabled!`, `DIALECTS`                                        |
| Queries                  | `crates/db/src/sql.rs` → `Sql`, and one module per view: `SqlAccounts`, `SqlOAuth`, `SqlSubscriptions`, `SqlChangeLog`, `SqlMail`, `SqlDrive`, `SqlCalendar`, `SqlContacts` |
| Stored JSON              | `crates/db/src/encode.rs`                                                                      |
| Paging                   | `crates/db/src/cursor.rs`                                                                      |
| Migrations               | `crates/db/src/migrate.rs` → `Component`, `Sql::migrate`, `Sql::ready`                         |
| Drivers                  | `crates/db-sqlite`, `crates/db-libsql`, `crates/db-d1`                                         |

## Rules

- **`db` is the database and its queries, nothing else.** It depends on `contract` only, holds no clock, randomness or crypto, and takes every id, time, hash, stamp and blob key as an argument.
- **A gateway keeps one `Sql`, and each `Sql*` is a view borrowed from it that holds one component's queries.** No view implements a `contract` trait; a gateway calls them inside its own trait implementations, and `accounts`' `LocalAccounts` calls `SqlAccounts`.
- **A view returns `contract` types and its component's `contract` error.** A unique or reference violation becomes the component's own variant where one fits, such as `AlreadyExists` or `NameTaken`, and any other database failure becomes `Backend`.
- **`Database` offers `statements`, `query`, `execute` and an atomic `batch` that answers the rows each statement changed, and no interactive transactions.** Every write path is one batch, and a race is settled by a constraint or an `UPDATE … WHERE` inside it.
- **Each dialect's SQL sits behind its own `dialect-<name>` feature, and `db` builds with at most one of them.** `dialect_enabled!` counts the enabled ones and a `const` assert stops a build with two.
  - `db` builds with no dialect, so a crate that only calls `Sql`, such as `accounts`, never names one; the drivers turn their dialect on.
  - Each dialect fills every field of `Statements`, so a missing statement does not compile, and a `const` assert checks each migration list against `VERSIONS`.
  - A driver answers `Database::statements` with `db::dialect::STATEMENTS`, or with a copy built from that `const` with some statements replaced.
  - A replaced statement binds the same parameters in the same order and returns the same columns, because the views read rows by position.
- **`db` writes plain SQL for its dialect and plans around no provider's limits.** What a database refuses is its driver's or its gateway's concern: the Cloudflare gateway moves bodies too large for a D1 row to R2.
- **A list of ids or addresses is one JSON array parameter, read with `json_each`**, so a statement binds the same few parameters however long the list is.
- **Each component creates only its own tables.** A gateway migrating accounts, OAuth and subscriptions gets only those tables.
- **Search uses FTS5 tables with external content, kept in step with their rows by triggers.** A search value is bound as an FTS5 phrase and never written into the SQL text.
- **Raw messages and file bytes live in the blob store; `db` keeps their keys as text.** A delete or purge answers the keys no row uses any more, and the gateway removes those blobs.
- **Times are integer microseconds since the Unix epoch**, so they sort and compare in SQL; a stored time keeps microsecond precision.
- **A nested value no query filters on is stored as JSON text written and read by `crates/db/src/encode.rs`**: address lists, the header block, event times, meeting details and the contact card.
- **Migrations are numbered per component and recorded in `schema_migrations(component, version)`**, with both columns as the primary key.
- **A migration is a list of statements in Rust, never a `.sql` file split on `;`**, because the FTS5 triggers hold `;` inside `BEGIN … END`.
- **A migration runs as one `batch` together with its `schema_migrations` insert**, so it applies whole or not at all.
- **Migrations only go forward, and a migration on `main` is never edited.** A fix is a new migration.
- **When two instances race the same migration, the loser's batch fails and the runner re-reads `schema_migrations`.** It carries on when the version is recorded and returns the error otherwise.
- **The container runs migrations at startup, before it takes traffic; Lambda and the Worker call `Sql::ready` on first use**, which caches success for the life of the `Sql`.
- **SQLite's `ALTER TABLE` only adds, renames and drops columns.** Any other change copies the rows into a new table inside the same batch.
- **`db` has no tests; each driver carries the tests that run `db`'s queries on its database.**

## How it works

- **A query.** A view takes its statement from `Database::statements`, binds its arguments in order, calls the `Database`, and maps the rows to `contract` types; search statements are built by the dialect's search functions from the parsed query.
- **Paging.** A cursor is the last row's sort key and `seq`, hex-encoded and joined with dots, and the next page reads strictly after it.
- **A refresh.** Rotating marks the old token replaced and inserts the new pair only where that mark carries this attempt's new access token, so of two racing refreshes one rotates and the other answers the pair already stored.
- **A new password.** The batch sets the hash and a fresh credential stamp only when the link or code is valid, and every later statement in it runs only where the account now holds that stamp, so the codes and the link change together or not at all.
- **A contact's etag** is its version number, raised by every replace; `If-Match: *` matches any version.
- **A thread** is found by the parsed thread key; a message whose key no stored message shares starts the thread id the gateway passes.

## Deliberate limits

- **Nothing checks `db`'s SQL until a driver's tests run it.**
- **An unreadable cursor answers an empty page**, because no `contract` error names a bad cursor.
- **An all-day event's range check is widened by 14 hours on each side**, because a date has no zone and the range is absolute.
- **Contact groups cannot be created through `contract`**; `db` lists the stored ones and refuses a card naming an unknown group.
