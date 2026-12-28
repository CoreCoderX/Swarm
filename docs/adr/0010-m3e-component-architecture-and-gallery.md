# ADR-0010: M3E component architecture and gallery verification

- **Status:** Accepted
- **Date:** 2026-12-28
- **Deciders:** Engineering agent
- **Related tasks:** T2.2
- **Related ADRs:** ADR-0006 (shapes and morphing), ADR-0008 (M3E design system
  foundations)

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
- The Tauri CSP uses `style-src 'self'`; computed geometry must flow through
  Svelte `style:` directives (CSSOM) or SVG attributes.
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

SVG-only geometry (`progress/geometry.ts`, `progress/schedule.ts`): linear
indicators use CSS keyframe wave motion on token-derived strokes with unique
clip paths; circular wavy indicators stroke and fill a closed arc-band path
(`wavyArcBandPath`); flat rings stroke plain circles. `MorphingLoader` reuses
the M3E shape polygons and morph curves in plain and contained variants, with
determinate and indeterminate states. `FramePacer` measures frame intervals and
drops to 30 fps after sustained slow frames; under `prefers-reduced-motion` the
loader renders a static SoftBurst shape and progress removes spinning/wave
animation. Canvas and external animation libraries were rejected to keep the
bundle small, crisp under scaling, and CSP-friendly.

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
keep comparisons stable.

## Decision

Adopt the choices above for all T2.2 components and gallery verification.

## Consequences

- **Positive:** one shared attachment and overlay pattern, SVG-only indicators
  with real reduced-motion behavior, accessible virtualized grid, deterministic
  axe/visual checks across themes/densities/directions, and legal sample data.
- **Negative / costs:** component props are explicit (labels and clear labels
  must be passed by callers); visual baselines are per-OS files and must be
  harvested from the Linux gallery CI job when layouts change.
- **Follow-ups:** T2.3 wires the shell, mock IPC and i18n scaffolding; Linux
  baselines are committed after the first gallery CI run on the branch.

## Evidence and sources

- `packages/ui/src/lib/components/*.test.ts`: 85 component tests (162 total
  including tokens/shapes/motion/icons/internal) passing via
  `pnpm --filter @swarm/ui test`.
- `pnpm --dir apps/app/ui exec playwright test`: 21 tests (4 axe, 8 visual
  baselines, 9 interaction flows) passing on Windows Chromium.
- `apps/app/ui/src/lib/i18n/messages.ts`, `apps/app/ui/e2e/gallery.spec.ts`,
  `.github/workflows/ci.yml` (`gallery` job), `docs/adr/0008-m3e-design-system-foundations.md`.
