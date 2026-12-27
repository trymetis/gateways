# AGENTS.md

> What every change follows. Each part's detail lives in one doc under [`agent-docs/`](agent-docs/) (index in §8): read the doc for the part you touch before changing it.

## 1. Project

- **metis-gateways is a Rust workspace, licensed AGPL-3.0-or-later ([LICENSE](LICENSE)).**

## 2. Boundaries

- **Never** widen an error type, relax a lint or weaken a check to make a test pass. Fix the test or raise the problem.
- **Never** commit secrets, tokens, credentials or real personal data, in the repository or in a fixture.
- Do not add a crate to the workspace, or an architecture layer inside one, without asking.

## 3. Toolchain and verifying

- **One pinned stable toolchain in `rust-toolchain.toml`; rustup installs it on first use, and it changes only on request** ([toolchain.md](agent-docs/toolchain.md)).
- **Building a gateway needs Tailwind CSS at a pinned version; `.github/scripts/tailwind.sh` installs it once** ([toolchain.md](agent-docs/toolchain.md)).
- **After a change to Rust code, run these five and fix what they report**; `cargo test -p <crate>` is the fast loop. The comment gate passes when it prints nothing.

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo deny check
! rg -n -g '*.rs' '^\s*//' . | rg -v '//\s*(NOTE|TODO|FIXME):'
```

## 4. Dependencies

- **A dependency used by more than one crate is declared once, in the root `Cargo.toml`'s `[workspace.dependencies]`, and each crate takes it with `cargo add -p <crate> <dep>`, which inherits the root entry as `dep = { workspace = true }`.**
  - A root entry carries only the features every crate using it needs, and `default-features = false` where any crate turns them off; a crate adds features with `-F`, never removes them.
  - A dependency only one crate uses is added to that crate with `cargo add -p <crate>`, and belongs in the root table once a second crate needs it.
  - The root table is the only dependency block edited by hand; every other change goes through `cargo add` and `cargo rm`. `Cargo.lock` is committed.
- **A new dependency's licence is checked for AGPL-3.0-or-later compatibility and added to `deny.toml`'s `allow` in the same change**, which allows only the licences the graph holds ([toolchain.md](agent-docs/toolchain.md)).
- **Facts about a crate come from its documentation or source**, at the version the lockfile holds, never from memory.

## 5. Code

- **No doc comments and no explanatory inline comments.** The only comments are decisions a reader cannot recover from the code, prefixed `NOTE:`, `TODO:` or `FIXME:`, two lines at most.
  - A `NOTE:` that paraphrases the code, restates a fact visible in the code or the tests, or justifies an obvious choice is deleted, and its reasoning goes in the commit message or a test name.
  - A comment that needs a third line means the code under it changes. When in doubt, rename or restructure.
- **`clippy::pedantic` and `clippy::nursery` are denied, and `unsafe_code` is forbidden.** No line is added to the workspace allows ([toolchain.md](agent-docs/toolchain.md)); `#[allow]` is not used, and a lint restructuring cannot satisfy takes `#[expect(lint, reason = "…")]` on the one item it concerns.
- **Imports and formatting are `cargo fmt --all`'s**, never done by hand.
- **Errors are values.** Each module has its own `thiserror` enum, and distinct failures get distinct variants, because the caller handles them differently. `unwrap`, `expect` and `panic!` are for tests.
- **Help text for a binary's command line is `#[doc = "…"]` on the `clap` struct and its fields.**
- **User-facing text is in sentence case and names no library, crate or file format a person never works with.**

## 6. Testing

- **Red, then green.** A test fails for the right reason before the code makes it pass, and no test is trivial.
- **A change to a parser, a wire format or a public interface carries a test that fails before it and passes after.**
- **A module's unit tests live in `<module>/tests.rs`, declared at the end of `<module>.rs` as `#[cfg(test)] mod tests;`**, so a module file holds only its code.
- **Names are sentences about behaviour**: `an_expired_token_is_refused`, never `test_token`. One subject per test.
- **No mocking framework.** Dependencies are traits, with handwritten fakes, a fixed clock and a temporary directory.
- **Tests never touch a real service, account or secret.**
- **Fixtures hold invented names and addresses, and every field off its default**, so code reading the wrong field disagrees in every field.
- **Expected values are written out in the test**, never derived from the code under test. A pure function with an invariant (a round trip, an order, a bound) is tested as a property with `proptest`.

## 7. Commits

- Conventional commits (`feat:`, `fix:`, `refactor:`, `test:`, `docs:`, `build:`, `chore:`), scoped where it helps: `feat(api):`.
- Subject in the imperative, under 72 characters; the body says why when the diff does not.
- Branch from `main` as `feat/<short-name>` or `fix/<short-name>`.
- The five checks pass before a commit is offered. Commit or push only when asked.

## 8. Domain docs

| Doc                                     | Domain                                                               |
| --------------------------------------- | -------------------------------------------------------------------- |
| [toolchain.md](agent-docs/toolchain.md) | the stable pin, lint allows, formatting, the comment gate, `deny.toml` |
| [contract.md](agent-docs/contract.md)   | the `/v2` contract: resources, accounts, sign-in, routes, subscriptions, errors, spec |
| [architecture.md](agent-docs/architecture.md) | the crates, how a gateway is assembled, settings, logs, types, pages, releases |
| [db.md](agent-docs/db.md)               | the `Database` trait, the `Sql*` structs, drivers, migrations        |
| [resend.md](agent-docs/resend.md)       | the container gateway: build features, settings, sending, webhooks, the poll, the image |
| [ses.md](agent-docs/ses.md)             | the Lambda gateway: build features, settings, event dispatch, sending, receipt and sending events |
| [cloudflare.md](agent-docs/cloudflare.md) | the Worker gateway: bindings, settings, per-event assembly, hashing, sending, Email Routing |
| [cli.md](agent-docs/cli.md)             | the `metis-gateway` command: its commands, secrets, JSON, setting up on Cloudflare, AWS and Resend, and avatars |
| [e2e.md](agent-docs/e2e.md)             | the end-to-end runner, how it starts each gateway, the stand-ins for the providers, the test gateway, the e2e workflow |

### Writing AGENTS.md and agent-docs

- **AGENTS.md holds what any session may need; the docs hold what the code cannot say** (the why, flows across files, traps, limits, what is unconfirmed or checked by CI only), never a line-by-line description.
- **Point to code by exact path and symbol** (`crates/<crate>/src/<module>.rs` → `function_name`), and never copy what the code lists (table entries, enum variants, package lists).
- **Each fact has one home**; other docs link to it.
- **One rule per bullet, the rule first and in bold, mechanism in sub-bullets; every line under 350 characters.** Every doc has a title, a scope paragraph naming what it covers, what its paths are relative to and the related docs, then `## Code map`, `## How it works`, `## Rules` and `## Deliberate limits`, leaving out an empty one.
  - A change is worked into the section it belongs to, rewriting what stands there; a rule is not added to the end of a list.
- **The voice rules apply to this file, `agent-docs/`, `README.md` and every `NOTE:`.**
  - Present state, with no changelog framing: no "now", "previously", "used to", "no longer", "moved to". History lives in git; removed material is deleted.
  - A decision and its reason are stated once, and facts positively, with no hedging of a factual claim; a negative only guards a real trap or invariant.
- **A change that makes a line of this file or a doc wrong updates it in the same change.**
