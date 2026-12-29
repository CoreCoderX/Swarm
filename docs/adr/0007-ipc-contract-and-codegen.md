# ADR-0007: Generate TypeScript IPC bindings with tauri-specta and define the wire contract

- **Status:** Accepted; project owner accepted the exact-pinned `tauri-specta`
  `2.0.0-rc.30` / `specta` `2.0.0-rc.29` release candidates on 2026-12-28
- **Date:** 2026-12-28
- **Deciders:** Engineering agent (evaluation and implementation); project
  owner (phase gate, RC pin acceptance)
- **Related tasks:** T0.7; follow-ups T1.4 (`swarm-core` event bus), T2.3 (app
  shell, IPC client and projection store), T3.4 (settings forms using typed
  errors)
- **Related ADRs:** ADR-0001 (foundations and tooling), ADR-0003 (Tauri mobile
  spike and the temporary hello commands), ADR-0006 (recent ADR format);
  `TASK.md` D9 and §3.3; `AGENTS.md` §4, §7, §9, §11, §12

## Context

`TASK.md` D9 requires typed Tauri commands and event channels whose TypeScript
bindings are **generated from Rust types**, with no hand-written duplicate
types. T0.7 asks for:

- an evaluation of `tauri-specta` (or equivalent) with a `specta`/`ts-rs` plus
  build-step fallback;
- the error envelope `{ code, message_key, details }`, the event envelope,
  snapshot + delta rules, and the versioning policy;
- acceptance: a sample command and event round-trip using the generated types,
  and a CI failure when the committed bindings are stale.

The repository at the start of T0.7 had a hand-written
`apps/app/ui/src/lib/ipc.ts` mirroring `apps/app/src-tauri/src/hello.rs`
(including optionality and `HelloError { code, message }`), plus thirteen
`#[tauri::command]` functions registered with `tauri::generate_handler!`. That
predates D9: the UI types can drift from Rust silently, and `HelloError`
serialized English prose from Rust, which `AGENTS.md` §11 forbids for
user-facing text.

Constraints that shaped the decision:

- Rust is the single source of truth; `crates/swarm-ipc` holds wire types and
  must stay independent of Tauri and platform code (`domain → engine | search |
stream | store → core → ipc → src-tauri`).
- `apps/app/src-tauri` is a thin shell: plugin registration, command
  forwarding, capability wiring; no business logic.
- `apps/app/ui/src/lib/ipc/` is the only place in the UI allowed to call
  Tauri (`AGENTS.md` §4). The generated file must be consumed through that
  module, not sprinkled across components.
- Production Rust code denies `unwrap`, `expect`, `panic`, prints, panicking
  indexing, and string slicing; the generator binary must obey the same rules.
- `just check` is the single gate CI runs on Linux, macOS and Windows, and on
  Rust 1.99.0 with a declared MSRV of 1.95.0. A stale-binding check has to be
  part of it.
- No `serde_json::Value` crosses module boundaries, and no stringly-typed IPC
  is allowed. Generated types plus typed `Channel<T>` envelopes are the
  boundary.
- The event path uses a per-call Tauri `Channel` (TASK.md §3.3): coalesced
  stats snapshots/deltas at ≤ 2–4 Hz, immediate on state transitions, never
  per-piece or per-packet. The UI projection is rebuilt from snapshots and
  deltas, and a missed event is repaired by requesting a fresh snapshot.

Versions checked on 2026-12-28 against crates.io and the local Cargo registry:

| Crate                 | Version       | License | Notes                                                                                                                                                       |
| --------------------- | ------------- | ------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `tauri-specta`        | `2.0.0-rc.30` | MIT     | Newest 2.x prerelease (2026-12-09; stable is `1.0.2`); needs Tauri `>= 2.13, < 3.0.0-beta` with Tauri's `specta` feature; depends on `specta = 2.0.0-rc.29` |
| `tauri-specta-macros` | `2.0.0-rc.30` | MIT     | Pulled in by `tauri-specta`                                                                                                                                 |
| `tauri-specta-pin`    | `0.1.1`       | MIT     | Default `v2` feature; adds a `tauri = "2"` edge so resolution stays on Tauri v2                                                                             |
| `specta`              | `2.0.0-rc.29` | MIT     | Exact dependency of `tauri-specta` rc.30; `rust-version = 1.95`                                                                                             |
| `specta-macros`       | `2.0.0-rc.29` | MIT     | `rust-version = 1.95`                                                                                                                                       |
| `specta-typescript`   | `0.0.16`      | MIT     | `rust-version = 1.95`; refuses 64-bit integers unless remapped                                                                                              |
| `specta-serde`        | `0.0.16`      | MIT     | `rust-version = 1.95`                                                                                                                                       |

The repository pins Tauri 2.13.1, so the `tauri-specta` rc.30 Tauri lower bound
is satisfied exactly. `tauri-specta` rc.30 has no declared `rust-version`;
MSRV compatibility is checked by compiling the workspace with Rust 1.95.0
after the dependency was added (see Evidence).

## Options considered

### Option A — `tauri-specta` 2.0.0-rc.30 (chosen)

`#[derive(specta::Type)]` on DTOs and events feeds a single
`tauri_specta::Builder<R>`. `collect_commands![...]` expands to the runtime
invoke handler **and** command metadata collected from each
`#[tauri::command]` signature (name, argument keys, argument/return types).
`Builder::export(Typescript::default(), path)` renders the bindings, including
a typed `commands` object, generated DTO types, the protocol constant, and
generic support for `Channel<T>` arguments. `Result<T, AppError>` is flattened
to `T` in the generated wrapper while `AppError` is exported explicitly with
`.typ::<AppError>()` so the UI has a typed error envelope.

Costs and risks:

- `2.0.0-rc.30` is a release candidate with no stable 2.x release. APIs between
  RCs have changed (for example the `BigIntExportBehavior` removal documented
  in `specta-typescript` 0.0.16), so both `tauri-specta` and `specta` are
  pinned with `=` and `specta-typescript` is locked at `0.0.16`. Upgrades
  require regenerating bindings and reviewing the diff.
- The generated file uses tabs, double quotes, and two `any` annotations in
  the built-in `tauriEvents` helper (`makeEvent`). It is not hand-edited to
  satisfy Prettier or ESLint; it is excluded from both and checked by
  `just bindings-check`, `svelte-check`, Vitest and `xtask hygiene` instead.
  The generated file is 25,299 bytes for 14 commands.
- The generated file is larger than a hand-written wrapper because Tauri
  Specta's semantic types split input and output shapes: DTOs used in both
  directions become `Foo = Foo_Serialize | Foo_Deserialize`, where
  `*_Serialize` has required fields and `*_Deserialize` has optional fields.
  Command wrappers return the `*_Serialize` form; `ipc/index.ts` aliases that
  form as the UI's `HelloStatus`, `LaunchConfig`, and so on.
- `tauri-specta` requires Tauri's `specta` feature and re-exports the `Channel`
  type through Tauri, which ties the generator to Tauri ≥ 2.13.
- The exporter is a Rust binary in `apps/app/src-tauri` (`export_bindings`),
  so the workspace gains a small host-side binary and `tauri`'s `test` feature
  as a dev-dependency for the mock-runtime round-trip test.
- `specta-typescript` 0.0.16 refuses to export `u64`/`i64` by default (JSON
  numbers above `2^53 - 1` lose precision). Each 64-bit field must be remapped
  explicitly with `#[specta(type = specta_typescript::Number)]` and justified,
  or typed as a string.

The option was validated end to end: `collect_commands!` compiled all 13 hello
commands plus the new sample command, generated bindings compile under the
UI's strict TypeScript/svelte-check settings, and the sample command
round-trips through Tauri's mock runtime and the mock IPC layer.

### Option B — `specta` or `ts-rs` plus a custom build step (fallback, not needed)

`specta-typescript` can render types and `ts-rs` can emit per-type `.ts` files,
but neither inspects `#[tauri::command]` functions. A custom binary would have
to maintain its own command registry (name, argument keys, channel parameters,
return type) and a hand-written TypeScript wrapper layer, or a new proc-macro
would have to reproduce `collect_commands!`. That reintroduces exactly the
drift-prone list D9 wants generated, and the staleness gate would have to
cover both the wrapper and the types. This was the planned fallback if
`tauri-specta` failed on Tauri 2.13 or on `Channel<T>`; it did not fail, so the
fallback's extra custom code is not justified. It remains the escape hatch if
`tauri-specta` 2.x stalls or an RC upgrade breaks.

### Option C — keep hand-written TypeScript types (rejected)

The status quo (`apps/app/ui/src/lib/ipc.ts` duplicating `hello.rs`) violates
D9. It already had concrete drift risks: `HelloError.message` prose, `u64`
fields declared as `number` without a documented bound, and a manual error
formatter that accepted any `{ code, message }` shape. There is no automated
way to tell whether the file matches Rust. Rejected and removed in T0.7.

### Streaming transport — per-call `Channel` versus Tauri global events

Tauri Specta can also register typed global events (`collect_events!`), where
Rust emits to all webviews. The contract uses a `Channel<T>` argument on the
subscription command instead:

- a channel is scoped to the command invocation (subscription) that created
  it; dropping the command's future or channel ends the stream, so there is no
  global listener lifecycle to leak or forget to unlisten;
- messages are ordered per channel, which makes `seq == last + 1` a precise
  gap detector; global events share one bus across windows and features;
- the envelope and its `protocolVersion` travel with every stream message, so
  a new subscription can be validated independently;
- no global event names or event capabilities need to be declared for domain
  data. `tauriEvents` in the generated file stays unused for domain traffic.

The cost is that global app-wide notifications (for example a future tray or
multi-window broadcast) are not covered by this contract yet; if they are
needed, the same `EventEnvelope` + `collect_events!` pattern should be added
explicitly rather than emitting ad-hoc event names. The sample stream and the
future engine subscription use per-call channels.

## Decision

### 1. Generator, pins and workspace layout

- `apps/app/src-tauri/Cargo.toml` pins
  `tauri-specta = { version = "=2.0.0-rc.30", features = ["typescript"] }`
  (default feature `v2` stays on), `specta = { version = "=2.0.0-rc.29",
features = ["derive"] }`, and `specta-typescript = "0.0.16"`.
  `plugins/platform-android` uses the same `specta`/`specta-typescript`
  versions because its `StorageInfo`, `DeviceInfo`, `LaunchConfig`,
  `NetworkStatus`, `ServiceState` and permission DTOs cross IPC.
- `crates/swarm-ipc` is the pure contract crate: `AppError`,
  `EventEnvelope<T>`, `IPC_PROTOCOL_VERSION`, the sample request/response and
  event types, and the pure `sample_roundtrip` state machine. It depends on
  `serde` and `specta` (derive) only, never on `tauri`.
- `apps/app/src-tauri/src/ipc.rs` owns `builder<R: Runtime>()`, the single
  list of commands exposed to the UI. `collect_commands![...]` feeds one
  `tauri_specta::Builder<R>` that is used twice: `run()` registers
  `builder::<tauri::Wry>().invoke_handler()`, and the exporter renders the
  same builder. There is no second `generate_handler!` list to keep in sync.
  The builder calls `.typ::<AppError>()` (required because the default `Throw`
  error mode does not emit the error type) and
  `.constant("IPC_PROTOCOL_VERSION", IPC_PROTOCOL_VERSION)`.
- `apps/app/src-tauri/src/bin/export_bindings.rs` accepts `--write` (writes
  `apps/app/ui/src/lib/ipc/bindings.ts`) or `--check` (renders to a temporary
  file, byte-compares it with the committed file, deletes the temporary file,
  and exits non-zero with a message on stderr when missing or different).
  `just bindings` and `just bindings-check` wrap it; `just check` includes
  `bindings-check`, and `.github/workflows/ci.yml` runs `just check` on all
  three desktop OSes. A generated file is never hand-edited; changes to a
  command signature, argument, constant, or deriving type require
  `just bindings` and committing the result.
- `apps/app/ui/src/lib/ipc/bindings.ts` is committed. It is excluded from
  Prettier (`.prettierignore`) and ESLint (`eslint.config.js`) because it is
  raw generator output, but it is typechecked by `svelte-check`, exercised by
  Vitest, and still scanned by `xtask hygiene` (it contains no forbidden
  markers today). The pre-commit hook passes `--no-warn-ignored` to ESLint so
  staging the ignored generated file next to lintable sources does not fail
  the hook with an ignored-file warning; real findings still fail at
  `--max-warnings=0`. The evaluator judged the generated runtime sound; the
  `any` annotations are in the unused `tauriEvents.makeEvent` helper, not in
  command or DTO types.

### 2. Error envelope

Every fallible command returns `Result<T, AppError>`. The wire JSON keeps the
exact key names named in `TASK.md` T0.7: `code`, `message_key`, `details`
(`message_key` is snake_case, unlike payload DTOs):

```json
{
  "code": "invalid_request",
  "message_key": "error.ipc.invalid_request",
  "details": { "field": "increment", "rule": "out_of_range", "max": "1000", "min": "1" }
}
```

- `AppError` is defined in `crates/swarm-ipc/src/error.rs` with a sorted
  `BTreeMap<String, String>` for `details` and derives
  `Serialize, Deserialize, specta::Type`. `details` is always present (`{}`
  when empty) for deterministic JSON.
- `code` is a stable `snake_case` identifier. Codes are never reused with a
  different meaning; an unknown code must be treated like `internal`. New
  codes are additive (see versioning).
- `message_key` is an i18n key that names the UI catalog entry
  (`error.ipc.invalid_request`, `error.ipc.internal`, and
  `error.hello.<code>` for the hello spike). Rust never sends user-facing
  prose. The UI owns the English catalog in
  `apps/app/ui/src/lib/ipc/errors.ts`; unknown keys or codes fall back to the
  `error.ipc.internal` message so a newer shell never leaks raw JSON.
- `details` contains short machine-readable tokens only: field and rule
  names, numeric limits (`min`, `max`, `limit`), or operation/context tokens
  (`operation`, `context`, `command`, `platform_code`, `scheme`, `state`,
  `api_level`). It never contains raw error strings, file contents, secrets,
  peer data, or stack traces. External errors (librqbit, platform plugin,
  I/O) are recorded in the hello spike's diagnostic event log where useful;
  only validated tokens cross IPC.
- UI-side normalization: `toAppError` accepts only an object with string
  `code`, string `message_key` and a string map `details`. Any other
  rejection (framework error, ACL denial, missing command, transport failure,
  malformed envelope) becomes the synthesized `AppError`
  `{ code: "ipc_unavailable", message_key: "error.ipc.unavailable",
details: {} }`. The wrappers in `ipc/index.ts` reject with an `AppError`, so
  every caller handles one shape.
- Hello migration: `HelloError` (code + English message) is removed. The
  thirteen hello commands return `Result<T, AppError>`; their errors use
  `error.hello.<code>` keys and token details. `HelloStatus.last_error` is
  `Option<AppError>` (previously prose), and the page renders
  `formatError(status.lastError)`. Validation errors such as an unsupported
  URL scheme carry `field`/`rule`/`scheme` tokens instead of sentences, and
  platform failures carry `context`, `command`, and (when it is a safe token)
  `platform_code`. `recentEvents`, `torrentState`, `service.lastStartError`
  and `service.title/text` remain diagnostic strings in the throwaway T0.3
  hello spike (ADR-0003); T2.3 removes that screen and replaces its diagnostic
  log with structured event projections and localized UI copy.

### 3. Event envelope

Streaming commands take a Tauri channel parameter, for example
`on_event: tauri::ipc::Channel<EventEnvelope<SampleStreamEvent>>`. The wire
envelope is camelCase (payload DTOs in this repo are camelCase too):

```json
{
  "protocolVersion": 1,
  "seq": 1,
  "emittedAtMs": 1798425600000,
  "payload": { "type": "snapshot", "snapshot": { "label": "swarm", "counter": 0 } }
}
```

- `protocolVersion` must equal `IPC_PROTOCOL_VERSION` (currently `1`). A
  mismatch is a breaking change: the UI rejects the envelope and treats the
  projection as stale instead of interpreting it. The constant is exported to
  TypeScript by the generator (`export const IPC_PROTOCOL_VERSION = 1 as
const`).
- `seq` starts at `1` on each channel and increases by exactly one per
  message. A new subscription/channel restarts at `1`.
- `emittedAtMs` is Unix epoch milliseconds (UTC) when the envelope was
  produced; it is informational and is not used for ordering.
- `payload` is a domain event enum tagged with `"type"` in `snake_case`
  (`serde(tag = "type", rename_all = "snake_case")`). The sample contract has
  `snapshot` and `delta` variants (`SampleStreamEvent`).
- 64-bit envelope integers (`seq`, `emittedAtMs`) are remapped to TypeScript
  `number` with `#[specta(type = specta_typescript::Number)]`, because
  sequence numbers stay far below `2^53` and epoch milliseconds stay exact
  until the year 287,396. The same override is applied to byte counts, rates
  and uptime in the hello and platform DTOs. Any future field that can exceed
  `2^53` (for example 128-bit torrent hashes or huge offsets) must use a
  string on the wire; `specta-typescript` refuses unannotated 64-bit integers
  so this is caught when regenerating bindings.
- Cadence (TASK.md §3.3): future engine streams coalesce stats snapshots and
  deltas at ≤ 2–4 Hz and emit immediate state transitions; there is never a
  per-piece or per-packet event. T0.7 defines and tests the envelope and
  reducer; the cadence itself belongs to the Phase 1 engine subscription.

### 4. Snapshot + delta rules

`apps/app/ui/src/lib/ipc/projection.ts` implements the UI side as a pure
reducer `applySampleEnvelope(state, raw: unknown)`. It validates every field it
reads at runtime (a newer shell or a corrupted stream is not trusted just
because TypeScript typed the callback). The rules, in order:

1. **Envelope shape.** A non-object, missing/non-numeric `protocolVersion`, a
   `seq` that is not a positive safe integer, a non-finite `emittedAtMs`, or a
   payload that is not an object with a string `type` is rejected as
   `malformed_envelope`. A `protocolVersion` different from
   `IPC_PROTOCOL_VERSION` is rejected as `protocol_version_mismatch`.
2. **Snapshot replaces.** A `snapshot` payload carries complete state
   (`label`, `counter`). It is accepted when `seq` is greater than the last
   accepted sequence number; it may skip sequences because it is complete
   state. It replaces the projection, sets `seq` as the last accepted
   sequence, and clears staleness. A fresh subscription feeds its first
   snapshot into `EMPTY_SAMPLE_PROJECTION` (`lastSeq = 0`), so its `seq = 1`
   snapshot is accepted. A snapshot whose `seq <= lastSeq` is rejected as
   `out_of_order` so a replayed old snapshot cannot regress the projection.
3. **Delta applies only when contiguous.** A `delta` payload
   (`counterDelta`) is accepted only when the projection is `current` and
   `seq == lastSeq + 1`; it adds the delta. Before any snapshot it is
   `snapshot_required`. After a gap or any rejection it is rejected as
   `sequence_gap` (or `out_of_order` when `seq <= lastSeq`) until a snapshot
   arrives: the projection is stale, and applying a later delta would produce
   a state that silently omits the missed event. Duplicate and out-of-order
   deltas are therefore never applied.
4. **Unknown and malformed payloads.** An unknown payload `type` is
   `unknown_variant`; a known variant with missing or wrong-typed fields is
   `malformed_payload` (including negative/fractional counters or a sum that
   leaves the safe-integer range).
5. **Staleness and recovery.** Every rejection leaves the last accepted
   projection intact, marks `status: "stale"`, and records the reason. The
   caller recovers by requesting a fresh snapshot on a new channel (a fresh
   `EMPTY_SAMPLE_PROJECTION`, snapshot `seq` restarts at 1). A snapshot with a
   higher `seq` on the same channel also repairs the projection. The UI never
   guesses missing state.

`runSampleRoundtrip` in `ipc/index.ts` demonstrates the recovery loop: it
invokes the generated `commands.ipcSampleRoundtrip` with a real
`Channel<EventEnvelope<SampleStreamEvent>>`, reduces the received envelopes,
and if the final projection is not `current` (a rejection, a gap, or no
snapshot) it invokes the command once more on a new channel. The returned
`SampleRun` reports `attempts` (1 or 2), `events`, `projection`, and the last
`rejection`, so a second failure stays visible instead of being hidden. The
hello page exposes this as an "IPC contract self-test" card.

The Rust side stays deterministic: `crates/swarm-ipc/src/sample.rs` exports
`sample_roundtrip(&SampleRequest, emitted_at_ms)`, which validates the request,
builds the `seq = 1` snapshot and `seq = 2` delta, and returns the response
`{ label, counter, snapshotSeq: 1, deltaSeq: 2 }`. The shell command
`ipc_sample_roundtrip(request, on_event)` calls it with the current clock and
sends both envelopes in order; a channel send failure returns
`AppError::internal("channel_send")`. Request validation rejects blank labels,
labels over 64 characters, control characters, and increments outside
`1..=1000` with `invalid_request` and token details.

### 5. Versioning policy

`IPC_PROTOCOL_VERSION` (in `crates/swarm-ipc/src/lib.rs`, re-exported to
TypeScript) is the wire contract version carried in every envelope.

- **Bump the version for any breaking change:** changing the envelope shape or
  the meaning of `seq`/`emittedAtMs`; removing or renaming a command, argument,
  constant, DTO field, or event variant; changing a field's type or
  optionality in a way that breaks existing consumers; changing the meaning of
  an existing error code; changing required validation semantics in a way an
  old UI would misinterpret. A breaking change must also update this ADR or
  add a new one.
- **Keep the version for additive changes:** new commands, new optional fields
  or new fields that consumers may ignore, new event variants, new error
  codes, new message keys, new constants. Consumers must ignore unknown
  fields and treat unknown payload variants as stale (request a fresh
  snapshot) rather than failing the app.
- The desktop bundle ships shell (Rust) and UI (TypeScript) together, and
  mobile updates are atomic, so there is no long-lived cross-version IPC in
  v1. The envelope check and the additive rules exist so a partial rollout,
  stale webview, or future multi-window/plugin case fails closed instead of
  misinterpreting data. The generated `IPC_PROTOCOL_VERSION` constant lets the
  UI compare its own copy if a handshake is needed later.
- Adding a variant or field must keep older consumers working, and the version
  bump is a review decision recorded in the same commit. Regenerating
  bindings (`just bindings`) is mandatory for additive changes too, because
  the committed `bindings.ts` must match the Rust types.

### 6. Sample command and test strategy

- Rust unit tests in `crates/swarm-ipc` cover exact error/envelope JSON,
  validation boundaries, and snapshot/delta construction.
- `apps/app/src-tauri/tests/ipc_roundtrip.rs` builds the app on
  `tauri::test::MockRuntime` with the real `ipc::builder()` handler and a
  `channel_interceptor`, invokes `ipc_sample_roundtrip` with the wire argument
  names (`request`, `onEvent: "__CHANNEL__:41"`), and asserts the typed
  response, the captured snapshot/delta envelopes and order, and the exact
  error JSON for an invalid request. This exercises the command name,
  argument names, return serialization, error serialization, and channel
  ordering without a webview.
- `apps/app/ui/src/lib/ipc/index.test.ts` uses `mockIPC`, `clearMocks`, the real
  Tauri `Channel` class and `window.__TAURI_INTERNALS__.runCallback` to drive
  the generated `commands.ipcSampleRoundtrip` through a snapshot + delta
  round-trip, an error envelope, a gap followed by a fresh-snapshot retry,
  a failed retry, and error normalization. `projection.test.ts` covers every
  snapshot/delta rule and rejection reason.
- `just bindings-check` (inside `just check`) fails if `bindings.ts` differs by
  even one byte from freshly generated output. This was verified by appending a
  comment to the committed file, observing exit code 1 (`... is stale; run
just bindings and commit the result`), then regenerating and observing exit
  code 0.

## Consequences

- **Positive:** Rust is the single source of truth for commands, arguments,
  DTOs, constants, and errors; the same `builder()` registers the runtime
  handler and generates the bindings, so a command cannot be served without
  appearing in the contract; `just check` (and therefore CI) fails on stale
  bindings; every rejection has one envelope shape and localizable message
  key; snapshot/delta invariants and recovery are executable rules with tests
  on both sides of the bridge; the hello spike no longer carries hand-written
  duplicate types or English error prose; `crates/swarm-ipc` has no Tauri
  dependency and stays unit-testable.
- **Negative / costs:** the contract depends on an exact-pinned release
  candidate (`tauri-specta` `2.0.0-rc.30`, `specta` `2.0.0-rc.29`) and Tauri
  ≥ 2.13; upgrades are deliberate manual work that must regenerate bindings
  and pass both mock runtimes. The generated 25 KB file includes built-in
  Tauri event helpers and split `*_Serialize`/`*_Deserialize` types, and is
  excluded from Prettier/ESLint; reviewers must not edit it. Every signature or
  type change requires running `just bindings`. The exporter binary is built
  with `swarm-app`, so even a narrow `just check <pkg>` compiles `swarm-app` to
  run `bindings-check`. `specta-typescript` requires explicit `Number`
  remapping (with a documented safe-range assumption) for 64-bit integers.
  `runSampleRoundtrip` retries once by re-invoking the command, which is
  sufficient for the sample but not a production reconnection policy
  (Phase 2/5 streams need cancellation and backoff).
- **Not verified:** the sample round-trip inside a live Tauri WebView on
  Windows, macOS, Linux or Android (the Rust test uses Tauri's mock runtime and
  the UI test uses `mockIPC` plus the real `Channel`; `just ui-build` proves
  the generated bindings bundle); WebView2/WKWebView/WebKitGTK/Android WebView
  behavior; the GitHub Actions matrix (no remote configured in this
  environment — the same `just check` runs locally); the 2–4 Hz coalescing
  cadence and high-frequency streaming (belongs to the Phase 1 engine stream).
  Human step: run `just bindings-check` (or `just check`) on a machine with
  the repo remote, then launch the desktop app (`just dev`) or an Android build
  (`just android`), press "Run sample command" on the hello page, and confirm
  the card shows projection `current`, label `swarm`, counter `7`, last
  sequence `2`, attempts `1`, envelopes `2`.
- **Follow-ups:** T1.4 defines real `swarm-core` event enums and coalesced
  snapshot/delta emission using `EventEnvelope<T>` and `Channel<T>`; T2.3
  replaces the hello screen with the production IPC client/projection store,
  removes the thirteen hello commands, the diagnostic string fields and the
  self-test card, and adds i18n and error toasts keyed by error code. Keep
  the sample command and its tests until real subsets cover the same
  round-trip, then remove the sample with a regenerated bindings commit.
  Revisit a stable `tauri-specta` 2.x when published; until then, upgrades are
  pin-and-regenerate changes recorded in a new ADR entry.

## Evidence and sources

- Tauri Specta evaluation: crates.io API metadata for `tauri-specta`
  (`max_version`/`newest_version` `2.0.0-rc.30`, `max_stable_version`
  `1.0.2`, published 2026-12-09, MIT) and local registry sources of
  `tauri-specta` 2.0.0-rc.30 (`src/lib.rs`, `src/lang/js_ts.rs`,
  `Cargo.toml`), `tauri-specta-macros` 2.0.0-rc.30, `tauri-specta-pin` 0.1.1,
  `specta` 2.0.0-rc.29, `specta-typescript` 0.0.16 (`src/error.rs`,
  `src/primitives.rs` for the 64-bit integer rule), and `specta-serde` 0.0.16.
  All seven crates are MIT per their registry manifests.
- Tauri 2.13.1 sources consulted for the mock runtime and channel behavior:
  `src/test/mod.rs` (`mock_builder`, `mock_context`, `get_ipc_response`,
  `INVOKE_KEY`), `src/app.rs` (`Builder::channel_interceptor`), `src/ipc/mod.rs`
  (`CallbackFn`, `InvokeRequest`, `InvokeResponseBody`), `src/ipc/channel.rs`
  (`CommandArg for Channel`, `channel_on`, `IPC_PAYLOAD_PREFIX`).
- UI API reference: `@tauri-apps/api` 2.13.0 `core.js`/`core.d.ts` (`Channel`,
  `invoke`) and `mocks.js`/`mocks.d.ts` (`mockIPC`, `clearMocks`,
  `runCallback`).
- Contract files: `crates/swarm-ipc/src/{lib,error,event,sample}.rs`;
  `apps/app/src-tauri/src/{ipc.rs,bin/export_bindings.rs,hello.rs,lib.rs}`;
  `apps/app/ui/src/lib/ipc/{bindings.ts,index.ts,errors.ts,projection.ts}`
  and tests; `apps/app/src-tauri/tests/ipc_roundtrip.rs`;
  `plugins/platform-android/src/model.rs`; `justfile`; `eslint.config.js`;
  `.prettierignore`; `.githooks/pre-commit`; `apps/app/ui/vitest.config.ts`;
  `docs/architecture.md` §2/§4.
- Commands and results run in this session on Windows 11 with Rust 1.99.0
  (`cargo` commands with `-j 2`):
  - `cargo test -p swarm-ipc -j 2`: 9 passed (error envelope, sample
    validation/boundaries, snapshot+delta JSON).
  - `cargo test -p swarm-app -j 2`: 5 lib tests and 2 integration tests
    (`tests/ipc_roundtrip.rs`) passed; `export_bindings --write` generated
    `apps/app/ui/src/lib/ipc/bindings.ts` (25,299 bytes, 14 commands).
  - `cargo clippy -p swarm-ipc -p swarm-app -p tauri-plugin-platform-android
--all-targets --all-features -j 2 -- -D warnings`: pass.
  - `just bindings-check`: exit 0; after appending `// stale` to
    `bindings.ts`, exit 1 with `... is stale; run just bindings and commit the
result`; after restoring, exit 0.
  - `cargo +1.95.0 check --workspace --all-targets --all-features --locked -j
2`: exit 0 (`Finished dev profile ... in 5m 20s`), confirming the pinned
    prerelease crates compile on the declared MSRV. No new crate declares a
    `rust-version` above 1.95 (`tauri-specta` rc.30 declares none;
    `specta`/`specta-macros`/`specta-typescript`/`specta-serde` declare 1.95).
  - `just check` (whole workspace, after the final formatting fix): exit 0.
    Includes `cargo fmt --check`; workspace clippy and tests (swarm-ipc 9,
    swarm-app 5 lib + 2 integration, plugin 6, xtask hygiene 9 + secrets 7, 0
    failed/ignored); `bindings-check`; `xtask hygiene` OK (123 files);
    `xtask secrets` OK (207 files); `cargo deny` advisories/bans/licenses/
    sources ok with only the two pre-existing allowed warnings (`field-offset`
    yanked, `chrono` unmaintained RUSTSEC-2026-0543); `cargo audit` exit 0
    with the same two allowed warnings; Prettier check, ESLint (0 warnings),
    `svelte-check --fail-on-warnings` (0 errors, 0 warnings for `@swarm/app`
    and the M3E harness), Vitest (`@swarm/ui` 2 files / 36 tests, `@swarm/app`
    2 files / 16 tests), and `vite build` for the static SPA.
