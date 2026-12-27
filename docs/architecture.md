# Swarm architecture

> Status: Phase 0 (foundations and spikes). Sections marked _(planned)_ describe the
> target agreed in `TASK.md` §3 and are implemented in later phases. Anything not
> marked planned exists in the repository today.

## 1. Principles

- **Rust owns all logic.** The Svelte UI renders state and dispatches intents;
  parsing, validation, queue/limit rules, state machines, retries, and persistence
  live in Rust (`AGENT.md` §2.1, D1).
- **Four seams, no more:** `TorrentEngine`, `SearchProvider`, `PlayerBackend`, and
  `Store`/`SecretStore` (`TASK.md` §3.2). Third-party types stay inside the crate
  that owns the dependency.
- **Single source of truth:** Rust DTOs are the source for generated TypeScript
  bindings (D9, ADR-0007).
- **Fail closed on privacy and security:** no telemetry, no network calls the user
  did not trigger, loopback-only stream server with per-session tokens
  (`AGENT.md` §5).

## 2. Crate and package map

| Path                  | Kind | Responsibility                                                                                  | Phase 0 state                              |
| --------------------- | ---- | ----------------------------------------------------------------------------------------------- | ------------------------------------------ |
| `crates/swarm-domain` | lib  | Pure types: IDs, enums, value objects, errors, path sanitization; no IO/tokio _(planned, T1.1)_ | absent                                     |
| `crates/swarm-engine` | lib  | `TorrentEngine` trait + librqbit adapter _(planned, T1.2)_                                      | evaluated in ADR-0002                      |
| `crates/swarm-search` | lib  | `SearchProvider` trait + Prowlarr/Torznab clients _(planned, T4.1/T4.5)_                        | contract in ADR-0005                       |
| `crates/swarm-stream` | lib  | Loopback HTTP Range server, subtitle conversion, playback sessions _(planned, T5.1/T5.2)_       | evaluated in ADR-0004                      |
| `crates/swarm-store`  | lib  | SQLite persistence, migrations, settings, secret abstraction _(planned, T1.3)_                  | absent                                     |
| `crates/swarm-core`   | lib  | Queue, scheduler, limits, orchestration, event bus _(planned, T1.4)_                            | absent                                     |
| `crates/swarm-ipc`    | lib  | IPC DTOs, command/event contracts, binding generation _(planned, T0.7)_                         | absent                                     |
| `crates/swarm-cli`    | bin  | Dev/headless harness over `swarm-core` _(planned, T1.5)_                                        | absent                                     |
| `apps/app/src-tauri`  | bin  | Thin Tauri 2 wiring: plugins, capabilities, command forwarding _(planned, T0.3/T0.7)_           | absent                                     |
| `apps/app/ui`         | app  | SvelteKit static SPA (Svelte 5 runes) _(planned, T2.3)_                                         | absent                                     |
| `packages/ui`         | lib  | `@swarm/ui` M3E design system: tokens, shapes, motion, components                               | tooling + `truncateText`; shapes from T0.6 |
| `xtask`               | bin  | Repository automation: `hygiene` and `secrets` scanners; binding generation added in T0.7       | present                                    |
| `fuzz/`               | dev  | `cargo-fuzz` targets (`AGENT.md` §5.3) _(planned)_                                              | absent                                     |
| `plugins/`            | dev  | Android platform and player plugins _(planned, T7.1/T5.4)_                                      | absent                                     |

Dependency direction (enforced by review and `cargo-deny`; automated module-graph
check planned): `domain ← engine | search | stream | store ← core ← ipc ← src-tauri`.
Nothing depends upward.

## 3. Tooling and quality gates

- Pinned toolchain: Rust 1.99.0 (`rust-toolchain.toml`), edition 2024, MSRV 1.95.
- `xtask hygiene` fails on forbidden markers (`AGENT.md` §0.2) and skipped or
  ignored tests; `xtask secrets` fails on high-signal credential patterns.
- Clippy runs with `-D warnings`; production code denies `unwrap`/`expect`/`panic`/
  `todo`/`unimplemented`/`dbg!`/prints/panicking indexing/string slicing.
- `cargo-deny` checks licenses against `deny.toml`, wildcard bans, and
  crates.io-only sources; `cargo-audit` checks RustSec advisories.
- UI: Prettier, ESLint (flat config; `eslint-plugin-svelte`), TypeScript strict
  mode, Vitest.

## 4. Data flow and IPC contract _(planned, ADR-0007)_

- **Commands** (UI → Rust): typed request/response, validated in Rust, return
  `Result<T, AppError>` with stable `code` and `message_key`.
- **Events** (Rust → UI): coalesced snapshots/deltas over a Tauri `Channel`;
  stats at ≤ 4 Hz, state transitions immediately, never per-piece or per-packet.
- **State ownership:** Rust owns truth; the UI keeps a read-only projection built
  from snapshots + deltas and recovers from missed events by requesting a fresh
  snapshot.

## 5. Torrent lifecycle and playback sessions _(planned)_

State machines for the torrent lifecycle and playback sessions are specified in
Phase 1 and Phase 5 together with the code that owns them. Phase 0 only records
the engine and playback findings in ADR-0002 and ADR-0004.

## 6. Platform notes

- Desktop: Windows, macOS, Linux (Tauri 2).
- Mobile: Android first; iOS is not in v1 (H3, 2026-12-27).
- Prowlarr is user-run; no managed sidecar in v1 (H4, 2026-12-27).
