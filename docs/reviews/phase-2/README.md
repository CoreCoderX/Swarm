# Phase 2 independent verification (real desktop app)

Date: 2026-12-29. Scope: Phase 2 UI shell and design system (T2.1–T2.3),
verified by the engineering agent directly in the real Tauri desktop build
(`target/debug/swarm-app.exe`, WebView2 on Windows 11) through WebView2 CDP with
Playwright, plus the Playwright browser suite (`28 passed`). Reference for
M3 Expressive visuals: <https://github.com/floor/material> (plain HTML/CSS/JS
reference; used for visual comparison only).

This is the agent's own review evidence, not human sign-off. Manual
screen-reader testing and human visual approval remain
**Needs human verification** (see the Phase 2 gate report).

## Real desktop round-trip (T2.3)

The debug build was launched with a temporary, uncommitted WebView2 CDP config
(`--remote-debugging-port=9222`; never committed) and driven on
`http://tauri.localhost/`.

- Runtime probe: `isTauri=true`, `hasMock=false`, `Runtime: Tauri core`.
- Diagnostics "Run round-trip" issued `POST http://ipc.localhost/ipc_sample_roundtrip`
  against the real Rust command with custom label `real-tauri` and increment
  `7`; the snapshot/delta channel projection reached counter `7` and status
  `Current`.
- "Test error envelope" surfaced the Rust `invalid_request` error toast
  ("The request was not valid."), marked the projection `Stale`, and a
  subsequent valid run recovered to `Current`.
- No console errors or CSP violations were observed after the shell CSP was
  fixed to allow inline style attributes (`style-src-attr 'unsafe-inline'`);
  before that fix, Svelte `style:` geometry was blocked in the real WebView.

## Visual review: 3 themes × 3 window size classes

Viewport-driven captures on the real app (window 1280×900, CDP viewport set to
480×900 compact, 700×900 medium, 1280×900 expanded) for shell and gallery:

- `shell-{light,dark,amoled}-{compact,medium,expanded}.png` (9)
- `gallery-{light,dark,amoled}-{compact,medium,expanded}.png` (9)

All 18 final captures were inspected after the fixes below (navigation
bar/rail/drawer switch at the M3 width classes, no clipped/overlapping labels,
consistent surfaces, 4 px menu corners, progress shapes,
Switch geometry, TextField text/icon spacing, RTL mirrors). Supporting captures:

- `crops/switches-dark.png`, `crops/textfields-dark.png`,
  `crops/wavy-circular-dark.png`, `crops/wavy-linear-light.png` — fixed Switch,
  TextField and wavy progress panels.
- `states/overlay-menu.png`, `states/overlay-menu-dark-compact-rtl.png` — menu
  placement and RTL mirroring inside the gallery stage.
- `states/overlay-search-results.png`, `states/appearance-light-ltr.png`,
  `states/diagnostics-light-error.png` — search results, appearance side sheet,
  diagnostics error envelope state.

Defects found and fixed during verification (details in ADR-0010 and
`CHANGELOG.md`):

1. Switch: wrong proportions/track border and disabled opacity; replaced with
   M3E density-token geometry (52×32 / 48×28, 16/24/28 px handles, check icon,
   40 px state layer, logical offsets, disabled tokens).
2. TextField: text overlapped trailing icons/clear affordances and the
   outlined notch used the wrong background on container panels.
3. Linear/circular wavy progress: filled-band geometry looked wrong/stretched;
   rebuilt as stroked round-capped sine centre lines with progress tokens,
   gap, stop indicator, determinate flattening, and real reduced-motion static
   rendering.
4. Invalid `color-mix()` opacities (raw 0–1 numbers) dropped hover/focus state
   layers across Chip, Snackbar, SearchView and gallery back link.
5. RadioGroup label was only an `aria-label`; now visible `title-small` text
   with `aria-labelledby`.
6. ButtonGroup wrapped into multiple rows in compact widths; now a single
   scrollable row with an inset focus ring.
7. Filled Card was indistinguishable in AMOLED (all containers black); added
   outline.
8. Snackbar dismiss icon inherited `on-surface-variant` on inverse surface;
   now inverse content colour. SearchBar lacked disabled styling. SearchView
   loading/empty states now use a wavy `CircularProgress` / empty-state icon.
9. RTL: English sentences reordered punctuation and left-aligned inside RTL
   layouts; base styles resolve block text with `unicode-bidi: plaintext`,
   mirror alignment, and keep form controls `unicode-bidi: normal`.
10. Menu: positioned at the viewport origin/clipped in scroll/transform
    containers; redesigned to fixed positioning anchored to the trigger with
    flip/clamp/RTL handling, 48 px items, 4 px radius, and synchronous
    mount-time focus (no `visibility` toggle, which failed under the global
    reduced-motion transition rule).
11. Diagnostics: slider value label added so the control has visible context.

## Keyboard-only audit

Run in the real app via CDP with keyboard events only (no pointer clicks).
Full log: `logs/keyboard-audit.log`; gallery tab-order dump:
`logs/gallery-tab-order.json` (124 stops, no wrapper cycles).

- Home tab order: primary nav (`Home`, `Gallery`, `Diagnostics`, `Appearance`),
  then the two home cards; focus wraps to a visible focus ring at every stop.
- Appearance side sheet: focus enters on `Close appearance`, cycles through
  `Done` / `Close appearance` / three radio groups / `Reset to defaults`
  without escaping; radios show a 2.4 px visible ring, Arrow keys change
  selection, `Escape` closes and restores focus to `Appearance`.
- Gallery: 124 tab stops recorded, 0 stops without `:focus-visible`, no focus
  trap; the 10 stops without their own outline draw the ring on the adjacent
  control/track (`audit/probe-input-focus.png`, `audit/probe-slider.png`).
- Overlays: Dialog, Alert dialog, Bottom sheet, Side sheet (end and start) trap
  Tab/Shift+Tab and restore focus to their gallery trigger on Escape/close.
  Menu opens with focus on the checked item (`Start when added`), supports
  Arrow/Home/End/typeahead, Escape restores focus to the `Menu` trigger, and
  selecting an item restores focus while announcing the status line.
  Search view focuses the search input, arrow keys traverse results, Escape
  from results and loading states restores focus to the trigger; the loading
  state exposes `role="progressbar"` and traps focus to its header controls.
- Switch: Space toggles checked state with a visible focus ring on the track.
- Diagnostics: TextField focus/selection verified
  (`audit/probe-input-focus.png`), Slider focus ring and Arrow-key increments
  verified (`audit/probe-slider.png`), round-trip via Enter on "Run round-trip"
  updates the projection, error envelope toast is reachable and dismissible.
- The audit script reported `PROBLEMS: (none)` (no console errors/warnings).

## Motion and reduced-motion checks

Run in the real app via CDP; full log: `logs/motion-check.log`.

- Normal motion: linear indeterminate animations (`linear-indeterminate`,
  `linear-window`, `linear-dash`) run and move over 350 ms; circular wavy spin
  runs and rotates over 350 ms; morphing loaders report `data-fps=60` and their
  paths change over 700 ms; the spring demo dot settles 0 → -21.8 px (40 ms) →
  -40.5 px (160 ms) → -40 px; Switch click runs background/position
  transitions.
- `prefers-reduced-motion: reduce`: linear and circular progress report 0
  running animations and render static centre lines; morphing loaders switch
  to `data-reduced-motion="static"` with unchanged paths; the spring demo snaps
  to its end position within 60 ms with 0 running transitions.
- `motion/loader-normal.png` and `motion/loader-reduced.png` show the loader in
  both modes.

## Automated gates (final tree)

- `pnpm --filter @swarm/ui test`: 13 files / 167 tests passed.
- `pnpm --dir apps/app/ui exec playwright test`: 28/28 passed (21 gallery + 7
  shell; axe checks, visual baselines, interaction and reduced-motion flows).
- `just check`: fmt, clippy, workspace Rust tests (including the new
  resume-during-initialization regression test), bindings check, hygiene,
  secrets, cargo-deny, cargo-audit, UI format, tokens check, ESLint, typecheck
  (0 errors/0 warnings), UI unit tests, production build without mock IPC
  markers.
- `cargo test -p swarm-engine --features testing --test lifecycle
resume_while_paused_add_is_still_checking_starts_torrent`: failed before the
  fix (`state=Paused progress=0/8388608`), passed after.

## Left for human verification

- Manual screen-reader pass (NVDA/VoiceOver/Orca) on shell, gallery and
  overlays; the agent can only verify programmatic semantics + keyboard.
- Human visual approval of the M3E look in light/dark/AMOLED and RTL.
- macOS and Linux real-desktop smoke (macOS CI `swarm-cli` scenario covers the
  Rust race fix; Linux gallery baselines run in CI).
- Earlier Phase 0/1 carryovers listed in the Phase 2 gate report.
