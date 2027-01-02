# End-to-end tests

The runner in `crates/e2e`, which starts a gateway with everything it needs and tests it from outside, the test gateway in `crates/gateway-test`, and the workflow that runs them. Paths are relative to the repository root.
The gateways are described in [resend.md](resend.md), [ses.md](ses.md) and [cloudflare.md](cloudflare.md), and the command that sets them up in [cli.md](cli.md).

## Code map

| Concern | Where |
| --- | --- |
| Command line of the runner | `crates/e2e/src/bin/e2e.rs` |
| Starting each gateway | `crates/e2e/src/stack/{test,resend,ses,cloudflare}.rs` → `run` |
| The checks | `crates/e2e/src/runner.rs` → `run`, and one module per resource |
| Stand-ins for the providers | `crates/e2e/src/local/{resend,ses,cloudflare}.rs`; for GitHub, `local/github.rs` |
| Control API | `crates/e2e/src/control.rs`; the test gateway's own in `crates/gateway-test/src/control.rs` |
| Test gateway | `crates/gateway-test/src/main.rs`, its pretend provider in `post.rs` |
| Test certificate authority | `crates/e2e/tls/`, trusted by `.github/scripts/e2e-trust.sh` |
| Workflow | `.github/workflows/e2e.yml` |

## How it works

- **`e2e <gateway>` starts the gateway and everything around it, runs the checks, and stops what it started**, the same way in CI and on a developer's machine. `e2e running` checks a gateway that runs already.

  ```bash
  cargo build -p metis-gateway-e2e -p metis-gateway-cli
  target/debug/e2e resend --binary <a static build of the gateway>
  ```

- **Every program it starts is the real one**: the `metis-gateway` command sets up the Resend and SES gateways as a person would, and the gateway is the build a release ships.

| Gateway | Runs in | Around it |
| --- | --- | --- |
| `test` | its own process | nothing |
| `resend` | its image, with the settings the command answered | a stand-in for Resend |
| `ses` | Floci, which emulates AWS and runs the function as a process | Postgres in a container, and the parts of SES Floci lacks |
| `cloudflare` | `wrangler dev` | the parts of Email Routing, Email Sending and R2 wrangler lacks |

- **The checks create a client and two accounts, sign in through the pages over HTTP, and test only the resources the gateway serves.** Mail goes from one account to the other, so the provider, real or not, brings it back.
- **What only a provider can start, such as a bounce, goes through the control API.** Each stand-in says what its provider can do, and the runner skips the rest.
- **Logs and state are in `target/e2e/<gateway>/`.**

## Rules

### The runner

- **It touches a gateway only from outside**: over HTTP, and through the `metis-gateway` binary, never its code. It depends on no gateway crate.
- **The command gets no variable from the shell that started the runner**, so a developer's real keys never reach a test.
- **Each admin route is also called directly once**, so a fault in the command and one in the gateway fail different checks.
- **The storage limit is 1000 bytes**, so a real file fills the drive and meets the refusal past it.
- **Each gateway the runner starts must send files the way its setup means to test**, by link or by relay, because the drive checks pass either way.
- **An attachment is checked at each side of the provider and not around the loop**: the bytes the provider was given, and the bytes received from outside.
- **Notifications go to `https://hooks.kilnworks.test`, because a public address takes `https` only.** The gateway trusts the test CA through the system's store; without `--receiver-listen` the check is skipped.
  - `crates/e2e/tls/generate.sh` keeps no CA key, so nobody can sign another site's certificate for a machine that trusts the CA.

### The stand-ins

- **For every gateway it starts, the runner plays GitHub too** (`local/github.rs`, through `HTTPS_PROXY`), because the command has no option for another address. `add` finds the build under test there, and `status` a newer release. Its certificate is made for one run, and only the command trusts it.
- **The release is version 9.9.9**, so the image it names never stands in for a published one.
- **Resend's stand-in follows Resend's OpenAPI spec.** It starts with no domain and no webhook, so mail moves only once the command has set both up.
  - As Resend does, it replaces the Message-ID and answers none while an email is queued, which Resend's docs do not say.
  - Its `email.failed` event names no Message-ID, as Resend documents.
- **SES's stand-in reads from Floci what the command set up**, the receipt rule and the topic, and does what Floci does not: publish the DKIM records and wait until they verify the domain, deliver mail, give looped mail SES's Message-ID and report deliveries.
- **R2's links go through a stand-in to wrangler's own S3 address**, which checks their signature (`local/cloudflare/storage.rs`). The stand-in lists an upload's parts and answers a download's name and type, which wrangler cannot, so no test proves either on R2.
  - That address needs keys in `wrangler.toml`, so the runner writes a copy of the shipped one with them.
- **Cloudflare's stand-in reads sends from wrangler's Local Explorer** and their attachments from the files wrangler saves.
  - A send with a header Cloudflare refuses is not delivered and fails the checks, because wrangler takes any header.

### The test gateway

- **It is a real gateway with a pretend mail provider**, so a client's tests meet the same storage, search and sign-in code as in the others. Mail to other domains goes nowhere.
- **It relays files unless `STORAGE_TRANSFER` is `links`**, and then answers links to itself under `/storage`, which end with their time and their upload as a bucket's do, and which a page of any site may use. The runner starts it that way.
- **It starts with no settings and an empty temporary folder**, at `http://localhost:8080` with the admin key `mgk_test`. Every `GATEWAY_*`, `DRIVE_*` and `STORAGE_*` variable still applies.
- **Its control API asks for no key**, so it listens on `127.0.0.1` unless `TEST_LISTEN` says otherwise.
- **It never depends on `crates/e2e`**, which brings in the AWS SDKs, so both write the control API's JSON.

### CI

- **Every push and pull request runs the test gateway.** So does a tag that releases the command. The others run by hand, on any branch, and for the tag that releases them.
- **SES runs on an arm64 machine**, because the command deploys the arm64 release. Floci ignores the architecture, so another machine tests its own build.

## Deliberate limits

- **Floci checks no role's policy**, so what the gateway may do is proven only on AWS.
- **Mail with a binary attachment is not looped back to the Worker**, because wrangler's local `send_email` cannot carry one.
- **A Bcc recipient of an SES send is not looped back**, because Floci keeps no destination for a raw message.
- **A message without a Message-ID is not redelivered here**, because wrangler refuses one; `api`'s unit tests cover it.
