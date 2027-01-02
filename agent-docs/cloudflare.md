# Cloudflare gateway

The gateway in `crates/gateway-cloudflare`, a Cloudflare Worker: its bindings, what lives as long as an event and what as long as the isolate, how it sends, and how mail arrives. Paths are relative to the repository root.
How a gateway is assembled and the Worker's `Send` rule are in [architecture.md](architecture.md), its storage in [db.md](db.md), and setting one up in [cli.md](cli.md).

## Code map

| Concern | Where |
| --- | --- |
| Entry points and assembly | `crates/gateway-cloudflare/src/lib.rs` → `fetch`, `email`, `scheduled`, `assemble` |
| Settings | `crates/gateway-cloudflare/src/settings.rs` → `R2Settings` |
| Sending | `crates/gateway-cloudflare/src/send.rs` → `WorkerSender` |
| Password hashing | `crates/hasher-webcrypto/src/lib.rs` → `Pbkdf2Hasher` |
| Bindings and schedule | `crates/gateway-cloudflare/wrangler.toml` |

## How it works

- **Every request and every received message builds its own `Gateway`**, because deferred work goes through that event's `wait_until`. The settings and the migrations are done once per isolate, on its first event.
- **Receiving.** Email Routing calls the `email` event with the raw message, which is stored for the envelope's recipient.
- **Sending.** The `EMAIL` binding takes a structured message, so `WorkerSender` rebuilds it from the parts of the one `api` built, invitations as a typed attachment as in [resend.md](resend.md).

## Rules

- **Data is in D1 and files in R2.** `db-libsql` does not build for wasm, and `db-postgres` needs tokio.
- **A request is answered from the event's `wait_until`**, because Cloudflare may cancel the work of a caller that has gone. It gets 30 seconds more, so a send is still stored in Sent.
- **Request bodies and stored files are read through `Chunks`** (`crates/blob-r2/src/chunks.rs`), a mebibyte at a time, and written to R2 in pieces of that size. The `worker` crate's own streams read 4 KiB at a time.
- **A Worker has 128 MB for everything it runs**, so a send frees its attachments once the message is built, and the message is changed in place.
- **Drive links need all four `R2_*` settings**, because the binding can neither sign a link nor list the parts sent by one. With none the drive relays, and a partial set refuses to start.
  - `R2_ENDPOINT` replaces the account's address, for a bucket in a jurisdiction such as the EU, whose address is another one.
- **A part's tag loses its quotes before the binding gets it**, because R2's S3 API writes them and the binding then finds no such part.
- **Passwords are PBKDF2-SHA256 at 100,000 iterations, the most Workers allow**, because Web Crypto has no Argon2. The stored hash names its count, so a later count still verifies it.
- **The binding gives a sent message its own Message-ID, and the Sent copy is stored under it**, so replies thread. Reply-To keeps only its first address.
- **Only the headers in `PASSED_HEADERS` are passed on**, because Cloudflare refuses the whole message for one it writes itself, `Message-ID` included, or one off [its list](https://developers.cloudflare.com/email-service/reference/headers/).
- **A failed send is told apart by the error's `code`**, which its message does not repeat. A suppressed recipient and the codes in `REFUSING_CODES` answer `422`, the rest `503`.
- **A message goes to Spam when its first `Authentication-Results` header is Email Routing's and says `dmarc=fail`.** Email Routing puts its own on top, so one the sender wrote never counts. A failure under a `reject` policy never reaches the Worker.
- **With a routing rule per address, mail to `name+tag` needs Email Routing's subaddressing setting**; a catch-all rule needs nothing.
- **A panic ends the isolate and every request on it**, because the release profile aborts.
- **`worker-build` is installed at the version of the `worker` crate**, named in `wrangler.toml` and `.github/workflows/release.yml`, because it refuses an older `worker`.

## Deliberate limits

- **A sent message's delivery stays `Sent`**, because the binding reports no later events.
- **Sending to any recipient needs the Workers Paid plan**; on Free the binding reaches only verified addresses.
