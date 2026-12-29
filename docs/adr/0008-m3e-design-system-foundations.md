# ADR-0008: M3 Expressive design system foundations and gallery verification

- **Status:** Accepted
- **Date:** 2026-12-28
- **Deciders:** Engineering agent
- **Related tasks:** T2.1, T2.2, T2.3
- **Related ADRs:** ADR-0006 (shapes and morphing), ADR-0007 (IPC contract)

## Context

T2.1 requires concrete choices for how `@swarm/ui` produces color, typography,
shape, elevation, state-layer and motion tokens, how the strict Content Security
Policy (`style-src 'self'`, no inline styles) is respected, and how the
component gallery is verified by axe and visual regression.

Constraints from `AGENTS.md`:

- Colors must be HCT-based M3 roles generated from one seed with a maintained
  library, supporting light, dark and AMOLED themes with WCAG AA contrast.
- One self-hosted variable font; no CDN requests.
- Spring-based M3 Expressive motion tokens (spatial and effects), not fixed
  easing curves guessed by hand.
- Zero hard-coded colors or corner radii outside token definitions, enforced by
  lint; all user-facing strings go through i18n or component props.
- Gallery must pass automated axe checks with a committed visual baseline.

## Options considered

### Color generation

1. Hand-pick role colors. Rejected: brittle, cannot regenerate from a seed, no
   HCT guarantee, and a contrast regression risk.
2. `@material/material-color-utilities@0.4.0` (Apache-2.0, maintained by the
   Material team). Chosen: exposes `Hct`, `SchemeExpressive(sourceHct, isDark,
contrastLevel)`, tonal palettes and color roles. Version 0.4.0 ships a few
   extensionless relative ESM imports, so the token generator registers a Node
   `module.registerHooks` resolver that appends `.js` only when normal
   resolution fails; Vite bundles the package unchanged.

### Fonts

`@fontsource-variable/roboto-flex@6.0.1` (OFL-1.1) is imported by
`@swarm/ui/styles.css` and bundled by Vite, so the woff2 subsets are served
from the app origin. No runtime network access is needed.

### Motion tokens

Spring specs from Material 3 Expressive (`ExpressiveMotionTokens.kt`):
spatial fast 0.6/800, default 0.8/380, slow 0.8/200; effects fast 1.0/3800,
default 1.0/1600, slow 1.0/800 (damping ratio / stiffness). `spring.ts` is the
single source of truth: the generator samples each spring to a CSS `linear()`
easing and settle duration (`--md-sys-motion-spring-*` and
`--md-sys-motion-duration-*`), and the same code feeds unit tests and the
gallery.

### Token generation

A deterministic script (`packages/ui/scripts/generate-tokens.mjs`) writes
`tokens.css`, `roles.generated.ts` and `motion.generated.ts`. The generated
files are committed and `tokens:check` (part of `just check`) fails when they
are stale. Token values live only in generated files; component CSS consumes
custom properties.

### Style injection under strict CSP

Tauri's CSP keeps `style-src 'self'` (no `'unsafe-inline'`). Static `style="…"`
attributes would be blocked. Components use Svelte `style:` directives, which
compile to CSSOM `element.style.setProperty(...)` calls (allowed by CSP), or
CSS custom properties defined in stylesheets. SVG presentation attributes
(`fill="currentColor"`, `width`, `d`) are not inline styles.

### Gallery verification

Playwright (Chromium) drives the Vite dev server at `/gallery`. Tests:

- run `@axe-core/playwright` on the full gallery in several theme × density ×
  direction combinations;
- capture per-section screenshots in light/comfortable/LTR and full-gallery
  screenshots for dark/compact and AMOLED/RTL with `prefers-reduced-motion:
reduce`, then compare against committed baselines (`maxDiffPixelRatio`);
- live in a dedicated CI job (`gallery`) because the Rust matrix does not need
  a browser download. `just check` remains OS-independent and runs tokens:check,
  lint, typecheck, unit tests and the production bundle check.

## Decision

Adopt the choices above. `@material/material-color-utilities` is a dev
dependency of `@swarm/ui` (only used at generation time);
`@fontsource-variable/roboto-flex` is a runtime dependency of `@swarm/ui`;
`@playwright/test` and `@axe-core/playwright` are dev dependencies of the app;
ESLint enforces the token-only rule (`swarm/no-hardcoded-design-values`) and
the `@tauri-apps/*` import boundary.

## Consequences

- Changing the seed or a spring requires running
  `pnpm --filter @swarm/ui tokens` and committing the regenerated files;
  `tokens:check` catches drift.
- The local design-token lint rule scans whole source files, so fixture colors
  belong in test files (exempt) or token definitions, not component code.
- Visual baselines are Chromium/Windows-rendered locally and regenerated on
  `ubuntu-latest` CI if font rasterization differs; screenshot diffs are
  reviewed before updating baselines.
- The gallery dev server uses mock IPC (T2.3); production builds exclude the
  mock and are checked by `scripts/check-production-bundle.mjs`.
