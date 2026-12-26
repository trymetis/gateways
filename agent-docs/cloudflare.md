# Cloudflare gateway

The Worker gateway in `crates/gateway-cloudflare`: its bindings, its settings, how a request assembles the gateway, how it sends through the `send_email` binding and how mail arrives. Paths are relative to the repository root.
The crates it assembles and the Worker's `Send` rule are in [architecture.md](architecture.md), the stores it runs on in [db.md](db.md), and the contract it serves in [contract.md](contract.md).

## Code map

| Concern              | Where                                                         |
| -------------------- | ------------------------------------------------------------- |
| Entry points         | `crates/gateway-cloudflare/src/lib.rs` → `fetch`, `email`, `scheduled`, `assemble` |
| Settings             | `crates/gateway-cloudflare/src/settings.rs` → `R2Settings`            |
| Sending              | `crates/gateway-cloudflare/src/send.rs` → `WorkerSender`              |
| Password hashing     | `crates/hasher-webcrypto/src/lib.rs` → `Pbkdf2Hasher`                 |
| Platform             | `crates/gateway-cloudflare/src/platform.rs` → `WorkerPlatform`        |
| Deployment           | `crates/gateway-cloudflare/wrangler.toml`                             |

## Rules

- **The database is D1 and files are R2, through the `DB`, `BLOBS` and `EMAIL` bindings.** `db-libsql` does not build for wasm, and `db-postgres` needs tokio.
- **Every request and every received message builds its own `Gateway`**, because the `Platform` defers work through that event's `Context::wait_until`.
  - The settings are read and checked once per isolate and kept in a static; the bindings are cheap handles taken per event.
  - Migrations run once per isolate, on its first event.
- **`worker-build` is installed at the version of the `worker` crate, named in `wrangler.toml`, the e2e script and the release workflow**; it refuses an older `worker`, so an install without a version breaks the build on its next release.
- **A panic ends the whole isolate**: every request in flight on it fails, and the next request starts a new one, because the release profile aborts on panic.
- **Settings come from the Worker's variables and secrets by name**: `LogSettings`, `SharedSettings`, `DriveSettings` and `R2Settings` list their names, and each is read from the environment.
  - Presigned drive links need all four `R2_*` settings; with none, drive relays, and a partial set refuses to start.
  - With them the browser reaches the bucket, so it needs the CORS rule in [contract.md](contract.md).
- **Passwords are PBKDF2-SHA256 through Web Crypto at 100,000 iterations, the most Workers allow.** The stored PHC string names the count, so a later count still verifies older hashes.
- **The binding's structured send rebuilds the message from `parse_mail`'s result**, as in [resend.md](resend.md): addresses, subject, bodies, attachments and the passed headers; Reply-To keeps only its first address.
  - An invitation's calendar part goes as a typed attachment, as in [resend.md](resend.md).
  - `E_RECIPIENT_NOT_ALLOWED`, `E_RECIPIENT_PLAN_RESTRICTED` and `E_CONTENT_TOO_LARGE` refuse the send; any other failure is the backend's.
  - The binding assigns its own Message-ID and returns it, and the Sent copy is stored under that one, so replies thread.
- **The cron trigger in `wrangler.toml` empties old trash once a day at 03:00 UTC** through the `scheduled` event, and does nothing without `GATEWAY_EMPTY_TRASH_DAYS`.
  - A scheduled event has its own context type, so `WorkerPlatform` holds a `Lifetime`, which is either.
- **Received mail comes from Email Routing's `email` event**, stored for the envelope recipient.
  - A catch-all rule sends the Worker every address on the domain. With a rule per address, mail to `name+tag` needs Email Routing's subaddressing setting, which keeps the tag in the envelope recipient.
  - A message goes to Spam when its first `Authentication-Results` header, which Email Routing prepends with `mx.cloudflare.net`, holds `dmarc=fail`; a header the sender wrote sits below it and never counts.
  - Email Routing rejects a DMARC failure under a `reject` policy before the Worker runs, so only failures under `none` or `quarantine` arrive.

## Deliberate limits

- **A sent message's delivery stays `Sent`**, because the binding reports no later events.
- **Sending to any recipient needs the Workers Paid plan**; on Free the binding reaches only verified addresses.
