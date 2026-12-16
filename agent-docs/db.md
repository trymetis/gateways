# Database

The `Database` trait, the `Sql*` structs in `crates/db`, its three drivers, and migrations. Paths are relative to the repository root.
The crates, how a gateway picks them and the traits it implements with these structs are in [architecture.md](architecture.md); the contract those traits serve is in [contract.md](contract.md).

## Code map

| Concern                  | Where                                                                                          |
| ------------------------ | ---------------------------------------------------------------------------------------------- |
| The trait and the SQL    | `crates/db` → `Database`, `SqlMail`, `SqlDrive`, `SqlCalendar`, `SqlContacts`, `SqlAccounts`, `SqlOAuth`, `SqlSubscriptions`, `SqlChangeLog` |
| Migrations               | `crates/db` → the migration runner and each component's migration list                         |
| Drivers                  | `crates/db-sqlite`, `crates/db-libsql`, `crates/db-d1`                                         |

## Rules

- **Each `Sql*` is a plain struct over a `Database` whose functions run one component's SQL; it implements no `contract` trait.** A gateway calls these functions inside its own trait implementations.
- **Every driver runs SQLite's SQL, so each component's SQL is written once, in `db`.** It stays within D1's limits on top of SQLite's, such as bound parameters per statement.
- **`Database` offers `query`, `execute` and an atomic `batch`, and no interactive transactions**, because D1 offers batches only; every write path is one batch.
- **Each `Sql*` component creates only its own tables.** A gateway using `db` only for accounts, OAuth and subscriptions gets only those tables.
- **Search uses FTS5 tables, kept in step with their rows by triggers.**
- **Migrations are numbered per component and recorded in `schema_migrations(component, version)`**, with both columns as the primary key. The components are accounts, OAuth, subscriptions, the change log, mail, drive, calendar and contacts.
- **A migration is a list of statements in Rust, never a `.sql` file split on `;`**, because the FTS5 triggers hold `;` inside `BEGIN … END`.
- **A migration runs as one `batch` together with its `schema_migrations` insert**, so it applies whole or not at all.
- **Migrations only go forward, and a migration on `main` is never edited.** A fix is a new migration.
- **When two instances race the same migration, the loser's batch rolls back and the runner re-reads `schema_migrations`.** It carries on when the version is recorded and returns the error otherwise.
- **The container runs migrations at startup, before it takes traffic; Lambda and the Worker run them on first use in each cold start or isolate.** That check is one query, cached for the instance's lifetime.
- **SQLite's `ALTER TABLE` only adds, renames and drops columns.** Any other change copies the rows into a new table inside the same batch.
- **Tests run on `db-sqlite` with `:memory:` over one shared connection**, because each new connection to `:memory:` opens its own empty database.
  - Each component's migrations are tested on a fresh database, from every earlier version, and run a second time to show the second run changes nothing.

## Deliberate limits

- **The tests prove SQLite's behaviour, not D1's.** The SQL is written to D1's limits and checked on D1 itself.
- **Implementations that do not use `db` own their storage format.** The contract never sees a migration.
