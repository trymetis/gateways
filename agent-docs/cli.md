# The `metis-gateway` command

The command in `crates/cli` that sets up and manages a gateway from any machine: what it reads and prints, how it sets up each gateway, and how it makes an avatar. Paths are relative to the repository root.
The gateways are described in [resend.md](resend.md), [ses.md](ses.md) and [cloudflare.md](cloudflare.md), and the admin routes it calls in [contract.md](contract.md).

## Code map

| Concern | Where |
| --- | --- |
| Commands | one file each under `crates/cli/src/commands/` |
| Address, admin key and admin routes | `crates/cli/src/target.rs`; `crates/cli/src/api.rs` → `AdminApi` |
| Text and JSON | `crates/cli/src/output.rs`, `answer.rs`, `error.rs` |
| Setting up a gateway | `crates/cli/src/{cloudflare,ses,resend}.rs` → `Site`, each with a folder of its parts |
| Finding a gateway by its domain | `crates/cli/src/deployed.rs` → `Deployed` |
| Downloading a release | `crates/cli/src/release.rs` → `Release` |
| Settings `set` takes | `crates/cli/src/setting.rs` → `Change` |
| Avatars | `crates/cli/src/avatar.rs` |

## How it works

- **`add` describes the gateway as it should be.** The first run makes everything and answers the admin key and a client; a later run updates it and keeps its data, its keys and every setting it is not given again.
- **Nothing is kept on disk.** Everything a gateway owns is named `metis-gateway-` and its domain, so it is found again by looking for it.
- **On Cloudflare** `add` makes the database and the bucket, uploads the Worker as the release's `wrangler.toml` describes it, and routes the domain's mail last, once the gateway answers.
- **On AWS** `add` makes everything but the database: a bucket, a role, a function with a public address, a topic for delivery events, a daily job and a receipt rule.
- **For Resend** `add` prepares the domain and the webhook and starts nothing. It answers `run`: the image, port, volume and settings to start the container with.
  - `--webhook-url` gives the webhook an address of its own, such as a tunnel's to a private gateway, and `--no-webhook` leaves it out.

## Rules

### What it reads and prints

- **The command never depends on Metis.** Metis's own `metis` runs it and reads its JSON, so the JSON is a contract, and a change that breaks a reader raises `VERSION` in `output.rs`.
- **With `--json` every outcome is one JSON object on standard output, a mistyped command included.** Progress always goes to standard error. The exit status is 1 for a failure and 2 for a command that cannot be read.
- **A secret is read from the environment only**, because arguments show in the process list and the shell's history.
- **What cannot be undone or stops mail asks first.** `--yes` answers, and without it a run with `--json` or without a terminal refuses.
- **An action counts as done only on the status its route answers**; anything else is `not_a_gateway`. A redirect is never followed, so the admin key goes nowhere else.
- **Every admin route has a command**, and a new route brings its command in the same change.

### Every gateway

- **The admin key and the client are answered once, by the run that creates the gateway**, because it keeps only their hashes. When that run fails after the deployment it answers `unfinished`: another `add` finishes it, and `rotate admin-key` gives a new key.
- **A download is checked against the sha256 GitHub publishes for it**, and one without it is refused.
- **`status` names a newer release when GitHub has one.** When GitHub does not answer within 5 seconds it says so on standard error and shows the rest.
- **`set` refuses a value the gateway would not start with**, by reading the settings through `stores`' own structs with the change made.
- **`set`, `rotate` and `status` first take the gateway whose settings are in the environment**, then look on every account whose keys are set, Cloudflare before AWS.
  - On AWS only one region is searched, the one AWS is set to. `--region` names another and leaves the other accounts out. The refusal says which region was searched.
- **A DNS record is added unless one like it stands.** A second SPF record, or an MX record beside another provider's, its own already there included, is answered with `added` false for a person to settle.
  - For AWS and Resend that needs `CLOUDFLARE_API_TOKEN` and the domain in a zone there; otherwise every record is answered with `added` false.
  - Cloudflare asks for a long TXT record as one quoted string and lists it as several, so the two are compared joined and without quotes. A DNS crate refuses the first, which is over DNS's 255 characters a string.
- **Something of the same name that belongs to another domain is refused**, never taken over.

### Cloudflare

- **Its API is called by hand in `cloudflare/api.rs`**, because no maintained crate covers Worker uploads, D1, Email Routing and Email Sending.
- **`--purge` cancels unfinished uploads before it deletes the bucket**, because Cloudflare counts them as content and lists none of them among the files.
  - Its own API cannot cancel one, so that goes through R2's S3 API (`cloudflare/uploads.rs`), signed with the token: its id is the access key and its SHA-256 the secret.
- **A Worker's settings are sent whole, with each one not being changed as `inherit`**, so a secret nobody can read back survives.
- **Without `--addresses` the first run sends every address to the gateway and later runs leave the routes alone**; with it, those addresses are the only ones.
- **Drive links need an R2 key**, which `add` reads from `R2_ACCESS_KEY` and `R2_SECRET`.

### AWS

- **`DATABASE_URL` picks the release's build, Postgres or libSQL.** A file on EFS needs a network the command does not set up.
- **The receipt rule joins the active rule set**, and a set is made only when none is active, because an account has one.
- **DKIM records are read through SES's older API**, because the Rust SDK refuses the newer one's answer when no MAIL FROM domain is set.
- **Removing leaves the domain's SES identity**, because something else may send from it.

### Resend

- **A container's settings live only in its environment, so `add`, `set` and `rotate` read them there and answer a whole new `run`**, which counts once the container starts again with it.
  - The environment does not say which image runs, so `set` and `rotate` answer a null `image`, and the line they print reads it from the container.
- **`run`'s port is the one in `RESEND_LISTEN`**, and `set` takes the settings only Resend's gateway has, listed in `crates/cli/src/resend/environment.rs` → `OwnSettings`. It refuses them for a gateway elsewhere.
- **When the webhook or the domain is on Resend and the settings are not in the environment, `add` asks before making new keys**, because new keys sign everyone out.
  - The domain counts because a gateway without a webhook leaves nothing else there. A domain added by hand is asked about too.
- **An `http` address with no webhook address is refused**, because Resend cannot reach a private one and mail would only seem to be set up.
- **The webhook's own address is kept as `RESEND_WEBHOOK_URL`, which the gateway does not read**, so a later `add` or `remove` finds the webhook. `add` deletes the one it replaces.
- **`client` is null**, because the gateway is not running yet; `client create` makes one once it is.
- **Receiving is turned on with a request of our own**, because `resend-rs` cannot change a domain's capabilities.
- **`remove` deletes the webhook only.** The container and its data are the person's, and something else may send from the domain.

### Avatars

- **An avatar is made from any image the `image` crate reads in Rust alone**, turned upright, cropped to its centre square and written as the best WebP that fits the limit.
- **Transparency is painted over, in white unless `--fill` says otherwise**, because a dark logo would vanish on a dark theme. `--fill none` keeps it.
- **`image-webp` encodes it**, because `image` writes WebP without loss only.

## Deliberate limits

- **On Cloudflare the domain is a whole zone**, never a subdomain, because Email Routing is set up on the zone.
- **Rotating the signing key on Cloudflare drops the old one at once**, because it cannot be read back; a notification on its way is refused by a client that has fetched the new key.
- **`remove cloudflare --purge` deletes files one by one**, so a large drive takes long.
- **No test calls Cloudflare**, so a change to what the command asks of it is checked by hand on an account. The token needs Workers Scripts, D1, Workers R2 Storage and Email Sending on the account, and Email Routing Rules, Zone Settings, DNS and Zone Read on the zone.
- **HEIC and AVIF are not read**, because their decoders are C libraries.
