# Resend gateway

The container gateway in `crates/gateway-resend`: its build features, its settings, how it sends through Resend, and how mail arrives. Paths are relative to the repository root.
The crates it assembles are in [architecture.md](architecture.md), the stores it runs on in [db.md](db.md), and the contract it serves in [contract.md](contract.md).

## Code map

| Concern              | Where                                                                                        |
| -------------------- | -------------------------------------------------------------------------------------------- |
| Startup and assembly | `crates/gateway-resend/src/main.rs` → `run`                                                          |
| Settings             | `crates/gateway-resend/src/settings.rs` → `ResendSettings`; `database.rs` and `blobs.rs` → each feature's settings struct |
| Sending              | `crates/gateway-resend/src/send.rs` → `ResendSender`                                                 |
| Incoming mail        | `crates/gateway-resend/src/inbound.rs` → `Inbound`, `verify`                                         |
| Image                | `crates/gateway-resend/Dockerfile`                                                                   |

## Rules

- **A build links exactly one database driver and one blob store, chosen by feature: `db-sqlite`, `db-libsql`, `db-turso` or `db-postgres`, and `blob-local` or `blob-s3`.** The default is `db-sqlite` with `blob-local`; `exactly_one!` stops a build with none or two of either.
  - `db-d1` and `blob-r2` use Worker bindings and have no feature here; R2 is reached through `blob-s3` and R2's S3 endpoint.
  - `blob-s3` gives the browser links, so its bucket needs the CORS rule in [contract.md](contract.md).
- **Every setting is a variable read once at startup**: `stores`' `LogSettings`, `SharedSettings` and `DriveSettings`, `ResendSettings` and the settings struct of the chosen database and blob store, all from one map of the environment.
- **Resend's API is reached through the official `resend-rs` SDK on the gateway's own `reqwest` client**; the SDK does not check Svix signatures, so `inbound.rs` → `verify` does.
- **Resend's API takes JSON, not a raw message, so `ResendSender` rebuilds the message from `parse_mail`'s result.**
  - The addresses, subject, bodies and attachments go as Resend's fields, and `Message-ID`, `In-Reply-To`, `References` and the two `List-Unsubscribe` headers as custom headers; any other header of the built message is not sent.
  - An invitation's calendar part goes as an attachment typed `text/calendar; charset=utf-8; method=…` (`ParsedAttachment::sent_type`), because the API has no field for a part beside the text.
  - The Message-ID is the idempotency key, so a retried send within Resend's 24 hours delivers once.
  - Resend's docs leave open whether it keeps the `Message-ID` sent as a custom header, so after sending the gateway reads the email back and returns its `message_id`, and the Sent copy is stored under the one Resend delivered; when the read fails, the copy keeps the built one.
  - Each message carries an `account` tag with the account's id, because a delivery event names only Resend's email id, and the account is needed to find the stored message.
- **Old trash is emptied at startup and every 24 hours after** (`main.rs` → `tidy`) when `GATEWAY_EMPTY_TRASH_DAYS` is set.
- **Webhooks arrive at `POST /resend/webhook`, merged beside `api`'s router, and are refused unless their Svix signature matches `RESEND_WEBHOOK_SECRET` within five minutes.**
  - The signature headers are read as `svix-id`, `svix-timestamp` and `svix-signature`, or their unbranded `webhook-` forms.
  - The route sits outside `api`'s tracing and body-limit layers.
  - A failure to handle an event answers 500, so Resend retries it.
- **`email.received` carries no message, so the gateway fetches the email from Resend's receiving API and downloads its raw bytes**, then hands them to `api`'s `ingest` with Resend's email id as the provider id.
  - The raw message is downloaded only when `api`'s `unstored` finds a recipient account that does not yet hold that email id, so mail for unknown addresses and redeliveries cost one metadata read.
  - The recipients are the email's `received_for` addresses, or `to` when that list is empty.
  - A message whose `Authentication-Results` header holds `dmarc=fail` goes to Spam, because the SDK's received email carries no separate authentication field.
- **Delivery events (`email.sent`, `email.delivered`, `email.delivery_delayed`, `email.bounced`, `email.failed`, `email.suppressed`) update the Sent message's delivery**, found by the `account` tag and Resend's email id; an event without the tag is ignored, and one for a message not stored yet waits for it.
- **A catch-up poll lists received emails at startup and every `RESEND_POLL_SECONDS`, so a missed webhook still reaches the mailbox.**
  - Resend lists newest first and `after` pages towards older mail; a pass stops at the first page holding nothing `unstored` reports, or after ten pages, and fetches only what is unstored, judged from the listing's recipients.
- **The image compiles nothing: `crates/gateway-resend/Dockerfile` copies a prebuilt static musl binary from `dist/<amd64|arm64>/metis-gateway-resend`** onto `distroless/static` as the nonroot user, with `/data` for the SQLite or Turso file and the local blob directory.
  - `WORKDIR /data` creates `/data` owned by nonroot, because BuildKit creates a missing working directory for the active `USER`; Docker's reference leaves this undocumented, and the legacy builder would make it root's.
  - One multi-platform build per database and blob store makes the amd64 and arm64 image under one tag with no emulated compiling; a local build puts the binaries in `dist/` first.

## How it works

- **Startup.** Read the settings, open the database and the blob store, migrate every component, build the `Gateway` from `stores`, start the poll, and serve until SIGTERM or Ctrl-C.
- **Sending.** `api` builds the raw message, `stores`' `Mail::send` calls `ResendSender`, and the Sent copy is stored with Resend's id as its provider id.
- **Receiving.** A webhook or the poll names a received email; the gateway fetches it, downloads the raw message, and `ingest` stores it for each recipient account.

## Deliberate limits

- **Apple Mail shows no answer buttons on an invitation sent through Resend**, because it looks for the calendar part beside the text, not among the attachments. [Resend's issue](https://github.com/resend/resend-go/issues/179) is open.
- **A header outside the passed set is dropped from a sent message**, because Resend's API builds the message itself.
