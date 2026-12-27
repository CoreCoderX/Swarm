# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Repository foundations: Cargo and pnpm workspaces, pinned Rust toolchain,
  `just` workflows, lint configuration, dependency policy (`cargo-deny`), CI
  matrix, and contributor/security documentation.
- Phase 0 research records and architecture decision records under `docs/adr/`.

### Security

- Forbidden-marker and skipped-test scanner (`xtask hygiene`) wired into CI.
- Secret scanner (`xtask secrets`) wired into CI and the pre-commit hook.
