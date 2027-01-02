# Architecture

The crates, which may depend on which, how a gateway is put together, and what every crate does the same way: settings, logs, types, pages and releases. Paths are relative to the repository root.
The `/v2` contract is in [contract.md](contract.md), storage in [db.md](db.md), each gateway in [resend.md](resend.md), [ses.md](ses.md) and [cloudflare.md](cloudflare.md), and the toolchain in [toolchain.md](toolchain.md).

## Code map

| Crate | Holds |
| --- | --- |
| `crates/contract` | the traits a gateway is built from, the types they take and return, `MessageFile`, `parse_mail` and `parse_search` |
| `crates/api` | everything HTTP: `Gateway`, `build_router`, OAuth, pages, subscriptions, `ingest` for arriving mail, and `ApiDoc` |
| `crates/stores` | the `contract` traits over `db` and a `BlobStore`, and the settings every gateway shares |
| `crates/db`, `crates/db-*` | the `Database` trait and all SQL, and one driver a crate ([db.md](db.md)) |
| `crates/blob`, `crates/blob-*` | the `BlobStore` trait and its key scheme, and one file store a crate |
| `crates/hasher`, `crates/hasher-*` | the `PasswordHasher` trait, Argon2id, and PBKDF2 for the Worker |
| `crates/config`, `crates/macros` | the setting types and the proc macros |
| `crates/utoipa-config` | the checked types the spec writes as plain strings and numbers |
| `crates/gateway-{resend,ses,cloudflare}` | the three gateways |
| `crates/gateway-test`, `crates/e2e` | the test gateway and the end-to-end runner ([e2e.md](e2e.md)) |
| `crates/cli` | the `metis-gateway` command ([cli.md](cli.md)) |

| Gateway | Database | Files | Mail out | Mail in | Deferred work |
| --- | --- | --- | --- | --- | --- |
| `gateway-resend` | by feature | by feature | Resend API | webhook and a catch-up poll | a spawned task |
| `gateway-ses` | by feature | by feature | SES API | SES receipt event | awaited before returning |
| `gateway-cloudflare` | `db-d1` | `blob-r2` | `send_email` binding | `email` event | `wait_until` |
| `gateway-test` | `db-sqlite` | `blob-local` | kept in memory | its own sends and the control API | a spawned task |

## How it works

- **A gateway is one `Gateway` value of `Arc<dyn …>` trait objects, assembled in its own `main.rs` or `lib.rs`.** Reading that file shows everything the gateway is made of, so the four assemblies stay apart although they look alike.
- **A request** goes from the runtime to the router of `build_router`. `crates/api/src/auth.rs` turns the token into an admin, a client or an account, and the handler calls the resource's trait object.
- **Arriving mail** is turned into raw MIME by the gateway and given to `api`'s `ingest`, which stores it and notifies the subscriptions on that folder.
- **A send** is built as a raw message by `api`, handed to the provider through the gateway's `Sender`, and only then stored in Sent.

## Rules

### Who depends on whom

- **`api` depends on `contract` and never on `stores` or `db`**, so its tests run on the in-memory fakes in `crates/api/src/fakes.rs`. `stores` never depends on `api`. Only a gateway links both.
- **`contract` is what another project implements to serve its own storage**, so `Database`, `BlobStore` and `utoipa` stay out of it: `utoipa` is an optional feature only `api` turns on.
- **A driver or hasher is its own crate implementing one trait, with no features.** A gateway links only those it uses, and what it links decides what it serves; no setting turns a resource on or off.
- **`contract`, `api`, `config`, `stores`, `blob`, `hasher` and `db` build for `wasm32-unknown-unknown`**, so none of them depends on tokio.
- **Worker types stay in `db-d1`, `blob-r2`, `hasher-webcrypto` and `gateway-cloudflare`.** They are not `Send`, so a binding sits in `SendWrapper` and a future over one runs in `SendFuture`, which is sound because a Worker has one thread.
- **A crate takes a dependency with the first code that uses it**, because an unused one is a warning and clippy denies warnings.

### Traits and stores

- **The traits work at the level of storage, and `api` composes them.** `api` expands repeating events, writes the change log and builds messages; a store does none of these.
- **`Mail::send` gives the message to the provider before storing anything**, and replaces the draft it came from with the Sent copy, under the same id, in one batch.
  - The message carries Bcc: the `Sender` delivers to those addresses without the header, and the Sent copy keeps it.
  - A provider that replaces the Message-ID returns its own in the `Receipt`, and the Sent copy is rewritten to it, so replies thread.
  - A stored message with neither a provider's id nor an arrival time is a draft, whichever folder it is in.
- **A message is read once, as a `MessageFile`**, which holds its bytes and what was read from them, because each `parse_mail` decodes every attachment.
  - `MessageFile::with_message_id` changes both alike, so a Sent copy is not read again for its provider's Message-ID.
- **`Mail::record_delivery` keeps an event for a message it does not know**, because a delivery event can arrive before the send has been stored.
- **`Mail::assign_message_id` rewrites a Sent copy whose provider names its Message-ID only later**, and joins it to the replies that already carry that one.
- **`stores` writes a message's bytes to a fresh blob key and removes the old blob only after the database commits**, so a failed write never leaves a row describing other bytes. When that removal fails, the blob stays until a purge.
- **`Accounts::sign_in` takes the password, not a hash**, so a gateway can implement it over LDAP or PAM; `LocalAccounts` is the implementation with its own passwords.
- **Failed sign-ins count against the account**, because `sign_in` gets no client address. An unknown name still costs one hash, so the time taken does not tell whether a name exists.
- **`Uploads` moves the bytes of the drive's uploads and of mail's** (`crates/stores/src/uploads.rs`), and each keeps its own rows, because a drive upload ends in an entry and a mail one is read by many messages. The `STORAGE_*` settings hold for both.
- **A `Sender` says the largest message its provider takes**, encoded attachments included, so a file that could never be sent is refused before it is uploaded.
- **`Drive::transfer()` is a method and not a const**, because a const makes `Drive` unusable as `dyn`. A blob store that can presign hands out links, any other relays, and `STORAGE_TRANSFER` overrides the choice.
- **A resource is its own sub-router with its store unwrapped** (`crates/api/src/router.rs`), and one layer checks the token's scope, so a handler never meets a missing store and never checks a scope.

### Settings and logs

- **Settings are read from one map of variables the gateway gathers**, because a Worker's come from bindings and not from a process environment.
  - An error names the variable and never its value, which may be a secret. A blank variable counts as unset.
- **An error keeps its cause as `#[source]`, never as text, and is logged as `error = %Chain(&error)`**, because `%error` prints only the outermost message. JavaScript errors in the Worker are the exception, because they cannot leave their thread.
- **No secret reaches a log**: a secret's type derives `DebugCustom` with `#[debug(redact)]`, a `reqwest` error loses its address first, and a Postgres parameter prints as `Param`, because `tokio-postgres` logs parameters at `debug`.
- **The levels mean the same everywhere**:
  - `error`: something the gateway could not serve;
  - `warn`: a refusal worth an operator's look;
  - `info`: one line per request and per change of state;
  - `debug`: each statement, storage call and `4xx`, without values.

### Types

- **A value the wire accepts is a type that checks it on construction**, so what reaches a trait is already valid and serde answers `400` with the reason. An established crate does the check wherever one exists.
- **A type in `api` exists only where the JSON differs from the `contract` type**: it leaves out a secret, adds a link, or accepts what the trait does not. The type of a secret or a hash implements no `Serialize`.
- **An enum's text form is its `strum` name, and it is stored and searched**, so renaming a variant changes data. The JSON form is separate, through serde.
- **Times are `jiff` types, and a zone is looked up with `TimeZoneName::zone`**, never `TimeZone::get` or `in_tz`, which read the host's zone files because `icalendar` turns on jiff's default features.
  - `chrono` is never added: it is unmaintained, and is in the graph only through `worker` and `turso`.
- **`icalendar` is pinned to a release candidate**, because 0.17 depends on `chrono`. Lines are written through its `Property`, which escapes them; its `parser` types do not, so a title could add a guest.

### Pages

- **Each page carries only its own CSS and one minified script, both made by `crates/api/build.rs`**, so a class attribute holds no template expression. Tailwind ignores a class it does not know, and a test checks that each has a rule.
- **`crates/api/pages/` is rendered by `cargo run -p metis-gateway-api --bin pages`** after a template changes; a test fails when it differs.

### Releases

- **Each gateway and the `metis-gateway` command is its own release track, versioned by its `Cargo.toml`.** The spec is another track ([contract.md](contract.md)), and the test gateway is released with it. Library crates carry no version, because git dependents pin a commit.
- **Pushing `gateway-<name>-v<version>` builds a draft release** (`.github/workflows/release.yml`) once the tag matches the crate's version and the gateway's e2e run passes. A failed run leaves no release, so the tag can be moved and pushed again.
  - Native binaries are static musl builds, so they run on any Linux, Lambda's older one included.
  - The Worker's archive is a folder of modules nobody has bundled, so whatever deploys it uploads them all.
- **Pushing `cli-v<version>` does the same for the command** (`.github/workflows/cli.yml`), against the test gateway. Each build starts on the system it is for before it is released.
  - Run by hand, the workflow builds for every system and releases nothing.
  - The Windows build carries the C runtime, so it starts on a machine without Microsoft's redistributable.
- **Every release, and the image, carries `THIRD_PARTY_LICENSES.txt`** (`.github/scripts/licenses.sh`): `NOTICE`, then the licence of every library in the graph, as `about.toml` accepts them. A crate that packages no licence text gets the standard one, without its author's name.
- **Publishing a `gateway-resend` release pushes its images** (`.github/workflows/images.yml`), built from the release's own binaries, so nothing reaches GHCR before the release is public.

## Deliberate limits

- **Every trait call allocates one boxed future**, which the database, storage or network work behind it outweighs.
- **A native binary runs on one CPU architecture**, so an SES build names the one its function runs on.
