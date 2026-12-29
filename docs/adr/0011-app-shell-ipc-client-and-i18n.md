# ADR-0011: App shell, IPC runtime selection, and error presentation

- **Status:** Accepted
- **Date:** 2026-12-28
- **Deciders:** Engineering agent
- **Related tasks:** T2.3
- **Related ADRs:** ADR-0007 (IPC contract and codegen), ADR-0008 (M3E design
  system foundations), ADR-0010 (M3E component architecture and gallery)

## Context

T2.3 turns the Phase 2 component library into a navigable app shell. The shell
needs routing, adaptive navigation driven by Material 3 window size classes,
persisted appearance preferences, the single UI boundary that talks to Tauri,
an event projection store, error toasts keyed by error code, and English i18n
scaffolding. The acceptance criterion requires the UI to run against a mock IPC
in a browser (for fast development and Playwright) and against the real Rust
core inside Tauri, while dev-only mock code must not reach production builds.

Constraints that shaped the design:

- The UI is a static SvelteKit SPA (`ssr = false`) embedded in Tauri; Tauri
  serves `index.html` for any non-file route, and the strict CSP uses
  `style-src 'self'`.
- `AGENTS.md` allows Tauri APIs only inside `apps/app/ui/src/lib/ipc/`; ESLint
  `no-restricted-imports` enforces the boundary.
- Rust is the source of truth for the IPC contract (ADR-0007). Errors arrive
  as `{ code, message_key, details }` with no user-facing prose; the UI maps
  `message_key` values to localized catalog entries.
- Playwright runs against the Vite development server in a plain browser, so
  the browser needs working IPC behavior without a Tauri host. Production
  browser builds have no Tauri host either, and must fail honestly rather than
  simulate success.
- SvelteKit 3 marks navigation calls without `resolve()` as lint errors and
  type-checks `resolve()` arguments against route IDs.

## Options considered

### IPC runtime selection and production exclusion

1. Always import the mock module from `ipc/index.ts`. Rejected: the mock would
   ship in production bundles and could silently answer commands outside Tauri.
2. Gate a dynamic `import("./mock.ts")` on a runtime boolean computed by a
   helper. Rejected: Vite inlined the helper's constant argument to
   `unavailable`, but the bundler could not prove the later `runtime === "mock"`
   branch was unreachable, so it still emitted a mock chunk.
3. **Direct compile-time condition** (chosen): `initIpc()` selects the real
   Tauri transport when `isTauri()` is true; otherwise it checks
   `import.meta.env.DEV || import.meta.env.MODE === "mock"` directly around the
   dynamic `import("./mock.ts")`. Production builds fold the condition to
   `false`, drop both the import and chunk, and resolve the runtime to
   `unavailable`. `scripts/check-production-bundle.mjs` fails `pnpm build` if
   any of the markers `swarm-mock-ipc`, `installMockIpc`, or `mockIPC` appear in
   `build/`. `pnpm build:mock` (`vite build --mode mock`) intentionally keeps
   the mock chunk.

The mock is installed with `@tauri-apps/api/mocks` `mockIPC` and mirrors
`crates/swarm-ipc/src/sample.rs`: it validates the label (trimmed-empty, at
most 64 Unicode scalar values, no control characters) and increment
(1..=1000), throws the typed `invalid_request` envelope for invalid input,
delivers snapshot `seq=1` then delta `seq=2` to the command's `Channel`
callback, and returns the response. `selectIpcRuntime(inTauri, allowMock)` is a
pure helper covering the policy matrix for tests.

### Routing and shell layout

The root `+layout.ts` sets `ssr = false` and awaits `initIpc()` so every screen
mounts with a resolved runtime. The root `+layout.svelte` imports the design
system stylesheet. Screens that need the shell live in the `(app)` route group:
`(app)/+page.svelte` is Home and `(app)/diagnostics/+page.svelte` is
Diagnostics. `(app)/+layout.svelte` composes `Navigation`, `AppBar`, the main
region, the appearance `SideSheet`, and `ErrorToastHost`.

The `/gallery` route remains outside the shell: it is a full-bleed specimen page
verified by committed per-section and page screenshots, and its query-parameter
appearance controls are used by deep links and e2e tests. It links back to the
app through a normalized `resolve("/(app)")` link. Forward navigation uses
`resolve()` with the route IDs `/(app)`, `/(app)/diagnostics`, and `/gallery`,
so route groups stay an implementation detail of the filesystem while
navigation stays type-checked.

Window size classes are computed from `window.innerWidth` (updated on resize):
`compact` at 599 px and below, `medium` from 600 to 839 px, and `expanded` at
840 px and above. `Navigation` renders a bar, rail, or drawer respectively;
compact layouts place the bar below the content column.

### Appearance preferences

`AppearanceStore` persists theme, density, and reading direction to
`localStorage` under `swarm.appearance`, validates each axis against
`DESIGN_THEMES`/`DESIGN_DENSITIES`/`DESIGN_DIRECTIONS`, falls back per axis on
malformed data, and tolerates storage that throws (blocked by privacy
settings). The shell applies the current state through
`applyDesignAttributes(document.documentElement, ...)` in an effect. The
gallery reads the attributes already applied to `<html>` as its base appearance
and lets explicit query parameters override them, so navigating from a dark
shell keeps the gallery dark while deep links and Playwright remain
deterministic.

### Event projection store and error toasts

`SampleStore` is a runes class that owns `projection`, `lastRun`, `error`, and
`running`. It dispatches through `runSampleRoundtrip` (injectable for tests),
ignores a second run while one is in flight, normalizes failures with
`toAppError`, keeps the previous projection data while marking it `stale`, and
reports the typed error to an injected reporter. A successful run clears the
error and dismisses the previous error code's toast through an injected
dismisser.

`ErrorToastStore` is keyed by the stable error `code`, not by message text:
repeated failures for the same code merge into one entry, increment `count`,
refresh the message, and move the entry to the end of the queue so `latest` is
what `ErrorToastHost` shows in an assertive `Snackbar` (`role="alert"`).
`dismiss(code)` removes that code and reveals the next entry; `clear()` empties
the store. Error message keys are resolved through the i18n catalog in
`lib/i18n/messages.ts` (`error.ipc.internal`, `error.ipc.unavailable`,
`error.ipc.invalid_request`); unknown keys from a newer shell fall back to the
internal message, while non-envelope rejections normalize to
`ipc_unavailable`.

### i18n scaffolding

`lib/i18n/index.svelte.ts` exposes `t(key, values)` using `intl-messageformat`
over the typed `enMessages` catalog and `formatNumber(value, options)` using
`Intl.NumberFormat`. Dynamic keys are template-literal unions checked by
TypeScript (for example `shell.runtime.${runtime}`). Every shell, home,
diagnostics, and gallery string is in the catalog; Rust never sends user-facing
prose. Adding a locale is adding a catalog and locale state, not changing
components.

### Dialog header semantics

Axe flagged `landmark-no-duplicate-banner` and `landmark-unique` when the
appearance side sheet was open: the page's `AppBar` `<header>` and the
`SideSheet`'s `<header>` were both exposed as banner landmarks because HTML
only suppresses the banner role inside `article`/`aside`/`main`/`nav`/`section`
ancestors, not inside `role="dialog"`. `SideSheet`, `Dialog`, and `BottomSheet`
now use a `<div>` for their internal header wrapper (styling is class-based and
unchanged), removing the spurious banner landmarks from every overlay.

## Consequences

- Production builds contain no mock code and `pnpm build` fails if markers
  leak; browser production builds resolve to `unavailable` and show the
  localized unreachable-shell error instead of simulating commands.
- Every new command must be implemented in Rust, regenerated into
  `bindings.ts`, and added to the dev mock for browser/Playwright coverage.
- The shell shares one appearance store and one error toast queue; routes
  outside `(app)` do not render toasts or navigation.
- Shell Playwright coverage adds seven tests (adaptive navigation, diagnostics
  round-trip/error dedupe/dismiss, appearance persistence/reset, gallery
  inheritance and back link, and three axe checks). Adding the gallery back
  link changed the two full-page win32 baselines, which were regenerated;
  Linux baselines are produced by the gallery CI job.
- Real Tauri runtime smoke (WebView + Rust command) remains a manual/host
  check: the generated bindings, Rust contract tests, and bundle guard cover
  the pieces locally.
