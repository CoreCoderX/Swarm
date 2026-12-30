# Swarm (working codename)

Open-source, ad-free, cross-platform BitTorrent client with optional search through
your own [Prowlarr](https://github.com/Prowlarr/Prowlarr) and streaming while
downloading. Rust core, Svelte 5 UI, Tauri 2 shell.

> The app ships with **no** indexers, trackers, or content links. You choose what to
> download and are responsible for doing so lawfully.

## Status

Phases 0–5 are implemented and approved: the app has a working torrent queue,
search (Internet Archive, optional Torrents-CSV, user-configured Prowlarr and
Torznab), settings, and streaming/playback on Windows, macOS, and Linux, with
Phase 5 playback also on Android. Phase 6 (desktop polish and release) is in
progress; see `TASK.md` for the work breakdown, `PROGRESS.md` for the current
state, and `docs/reviews/` for verification evidence and remaining manual
checks.

## Repository layout

| Path           | Purpose                                                                        |
| -------------- | ------------------------------------------------------------------------------ |
| `crates/`      | Rust workspace members (domain, engine, search, stream, store, core, ipc, cli) |
| `apps/app/`    | Tauri 2 shell (`src-tauri`) and SvelteKit SPA (`ui`)                           |
| `packages/ui/` | `@swarm/ui` Material 3 Expressive design system                                |
| `xtask/`       | Repository automation: hygiene and secret scanners                             |
| `docs/`        | Architecture, ADRs, runbooks, and the threat model                             |
| `fuzz/`        | `cargo-fuzz` targets                                                           |

## Prerequisites

- Rust 1.99.0 via `rustup` (installed automatically from `rust-toolchain.toml`);
  MSRV is 1.95, checked in CI.
- Node.js 22+ and pnpm 12 (`corepack enable` or the standalone installer).
- [`just`](https://just.systems) 1.60+.
- `cargo-deny` 0.22+ and `cargo-audit` 0.23+ for dependency checks.
- `cargo-about` 0.9.3 and `cargo-cyclonedx` 0.5.10 for the license report and
  release SBOM (or set `CARGO_ABOUT_BIN` / `CARGO_CYCLONEDX_BIN` to their
  executables). CI installs the pinned versions.
- Optional for mobile/desktop work: Android SDK + NDK, platform WebView, Tauri
  prerequisites from the official Tauri 2 guide. Linux Flatpak builds also need
  `flatpak` and `flatpak-builder` (see `docs/runbooks/release.md`).

## Quick start

```sh
just setup        # install JS dependencies and enable git hooks
just check        # everything CI runs (whole workspace; intended for CI or before a PR)
just check xtask  # narrow check of a single Rust package (shared-machine friendly)
just licenses     # regenerate docs/licenses/THIRD-PARTY-NOTICES.txt from the lockfiles
just sbom         # generate the CycloneDX 1.6 SBOM at dist/sbom/swarm-<version>.cdx.json
just build        # build desktop installers for the host OS (capped at two Cargo jobs)
just release-dry-run  # license freshness + SBOM determinism + installers
```

`just check` defaults to the entire workspace, which is what CI runs. On a shared
machine, pass a package name so Cargo only builds what you changed, and always pass
`-j 2` to any direct `cargo` command (see `AGENTS.md` §16). `just licenses-check`
and `just sbom-check` are part of `just check`/CI, so a stale third-party notice
report or a nondeterministic SBOM fails the gate.

## Packaging and releases

Official installers (Windows MSI/NSIS, macOS app+DMG, Linux deb/rpm/AppImage,
and a local Flatpak manifest) exclude `libmpv-2.dll`, so Windows uses Tier 1
WebView playback unless the user supplies the DLL separately; the GPLv3
libmpv corresponding-source offer is unresolved (ADR-0022). Every installer
ships `licenses/LICENSE` and `licenses/THIRD-PARTY-NOTICES.txt`, and the in-app
Settings -> About panel shows the generated third-party notices. See
`docs/runbooks/release.md` for build, artifact verification, and Flatpak
instructions and `docs/runbooks/reproducible-builds.md` for deterministic
metadata and remaining installer reproducibility limits.

Flatpak sandbox limitations: start-on-login is disabled with an in-app note
(the sandbox cannot register a host autostart entry), and external players /
completion programs are confined to the sandbox filesystem view.

The IPC contract is defined in Rust (`crates/swarm-ipc` and the command list in
`apps/app/src-tauri/src/ipc.rs`). After changing a command signature or wire type,
run `just bindings` and commit `apps/app/ui/src/lib/ipc/bindings.ts`; `just check`
(and CI) fails when the committed bindings are stale. See ADR-0007 for the wire
contract.

## Documentation

- `AGENTS.md` — engineering standards and quality bar.
- `TASK.md` — product requirements and phased work breakdown.
- `PROGRESS.md` — append-only log of completed work.
- `docs/architecture.md` — crate map, data flow, and state ownership.
- `docs/adr/` — architecture decision records.
- `docs/runbooks/` — release/packaging and reproducible-build procedures.
- `docs/licenses/THIRD-PARTY-NOTICES.txt` — generated third-party license report.
- `docs/security/threat-model.md` — assets, adversaries, and mandatory controls.
- `CONTRIBUTING.md`, `SECURITY.md`.

## License

GPL-3.0-or-later. See `LICENSE`.
