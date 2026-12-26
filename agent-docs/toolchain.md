# Toolchain

The pinned stable toolchain and how it moves, the workspace lints and their allows, formatting, the comment gate and `deny.toml`. Paths are relative to the repository root.
The everyday commands and the dependency rules are in [AGENTS.md](../AGENTS.md).

## Code map

| Concern                 | Where                                                                                     |
| ----------------------- | ----------------------------------------------------------------------------------------- |
| Toolchain pin           | `rust-toolchain.toml` → `channel`, `components`, `targets`, `profile`                      |
| Workspace settings      | `Cargo.toml` → `[workspace.package]`                                                       |
| Workspace lints         | `Cargo.toml` → `[workspace.lints.rust]`, `[workspace.lints.clippy]`; each crate's `[lints]` |
| Tailwind CSS pin        | `crates/api/tailwind-version`; installed by `.github/scripts/tailwind.sh`                 |
| Formatting              | `rustfmt.toml`                                                                            |
| Comment gate            | the `rg` line in [AGENTS.md](../AGENTS.md) §3                                             |
| Licences and advisories | `deny.toml` → `[graph]`, `[advisories]`, `[licenses]`                                     |

## Rules

- **The toolchain is one exact stable release, never the floating `stable` channel**, with `rustfmt` and `clippy` on the minimal profile, so every machine and CI build with the same compiler and lints.
  - CI has no toolchain step, because `rustup` reads the same file; an update changes `channel` alone and fixes what the lints report in the same change.
- **The toolchain carries the `wasm32-unknown-unknown` target**, which the Cloudflare Worker builds for; `deny.toml`'s `[graph]` lists it with the glibc Linux targets and the musl ones the native releases build for.
- **Building `crates/api`, and so every gateway, needs the Tailwind CSS command line at the version `crates/api/tailwind-version` names**; `.github/scripts/tailwind.sh` installs it into Cargo's `bin` folder as `tailwindcss-<version>` after checking its checksum, unless the `PATH` already has it.
  - `build.rs` downloads nothing, so a build works offline and runs no program nobody installed; without the tool it stops and names the script.
  - A version update changes `tailwind-version` and regenerates `crates/api/pages/`.
- **Every crate takes the workspace's package fields and lints** (`edition.workspace = true` and the rest, `[lints] workspace = true`), so no crate sets its own edition, licence or lint level.
  - A library crate sets no `version`, so Cargo reads it as `0.0.0`; each gateway crate with its own releases sets one, and so does `crates/cli` ([architecture.md](architecture.md)).
- **`unsafe_code` is forbidden and `clippy::pedantic` and `clippy::nursery` are denied in the workspace, with these also set**:
  - Rust's `missing_debug_implementations`, so every public type implements `Debug`;
  - Clippy's `as_conversions`, so no number is converted with `as`;
  - Clippy's `allow_attributes` and `allow_attributes_without_reason`, so an exception is an `#[expect(…, reason = "…")]` on its item.
- **Four allows are permanent, and no line is added to them**:
  - `missing_errors_doc` and `missing_panics_doc`, which ask for doc comments the comment rule bans;
  - `too_many_lines`, since a dispatch over many cases is one long match;
  - `module_name_repetitions`, since each module names its error enum after itself (`MailError` in `mail`).
- **`rustfmt.toml` holds only options stable `rustfmt` applies**; an unstable option is ignored with a warning on stable, so it is never added.
- **The comment gate has one spelling per place it runs**: the `rg` line in AGENTS.md and the matching CI step. A change to the allowed prefixes changes both.
- **CI builds with `CARGO_PROFILE_DEV_DEBUG: line-tables-only`**, because full debug info in every test program fills the runner's disk; a failing test still names its file and line, and a local build keeps full debug info.
- **`deny.toml` works the licences out for the targets the workspace ships, listed in `[graph]`**, so a licence only another platform pulls in never counts.
  - `allow` holds only licences the graph holds, each compatible with AGPL-3.0-or-later; a dependency offering several licences is taken under a compatible one.
  - Yanked crates are denied.
  - An advisory with no upgrade is an `ignore` entry whose `reason` names the crates that pull it in; an upgrade that clears it removes the entry.

## Deliberate limits

- **A green run on one machine proves that machine's target only.** Code compiled for another target is checked by building for that target, locally or in CI.
