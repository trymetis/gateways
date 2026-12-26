# Architecture

The crates, what each holds, which depends on which, how a gateway is assembled from trait objects, and the rule for the Worker's types that are not `Send`. Paths are relative to the repository root.
The `/v2` contract is in [contract.md](contract.md), the `Sql*` structs and migrations in [db.md](db.md), and the toolchain in [toolchain.md](toolchain.md).

## Code map

| Crate                                          | Path                                       | Holds                                                                                                  |
| ---------------------------------------------- | ------------------------------------------ | ------------------------------------------------------------------------------------------------------ |
| `metis-gateway-contract`                       | `crates/contract`                          | the traits, the types they take and return, `parse_mail` and `parse_search`                            |
| `metis-gateway-api`                            | `crates/api`                               | `Gateway`, `build_router`, handlers, OAuth, pages, subscriptions and notifications, avatars, ingest, `ApiDoc` |
| `metis-gateway-api`, bin `openapi`             | `crates/api/src/bin/openapi.rs`            | writes `spec/openapi.json` from `ApiDoc`                                                               |
| `metis-gateway-api`, bin `pages`               | `crates/api/src/bin/pages/main.rs`         | renders each page with invented data into `crates/api/pages/`                                          |
| `metis-gateway-config`                         | `crates/config`                            | `SettingError`, the key and duration types settings parse into, and the `#[settings]` and `exactly_one!` re-exports |
| `metis-gateway-macros`                         | `crates/macros`                            | the proc macros: `#[settings]` and `exactly_one!`, which `config` re-exports, `#[derive(DebugCustom)]`, and `#[statement_fields]` and `statements!`, which read `db`'s SQL |
| `metis-gateway-utoipa-config`                  | `crates/utoipa-config`                     | the types the spec writes as a plain string or number, which the build scripts of `contract` and `api` hand to `utoipa` |
| `metis-gateway-stores`                         | `crates/stores`                            | the `contract` traits over `db`'s `Sql` and a `BlobStore`: `LocalAccounts` with the throttle and link lifetime, and the mail, drive, calendar, contacts, OAuth, subscription and change-log stores; `SharedSettings`, the settings every gateway shares |
| `metis-gateway-blob`                           | `crates/blob`                              | `BlobStore` and the key scheme its drivers share                                                       |
| `metis-gateway-blob-{local,s3,r2}`             | `crates/blob-local`, `blob-s3`, `blob-r2`  | `BlobStore` over a local directory, the S3 API, and the R2 binding                                     |
| `metis-gateway-db`                             | `crates/db`                                | `Database`, `Sql` and its `Sql*` views, the SQLite, Turso and Postgres dialects, and the migration runner ([db.md](db.md)) |
| `metis-gateway-db-{sqlite,libsql,d1,turso,postgres}` | `crates/db-sqlite`, `db-libsql`, `db-d1`, `db-turso`, `db-postgres` | `Database` over a SQLite file, a remote libSQL server, the D1 binding, a local Turso file and a Postgres server |
| `metis-gateway-hasher` | `crates/hasher` | `PasswordHasher` and `PasswordHash`, a PHC string its `Debug` hides |
| `metis-gateway-hasher-{argon2,webcrypto}` | `crates/hasher-argon2`, `hasher-webcrypto` | `PasswordHasher` with Argon2id, and with PBKDF2 through a Worker's Web Crypto |
| `metis-gateway-resend` | `crates/gateway-resend` | the container gateway, with one database and one blob store chosen by feature ([resend.md](resend.md)) |
| `metis-gateway-ses` | `crates/gateway-ses` | the Lambda gateway, with one database and one blob store chosen by feature ([ses.md](ses.md)) |
| `metis-gateway-test` | `crates/gateway-test` | the test gateway, with real storage and a pretend mail provider, for testing a client ([e2e.md](e2e.md)) |
| `metis-gateway-cli` | `crates/cli` | the `metis-gateway` command, which sets up a gateway and manages it through its admin routes ([cli.md](cli.md)) |
| `metis-gateway-e2e` | `crates/e2e` | the end-to-end runner, which tests any gateway through `/v2` given its URL and admin key, and one local per gateway playing its provider ([e2e.md](e2e.md)) |
| `metis-gateway-cloudflare` | `crates/gateway-cloudflare` | the Worker gateway, a `cdylib` ([cloudflare.md](cloudflare.md)) |

## Rules

- **`contract` holds the traits, the plain types and checked values their signatures use, `parse_mail` and `parse_search`, and those types read and write their own JSON with serde.**
  - A route takes and answers a `contract` type wherever the JSON has its shape. A type in `api` exists only where the JSON differs: it leaves out a secret, adds a link or an id, or accepts what the trait does not.
  - The type of a secret or a hash implements no `Serialize`, so it cannot reach an answer or a stored value.
  - `utoipa` is an optional feature of `contract`, off by default, and only `api` turns it on, so a git dependent that only implements the traits builds without it.
  - `Database` and `BlobStore` stay out of `contract`, so a storage change never breaks such a dependent.
- **The traits work at the level of storage, and `api` composes them**: one route calls as many trait methods as it needs.
  - `api` writes every change it makes to `ChangeLog`, so no store keeps a log; restore reads a message's last move from it.
  - `api` records locations the store reports: `Mail::folders` gives each message's folder before `api` chooses between Trash and deleting for good, and `Mail::move_to`, `Mail::delete`, `Drive::update` and `Drive::delete` return where each item was.
  - `api` expands recurring events from the series and overrides a store returns.
  - `api` builds the raw message for every draft and send, and `Mail` takes only raw messages, which its implementation reads with `parse_mail`.
  - `Mail::send` hands the message to the provider before storing anything; given a draft's id, it then replaces that draft with the Sent copy under the same id, in one batch.
  - The raw message `api` builds carries Bcc; `Mail::send` delivers to those recipients without the header and keeps it on the Sent copy.
  - A provider that replaces the Message-ID returns it in the `Sender`'s `Receipt`, and `stores` rewrites the Sent copy's header to it before storing, so the copy matches what recipients reply to.
  - The `Receipt` always names the provider's id, so a stored message with neither that nor an arrival time is a draft, in whichever folder it is.
  - `Mail::store` takes the provider's id for a received message, and `api`'s `ingest` skips an account already holding it, so a redelivered message without a Message-ID is stored once.
  - `Mail::record_delivery` takes the provider's id, because an event can arrive before `Mail::send` has stored the message; it keeps the event until then.
  - `parse_mail` returns the header block: each header's decoded value and position, and byte ranges into the raw message for its name and value, plus the lines it skipped and why.
  - An implementation can store the block when a message arrives and answer `Mail::headers` without reading the raw message; the exact bytes stay in the raw message, reached through the ranges.
  - `Calendar::create_group` takes a slug and a name; `api` makes the slug with the gateway's `Slugger`, which `stores` implements as `AsciiSlugger` with the `slug` crate.
  - `Calendar::list` also returns the overrides whose original start falls in the range, so `api` hides an occurrence an override moved away; `Calendar::override_of` finds one override by its original start.
  - `AccountProfile::credential_stamp` changes whenever a password is set; `api` signs it into the sign-in cookie and the consent page's field.
  - A second authorization calls `OAuthStore::extend_grant`, which widens the grant's scopes and stores a new token pair while the existing tokens stay valid.
  - `parse_mail` only parses; whether a message that fails to parse is kept is the implementation's choice, and `MailError::Unparsed` carries the id of one it kept.
  - A store receives a parsed search query for its own resource and runs all of it.
- **`api` depends only on `contract` among the workspace crates.** Its tests run on handwritten in-memory fakes of every `contract` trait and a scripted `Platform` (`crates/api/src/fakes.rs`), never on `db`.
- **A gateway reads `stores`' `SharedSettings` and its own `#[settings]` struct, both from one map of variables it gathers from its runtime**, because a Worker's variables come from bindings rather than a process environment.
  - The gateway passes `SharedSettings`' values into `api`'s `Settings` itself, wrapping the raw keys in `api`'s key types, so `stores` never depends on `api`.
  - `#[settings]` gives a struct inherent `from_vars`, `load` and `names`; no trait, and no struct nests another.
  - A field's variable is the struct's `prefix` and the field name in upper case; `#[setting(name = …)]` replaces the part after the prefix, so a field keeps a Rust name when the variable carries a unit, and `#[setting(no_prefix)]` drops the prefix.
  - Each field names its variable and parses through `FromStr`, so a checked type validates itself and an error names the variable without echoing its value, which may be a secret.
  - A blank variable counts as unset, so a default or `None` applies.
- **Every crate logs through `tracing`, and `api`'s `metrics` feature records OpenTelemetry instruments** (`crates/api/src/metrics.rs`); a gateway installs the subscriber and the exporter.
- **A gateway's subscriber logs every crate and library at the level `GATEWAY_LOG_LEVEL` names** (`stores`' `LogSettings`, default `info`), read before every other setting so a bad setting is logged.
  - An error is logged as `error = %Chain(&error)` (`crates/contract/src/backend.rs`), which prints every cause under it, because `%error` prints only the outermost message.
  - An error keeps the one that caused it as its `#[source]`, never as text; a JavaScript error in the Worker is the exception, because it cannot leave its thread.
  - A cause never carries a secret: a `reqwest` error loses its address first, which may be signed, and the Postgres address error has no cause, which could quote the address.
  - A Postgres parameter prints as `Param` (`crates/db-postgres/src/lib.rs`), because `tokio-postgres` logs every parameter at `debug`.
  - `error` is a request or event the gateway cannot serve, with every cause; `warn` a refusal worth an operator's look, such as a throttled sign-in, a wrong client secret, a failed notification or a refused webhook.
  - `info` is one line per request and per change of state: an account, client or subscription, an email sent or received, a delivery status, a migration.
  - `debug` adds each SQL statement with its parameter count but never its values, each database opened and Postgres connection taken, each storage request with its result, each webhook or event, and each refusal answered with a `4xx`.
  - The Worker has no standard output, so `crates/gateway-cloudflare/src/console.rs` writes each line to the console method of its level.
- **A gateway is one `Gateway` value built from `Arc<dyn …>` trait objects, and no function is generic over the gateway.**
  - Every trait method returns a boxed `Send` future through `async-trait`, so every trait is usable as `dyn`.
  - Handlers are plain functions over axum `State`, so a route is registered without naming a type parameter.
- **A resource field set to `None` is not served.** `build_router` mounts only the resources present, and `/v2/capabilities` reports exactly those.
- **Each served resource is its own sub-router with its own state, holding its store unwrapped beside the `Gateway`** (`crates/api/src/router.rs` → `build_router`), so a resource handler never meets a missing store.
  - One `route_layer` per sub-router checks the account token and the resource's scope (`crates/api/src/auth.rs` → `scoped`) and hands the handler an `Account`; no handler checks a scope itself.
- **What a gateway serves is fixed in its `main`, from the crates it links.** No configuration value turns a resource on or off.
- **`stores` implements every `contract` trait once over `db`'s `Sql` and a `BlobStore`, so the gateways share one implementation and supply only what differs**: the `Sender` behind `Mail::send`, the `PasswordHasher`, the `Platform` and the `DriveSettings`.
  - No `Sql*` view implements a `contract` trait; `stores` adds ids and times from the `Platform`, the blob store and sending around them.
  - A message's raw bytes go to a fresh blob key each time they are written, and the old blob is removed only after the database commits, so a failed write never leaves a row describing other bytes.
  - Removing a freed blob after a commit can still fail; the call then returns the error, and the orphaned blob stays until a later purge.
  - An implementor may fill `Calendar` from a directory of `.ics` files and never link `db` or `stores`.
- **`stores` holds the password rules once: `LocalAccounts` implements `Accounts` over `db`'s `Sql` and a `PasswordHasher` the gateway supplies** (`crates/stores/src/accounts.rs` → `LocalAccounts`).
  - `Accounts` keeps `sign_in(name, password)`, so a gateway can implement it over LDAP or PAM, which check a password but never hand out its hash; such a gateway uses `stores` for its other traits and leaves `LocalAccounts` out.
  - The gateway picks the hasher: `hasher-webcrypto` in the Worker, whose Web Crypto has no Argon2, and `hasher-argon2` in the others. A stored hash is a PHC string that names its algorithm.
  - `db` keeps the hash as text and hides it from `Debug`; `stores` turns it into a `PasswordHash` and back.
  - `LocalAccounts` generates ids, credential stamps, recovery codes and link tokens from the `Platform`, and the store keeps only the sha256 of each code and link.
- **Failed sign-ins and wrong password tokens count against the account, because `Accounts::sign_in` gets no client address.**
  - The first free failures pass, each further one doubles the refusal from the first wait up to the longest, and a success clears the count (`crates/stores/src/policy.rs` → `Throttle`).
  - The defaults are the `DEFAULT_*` constants beside it, and `SharedSettings::policy` builds the throttle and link lifetime from the four `GATEWAY_*` settings that change them.
  - An unknown name still spends one hash before it is refused, so a sign-in takes as long whether or not the name exists.
- **Each storage driver and password hasher is its own crate implementing one trait, with no features.** A gateway depends only on those it uses.
- **`blob-r2` uses the Worker's R2 binding; `blob-s3` speaks the S3 API**, which also reaches R2 from outside a Worker.
  - `blob` holds `BlobStore` and the key scheme; a key's account and item are percent-encoded down to letters, digits, `-` and `_`, so no id can escape its prefix or a directory.
  - The caller supplies a blob's media type on read, because `db` already stores it; a store keeps only bytes.
- **`Drive::transfer()` says whether a drive hands out links or relays bytes through Metis.** It is a method, not an associated const, because a const makes `Drive` unusable as `dyn` and cannot come from configuration.
  - The blob store decides when `DRIVE_TRANSFER` is unset: links when it can presign, relay when it cannot. `blob-s3` and `blob-r2` presign, `blob-r2` through R2's S3 API with an access key, because the binding cannot; `blob-local` cannot.
  - `DRIVE_TRANSFER=relay` forces relay on a store that presigns, for a self-hosted S3 endpoint clients cannot reach; `DRIVE_TRANSFER=links` on a store that cannot presign refuses to start.
  - Whether an upload is one PUT or parts stays a per-request answer, because it depends on the file's size and the runtime's limits.
- **A value that the wire accepts is a type that checks it on construction**, so an id, an address, a password or a search tree that reaches a trait is already valid.
  - A check uses an established crate wherever one exists: `email_address`, `mime`, `url`, `imagesize`, `base32`, `mail-parser`, `winnow` and jiff's time zone database. Only rules of the contract's own, such as account names or bounded lists, are written by hand.
  - A path, query or body names the checked type itself, so serde runs the check and a refusal answers `400` with the reason and, in a body, the path to the field.
  - A checked string type is declared with `checked_string!` (`crates/contract/src/checked.rs`), and a resource's search tags and defaults with `search_rules!` (`crates/contract/src/search.rs`).
- **An enum that converts to or from text derives `strum::IntoStaticStr` and `strum::EnumString` with `serialize_all = "snake_case"`, and no code maps its variants by hand.**
  - The names are stored and searched, so renaming a variant changes data; a variant that must keep an older name carries `#[strum(serialize = "…")]`.
  - An enum that is also written as JSON derives serde with its own `rename_all`: `AttendeeResponse` is `needs_action` in a column and `needsAction` in JSON.
- **A type's `Debug` that hides a field derives `DebugCustom` instead of a hand-written impl**: `#[debug(redact)]` prints `<redacted>` in the field's place, `#[debug(skip)]` leaves the field out and ends the output with `..`, and `#[debug(name_only)]` on the type prints only its name and refuses a field attribute.
  - A secret's type carries `#[debug(redact)]`, so a log line never holds a password, key, token or hash.
- **Times and dates are `jiff` types.**
  - `chrono` is never added: it is unmaintained, and `deny.toml` ignores its advisory only because `worker` and `turso` bring it in with no way to turn it off.
  - `contract` bundles jiff's time zone database (`tzdb-bundle-always`), so every runtime checks zones against the same data.
  - A zone is looked up with `TimeZoneName::zone`, never `TimeZone::get` or `in_tz`: `icalendar` turns on jiff's default features, and with them those read the host's zone files.
- **Calendar files are read and written by `crates/api/src/calendar/ics.rs` over the `icalendar` crate**, and `zone.rs` beside it writes the zone definitions and reads Windows zone names through `icu_time`.
  - `icalendar` is pinned to 0.18.0-rc.2, because 0.17 depends on `chrono`.
  - `crates/api/src/lines.rs` → `Block` writes calendar and contact files alike; `icalendar` escapes only the values it knows from calendars, so `contacts/vcard.rs` escapes its own.
  - Lines are written through `icalendar::Property`, which escapes them; the crate's `parser` types write a value as it is, so a title could add a guest.
- **Each gateway's `Mail::send` hands the message to its provider and stores the Sent copy**: the `send_email` binding in `gateway-cloudflare`, the Resend API in `gateway-resend`, SES in `gateway-ses`, a list in memory in `gateway-test`.
- **Only `db-d1`, `blob-r2`, `hasher-webcrypto` and `gateway-cloudflare` touch Worker types; a binding is held in `worker::send::SendWrapper`, and every future over a Worker type runs in `worker::send::SendFuture`.** A Worker runs on one thread, so the wrapper is sound, and every other crate requires `Send`.
- **`contract`, `api`, `config`, `stores`, `blob`, `hasher` and `db` build for `wasm32-unknown-unknown`**, because the Worker links them; none of them depends on tokio or a native-only crate.
- **Each gateway crate is its own release track, and its `version` in `Cargo.toml` is that track's version.**
  - `gateway-test` carries no version: it is released with the spec and reports the spec's version, `SPEC_VERSION`.
  - Library crates carry no version, because git dependents pin a commit.
- **Pushing a tag `gateway-<name>-v<version>` releases that gateway** (`.github/workflows/release.yml`): the tag's version must equal the crate's, the gateway's e2e run must pass ([e2e.md](e2e.md)), and only once every build has passed is a draft release created with all the files, for notes to be written before it is published.
  - Native binaries are static musl builds on the x86_64 and arm64 runners, so they run on any Linux, Lambda's Amazon Linux with its older glibc included.
  - `gateway-resend` gets `metis-gateway-resend-<arch>-<db>-<blob>.tar.gz`, `gateway-ses` gets `metis-gateway-ses-<arch>-<db>-<blob>.zip` holding the binary as `bootstrap`, and `gateway-cloudflare` gets `metis-gateway-cloudflare.zip`, worker-build's `build` folder with `wrangler.toml`.
  - That folder is a set of modules `index.js` imports, bundled by nobody but Wrangler, so whatever else deploys it uploads them all.
  - The builds hand their files to the draft job as workflow artifacts kept for one day; the release's assets are the published files.
  - A failed run leaves the tag without a release, so the tag can be moved to a fixed commit and pushed again.
- **Publishing a `gateway-resend` release as a full release pushes its images** (`.github/workflows/images.yml`): each `ghcr.io/<owner>/metis-gateway-resend:v<version>-<db>-<blob>` holds amd64 and arm64, built from the release's own binaries with no compiling, so nothing reaches GHCR before the release is public and no tag exists per architecture.
- **CI runs the five checks, clippy for every resend and SES feature combination, the wasm build and the e2e suite against `gateway-test` on every push to `main` and every pull request** (`.github/workflows/ci.yml`).
- **The spec comes from `ApiDoc` through the `openapi` binary, and is a release track of its own**; its rules are in [contract.md](contract.md).
- **Each page carries only its own CSS, which `crates/api/build.rs` has Tailwind CSS write into `OUT_DIR`** from the classes of the page's template and of every template it extends or includes.
  - Every file in `crates/api/templates/pages/` is a page; `build.rs` writes a constant of that name into `pages::styles`, which the page's `style` block embeds.
  - The build reads the templates with `askama_parser`, kept at `askama`'s version, and hands Tailwind the class names, because its own scan of a template takes words such as `block` for classes.
  - `crates/api/templates/tailwind.css` is Tailwind's input, with the colours and the few classes of our own; a class attribute holds no template expression.
  - Tailwind ignores a class it does not know, so a test checks that every class on a page has a rule.
- **`build.rs` minifies `crates/api/templates/page.js` with oxc into `pages::JS`**, which every page embeds and the page policy allows by its hash.
- **The committed `crates/api/pages/` comes from the `pages` binary, and its tests fail when a file differs from its template**, so a template change regenerates them with `cargo run -p metis-gateway-api --bin pages`.
- **A crate takes a dependency, a workspace crate included, with the first code that uses it.** Cargo warns on an unused dependency, and the clippy check turns that output into noise.

## How it works

- **A request.** The runtime hands an `http::Request` to the router from `build_router`: the Worker through `worker`'s axum support, Lambda through `lambda_http`, the container through axum on tokio. `auth` turns the bearer token into an admin, an account or a refusal, and the handler calls the resource's trait object.
- **Mail arriving.** Each gateway turns its runtime's event into raw MIME and calls `api`'s ingest entry, which stores it through `Mail` and notifies the subscriptions watching that folder.
- **The gateways:**

| Gateway      | Database    | Files        | Mail out             | Mail in                     | Deferred work           |
| ------------ | ----------- | ------------ | -------------------- | --------------------------- | ----------------------- |
| `gateway-cloudflare` | `db-d1`     | `blob-r2`    | `send_email` binding | `email` event               | `wait_until`            |
| `gateway-resend`     | by feature  | by feature   | Resend API           | webhook, plus a catch-up poll | a spawned task        |
| `gateway-ses`        | by feature  | by feature   | SES API              | SES receipt event           | awaited before returning |
| `gateway-test`       | `db-sqlite` | `blob-local` | kept in memory       | its own sends and the control API | a spawned task    |

## Deliberate limits

- **Every trait call allocates one boxed future.** Every such call does database, storage or network work, which outweighs the allocation.
- **A Rust binary runs on one CPU architecture**, so the SES gateway's Lambda build names its architecture.
