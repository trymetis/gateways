# The `metis-gateway` command line

The command in `crates/cli` that manages a gateway from any machine: its commands, what it reads and prints, and how it makes an avatar. Paths are relative to the repository root.
The admin routes it calls are in [contract.md](contract.md), and the end-to-end runner that sets itself up with it in [e2e.md](e2e.md).

## Code map

| Concern                   | Where                                                                       |
| ------------------------- | --------------------------------------------------------------------------- |
| Commands                  | one file each under `crates/cli/src/commands/`, in the folder of its group  |
| Shared flags              | `crates/cli/src/args.rs` → `GlobalArgs`                                     |
| Address and admin key     | `crates/cli/src/target.rs` → `admin_api`                                    |
| Admin routes              | `crates/cli/src/api.rs` → `AdminApi`                                        |
| Results, as text and JSON | `crates/cli/src/output.rs` → `print_json`, `print_table`, `print_record`    |
| Errors and their codes    | `crates/cli/src/error.rs` → `CliError`; `api.rs` → `ApiError::code`         |
| Avatars                   | `crates/cli/src/avatar.rs` → `from_file`                                    |

## Rules

- **A command is one file holding its arguments and its `run`**, and its group's file lists it. What several commands share lives beside `main.rs`.
- **The command never depends on Metis.** Metis's own `metis` command runs it and reads its JSON, so the JSON is a contract.
  - Every answer is one object with `version` and the result under a name for what it is; an action with nothing to show answers `version` alone.
  - A change that breaks a reader raises `VERSION` in `output.rs`.
- **With `--json` every outcome is JSON on standard output, a mistyped command included**: an error is `{ "version", "error": { "code", "message" } }`.
  - Without it, the result goes to standard output and an error to standard error.
  - The exit status is 0 for a result, 1 for a failure and 2 for a command that cannot be read.
- **A secret is read from the environment only, never from an argument**, because arguments show in the process list and the shell's history: `METIS_GATEWAY_ADMIN_KEY`, and `METIS_ACCOUNT_PASSWORD` for a new account's first password.
- **The gateway is named by `--url`, or by `METIS_GATEWAY_URL` without it**, and nothing is kept on disk.
- **The gateway's address is a `GatewayUrl`** ([contract.md](contract.md)), so the admin key never crosses a network in the clear, and a redirect is never followed.
- **Every admin route has a command**, and a new route brings its command in the same change.
- **What cannot be undone asks first**: deleting a client and purging an account. `-y` or `--yes` answers for the person, and without it a run with `--json` or without a terminal refuses.
- **An argument is parsed into its `contract` type**, so a wrong name, id, domain or address is refused before any request.
- **An answer that is not a gateway's is `not_a_gateway`, never a success**: an action counts as done only on the status its route answers.
- **An avatar is made from any image the `image` crate reads in Rust alone**: PNG, JPEG, WebP, GIF, BMP, TIFF and ICO.
  - The photo's own rotation is applied, the centre square is kept, and an animation gives its first frame.
  - Transparency is painted over with `--fill`, white by default, because an app draws an avatar with nothing behind it, and a dark logo would vanish on a dark theme.
  - `--fill none` keeps it, and colours are then weighted by their opacity while the image shrinks, so a hidden colour leaves no dark edge.
  - `--fill` takes its colour without a `#` too, because a shell reads an unquoted `#` as a comment.
  - `image` writes WebP without loss only, so `image-webp` encodes it, at the best quality in `QUALITIES` that fits `MAX_AVATAR_BYTES`.

## Deliberate limits

- **HEIC and AVIF are not read**, because their decoders are C libraries; SVG is not, because it is a drawing and not an image.
