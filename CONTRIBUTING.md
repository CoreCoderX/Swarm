# Contributing to Swarm

Read `AGENTS.md` first. It is the engineering contract for this repository; `TASK.md`
says what to build and in which order.

## Development setup

1. Install the prerequisites listed in `README.md`.
2. Run `just setup`. It installs JavaScript dependencies from the lockfile and points
   git at `.githooks` so the pre-commit checks run locally.

## Day-to-day workflow

- Branch from `main` using a short descriptive name. Phase work uses
  `phase/<n>-<name>` and is merged only after human approval of the phase gate.
- Keep pull requests small and focused; one logical change per PR. Refactors are
  separate from behavior changes.
- Use [Conventional Commits](https://www.conventionalcommits.org/): `feat:`, `fix:`,
  `perf:`, `refactor:`, `test:`, `docs:`, `build:`, `ci:`, `chore:`.
- Every behavior change comes with a test that fails before and passes after. Bug
  fixes start with a failing regression test.
- Record non-trivial technical decisions as an ADR in `docs/adr/` (copy
  `docs/adr/template.md`; the next free four-digit number wins).
- Append an entry to `PROGRESS.md` after each task using the format in `AGENTS.md`
  §0.5. The file is append-only.

## Checks

```sh
just check          # full workspace: intended for CI and pre-PR verification
just check <crate>  # narrow Rust check (fmt, clippy, tests for one package) + all other gates
```

`just check` runs:

- `cargo fmt --check`, Clippy with `-D warnings` (all targets, all features), tests;
- `xtask hygiene` (forbidden markers, skipped/ignored tests) and `xtask secrets`;
- `cargo deny check` (licenses, bans, advisories, sources) and `cargo audit`;
- UI formatting, ESLint, TypeScript type-checking, and unit tests;
- generated-artefact freshness checks once bindings exist.

The pre-commit hook runs formatting, the hygiene and secret scanners, Clippy on
changed Rust packages, and Prettier/ESLint on staged frontend files.

### Shared-machine etiquette (`AGENTS.md` §16)

- Pass `-j 2` to every `cargo` command.
- Run one Cargo process at a time; never queue background builds.
- Prefer narrow package selections (`-p <crate>` or `just check <crate>`).
- Delete scratch files when finished and keep `target/` small.

## Code rules that reviewers enforce

- Rust: no `unsafe`, no `unwrap`/`expect`/`panic!`/`todo!()`/`unimplemented!()`,
  no `dbg!`/`println!` in non-test code, no panicking indexing or `as` casts that can
  truncate. Errors use `thiserror`; binaries and tests may use `anyhow`.
- TypeScript/Svelte: strict mode with `noUncheckedIndexedAccess` and
  `exactOptionalPropertyTypes`; no `any`, no non-null assertions, no `@ts-ignore`.
- Untrusted input (torrent names, file paths, tracker URLs, indexer results, peer
  data) is always treated as hostile. See `AGENTS.md` §5.
- Never add an outbound network call that `TASK.md` does not specify.

## Legal and licensing

- Contributions are accepted under GPL-3.0-or-later (see `LICENSE`).
- Do not add indexers, trackers, or links to copyrighted content to tests, fixtures,
  docs, or examples. Use legal content only (Linux ISOs, Blender open movies,
  public-domain media, or generated media).
- New dependencies must pass `cargo deny check` / `pnpm audit` and follow
  `AGENTS.md` §3.5. Generated fixtures must have secrets scrubbed before commit.

## Reporting security issues

Do not open a public issue. Follow `SECURITY.md`.
