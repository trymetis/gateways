# The `metis-gateway` command line

The command in `crates/cli` that sets up and manages a gateway from any machine: its commands, what it reads and prints, how it deploys, and how it makes an avatar. Paths are relative to the repository root.
The admin routes it calls are in [contract.md](contract.md), the Worker it deploys in [cloudflare.md](cloudflare.md), and the end-to-end runner that sets itself up with it in [e2e.md](e2e.md).

## Code map

| Concern                   | Where                                                                       |
| ------------------------- | --------------------------------------------------------------------------- |
| Commands                  | one file each under `crates/cli/src/commands/`, in the folder of its group  |
| Shared flags              | `crates/cli/src/args.rs` → `GlobalArgs`                                     |
| Address and admin key     | `crates/cli/src/target.rs` → `admin_api`                                    |
| Admin routes              | `crates/cli/src/api.rs` → `AdminApi`                                        |
| Results, as text and JSON | `crates/cli/src/output.rs` → `print_json`, `print_table`, `print_record`    |
| Errors and their codes    | `crates/cli/src/error.rs` → `CliError`; `api.rs` → `ApiError::code`         |
| Releases                  | `crates/cli/src/release.rs` → `Release`                                     |
| Settings `set` accepts    | `crates/cli/src/setting.rs` → `Change`                                      |
| Cloudflare                | `crates/cli/src/cloudflare.rs` → `Site`; its calls in `cloudflare/api.rs`   |
| Mail routes on Cloudflare | `crates/cli/src/cloudflare/routing.rs` → `plan`, `removal`                  |
| Avatars                   | `crates/cli/src/avatar.rs` → `from_file`                                    |

## Rules

- **A command is one file holding its arguments and its `run`**, and its group's file lists it. What several commands share lives beside `main.rs`.
- **The command never depends on Metis.** Metis's own `metis` command runs it and reads its JSON, so the JSON is a contract.
  - Every answer is one object with `version` and the result under a name for what it is; an action with nothing to show answers `version` alone.
  - A change that breaks a reader raises `VERSION` in `output.rs`.
- **With `--json` every outcome is JSON on standard output, a mistyped command included**: an error is `{ "version", "error": { "code", "message" } }`.
  - Without it, the result goes to standard output and an error to standard error. Progress goes to standard error either way.
  - The exit status is 0 for a result, 1 for a failure and 2 for a command that cannot be read.
- **A secret is read from the environment only, never from an argument**, because arguments show in the process list and the shell's history: `METIS_GATEWAY_ADMIN_KEY`, `METIS_ACCOUNT_PASSWORD` for a new account's first password, and `CLOUDFLARE_API_TOKEN`.
- **The gateway is named by `--url`, or by `METIS_GATEWAY_URL` without it**, and nothing is kept on disk.
- **The gateway's address is a `GatewayUrl`** ([contract.md](contract.md)), so the admin key never crosses a network in the clear, and a redirect is never followed.
- **Every admin route has a command**, and a new route brings its command in the same change.
- **What cannot be undone or stops mail asks first**: deleting a client, purging an account, removing a gateway, and taking an address whose mail goes elsewhere. `-y` or `--yes` answers for the person, and without it a run with `--json` or without a terminal refuses.
- **An argument is parsed into its `contract` type**, so a wrong name, id, domain or address is refused before any request.
- **An answer that is not a gateway's is `not_a_gateway`, never a success**: an action counts as done only on the status its route answers.
- **`add` describes the gateway as it should be, so running it again updates it**, keeping its data, its keys and every setting it is not given again.
  - `adminKey` and `client` are answered only by the run that creates the gateway, because it keeps the admin key as a hash.
  - A first run that fails after the deployment answers `unfinished`: another `add` finishes it, `rotate admin-key` gives a new admin key, and `client create` the client.
- **A download is checked against the sha256 GitHub publishes for the release's file**, and one without it is refused.
- **`set` refuses a name no gateway reads and a value it would not start with**, by reading the settings through `stores`' own structs with the change made.
  - The domain, the address and the keys belong to `add` and `rotate`.
- **Cloudflare's API is called by hand in `cloudflare/api.rs`**, because no maintained Rust crate covers Worker uploads, D1, Email Routing and Email Sending.
- **A Worker's settings are sent whole, each one not being changed as `inherit`**, so one version carries the change and a secret nobody can read back survives.
  - Everything the gateway creates is named `metis-gateway-` and the domain with dashes for dots, so it is found again with nothing kept on disk; a Worker of that name holding another domain is refused.
- **`add cloudflare` deploys what the release's `wrangler.toml` says**: its bindings, compatibility date and daily job.
- **Received mail comes last, once the gateway answers.** Without `--addresses` the catch-all rule goes to the gateway on its first run, and a later run leaves the routes as they are; with it, those addresses are the only ones.
- **A DNS record is added unless one like it stands.** A domain keeps its own DMARC policy, and a second SPF record is never put beside the first: it is answered with `added` false, for a person to merge.
- **Drive links on Cloudflare need an R2 key, which `add` reads from `R2_ACCESS_KEY` and `R2_SECRET`**; without them the drive relays.
- **An avatar is made from any image the `image` crate reads in Rust alone**: PNG, JPEG, WebP, GIF, BMP, TIFF and ICO.
  - The photo's own rotation is applied, the centre square is kept, and an animation gives its first frame.
  - Transparency is painted over with `--fill`, white by default, because an app draws an avatar with nothing behind it, and a dark logo would vanish on a dark theme.
  - `--fill none` keeps it, and colours are then weighted by their opacity while the image shrinks, so a hidden colour leaves no dark edge.
  - `--fill` takes its colour without a `#` too, because a shell reads an unquoted `#` as a comment.
  - `image` writes WebP without loss only, so `image-webp` encodes it, at the best quality in `QUALITIES` that fits `MAX_AVATAR_BYTES`.

## Deliberate limits

- **The domain is a whole zone on the Cloudflare account**, never a subdomain of one, because Email Routing is set up on the zone.
- **Rotating the signing key on Cloudflare drops the old one at once**, because its value cannot be read back; a notification already on its way is refused by a client that has fetched the new key.
- **Removing with `--purge` deletes R2 files one by one**, waiting whenever Cloudflare limits the rate, so a large drive takes long.
- **No test calls Cloudflare.** The token needs Workers Scripts, D1, Workers R2 Storage and Email Sending on the account, and Email Routing Rules, Zone Settings, DNS and Zone Read on the zone; that list comes from Cloudflare's documentation and is unconfirmed.
- **HEIC and AVIF are not read**, because their decoders are C libraries; SVG is not, because it is a drawing and not an image.
