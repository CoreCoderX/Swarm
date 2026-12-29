## Summary

<!-- What changed and why. Link the task ID, e.g. "Implements T0.1". -->

- Task: T0.x
- ADR (if a non-trivial decision changed):

## How it was verified

<!-- Commands run and their actual results, e.g. `just check` / platform / versions. -->

## Risk and rollback

<!-- Failure modes, data/security impact, and how to revert. "Low: revert commit" is fine. -->

## Dependency changes

<!-- New/removed crates or npm packages with: purpose, alternatives considered,
maintenance signal, license, transitive weight, enabled features (AGENTS.md §3.5).
Write "None" if none. -->

## Definition of Done (AGENTS.md §12)

- [ ] Acceptance criteria in `TASK.md` met and demonstrated by commands/outcomes above.
- [ ] Tests added/updated (unit + relevant integration/contract/UI); no new flakiness.
- [ ] `just check` passes locally (or the narrow equivalent plus all non-Rust gates).
- [ ] No forbidden markers, stubs, ignored/skipped tests, or partial behavior.
- [ ] Security checklist (§5) reviewed; capability/CSP changes called out above.
- [ ] Performance budget (§9) respected or deviation justified with measurements.
- [ ] UI changes: design review checklist (§10.3) completed with screenshots (light, dark,
      AMOLED, compact, expanded, 200% text, reduced motion, RTL).
- [ ] Docs updated (architecture, ADR, changelog, user-facing text); public APIs documented.
- [ ] `PROGRESS.md` entry appended; `TASK.md` Status Board updated.
- [ ] Platform notes: what was tested on which OS/device, and what was **not** tested.
