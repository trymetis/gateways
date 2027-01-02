# Resend gateway

The gateway in `crates/gateway-resend`, a server that runs as a container or a Linux binary: its builds, how it sends through Resend, how mail arrives, and its image. Paths are relative to the repository root.
How a gateway is assembled is in [architecture.md](architecture.md), its storage in [db.md](db.md), and setting one up in [cli.md](cli.md).

## Code map

| Concern | Where |
| --- | --- |
| Startup and assembly | `crates/gateway-resend/src/main.rs` → `run` |
| Settings | `crates/gateway-resend/src/{settings,database,blobs}.rs` |
| Sending | `crates/gateway-resend/src/send.rs` → `ResendSender` |
| Incoming mail | `crates/gateway-resend/src/inbound.rs` → `Inbound` |
| Image | `crates/gateway-resend/Dockerfile` |

## How it works

- **Sending.** Resend's API takes JSON and not a raw message, so `ResendSender` reads the message `api` built and sends its parts as fields, with the reply and unsubscribe headers as custom ones.
- **Receiving.** Resend posts `email.received` to `/resend/webhook` with an id and no message. The gateway downloads the raw message with that id and hands it to `ingest`.
- **Delivery events** come to the same webhook and update the Sent copy. Each send carries an `account` tag, because an event names only Resend's id and the account is needed to find the message.

## Rules

- **A build links one database driver and one blob store, chosen by feature**, SQLite and a local directory by default. R2 is reached through `blob-s3`.
- **Without `RESEND_WEBHOOK_SECRET` there is no webhook route, and the poll alone brings mail.** A sent message's delivery then stays `Sent`, because only the webhook reports it.
- **A webhook is refused unless its Svix signature matches within five minutes**, which the gateway checks itself because the SDK does not. A failure to handle an event answers `500`, so Resend sends it again.
- **A poll lists received mail at startup and every `RESEND_POLL_SECONDS`, so a missed webhook loses nothing.** A pass ends at the first page holding nothing new, or after ten.
- **The raw message is downloaded only when an account here lacks it**, so mail for unknown addresses and repeated events cost one small read.
- **Resend replaces the Message-ID, and the Sent copy is stored under the new one**, so replies thread.
  - The send's answer does not carry it, and a queued email has none, so the gateway reads the email back every `ID_PAUSE` until it does, for `ID_LIMIT` at most. An email Resend suppressed or failed to send never has one.
  - When that runs out, the Sent copy keeps the gateway's own, and a reply to it starts a new conversation.
- **A request runs in a task of its own** (`crates/gateway-resend/src/finish.rs`), so it is finished though its caller has gone. Without that a mail could be sent and its Sent copy never stored.
- **The Message-ID is the idempotency key**, so a send repeated within Resend's 24 hours delivers once.
- **An invitation's calendar part goes as a typed attachment**, because the API has no field for a part beside the text.
- **A message whose `Authentication-Results` says `dmarc=fail` goes to Spam**, because the SDK's received email carries no verdict of its own.
- **The image holds a prebuilt static binary and compiles nothing**, so one build makes both architectures without emulation; a local build puts the binary in `dist/<amd64|arm64>/` and the licences in `dist/` first.
  - `/data` belongs to the nonroot user only under BuildKit, which creates `WORKDIR` as the active user; the legacy builder makes it root's.

## Deliberate limits

- **Apple Mail shows no answer buttons on an invitation sent through Resend**, because it looks for the calendar part beside the text ([Resend's issue](https://github.com/resend/resend-go/issues/179)).
- **Any other header of a message is dropped when it is sent**, because Resend builds the message itself.
