# Architecture

The crates, what each holds, which depends on which, how a gateway is assembled from trait objects, and the rule for the Worker's types that are not `Send`. Paths are relative to the repository root.
The `/v2` contract is in [contract.md](contract.md), the SQL implementations and migrations in [db.md](db.md), and the toolchain in [toolchain.md](toolchain.md).

## Code map

| Crate                                          | Path                                       | Holds                                                                                                  |
| ---------------------------------------------- | ------------------------------------------ | ------------------------------------------------------------------------------------------------------ |
| `metis-gateway-contract`                       | `crates/contract`                          | wire types; `Mail`, `Drive`, `Calendar`, `Contacts`; `Accounts`, `OAuthStore`, `SubscriptionStore`; `Platform`; `Transport` |
| `metis-gateway-api`                            | `crates/api`                               | `Gateway`, `build_router`, handlers, OAuth, pages, subscriptions and notifications, avatars, ingest, `ApiDoc` |
| `metis-gateway-api`, bin `openapi`             | `crates/api/src/bin/openapi.rs`            | writes `spec/openapi.json` from `ApiDoc`                                                               |
| `metis-gateway-blob`                           | `crates/blob`                              | `BlobStore` and the key scheme its drivers share                                                       |
| `metis-gateway-blob-{local,s3,r2}`             | `crates/blob-local`, `blob-s3`, `blob-r2`  | `BlobStore` over a local directory, the S3 API, and the R2 binding                                     |
| `metis-gateway-db`                             | `crates/db`                                | `Database`, the `Sql*` implementations and the migration runner ([db.md](db.md))                       |
| `metis-gateway-db-{sqlite,libsql,d1}`          | `crates/db-sqlite`, `db-libsql`, `db-d1`   | `Database` over a SQLite file, libSQL, and the D1 binding                                              |
| `metis-gateway-resend`                         | `crates/resend`                            | the container gateway                                                                                  |
| `metis-gateway-ses`                            | `crates/ses`                               | the Lambda gateway                                                                                     |
| `metis-gateway-cloudflare`                     | `crates/cloudflare`                        | the Worker gateway, a `cdylib`                                                                         |

## Rules

- **`contract` holds only what `api` needs: the wire types and the traits a gateway fills.** `Database` and `BlobStore` stay out of it, so a storage change never breaks a git dependent that only implements the capability traits.
- **`api` depends only on `contract`.** Its tests take `db`, `db-sqlite` in memory and `blob-local` as dev-dependencies, with handwritten fakes only for `Transport` and `Platform`.
- **A gateway is one `Gateway` value built from `Arc<dyn …>` trait objects, and no function is generic over the gateway.**
  - Every trait method returns a boxed `Send` future through `async-trait`, so every trait is usable as `dyn`.
  - Handlers are plain functions over `State<Arc<Gateway>>`, so a route is registered without naming a type parameter.
- **A resource field set to `None` is not served.** `build_router` mounts only the resources present, and `/v2/capabilities` reports exactly those.
- **What a gateway serves is fixed in its `main`, from the crates it links.** No configuration value turns a resource on or off.
- **The capability traits are the extension point; `db` and `blob` are one optional way to fill them.** An implementor may fill `Calendar` from a directory of `.ics` files and never link `db`.
- **Each storage driver is its own crate implementing one trait, with no features.** A gateway depends only on the drivers it uses.
- **`blob-r2` uses the Worker's R2 binding; `blob-s3` speaks the S3 API**, which also reaches R2 from outside a Worker.
- **`Drive::transfer()` says whether a drive hands out links or relays bytes through Metis.** It is a method, not an associated const, because a const makes `Drive` unusable as `dyn` and cannot come from configuration.
  - Each of the three gateways reads `DRIVE_TRANSFER`, `links` or `relay`, when it starts, refuses any other value, and takes `relay` when it is unset, which works on every runtime and exposes no URL.
  - With `links`, `blob-s3` hands out presigned links, and `blob-local` and `blob-r2` hand out URLs signed by the gateway, because neither a directory nor the R2 binding can presign.
  - Whether an upload is one PUT or parts stays a per-request answer, because it depends on the file's size and the runtime's limits.
- **A value that the wire accepts is a type that checks it on construction**, so an id, an address, a password or a search tree that reaches a trait is already valid.
- **Times and dates are `jiff` types.**
  - `chrono` is never added: it carries an unmaintained advisory that `cargo deny` refuses.
- **`Transport` lives in `contract`**, because mail leaves through it whatever the storage, so `SqlMail` and any other `Mail` implementation share it.
- **A mail transport's implementation lives in the gateway that uses it**: the `send_email` binding in `cloudflare`, the Resend API in `resend`, SES in `ses`.
- **Only `db-d1`, `blob-r2` and `cloudflare` touch Worker types, and each wraps every binding future in `worker::send::SendFuture`.** A Worker runs on one thread, so the wrapper is sound, and every other crate requires `Send`.
- **`contract`, `api`, `blob` and `db` build for `wasm32-unknown-unknown`**, because the Worker links them; none of them depends on tokio or a native-only crate.
- **Each gateway crate is its own release track, and its `version` in `Cargo.toml` is that track's version.**
  - The tracks continue v1's `gateway-cloudflare`, `gateway-resend` and `gateway-ses`; `/v2` is a breaking change, so each starts at `0.2.0`, the next minor after v1's `0.1.1`.
  - Library crates carry no version, because git dependents pin a commit.
- **The spec comes from `ApiDoc` through the `openapi` binary**; its rules are in [contract.md](contract.md).
- **A crate takes a dependency, a workspace crate included, with the first code that uses it.** Cargo warns on an unused dependency, and the clippy check turns that output into noise.

## How it works

- **A request.** The runtime hands an `http::Request` to the router from `build_router`: the Worker through `worker`'s axum support, Lambda through `lambda_http`, the container through axum on tokio. `auth` turns the bearer token into an admin, an account or a refusal, and the handler calls the resource's trait object.
- **Mail arriving.** Each gateway turns its runtime's event into raw MIME and calls `api`'s ingest entry, which stores it through `Mail` and notifies the subscriptions watching that folder.
- **The gateways:**

| Gateway      | Database    | Files        | Mail out             | Mail in                     | Deferred work           |
| ------------ | ----------- | ------------ | -------------------- | --------------------------- | ----------------------- |
| `cloudflare` | `db-d1`     | `blob-r2`    | `send_email` binding | `email` event               | `wait_until`            |
| `resend`     | `db-sqlite` | `blob-local` | Resend API           | webhook, plus a catch-up poll | a spawned task        |
| `ses`        | `db-libsql` | `blob-s3`    | SES API              | SES receipt event           | awaited before returning |

## Deliberate limits

- **Every trait call allocates one boxed future.** Every such call does database, storage or network work, which outweighs the allocation.
- **A Rust binary runs on one CPU architecture**, so the SES gateway's Lambda build names its architecture, unlike v1's single zip that ran on both.
