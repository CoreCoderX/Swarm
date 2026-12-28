# ADR-0008: Store schema, corrupt-database recovery, and desktop secrets

- **Status:** Accepted
- **Date:** 2026-12-28
- **Deciders:** Engineering agent (T1.3), per `TASK.md` D8 and H1
- **Related tasks:** T1.3 (follow-ups: T3.4, T7.1)
- **Related ADRs:** ADR-0001, ADR-0003

## Context

T1.3 requires SQLite persistence for torrents (app-level metadata, labels,
queue order), settings, search history, and playback positions; forward-only
migrations tested from every previous version; recovery from a corrupt
database; secrets that never appear in SQLite or logs; and a complete
OS-keychain `SecretStore` on desktop. Android Keystore is T7.1 and must not be
stubbed or replaced with a plaintext fallback.

SQLite runs bundled through `rusqlite` 0.44.0 (`bundled` + `fallible_uint`,
`libsqlite3-sys` 0.41.0). Secrets live behind `swarm-store`'s own `SecretStore`
trait; no SQLite, keyring, or OS type may appear in a public signature.

While implementing the keychain adapter, `cargo deny check` reported
RUSTSEC-2026-0724 (published 2026-12-27) against `zbus` 5.19.1, pulled in by
`keyring` 4.2.0's `v1` facade through `zbus-secret-service-keyring-store`
1.0.1 and `secret-service` 5.2.0. The advisory is fixed in `zbus >= 6.9.0`.

## Options considered

### Store schema and recovery

- **Single current-schema migration, delete and recreate on corruption.**
  Simpler, but provides no upgrade path to test from earlier versions and
  destroys the only copy of user data on corruption.
- **Versioned migrations with quarantine recovery (chosen).** Schema version
  is stored in `PRAGMA user_version`; each migration and its version bump run
  in one transaction. On open, an existing file is checked for the SQLite
  header and `PRAGMA integrity_check` before migration. Unusable files and
  their `-wal`/`-shm`/`-journal` sidecars are renamed to a free
  `<name>.corrupt[.N]` sibling (never overwritten or deleted), then a fresh
  database is created. Orphaned sidecars without a main file are handled the
  same way. A database with a newer `user_version` fails with
  `StoreError::SchemaTooNew` and is left byte-for-byte untouched.

### Desktop keychain binding

- **`keyring` 4.2.0 `v1` facade.** One dependency, but pins
  `zbus-secret-service-keyring-store 1.x` on Linux, which requires the
  vulnerable `zbus` 5.x line. Ignoring the advisory would violate the
  dependency policy; a patched `keyring` 5 is only alpha.
- **`keyring-core` 1.x with one native store per OS (chosen).** The keyring
  project documents this as the supported integration path for applications.
  Windows uses `windows-native-keyring-store` 1.1.0 (Credential Manager),
  macOS uses `apple-native-keyring-store` 1.0.3 (`keychain` feature, Keychain
  Services), and Linux uses `zbus-secret-service-keyring-store` 2.0.0, which
  resolves `secret-service` 6.0.0 and `zbus` 6.9.0 (patched). All three
  dependencies are target-gated to desktop; Android builds link none of them.
- **`dbus-secret-service-keyring-store` (libdbus C bindings).** Avoids zbus,
  but adds a C library build and an older secret-service stack. Kept rejected.

## Decision

1. Use schema version 2 with two forward-only migrations: v1 creates
   `torrents`, `settings`, `search_history`, and `playback_positions` as
   `STRICT` tables; v2 adds `torrents.queue_position` (backfilled
   deterministically by `(added_at_ms, info_hash)`), a queue-position index,
   and the `labels` / `torrent_labels` tables with case-insensitive unique
   label names and cascading deletes. File databases use WAL mode,
   `synchronous = FULL`, `foreign_keys = ON`, `secure_delete = ON`, and a 5 s
   busy timeout. Every query runs inside `tokio::task::spawn_blocking` over a
   single mutex-guarded connection locked only inside the blocking closure.
2. Recover unusable databases and orphaned sidecars by quarantine rename to a
   unique `.corrupt[.N]` sibling before creating a fresh database, and report
   the outcome in `OpenReport`. Never open a non-database file with SQLite
   before quarantining it, so a stale WAL survives for quarantine rather than
   being discarded by pager recovery. Log recovery with a `tracing::warn!`
   carrying only the reason token, never the path or file contents.
3. Implement desktop secrets with `keyring-core` plus the three native stores
   above. Validate secret keys (`[a-z0-9._-]`, alphanumeric segment edges,
   <= 128 chars) and values (non-empty, <= 2,048 bytes, no NUL). Run keychain
   calls on the blocking pool and map every backend error to a redacted
   `SecretError` token. Keep secrets out of SQLite by rejecting setting keys
   that name secret material (`secret(s)`, `password(s)`, `passwd`, `apikey`,
   `credential(s)`, `token(s)`, `api.key`, `private.key`).
4. Do not add an Android `SecretStore` implementation, stub, or fallback in
   T1.3. T7.1 adds Android Keystore behind the same trait.

## Consequences

- **Positive:** migrations are testable from every previous version; corrupt
  databases preserve the unusable original for inspection while the app stays
  usable; secrets are confined to the OS keychain and never reach database
  bytes, errors, or logs; the dependency policy passes with no new advisory
  exception, and the tree contains only `zbus` 6.9.0.
- **Negative / costs:** three platform store crates are compiled instead of
  one facade crate; the keyring store is initialized once per process through
  `keyring-core`, so an initialization failure is cached like `keyring` v1's
  `LazyLock`. Quarantined `.corrupt*` files are never cleaned up
  automatically. Secret values are bounded to 2,048 bytes to stay under
  Windows Credential Manager's credential blob limit.
- **Follow-ups:** T3.4 verifies the live desktop keychain round-trip on Linux
  (Secret Service session) and the macOS Keychain, and wires real Prowlarr
  API-key storage; T7.1 adds Android Keystore; future schema changes append a
  migration and extend the every-previous-version test; re-evaluate the
  platform store crates at T9.1.

## Evidence and sources

- `cargo deny check` initially failed with `RUSTSEC-2026-0724` on `zbus`
  5.19.1 and `wildcard` on `swarm-ipc`'s unversioned `swarm-domain` path
  dependency; after the changes above both `cargo deny check` and
  `cargo audit` exit 0 with only pre-existing warnings (`chrono` unmaintained,
  `field-offset` yanked, and unmatched license allowances in `deny.toml`).
- RustSec advisory: https://rustsec.org/advisories/RUSTSEC-2026-0724
  (patched `zbus >= 6.9.0`); crates.io API metadata for
  `zbus-secret-service-keyring-store` 2.0.0, `keyring-core` 1.1.1, and
  `keyring` 4.2.0.
- Registry sources: `rusqlite-0.44.0/src/types/{from_sql,to_sql}.rs` (`u64`
  behind `fallible_uint`), `keyring-4.2.0/src/v1.rs` (platform store wiring
  pattern), `keyring-core-1.1.1/src/{lib,api,error}.rs`,
  `zbus-secret-service-keyring-store-2.0.0/src/store.rs`.
- Tests: `crates/swarm-store/src/migrations.rs` (forward migration from every
  previous version, rollback), `crates/swarm-store/tests/store.rs` (CRUD,
  queue order atomicity, labels, settings, search history, playback cascade,
  reopen, concurrent writers, corrupt file/page quarantine, orphan sidecar,
  newer schema untouched), `crates/swarm-store/tests/secrets.rs` (canary
  absent from DB bytes, logs, and errors), `crates/swarm-store/src/desktop.rs`
  (error redaction and Windows live keychain round-trip).
