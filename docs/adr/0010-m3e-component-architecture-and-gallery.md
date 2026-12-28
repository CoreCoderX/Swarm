# ADR-0010: M3E component architecture and gallery verification

- **Status:** Accepted
- **Date:** 2026-12-28
- **Deciders:** Engineering agent
- **Related tasks:** T2.2, T2.3 (verification fixes)
- **Related ADRs:** ADR-0006 (shapes and morphing), ADR-0008 (M3E design system
  foundations), ADR-0011 (app shell and IPC)

## Context

T2.2 adds the Material 3 Expressive component set to `@swarm/ui` and every
component's states to the `/gallery` route. The implementation must satisfy the
foundations decisions in ADR-0008 (strict CSP without inline styles, token-only
colors/radii, self-hosted fonts/icons, reduced-motion safety, Svelte 5 runes,
i18n-only user-facing strings) while giving each component keyboard support,
focus-visible styling, ARIA semantics, RTL behavior and unit tests.

Specific constraints that forced decisions:

- Svelte 5.63 deprecates `use:` actions and `class:`/`{@const}` under
  `--fail-on-warnings`; `$props.id()` is only valid in top-level initializers;
  `$bindable` needs `let` destructuring.
- The gallery is verified with axe (WCAG A/AA) in light/dark/AMOLED, compact and
  comfortable densities, LTR and RTL, plus visual baselines rendered per OS.
- During real Tauri WebView2 verification, the strict `style-src 'self'` CSP
  blocked Svelte `style:` directives because Svelte compiles them to inline
  `style` attributes. The shell CSP therefore adds
  `style-src-attr 'unsafe-inline'` while keeping `style-src 'self'`,
  `script-src 'self'` (no inline scripts, no `unsafe-eval`) and no remote
  origins. Dynamic geometry is still expressed as inline attributes/SVG
  attributes; this needs to be documented as an approved CSP relaxation rather
  than silently assumed.
- Reference for M3E visuals: the plain HTML/CSS/JS M3 Expressive reference at
  `https://github.com/floor/material` (used as a visual and behavioral
  reference only; no code was copied from it).
- Sample data must be legal and realistic; no fake metrics, lorem ipsum or dead
  controls.

## Options considered

### Focus trapping and roving focus

1. Svelte `use:` actions. Rejected: deprecated in Svelte 5.63 with
   `--fail-on-warnings`; actions also run outside the component's rune graph.
2. Shared **attachments** (`internal/attachments.ts`): `modal` (focus trap,
   inert background, focus restore, Escape dismissal) and `rovingToolbar`
   (single tab stop, orientation- and RTL-aware arrow/Home/End movement that
   skips disabled controls). Chosen: attachments are the Svelte 5 replacement
   for actions, receive reactive parameters through closures, and can be shared
   by Dialog, BottomSheet, SideSheet, SearchView and Menu.

### Progress and loading indicators

SVG-only centre-line geometry (`progress/geometry.ts`, `progress/schedule.ts`):
wavy indicators are **stroked, round-capped centre lines**, not filled bands.
Linear indicators sample a sine centre line at real pixel coordinates
(`linearWavePath`, `linearWaveLength`) so amplitude and wavelength do not
stretch with the container; circular indicators stroke a radial sine
modulation around the ring (`circularWavePath`, `circularWaveLength` with a
whole number of wave cycles so the loop is seamless). Dimensions come from
progress tokens (`--md-comp-progress-thickness` 4 px, gap 4 px, stop 4 px,
wavy height 10 px, cycle `3 × spatial-slow`; linear wave 3 px/40 px
determinate and 3 px/20 px indeterminate; circular wave 1.6 px/15 px over 8
cycles). Determinate linear indicators flatten near the ends (≤10% and ≥95%),
keep a 4 px gap before a flat track, shrink the stop indicator into the
progress head, and animate indeterminate motion with CSS keyframes on the
wave dash/window. `MorphingLoader` reuses the M3E shape polygons and morph
curves in plain and contained variants, with determinate and indeterminate
states. `FramePacer` measures frame intervals and drops to 30 fps after
sustained slow frames; under `prefers-reduced-motion` the loader renders a
static SoftBurst shape and progress removes spinning/wave animation (static
centre lines remain visible). Canvas and external animation libraries were
rejected to keep the bundle small, crisp under scaling, and CSP-friendly.

### Menus, containing blocks, and reduced-motion style transitions

`Menu` renders a `position: fixed` surface anchored to its trigger. A Svelte 5
attachment (`{@attach anchorAtMount}`) positions the menu and focuses the
preferred item (checked item first, else first enabled item, else the menu
itself) synchronously at mount. The attachment also captures the trigger for
focus restoration before moving focus. A `$effect` only registers global
listeners (outside pointer down, resize, capture-phase scroll), observes the
menu and trigger with `ResizeObserver`, and restores focus on close when the
menu closed through Escape/selection.

Positioning flips above/below the trigger, clamps horizontally inside its
containing block (viewport or nearest ancestor that establishes a fixed
containing block via `transform`, `perspective`, `filter`, `backdrop-filter`,
`contain`, or `will-change`), mirrors `start`/`end` alignment for RTL, and
caps `max-width`/`max-height` to the block with vertical scrolling only when
neither side fits. Menu tokens are min 112 px, max 280 px, item height 48 px,
4 px (`extra-small`) corner radius, and `label-large` type.

The first implementation toggled `visibility: hidden` -> `visible` through an
inline style before focusing. The global reduced-motion rule sets
`transition-duration: 0.01ms !important` on `*`, so assigning `visibility:
visible` immediately started a transition and the computed value remained
`hidden`; `focus()` then failed silently under `prefers-reduced-motion:
reduce` (caught by the Playwright reduced-motion menu test). Removing all
`visibility` toggling and doing position + focus in the mount attachment
eliminates the race and the hidden-focus failure without weakening the
reduced-motion rule.

### Switch, text fields, chips and colour-mix fixes

- `Switch` follows the M3E geometry with density tokens: 52×32 track (48×28
  compact), 16 px unselected handle, 24 px selected handle with a 16 px check
  icon, 28 px pressed handle and a 40 px state layer (`--md-comp-switch-*`).
  All offsets are logical properties so RTL mirrors; the focus ring is drawn
  on the track because the state layer travels with the handle. Disabled
  tracks/handles/labels derive from the disabled-state opacity tokens instead
  of dimming the whole button.
- `TextField` lays the leading icon, input and trailing slot out as flex
  siblings and aligns the floating label with the same text start; the label
  notch paints through `--field-label-bg` so outlined fields on container
  surfaces (gallery panels) do not show a surface-coloured patch. Trailing
  clear/icon markup is omitted when unused, removing the overlap between
  input text and trailing controls.
- State-layer `color-mix()` calls now multiply the opacity token by 100%
  (`calc(var(--token) * 100%)`); passing a raw 0–1 number as a colour-mix
  percentage was invalid and silently dropped the state-layer/hover
  backgrounds (chips, snackbar action, result rows, gallery back link).
- `RadioGroup` renders its group label as visible `title-small` text and uses
  `aria-labelledby`; `ButtonGroup` stays single-row and scrolls horizontally
  inside narrow containers with an inset focus ring; filled `Card`s get an
  outline in AMOLED (where all container roles collapse to black); `Snackbar`
  uses inverse content colour for its dismiss button and logical padding;
  `SearchBar` has disabled tokens; `SearchView` shows a wavy `CircularProgress`
  while loading and an empty-state icon; `DiagnosticsScreen` shows a visible
  slider value label.
- RTL: base styles resolve block text with `unicode-bidi: plaintext` (so
  English sentences keep word/punctuation order in an RTL layout), explicitly
  right-align those blocks inside `[dir="rtl"]`, and restore `unicode-bidi:
normal` on form controls so a Latin value stays aligned with its RTL field
  label and icons. Components use logical inset/padding properties throughout
  (including Switch, ButtonGroup, Snackbar, Menu and sheets).

### Virtualized data table

`DataTable<Row>` uses a fixed row height and a bounded scroll viewport,
rendering only the window of rows around the scroll offset plus overscan. It
exposes `role="grid"`, `aria-rowcount` (header + all rows, plus the empty-state
row when applicable), `aria-rowindex` per row, sortable column headers, roving
`tabindex` with a single active row that survives windowing, grid keyboard
movement (arrows including RTL swap, Home/End, PageUp/PageDown, Ctrl+Home/End),
sorting from header click/Enter/Space and row activation from
double-click/Enter/Space. A generic index-based row key avoids requiring a
string id column.

### Controlled inputs and strings

Text inputs, search fields, sliders and tabs are controlled (`value`/`query`
plus change callbacks) so Rust stays the source of truth. Every user-facing
string is a required prop or supplied by the app's `t()` catalog; no component
hard-codes prose. English catalog messages use ICU syntax.

### Disabled styling and contrast

Dimming a whole disabled subtree made non-control text fail axe
`color-contrast` (list item text, supporting text) because axe only exempts
native disabled controls. Disabled native controls keep the M3 disabled
content opacity on their control box; supporting/help text and plain list item
text keep normal foreground colors, while decorative leading/trailing icons are
de-emphasized. The decorative radio/checkbox circles use `pointer-events: none`
so the transparent native input receives pointer input directly.

### Cards and interactive surfaces

`Card` becomes a button-like surface only when `onclick` is provided
(`role="button"`, `tabindex="0"`, Enter/Space activation) and ignores clicks
that originate on nested interactive controls. Gallery specimens avoid an
explicit `aria-label` on interactive cards whose visible text already names the
card, satisfying axe `label-content-name-mismatch`.

### Gallery organization and sample data

The gallery is split into six sections under `apps/app/ui/src/lib/gallery/`
(`FoundationsSection`, `ActionsSection`, `InputsSection`, `OverlaysSection`,
`LayoutSection`, `DataSection`) sharing `gallery.css` and token-only styling.
Sample data is legal and realistic: 1,000 rows generated from 1,000
combinations of 20 Linux distributions, 5 releases, 5 editions and 2
architectures for the virtualized table and search, and Blender open movies
(Big Buck Bunny, Sintel, Tears of Steel; Creative Commons Attribution 3.0) for
carousel/list specimens. Overlay previews share one mutually exclusive state
(mounted inside a `translateZ(0)` stage so fixed scrims stay inside the gallery
section) and the search preview filters the same ISO catalogue.

### Visual baseline OS handling

Playwright names baselines with the platform suffix. Baselines rendered on
Windows (`*-win32.png`) are committed locally; Linux baselines (`*-linux.png`)
are rendered on `ubuntu-latest` in the `gallery` CI job, which uploads
`apps/app/ui/test-results` on every run so the real PNGs can be downloaded and
committed. `maxDiffPixelRatio: 0.01`, animations disabled and reduced motion
keep comparisons stable. The Playwright suite covers the gallery (21 tests) and
the shell (7 tests: adaptive navigation, diagnostics round-trip/error envelope
and toast dedupe, appearance persistence/reset, gallery navigation, and three
axe checks), 28 tests total.

## Decision

Adopt the choices above for all T2.2 components and gallery verification,
including the CSP `style-src-attr 'unsafe-inline'` relaxation documented in the
context and the ADR-0012 deferral for librqbit's initialization race.

## Consequences

- **Positive:** one shared attachment and overlay pattern, SVG-only stroked
  indicators with real reduced-motion behavior, accessible virtualized grid,
  deterministic axe/visual checks across themes/densities/directions, menus
  that stay on-screen in RTL/fixed containing blocks, and legal sample data.
- **Negative / costs:** component props are explicit (labels and clear labels
  must be passed by callers); visual baselines are per-OS files and must be
  harvested from the Linux gallery CI job when layouts change; the Tauri CSP
  allows inline style attributes (not style elements or scripts) because Svelte
  compiles `style:` directives to attributes.
- **Follow-ups:** T3 screens consume these components; removing the inline
  style-attribute relaxation would require a non-attribute styling path; the
  librqbit workaround in ADR-0012 is removed when the dependency fixes
  resume-during-initialization.

## Evidence and sources

- `packages/ui/src/lib/components/*.test.ts` and progress/internal tests:
  13 test files, 167 tests passing via `pnpm --filter @swarm/ui test`.
- `pnpm --dir apps/app/ui exec playwright test`: 28 tests (21 gallery + 7 shell,
  including 6 axe checks, 8 gallery visual baselines per OS, and interaction/
  reduced-motion flows) passing on Windows Chromium.
- Real Tauri WebView2 verification (CDP on `target/debug/swarm-app.exe`):
  round-trip of `ipc_sample_roundtrip` hitting the real Rust command, error
  envelope toast, keyboard-only audit, motion/reduced-motion checks, and
  light/dark/AMOLED × compact/medium/expanded screenshots. Evidence is recorded
  in `docs/reviews/phase-2/README.md` with screenshots and logs in the same
  directory.
- `apps/app/ui/src/lib/i18n/messages.ts`, `apps/app/ui/e2e/gallery.spec.ts`,
  `apps/app/ui/e2e/shell.spec.ts`, `.github/workflows/ci.yml` (`gallery` job),
  `docs/adr/0008-m3e-design-system-foundations.md`,
  `docs/adr/0011-app-shell-ipc-client-and-i18n.md`, `docs/adr/0012-librqbit-resume-during-initialization.md`.
