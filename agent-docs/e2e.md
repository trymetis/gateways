# End-to-end tests

The end-to-end runner in `crates/e2e`, the test gateway in `crates/gateway-test`, the local stand-in for each gateway's provider and the control API they share, the test certificate authority, and the workflows that run them. Paths are relative to the repository root.
The gateways are described in [resend.md](resend.md), [ses.md](ses.md) and [cloudflare.md](cloudflare.md), the contract the runner drives in [contract.md](contract.md), and the release flow in [architecture.md](architecture.md).

## Code map

| Concern                      | Where                                                                                     |
| ---------------------------- | ----------------------------------------------------------------------------------------- |
| Runner entry                 | `crates/e2e/src/bin/e2e.rs`; `crates/e2e/src/runner.rs` → `run`                           |
| Running the command line     | `crates/e2e/src/runner/cli.rs` → `Cli`                                                    |
| Client, accounts and sign-in | `crates/e2e/src/runner/setup.rs` → `world`, `account`                                     |
| Suites                       | `crates/e2e/src/runner/{accounts,mail,drive,calendar,contacts,subscriptions}.rs` → `run`  |
| Notification receiver        | `crates/e2e/src/runner/receiver.rs` → `start`, `verify`                                   |
| Control API contract         | `crates/e2e/src/control.rs`; client in `crates/e2e/src/runner/context.rs` → `Control`     |
| Resend local                 | `crates/e2e/src/local/resend.rs`, `resend/account.rs`, `crates/e2e/src/bin/local-resend.rs` |
| SES local                    | `crates/e2e/src/local/ses.rs`, `ses/deployment.rs`, `ses/mailbox.rs`, `crates/e2e/src/bin/local-ses.rs` |
| A release on this machine    | `crates/e2e/src/local/github.rs`, `crates/e2e/src/bin/local-github.rs`                    |
| Cloudflare local             | `crates/e2e/src/local/cloudflare.rs`, `crates/e2e/src/bin/local-cloudflare.rs`            |
| Test gateway                 | `crates/gateway-test/src/main.rs` → `assemble`; its provider in `post.rs`, control API in `control.rs`, defaults in `settings.rs` |
| Managing a deployed gateway  | `.github/scripts/e2e-resend-manage.sh`, `.github/scripts/e2e-ses-manage.sh`               |
| Test certificate authority   | `crates/e2e/tls/` → `ca.crt`, `receiver/`; reissue with `crates/e2e/tls/generate.sh`      |
| Workflows                    | `.github/workflows/e2e.yml`, `.github/workflows/release.yml`                               |
| Stack scripts                | `.github/scripts/e2e-*.sh`, shared helpers in `e2e-lib.sh`; release packaging in `package.sh` |

## Rules

- **The runner is a black box: it takes a gateway URL and its admin key, and touches the gateway only through `/v2`, OAuth and the well-known documents.** It never depends on a gateway crate.
  - It creates its own OAuth client, sets its domain, redirect URI and push flag, takes a client token, reads `/v2/capabilities`, and runs only the suites for the resources the gateway serves.
  - It creates two accounts with a run id in their names, signs each in through the sign-in and consent pages over HTTP, and removes the accounts and the client at the end.
- **The runner sets the gateway up with the `metis-gateway` command, given with `--cli`**, so every run tests the command against a real gateway ([cli.md](cli.md)).
  - Each admin route is also called once directly, so a fault in the command and one in the gateway fail different checks.
  - The refusal of a wrong admin key and of another kind of token is checked directly, because the command only sends the admin key.
- **Mail is tested by sending between the run's own accounts**, so the provider's delivery brings it back; against a real deployment the real provider does it, and against a local the local loops it back.
- **An attachment is checked at each side of the provider, not through the loop**: the bytes the provider was given for a send to an outside address, the bytes in the sender's Sent copy, and the bytes received in a mail from outside.
- **Checks only a provider can start run through the control API**, given with `--control`: `GET /features`, `GET /sent`, `POST /inbound`, `POST /inbound/{id}/redeliver` and `POST /sent/{id}/events`.
  - Each local answers `/features` with what its provider can do, and the runner skips the rest, so a delivery event is never expected from the Worker.
  - Without `--control` the runner runs the provider-free suites only.
- **CI gives every gateway `DRIVE_MAX_BYTES=1000`, so a real file fills the drive** and the refusal past it is met at the start and at the end of an upload (`crates/e2e/src/runner/drive.rs` → `full`).
  - 1000 bytes leave room for the few small files the other drive checks store at the same time. The runner skips the check on a gateway whose limit is unset or over 1 MB.
- **Notifications are checked against a receiver on `https://hooks.kilnworks.test`**, with a certificate from the committed test CA, because subscription URLs are `https` only.
  - The runner verifies each notification's Ed25519 signature with the keys at `/.well-known/jwks.json` and the 300-second window.
  - The gateway trusts the CA through the system store; the workflow installs `ca.crt` and maps the host to `127.0.0.1`.
  - `generate.sh` makes the CA and the certificate together and keeps no CA key, so nobody can sign another site's certificate for a machine that trusts the CA.
- **The Resend local follows Resend's OpenAPI spec** for every route and payload it serves, and signs webhooks as Svix does, so the gateway and the command run unchanged with `RESEND_BASE_URL` pointing at it.
  - It starts with no domain and no webhook: it takes mail for a domain only once `add` has turned receiving on, and tells only the webhooks `add` registered.
- **The Resend gateway is set up by the real `metis-gateway add resend` and runs in the image the release ships**, with the settings the command answered and nothing else (`.github/scripts/e2e-resend.sh`).
  - The image is built from the build under test, under the tag `add` answers, and `--pull never` keeps a published one from taking its place.
  - The container shares the machine's network and its certificates, so it reaches the locals and trusts the test CA.
  - After the suite `e2e-resend-manage.sh` runs `add` again, `rotate` and `remove`, starting the container again with each answer.
- **The keys step runs for the test and Cloudflare gateways only** (`.github/scripts/e2e-keys.sh`), because the command would read its variables as the settings of a running container.
- **The SES gateway is set up by the real `metis-gateway add ses`, as a person would run it, in Floci with the process executor** (`.github/scripts/e2e-ses.sh`).
  - `AWS_ENDPOINT_URL` points the command at Floci.
  - `add` runs twice, so the suite meets a gateway that was updated. The runner takes the address and the admin key the first run answered.
  - After the suite `e2e-ses-manage.sh` runs `status`, `set`, `rotate` and `remove`.
  - The command deploys the arm64 release, so CI runs this on an arm64 machine; Floci ignores the architecture, so an x86_64 machine runs its own build.
  - Floci checks no role's policy, so what the gateway's role allows is proven only on AWS.
- **The command finds the build under test as the gateway's release on GitHub, served by `local-github`** (`e2e-lib.sh` → `serve_release`), which `HTTPS_PROXY` points at; the command has no option for it.
  - The script makes the certificate for `api.github.com` for one run, and only the command trusts it. It is never committed, because a machine trusting it could be shown a false GitHub.
- **The SES local plays the parts Floci lacks**, reading from Floci what the command set up: the receipt rule says where mail is kept and which function is called, and the configuration set which topic hears of a delivery.
  - It publishes the DKIM records `add` answered in a Route 53 zone inside Floci, and enables message insights to read a send's tags.
  - The gateway's address is the one Floci gives the function, `http://<id>.lambda-url.<region>.localhost:4566`; the system resolver answers every `.localhost` name with this machine.
  - Floci has no inbound mail, so a delivery is the raw message in S3 plus an asynchronous invocation with the SES receipt event.
  - Floci keeps a send as the gateway wrote it, so the local gives looped mail the Message-ID SES puts on the delivered message.
  - Floci emits only `Send` for ordinary recipients, so the local publishes the `Delivery` event for looped mail itself, with the tags message insights return.
- **The Cloudflare local reads the Worker's sends from wrangler's Local Explorer API** and delivers mail through `/cdn-cgi/local/email`, prepending Email Routing's `Authentication-Results` header.
  - The API lists an attachment's name, type and size only; its bytes come from the file wrangler saves, found by message id and number under `--saved`, because the folder is wrangler's own choice.
  - Mail looped back between two accounts carries its attachments, which is how an invitation's calendar file reaches its guest.
- **The test gateway is a real gateway with a pretend mail provider**, so a client's tests, and ours, meet the storage, search, drive and sign-in code the other gateways run.
  - It keeps every send in memory, delivers it to the recipients on the domain without its Bcc header, and reports it delivered. Mail to any other domain goes nowhere.
  - The control API is on the gateway's own port under `/control` and asks for no key, so the gateway listens on `127.0.0.1` unless `TEST_LISTEN` says otherwise.
  - Its database and files live in a new temporary folder, which it removes when it is stopped by Ctrl+C or `SIGTERM`; each start is empty.
  - It starts with no settings: the domain is `gateway.test`, the address `http://localhost:8080`, the admin key `mgk_test`, and the token and signing keys are random. Every `GATEWAY_*` and `DRIVE_*` variable still applies.
  - It never depends on `crates/e2e`, whose locals bring in the AWS SDKs, so `control.rs` in each crate writes the same JSON.
- **Every step longer than one command lives in `.github/scripts`, so a developer starts the same stack on their own machine as CI does.**
  - A script writes the variables the next step needs to `$GITHUB_ENV` in CI and to its output elsewhere, so `set -a; source <(.github/scripts/e2e-keys.sh)` loads them in a shell.
  - Logs go to the workspace root and state to `$RUNNER_TEMP/metis-e2e`, or the system temporary directory outside CI.
- **The gateway under test is a release build**, as the release ships it, so its size and its `panic = "abort"` are what the suite meets; the runner and the locals are debug builds.
- **CI runs the suite against the test gateway on every push to `main` and every pull request.** The other gateways run it for releases and by hand: a tag push runs the tagged gateway's e2e, and `workflow_dispatch` runs any one gateway on the latest commit of a branch.

## How it works

- **Resend.** The workflow builds the image, starts `local-resend` and `local-github`, has the command prepare Resend, and starts the container on SQLite and a volume; the runner sends, and the fake renders each send to MIME, posts `email.sent` and `email.delivered`, and posts `email.received` for every recipient on the domain.
- **Test gateway.** The workflow starts the one binary, which serves `/v2` and the control API, and the runner is given `/control` as the control address.
- **SES.** The workflow builds the musl `bootstrap`, starts Floci's native binary and `local-github`, has the command deploy the gateway, and starts `local-ses`, which watches Floci's mailbox to loop mail back.
- **Cloudflare.** The workflow starts `wrangler dev` with the gateway's settings as variables and `local-cloudflare`, which polls the captured sends and posts each one to the recipients on the domain.

## Deliberate limits

- **Mail with a binary attachment is not looped back to the Worker**, because wrangler's local `send_email` cannot carry binary content; the loop carries text, a calendar file among it.
- **A Bcc recipient of an SES raw send is not looped back**, because Floci's mailbox keeps no destination for a raw message and the Bcc header is cut.
- **Redelivery is checked with a message that has a Message-ID**, because wrangler's local email route requires one, so provider-id deduplication of a message without one is covered by `api`'s unit tests only.
