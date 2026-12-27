# Toolchain

The pinned toolchain, the workspace lints, the comment gate and `deny.toml`. Paths are relative to the repository root.
The commands to run and the dependency rules are in [AGENTS.md](../AGENTS.md).

## Code map

| Concern | Where |
| --- | --- |
| Toolchain pin | `rust-toolchain.toml` |
| Lints and package fields | `Cargo.toml` → `[workspace.lints]`, `[workspace.package]` |
| Tailwind CSS pin | `crates/api/tailwind-version`, installed by `.github/scripts/tailwind.sh` |
| Licences and advisories | `deny.toml` |

## Rules

- **The toolchain is one exact stable release, never the floating `stable` channel**, so every machine and CI use the same compiler and lints. An update changes `channel` and fixes what the lints report in the same change.
- **Building a gateway needs the Tailwind CSS command line at the pinned version.** `build.rs` downloads nothing, so a build works offline and runs no program nobody installed; without the tool it stops and names the script.
  - A version update regenerates `crates/api/pages/`.
- **Every crate takes the workspace's package fields and lints.** Only the crates with their own releases set a `version` ([architecture.md](architecture.md)).
- **The clippy allows in `Cargo.toml` are permanent, and no line is added to them**:
  - `missing_errors_doc` and `missing_panics_doc` ask for the doc comments the comment rule bans;
  - `too_many_lines`, because a dispatch over many cases is one long match;
  - `module_name_repetitions`, because a module names its error enum after itself.
- **`rustfmt.toml` holds only options stable `rustfmt` applies**, because stable ignores the others with a warning.
- **The comment gate is written twice**, as `rg` in AGENTS.md and as `grep` in `.github/workflows/ci.yml`. A change to the allowed prefixes changes both.
- **CI builds with `CARGO_PROFILE_DEV_DEBUG: line-tables-only`**, because full debug info in every test program fills the runner's disk.
- **`deny.toml` works out licences for the targets in `[graph]` only**, so a licence another platform pulls in never counts. `allow` holds only licences the graph holds, each compatible with AGPL-3.0-or-later.
  - `about.toml` accepts the same licences for the list a release carries, so a licence added to one is added to both.
  - An advisory with no upgrade is an `ignore` entry whose `reason` names the crates that pull it in, and goes with the upgrade that clears it.

## Deliberate limits

- **A green run on one machine proves that machine's target only.** Code for another target is checked by building for it, locally or in CI.
