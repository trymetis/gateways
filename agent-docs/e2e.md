# End-to-end tests

The end-to-end runner in `crates/e2e`, the local stand-in for each gateway's provider and the control API they share, the test certificate authority, and the workflows that run them. Paths are relative to the repository root.
The gateways are described in [resend.md](resend.md), [ses.md](ses.md) and [cloudflare.md](cloudflare.md), the contract the runner drives in [contract.md](contract.md), and the release flow in [architecture.md](architecture.md).

## Code map

| Concern                      | Where                                                                                     |
| ---------------------------- | ----------------------------------------------------------------------------------------- |
| Runner entry                 | `crates/e2e/src/bin/e2e.rs`; `crates/e2e/src/runner.rs` → `run`                           |
| Client, accounts and sign-in | `crates/e2e/src/runner/setup.rs` → `world`, `account`                                     |
| Suites                       | `crates/e2e/src/runner/{accounts,mail,drive,calendar,contacts,subscriptions}.rs` → `run`  |
| Notification receiver        | `crates/e2e/src/runner/receiver.rs` → `start`, `verify`                                   |
| Control API contract         | `crates/e2e/src/control.rs`; client in `crates/e2e/src/runner/context.rs` → `Control`     |
| Resend local                 | `crates/e2e/src/local/resend.rs`, `crates/e2e/src/bin/local-resend.rs`                    |
| SES local                    | `crates/e2e/src/local/ses.rs`, `ses/provision.rs`, `ses/mailbox.rs`, `crates/e2e/src/bin/local-ses.rs` |
| Cloudflare local             | `crates/e2e/src/local/cloudflare.rs`, `crates/e2e/src/bin/local-cloudflare.rs`            |
| Test certificate authority   | `crates/e2e/tls/` → `ca.crt`, `receiver/`; reissue with `crates/e2e/tls/generate.sh`      |
| Workflows                    | `.github/workflows/e2e.yml`, `.github/workflows/release.yml`                               |
| Stack scripts                | `.github/scripts/e2e-*.sh`, shared helpers in `e2e-lib.sh`; release packaging in `package.sh` |

## Rules

- **The runner is a black box: it takes a gateway URL and its admin key, and touches the gateway only through `/v2`, OAuth and the well-known documents.** It never depends on a gateway crate.
  - It creates its own OAuth client, sets its domain, redirect URI and push flag, takes a client token, reads `/v2/capabilities`, and runs only the suites for the resources the gateway serves.
  - It creates two accounts with a run id in their names, signs each in through the sign-in and consent pages over HTTP, and removes the accounts and the client at the end.
- **Mail is tested by sending between the run's own accounts**, so the provider's delivery brings it back; against a real deployment the real provider does it, and against a local the local loops it back.
- **An attachment is checked at each side of the provider, not through the loop**: the bytes the provider was given for a send to an outside address, the bytes in the sender's Sent copy, and the bytes received in a mail from outside.
- **Checks only a provider can start run through the control API**, given with `--control`: `GET /features`, `GET /sent`, `POST /inbound`, `POST /inbound/{id}/redeliver` and `POST /sent/{id}/events`.
  - Each local answers `/features` with what its provider can do, and the runner skips the rest, so a delivery event is never expected from the Worker.
  - Without `--control` the runner runs the provider-free suites only.
- **CI gives every gateway `DRIVE_MAX_BYTES=1000`, so a real file fills the drive** and the refusal past it is met at the start and at the end of an upload (`crates/e2e/src/runner/drive.rs` → `full`).
  - 1000 bytes leave room for the few small files the other drive checks store at the same time. The runner skips the check on a gateway whose limit is unset or over 1 MB.
- **Notifications are checked against a receiver on `https://hooks.kilnworks.test`**, with a certificate from the committed test CA, because subscription URLs are `https` only.
  - The runner verifies each notification's Ed25519 signature with the keys at `/.well-known/jwks.json` and the 300-second window.
  - The gateway trusts the CA through the system store; the workflow installs `ca.crt` and maps the host to `127.0.0.1`. The CA's key is committed on purpose: it signs nothing but test certificates no real system trusts.
- **The Resend local follows Resend's OpenAPI spec** for every route and payload it serves, and signs webhooks as Svix does, so the gateway runs unchanged with `RESEND_BASE_URL` pointing at it.
- **The SES local deploys the gateway as a real Lambda into Floci** with the process executor, then plays the parts Floci lacks.
  - It verifies the domain by publishing its DKIM records in a Route 53 zone inside Floci, enables message insights to read a send's tags, and gives the function a streaming URL.
  - It never calls `GetEmailIdentity`: the reply leaves out the MAIL FROM domain when none is set, as SES does, and the Rust SDK refuses a reply without it.
  - Floci has no inbound mail, so a delivery is the raw message in S3 plus an asynchronous invocation with the SES receipt event.
  - Floci keeps a send as the gateway wrote it, so the local gives looped mail the Message-ID SES puts on the delivered message.
  - Floci emits only `Send` for ordinary recipients, so the local publishes the `Delivery` event for looped mail itself, with the tags message insights return.
- **The Cloudflare local reads the Worker's sends from wrangler's Local Explorer API** and delivers mail through `/cdn-cgi/local/email`, prepending Email Routing's `Authentication-Results` header.
  - The API lists an attachment's name, type and size only; its bytes come from the file wrangler saves, found by message id and number under `--saved`, because the folder is wrangler's own choice.
  - Mail looped back between two accounts carries its attachments, which is how an invitation's calendar file reaches its guest.
- **Every step longer than one command lives in `.github/scripts`, so a developer starts the same stack on their own machine as CI does.**
  - A script writes the variables the next step needs to `$GITHUB_ENV` in CI and to its output elsewhere, so `set -a; source <(.github/scripts/e2e-keys.sh)` loads them in a shell.
  - Logs go to the workspace root and state to `$RUNNER_TEMP/metis-e2e`, or the system temporary directory outside CI.
- **The gateway under test is a release build**, as the release ships it, so its size and its `panic = "abort"` are what the suite meets; the runner and the locals are debug builds.
- **E2E runs only for releases and by hand**: a tag push runs the tagged gateway's e2e, and `workflow_dispatch` runs any one gateway on the latest commit of a branch.

## How it works

- **Resend.** The workflow starts `local-resend` and the gateway on SQLite and a directory, the runner sends, and the fake renders each send to MIME, posts `email.sent` and `email.delivered`, and posts `email.received` for every recipient on the domain.
- **SES.** The workflow builds the musl `bootstrap`, starts Floci's native binary, and `local-ses` provisions the bucket, the identity, the event topic and the function, writes the function URL to a file, then watches Floci's mailbox to loop mail back.
- **Cloudflare.** The workflow starts `wrangler dev` with the gateway's settings as variables and `local-cloudflare`, which polls the captured sends and posts each one to the recipients on the domain.

## Deliberate limits

- **Mail with a binary attachment is not looped back to the Worker**, because wrangler's local `send_email` cannot carry binary content; the loop carries text, a calendar file among it.
- **A Bcc recipient of an SES raw send is not looped back**, because Floci's mailbox keeps no destination for a raw message and the Bcc header is cut.
- **Redelivery is checked with a message that has a Message-ID**, because wrangler's local email route requires one, so provider-id deduplication of a message without one is covered by `api`'s unit tests only.
- **Unconfirmed until the first run**: whether workerd's outbound requests trust the system store for the receiver, whether Floci delivers SNS events to the function in AWS's record shape, and whether the Local Explorer API is on by default under `wrangler dev`.
